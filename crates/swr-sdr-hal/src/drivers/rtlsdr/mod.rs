// SPDX-License-Identifier: GPL-3.0-or-later

//! RTL-SDR driver over librtlsdr (task 040), for RTL2832U units such as the RTL-SDR Blog V3.
//! Compiled with the `driver-rtlsdr` feature, and for this crate's tests against the mock of the
//! library seam.
//!
//! - `library`: the seam (the calls the driver uses, with Rust types);
//! - `ffi`: the native implementation of the seam, the only place for `unsafe` (feature only);
//! - `mock`: the test implementation (tests only);
//! - `model`, `capabilities`: identification and capabilities from what the unit reports;
//! - `device`: the control operations; `stream`: callback, bounded ring and reader.
//!
//! Rules: `docs/modules/swr-sdr-hal.md`; device facts and sources: `docs/hardware/rtl-sdr.md`.

// Without the feature the module is compiled for this crate's tests only, where the items that
// only the native entry point reaches are unused.
#![cfg_attr(not(feature = "driver-rtlsdr"), allow(dead_code))]

mod capabilities;
mod device;
#[cfg(feature = "driver-rtlsdr")]
mod ffi;
mod library;
#[cfg(test)]
mod mock;
mod model;
mod stream;
#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::contract::{Device, DeviceDescriptor, DriverEntryPoint, Operation};
use crate::error::SdrHalError;
use crate::registry::DriverId;

use capabilities::UnitFacts;
use device::{RingSize, RtlDevice, initialize};
use library::{LibCode, LibError, RtlLibrary, RtlUnit, UsbStrings};
use model::{EEPROM_CONFIG_OFFSET, EEPROM_IR_ENDPOINT, Identity};

/// Entry point handed to the registry (feature `driver-rtlsdr`): the native library.
#[cfg(feature = "driver-rtlsdr")]
pub(crate) const ENTRY_POINT: Option<DriverEntryPoint> =
    Some(DriverEntryPoint::new(native::discover, native::connect));

/// Without the feature the module is compiled for tests only and gives no entry point.
#[cfg(not(feature = "driver-rtlsdr"))]
#[allow(dead_code)]
pub(crate) const ENTRY_POINT: Option<DriverEntryPoint> = None;

#[cfg(feature = "driver-rtlsdr")]
mod native {
    use std::sync::{Arc, OnceLock};

    use super::{Driver, ffi::NativeLibrary};
    use crate::contract::{Device, DeviceDescriptor};
    use crate::error::SdrHalError;

    fn driver() -> &'static Arc<Driver<NativeLibrary>> {
        static DRIVER: OnceLock<Arc<Driver<NativeLibrary>>> = OnceLock::new();
        // On Windows a unit another program holds cannot be opened at all (`LIBUSB_ERROR_ACCESS`).
        DRIVER.get_or_init(|| Arc::new(Driver::new(NativeLibrary, cfg!(windows))))
    }

    #[allow(clippy::unnecessary_wraps)] // the signature is the contract's `DiscoverFn`
    pub(super) fn discover() -> Result<Vec<DeviceDescriptor>, SdrHalError> {
        Ok(driver().discover())
    }

    pub(super) fn connect(descriptor: &DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError> {
        Driver::connect(driver(), descriptor)
    }
}

/// Maps a library failure of an operation to the contract error.
pub(crate) fn library_error(operation: Operation, error: LibError) -> SdrHalError {
    SdrHalError::LibraryError {
        operation,
        code: error.code.as_str(),
        context: error.to_string(),
    }
}

/// Connection path of the unit at a library index. The index is the library's only handle on a
/// unit and is not stable: it changes when units are plugged or unplugged.
fn path_of(index: u32) -> String {
    format!("rtlsdr:{index}")
}

/// Library index from a descriptor path of this driver.
fn index_of(path: &str) -> Option<u32> {
    path.strip_prefix("rtlsdr:")?.parse().ok()
}

/// Identifier of a unit open in this process.
pub(crate) type UnitKey = u64;

/// A unit open in this process: where it was when opened and how it is described.
struct OpenUnit {
    key: UnitKey,
    index: u32,
    serial: Option<String>,
    descriptor: DeviceDescriptor,
}

/// The driver over one library: Discovery, Connect and the units open in this process.
pub(crate) struct Driver<L: RtlLibrary> {
    library: L,
    /// Units open in this process (a second Connect is `DeviceBusy`; Discovery reports them from
    /// their descriptor).
    open: Mutex<Vec<OpenUnit>>,
    next_key: AtomicU64,
    /// Whether `LIBUSB_ERROR_ACCESS` at open means "in use by another program" (Windows) rather
    /// than "no permission" (Linux).
    access_means_busy: bool,
    ring: RingSize,
}

impl<L: RtlLibrary> Driver<L> {
    pub(crate) fn new(library: L, access_means_busy: bool) -> Self {
        Self::with_ring(library, access_means_busy, RingSize::default())
    }

    pub(crate) fn with_ring(library: L, access_means_busy: bool, ring: RingSize) -> Self {
        Self {
            library,
            open: Mutex::new(Vec::new()),
            next_key: AtomicU64::new(1),
            access_means_busy,
            ring,
        }
    }

    fn open_units(&self) -> MutexGuard<'_, Vec<OpenUnit>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Forgets a unit closed by its device.
    pub(crate) fn release(&self, key: UnitKey) {
        self.open_units().retain(|u| u.key != key);
    }

    fn descriptor(index: u32, identity: &Identity) -> DeviceDescriptor {
        DeviceDescriptor {
            driver: DriverId::RtlSdr,
            manufacturer: identity.manufacturer(),
            model: identity.model_name(),
            serial: identity.serial(),
            path: path_of(index),
            simulated: false,
        }
    }

    /// The strings of every unit the library lists, `None` where they cannot be read.
    fn listing(&self) -> Vec<Option<UsbStrings>> {
        (0..self.library.device_count())
            .map(|index| self.library.usb_strings(index).ok())
            .collect()
    }

    /// The descriptor of a listed unit open in this process, if it is one.
    fn open_descriptor(
        &self,
        index: u32,
        strings: Option<&UsbStrings>,
    ) -> Option<DeviceDescriptor> {
        let open = self.open_units();
        open.iter()
            .find(|u| {
                u.index == index
                    && strings.is_none_or(|s| u.serial.as_deref().unwrap_or("") == s.serial)
            })
            .map(|u| u.descriptor.clone())
    }

    /// Discovery: every unit the library lists, named by its USB strings (read without opening
    /// it for streaming); a unit open in this process is reported from its descriptor, a unit whose
    /// strings cannot be read as unidentified. The library offers no error to report here: a
    /// failed enumeration lists no unit.
    pub(crate) fn discover(&self) -> Vec<DeviceDescriptor> {
        self.listing()
            .into_iter()
            .enumerate()
            .map(|(index, strings)| {
                let index = u32::try_from(index).unwrap_or(u32::MAX);
                self.open_descriptor(index, strings.as_ref())
                    .unwrap_or_else(|| Self::descriptor(index, &Identity::listed(strings)))
            })
            .collect()
    }

    /// The library index of the unit a descriptor names now: by its serial when the descriptor
    /// has one (the index of the descriptor breaks a tie between equal serials), else by the index.
    fn resolve(&self, descriptor: &DeviceDescriptor) -> Result<u32, SdrHalError> {
        let path_index = index_of(&descriptor.path).ok_or(SdrHalError::DeviceNotFound)?;
        let listing = self.listing();
        let count = u32::try_from(listing.len()).unwrap_or(u32::MAX);
        let serial = descriptor
            .serial
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let Some(serial) = serial else {
            return if path_index < count {
                Ok(path_index)
            } else {
                Err(SdrHalError::DeviceNotFound)
            };
        };
        let (open, open_with_serial): (Vec<u32>, bool) = {
            let units = self.open_units();
            (
                units.iter().map(|u| u.index).collect(),
                units.iter().any(|u| u.serial.as_deref() == Some(serial)),
            )
        };
        let matches: Vec<u32> = listing
            .iter()
            .enumerate()
            .filter(|(_, s)| s.as_ref().is_some_and(|s| s.serial == serial))
            .filter_map(|(i, _)| u32::try_from(i).ok())
            .collect();
        if matches.contains(&path_index) {
            return Ok(path_index);
        }
        if let Some(&index) = matches
            .iter()
            .find(|i| !open.contains(i))
            .or(matches.first())
        {
            return Ok(index);
        }
        // Open in this process: on Windows its strings cannot be read while it is open.
        if open_with_serial {
            return Err(SdrHalError::DeviceBusy);
        }
        // Not among the readable units: a unit whose strings cannot be read and that is not open
        // here may be it, held by another program.
        let unreadable_elsewhere = listing
            .iter()
            .enumerate()
            .any(|(i, s)| s.is_none() && u32::try_from(i).is_ok_and(|i| !open.contains(&i)));
        Err(if unreadable_elsewhere {
            SdrHalError::DeviceBusy
        } else {
            SdrHalError::DeviceNotFound
        })
    }

    /// Reads what the open unit reports.
    fn facts(unit: &mut L::Unit) -> Result<(UsbStrings, UnitFacts), LibError> {
        let strings = unit.usb_strings()?;
        let tuner = unit.tuner();
        let gains = unit.tuner_gains()?;
        // A failed EEPROM read claims nothing.
        let bias_tee_forced = unit
            .eeprom_byte(EEPROM_CONFIG_OFFSET)
            .is_ok_and(|b| b & EEPROM_IR_ENDPOINT == 0);
        Ok((
            strings,
            UnitFacts {
                tuner,
                gains,
                bias_tee_forced,
            },
        ))
    }

    /// Connect: finds the unit, opens it, checks that it is the one named, reads its tuner, gain
    /// table and EEPROM flag, puts it in a known state (Bias-T off, AGC off, lowest gain) and
    /// builds its capabilities.
    pub(crate) fn connect(
        this: &Arc<Self>,
        descriptor: &DeviceDescriptor,
    ) -> Result<Box<dyn Device>, SdrHalError> {
        let operation = Operation::Connect;
        if descriptor.driver != DriverId::RtlSdr {
            return Err(SdrHalError::DeviceNotFound);
        }
        let index = this.resolve(descriptor)?;
        if this.open_units().iter().any(|u| u.index == index) {
            return Err(SdrHalError::DeviceBusy);
        }
        let mut unit = match this.library.open(index) {
            Ok(unit) => unit,
            Err(error) => {
                return Err(match error.code {
                    LibCode::Busy => SdrHalError::DeviceBusy,
                    LibCode::Access if this.access_means_busy => SdrHalError::DeviceBusy,
                    // `-1`: no unit at the index any more.
                    LibCode::Failed | LibCode::NoDevice | LibCode::NotFound => {
                        SdrHalError::DeviceNotFound
                    }
                    _ => library_error(operation, error),
                });
            }
        };
        // On any failure below, dropping `unit` closes it.
        let (strings, facts) = Self::facts(&mut unit).map_err(|e| library_error(operation, e))?;
        if let Some(wanted) = descriptor.serial.as_deref().map(str::trim)
            && !wanted.is_empty()
            && wanted != strings.serial
        {
            // The units moved between the listing and the open.
            return Err(SdrHalError::DeviceNotFound);
        }
        let gain = initialize(&mut unit, &facts).map_err(|e| library_error(operation, e))?;
        let identity = Identity {
            strings: Some(strings),
            tuner: Some(facts.tuner),
            bias_tee_forced: facts.bias_tee_forced,
        };
        let descriptor = Self::descriptor(index, &identity);
        let key = this.next_key.fetch_add(1, Ordering::Relaxed);
        {
            let mut open = this.open_units();
            if open.iter().any(|u| u.index == index) {
                return Err(SdrHalError::DeviceBusy);
            }
            open.push(OpenUnit {
                key,
                index,
                serial: identity.serial(),
                descriptor: descriptor.clone(),
            });
        }
        Ok(Box::new(RtlDevice::new(
            Arc::clone(this),
            key,
            unit,
            descriptor,
            facts,
            gain,
            this.ring,
        )))
    }
}
