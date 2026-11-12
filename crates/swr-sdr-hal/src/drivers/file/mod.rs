// SPDX-License-Identifier: GPL-3.0-or-later

//! IQ file source (task 065): plays IQ recordings through the device contract, so a recording
//! enters the reception path exactly where a receiver does
//! (`docs/modules/swr-sdr-hal.md#iq-file-source`). Pure Rust, no native library; compiled with the
//! `driver-file` feature (in the default set).
//!
//! The composition root tells the source where to look ([`configure`]): the allowed directories,
//! whose `SigMF` recordings are listed, and the raw files described by the configuration. Every
//! file played lies in an allowed directory (canonical paths, so `..` and links cannot lead out).

mod catalog;
mod device;
mod stream;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

pub use catalog::{
    FileSources, MAX_FILES_PER_DIRECTORY, MAX_LOSS_MARKERS, MetadataReader, RawFile, SigmfSummary,
};
pub use device::{LOOP_KEY, PACING_KEY};
pub use stream::FilePacing;

use crate::contract::{Device, DeviceDescriptor, DriverEntryPoint};
use crate::error::SdrHalError;
use crate::registry::DriverId;

use catalog::Entry;
use device::FileDevice;

/// Entry point handed to the registry.
pub(crate) const ENTRY_POINT: Option<DriverEntryPoint> = Some(DRIVER_ENTRY_POINT);

/// The driver's own entry point, without the validation of the HAL.
const DRIVER_ENTRY_POINT: DriverEntryPoint = DriverEntryPoint::new(discover, connect);

/// The entry point of the file source with the capability validation of the HAL, as the registry
/// hands it out (tests and the contract suite use it).
#[must_use]
pub fn entry_point() -> DriverEntryPoint {
    DRIVER_ENTRY_POINT.validated()
}

/// Manufacturer text of every file source.
pub const MANUFACTURER: &str = "SatWebReceiver (IQ file)";
/// Prefix of the connection path of a file source.
pub const PATH_PREFIX: &str = "file:";

static SOURCES: LazyLock<Mutex<FileSources>> = LazyLock::new(Mutex::default);
static OPEN: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Mutex::default);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sets where the file source looks (process-wide; the composition root calls it at startup,
/// tests call it with their own directories). Replaces the previous sources.
pub fn configure(sources: FileSources) {
    *lock(&SOURCES) = sources;
}

/// The sources in use.
#[must_use]
pub fn sources() -> FileSources {
    lock(&SOURCES).clone()
}

fn descriptor_of(entry: &Entry) -> DeviceDescriptor {
    DeviceDescriptor {
        driver: DriverId::File,
        manufacturer: MANUFACTURER.to_owned(),
        model: if entry.sigmf {
            format!("SigMF recording, {}", entry.format)
        } else {
            format!("Raw IQ file, {}", entry.format)
        },
        serial: Some(entry.name.clone()),
        path: format!("{PATH_PREFIX}{}", entry.name),
        simulated: false,
    }
}

#[allow(clippy::unnecessary_wraps)] // the signature is the contract's `DiscoverFn`
fn discover() -> Result<Vec<DeviceDescriptor>, SdrHalError> {
    Ok(catalog::entries(&sources())
        .iter()
        .map(descriptor_of)
        .collect())
}

fn connect(descriptor: &DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError> {
    let name = descriptor
        .path
        .strip_prefix(PATH_PREFIX)
        .ok_or(SdrHalError::DeviceNotFound)?;
    let entry = catalog::entries(&sources())
        .into_iter()
        .find(|e| e.name == name)
        .ok_or(SdrHalError::DeviceNotFound)?;
    if !lock(&OPEN).insert(entry.data.clone()) {
        return Err(SdrHalError::DeviceBusy);
    }
    Ok(Box::new(FileDevice::new(descriptor_of(&entry), entry)))
}

/// Marks a file as no longer open.
pub(crate) fn release(data: &Path) {
    lock(&OPEN).remove(data);
}
