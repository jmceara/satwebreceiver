// SPDX-License-Identifier: GPL-3.0-or-later

//! The Bias-T policy of the device manager (`docs/modules/swr-device.md#bias-t-policy`).
//!
//! One policy for every driver, enforced by the device worker, the only code that calls the
//! driver's `set_bias_tee` (the drivers implement the switch, this module decides when it may be
//! used):
//!
//! - **Off by default.** A device is never powered unless the operator decided it: by a command,
//!   or by the `biasTee` value of its entry in the configuration, which only a command writes.
//! - **Commands are checked.** A unit without a controllable Bias-T and a device that is not
//!   connected refuse the command with a reason of their own.
//! - **The reported state is true.** `ReadBack` only when the driver reads the state back from
//!   the unit; otherwise `Commanded`. A device that is not open reports `Unknown`.
//! - **Every change is audited** in the `SDR` category with its origin.
//! - **Released off.** An orderly release and the shutdown switch the Bias-T off.

use swr_core::ErrorClass;
use swr_sdr_hal::SdrHalError;
use swr_sdr_hal::contract::{BiasTeeOrigin, BiasTeeState, BiasTeeSupport, Capabilities, Device};

use crate::identity::DeviceId;

/// Why a Bias-T change was made, written in the audit log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeOrigin {
    /// A command of the operator (`set_bias_tee`, or a `configure` that carries the Bias-T).
    Operator,
    /// The choice kept in the configuration, applied when the device connects. The default
    /// choice, off, is applied the same way.
    Configuration,
    /// The choice re-applied after an automatic reconnection.
    Reconnect,
    /// The release of the device or the shutdown of the application.
    Shutdown,
}

impl ChangeOrigin {
    /// Stable name used in the log: `operator`, `configuration`, `reconnect`, `shutdown`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Operator => "operator",
            Self::Configuration => "configuration",
            Self::Reconnect => "reconnect",
            Self::Shutdown => "shutdown",
        }
    }
}

/// What the unit's Bias-T can do and where its limits lie, as the driver declares them from the
/// hardware documents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BiasTeeLimits {
    /// Whether the driver reads the state back from the unit; otherwise the state reported is the
    /// last one commanded.
    pub readback: bool,
    /// Output voltage in millivolts, when documented.
    pub voltage_mv: Option<u32>,
    /// Maximum output current in milliamperes, when documented.
    pub max_current_ma: Option<u32>,
    /// Other limitations (port, shared supply, connected antennas), as fixed English sentences.
    pub limitations: Vec<String>,
}

/// Bias-T support of a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BiasTeeCapability {
    /// The unit has a controllable Bias-T.
    Supported(BiasTeeLimits),
    /// The unit has no Bias-T that can be controlled.
    Unsupported,
    /// Not known now: the device is not open (never connected, being reconnected, lost).
    Unknown,
}

impl BiasTeeCapability {
    /// The support the capabilities of an open device declare.
    #[must_use]
    pub fn of(capabilities: &Capabilities) -> Self {
        match &capabilities.bias_tee {
            BiasTeeSupport::Unsupported => Self::Unsupported,
            BiasTeeSupport::Supported {
                readback,
                voltage_mv,
                max_current_ma,
                limitations,
            } => Self::Supported(BiasTeeLimits {
                readback: *readback,
                voltage_mv: *voltage_mv,
                max_current_ma: *max_current_ma,
                limitations: limitations.clone(),
            }),
        }
    }

    /// Stable name: `supported`, `unsupported`, `unknown`.
    #[must_use]
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Supported(_) => "supported",
            Self::Unsupported => "unsupported",
            Self::Unknown => "unknown",
        }
    }
}

/// Where a reported Bias-T state comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provenance {
    /// Read back from the unit by the driver.
    ReadBack,
    /// The last state commanded; the unit cannot report it. Never presented as a measurement.
    Commanded,
}

impl Provenance {
    /// Stable name: `read_back`, `commanded`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ReadBack => "read_back",
            Self::Commanded => "commanded",
        }
    }
}

/// The Bias-T state of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiasTeeReading {
    /// The unit has no Bias-T: there is no state.
    Absent,
    /// The state is not known: the device is not open.
    Unknown,
    /// The state of the open device and where it comes from.
    Known {
        /// Whether the Bias-T is powered.
        enabled: bool,
        /// Where the state comes from.
        provenance: Provenance,
    },
}

/// What the manager reports of the Bias-T of a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BiasTeeStatus {
    /// Support and limits of the unit.
    pub capability: BiasTeeCapability,
    /// The state, with its provenance.
    pub reading: BiasTeeReading,
    /// The operator's choice kept in the configuration, applied when the device connects and
    /// reconnects. `false` unless the operator switched the Bias-T on.
    pub choice: bool,
}

impl BiasTeeStatus {
    /// A device that is not open: nothing is known of its Bias-T.
    #[must_use]
    pub fn unknown(choice: bool) -> Self {
        Self {
            capability: BiasTeeCapability::Unknown,
            reading: BiasTeeReading::Unknown,
            choice,
        }
    }

    /// The status of an open device from its capabilities and the status the driver reports.
    /// A state is `ReadBack` only when the capabilities say the driver reads it back **and** the
    /// driver says it did; any other state is `Commanded`.
    #[must_use]
    pub fn of_open(
        capabilities: &Capabilities,
        reported: Option<BiasTeeState>,
        choice: bool,
    ) -> Self {
        let capability = BiasTeeCapability::of(capabilities);
        let reading = match (&capability, reported) {
            (BiasTeeCapability::Unsupported, _) => BiasTeeReading::Absent,
            (BiasTeeCapability::Unknown, _) | (BiasTeeCapability::Supported(_), None) => {
                BiasTeeReading::Unknown
            }
            (BiasTeeCapability::Supported(limits), Some(state)) => BiasTeeReading::Known {
                enabled: state.enabled,
                provenance: if limits.readback && state.origin == BiasTeeOrigin::ReadBack {
                    Provenance::ReadBack
                } else {
                    Provenance::Commanded
                },
            },
        };
        Self {
            capability,
            reading,
            choice,
        }
    }
}

/// Why a Bias-T command was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiasTeeRefusal {
    /// The unit has no controllable Bias-T (switching it off is refused too).
    Unsupported,
    /// The device is owned but not open (being reconnected): its Bias-T is not known, nothing is
    /// commanded blindly.
    Unknown,
    /// The device is not connected.
    NotConnected,
}

impl BiasTeeRefusal {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::Unsupported => "device.bias_tee_unsupported",
            Self::Unknown => "device.bias_tee_unknown",
            Self::NotConnected => "device.bias_tee_not_connected",
        }
    }

    /// Class, the only thing the API maps to a status.
    #[must_use]
    pub fn class(self) -> ErrorClass {
        match self {
            Self::Unsupported => ErrorClass::Unsupported,
            Self::Unknown => ErrorClass::TemporarilyUnavailable,
            Self::NotConnected => ErrorClass::Conflict,
        }
    }

    /// The reason, in a sentence that is safe to show.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::Unsupported => "This SDR device has no Bias-T that can be controlled.",
            Self::Unknown => {
                "The Bias-T of this SDR device is not known now: the device is being reconnected."
            }
            Self::NotConnected => "The Bias-T cannot be changed: the SDR device is not connected.",
        }
    }
}

/// The checks of the policy on a command to an open device: `enabled` is what is asked, `strict`
/// when even an off command needs a Bias-T (`set_bias_tee`; a complete `configure` that keeps the
/// Bias-T off is fine on a unit without one).
pub(crate) fn check_command(
    capabilities: &Capabilities,
    enabled: bool,
    strict: bool,
) -> Result<(), BiasTeeRefusal> {
    match BiasTeeCapability::of(capabilities) {
        BiasTeeCapability::Supported(_) => Ok(()),
        BiasTeeCapability::Unsupported if !strict && !enabled => Ok(()),
        BiasTeeCapability::Unsupported => Err(BiasTeeRefusal::Unsupported),
        BiasTeeCapability::Unknown => Err(BiasTeeRefusal::Unknown),
    }
}

/// The policy state of one device, kept by its worker.
#[derive(Debug)]
pub(crate) struct BiasTeePolicy {
    /// The operator's choice: what the configuration holds and what a connect applies.
    choice: bool,
}

impl BiasTeePolicy {
    /// The policy of a device whose configuration holds `choice`.
    pub(crate) fn new(choice: bool) -> Self {
        Self { choice }
    }

    /// The operator's choice.
    pub(crate) fn choice(&self) -> bool {
        self.choice
    }

    /// Records the operator's choice after a command succeeded; `true` when it changed (and is
    /// therefore to be stored).
    pub(crate) fn choose(&mut self, enabled: bool) -> bool {
        let changed = self.choice != enabled;
        self.choice = enabled;
        changed
    }

    /// Applies the choice to a device that was just opened or opened again: off by default,
    /// on only when the operator chose it. A failure is logged and never fails the connection:
    /// the device is then used as the driver reports it.
    pub(crate) fn apply_choice(
        &self,
        id: &DeviceId,
        device: &mut dyn Device,
        origin: ChangeOrigin,
    ) {
        if !device.capabilities().has_bias_tee() {
            if self.choice {
                tracing::warn!(
                    category = "SDR",
                    device = id.as_str(),
                    origin = origin.as_str(),
                    "the stored Bias-T choice is ignored: this SDR device has no Bias-T"
                );
            }
            return;
        }
        match device.set_bias_tee(self.choice) {
            Ok(enabled) => audit(id, origin, enabled, device),
            // A unit that is not configured yet cannot take the command: it opens with its
            // Bias-T off (the drivers' obligation), and its first `configure` carries the flag.
            Err(SdrHalError::InvalidState { .. }) if !self.choice => {
                tracing::debug!(
                    category = "SDR",
                    device = id.as_str(),
                    origin = origin.as_str(),
                    "the Bias-T is left as the driver opened it: the device is not configured"
                );
            }
            Err(error) => tracing::warn!(
                category = "SDR",
                device = id.as_str(),
                origin = origin.as_str(),
                code = error.code(),
                "the Bias-T choice was not applied: {error}"
            ),
        }
    }
}

/// Switches the Bias-T off before the device is released, when the unit reports it on. The
/// stream is stopped before (a unit may refuse the change while streaming).
pub(crate) fn release(id: &DeviceId, device: &mut dyn Device) {
    let on = device.capabilities().has_bias_tee()
        && device.status().bias_tee.is_some_and(|state| state.enabled);
    if !on {
        return;
    }
    match device.set_bias_tee(false) {
        Ok(enabled) => audit(id, ChangeOrigin::Shutdown, enabled, device),
        Err(error) => tracing::error!(
            category = "SDR",
            device = id.as_str(),
            origin = ChangeOrigin::Shutdown.as_str(),
            code = error.code(),
            "the Bias-T could not be switched off before the release: {error}"
        ),
    }
}

/// Writes one audit entry of a Bias-T change that was applied; the provenance is the one a status
/// would carry.
pub(crate) fn audit(id: &DeviceId, origin: ChangeOrigin, enabled: bool, device: &dyn Device) {
    let provenance = match BiasTeeStatus::of_open(
        device.capabilities(),
        device.status().bias_tee,
        false,
    )
    .reading
    {
        BiasTeeReading::Known { provenance, .. } => provenance.as_str(),
        BiasTeeReading::Absent | BiasTeeReading::Unknown => "unknown",
    };
    tracing::info!(
        category = "SDR",
        device = id.as_str(),
        origin = origin.as_str(),
        enabled,
        provenance,
        "Bias-T switched {}",
        if enabled { "on" } else { "off" }
    );
}

/// Writes the audit entry of a refused command.
pub(crate) fn audit_refusal(
    id: &DeviceId,
    origin: ChangeOrigin,
    enabled: bool,
    refusal: BiasTeeRefusal,
) {
    tracing::warn!(
        category = "SDR",
        device = id.as_str(),
        origin = origin.as_str(),
        enabled,
        code = refusal.code(),
        "Bias-T command refused: {}",
        refusal.message()
    );
}

#[cfg(test)]
mod tests {
    use swr_core::SampleFormat;
    use swr_sdr_hal::contract::{
        GainModel, Hertz, SamplesPerSecond, StreamFormat, StreamingChanges, ValueRange, ValueSet,
    };

    use super::*;

    fn capabilities(support: BiasTeeSupport) -> Capabilities {
        Capabilities {
            revision: 1,
            frequencies: ValueSet::Ranges(vec![ValueRange::continuous(Hertz(1), Hertz(2))]),
            sample_rates: ValueSet::List(vec![SamplesPerSecond(1)]),
            bandwidths: None,
            gain: GainModel::default(),
            agc_modes: Vec::new(),
            bias_tee: support,
            temperature_sensor: false,
            formats: vec![StreamFormat {
                format: SampleFormat::Cu8,
                resolution_bits: Some(8),
            }],
            streaming_changes: StreamingChanges::default(),
            device_settings: Vec::new(),
        }
    }

    fn supported(readback: bool) -> BiasTeeSupport {
        BiasTeeSupport::Supported {
            readback,
            voltage_mv: Some(4500),
            max_current_ma: Some(50),
            limitations: vec!["Shared with the other port.".to_owned()],
        }
    }

    fn state(enabled: bool, origin: BiasTeeOrigin) -> BiasTeeState {
        BiasTeeState { enabled, origin }
    }

    #[test]
    fn the_capability_carries_the_limits_of_the_driver() {
        let BiasTeeCapability::Supported(limits) =
            BiasTeeCapability::of(&capabilities(supported(true)))
        else {
            panic!("supported expected");
        };
        assert!(limits.readback);
        assert_eq!(limits.voltage_mv, Some(4500));
        assert_eq!(limits.max_current_ma, Some(50));
        assert_eq!(limits.limitations, ["Shared with the other port."]);
        assert_eq!(
            BiasTeeCapability::of(&capabilities(BiasTeeSupport::Unsupported)),
            BiasTeeCapability::Unsupported
        );
    }

    #[test]
    fn a_state_is_read_back_only_when_both_the_capability_and_the_driver_say_so() {
        let read = |readback, origin| {
            BiasTeeStatus::of_open(
                &capabilities(supported(readback)),
                Some(state(true, origin)),
                false,
            )
            .reading
        };
        let known = |provenance| BiasTeeReading::Known {
            enabled: true,
            provenance,
        };
        assert_eq!(
            read(true, BiasTeeOrigin::ReadBack),
            known(Provenance::ReadBack)
        );
        // The driver cannot read the unit: whatever it says, it is the commanded state.
        assert_eq!(
            read(false, BiasTeeOrigin::ReadBack),
            known(Provenance::Commanded)
        );
        assert_eq!(
            read(false, BiasTeeOrigin::LastCommanded),
            known(Provenance::Commanded)
        );
        assert_eq!(
            read(true, BiasTeeOrigin::LastCommanded),
            known(Provenance::Commanded)
        );
    }

    #[test]
    fn a_unit_without_bias_tee_has_no_state_and_a_closed_device_has_an_unknown_one() {
        let status =
            BiasTeeStatus::of_open(&capabilities(BiasTeeSupport::Unsupported), None, false);
        assert_eq!(status.capability, BiasTeeCapability::Unsupported);
        assert_eq!(status.reading, BiasTeeReading::Absent);
        let closed = BiasTeeStatus::unknown(true);
        assert_eq!(closed.capability, BiasTeeCapability::Unknown);
        assert_eq!(closed.reading, BiasTeeReading::Unknown);
        assert!(closed.choice);
        // A supported unit whose driver reports no state does not get one invented.
        let silent = BiasTeeStatus::of_open(&capabilities(supported(true)), None, false);
        assert_eq!(silent.reading, BiasTeeReading::Unknown);
    }

    #[test]
    fn commands_are_checked_against_the_capability() {
        let with = capabilities(supported(true));
        let without = capabilities(BiasTeeSupport::Unsupported);
        assert_eq!(check_command(&with, true, true), Ok(()));
        assert_eq!(check_command(&with, false, true), Ok(()));
        assert_eq!(
            check_command(&without, true, true),
            Err(BiasTeeRefusal::Unsupported)
        );
        // Off is refused too when the command is a Bias-T command…
        assert_eq!(
            check_command(&without, false, true),
            Err(BiasTeeRefusal::Unsupported)
        );
        // …but a complete configuration that keeps it off is not a Bias-T command.
        assert_eq!(check_command(&without, false, false), Ok(()));
        assert_eq!(
            check_command(&without, true, false),
            Err(BiasTeeRefusal::Unsupported)
        );
    }

    #[test]
    fn every_refusal_has_its_own_namespaced_code_class_and_reason() {
        for refusal in [
            BiasTeeRefusal::Unsupported,
            BiasTeeRefusal::Unknown,
            BiasTeeRefusal::NotConnected,
        ] {
            assert!(swr_core::is_valid_code("device", refusal.code()));
            assert_ne!(refusal.message(), "");
        }
        assert_eq!(BiasTeeRefusal::Unsupported.class(), ErrorClass::Unsupported);
        assert_eq!(
            BiasTeeRefusal::Unknown.class(),
            ErrorClass::TemporarilyUnavailable
        );
        assert_eq!(BiasTeeRefusal::NotConnected.class(), ErrorClass::Conflict);
    }

    #[test]
    fn the_choice_is_off_until_chosen_and_reports_its_changes() {
        let mut policy = BiasTeePolicy::new(false);
        assert!(!policy.choice());
        assert!(policy.choose(true));
        assert!(!policy.choose(true));
        assert!(policy.choice());
        assert!(policy.choose(false));
    }

    #[test]
    fn origins_have_stable_names() {
        let names: Vec<&str> = [
            ChangeOrigin::Operator,
            ChangeOrigin::Configuration,
            ChangeOrigin::Reconnect,
            ChangeOrigin::Shutdown,
        ]
        .iter()
        .map(|o| o.as_str())
        .collect();
        assert_eq!(
            names,
            ["operator", "configuration", "reconnect", "shutdown"]
        );
    }
}
