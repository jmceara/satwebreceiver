// SPDX-License-Identifier: GPL-3.0-or-later

//! Reception at the composition root (task 168): before a pipeline instance is built, its
//! receiver is checked against what the plugin needs and tuned to the transmission of the
//! selected satellite profile. Nothing here knows a satellite: the frequency is the one in effect
//! for the profile (its verified value, or the operator's override), and the transmission is the
//! one the profile declares for the plugin's protocol. A receiver that cannot do it is refused
//! with the reason and the instance is `Unsupported`.
//!
//! A recorded IQ file is not tuned: it was recorded at its own frequency.
//!
//! A source that another client controls (a read-only `SpyServer`, ADR-034 decision 5 a) is never
//! tuned: an instance whose rate or frequency it does not deliver is refused with
//! `pipeline.source_read_only` and waits; the same check runs again while the instance runs.

use std::sync::Arc;

use swr_config::ConfigManager;
use swr_core::ErrorClass;
use swr_device::{ConfigDeviceStore, ConnectionManager, DeviceId, DeviceStore};
use swr_pipeline::{InstanceError, InstanceSpec, SourcePreparer};
use swr_plugin::PluginInfo;
use swr_satellite::SatelliteManager;
use swr_sdr_hal::contract::{DeviceSettings, Hertz, ValueSet};

/// Prefix of the device identifier of an IQ file source.
const FILE_SOURCE: &str = "file:";

/// The frequency in effect of the transmission that `protocol` decodes in the profile
/// `satellite`, in hertz.
///
/// # Errors
///
/// `pipeline.satellite_invalid` when the profile does not exist or declares no transmission for
/// the protocol.
pub fn transmission_frequency(
    satellites: &SatelliteManager,
    configuration: &ConfigManager,
    satellite: &str,
    protocol: &str,
) -> Result<u64, InstanceError> {
    let invalid = |message: String| {
        InstanceError::new(
            "pipeline.satellite_invalid",
            ErrorClass::InvalidInput,
            message,
        )
    };
    let snapshot = configuration.snapshot();
    let view = satellites
        .detail(&snapshot.settings().satellites, satellite)
        .map_err(|_| invalid(format!("No satellite profile `{satellite}` is loaded.")))?;
    let transmission = view
        .profile
        .transmissions
        .iter()
        .find(|t| t.plugin == protocol)
        .ok_or_else(|| {
            invalid(format!(
                "The satellite profile `{satellite}` declares no `{protocol}` transmission."
            ))
        })?;
    view.effective_transmissions
        .iter()
        .find(|t| t.id == transmission.id)
        .map(|t| t.frequency_hz)
        .ok_or_else(|| {
            invalid(format!(
                "The satellite profile `{satellite}` has no frequency for `{protocol}`."
            ))
        })
}

/// The source preparer of the application.
pub fn source_preparer(
    connections: ConnectionManager,
    satellites: Arc<SatelliteManager>,
    configuration: Arc<ConfigManager>,
) -> SourcePreparer {
    let store = ConfigDeviceStore::new(Arc::clone(&configuration));
    Arc::new(move |spec: &InstanceSpec, plugin: &PluginInfo| {
        prepare(
            &connections,
            &satellites,
            &configuration,
            &store,
            spec,
            plugin,
        )
    })
}

fn unsupported(message: String) -> InstanceError {
    InstanceError::new(
        "pipeline.hardware_insufficient",
        ErrorClass::Unsupported,
        message,
    )
}

/// The refusal of a read-only source that does not deliver what the instance needs: the sample
/// rate stored for the device (what the station would set) and the frequency of the satellite
/// within the server's tuning resolution (ADR-034 decision 5 a). `None` when it matches.
pub fn read_only_mismatch(
    source: &str,
    applied: &DeviceSettings,
    stored_rate: Option<u64>,
    frequency: Option<u64>,
    frequencies: &ValueSet<Hertz>,
) -> Option<InstanceError> {
    let refuse = |message: String| {
        InstanceError::new(
            "pipeline.source_read_only",
            ErrorClass::TemporarilyUnavailable,
            message,
        )
    };
    if let Some(rate) = stored_rate
        && rate != applied.sample_rate.0
    {
        return Some(refuse(format!(
            "Another client controls `{source}`: it delivers {} samples/s, the station would set              {rate}.",
            applied.sample_rate.0
        )));
    }
    let wanted = frequency?;
    // The step of the range that holds the frequency; a continuous range tunes to the hertz.
    let resolution = match frequencies {
        ValueSet::Ranges(ranges) => ranges
            .iter()
            .find(|r| (r.min.0..=r.max.0).contains(&wanted))
            .and_then(|r| r.step)
            .map_or(1, |step| step.0),
        ValueSet::List(_) => 1,
    };
    (applied.frequency.0.abs_diff(wanted) > resolution).then(|| {
        refuse(format!(
            "Another client controls `{source}`: it is tuned to {} Hz, the satellite is at              {wanted} Hz.",
            applied.frequency.0
        ))
    })
}

fn prepare(
    connections: &ConnectionManager,
    satellites: &SatelliteManager,
    configuration: &ConfigManager,
    store: &dyn DeviceStore,
    spec: &InstanceSpec,
    plugin: &PluginInfo,
) -> Result<(), InstanceError> {
    // The profile is checked for every source, so that a wrong satellite is refused before a
    // recording is played too.
    let frequency = spec
        .satellite
        .as_deref()
        .map(|satellite| {
            transmission_frequency(satellites, configuration, satellite, &plugin.protocol)
        })
        .transpose()?;
    if spec.source.starts_with(FILE_SOURCE) {
        return Ok(());
    }
    let Some(id) = DeviceId::parse(&spec.source) else {
        return Ok(());
    };
    let not_ready = |reason: String| {
        InstanceError::new(
            "pipeline.source_not_ready",
            ErrorClass::TemporarilyUnavailable,
            reason,
        )
    };
    let capabilities = connections.capabilities(&id).map_err(|error| {
        not_ready(format!(
            "The capabilities of `{}` cannot be read: {error}.",
            spec.source
        ))
    })?;
    let settings = connections
        .status(&id)
        .and_then(|status| status.settings)
        .ok_or_else(|| not_ready(format!("The source `{}` is not configured.", spec.source)))?;
    // The analog bandwidth, when the receiver has one set, must pass the whole signal.
    let required = plugin.hardware_requirements.min_bandwidth_hz;
    #[allow(clippy::cast_precision_loss)] // bandwidths are far below 2^53
    if let Some(bandwidth) = settings.bandwidth
        && (bandwidth.0 as f64) < required
    {
        return Err(unsupported(format!(
            "The bandwidth of `{}` is {} Hz; the plugin `{}` needs at least {required:.0} Hz.",
            spec.source, bandwidth.0, plugin.id
        )));
    }
    // A source another client controls is followed, never tuned (ADR-034 decision 5 a).
    let read_only = connections
        .device_status(&id)
        .is_ok_and(|status| status.read_only);
    if read_only {
        let stored_rate = store
            .device(&id)
            .and_then(|entry| entry.settings)
            .map(|stored| stored.sample_rate.0);
        if let Some(refusal) = read_only_mismatch(
            &spec.source,
            &settings,
            stored_rate,
            frequency,
            &capabilities.frequencies,
        ) {
            return Err(refusal);
        }
    }
    let Some(frequency) = frequency else {
        swr_logging::pipeline!(
            info,
            instance = spec.name.as_str(),
            frequency_hz = settings.frequency.0,
            "no satellite profile selected: the receiver keeps its frequency"
        );
        return Ok(());
    };
    if !capabilities.frequencies.contains(Hertz(frequency)) {
        return Err(unsupported(format!(
            "The receiver `{}` cannot tune to {frequency} Hz, the frequency of the satellite.",
            spec.source
        )));
    }
    if !read_only && settings.frequency.0 != frequency {
        let tuned = connections
            .set_frequency(&id, Hertz(frequency))
            .map_err(|error| {
                InstanceError::new(
                    "pipeline.tuning_failed",
                    ErrorClass::TemporarilyUnavailable,
                    format!(
                        "The receiver `{}` could not be tuned to {frequency} Hz: {error}.",
                        spec.source
                    ),
                )
            })?;
        swr_logging::pipeline!(
            info,
            instance = spec.name.as_str(),
            satellite = spec.satellite.as_deref().unwrap_or(""),
            frequency_hz = tuned.0,
            previous_hz = settings.frequency.0,
            "receiver tuned from the satellite profile"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use swr_core::SampleFormat;
    use swr_sdr_hal::contract::{AgcSetting, GainMode, SamplesPerSecond, ValueRange};

    use super::*;

    fn applied(frequency: u64, rate: u64) -> DeviceSettings {
        DeviceSettings {
            frequency: Hertz(frequency),
            sample_rate: SamplesPerSecond(rate),
            bandwidth: None,
            gain: GainMode::Stages(Vec::new()),
            agc: AgcSetting::Off,
            bias_tee: false,
            format: SampleFormat::Cs16,
            device_settings: Vec::new(),
        }
    }

    fn continuous() -> ValueSet<Hertz> {
        ValueSet::Ranges(vec![ValueRange::continuous(
            Hertz(24_000_000),
            Hertz(1_700_000_000),
        )])
    }

    #[test]
    fn a_read_only_source_that_delivers_what_the_instance_needs_is_accepted() {
        let settings = applied(137_100_000, 300_000);
        assert!(
            read_only_mismatch(
                "s",
                &settings,
                Some(300_000),
                Some(137_100_000),
                &continuous()
            )
            .is_none()
        );
        // Nothing stored and no satellite: nothing to compare.
        assert!(read_only_mismatch("s", &settings, None, None, &continuous()).is_none());
        // Within one hertz on a continuous range.
        assert!(
            read_only_mismatch("s", &settings, None, Some(137_100_001), &continuous()).is_none()
        );
    }

    #[test]
    fn a_read_only_source_on_another_rate_or_frequency_is_refused_with_both_values() {
        let settings = applied(137_100_000, 300_000);
        let rate = read_only_mismatch("s", &settings, Some(600_000), None, &continuous()).unwrap();
        assert_eq!(rate.code, "pipeline.source_read_only");
        assert_eq!(rate.class, ErrorClass::TemporarilyUnavailable);
        assert!(rate.message.contains("300000") && rate.message.contains("600000"));
        let frequency =
            read_only_mismatch("s", &settings, None, Some(137_900_000), &continuous()).unwrap();
        assert!(frequency.message.contains("137100000") && frequency.message.contains("137900000"));
        // A stepped range tolerates its step.
        let stepped = ValueSet::Ranges(vec![ValueRange {
            min: Hertz(24_000_000),
            max: Hertz(1_700_000_000),
            step: Some(Hertz(1_000)),
        }]);
        assert!(read_only_mismatch("s", &settings, None, Some(137_100_900), &stepped).is_none());
        assert!(read_only_mismatch("s", &settings, None, Some(137_102_000), &stepped).is_some());
    }
}
