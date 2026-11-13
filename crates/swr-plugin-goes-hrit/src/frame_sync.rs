// SPDX-License-Identifier: GPL-3.0-or-later

//! Frame synchronization of the GOES-R HRIT soft symbols (task 079): the stage
//! `goes-hrit.frame_sync` wraps the generic synchronizer of `swr-decoder` with the coded sync
//! pattern and frame length of the parameter set ([`crate::protocol`]) and the thresholds of its
//! parameters (`docs/modules/swr-plugin-goes-hrit.md#frame-synchronization`).
//!
//! Lock state reaches the engine as the stage status (`LockLost` while not locked) and the
//! well-known counters of contract 1.4; the [`SyncReport`] cell also holds the state, the quality
//! of the last marker and an event bus with one event per change of state.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use swr_core::{EventBus, FrameUnit, Unit, UnitKind};
use swr_decoder::sync::{
    FrameSync, FrameSyncConfig, SyncOutput, SyncPattern, SyncState, Transition, write_frame,
};
use swr_plugin::{
    BuildContext, BuildError, DataKind, KnownCounters, Outcome, Output, ParameterDescriptor,
    ParameterError, ParameterKind, ParameterSet, ParameterValue, PortAttributes, PortSpec,
    STAGE_CONTRACT, Stage, StageCounters, StageFactory, StageInfo, StageStatus, Version, WellKnown,
};

use crate::demod::BLOCK_MARGIN;
use crate::protocol::{HritSignal, PHASE_AMBIGUITIES, coded_sync_pattern, frame_symbols};

/// Stage kind.
pub const KIND: &str = "goes-hrit.frame_sync";

/// Default largest marker distance of a candidate and of a confirming marker (of 52 symbols).
pub const DEFAULT_SEARCH_THRESHOLD: i64 = 8;
/// Default largest marker distance accepted while locked.
pub const DEFAULT_TRACK_THRESHOLD: i64 = 16;
/// Default markers that confirm a lock.
pub const DEFAULT_CONFIRM: i64 = 2;
/// Default consecutive misses tolerated while locked.
pub const DEFAULT_TOLERATE: i64 = 4;
/// Default symbols searched on each side of the expected marker while locked.
pub const DEFAULT_SLIP_WINDOW: i64 = 2;

/// The synchronizer configuration of the GOES-R HRIT frames with the given thresholds: the coded
/// pattern and frame length of the parameter set, both polarities resolved.
///
/// # Errors
///
/// The refusal of `swr-decoder` for values out of range.
pub fn sync_config(
    search_threshold: u32,
    track_threshold: u32,
    confirm: u32,
    tolerate: u32,
    slip_window: usize,
) -> Result<FrameSyncConfig, swr_decoder::DecoderError> {
    let (pattern, offset) = coded_sync_pattern();
    let config = FrameSyncConfig {
        pattern: SyncPattern::new(&pattern, offset)?,
        frame_symbols: frame_symbols(),
        resolve_inversion: PHASE_AMBIGUITIES == 2,
        search_threshold,
        track_threshold,
        confirm,
        tolerate,
        slip_window,
    };
    FrameSync::new(&config).map(|_| config)
}

/// [`sync_config`] with the default parameters.
///
/// # Errors
///
/// None with the defaults; the signature follows [`sync_config`].
pub fn default_sync_config() -> Result<FrameSyncConfig, swr_decoder::DecoderError> {
    #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
    sync_config(
        DEFAULT_SEARCH_THRESHOLD as u32,
        DEFAULT_TRACK_THRESHOLD as u32,
        DEFAULT_CONFIRM as u32,
        DEFAULT_TOLERATE as u32,
        DEFAULT_SLIP_WINDOW as usize,
    )
}

/// A change of frame lock state, as published on [`SyncReport::events`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameSyncEvent {
    /// The change, with its position in symbols since the stage started or was reset.
    pub transition: Transition,
    /// Wall-clock time it was decided.
    pub time: SystemTime,
}

/// A snapshot of the frame synchronization: measured values, not estimates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameSyncStatus {
    /// Lock state; `None` before the stage has taken any symbol.
    pub state: Option<SyncState>,
    /// Distance of the last marker examined (of the pattern's 52 symbols).
    pub last_marker_distance: Option<u32>,
    /// Frames delivered.
    pub frames: u64,
    /// Markers accepted with at least one symbol in error.
    pub markers_with_errors: u64,
    /// Markers missed while locked.
    pub markers_missed: u64,
    /// Slips.
    pub slips: u64,
    /// Lock acquisitions.
    pub acquisitions: u64,
    /// Lock losses.
    pub losses: u64,
    /// Candidates that the confirmation refused.
    pub candidates_rejected: u64,
}

const STATE_NONE: u64 = 0;
const ABSENT: u64 = u64::MAX;

/// Shared cell of one frame synchronization stage: written by the stage once per reporting
/// interval and at each change of state (relaxed atomics, no lock on the data path), read at any
/// time.
#[derive(Debug)]
pub struct SyncReport {
    interval: std::time::Duration,
    state: AtomicU64,
    last_distance: AtomicU64,
    counters: [AtomicU64; 7],
    events: EventBus<FrameSyncEvent>,
}

impl SyncReport {
    /// A cell updated every `interval` (at least 10 ms).
    #[must_use]
    pub fn new(interval: std::time::Duration) -> Self {
        Self {
            interval: interval.max(std::time::Duration::from_millis(10)),
            state: AtomicU64::new(STATE_NONE),
            last_distance: AtomicU64::new(ABSENT),
            counters: std::array::from_fn(|_| AtomicU64::new(0)),
            events: EventBus::new(),
        }
    }

    /// The bus of the changes of lock state (one event per change; never blocks the stage).
    #[must_use]
    pub fn events(&self) -> &EventBus<FrameSyncEvent> {
        &self.events
    }

    /// The latest status.
    #[must_use]
    pub fn snapshot(&self) -> FrameSyncStatus {
        let c = |i: usize| self.counters[i].load(Ordering::Relaxed);
        let distance = self.last_distance.load(Ordering::Relaxed);
        FrameSyncStatus {
            state: decode_state(self.state.load(Ordering::Relaxed)),
            last_marker_distance: (distance != ABSENT)
                .then(|| u32::try_from(distance).unwrap_or(u32::MAX)),
            frames: c(0),
            markers_with_errors: c(1),
            markers_missed: c(2),
            slips: c(3),
            acquisitions: c(4),
            losses: c(5),
            candidates_rejected: c(6),
        }
    }

    fn store(&self, sync: &FrameSync) {
        self.state
            .store(encode_state(sync.state()), Ordering::Relaxed);
        self.last_distance.store(
            sync.last_distance().map_or(ABSENT, u64::from),
            Ordering::Relaxed,
        );
        let c = sync.counters();
        for (slot, value) in self.counters.iter().zip([
            c.frames,
            c.markers_with_errors,
            c.markers_missed,
            c.slips,
            c.acquisitions,
            c.losses,
            c.candidates_rejected,
        ]) {
            slot.store(value, Ordering::Relaxed);
        }
    }
}

impl Default for SyncReport {
    /// Interval of 1 s.
    fn default() -> Self {
        Self::new(std::time::Duration::from_secs(1))
    }
}

fn encode_state(state: SyncState) -> u64 {
    match state {
        SyncState::Searching => 1,
        SyncState::Locked => 2,
        SyncState::Lost => 3,
    }
}

fn decode_state(value: u64) -> Option<SyncState> {
    match value {
        1 => Some(SyncState::Searching),
        2 => Some(SyncState::Locked),
        3 => Some(SyncState::Lost),
        _ => None,
    }
}

/// The factory of `goes-hrit.frame_sync`.
pub struct FrameSyncFactory {
    parameters: Vec<ParameterDescriptor>,
    report: Arc<SyncReport>,
}

impl FrameSyncFactory {
    /// A factory for `signal` whose stages publish into `report`.
    #[must_use]
    pub fn new(signal: &HritSignal, report: Arc<SyncReport>) -> Self {
        let _ = signal;
        let integer = |key: &str, min: i64, max: i64, default: i64, unit: Option<&str>| {
            let d = ParameterDescriptor::new(
                key,
                ParameterKind::Integer { min, max, step: 1 },
                ParameterValue::Integer(default),
            )
            .described_by(&format!("stage.{KIND}.{key}"));
            match unit {
                Some(u) => d.unit(u),
                None => d,
            }
        };
        let (pattern, _) = coded_sync_pattern();
        let longest = i64::try_from(pattern.len()).unwrap_or(1) - 1;
        Self {
            parameters: vec![
                integer(
                    "search_threshold",
                    0,
                    longest,
                    DEFAULT_SEARCH_THRESHOLD,
                    Some("symbols"),
                ),
                integer(
                    "track_threshold",
                    0,
                    longest,
                    DEFAULT_TRACK_THRESHOLD,
                    Some("symbols"),
                ),
                integer("confirm", 1, 4, DEFAULT_CONFIRM, Some("frames")),
                integer("tolerate", 0, 64, DEFAULT_TOLERATE, Some("frames")),
                integer("slip_window", 0, 64, DEFAULT_SLIP_WINDOW, Some("symbols")),
            ],
            report,
        }
    }
}

fn refused(parameter: &str, reason: &str) -> BuildError {
    BuildError {
        code: "goes_hrit.stage_build_failed",
        message: format!("parameter `{parameter}`: {reason}"),
    }
}

impl StageFactory for FrameSyncFactory {
    fn kind(&self) -> &str {
        KIND
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &self.parameters
    }

    fn build(
        &self,
        parameters: &ParameterSet,
        context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        let get = |key| {
            parameters
                .integer(key)
                .and_then(|v| u32::try_from(v).ok())
                .unwrap_or(0)
        };
        if get("track_threshold") < get("search_threshold") {
            return Err(refused(
                "track_threshold",
                "must be at least search_threshold",
            ));
        }
        let config = sync_config(
            get("search_threshold"),
            get("track_threshold"),
            get("confirm"),
            get("tolerate"),
            get("slip_window") as usize,
        )
        .map_err(|e| refused("slip_window", &e.to_string()))?;
        let pattern_len = config.pattern.len();
        let sync = FrameSync::new(&config).map_err(|e| refused("slip_window", &e.to_string()))?;
        let input_bound = context.block_samples().max(1) + BLOCK_MARGIN;
        let frame = frame_symbols();
        let max_outputs = sync.max_frames(input_bound);
        let rate = if context.input_rate > 0.0 {
            context.input_rate
        } else {
            1.0
        };
        Ok(Box::new(FrameSyncStage {
            info: StageInfo {
                kind: KIND.to_owned(),
                name: "Frame synchronization".to_owned(),
                version: Version::new(1, 0, 0),
                contract: STAGE_CONTRACT,
                input: Some(PortSpec {
                    kind: DataKind::SoftSymbols,
                    attributes: PortAttributes::default(),
                    max_unit: input_bound,
                }),
                output: Some(PortSpec {
                    kind: DataKind::Frames,
                    attributes: PortAttributes {
                        sample_format: None,
                        unit_size: Some(frame),
                    },
                    max_unit: frame,
                }),
                max_outputs_per_input: max_outputs,
            },
            sync,
            scratch: vec![0u8; frame],
            input_bound,
            counters: StageCounters::default(),
            sequence: 0,
            report: Arc::clone(&self.report),
            interval: interval_symbols(&self.report, rate),
            since_report: 0,
            pattern_len,
        }))
    }
}

fn interval_symbols(report: &SyncReport, rate: f64) -> u64 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = (report.interval.as_secs_f64() * rate).round() as u64;
    n.max(1)
}

/// The stage.
struct FrameSyncStage {
    info: StageInfo,
    sync: FrameSync,
    scratch: Vec<u8>,
    input_bound: usize,
    counters: StageCounters,
    sequence: u64,
    report: Arc<SyncReport>,
    interval: u64,
    since_report: u64,
    pattern_len: usize,
}

impl Stage for FrameSyncStage {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        if output.room() == 0 {
            return Outcome::OutputFull;
        }
        self.counters.units_in += 1;
        let header = input.header();
        let Unit::SoftBits(soft) = input else {
            self.counters.data_errors += 1;
            return Outcome::DataError { count: 1 };
        };
        let symbols = soft.data();
        if symbols.len() > self.input_bound {
            self.counters.data_errors += 1;
            if header.discontinuity {
                output.mark_discontinuity();
            }
            return Outcome::DataError { count: 1 };
        }
        let Self {
            sync,
            scratch,
            counters,
            sequence,
            report,
            pattern_len,
            ..
        } = self;
        // The marker goes onto the next frame written, after the alignment is forgotten.
        if header.discontinuity {
            output.mark_discontinuity();
        }
        let mut lost_frames = 0u64;
        let mut produced = 0u64;
        let mut changed = false;
        let mut handle = |o: SyncOutput<'_>| match o {
            SyncOutput::Frame(info, frame) => {
                write_frame(frame, info.ambiguity, scratch);
                let spare = match output.spare(UnitKind::Frame) {
                    Some(Unit::Frame(unit)) => Some(unit),
                    _ => None,
                };
                let Some(mut unit) = spare.or_else(|| FrameUnit::with_bound(scratch.len()).ok())
                else {
                    lost_frames += 1;
                    return;
                };
                if unit.set(scratch).is_err() {
                    lost_frames += 1;
                    return;
                }
                unit.sync_errors = info.distance;
                unit.ambiguity = Some(info.ambiguity.index());
                unit.header.sequence = *sequence;
                unit.header.time = header.time;
                #[allow(clippy::cast_precision_loss)]
                {
                    unit.header.quality.error_rate =
                        Some((info.distance as f32 / *pattern_len as f32).min(1.0));
                }
                *sequence += 1;
                if output.push(Unit::Frame(unit)).is_some() {
                    lost_frames += 1;
                } else {
                    counters.units_out += 1;
                    produced += 1;
                }
            }
            SyncOutput::Transition(transition) => {
                changed = true;
                // Frames after a re-acquisition do not follow the frames before the loss.
                if transition.to == SyncState::Locked && transition.from == SyncState::Lost {
                    output.mark_discontinuity();
                }
                report.events().publish(FrameSyncEvent {
                    transition,
                    time: SystemTime::now(),
                });
            }
        };
        if header.discontinuity {
            sync.discontinuity(&mut handle);
        }
        sync.push(symbols, &mut handle);
        self.since_report += symbols.len() as u64;
        if changed || self.since_report >= self.interval {
            self.report.store(&self.sync);
            if self.since_report >= self.interval {
                self.since_report = 0;
            }
        }
        if lost_frames > 0 {
            self.counters.data_errors += lost_frames;
            return Outcome::DataError {
                count: u32::try_from(lost_frames).unwrap_or(u32::MAX),
            };
        }
        if produced == 0 {
            return Outcome::NeedsMoreInput;
        }
        Outcome::Processed
    }

    fn flush(&mut self, _output: &mut Output) -> Outcome {
        // A frame not yet complete at the end of the stream is not delivered.
        self.report.store(&self.sync);
        Outcome::Processed
    }

    fn reset(&mut self) {
        self.sync.reset();
        self.counters = StageCounters::default();
        self.sequence = 0;
        self.since_report = 0;
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        // No parameter is live: a change needs a restart.
        Err(ParameterError::Unknown)
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }

    fn status(&self) -> StageStatus {
        if self.sync.state() == SyncState::Locked {
            StageStatus::Nominal
        } else {
            StageStatus::LockLost
        }
    }

    fn well_known(&self) -> &'static [WellKnown] {
        &[
            WellKnown::FramesSynchronized,
            WellKnown::SyncLosses,
            WellKnown::SyncSlips,
            WellKnown::MarkersWithErrors,
        ]
    }

    fn known_counters(&self, out: &mut KnownCounters) {
        let c = self.sync.counters();
        out.set(WellKnown::FramesSynchronized, c.frames);
        out.set(WellKnown::SyncLosses, c.losses);
        out.set(WellKnown::SyncSlips, c.slips);
        out.set(WellKnown::MarkersWithErrors, c.markers_with_errors);
    }
}
