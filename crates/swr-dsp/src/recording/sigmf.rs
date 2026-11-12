// SPDX-License-Identifier: GPL-3.0-or-later

//! The `SigMF` metadata of a recording (`docs/development/reference-data.md#iq-recordings-sigmf`,
//! ADR-014): built in memory, written atomically (temporary file, then rename) when the recording
//! starts and again when it ends.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::SystemTime;

use serde_json::{Map, Value, json};
use swr_core::SampleFormat;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// `SigMF` version the metadata follows.
pub const SIGMF_VERSION: &str = "1.2.6";
/// Version of the project's `swr` extension.
pub const SWR_EXTENSION_VERSION: &str = "1.0.0";
/// Label of a sample-loss annotation.
pub const LOSS_LABEL: &str = "swr:sample-loss";
/// Most annotations kept in one recording; further losses are only counted.
pub const MAX_ANNOTATIONS: usize = 10_000;
/// Most captures kept in one recording; further retunes are only counted.
pub const MAX_CAPTURES: usize = 1_000;

/// The `SigMF` `core:datatype` of a native format.
#[must_use]
pub fn datatype(format: SampleFormat) -> &'static str {
    match format {
        SampleFormat::Cu8 => "cu8",
        SampleFormat::Cs16 => "ci16_le",
        SampleFormat::Cf32 => "cf32_le",
    }
}

/// RFC 3339 UTC text of a time (`Z` suffix).
#[must_use]
pub fn rfc3339(time: SystemTime) -> String {
    OffsetDateTime::from(time)
        .format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_owned())
}

/// Where a loss came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LossCause {
    /// The recorder's own queue was full: the disk did not keep up.
    Queue,
    /// Acquisition lost samples before the recorder (driver, empty pool, timing).
    Acquisition,
}

impl LossCause {
    fn name(self) -> &'static str {
        match self {
            Self::Queue => "queue",
            Self::Acquisition => "acquisition",
        }
    }
}

/// A capture segment: from `sample_start`, at `frequency_hz`, beginning at `datetime`.
#[derive(Clone, Debug, PartialEq)]
pub struct Capture {
    /// Index of its first sample in the data file.
    pub sample_start: u64,
    /// Center frequency in hertz.
    pub frequency_hz: u64,
    /// Wall-clock time of its first sample.
    pub datetime: Option<SystemTime>,
}

/// A loss marker: samples are missing just before `sample_start`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loss {
    /// Index of the first sample after the gap.
    pub sample_start: u64,
    /// Blocks missing, when known (`None` for a loss reported by acquisition).
    pub lost_blocks: Option<u64>,
    /// Samples missing, estimated from the block length, when known.
    pub lost_samples_estimate: Option<u64>,
    /// Where it came from.
    pub cause: LossCause,
}

/// What a recording knows about its device, given by the caller.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecordingInfo {
    /// Identifier of the device in the device manager.
    pub device: String,
    /// Model and serial (`core:hw`).
    pub hardware: String,
    /// Gain settings as reported by the driver (`swr:gain`).
    pub gain: BTreeMap<String, f64>,
    /// Bias-T state (`swr:bias_tee`), `None` when the device has none or it is unknown.
    pub bias_tee: Option<bool>,
}

/// The metadata of one recording.
#[derive(Clone, Debug)]
pub struct Metadata {
    pub(crate) info: RecordingInfo,
    pub(crate) recorder: String,
    pub(crate) format: Option<SampleFormat>,
    pub(crate) sample_rate: f64,
    pub(crate) captures: Vec<Capture>,
    pub(crate) captures_dropped: u64,
    pub(crate) losses: Vec<Loss>,
    pub(crate) losses_dropped: u64,
    pub(crate) state: &'static str,
    pub(crate) stop_reason: Option<&'static str>,
    pub(crate) samples: u64,
    pub(crate) sha512: Option<String>,
    pub(crate) started: SystemTime,
}

impl Metadata {
    pub(crate) fn new(info: RecordingInfo, recorder: String, started: SystemTime) -> Self {
        Self {
            info,
            recorder,
            format: None,
            sample_rate: 0.0,
            captures: Vec::new(),
            captures_dropped: 0,
            losses: Vec::new(),
            losses_dropped: 0,
            state: "recording",
            stop_reason: None,
            samples: 0,
            sha512: None,
            started,
        }
    }

    pub(crate) fn add_capture(&mut self, capture: Capture) {
        if self.captures.len() < MAX_CAPTURES {
            self.captures.push(capture);
        } else {
            self.captures_dropped += 1;
        }
    }

    pub(crate) fn add_loss(&mut self, loss: Loss) {
        if self.losses.len() < MAX_ANNOTATIONS {
            self.losses.push(loss);
        } else {
            self.losses_dropped += 1;
        }
    }

    /// The `SigMF` document.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut global = Map::new();
        if let Some(format) = self.format {
            global.insert("core:datatype".into(), json!(datatype(format)));
        }
        global.insert("core:version".into(), json!(SIGMF_VERSION));
        if self.sample_rate > 0.0 {
            global.insert("core:sample_rate".into(), json!(self.sample_rate));
        }
        if let Some(hash) = &self.sha512 {
            global.insert("core:sha512".into(), json!(hash));
        }
        global.insert("core:hw".into(), json!(self.info.hardware));
        global.insert("core:recorder".into(), json!(self.recorder));
        global.insert(
            "core:extensions".into(),
            json!([{ "name": "swr", "version": SWR_EXTENSION_VERSION, "optional": true }]),
        );
        global.insert("swr:device".into(), json!(self.info.device));
        global.insert("swr:state".into(), json!(self.state));
        global.insert("swr:started".into(), json!(rfc3339(self.started)));
        if let Some(reason) = self.stop_reason {
            global.insert("swr:stop_reason".into(), json!(reason));
        }
        global.insert("swr:samples".into(), json!(self.samples));
        if self.captures_dropped > 0 {
            global.insert("swr:captures_dropped".into(), json!(self.captures_dropped));
        }
        if self.losses_dropped > 0 {
            global.insert("swr:annotations_dropped".into(), json!(self.losses_dropped));
        }
        let captures: Vec<Value> = self
            .captures
            .iter()
            .enumerate()
            .map(|(index, capture)| {
                let mut object = Map::new();
                object.insert("core:sample_start".into(), json!(capture.sample_start));
                #[allow(clippy::cast_precision_loss)] // frequencies are far below 2^52 Hz
                object.insert("core:frequency".into(), json!(capture.frequency_hz as f64));
                if let Some(time) = capture.datetime {
                    object.insert("core:datetime".into(), json!(rfc3339(time)));
                }
                if index == 0 {
                    object.insert("swr:gain".into(), json!(self.info.gain));
                    if let Some(bias) = self.info.bias_tee {
                        object.insert("swr:bias_tee".into(), json!(bias));
                    }
                }
                Value::Object(object)
            })
            .collect();
        let annotations: Vec<Value> = self
            .losses
            .iter()
            .map(|loss| {
                let mut object = Map::new();
                object.insert("core:sample_start".into(), json!(loss.sample_start));
                object.insert("core:sample_count".into(), json!(1));
                object.insert("core:label".into(), json!(LOSS_LABEL));
                object.insert("swr:cause".into(), json!(loss.cause.name()));
                if let Some(blocks) = loss.lost_blocks {
                    object.insert("swr:lost_blocks".into(), json!(blocks));
                }
                if let Some(samples) = loss.lost_samples_estimate {
                    object.insert("swr:lost_samples_estimate".into(), json!(samples));
                }
                Value::Object(object)
            })
            .collect();
        json!({ "global": global, "captures": captures, "annotations": annotations })
    }

    /// Writes the document to `path` atomically: a temporary file next to it, synced, then
    /// renamed over it. A reader never sees a half-written document.
    pub(crate) fn write(&self, path: &Path) -> std::io::Result<()> {
        let mut temporary = path.as_os_str().to_owned();
        temporary.push(".tmp");
        let temporary = std::path::PathBuf::from(temporary);
        let text = serde_json::to_vec_pretty(&self.to_json()).map_err(std::io::Error::other)?;
        {
            let mut file = fs::File::create(&temporary)?;
            file.write_all(&text)?;
            file.sync_all()?;
        }
        fs::rename(&temporary, path)
    }
}

/// What playback needs from a `SigMF` metadata file (task 065): datatype, sample rate, the first
/// capture's frequency and the positions of the loss annotations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MetadataSummary {
    /// `core:datatype`.
    pub datatype: String,
    /// `core:sample_rate`.
    pub sample_rate: f64,
    /// `core:frequency` of the first capture.
    pub frequency_hz: Option<f64>,
    /// `core:sample_start` of every `swr:sample-loss` annotation, at most [`MAX_ANNOTATIONS`].
    pub losses: Vec<u64>,
}

/// Reads the metadata of a recording; `None` when it is not JSON or lacks the datatype or the
/// sample rate.
#[must_use]
pub fn read_metadata(bytes: &[u8]) -> Option<MetadataSummary> {
    let doc: Value = serde_json::from_slice(bytes).ok()?;
    let global = doc.get("global")?;
    Some(MetadataSummary {
        datatype: global.get("core:datatype")?.as_str()?.to_owned(),
        sample_rate: global.get("core:sample_rate")?.as_f64()?,
        frequency_hz: doc
            .get("captures")
            .and_then(Value::as_array)
            .and_then(|c| c.first())
            .and_then(|c| c.get("core:frequency"))
            .and_then(Value::as_f64),
        losses: doc
            .get("annotations")
            .and_then(Value::as_array)
            .map(|annotations| {
                annotations
                    .iter()
                    .filter(|a| a.get("core:label").and_then(Value::as_str) == Some(LOSS_LABEL))
                    .filter_map(|a| a.get("core:sample_start").and_then(Value::as_u64))
                    .take(MAX_ANNOTATIONS)
                    .collect()
            })
            .unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn datatypes_follow_sigmf() {
        assert_eq!(datatype(SampleFormat::Cu8), "cu8");
        assert_eq!(datatype(SampleFormat::Cs16), "ci16_le");
        assert_eq!(datatype(SampleFormat::Cf32), "cf32_le");
    }

    #[test]
    fn times_are_rfc_3339_utc() {
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_794_459_897);
        assert_eq!(rfc3339(time), "2026-11-12T05:04:57Z");
    }

    #[test]
    fn the_document_holds_the_required_fields() {
        let mut gain = BTreeMap::new();
        gain.insert("lna".to_owned(), 10.0);
        let mut meta = Metadata::new(
            RecordingInfo {
                device: "airspy:sn:1".to_owned(),
                hardware: "Airspy Mini 1".to_owned(),
                gain,
                bias_tee: Some(false),
            },
            "SatWebReceiver 0.1.0".to_owned(),
            SystemTime::UNIX_EPOCH,
        );
        meta.format = Some(SampleFormat::Cs16);
        meta.sample_rate = 3e6;
        meta.add_capture(Capture {
            sample_start: 0,
            frequency_hz: 1_694_100_000,
            datetime: Some(SystemTime::UNIX_EPOCH),
        });
        meta.add_loss(Loss {
            sample_start: 4096,
            lost_blocks: Some(2),
            lost_samples_estimate: Some(8192),
            cause: LossCause::Queue,
        });
        meta.sha512 = Some("ab".to_owned());
        meta.state = "complete";
        meta.stop_reason = Some("requested");
        let doc = meta.to_json();
        let global = &doc["global"];
        assert_eq!(global["core:datatype"], "ci16_le");
        assert_eq!(global["core:version"], SIGMF_VERSION);
        assert_eq!(global["core:sample_rate"], 3e6);
        assert_eq!(global["core:sha512"], "ab");
        assert_eq!(global["core:hw"], "Airspy Mini 1");
        assert_eq!(global["core:recorder"], "SatWebReceiver 0.1.0");
        assert_eq!(global["core:extensions"][0]["name"], "swr");
        assert_eq!(global["swr:state"], "complete");
        let capture = &doc["captures"][0];
        assert_eq!(capture["core:sample_start"], 0);
        assert_eq!(capture["core:frequency"], 1_694_100_000.0);
        assert_eq!(capture["core:datetime"], "1970-01-01T00:00:00Z");
        assert_eq!(capture["swr:gain"]["lna"], 10.0);
        assert_eq!(capture["swr:bias_tee"], false);
        let annotation = &doc["annotations"][0];
        assert_eq!(annotation["core:label"], LOSS_LABEL);
        assert_eq!(annotation["core:sample_start"], 4096);
        assert_eq!(annotation["swr:lost_blocks"], 2);
        assert_eq!(annotation["swr:cause"], "queue");
    }

    #[test]
    fn metadata_is_read_back_for_playback() {
        let mut meta = Metadata::new(
            RecordingInfo::default(),
            "r".to_owned(),
            SystemTime::UNIX_EPOCH,
        );
        meta.format = Some(SampleFormat::Cu8);
        meta.sample_rate = 250_000.0;
        meta.add_capture(Capture {
            sample_start: 0,
            frequency_hz: 137_100_000,
            datetime: None,
        });
        meta.add_loss(Loss {
            sample_start: 4096,
            lost_blocks: Some(1),
            lost_samples_estimate: None,
            cause: LossCause::Queue,
        });
        let bytes = serde_json::to_vec(&meta.to_json()).unwrap_or_default();
        let summary = read_metadata(&bytes).unwrap_or_default();
        assert_eq!(summary.datatype, "cu8");
        assert_eq!(summary.sample_rate, 250_000.0);
        assert_eq!(summary.frequency_hz, Some(137_100_000.0));
        assert_eq!(summary.losses, [4096]);
        assert_eq!(read_metadata(b"not json"), None);
        assert_eq!(read_metadata(br#"{"global":{}}"#), None);
    }

    #[test]
    fn annotations_and_captures_are_bounded() {
        let mut meta = Metadata::new(
            RecordingInfo::default(),
            "r".to_owned(),
            SystemTime::UNIX_EPOCH,
        );
        for n in 0..(MAX_ANNOTATIONS as u64 + 5) {
            meta.add_loss(Loss {
                sample_start: n,
                lost_blocks: None,
                lost_samples_estimate: None,
                cause: LossCause::Acquisition,
            });
        }
        assert_eq!(meta.losses.len(), MAX_ANNOTATIONS);
        assert_eq!(meta.to_json()["global"]["swr:annotations_dropped"], 5);
    }
}
