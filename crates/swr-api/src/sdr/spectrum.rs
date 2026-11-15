// SPDX-License-Identifier: GPL-3.0-or-later

//! The spectrum resources of a device (task 048): read and change the FFT of its spectrum, and
//! see what its tap is doing. The frames themselves go over the `spectrum.frames` channel.
//!
//! Changing the configuration is a change of memory only (nothing waits for a device, nothing is
//! persisted): a running tap applies it at its next block.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use swr_dsp::fft::{MIN_SIZE, Window};
use swr_dsp::spectrum::{
    AverageConfig, AverageMode, FLOOR_DB, MAX_BLOCK, MAX_TIME_CONSTANT_MS, MIN_BLOCK,
    MIN_TIME_CONSTANT_MS, STEP_DB, Spectrum, SpectrumConfig, SpectrumStatus,
};

use super::{device_id, failure, internal, known, services};
use crate::error::ApiError;
use crate::json::JsonBody;
use crate::response::{ApiFailure, json_response};
use crate::system::ApiContext;
use crate::ws::{BINARY_FORMAT_VERSION, DEFAULT_WIDTH, MAX_WIDTH, MIN_WIDTH};
use swr_device::ConnectionError;

/// Path of the spectrum of one device, with its identifier in the middle segment.
pub const SDR_SPECTRUM_PATH: &str = "/api/v1/sdr/devices/{id}/spectrum";

fn spectrum(context: &ApiContext) -> Result<Spectrum, ApiFailure> {
    context
        .spectrum()
        .cloned()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SpectrumBody {
    device: String,
    config: ConfigBody,
    limits: LimitsBody,
    format: FormatBody,
    status: StatusBody,
}

/// Averaging modes in the order the interface lists them.
const AVERAGE_MODES: [AverageMode; 3] = [
    AverageMode::Off,
    AverageMode::Block,
    AverageMode::Exponential,
];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfigBody {
    fft_size: usize,
    window: &'static str,
    frames_per_second: u32,
    average_mode: &'static str,
    average_count: u32,
    average_time_constant_ms: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LimitsBody {
    fft_size_min: usize,
    fft_size_max: usize,
    max_frames_per_second: u32,
    windows: Vec<&'static str>,
    average_modes: Vec<&'static str>,
    average_count_min: u32,
    average_count_max: u32,
    average_time_constant_min_ms: u32,
    average_time_constant_max_ms: u32,
    width_min: usize,
    width_max: usize,
    width_default: usize,
}

/// How the quantized bins of the frames are read (the version of the binary format and the scale).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FormatBody {
    version: u8,
    floor_db: f32,
    step_db: f32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusBody {
    running: bool,
    consumers: usize,
    sample_rate_hz: Option<f64>,
    center_frequency_hz: Option<f64>,
    frames_published: u64,
    blocks_lost: u64,
    discontinuities: u64,
}

impl From<SpectrumStatus> for StatusBody {
    fn from(status: SpectrumStatus) -> Self {
        Self {
            running: status.running,
            consumers: status.consumers,
            sample_rate_hz: status.sample_rate_hz,
            center_frequency_hz: status.center_frequency_hz,
            frames_published: status.frames_published,
            blocks_lost: status.blocks_lost,
            discontinuities: status.discontinuities,
        }
    }
}

fn body(spectrum: &Spectrum, device: &str) -> SpectrumBody {
    let config = spectrum.config(device);
    let limits = spectrum.limits();
    SpectrumBody {
        device: device.to_owned(),
        config: ConfigBody {
            fft_size: config.fft_size,
            window: config.window.as_str(),
            frames_per_second: config.frames_per_second,
            average_mode: config.average.mode.name(),
            average_count: config.average.count,
            average_time_constant_ms: config.average.time_constant_ms,
        },
        limits: LimitsBody {
            fft_size_min: MIN_SIZE,
            fft_size_max: limits.max_size,
            max_frames_per_second: limits.max_frames_per_second,
            windows: Window::ALL.iter().map(|w| w.as_str()).collect(),
            average_modes: AVERAGE_MODES.iter().map(|m| m.name()).collect(),
            average_count_min: MIN_BLOCK,
            average_count_max: MAX_BLOCK,
            average_time_constant_min_ms: MIN_TIME_CONSTANT_MS,
            average_time_constant_max_ms: MAX_TIME_CONSTANT_MS,
            width_min: MIN_WIDTH,
            width_max: MAX_WIDTH,
            width_default: DEFAULT_WIDTH,
        },
        format: FormatBody {
            version: BINARY_FORMAT_VERSION,
            floor_db: FLOOR_DB,
            step_db: STEP_DB,
        },
        status: spectrum.status(device).into(),
    }
}

/// `GET /api/v1/sdr/devices/{id}/spectrum`: the FFT configuration of the device's spectrum (the
/// default within the limits of the platform profile until it is changed), the limits, the
/// scale of the frames and the state of the tap (whether it runs, how many clients watch,
/// frames published, blocks its queue lost). `404 device.not_listed` for a device that is neither
/// detected nor configured.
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

/// Body of the change: the fields to change; the others keep their value.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ChangeRequest {
    fft_size: Option<usize>,
    window: Option<String>,
    frames_per_second: Option<u32>,
    average_mode: Option<String>,
    average_count: Option<u32>,
    average_time_constant_ms: Option<u32>,
}

/// `PUT /api/v1/sdr/devices/{id}/spectrum` with `{"fftSize"?, "window"?, "framesPerSecond"?}`: the
/// configuration after the change, in the same body as `GET`. The values are validated against the
/// platform profile: `429 dsp.fft_size_not_allowed` (not a power of two in range) and
/// `429 dsp.fft_rate_not_allowed` (the class of a limit of the platform profile); an unknown window is `400 api.malformed_body`; `404
/// device.not_listed` for an unknown device.
pub(crate) async fn put(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    JsonBody(request): JsonBody<ChangeRequest>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?.clone();
    let spectrum = spectrum(&context)?;
    let id = device_id(&id)?;
    let window = request
        .window
        .as_deref()
        .map(|name| Window::parse(name).ok_or_else(|| ApiFailure::api(ApiError::MalformedBody)))
        .transpose()?;
    let mode = request
        .average_mode
        .as_deref()
        .map(|name| {
            AverageMode::parse(name).ok_or_else(|| ApiFailure::api(ApiError::MalformedBody))
        })
        .transpose()?;
    let answer = tokio::task::spawn_blocking(move || {
        if !known(&context, &services, &id) {
            return Err(failure(ConnectionError::NotListed));
        }
        let current = spectrum.config(id.as_str());
        let changed = SpectrumConfig {
            fft_size: request.fft_size.unwrap_or(current.fft_size),
            window: window.unwrap_or(current.window),
            frames_per_second: request
                .frames_per_second
                .unwrap_or(current.frames_per_second),
            average: AverageConfig {
                mode: mode.unwrap_or(current.average.mode),
                count: request.average_count.unwrap_or(current.average.count),
                time_constant_ms: request
                    .average_time_constant_ms
                    .unwrap_or(current.average.time_constant_ms),
            },
        };
        spectrum
            .configure(id.as_str(), changed)
            .map_err(|error| ApiFailure::from(swr_core::Error::from(error)))?;
        Ok(body(&spectrum, id.as_str()))
    })
    .await
    .map_err(internal)??;
    Ok(json_response(StatusCode::OK, &answer))
}
