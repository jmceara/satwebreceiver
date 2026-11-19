// SPDX-License-Identifier: GPL-3.0-or-later

//! The settings that may change while a pipeline instance reads a device
//! ([ADR-029](../../../../docs/architecture/decisions/ADR-029-live-gain-of-a-pipeline-owned-device.md)):
//! the gain, the AGC and the Bias-T, each only when the driver declares it changeable while
//! streaming and the unit has the feature; the gain only while the AGC is off. Frequency, sample
//! rate and bandwidth stay refused. A station rule of the control path: the plugin contract, the
//! pipeline and the device manager are not involved, and the change takes the validated path of
//! every other command.

use swr_device::{ConnectionManager, DeviceId};
use swr_sdr_hal::contract::{AgcSetting, Capabilities, DeviceSettings};

/// The field of the gain in the request and in `liveSettings`.
pub(crate) const GAIN: &str = "gain";
/// The field of the AGC.
pub(crate) const AGC: &str = "agc";
/// The field of the Bias-T.
pub(crate) const BIAS_TEE: &str = "biasTee";

/// Why one setting cannot change now on a device a pipeline reads; `None` when it can.
/// `agc_after` is the AGC that will be applied once the request is done (the request's own, or the
/// one applied now).
pub(crate) fn refusal(
    field: &str,
    caps: &Capabilities,
    agc_after: &AgcSetting,
) -> Option<&'static str> {
    let changes = caps.streaming_changes;
    match field {
        GAIN => {
            let gain = &caps.gain;
            if gain.overall.is_none() && gain.stages.is_empty() && gain.presets.is_empty() {
                Some("the receiver has no gain that can be set")
            } else if !changes.gain {
                Some("the receiver does not accept a gain change while it streams")
            } else if *agc_after != AgcSetting::Off {
                Some("the AGC is on and sets the gain itself")
            } else {
                None
            }
        }
        AGC => {
            if caps.agc_modes.is_empty() {
                Some("the receiver has no AGC")
            } else if !changes.agc {
                Some("the receiver does not accept an AGC change while it streams")
            } else {
                None
            }
        }
        BIAS_TEE => {
            if !caps.has_bias_tee() {
                Some("the receiver has no Bias-T that can be switched")
            } else if !changes.bias_tee {
                Some("the receiver does not accept a Bias-T change while it streams")
            } else {
                None
            }
        }
        _ => Some("only the gain, the AGC and the Bias-T can change while a pipeline reads it"),
    }
}

/// The live settings a device a pipeline reads accepts now, from its capabilities and the settings
/// applied: a subset of `gain`, `agc`, `biasTee`, in that order.
pub(crate) fn allowed(caps: &Capabilities, applied: &DeviceSettings) -> Vec<&'static str> {
    [GAIN, AGC, BIAS_TEE]
        .into_iter()
        .filter(|field| refusal(field, caps, &applied.agc).is_none())
        .collect()
}

/// The live settings of an open, configured device, read from what the device manager keeps
/// (never waits for the device); empty when the device is not open, not configured or its
/// capabilities are not known.
pub(crate) fn of_device(connections: &ConnectionManager, id: &DeviceId) -> Vec<&'static str> {
    let Some(snapshot) = connections.status(id) else {
        return Vec::new();
    };
    let Some(applied) = snapshot.settings.as_ref() else {
        return Vec::new();
    };
    connections
        .cached_capabilities(id)
        .map(|cached| allowed(&cached.capabilities, applied))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use swr_sdr_hal::contract::{
        BiasTeeSupport, Decibels, GainModel, Hertz, SampleFormat, SamplesPerSecond, StreamFormat,
        StreamingChanges, ValueRange, ValueSet,
    };

    fn caps(changes: StreamingChanges, agc: bool, bias_tee: bool) -> Capabilities {
        Capabilities {
            revision: 1,
            frequencies: ValueSet::Ranges(vec![ValueRange::continuous(
                Hertz(24_000_000),
                Hertz(1_766_000_000),
            )]),
            sample_rates: ValueSet::List(vec![SamplesPerSecond(2_048_000)]),
            bandwidths: None,
            gain: GainModel {
                stages: Vec::new(),
                overall: Some(ValueSet::List(vec![Decibels(0.0), Decibels(49.6)])),
                presets: Vec::new(),
            },
            agc_modes: if agc {
                vec!["auto".to_owned()]
            } else {
                Vec::new()
            },
            bias_tee: if bias_tee {
                BiasTeeSupport::Supported {
                    readback: false,
                    voltage_mv: None,
                    max_current_ma: None,
                    limitations: Vec::new(),
                }
            } else {
                BiasTeeSupport::Unsupported
            },
            temperature_sensor: false,
            formats: vec![StreamFormat {
                format: SampleFormat::Cu8,
                resolution_bits: Some(8),
            }],
            streaming_changes: changes,
            device_settings: Vec::new(),
        }
    }

    fn all_live() -> StreamingChanges {
        StreamingChanges {
            frequency: true,
            sample_rate: false,
            bandwidth: false,
            gain: true,
            agc: true,
            bias_tee: true,
        }
    }

    fn settings(agc: AgcSetting) -> DeviceSettings {
        DeviceSettings {
            frequency: Hertz(1_694_100_000),
            sample_rate: SamplesPerSecond(2_048_000),
            bandwidth: None,
            gain: swr_sdr_hal::contract::GainMode::Overall(Decibels(20.0)),
            agc,
            bias_tee: false,
            format: SampleFormat::Cu8,
            device_settings: Vec::new(),
        }
    }

    #[test]
    fn a_receiver_that_accepts_all_three_while_streaming_offers_all_three() {
        let caps = caps(all_live(), true, true);
        assert_eq!(
            allowed(&caps, &settings(AgcSetting::Off)),
            [GAIN, AGC, BIAS_TEE]
        );
    }

    #[test]
    fn the_gain_is_not_offered_while_the_agc_is_on() {
        let caps = caps(all_live(), true, true);
        let on = AgcSetting::Mode("auto".to_owned());
        assert_eq!(allowed(&caps, &settings(on.clone())), [AGC, BIAS_TEE]);
        assert!(refusal(GAIN, &caps, &on).unwrap().contains("AGC"));
        // Switching the AGC off in the same request frees the gain.
        assert_eq!(refusal(GAIN, &caps, &AgcSetting::Off), None);
    }

    #[test]
    fn a_feature_the_unit_lacks_is_not_offered() {
        let caps = caps(all_live(), false, false);
        assert_eq!(allowed(&caps, &settings(AgcSetting::Off)), [GAIN]);
        assert!(
            refusal(BIAS_TEE, &caps, &AgcSetting::Off)
                .unwrap()
                .contains("no Bias-T")
        );
        assert!(
            refusal(AGC, &caps, &AgcSetting::Off)
                .unwrap()
                .contains("no AGC")
        );
    }

    #[test]
    fn a_driver_that_refuses_a_change_while_streaming_is_refused() {
        let caps = caps(StreamingChanges::default(), true, true);
        assert!(allowed(&caps, &settings(AgcSetting::Off)).is_empty());
        for field in [GAIN, AGC, BIAS_TEE] {
            assert!(
                refusal(field, &caps, &AgcSetting::Off)
                    .unwrap()
                    .contains("while it streams"),
                "{field}"
            );
        }
    }

    #[test]
    fn every_other_field_is_refused() {
        let caps = caps(all_live(), true, true);
        for field in ["frequencyHz", "sampleRateSps", "bandwidthHz"] {
            assert!(refusal(field, &caps, &AgcSetting::Off).is_some(), "{field}");
        }
    }
}
