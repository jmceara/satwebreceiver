// SPDX-License-Identifier: GPL-3.0-or-later

//! IQ recording (task 064, `docs/modules/swr-dsp.md#iq-recording`): `SigMF` recordings of the samples
//! of a device, in the native format of its driver (ADR-014), written by a lossy subscriber of the
//! acquisition on its own thread, bounded in size and duration, with every loss annotated.
//!
//! The manager knows no device: the composition root injects how to open a subscription to a
//! device ([`SourceOpener`]) and how much space is free ([`FreeSpace`]), and gives it the
//! recordings directory. File names are generated here, never taken from a request.

mod sigmf;
mod writer;

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use serde_json::Value;
use swr_core::{
    ErrorClass, IqBlock, LatencyHistogram, Receiver, ThreadHandle, ThreadManager, ThreadRole,
    ThreadSpec,
};
use time::OffsetDateTime;

pub use sigmf::{
    Capture, LOSS_LABEL, Loss, LossCause, MAX_ANNOTATIONS, MAX_CAPTURES, Metadata, MetadataSummary,
    RecordingInfo, SIGMF_VERSION, SWR_EXTENSION_VERSION, datatype, read_metadata, rfc3339,
};
use writer::{Progress, WRITE_BUFFER, Writer};

/// Extension of the metadata file.
pub const META_EXTENSION: &str = "sigmf-meta";
/// Extension of the data file.
pub const DATA_EXTENSION: &str = "sigmf-data";
/// Most recordings running at the same time.
pub const MAX_ACTIVE: usize = 4;
/// Most recordings returned by a listing (newest first).
pub const MAX_LISTED: usize = 1_000;
/// Longest wait for a writer to finish when a recording is stopped.
pub const STOP_TIMEOUT: Duration = Duration::from_secs(10);

/// Opens a subscription to the samples of a device for a recording, with what is known about the
/// device. Injected by the composition root (it starts the stream when needed).
pub type SourceOpener = Arc<
    dyn Fn(&str) -> Result<(Receiver<IqBlock>, RecordingInfo), Box<swr_core::Error>> + Send + Sync,
>;
/// Space available, in bytes, on the volume of a path; `None` when unknown (the check is then
/// skipped and the listing says so). Injected by the composition root.
pub type FreeSpace = Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

/// Limits of one recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordingLimits {
    /// Largest data file, bytes.
    pub max_bytes: u64,
    /// Longest recording (sample count over the sample rate).
    pub max_duration: Duration,
    /// Free space to keep on the volume: refused below it at start, stopped below it while
    /// recording.
    pub min_free_bytes: u64,
}

impl RecordingLimits {
    /// Smallest `max_bytes`.
    pub const MIN_BYTES: u64 = 1 << 20;
    /// Largest `max_bytes` (1 TiB).
    pub const MAX_BYTES: u64 = 1 << 40;
    /// Longest `max_duration` (24 h).
    pub const MAX_DURATION: Duration = Duration::from_hours(24);

    /// Checks the limits against their hard ranges.
    ///
    /// # Errors
    ///
    /// `InvalidLimit` naming the parameter out of range.
    pub fn check(self) -> Result<Self, RecordingError> {
        if !(Self::MIN_BYTES..=Self::MAX_BYTES).contains(&self.max_bytes) {
            return Err(RecordingError::InvalidLimit {
                parameter: "maxBytes",
            });
        }
        if self.max_duration < Duration::from_secs(1) || self.max_duration > Self::MAX_DURATION {
            return Err(RecordingError::InvalidLimit {
                parameter: "maxDurationSeconds",
            });
        }
        Ok(self)
    }
}

impl Default for RecordingLimits {
    fn default() -> Self {
        Self {
            max_bytes: 4 << 30,
            max_duration: Duration::from_secs(3600),
            min_free_bytes: 512 << 20,
        }
    }
}

/// Why a recording ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    /// Stopped by a request.
    Requested,
    /// Stopped because the application stops.
    Shutdown,
    /// `max_bytes` reached.
    SizeLimit,
    /// `max_duration` reached.
    DurationLimit,
    /// Free space fell below `min_free_bytes`.
    LowSpace,
    /// The subscription ended: the device was released.
    SourceEnded,
    /// The sample format changed (one recording holds one datatype).
    FormatChanged,
    /// The sample rate changed (one recording holds one rate).
    RateChanged,
    /// The disk refused a write.
    WriteFailed,
}

impl StopReason {
    /// Stable name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Requested => "requested",
            Self::Shutdown => "shutdown",
            Self::SizeLimit => "size_limit",
            Self::DurationLimit => "duration_limit",
            Self::LowSpace => "low_space",
            Self::SourceEnded => "source_ended",
            Self::FormatChanged => "format_changed",
            Self::RateChanged => "rate_changed",
            Self::WriteFailed => "write_failed",
        }
    }
}

/// State of a recording in a listing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordingState {
    /// Being written.
    Recording,
    /// Ended and finalized: the hash is in the metadata.
    Complete,
    /// Ended without being finalized (the application stopped abruptly, or the disk failed): the
    /// data written so far is readable.
    Incomplete,
}

impl RecordingState {
    /// Stable name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Recording => "recording",
            Self::Complete => "complete",
            Self::Incomplete => "incomplete",
        }
    }
}

/// One recording as a listing shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordingSummary {
    /// Identifier (also the base name of its two files).
    pub id: String,
    /// Device recorded.
    pub device: String,
    /// State.
    pub state: RecordingState,
    /// Start, RFC 3339 UTC.
    pub started: String,
    /// `SigMF` datatype, once the first block arrived.
    pub datatype: Option<String>,
    /// Sample rate, once the first block arrived.
    pub sample_rate: Option<f64>,
    /// Samples written.
    pub samples: u64,
    /// Size of the data file, bytes.
    pub bytes: u64,
    /// Loss annotations.
    pub losses: u64,
    /// Why it ended, once ended.
    pub stop_reason: Option<String>,
}

/// Errors of the recordings.
#[derive(Debug, thiserror::Error)]
pub enum RecordingError {
    /// The device could not be opened for recording (its own error, for example
    /// `device.not_connected`).
    #[error("{0}")]
    Source(Box<swr_core::Error>),
    /// The device is being recorded already.
    #[error("the device is being recorded already")]
    AlreadyRecording,
    /// [`MAX_ACTIVE`] recordings run already.
    #[error("at most {limit} recordings can run at the same time")]
    TooMany {
        /// The limit.
        limit: usize,
    },
    /// No running recording has this identifier.
    #[error("no running recording has this identifier")]
    NotFound,
    /// Not enough free space to start.
    #[error("not enough free space to record")]
    LowSpace,
    /// A limit is outside its range.
    #[error("the recording limit {parameter} is out of range")]
    InvalidLimit {
        /// Name of the parameter.
        parameter: &'static str,
    },
    /// The writer did not finish within [`STOP_TIMEOUT`] of the stop request (a saturated or
    /// stalled machine). The stop was requested and the writer finishes the files by itself: the
    /// recording is listed with its final state once it does. No summary is invented for it.
    #[error(
        "the recording did not finish within the stop time limit; it finishes in the background"
    )]
    StopTimedOut,
    /// The recordings directory or a file could not be written.
    #[error("the recording files could not be written")]
    Io {
        /// Detail for the log.
        detail: String,
    },
}

impl RecordingError {
    /// Stable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Source(error) => error.code(),
            Self::AlreadyRecording => "dsp.recording_busy",
            Self::TooMany { .. } => "dsp.recording_limit",
            Self::NotFound => "dsp.recording_not_found",
            Self::LowSpace => "dsp.recording_low_space",
            Self::StopTimedOut => "dsp.recording_stop_timeout",
            Self::InvalidLimit { .. } => "dsp.recording_invalid_limit",
            Self::Io { .. } => "dsp.recording_io",
        }
    }

    /// Class.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::Source(error) => error.class(),
            Self::AlreadyRecording => ErrorClass::Conflict,
            Self::TooMany { .. } | Self::LowSpace => ErrorClass::ResourceLimitExceeded,
            Self::NotFound => ErrorClass::NotFound,
            Self::StopTimedOut => ErrorClass::TemporarilyUnavailable,
            Self::InvalidLimit { .. } => ErrorClass::InvalidInput,
            Self::Io { .. } => ErrorClass::Internal,
        }
    }
}

impl From<RecordingError> for swr_core::Error {
    fn from(error: RecordingError) -> Self {
        match error {
            RecordingError::Source(error) => *error,
            RecordingError::Io { detail } => swr_core::Error::new(
                "dsp",
                "dsp.recording_io",
                ErrorClass::Internal,
                "The recording files could not be written.",
            )
            .with_detail(detail),
            other => swr_core::Error::new("dsp", other.code(), other.class(), other.to_string()),
        }
    }
}

fn io(context: &str, error: &std::io::Error) -> RecordingError {
    RecordingError::Io {
        detail: format!("{context}: {error}"),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A running recording.
struct Active {
    device: String,
    handle: ThreadHandle,
    progress: Arc<Progress>,
    shutdown: Arc<AtomicBool>,
    started: SystemTime,
}

struct Inner {
    dir: PathBuf,
    limits: RecordingLimits,
    opener: SourceOpener,
    free_space: FreeSpace,
    threads: ThreadManager,
    recorder: String,
    active: Mutex<HashMap<String, Active>>,
    counter: AtomicU64,
    latency: Arc<LatencyHistogram>,
    /// How long `stop` waits for a writer, in milliseconds ([`STOP_TIMEOUT`] unless changed).
    stop_timeout_ms: AtomicU64,
}

/// The recordings of the application. Cloning shares it.
#[derive(Clone)]
pub struct Recordings {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Recordings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recordings")
            .field("dir", &self.inner.dir)
            .field("active", &lock(&self.inner.active).len())
            .finish_non_exhaustive()
    }
}

impl Recordings {
    /// Recordings in `dir` with default `limits`, opening sources with `opener`, checking space
    /// with `free_space`, writers created by `threads` (role `low_priority`), the metadata naming
    /// `recorder` (`SatWebReceiver <version>`).
    #[must_use]
    pub fn new(
        dir: PathBuf,
        limits: RecordingLimits,
        opener: SourceOpener,
        free_space: FreeSpace,
        threads: ThreadManager,
        recorder: String,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                dir,
                limits,
                opener,
                free_space,
                threads,
                recorder,
                active: Mutex::new(HashMap::new()),
                counter: AtomicU64::new(0),
                latency: Arc::new(LatencyHistogram::default()),
                stop_timeout_ms: AtomicU64::new(
                    u64::try_from(STOP_TIMEOUT.as_millis()).unwrap_or(u64::MAX),
                ),
            }),
        }
    }

    /// Changes how long [`Recordings::stop`] waits for a writer to finish ([`STOP_TIMEOUT`] by
    /// default): for tests that need the wait to end at once.
    pub fn set_stop_timeout(&self, timeout: Duration) {
        self.inner.stop_timeout_ms.store(
            u64::try_from(timeout.as_millis()).unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
    }

    /// The directory of the recordings.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.inner.dir
    }

    /// The latency from acquisition to the write of each recorded block, over every recording
    /// (task 066).
    #[must_use]
    pub fn latency(&self) -> Arc<LatencyHistogram> {
        Arc::clone(&self.inner.latency)
    }

    /// The default limits.
    #[must_use]
    pub fn limits(&self) -> RecordingLimits {
        self.inner.limits
    }

    /// Starts recording `device` with `limits` (the defaults when `None`).
    ///
    /// # Errors
    ///
    /// `InvalidLimit`, `AlreadyRecording`, `TooMany`, `LowSpace`, `Io`, or `Source` with the
    /// device's own error.
    pub fn start(
        &self,
        device: &str,
        limits: Option<RecordingLimits>,
    ) -> Result<RecordingSummary, RecordingError> {
        let limits = limits.unwrap_or(self.inner.limits).check()?;
        self.reap();
        let mut active = lock(&self.inner.active);
        if active.values().any(|a| a.device == device) {
            return Err(RecordingError::AlreadyRecording);
        }
        if active.len() >= MAX_ACTIVE {
            return Err(RecordingError::TooMany { limit: MAX_ACTIVE });
        }
        swr_core::permissions::create_data_dirs(&self.inner.dir)
            .map_err(|e| io("recordings directory", &e))?;
        if (self.inner.free_space)(&self.inner.dir).is_some_and(|free| free < limits.min_free_bytes)
        {
            return Err(RecordingError::LowSpace);
        }
        let (source, info) = (self.inner.opener)(device).map_err(RecordingError::Source)?;
        let started = SystemTime::now();
        let id = self.next_id(started);
        let meta_path = self.inner.dir.join(format!("{id}.{META_EXTENSION}"));
        let data_path = self.inner.dir.join(format!("{id}.{DATA_EXTENSION}"));
        let data = File::options()
            .write(true)
            .create_new(true)
            .open(&data_path)
            .map_err(|e| io("data file", &e))?;
        let meta = Metadata::new(info, self.inner.recorder.clone(), started);
        meta.write(&meta_path)
            .map_err(|e| io("metadata file", &e))?;
        let progress = Arc::new(Progress::default());
        let shutdown = Arc::new(AtomicBool::new(false));
        let mut writer = Some(Writer {
            source,
            data: BufWriter::with_capacity(WRITE_BUFFER, data),
            meta_path: meta_path.clone(),
            data_dir: self.inner.dir.clone(),
            meta,
            limits,
            free_space: Arc::clone(&self.inner.free_space),
            progress: Arc::clone(&progress),
            latency: Arc::clone(&self.inner.latency),
        });
        let flag = Arc::clone(&shutdown);
        let number = self.inner.counter.load(Ordering::Relaxed);
        let handle = self
            .inner
            .threads
            .spawn(
                ThreadSpec::new(format!("swr-rec-{number}"), ThreadRole::LowPriority),
                move |stop| {
                    if let Some(writer) = writer.take() {
                        writer.run(stop, &flag);
                    }
                    Ok(())
                },
            )
            .map_err(|e| RecordingError::Io {
                detail: format!("recording thread: {e}"),
            })?;
        active.insert(
            id.clone(),
            Active {
                device: device.to_owned(),
                handle,
                progress,
                shutdown,
                started,
            },
        );
        drop(active);
        Ok(RecordingSummary {
            id,
            device: device.to_owned(),
            state: RecordingState::Recording,
            started: rfc3339(started),
            datatype: None,
            sample_rate: None,
            samples: 0,
            bytes: 0,
            losses: 0,
            stop_reason: None,
        })
    }

    /// Stops a running recording and returns it as finalized.
    ///
    /// # Errors
    ///
    /// `NotFound` when no running recording has `id`.
    pub fn stop(&self, id: &str) -> Result<RecordingSummary, RecordingError> {
        let active = lock(&self.inner.active)
            .remove(id)
            .ok_or(RecordingError::NotFound)?;
        self.finish(id, &active)
    }

    /// Stops every recording (application shutdown).
    pub fn stop_all(&self) {
        let all: Vec<(String, Active)> = lock(&self.inner.active).drain().collect();
        for (id, active) in all {
            active.shutdown.store(true, Ordering::Release);
            // At shutdown a writer that does not finish in time is left to the process's end.
            let _ = self.finish(&id, &active);
        }
    }

    /// Stops the writer and reads the finished recording. A writer that does not end within
    /// [`STOP_TIMEOUT`] is reported as such: its sidecar still says `recording` and its counters
    /// are not final, so a summary made of them (state `incomplete`, no samples) would say that
    /// the recording is lost when it is only late.
    fn finish(&self, id: &str, active: &Active) -> Result<RecordingSummary, RecordingError> {
        active.handle.stop();
        let wait = Duration::from_millis(self.inner.stop_timeout_ms.load(Ordering::Relaxed));
        if active.handle.join_timeout(wait).is_none() {
            return Err(RecordingError::StopTimedOut);
        }
        Ok(summary_of(&self.inner.dir, id).unwrap_or_else(|| active_summary(id, active)))
    }

    /// Forgets the recordings whose writer ended by itself (a limit, the device released).
    fn reap(&self) {
        let ended: Vec<(String, Active)> = {
            let mut active = lock(&self.inner.active);
            let ids: Vec<String> = active
                .iter()
                .filter(|(_, a)| {
                    a.handle
                        .info()
                        .is_none_or(|info| info.state != swr_core::ThreadState::Running)
                })
                .map(|(id, _)| id.clone())
                .collect();
            ids.into_iter()
                .filter_map(|id| active.remove(&id).map(|a| (id, a)))
                .collect()
        };
        for (_, active) in ended {
            let _ = active.handle.join_timeout(STOP_TIMEOUT);
        }
    }

    /// The recordings of the directory, newest first: the running ones with their progress, the
    /// others from their metadata.
    ///
    /// # Errors
    ///
    /// `Io` when the directory exists but cannot be read.
    pub fn list(&self) -> Result<Vec<RecordingSummary>, RecordingError> {
        self.reap();
        let running: HashMap<String, RecordingSummary> = lock(&self.inner.active)
            .iter()
            .map(|(id, a)| {
                let mut summary =
                    summary_of(&self.inner.dir, id).unwrap_or_else(|| active_summary(id, a));
                summary.state = RecordingState::Recording;
                summary.samples = a.progress.samples.load(Ordering::Relaxed);
                summary.bytes = a.progress.bytes.load(Ordering::Relaxed);
                summary.losses = a.progress.losses.load(Ordering::Relaxed);
                (id.clone(), summary)
            })
            .collect();
        let entries = match fs::read_dir(&self.inner.dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok(running.into_values().collect());
            }
            Err(e) => return Err(io("recordings directory", &e)),
        };
        let mut ids: Vec<String> = entries
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                let id = name.strip_suffix(&format!(".{META_EXTENSION}"))?;
                is_recording_id(id).then(|| id.to_owned())
            })
            .collect();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        ids.truncate(MAX_LISTED);
        Ok(ids
            .into_iter()
            .filter_map(|id| {
                running
                    .get(&id)
                    .cloned()
                    .or_else(|| summary_of(&self.inner.dir, &id))
            })
            .collect())
    }

    /// `iq-<YYYYMMDDTHHMMSSZ>-<n>`: sortable by time, unique within the process.
    fn next_id(&self, started: SystemTime) -> String {
        let t = OffsetDateTime::from(started);
        let n = self.inner.counter.fetch_add(1, Ordering::Relaxed);
        format!(
            "iq-{:04}{:02}{:02}t{:02}{:02}{:02}z-{n:03}",
            t.year(),
            u8::from(t.month()),
            t.day(),
            t.hour(),
            t.minute(),
            t.second()
        )
    }
}

/// Whether `id` has the shape of a generated identifier.
fn is_recording_id(id: &str) -> bool {
    id.starts_with("iq-")
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn active_summary(id: &str, active: &Active) -> RecordingSummary {
    RecordingSummary {
        id: id.to_owned(),
        device: active.device.clone(),
        state: RecordingState::Recording,
        started: rfc3339(active.started),
        datatype: None,
        sample_rate: None,
        samples: active.progress.samples.load(Ordering::Relaxed),
        bytes: active.progress.bytes.load(Ordering::Relaxed),
        losses: active.progress.losses.load(Ordering::Relaxed),
        stop_reason: None,
    }
}

/// A recording from its metadata file and the size of its data file.
fn summary_of(dir: &Path, id: &str) -> Option<RecordingSummary> {
    let text = fs::read(dir.join(format!("{id}.{META_EXTENSION}"))).ok()?;
    let doc: Value = serde_json::from_slice(&text).ok()?;
    let global = doc.get("global")?;
    let text_of = |key: &str| global.get(key).and_then(Value::as_str).map(str::to_owned);
    let bytes = fs::metadata(dir.join(format!("{id}.{DATA_EXTENSION}"))).map_or(0, |m| m.len());
    let state = match text_of("swr:state").as_deref() {
        Some("complete") => RecordingState::Complete,
        // A sidecar still saying `recording` belongs to a writer that never finalized it.
        _ => RecordingState::Incomplete,
    };
    Some(RecordingSummary {
        id: id.to_owned(),
        device: text_of("swr:device").unwrap_or_default(),
        state,
        started: text_of("swr:started").unwrap_or_default(),
        datatype: text_of("core:datatype"),
        sample_rate: global.get("core:sample_rate").and_then(Value::as_f64),
        samples: global
            .get("swr:samples")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        bytes,
        losses: doc
            .get("annotations")
            .and_then(Value::as_array)
            .map_or(0, |a| u64::try_from(a.len()).unwrap_or(u64::MAX)),
        stop_reason: text_of("swr:stop_reason"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_are_checked() {
        assert!(RecordingLimits::default().check().is_ok());
        let tiny = RecordingLimits {
            max_bytes: 1,
            ..RecordingLimits::default()
        };
        assert!(matches!(
            tiny.check(),
            Err(RecordingError::InvalidLimit {
                parameter: "maxBytes"
            })
        ));
        let long = RecordingLimits {
            max_duration: Duration::from_hours(25),
            ..RecordingLimits::default()
        };
        assert!(long.check().is_err());
    }

    #[test]
    fn identifiers_are_recognized() {
        assert!(is_recording_id("iq-20261112t050457z-000"));
        assert!(!is_recording_id("../etc"));
        assert!(!is_recording_id("iq-ABC"));
        assert!(!is_recording_id("other"));
    }

    #[test]
    fn codes_and_classes() {
        for (error, code) in [
            (RecordingError::AlreadyRecording, "dsp.recording_busy"),
            (RecordingError::TooMany { limit: 4 }, "dsp.recording_limit"),
            (RecordingError::NotFound, "dsp.recording_not_found"),
            (RecordingError::LowSpace, "dsp.recording_low_space"),
            (
                RecordingError::InvalidLimit { parameter: "x" },
                "dsp.recording_invalid_limit",
            ),
            (
                RecordingError::Io {
                    detail: String::new(),
                },
                "dsp.recording_io",
            ),
        ] {
            assert_eq!(error.code(), code);
            assert!(crate::ERROR_CODES.contains(&code), "{code}");
            let core: swr_core::Error = error.into();
            assert_eq!(core.code(), code);
        }
    }
}
