// SPDX-License-Identifier: GPL-3.0-or-later

//! Frame decoding and virtual channels (task 081): the stage `goes-hrit.frame_decoding` parses
//! the corrected VCDUs of `goes-hrit.error_correction` with the demultiplexer of `swr-decoder`
//! ([`swr_decoder::frame`]), configured from the rows of the parameter set
//! ([`crate::protocol`]).
//!
//! Input: VCDUs (`VCDU_OCTETS`). Output: the VCDUs of the data channels, unchanged, in order (one
//! port; the virtual channel is in each frame's header). Fill VCDUs, duplicates, malformed frames
//! and frames of channels beyond the maximum are discarded and counted. The in-band marker of a
//! channel is `UnitHeader::gap` (with `discontinuity`): on the first frame of a channel
//! (`missing: None`), after a gap in its counter (the estimated number of missing frames) and
//! after a counter reset (`missing: None`). A link discontinuity on the input is counted and, as
//! the stage contract requires, carried to the next output; it does not mean that channel lost
//! frames — its counter tells. Statistics: the [`FrameReport`] cell, once per reporting interval.

use std::sync::Arc;

use swr_core::{FrameUnit, Gap, Unit, UnitKind};
use swr_decoder::frame::{
    COUNTER_CYCLE, ChannelCounters, Demultiplexer, DemuxConfig, DemuxCounters, FrameEvent, GapKind,
};
use swr_plugin::{
    BuildContext, BuildError, DataKind, Outcome, Output, ParameterDescriptor, ParameterError,
    ParameterKind, ParameterSet, ParameterValue, PortAttributes, PortSpec, STAGE_CONTRACT, Stage,
    StageCounters, StageFactory, StageInfo, Version,
};

use crate::protocol::{
    FILL_VIRTUAL_CHANNEL, HritSignal, VCDU_OCTETS, VCDU_SPARE_MUST_BE_ZERO, VCDU_VERSION,
    frame_symbols,
};
use crate::report::{Pacer, Published, StreamClock};

/// Stage kind.
pub const KIND: &str = "goes-hrit.frame_decoding";
/// Default of the parameter `max_channels`: the operational list has 18 data channels.
pub const DEFAULT_MAX_CHANNELS: i64 = 32;

/// A snapshot of the frame layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameStatus {
    /// Counters of the link.
    pub link: DemuxCounters,
    /// Counters per virtual channel, in order of first sight.
    pub channels: Vec<ChannelCounters>,
}

/// The statistics cell of a frame-decoding stage.
pub type FrameReport = Published<FrameStatus>;

/// The demultiplexer configuration of the GOES-R HRIT VCDUs for `signal`.
#[must_use]
pub fn demux_config(signal: &HritSignal, max_channels: usize) -> DemuxConfig {
    #[allow(clippy::cast_precision_loss)]
    let frame_rate = signal.symbol_rate / frame_symbols() as f64;
    #[allow(clippy::cast_possible_truncation)]
    DemuxConfig {
        frame_octets: VCDU_OCTETS,
        version: VCDU_VERSION,
        fill_channel: Some(FILL_VIRTUAL_CHANNEL),
        max_channels,
        max_frame_rate: frame_rate,
        // Without time: a jump of half the counter cycle or more is a restart of the counter.
        reset_threshold: (COUNTER_CYCLE / 2) as u32,
        accept_nonzero_spare: !VCDU_SPARE_MUST_BE_ZERO,
    }
}

/// The factory of `goes-hrit.frame_decoding`.
pub struct FrameDecodingFactory {
    signal: HritSignal,
    parameters: Vec<ParameterDescriptor>,
    report: Arc<FrameReport>,
}

impl FrameDecodingFactory {
    /// A factory for `signal` whose stages publish into `report`.
    #[must_use]
    pub fn new(signal: &HritSignal, report: Arc<FrameReport>) -> Self {
        Self {
            signal: *signal,
            parameters: vec![
                ParameterDescriptor::new(
                    "max_channels",
                    ParameterKind::Integer {
                        min: 1,
                        max: 64,
                        step: 1,
                    },
                    ParameterValue::Integer(DEFAULT_MAX_CHANNELS),
                )
                .described_by(&format!("stage.{KIND}.max_channels"))
                .unit("channels"),
            ],
            report,
        }
    }
}

fn refused(reason: &str) -> BuildError {
    BuildError {
        code: "goes_hrit.stage_build_failed",
        message: format!("frame decoding: {reason}"),
    }
}

impl StageFactory for FrameDecodingFactory {
    fn kind(&self) -> &str {
        KIND
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &self.parameters
    }

    fn build(
        &self,
        parameters: &ParameterSet,
        _context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        let max_channels = parameters
            .integer("max_channels")
            .and_then(|v| usize::try_from(v).ok())
            .unwrap_or(0);
        let config = demux_config(&self.signal, max_channels);
        let demux = Demultiplexer::new(&config).map_err(|e| refused(&e.to_string()))?;
        let port = PortSpec {
            kind: DataKind::Frames,
            attributes: PortAttributes {
                sample_format: None,
                unit_size: Some(VCDU_OCTETS),
            },
            max_unit: VCDU_OCTETS,
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let fallback = (self.report.interval().as_secs_f64() * config.max_frame_rate).ceil() as u64;
        Ok(Box::new(FrameDecodingStage {
            info: StageInfo {
                kind: KIND.to_owned(),
                name: "Frame decoding".to_owned(),
                version: Version::new(1, 0, 0),
                contract: STAGE_CONTRACT,
                input: Some(port),
                output: Some(port),
                max_outputs_per_input: 1,
            },
            demux,
            status: FrameStatus {
                link: DemuxCounters::default(),
                channels: Vec::with_capacity(max_channels),
            },
            counters: StageCounters::default(),
            sequence: 0,
            clock: StreamClock::default(),
            pacer: Pacer::new(self.report.interval(), fallback),
            report: Arc::clone(&self.report),
        }))
    }
}

struct FrameDecodingStage {
    info: StageInfo,
    demux: Demultiplexer,
    status: FrameStatus,
    counters: StageCounters,
    sequence: u64,
    clock: StreamClock,
    pacer: Pacer,
    report: Arc<FrameReport>,
}

impl FrameDecodingStage {
    fn publish(&mut self) {
        self.status.link = self.demux.counters();
        self.status.channels.clear();
        self.status.channels.extend(self.demux.channels().copied());
        self.report.publish(&self.status);
    }

    fn write(&mut self, input: &FrameUnit, gap: Option<Gap>, output: &mut Output) -> bool {
        let spare = match output.spare(UnitKind::Frame) {
            Some(Unit::Frame(unit)) => Some(unit),
            _ => None,
        };
        let Some(mut unit) = spare.or_else(|| FrameUnit::with_bound(VCDU_OCTETS).ok()) else {
            return false;
        };
        if unit.set(input.data()).is_err() {
            return false;
        }
        unit.sync_errors = input.sync_errors;
        unit.ambiguity = input.ambiguity;
        unit.corrected = input.corrected;
        unit.header = input.header;
        unit.header.sequence = self.sequence;
        unit.header.discontinuity = gap.is_some();
        unit.header.gap = gap;
        self.sequence += 1;
        output.push(Unit::Frame(unit)).is_none()
    }
}

impl Stage for FrameDecodingStage {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        if output.room() == 0 {
            return Outcome::OutputFull;
        }
        self.counters.units_in += 1;
        let header = input.header();
        if header.discontinuity {
            self.demux.link_discontinuity();
            output.mark_discontinuity();
        }
        let Unit::Frame(frame) = input else {
            self.counters.data_errors += 1;
            return Outcome::DataError { count: 1 };
        };
        let time = self.clock.time(header.time);
        let outcome = if frame.corrected == Some(false) {
            // Not parsed: counted as lost by the channel's counter on its next frame.
            self.demux.uncorrectable();
            Outcome::Processed
        } else {
            match self.demux.push(frame.data(), time) {
                FrameEvent::Frame(f) => {
                    let gap = match f.gap {
                        Some(g) => Some(Gap {
                            missing: match g.kind {
                                GapKind::Lost => g.missing,
                                GapKind::Reset => None,
                            },
                            estimate: g.estimate,
                        }),
                        None if f.first => Some(Gap::default()),
                        None => None,
                    };
                    if self.write(frame, gap, output) {
                        self.counters.units_out += 1;
                        Outcome::Processed
                    } else {
                        self.counters.data_errors += 1;
                        Outcome::DataError { count: 1 }
                    }
                }
                FrameEvent::Fill(_) | FrameEvent::Duplicate(_) => Outcome::Processed,
                FrameEvent::Overflow(_) | FrameEvent::Rejected(_) => {
                    self.counters.data_errors += 1;
                    Outcome::DataError { count: 1 }
                }
            }
        };
        if self.pacer.tick(time) {
            self.publish();
        }
        outcome
    }

    fn flush(&mut self, _output: &mut Output) -> Outcome {
        self.publish();
        Outcome::Processed
    }

    fn reset(&mut self) {
        self.demux.reset();
        self.counters = StageCounters::default();
        self.sequence = 0;
        self.clock.reset();
        self.pacer.reset();
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        // `max_channels` sizes the channel table: a change needs a restart.
        Err(ParameterError::Rejected("restart required"))
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }
}
