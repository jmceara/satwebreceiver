// SPDX-License-Identifier: GPL-3.0-or-later

//! Reception at the composition root (task 168): before a pipeline instance is built, its
//! receiver is checked against what the plugin needs and tuned to the transmission of the
//! selected satellite profile. Nothing here knows a satellite: the frequency is the one in effect
//! for the profile (its verified value, or the operator's override), and the transmission is the
//! one the profile declares for the plugin's protocol. A receiver that cannot do it is refused
//! with the reason and the instance is `Unsupported`.
//!
//! A recorded IQ file is not tuned: it was recorded at its own frequency.

use std::sync::Arc;

use swr_config::ConfigManager;
use swr_core::ErrorClass;
use swr_device::{ConnectionManager, DeviceId};
use swr_pipeline::{InstanceError, InstanceSpec, SourcePreparer};
use swr_plugin::PluginInfo;
use swr_satellite::SatelliteManager;
use swr_sdr_hal::contract::Hertz;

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
    Arc::new(move |spec: &InstanceSpec, plugin: &PluginInfo| {
        prepare(&connections, &satellites, &configuration, spec, plugin)
    })
}

fn unsupported(message: String) -> InstanceError {
    InstanceError::new(
        "pipeline.hardware_insufficient",
        ErrorClass::Unsupported,
        message,
    )
}

fn prepare(
    connections: &ConnectionManager,
    satellites: &SatelliteManager,
    configuration: &ConfigManager,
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
    if settings.frequency.0 != frequency {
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
