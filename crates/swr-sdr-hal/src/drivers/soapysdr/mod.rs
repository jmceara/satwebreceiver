// SPDX-License-Identifier: GPL-3.0-or-later

//! `SoapySDR` (optional) driver, for devices without a native driver (task 161). Compiled with the
//! `driver-soapysdr` feature, and for this crate's tests against the mock of the library seam.
//!
//! - `library`: the seam (the calls the driver uses, with Rust types);
//! - `ffi`: the native implementation of the seam, the only place for `unsafe` (feature only);
//! - `mock`: the test implementation (tests only);
//! - `identity`: listed units, connection path and descriptor from the enumeration;
//! - `capabilities`: capabilities from what the module answers, nothing presumed;
//! - `device`: the control operations; `stream`: reading thread, bounded ring and reader.
//!
//! Rules: `docs/modules/swr-sdr-hal.md`; library facts and sources: `docs/hardware/soapysdr.md`.

// Without the feature the module is compiled for this crate's tests only, where the items that
// only the native entry point reaches are unused.
#![cfg_attr(not(feature = "driver-soapysdr"), allow(dead_code))]
#![allow(clippy::doc_markdown)] // the library and its modules are named throughout

mod capabilities;
mod device;
#[cfg(feature = "driver-soapysdr")]
mod ffi;
mod identity;
mod library;
#[cfg(test)]
mod mock;
mod stream;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::contract::{Device, DeviceDescriptor, DriverEntryPoint, Operation};
use crate::error::SdrHalError;
use crate::registry::DriverId;

use device::{SoapyDevice, initialize};
use library::{Args, LibCode, LibError, SoapyLibrary, SoapyUnit};
use stream::SILENCE_LIMIT;

/// Entry point handed to the registry (feature `driver-soapysdr`): the native library.
#[cfg(feature = "driver-soapysdr")]
pub(crate) const ENTRY_POINT: Option<DriverEntryPoint> =
    Some(DriverEntryPoint::new(native::discover, native::connect));

/// Without the feature the module is compiled for tests only and gives no entry point.
#[cfg(not(feature = "driver-soapysdr"))]
#[allow(dead_code)]
pub(crate) const ENTRY_POINT: Option<DriverEntryPoint> = None;

#[cfg(feature = "driver-soapysdr")]
mod native {
    use std::sync::{Arc, OnceLock};

    use super::{Driver, ffi::NativeLibrary};
    use crate::contract::{Device, DeviceDescriptor};
    use crate::error::SdrHalError;

    fn driver() -> &'static Arc<Driver<NativeLibrary>> {
        static DRIVER: OnceLock<Arc<Driver<NativeLibrary>>> = OnceLock::new();
        DRIVER.get_or_init(|| Arc::new(Driver::new(NativeLibrary)))
    }

    pub(super) fn discover() -> Result<Vec<DeviceDescriptor>, SdrHalError> {
        driver().discover()
    }

    pub(super) fn connect(descriptor: &DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError> {
        Driver::connect(driver(), descriptor)
    }
}

/// Maps a library failure of an operation to the contract error.
pub(crate) fn library_error(operation: Operation, error: &LibError) -> SdrHalError {
    SdrHalError::LibraryError {
        operation,
        code: error.code.as_str(),
        context: error.to_string(),
    }
}

/// A unit open (or being opened) in this process.
struct Held {
    descriptor: DeviceDescriptor,
    /// Set by the stream when the unit was lost.
    lost: Arc<AtomicBool>,
}

/// The driver over one library: Discovery, Connect and the units open in this process.
pub(crate) struct Driver<L: SoapyLibrary> {
    library: L,
    /// Units open in this process by connection path. SoapySDR hands the same device out twice for
    /// the same arguments, so exclusive opening is kept here; and a module may leave out of its
    /// enumeration a unit that is open, so Discovery reports these from their descriptor.
    open: Mutex<BTreeMap<String, Held>>,
    /// How long a stream may give nothing before its unit is taken for lost.
    silence_limit: Duration,
}

/// The reservation of a path while its unit is opened; released on every failure.
struct Reservation<'a, L: SoapyLibrary> {
    driver: &'a Driver<L>,
    path: &'a str,
    kept: bool,
}

impl<L: SoapyLibrary> Drop for Reservation<'_, L> {
    fn drop(&mut self) {
        if !self.kept {
            self.driver.release(self.path);
        }
    }
}

impl<L: SoapyLibrary> Driver<L> {
    pub(crate) fn new(library: L) -> Self {
        Self::with_silence_limit(library, SILENCE_LIMIT)
    }

    pub(crate) fn with_silence_limit(library: L, silence_limit: Duration) -> Self {
        Self {
            library,
            open: Mutex::new(BTreeMap::new()),
            silence_limit,
        }
    }

    fn open_units(&self) -> MutexGuard<'_, BTreeMap<String, Held>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Forgets a unit closed by its device.
    pub(crate) fn release(&self, path: &str) {
        self.open_units().remove(path);
    }

    fn enumerate(&self, operation: Operation) -> Result<Vec<Args>, SdrHalError> {
        self.library
            .enumerate()
            .map(identity::listed)
            .map_err(|error| match error.code {
                LibCode::AbiMismatch => SdrHalError::DriverUnavailable,
                _ => library_error(operation, &error),
            })
    }

    /// Discovery: what the installed modules enumerate, and the units open in this process that a
    /// module left out.
    pub(crate) fn discover(&self) -> Result<Vec<DeviceDescriptor>, SdrHalError> {
        let mut found: Vec<_> = self
            .enumerate(Operation::Discovery)?
            .iter()
            .map(identity::descriptor_of)
            .collect();
        for held in self.open_units().values() {
            match found.iter_mut().find(|d| d.path == held.descriptor.path) {
                Some(reported) => *reported = held.descriptor.clone(),
                None if !held.lost.load(Ordering::Acquire) => found.push(held.descriptor.clone()),
                None => {}
            }
        }
        Ok(found)
    }

    /// Connect: finds the unit again, opens it with the arguments its module reported, reads its
    /// capabilities and switches its Bias-T and AGC off.
    pub(crate) fn connect(
        this: &Arc<Self>,
        descriptor: &DeviceDescriptor,
    ) -> Result<Box<dyn Device>, SdrHalError> {
        let operation = Operation::Connect;
        if descriptor.driver != DriverId::SoapySdr {
            return Err(SdrHalError::DeviceNotFound);
        }
        let path = descriptor.path.as_str();
        if this.open_units().contains_key(path) {
            return Err(SdrHalError::DeviceBusy);
        }
        // The library opens the first match of loose arguments: only a unit listed now, with its
        // complete arguments, is opened.
        let args = this
            .enumerate(operation)?
            .into_iter()
            .find(|args| identity::path_of(args) == path)
            .ok_or(SdrHalError::DeviceNotFound)?;
        let descriptor = identity::descriptor_of(&args);
        let lost = Arc::new(AtomicBool::new(false));
        {
            let mut open = this.open_units();
            if open.contains_key(path) {
                return Err(SdrHalError::DeviceBusy);
            }
            let held = Held {
                descriptor: descriptor.clone(),
                lost: Arc::clone(&lost),
            };
            open.insert(path.to_owned(), held);
        }
        let mut reservation = Reservation {
            driver: this,
            path,
            kept: false,
        };
        // On any failure below, dropping `unit` closes it and the reservation is released.
        let map = |error: LibError| library_error(operation, &error);
        let mut unit = this.library.open(&args).map_err(map)?;
        if unit.receive_channels().map_err(map)? == 0 {
            return Err(SdrHalError::LibraryError {
                operation,
                code: "no_receive_channel",
                context: "the module reports no receive channel".to_owned(),
            });
        }
        let answers = capabilities::ask(&unit).map_err(map)?;
        let profile = capabilities::build(&answers);
        initialize(&mut unit, &profile).map_err(map)?;
        reservation.kept = true;
        Ok(Box::new(SoapyDevice::new(
            Arc::clone(this),
            unit,
            descriptor,
            profile,
            lost,
        )))
    }
}
