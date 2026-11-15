// SPDX-License-Identifier: GPL-3.0-or-later

//! The spectrum channel (task 048): binary spectrum frames of one device, at the resolution and
//! rate each client asked for.
//!
//! The spectrum service of `swr-dsp` computes one quantized frame per FFT, whatever the number of
//! clients. Here each subscription becomes a [`Route`]: the device, the width the client's screen
//! needs and the most frames per second it wants. For every frame the routes of its device pass a
//! rate gate, share the frame reduced to each distinct width (the maximum of the bins that share a
//! pixel, so peaks survive) and queue it with the `Latest` policy: a client that does not read
//! sees its one slot replaced by the newest frame and the server's memory does not grow.
//!
//! Layout of the binary message (`docs/modules/swr-api.md#spectrum-frames`), little-endian: the
//! 20-byte header of `api-conventions.md#binary-frames` (version 3, kind 1, `binaryId`, `seq`,
//! time, `dropped`) and an 88-byte spectrum header followed by one byte per bin.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};
use swr_core::Treatment;
use swr_dsp::spectrum::{
    FLOOR_DB, QualityBand, QualityLevel, STEP_DB, SignalQuality, Spectrum, SpectrumError,
    SpectrumFrame, SpectrumLease, reduce_max,
};

use crate::ws::channels::DropPolicy;
use crate::ws::protocol::{FieldProblem, WsError};
use crate::ws::queue::{BinaryEvent, ClientQueue};

/// Version of the binary frame header and of the spectrum payload.
pub const BINARY_FORMAT_VERSION: u8 = 3;
/// Version 2 of the format (task 052): the noise floor, a 56-byte spectrum header. The server no
/// longer sends it; the reference reader still reads it.
pub const BINARY_FORMAT_VERSION_2: u8 = 2;
/// Version 1 of the format (task 048): no noise floor, a 52-byte spectrum header. The server no
/// longer sends it; the reference reader still reads it.
pub const BINARY_FORMAT_VERSION_1: u8 = 1;
/// Payload kind of a spectrum frame in the binary frame header.
pub const SPECTRUM_FRAME_KIND: u8 = 1;
/// Length of the binary frame header.
pub const BINARY_HEADER_LEN: usize = 20;
/// Length of the spectrum header that starts the payload; the bins follow.
pub const SPECTRUM_HEADER_LEN: usize = 88;
/// Length of the spectrum header of format version 2.
pub const SPECTRUM_HEADER_LEN_2: usize = 56;
/// Length of the spectrum header of format version 1.
pub const SPECTRUM_HEADER_LEN_1: usize = 52;
/// Fewest bins a client can ask for.
pub const MIN_WIDTH: usize = 16;
/// Most bins a client can ask for.
pub const MAX_WIDTH: usize = 8192;
/// Width used when the client does not say.
pub const DEFAULT_WIDTH: usize = 1024;
/// Frames the dispatcher may have waiting before it loses the oldest.
pub const FRAME_QUEUE: usize = 8;
/// Longest device identifier, in bytes (the limit of a configuration key).
const MAX_DEVICE_ID: usize = 256;

/// Flag of the spectrum header: samples were lost or the device retuned just before the frame.
pub const FLAG_DISCONTINUITY: u8 = 1;
/// Flag of the spectrum header (task 055): the quality block of the header holds a measurement.
pub const FLAG_QUALITY: u8 = 2;

/// What a client asks for when it subscribes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpectrumParams {
    /// Identifier of the device.
    pub device: String,
    /// Bins wanted; the frame is reduced to it (or sent whole when the FFT has fewer bins).
    pub width: usize,
    /// Most frames per second wanted; `None` for the rate of the spectrum.
    pub max_fps: Option<u32>,
}

/// Reads the `params` of a `subscribe` for the spectrum channel: `device` (required), `width`
/// (16 to 8 192, default 1 024) and `maxFps` (a whole number of at least 1).
///
/// # Errors
///
/// `MalformedMessage` naming each parameter that is missing or not valid.
pub fn parse_params(params: Option<&Map<String, Value>>) -> Result<SpectrumParams, WsError> {
    let mut problems = Vec::new();
    let empty = Map::new();
    let params = params.unwrap_or(&empty);
    let device = match params.get("device") {
        Some(Value::String(device))
            if !device.is_empty()
                && device.len() <= MAX_DEVICE_ID
                && swr_device::DeviceId::parse(device).is_some() =>
        {
            Some(device.clone())
        }
        Some(_) => {
            problems.push(FieldProblem::invalid("params.device"));
            None
        }
        None => {
            problems.push(FieldProblem::required("params.device"));
            None
        }
    };
    let whole = |value: &Value| value.as_u64().and_then(|n| usize::try_from(n).ok());
    let width = match params.get("width") {
        None | Some(Value::Null) => DEFAULT_WIDTH,
        Some(value) => whole(value)
            .filter(|w| (MIN_WIDTH..=MAX_WIDTH).contains(w))
            .unwrap_or_else(|| {
                problems.push(FieldProblem::invalid("params.width"));
                DEFAULT_WIDTH
            }),
    };
    let max_fps = match params.get("maxFps") {
        None | Some(Value::Null) => None,
        Some(value) => match value.as_u64().and_then(|n| u32::try_from(n).ok()) {
            Some(fps) if fps >= 1 => Some(fps),
            _ => {
                problems.push(FieldProblem::invalid("params.maxFps"));
                None
            }
        },
    };
    match (device, problems.is_empty()) {
        (Some(device), true) => Ok(SpectrumParams {
            device,
            width,
            max_fps,
        }),
        _ => Err(WsError::MalformedMessage(problems)),
    }
}

/// The error of a refused subscription as the client sees it.
pub(crate) fn refusal(error: SpectrumError) -> WsError {
    WsError::refused(&swr_core::Error::from(error))
}

fn micros_since_epoch(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_micros()).unwrap_or(u64::MAX))
}

/// Writes the spectrum payload of `frame` at `width` bins into `out` (cleared first): the header
/// of [`SPECTRUM_HEADER_LEN`] bytes and the bins, reduced by taking the maximum of the source
/// bins of each output bin. `width` above the FFT size is the FFT size; below 1 is 1. The
/// discontinuity flag is the frame's, or set when `broken` (a frame this client was not sent
/// carried it).
pub fn encode_payload(frame: &SpectrumFrame, width: usize, broken: bool, out: &mut Vec<u8>) {
    let source = frame.bins.len();
    let width = width.clamp(1, source.max(1));
    out.clear();
    out.reserve(SPECTRUM_HEADER_LEN + width);
    out.extend_from_slice(&frame.center_frequency_hz.to_le_bytes());
    out.extend_from_slice(&frame.span_hz.to_le_bytes());
    out.extend_from_slice(&micros_since_epoch(frame.time).to_le_bytes());
    out.extend_from_slice(&frame.sequence.to_le_bytes());
    out.extend_from_slice(&u32::try_from(width).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(&u32::try_from(source).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(&FLOOR_DB.to_le_bytes());
    out.extend_from_slice(&STEP_DB.to_le_bytes());
    let flags = (u8::from(frame.discontinuity || broken) * FLAG_DISCONTINUITY)
        | (u8::from(frame.quality.is_some()) * FLAG_QUALITY);
    out.push(flags);
    out.push(frame.quality.map_or(0, |q| q.level.code()));
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(&frame.noise_floor_db.to_le_bytes());
    // The quality block (zeros without a measurement; the flag says whether it counts).
    match frame.quality {
        Some(q) => {
            out.extend_from_slice(&q.band.center_hz.to_le_bytes());
            #[allow(clippy::cast_possible_truncation)] // a width in hertz, stored as `f32`
            out.extend_from_slice(&(q.band.bandwidth_hz as f32).to_le_bytes());
            out.extend_from_slice(&q.channel_power_dbfs.to_le_bytes());
            out.extend_from_slice(&q.noise_power_dbfs.to_le_bytes());
            out.extend_from_slice(&q.noise_density_dbfs_hz.to_le_bytes());
            out.extend_from_slice(&q.snr_db.to_le_bytes());
            out.extend_from_slice(&q.occupied_bandwidth_hz.unwrap_or(f32::NAN).to_le_bytes());
        }
        None => out.extend_from_slice(&[0; SPECTRUM_HEADER_LEN - SPECTRUM_HEADER_LEN_2]),
    }
    debug_assert_eq!(out.len(), SPECTRUM_HEADER_LEN);
    out.resize(SPECTRUM_HEADER_LEN + width, 0);
    reduce_max(&frame.bins, &mut out[SPECTRUM_HEADER_LEN..]);
}

/// Writes the 20-byte header of a binary frame.
pub(crate) fn write_binary_header(
    out: &mut Vec<u8>,
    kind: u8,
    binary_id: u16,
    seq: u64,
    time: SystemTime,
    dropped: u64,
) {
    let millis = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
    out.push(BINARY_FORMAT_VERSION);
    out.push(kind);
    out.extend_from_slice(&binary_id.to_le_bytes());
    // The sequence of a connection that lives for years wraps at 2^32; clients compare modulo.
    out.extend_from_slice(
        &u32::try_from(seq & u64::from(u32::MAX))
            .unwrap_or(0)
            .to_le_bytes(),
    );
    out.extend_from_slice(&millis.to_le_bytes());
    out.extend_from_slice(&u32::try_from(dropped).unwrap_or(u32::MAX).to_le_bytes());
}

/// The header of a binary frame as a client reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BinaryHeader {
    /// Format version of the header.
    pub version: u8,
    /// Kind of the payload.
    pub kind: u8,
    /// The `binaryId` of the `subscribed` answer.
    pub binary_id: u16,
    /// Messages of the channel sent on the connection, modulo 2^32.
    pub seq: u32,
    /// Time of the message, milliseconds since the Unix epoch.
    pub time_ms: u64,
    /// Updates of the channel the client lost since its previous message.
    pub dropped: u32,
}

/// A spectrum payload as a client reads it.
#[derive(Debug, Clone, PartialEq)]
pub struct DecodedSpectrum {
    /// Center frequency of the device, hertz.
    pub center_frequency_hz: f64,
    /// Span of the frame, hertz: the sample rate.
    pub span_hz: f64,
    /// Time the frame was computed, microseconds since the Unix epoch.
    pub captured_us: u64,
    /// Number of the frame in the stream of the spectrum.
    pub frame_sequence: u64,
    /// Bins of the FFT the frame was reduced from.
    pub source_bins: u32,
    /// dBFS of the value 0.
    pub floor_db: f32,
    /// dB per step.
    pub step_db: f32,
    /// Samples were lost or the device retuned just before the frame.
    pub discontinuity: bool,
    /// Noise floor estimate, dBFS; `None` in a frame of format version 1.
    pub noise_floor_db: Option<f32>,
    /// Measurement of the quality band; `None` in a frame of format version 1 or 2 and in a frame
    /// of version 3 sent while no band is selected.
    pub quality: Option<SignalQuality>,
    /// Quantized levels, ascending frequency.
    pub bins: Vec<u8>,
}

impl DecodedSpectrum {
    /// The level of a bin in dBFS.
    #[must_use]
    pub fn dbfs(&self, bin: usize) -> Option<f32> {
        self.bins
            .get(bin)
            .map(|&v| self.floor_db + f32::from(v) * self.step_db)
    }
}

/// Why a binary message is not a spectrum frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FrameError {
    /// Shorter than the headers.
    #[error("the frame is shorter than its headers")]
    Truncated,
    /// A version this reader does not know.
    #[error("unknown format version {0}")]
    Version(u8),
    /// A payload kind other than the spectrum frame.
    #[error("unknown payload kind {0}")]
    Kind(u8),
    /// The bin count does not match the length of the message.
    #[error("the bin count does not match the length of the frame")]
    Length,
}

fn le<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], FrameError> {
    bytes
        .get(at..at + N)
        .and_then(|slice| slice.try_into().ok())
        .ok_or(FrameError::Truncated)
}

/// Reads a complete binary message of the spectrum channel (the reference reader of the format,
/// used by the tests; clients implement the same layout).
///
/// # Errors
///
/// See [`FrameError`].
pub fn decode_message(bytes: &[u8]) -> Result<(BinaryHeader, DecodedSpectrum), FrameError> {
    if bytes.len() < BINARY_HEADER_LEN + SPECTRUM_HEADER_LEN_1 {
        return Err(FrameError::Truncated);
    }
    let header = BinaryHeader {
        version: bytes[0],
        kind: bytes[1],
        binary_id: u16::from_le_bytes(le(bytes, 2)?),
        seq: u32::from_le_bytes(le(bytes, 4)?),
        time_ms: u64::from_le_bytes(le(bytes, 8)?),
        dropped: u32::from_le_bytes(le(bytes, 16)?),
    };
    let header_len = match header.version {
        BINARY_FORMAT_VERSION => SPECTRUM_HEADER_LEN,
        BINARY_FORMAT_VERSION_2 => SPECTRUM_HEADER_LEN_2,
        BINARY_FORMAT_VERSION_1 => SPECTRUM_HEADER_LEN_1,
        other => return Err(FrameError::Version(other)),
    };
    if header.kind != SPECTRUM_FRAME_KIND {
        return Err(FrameError::Kind(header.kind));
    }
    let payload = &bytes[BINARY_HEADER_LEN..];
    let count = u32::from_le_bytes(le(payload, 32)?) as usize;
    if payload.len() != header_len + count {
        return Err(FrameError::Length);
    }
    let noise_floor_db = if header.version >= BINARY_FORMAT_VERSION_2 {
        Some(f32::from_le_bytes(le(payload, 52)?))
    } else {
        None
    };
    let source_bins = u32::from_le_bytes(le(payload, 36)?);
    let quality = if header.version == BINARY_FORMAT_VERSION && payload[48] & FLAG_QUALITY != 0 {
        read_quality(payload, source_bins)?
    } else {
        None
    };
    let spectrum = DecodedSpectrum {
        center_frequency_hz: f64::from_le_bytes(le(payload, 0)?),
        span_hz: f64::from_le_bytes(le(payload, 8)?),
        captured_us: u64::from_le_bytes(le(payload, 16)?),
        frame_sequence: u64::from_le_bytes(le(payload, 24)?),
        source_bins,
        floor_db: f32::from_le_bytes(le(payload, 40)?),
        step_db: f32::from_le_bytes(le(payload, 44)?),
        discontinuity: payload[48] & FLAG_DISCONTINUITY != 0,
        noise_floor_db,
        quality,
        bins: payload[header_len..].to_vec(),
    };
    Ok((header, spectrum))
}

/// Reads the quality block of a version 3 payload; `None` for a level code this reader does not
/// know.
fn read_quality(payload: &[u8], source_bins: u32) -> Result<Option<SignalQuality>, FrameError> {
    let span_hz = f64::from_le_bytes(le(payload, 8)?);
    let width = f64::from(f32::from_le_bytes(le(payload, 64)?));
    let bin_hz = span_hz / f64::from(source_bins.max(1));
    let occupied = f32::from_le_bytes(le(payload, 84)?);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a bin count
    let bins = (width / bin_hz).round().max(0.0) as u32;
    let band = QualityBand {
        center_hz: f64::from_le_bytes(le(payload, 56)?),
        bandwidth_hz: width,
    };
    let (channel, noise, density, snr) = (
        f32::from_le_bytes(le(payload, 68)?),
        f32::from_le_bytes(le(payload, 72)?),
        f32::from_le_bytes(le(payload, 76)?),
        f32::from_le_bytes(le(payload, 80)?),
    );
    Ok(
        QualityLevel::from_code(payload[49]).map(|level| SignalQuality {
            band,
            bins,
            channel_power_dbfs: channel,
            noise_power_dbfs: noise,
            noise_density_dbfs_hz: density,
            snr_db: snr,
            occupied_bandwidth_hz: occupied.is_finite().then_some(occupied),
            level,
        }),
    )
}

/// Counters of the spectrum channel, for monitoring.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpectrumStats {
    /// Frames the dispatcher took from the spectrum service.
    pub frames_received: u64,
    /// Frames queued for a client.
    pub frames_sent: u64,
    /// Frames a client did not get because its own rate limit had not elapsed.
    pub frames_rate_limited: u64,
    /// Frames a client did not get because the system is degraded (secondary visuals reduced).
    pub frames_degraded: u64,
    /// Frames the dispatcher lost because it could not keep up with the spectrum service.
    pub frames_lost: u64,
}

#[derive(Debug, Default)]
struct Counters {
    received: AtomicU64,
    sent: AtomicU64,
    rate_limited: AtomicU64,
    degraded: AtomicU64,
    lost: AtomicU64,
}

/// What makes two clients' payloads of one frame the same: the width and whether it carries a
/// break.
type PayloadKey = (usize, bool);

/// What one subscribed client gets.
pub(crate) struct Route {
    pub(crate) queue: Arc<ClientQueue>,
    pub(crate) channel: Arc<str>,
    pub(crate) device: Arc<str>,
    pub(crate) width: usize,
    pub(crate) min_interval: Option<Duration>,
    /// Keeps the tap of the device running while the client is subscribed; only its drop matters.
    #[allow(dead_code)]
    pub(crate) lease: SpectrumLease,
    last_sent: Option<Instant>,
    /// Frames that passed the rate gate since the last one sent.
    passed: u64,
    /// A frame that carried a break was not sent to this client: the next one says so.
    broken: bool,
}

impl Route {
    pub(crate) fn new(
        queue: Arc<ClientQueue>,
        channel: Arc<str>,
        params: &SpectrumParams,
        lease: SpectrumLease,
    ) -> Self {
        Self {
            queue,
            channel,
            device: Arc::from(params.device.as_str()),
            width: params.width,
            min_interval: params
                .max_fps
                .map(|fps| Duration::from_secs_f64(1.0 / f64::from(fps))),
            lease,
            last_sent: None,
            passed: 0,
            broken: false,
        }
    }
}

/// The routes of the clients and the spectrum service they read.
#[derive(Clone)]
pub(crate) struct SpectrumRoutes {
    inner: Arc<RoutesInner>,
}

struct RoutesInner {
    service: Spectrum,
    routes: Mutex<HashMap<u64, Route>>,
    counters: Counters,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The frames to skip between two sent at a treatment of secondary visuals: all of them at
/// `Full`, every second at `Reduced`, every fourth at `Minimal` (the strides the fan-out applies
/// to the blocks of a tap, `docs/architecture/data-flow.md#consumer-classes`).
#[must_use]
pub fn stride_for(treatment: Treatment) -> u64 {
    match treatment {
        Treatment::Full => 1,
        Treatment::Reduced => 2,
        Treatment::Minimal => 4,
    }
}

impl SpectrumRoutes {
    pub(crate) fn new(service: Spectrum) -> Self {
        Self {
            inner: Arc::new(RoutesInner {
                service,
                routes: Mutex::new(HashMap::new()),
                counters: Counters::default(),
            }),
        }
    }

    pub(crate) fn service(&self) -> &Spectrum {
        &self.inner.service
    }

    pub(crate) fn add(&self, client: u64, route: Route) {
        lock(&self.inner.routes).insert(client, route);
    }

    pub(crate) fn remove(&self, client: u64) {
        // The lease is released after the lock, so that stopping a tap never happens under it.
        let removed = lock(&self.inner.routes).remove(&client);
        drop(removed);
    }

    pub(crate) fn len(&self) -> usize {
        lock(&self.inner.routes).len()
    }

    pub(crate) fn stats(&self) -> SpectrumStats {
        let c = &self.inner.counters;
        SpectrumStats {
            frames_received: c.received.load(Ordering::Relaxed),
            frames_sent: c.sent.load(Ordering::Relaxed),
            frames_rate_limited: c.rate_limited.load(Ordering::Relaxed),
            frames_degraded: c.degraded.load(Ordering::Relaxed),
            frames_lost: c.lost.load(Ordering::Relaxed),
        }
    }

    pub(crate) fn count_lost(&self, frames: u64) {
        self.inner
            .counters
            .lost
            .fetch_add(frames, Ordering::Relaxed);
    }

    /// Offers one frame to the routes of its device. Pushes only: nothing here waits for a client.
    pub(crate) fn dispatch(&self, frame: &SpectrumFrame, treatment: Treatment) {
        let counters = &self.inner.counters;
        counters.received.fetch_add(1, Ordering::Relaxed);
        let stride = stride_for(treatment);
        let mut routes = lock(&self.inner.routes);
        let mut scratch = Vec::new();
        // The frame reduced to each distinct width is shared by the clients that asked for it.
        let mut payloads: Vec<(PayloadKey, Arc<[u8]>)> = Vec::new();
        for route in routes.values_mut() {
            if *route.device != *frame.device {
                continue;
            }
            // A break must reach the client even when the frame that carried it is not sent.
            route.broken |= frame.discontinuity;
            if let (Some(interval), Some(last)) = (route.min_interval, route.last_sent) {
                // A tenth of tolerance: frames that arrive a hair early are not a rate violation.
                let elapsed = frame.instant.saturating_duration_since(last);
                if elapsed < interval.mul_f64(0.9) {
                    counters.rate_limited.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
            }
            route.passed += 1;
            if route.passed % stride != 0 {
                counters.degraded.fetch_add(1, Ordering::Relaxed);
                continue;
            }
            route.last_sent = Some(frame.instant);
            let width = route.width.min(frame.bins.len()).max(1);
            let key = (width, std::mem::take(&mut route.broken));
            let payload = if let Some((_, payload)) = payloads.iter().find(|(k, _)| *k == key) {
                Arc::clone(payload)
            } else {
                encode_payload(frame, width, key.1, &mut scratch);
                let payload: Arc<[u8]> = Arc::from(scratch.as_slice());
                payloads.push((key, Arc::clone(&payload)));
                payload
            };
            route.queue.push(
                DropPolicy::Latest,
                BinaryEvent {
                    channel: Arc::clone(&route.channel),
                    time: frame.time,
                    kind: SPECTRUM_FRAME_KIND,
                    payload,
                },
            );
            counters.sent.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests;
