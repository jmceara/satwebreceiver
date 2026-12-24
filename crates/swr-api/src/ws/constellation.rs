// SPDX-License-Identifier: GPL-3.0-or-later

//! The `pipelines.constellation` channel (task 228): the demodulated symbols of the running
//! pipeline, a few times per second, for the constellation view of the Spectrum Analyzer.
//!
//! The publisher looks at the channel every [`CONSTELLATION_INTERVAL`] and does nothing while no
//! client is subscribed: only then is the source asked for a frame, which makes the demodulator
//! copy one. A message carries at most [`CONSTELLATION_MAX_POINTS`] points normalized by the
//! symbol amplitude and quantized to `i8` (`±127` for `±2`), encoded in Base64, so that it stays
//! under [`CONSTELLATION_MAX_MESSAGE_BYTES`]. The channel is state-like (`Latest`): a slow client
//! gets the newest frame, never a queue. When the pipeline stops, one message without points says
//! so. `docs/modules/swr-api.md#websocket`.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::Serialize;
use swr_core::{Cf32, ChannelEvent, ShutdownSignal};

use crate::system::{ApiContext, format_time};
use crate::ws::channels::CONSTELLATION_CHANNEL;

/// Shortest interval between two messages of the channel (per client, since every client gets
/// the same messages).
pub const CONSTELLATION_INTERVAL: Duration = Duration::from_millis(200);
/// Most points of one message.
pub const CONSTELLATION_MAX_POINTS: usize = 1024;
/// Largest message of the channel, envelope included.
pub const CONSTELLATION_MAX_MESSAGE_BYTES: usize = 3 * 1024;
/// Normalized coordinate that maps to `±127`.
pub const CONSTELLATION_FULL_SCALE: f32 = 2.0;

/// One frame of symbols of a running pipeline.
#[derive(Debug, Clone, PartialEq)]
pub struct ConstellationFrame {
    /// The pipeline instance (or its source device when the instance is not known).
    pub instance: String,
    /// When the frame was taken.
    pub time: SystemTime,
    /// Carrier and timing loops locked; `None` before the demodulator first reported it.
    pub locked: Option<bool>,
    /// Modulation error ratio of the frame, dB (calculated); `None` while unlocked.
    pub mer_db: Option<f64>,
    /// The modulation the points belong to: `bpsk` (ideal points at `±1` on the real axis) or
    /// `qpsk` (ideal points at `±1` on both axes), task 413.
    pub modulation: &'static str,
    /// The symbols divided by the symbol amplitude (of each component).
    pub points: Vec<Cf32>,
}

/// What the channel reads. The composition root implements it over the running pipeline.
pub trait ConstellationSource: Send + Sync {
    /// The newest frame of the running pipeline, asking its demodulator for the next one; `None`
    /// when no pipeline with a constellation runs.
    fn latest(&self) -> Option<Arc<ConstellationFrame>>;
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Body<'a> {
    instance: Option<&'a str>,
    time: Option<String>,
    locked: Option<bool>,
    mer_db: Option<f64>,
    modulation: Option<&'a str>,
    /// Points sent.
    count: usize,
    /// Interleaved `i`, `q` as `i8`, Base64.
    points: String,
}

/// `v` (normalized) as `i8`: `±CONSTELLATION_FULL_SCALE` is `±127`, clipped beyond.
fn quantize(v: f32) -> i8 {
    let scaled = (v * (127.0 / CONSTELLATION_FULL_SCALE)).round();
    #[allow(clippy::cast_possible_truncation)]
    if scaled.is_nan() {
        0
    } else {
        scaled.clamp(-127.0, 127.0) as i8
    }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard Base64 with padding (RFC 4648).
fn base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for (i, shift) in [18u32, 12, 6, 0].into_iter().enumerate() {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> shift) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The JSON data of a message for `frame`; without a frame, the message that says no pipeline
/// runs.
#[must_use]
pub fn encode_constellation(frame: Option<&ConstellationFrame>) -> String {
    let body = frame.map_or(
        Body {
            instance: None,
            time: None,
            locked: None,
            mer_db: None,
            modulation: None,
            count: 0,
            points: String::new(),
        },
        |frame| {
            let points = &frame.points[..frame.points.len().min(CONSTELLATION_MAX_POINTS)];
            let bytes: Vec<u8> = points
                .iter()
                .flat_map(|p| {
                    [
                        quantize(p.re).cast_unsigned(),
                        quantize(p.im).cast_unsigned(),
                    ]
                })
                .collect();
            Body {
                instance: Some(&frame.instance),
                time: Some(format_time(frame.time)),
                locked: frame.locked,
                mer_db: frame.mer_db.filter(|v| v.is_finite()),
                modulation: Some(frame.modulation),
                count: points.len(),
                points: base64(&bytes),
            }
        },
    );
    // Plain data always serializes.
    serde_json::to_string(&body).unwrap_or_default()
}

/// Publishes `pipelines.constellation` until `shutdown` triggers; does nothing without a source.
pub(crate) async fn publish_constellation(context: ApiContext, shutdown: ShutdownSignal) {
    let Some(source) = context.constellation().cloned() else {
        return;
    };
    // The time of the last frame sent; `Some(None)` after the "no pipeline" message.
    let mut sent: Option<Option<SystemTime>> = None;
    loop {
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            () = tokio::time::sleep(CONSTELLATION_INTERVAL) => {}
        }
        if context.hub().subscribers(CONSTELLATION_CHANNEL) == 0 {
            continue;
        }
        let frame = source.latest();
        let time = frame.as_ref().map(|f| f.time);
        if sent == Some(time) {
            continue;
        }
        sent = Some(time);
        context.event_bus().publish(ChannelEvent::new(
            CONSTELLATION_CHANNEL,
            SystemTime::now(),
            encode_constellation(frame.as_deref()),
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_follows_rfc_4648() {
        for (input, expected) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foobar", "Zm9vYmFy"),
            (&[0xFF, 0xFE, 0x00][..], "//4A"),
        ] {
            assert_eq!(base64(input), expected);
        }
    }

    #[test]
    fn coordinates_are_quantized_to_plus_minus_two() {
        assert_eq!(quantize(1.0), 64);
        assert_eq!(quantize(-1.0), -64);
        assert_eq!(quantize(2.0), 127);
        assert_eq!(quantize(-9.0), -127);
        assert_eq!(quantize(f32::NAN), 0);
    }

    #[test]
    fn a_full_frame_stays_under_the_message_limit() {
        let points = (0..CONSTELLATION_MAX_POINTS + 300)
            .map(|i| Cf32::new(if i % 2 == 0 { -1.9 } else { 1.9 }, -1.9))
            .collect();
        let frame = ConstellationFrame {
            instance: "weather-downlink-with-a-rather-long-instance-name".to_owned(),
            time: SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_007),
            locked: Some(true),
            mer_db: Some(-12.345_678_901_234),
            modulation: "qpsk",
            points,
        };
        let data = encode_constellation(Some(&frame));
        let event = ChannelEvent::new(CONSTELLATION_CHANNEL, frame.time, data.clone());
        let message = serde_json::json!({
            "type": "event", "channel": event.channel(), "time": format_time(frame.time),
            "data": serde_json::from_str::<serde_json::Value>(&data).unwrap(),
        })
        .to_string();
        assert!(
            message.len() < CONSTELLATION_MAX_MESSAGE_BYTES,
            "{}",
            message.len()
        );
        let value: serde_json::Value = serde_json::from_str(&data).unwrap();
        assert_eq!(value["count"], CONSTELLATION_MAX_POINTS);
        assert_eq!(value["locked"], true);
        assert_eq!(
            value["points"].as_str().unwrap().len(),
            (CONSTELLATION_MAX_POINTS * 2).div_ceil(3) * 4
        );
        let idle: serde_json::Value = serde_json::from_str(&encode_constellation(None)).unwrap();
        assert_eq!(idle["instance"], serde_json::Value::Null);
        assert_eq!(idle["count"], 0);
    }
}
