// SPDX-License-Identifier: GPL-3.0-or-later

//! Airspy driver over libairspy, for the Airspy R0/R2 (task 041) and the Airspy Mini (task 042). Compiled with the
//! `driver-airspy` feature, and for this crate's tests against the mock of the library seam.
//!
//! - `library`: the seam (the calls the driver uses, with Rust types);
//! - `ffi`: the native implementation of the seam, the only place for `unsafe` (feature only);
//! - `mock`: the test implementation (tests only);
//! - `model`, `capabilities`: identification and capabilities from what the unit reports;
//! - `device`: the control operations; `stream`: callback, bounded ring and reader.
//!
//! Rules: `docs/modules/swr-sdr-hal.md`; device facts and sources: `docs/hardware/airspy.md`.

// Without the feature the module is compiled for this crate's tests only, where the items that
// only the native entry point reaches are unused.
#![cfg_attr(not(feature = "driver-airspy"), allow(dead_code))]

mod capabilities;
mod device;
#[cfg(feature = "driver-airspy")]
mod ffi;
mod library;
#[cfg(test)]
mod mock;
mod model;
mod stream;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::contract::{Device, DeviceDescriptor, DriverEntryPoint, Operation};
use crate::error::SdrHalError;
use crate::registry::DriverId;

use device::{AirspyDevice, RingSize, initialize};
use library::{AirspyLibrary, AirspyUnit, LibCode, LibError};
use model::{Identity, UNIDENTIFIED_MANUFACTURER, UNIDENTIFIED_MODEL, identify};

/// Entry point handed to the registry (feature `driver-airspy`): the native library.
#[cfg(feature = "driver-airspy")]
pub(crate) const ENTRY_POINT: Option<DriverEntryPoint> =
    Some(DriverEntryPoint::new(native::discover, native::connect));

/// Without the feature the module is compiled for tests only and gives no entry point.
#[cfg(not(feature = "driver-airspy"))]
#[allow(dead_code)]
pub(crate) const ENTRY_POINT: Option<DriverEntryPoint> = None;

#[cfg(feature = "driver-airspy")]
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
pub(crate) fn library_error(operation: Operation, error: LibError) -> SdrHalError {
    SdrHalError::LibraryError {
        operation,
        code: error.code.as_str(),
        context: error.to_string(),
    }
}

/// Connection path of a unit.
fn path_of(serial: u64) -> String {
    format!("airspy:{serial:016X}")
}

/// Serial number text of a unit (as `airspy_info` prints it, without the prefix).
fn serial_text(serial: u64) -> String {
    format!("{serial:016X}")
}

/// Serial number from a descriptor of this driver.
fn serial_of(descriptor: &DeviceDescriptor) -> Option<u64> {
    let text = descriptor.path.strip_prefix("airspy:")?;
    u64::from_str_radix(text, 16).ok()
}

/// The driver over one library: Discovery, Connect and the units open in this process.
pub(crate) struct Driver<L: AirspyLibrary> {
    library: L,
    /// Units open in this process, with their descriptor (Discovery reports them without
    /// reopening them; a second Connect is `DeviceBusy`).
    open: Mutex<BTreeMap<u64, DeviceDescriptor>>,
    /// Serials this process has listed or opened and has not seen lost. Where the library omits a
    /// unit another program holds (Windows), such a serial that stops being listed is in use
    /// elsewhere, not unplugged.
    known: Mutex<std::collections::BTreeSet<u64>>,
    ring: RingSize,
}

impl<L: AirspyLibrary> Driver<L> {
    pub(crate) fn new(library: L) -> Self {
        Self::with_ring(library, RingSize::default())
    }

    pub(crate) fn with_ring(library: L, ring: RingSize) -> Self {
        Self {
            library,
            open: Mutex::new(BTreeMap::new()),
            known: Mutex::new(std::collections::BTreeSet::new()),
            ring,
        }
    }

    fn known_units(&self) -> std::sync::MutexGuard<'_, std::collections::BTreeSet<u64>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn open_units(&self) -> std::sync::MutexGuard<'_, BTreeMap<u64, DeviceDescriptor>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Forgets a unit closed by its device.
    pub(crate) fn release(&self, serial: u64, lost: bool) {
        self.open_units().remove(&serial);
        if lost {
            // The unit went away while open: a later "not found" is an unplugged unit.
            self.known_units().remove(&serial);
        }
    }

    fn descriptor(serial: u64, identity: Option<&Identity>) -> DeviceDescriptor {
        let (manufacturer, model) = identity.map_or_else(
            || {
                (
                    UNIDENTIFIED_MANUFACTURER.to_owned(),
                    UNIDENTIFIED_MODEL.to_owned(),
                )
            },
            |id| (id.manufacturer(), id.model_name()),
        );
        DeviceDescriptor {
            driver: DriverId::Airspy,
            manufacturer,
            model,
            serial: Some(serial_text(serial)),
            path: path_of(serial),
            simulated: false,
        }
    }

    /// Reads the identification of an open unit.
    fn identify(unit: &mut L::Unit) -> Result<Identity, LibError> {
        let board_id = unit.board_id()?;
        let board_name = unit.board_name(board_id);
        let firmware = unit.firmware_version()?;
        Ok(identify(board_id, &board_name, &firmware))
    }

    fn list(&self, operation: Operation) -> Result<Vec<u64>, SdrHalError> {
        self.library
            .list_serials()
            .map_err(|error| match error.code {
                // The library could not initialize libusb: the driver cannot operate.
                LibCode::Usb => SdrHalError::DriverUnavailable,
                _ => library_error(operation, error),
            })
    }

    /// Discovery: the serials the library lists, each identified by a brief open (a unit open in
    /// this process is reported from its descriptor, a unit open elsewhere as unidentified).
    pub(crate) fn discover(&self) -> Result<Vec<DeviceDescriptor>, SdrHalError> {
        let mut serials = self.list(Operation::Discovery)?;
        serials.sort_unstable();
        serials.dedup();
        self.known_units().extend(serials.iter().copied());
        let mut found = Vec::with_capacity(serials.len());
        for serial in serials {
            if let Some(descriptor) = self.open_units().get(&serial) {
                found.push(descriptor.clone());
                continue;
            }
            let identity = match self.library.open(serial) {
                Ok(mut unit) => Self::identify(&mut unit).ok(),
                Err(_) => None,
            };
            found.push(Self::descriptor(serial, identity.as_ref()));
        }
        Ok(found)
    }

    /// Connect: opens the unit, reads its identification and sample rates, switches its RF bias
    /// and AGC off and its stages to 0, and builds its capabilities.
    pub(crate) fn connect(
        this: &Arc<Self>,
        descriptor: &DeviceDescriptor,
    ) -> Result<Box<dyn Device>, SdrHalError> {
        let operation = Operation::Connect;
        let serial = match serial_of(descriptor) {
            Some(serial) if descriptor.driver == DriverId::Airspy => serial,
            _ => return Err(SdrHalError::DeviceNotFound),
        };
        if this.open_units().contains_key(&serial) {
            return Err(SdrHalError::DeviceBusy);
        }
        let mut unit = match this.library.open(serial) {
            Ok(unit) => unit,
            Err(error) if error.code == LibCode::NotFound => {
                // The library skips a unit it cannot claim: still listed means in use elsewhere.
                // Windows also drops such a unit from the list, so a serial seen earlier in this
                // process and not lost while open is taken as in use elsewhere too.
                let listed = this
                    .library
                    .list_serials()
                    .is_ok_and(|serials| serials.contains(&serial));
                let seen_before = this.known_units().contains(&serial);
                return Err(if listed || seen_before {
                    SdrHalError::DeviceBusy
                } else {
                    SdrHalError::DeviceNotFound
                });
            }
            Err(error) if error.code == LibCode::Busy => return Err(SdrHalError::DeviceBusy),
            Err(error) => return Err(library_error(operation, error)),
        };
        // On any failure below, dropping `unit` closes it.
        let identity = Self::identify(&mut unit).map_err(|e| library_error(operation, e))?;
        let rates = unit
            .sample_rates()
            .map_err(|e| library_error(operation, e))?;
        initialize(&mut unit).map_err(|e| library_error(operation, e))?;
        let capabilities = capabilities::build(&identity, &rates);
        let descriptor = Self::descriptor(serial, Some(&identity));
        {
            let mut open = this.open_units();
            if open.contains_key(&serial) {
                return Err(SdrHalError::DeviceBusy);
            }
            open.insert(serial, descriptor.clone());
        }
        this.known_units().insert(serial);
        Ok(Box::new(AirspyDevice::new(
            Arc::clone(this),
            serial,
            unit,
            descriptor,
            capabilities,
            identity.firmware_limitations(),
            this.ring,
        )))
    }
}
