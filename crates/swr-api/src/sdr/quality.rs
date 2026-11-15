// SPDX-License-Identifier: GPL-3.0-or-later

//! The signal quality of a device's spectrum (task 055): the band to measure and the latest
//! measurement of it. The values are calculated from the averaged spectrum by the spectrum
//! service (`docs/modules/swr-dsp.md#signal-quality`); none is a hardware measurement. The same
//! measurement is carried by every frame of the `spectrum.frames` channel while a band is
//! selected; this resource is for the consumers that do not watch the frames (the dashboard and
//! the alignment tools).
//!
//! The band is held in memory only, like the rest of the spectrum configuration, and applies to
//! the next frame of a running tap without restarting its FFT.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use swr_device::ConnectionError;
use swr_dsp::spectrum::{
    GOOD_SNR_DB, MIN_BAND_BINS, NOISE_CUT_DB, OCCUPIED_FRACTION, OCCUPIED_MIN_SNR_DB, QualityBand,
    QualityReading, Spectrum, USABLE_SNR_DB, WEAK_SNR_DB,
};

use super::{device_id, failure, internal, known, services};
use crate::error::ApiError;
use crate::json::JsonBody;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the signal quality of one device, with its identifier in the middle segment.
pub const SDR_SIGNAL_QUALITY_PATH: &str = "/api/v1/sdr/devices/{id}/signal-quality";

/// How the values are obtained, for the consumers that show them (`provenance` of the resource).
const PROVENANCE: &str = "calculated";
/// Name of the method of `docs/modules/swr-dsp.md#signal-quality`.
const METHOD: &str = "spectrum-band-snr";

fn spectrum(context: &ApiContext) -> Result<Spectrum, ApiFailure> {
    context
        .spectrum()
        .cloned()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BandBody {
    center_hz: f64,
    bandwidth_hz: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MeasuredBandBody {
    center_hz: f64,
    bandwidth_hz: f64,
    bins: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MeasurementBody {
    time: String,
    frame_sequence: u64,
    band: MeasuredBandBody,
    channel_power_dbfs: f32,
    noise_power_dbfs: f32,
    noise_density_dbfs_hz: f32,
    snr_db: f32,
    occupied_bandwidth_hz: Option<f32>,
    level: &'static str,
}

impl From<QualityReading> for MeasurementBody {
    fn from(reading: QualityReading) -> Self {
        let q = reading.quality;
        Self {
            time: format_time(reading.time),
            frame_sequence: reading.sequence,
            band: MeasuredBandBody {
                center_hz: q.band.center_hz,
                bandwidth_hz: q.band.bandwidth_hz,
                bins: q.bins,
            },
            channel_power_dbfs: q.channel_power_dbfs,
            noise_power_dbfs: q.noise_power_dbfs,
            noise_density_dbfs_hz: q.noise_density_dbfs_hz,
            snr_db: q.snr_db,
            occupied_bandwidth_hz: q.occupied_bandwidth_hz,
            level: q.level.name(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ThresholdsBody {
    weak_snr_db: f32,
    usable_snr_db: f32,
    good_snr_db: f32,
    occupied_min_snr_db: f32,
    occupied_fraction: f64,
    noise_cut_db: f32,
    min_band_bins: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct QualityBody {
    device: String,
    /// Always `calculated`: the values come from the spectrum, not from the hardware.
    provenance: &'static str,
    method: &'static str,
    thresholds: ThresholdsBody,
    band: Option<BandBody>,
    /// The latest measurement; `null` while no band is selected, the spectrum tap does not run
    /// (nobody watches the device) or no frame was measured yet.
    measurement: Option<MeasurementBody>,
}

fn body(spectrum: &Spectrum, device: &str) -> QualityBody {
    QualityBody {
        device: device.to_owned(),
        provenance: PROVENANCE,
        method: METHOD,
        thresholds: ThresholdsBody {
            weak_snr_db: WEAK_SNR_DB,
            usable_snr_db: USABLE_SNR_DB,
            good_snr_db: GOOD_SNR_DB,
            occupied_min_snr_db: OCCUPIED_MIN_SNR_DB,
            occupied_fraction: OCCUPIED_FRACTION,
            noise_cut_db: NOISE_CUT_DB,
            min_band_bins: MIN_BAND_BINS,
        },
        band: spectrum.quality_band(device).map(|band| BandBody {
            center_hz: band.center_hz,
            bandwidth_hz: band.bandwidth_hz,
        }),
        measurement: spectrum.quality(device).map(MeasurementBody::from),
    }
}

/// `GET /api/v1/sdr/devices/{id}/signal-quality`: the selected band, the thresholds of the
/// indicator and the latest measurement of the band (`provenance` `calculated`). `404
/// device.not_listed` for a device that is neither detected nor configured.
pub(crate) async fn get(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?.clone();
    let spectrum = spectrum(&context)?;
    let id = device_id(&id)?;
    let answer = tokio::task::spawn_blocking(move || {
        if !known(&context, &services, &id) {
            return Err(ConnectionError::NotListed);
        }
        Ok(body(&spectrum, id.as_str()))
    })
    .await
    .map_err(internal)?
    .map_err(failure)?;
    Ok(json_response(StatusCode::OK, &answer))
}

/// Body of the selection of the band.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct BandRequest {
    center_hz: f64,
    bandwidth_hz: f64,
}

/// `PUT /api/v1/sdr/devices/{id}/signal-quality` with `{"centerHz", "bandwidthHz"}`: selects the
/// band to measure (absolute frequencies, so it follows a retune); answers like `GET`. A center or
/// width that is not a positive finite number is `400 dsp.invalid_parameter`; `404
/// device.not_listed` for an unknown device.
pub(crate) async fn put(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    JsonBody(request): JsonBody<BandRequest>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?.clone();
    let spectrum = spectrum(&context)?;
    let id = device_id(&id)?;
    let answer = tokio::task::spawn_blocking(move || {
        if !known(&context, &services, &id) {
            return Err(failure(ConnectionError::NotListed));
        }
        let band = QualityBand {
            center_hz: request.center_hz,
            bandwidth_hz: request.bandwidth_hz,
        };
        spectrum
            .set_quality_band(id.as_str(), Some(band))
            .map_err(|error| ApiFailure::from(swr_core::Error::from(error)))?;
        Ok(body(&spectrum, id.as_str()))
    })
    .await
    .map_err(internal)??;
    Ok(json_response(StatusCode::OK, &answer))
}

/// `DELETE /api/v1/sdr/devices/{id}/signal-quality`: clears the band (the frames stop carrying a
/// measurement); answers like `GET`. Clearing no band is not an error.
pub(crate) async fn delete(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?.clone();
    let spectrum = spectrum(&context)?;
    let id = device_id(&id)?;
    let answer = tokio::task::spawn_blocking(move || {
        if !known(&context, &services, &id) {
            return Err(failure(ConnectionError::NotListed));
        }
        spectrum
            .set_quality_band(id.as_str(), None)
            .map_err(|error| ApiFailure::from(swr_core::Error::from(error)))?;
        Ok(body(&spectrum, id.as_str()))
    })
    .await
    .map_err(internal)??;
    Ok(json_response(StatusCode::OK, &answer))
}
