// SPDX-License-Identifier: GPL-3.0-or-later

//! Simulated driver. Compiled only with the `driver-simulated` feature.
//!
//! No native library and therefore no `ffi` module: pure Rust, for tests and demonstration. A
//! process-wide bench holds the simulated units; Discovery lists them and Connect opens one
//! exclusively. Every unit is flagged as simulated and says so in its manufacturer and model.
//! Units, signal generator, pacing, profiles and fault injection:
//! `docs/modules/swr-sdr-hal.md#simulated-driver`.

mod device;
mod faults;
mod generator;
mod profiles;
mod stream;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::thread;

pub use faults::FaultControl;
pub use generator::{SignalConfig, Sweep, Tone};
pub use profiles::Profile;

use crate::contract::{Device, DeviceDescriptor, DriverEntryPoint, Hertz};
use crate::error::SdrHalError;
use crate::registry::DriverId;

use device::SimulatedDevice;
use faults::FaultState;

/// Entry point handed to the registry.
pub(crate) const ENTRY_POINT: Option<DriverEntryPoint> = Some(DRIVER_ENTRY_POINT);

/// Manufacturer text of every simulated unit.
pub const MANUFACTURER: &str = "SatWebReceiver (simulated)";
/// Prefix of the connection path of every simulated unit.
pub const PATH_PREFIX: &str = "simulated:";
/// Identifier of the unit present by default.
pub const DEMO_UNIT: &str = "demo";

/// How a simulated stream delivers its samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pacing {
    /// At the configured sample rate by the monotonic clock. A reader that falls behind loses the
    /// samples beyond half a second (at least 65 536 samples), counted as sample loss.
    RealTime,
    /// As fast as the reader reads: every read fills its whole buffer at once (tests).
    Unpaced,
}

/// A simulated unit to place on the bench.
#[derive(Clone, Debug, PartialEq)]
pub struct SimulatedUnit {
    /// Identifier, unique on the bench: ASCII letters, digits, `-` and `_`.
    pub id: String,
    /// Capability profile.
    pub profile: Profile,
    /// Signal the unit receives.
    pub signal: SignalConfig,
    /// Pacing of its streams.
    pub pacing: Pacing,
}

impl SimulatedUnit {
    /// A unit with the default signal (noise floor only) and real-time pacing.
    #[must_use]
    pub fn new(id: &str, profile: Profile) -> Self {
        Self {
            id: id.to_owned(),
            profile,
            signal: SignalConfig::default(),
            pacing: Pacing::RealTime,
        }
    }
}

/// A unit placed on the bench: its descriptor and its fault control.
#[derive(Clone, Debug)]
pub struct InstalledUnit {
    descriptor: DeviceDescriptor,
    faults: FaultControl,
}

impl InstalledUnit {
    /// The descriptor Discovery reports for the unit.
    #[must_use]
    pub fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    /// Fault injection of the unit (test control, not part of the contract).
    #[must_use]
    pub fn faults(&self) -> &FaultControl {
        &self.faults
    }
}

pub(crate) struct Unit {
    descriptor: DeviceDescriptor,
    profile: Profile,
    signal: SignalConfig,
    pacing: Pacing,
    faults: Arc<FaultState>,
    open: AtomicBool,
}

fn descriptor_of(id: &str, profile: Profile) -> DeviceDescriptor {
    DeviceDescriptor {
        driver: DriverId::Simulated,
        manufacturer: MANUFACTURER.to_owned(),
        model: format!("Simulated SDR, {} profile", profile.as_str()),
        serial: Some(format!("SIM-{id}")),
        path: format!("{PATH_PREFIX}{id}"),
        simulated: true,
    }
}

fn unit_of(unit: SimulatedUnit) -> Arc<Unit> {
    Arc::new(Unit {
        descriptor: descriptor_of(&unit.id, unit.profile),
        profile: unit.profile,
        signal: unit.signal,
        pacing: unit.pacing,
        faults: Arc::new(FaultState::default()),
        open: AtomicBool::new(false),
    })
}

/// The unit present by default: full profile, real time, two tones over a noise floor
/// (demonstration data).
fn demo_unit() -> SimulatedUnit {
    SimulatedUnit {
        signal: SignalConfig {
            tones: vec![
                Tone {
                    frequency: Hertz(137_125_000),
                    level_dbfs: -30.0,
                },
                Tone {
                    frequency: Hertz(137_912_500),
                    level_dbfs: -40.0,
                },
            ],
            noise_dbfs: Some(-60.0),
            seed: 1,
            sweep: None,
        },
        ..SimulatedUnit::new(DEMO_UNIT, Profile::Full)
    }
}

static BENCH: LazyLock<Mutex<Vec<Arc<Unit>>>> =
    LazyLock::new(|| Mutex::new(vec![unit_of(demo_unit())]));

fn bench() -> MutexGuard<'static, Vec<Arc<Unit>>> {
    BENCH.lock().unwrap_or_else(PoisonError::into_inner)
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Places a unit on the bench. `None` when the identifier is invalid or already in use.
#[must_use]
pub fn install(unit: SimulatedUnit) -> Option<InstalledUnit> {
    if !valid_id(&unit.id) {
        return None;
    }
    let unit = unit_of(unit);
    let mut bench = bench();
    if bench
        .iter()
        .any(|u| u.descriptor.path == unit.descriptor.path)
    {
        return None;
    }
    let installed = InstalledUnit {
        descriptor: unit.descriptor.clone(),
        faults: FaultControl(Arc::clone(&unit.faults)),
    };
    bench.push(unit);
    Some(installed)
}

/// Removes a unit from the bench; an open device of that unit keeps working until dropped.
/// Returns whether the unit was on the bench.
#[allow(clippy::must_use_candidate)] // removing is the purpose; the result is informative
pub fn uninstall(descriptor: &DeviceDescriptor) -> bool {
    let mut bench = bench();
    let before = bench.len();
    bench.retain(|u| u.descriptor.path != descriptor.path);
    bench.len() != before
}

/// The fault control of a unit on the bench.
#[must_use]
pub fn faults(descriptor: &DeviceDescriptor) -> Option<FaultControl> {
    bench()
        .iter()
        .find(|u| u.descriptor.path == descriptor.path)
        .map(|u| FaultControl(Arc::clone(&u.faults)))
}

/// Entry point of the simulated driver as the registry gives it: validated by the HAL.
#[must_use]
pub const fn entry_point() -> DriverEntryPoint {
    DRIVER_ENTRY_POINT.validated()
}

/// The driver's own entry point, without the validation of the HAL.
const DRIVER_ENTRY_POINT: DriverEntryPoint = DriverEntryPoint::new(discover, connect);

#[allow(clippy::unnecessary_wraps)] // the signature is the contract's `DiscoverFn`
fn discover() -> Result<Vec<DeviceDescriptor>, SdrHalError> {
    Ok(bench().iter().map(|u| u.descriptor.clone()).collect())
}

fn connect(descriptor: &DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError> {
    if descriptor.driver != DriverId::Simulated {
        return Err(SdrHalError::DeviceNotFound);
    }
    let unit = bench()
        .iter()
        .find(|u| u.descriptor.path == descriptor.path)
        .cloned()
        .ok_or(SdrHalError::DeviceNotFound)?;
    let delay = unit.faults.open_delay();
    if !delay.is_zero() {
        thread::sleep(delay);
    }
    if unit.faults.permission_denied.load(Ordering::Acquire) {
        return Err(SdrHalError::PermissionDenied);
    }
    if unit.faults.busy_on_open.load(Ordering::Acquire)
        || unit
            .open
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
    {
        return Err(SdrHalError::DeviceBusy);
    }
    // The unit is plugged in again for this connection.
    unit.faults.lost.store(false, Ordering::Release);
    Ok(Box::new(SimulatedDevice::new(unit)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_checked() {
        assert!(valid_id("unit-1_a"));
        assert!(!valid_id(""));
        assert!(!valid_id("a b"));
        assert!(!valid_id("é"));
        assert!(!valid_id(&"x".repeat(65)));
    }

    #[test]
    fn descriptors_say_they_are_simulated() {
        let d = descriptor_of("x", Profile::Minimal);
        assert!(d.simulated);
        assert_eq!(d.path, "simulated:x");
        assert!(d.manufacturer.contains("simulated"));
        assert!(d.model.contains("Simulated") && d.model.contains("minimal"));
    }
}
