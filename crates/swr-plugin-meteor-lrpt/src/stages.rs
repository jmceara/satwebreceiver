// SPDX-License-Identifier: GPL-3.0-or-later

//! The stage adapters of the plugin (task 291, `docs/modules/swr-plugin-meteor-lrpt.md#stages`):
//! parameter mapping and unit handling around the library components of tasks 289 and 290, no
//! signal processing of their own.
//!
//! | Stage kind | Input | Output | Component |
//! |---|---|---|---|
//! | `meteor-lrpt.demod` | complex samples | soft symbols | [`Demodulator`] |
//! | `meteor-lrpt.link` | soft symbols | transfer frames (valid and uncorrectable) | [`LinkDecoder`] |
//! | `meteor-lrpt.packets` | transfer frames | source packets (whole, header included) | [`PacketDecoder`] |
//! | `meteor-lrpt.images` | source packets | products: the decoded packets of the pass and its channel images | [`ChannelImages`] |
//!
//! The `mode` parameter of the demodulator and link stages names the transmission mode
//! ([`MODE_NAMES`]); the composition root fills it from the satellite profile of the instance.
//! Every stage publishes its estimates or counters into a [`Report`] cell once per interval.

use std::fmt::Write as _;
use std::sync::Arc;

use swr_core::{FileUnit, FrameUnit, Gap, PacketUnit, SoftBitsUnit, Unit, UnitHeader, UnitKind};
use swr_decoder::sync::SyncState;
use swr_plugin::{
    BuildContext, BuildError, DataKind, KnownCounters, Outcome, Output, ParameterDescriptor,
    ParameterError, ParameterKind, ParameterSet, ParameterValue, PortAttributes, PortSpec,
    STAGE_CONTRACT, Stage, StageCounters, StageFactory, StageInfo, StageStatus, Version, WellKnown,
};

use crate::demod::{DemodConfig, DemodEstimates, Demodulator};
use crate::image::{ChannelImages, ImageConfig, ImageCounters, SegmentOutcome};
use crate::link::{LinkConfig, LinkDecoder, LinkError, LinkMetrics};
use crate::packets::{PacketConfig, PacketDecoder, PacketMetrics};
use crate::pass_image::{IMAGE_PRODUCT, ImageFacts, PassCoverage};
use crate::protocol::{
    self, BLOCK_SIDE, IMAGE_CHANNELS, IMAGE_WIDTH, LrptMode, MAX_PACKET_OCTETS, MODE_NAMES,
    MODE_OQPSK_72K, TRANSFER_FRAME_OCTETS,
};
use crate::report::{Pace, Report};

/// Kind of the demodulator stage.
pub const DEMOD_KIND: &str = "meteor-lrpt.demod";
/// Kind of the link decoder stage.
pub const LINK_KIND: &str = "meteor-lrpt.link";
/// Kind of the packet stage.
pub const PACKETS_KIND: &str = "meteor-lrpt.packets";
/// Kind of the image stage.
pub const IMAGES_KIND: &str = "meteor-lrpt.images";
/// Key of the transmission-mode parameter of the demodulator and link stages.
pub const MODE_PARAMETER: &str = "mode";
/// Product type of the decoded packets of a pass.
pub const PACKETS_PRODUCT: &str = "lrpt-packets";
/// Product type of a product record (the format the product sink reads; the same value as the
/// other plugins write).
pub const RECORD_KIND: &str = "product-record";
/// Suffix of a record unit's name.
pub const RECORD_SUFFIX: &str = ".record";
/// First line of every record: the format and its version.
pub const RECORD_FORMAT: &str = "swr-product-record/1";
/// Elements added to the profile's block size for the bound of the sample port, so that a unit of
/// a full block plus the few samples an earlier stage may add is accepted.
pub const BLOCK_MARGIN: usize = 64;
/// Largest soft-symbol unit the link stage takes (the demodulator's units are far smaller).
pub const SOFT_INPUT_BOUND: usize = 1 << 20;
/// Default size of one part of the packets product, octets (a pass is about 3–4 MiB of packets).
pub const DEFAULT_PART_OCTETS: i64 = 8 << 20;
/// Most packets one transfer frame can complete (the shortest packet is 7 octets in an 884-octet
/// zone).
const MAX_PACKETS_PER_FRAME: usize = 128;
/// Longest record text of a packets part.
const MAX_RECORD_OCTETS: usize = 1024;
/// Longest record text of a channel image (two summarized lists of at most 1 024 characters).
const MAX_IMAGE_RECORD_OCTETS: usize = 4096;

fn refused(parameter: &str, reason: &dyn std::fmt::Display) -> BuildError {
    BuildError {
        code: "meteor_lrpt.invalid_configuration",
        message: format!("parameter `{parameter}`: {reason}"),
    }
}

fn link_refused(error: &LinkError) -> BuildError {
    let parameter = match error {
        LinkError::Configuration(name) => name,
        _ => MODE_PARAMETER,
    };
    refused(parameter, error)
}

fn integer(kind: &str, key: &str, min: i64, max: i64, default: i64) -> ParameterDescriptor {
    ParameterDescriptor::new(
        key,
        ParameterKind::Integer { min, max, step: 1 },
        ParameterValue::Integer(default),
    )
    .described_by(&format!("stage.{kind}.{key}"))
}

fn float(kind: &str, key: &str, min: f64, max: f64, default: f64) -> ParameterDescriptor {
    ParameterDescriptor::new(
        key,
        ParameterKind::Float { min, max },
        ParameterValue::Float(default),
    )
    .described_by(&format!("stage.{kind}.{key}"))
}

/// The `mode` parameter: one of [`MODE_NAMES`], the mode of the satellites in service by default.
fn mode_parameter(kind: &str) -> ParameterDescriptor {
    ParameterDescriptor::new(
        MODE_PARAMETER,
        ParameterKind::Enumeration(MODE_NAMES.iter().map(|&m| m.to_owned()).collect()),
        ParameterValue::Text(MODE_OQPSK_72K.to_owned()),
    )
    .described_by(&format!("stage.{kind}.{MODE_PARAMETER}"))
}

/// The mode a resolved parameter set names.
///
/// # Errors
///
/// A [`BuildError`] for a name that is not a mode (resolution refuses it before).
pub fn mode_of(parameters: &ParameterSet) -> Result<LrptMode, BuildError> {
    match parameters.get(MODE_PARAMETER) {
        Some(ParameterValue::Text(name)) => {
            LrptMode::named(name).ok_or_else(|| refused(MODE_PARAMETER, &"not a mode"))
        }
        _ => Err(refused(MODE_PARAMETER, &"missing")),
    }
}

fn usize_of(parameters: &ParameterSet, key: &str) -> usize {
    parameters
        .integer(key)
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(0)
}

fn u32_of(parameters: &ParameterSet, key: &str) -> u32 {
    parameters
        .integer(key)
        .and_then(|v| u32::try_from(v).ok())
        .unwrap_or(0)
}

fn data_error(counters: &mut StageCounters, discontinuity: bool, output: &mut Output) -> Outcome {
    counters.data_errors += 1;
    if discontinuity {
        output.mark_discontinuity();
    }
    Outcome::DataError { count: 1 }
}

// ---------------------------------------------------------------------------------------------
// Demodulator

/// Factory of `meteor-lrpt.demod`: complex samples at an integer rate in, soft symbols out.
pub struct DemodFactory {
    parameters: Vec<ParameterDescriptor>,
    report: Arc<Report<DemodEstimates>>,
    constellation: Option<Arc<swr_core::SymbolSnapshot>>,
}

impl DemodFactory {
    /// The factory, publishing into `report`. Parameters: `mode`, `samples_per_symbol` (2–8,
    /// even), `carrier_bandwidth` (rad/sample) and `max_offset_hz`, with the defaults of
    /// [`DemodConfig::new`].
    #[must_use]
    pub fn new(report: Arc<Report<DemodEstimates>>) -> Self {
        let defaults = DemodConfig::new(1.0);
        let sps = i64::try_from(defaults.samples_per_symbol).unwrap_or(2);
        Self {
            parameters: vec![
                mode_parameter(DEMOD_KIND),
                ParameterDescriptor::new(
                    "samples_per_symbol",
                    ParameterKind::Integer {
                        min: 2,
                        max: 8,
                        step: 2,
                    },
                    ParameterValue::Integer(sps),
                )
                .described_by(&format!("stage.{DEMOD_KIND}.samples_per_symbol")),
                float(
                    DEMOD_KIND,
                    "carrier_bandwidth",
                    0.000_5,
                    0.05,
                    defaults.carrier_bandwidth,
                )
                .unit("rad/sample"),
                float(
                    DEMOD_KIND,
                    "max_offset_hz",
                    500.0,
                    20_000.0,
                    defaults.max_offset_hz,
                )
                .unit("Hz"),
            ],
            report,
            constellation: None,
        }
    }

    /// The same factory with the constellation of the demodulators it builds published into
    /// `snapshot` (task 413).
    #[must_use]
    pub fn with_constellation(mut self, snapshot: Arc<swr_core::SymbolSnapshot>) -> Self {
        self.constellation = Some(snapshot);
        self
    }

    fn config(parameters: &ParameterSet, input_rate: f64) -> DemodConfig {
        let mut config = DemodConfig::new(input_rate);
        config.samples_per_symbol = usize_of(parameters, "samples_per_symbol");
        config.carrier_bandwidth = parameters
            .float("carrier_bandwidth")
            .unwrap_or(config.carrier_bandwidth);
        config.max_offset_hz = parameters
            .float("max_offset_hz")
            .unwrap_or(config.max_offset_hz);
        config
    }
}

impl StageFactory for DemodFactory {
    fn kind(&self) -> &str {
        DEMOD_KIND
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &self.parameters
    }

    /// Two soft symbols per channel symbol.
    fn output_rate(&self, parameters: &ParameterSet, _input_rate: f64) -> f64 {
        let rate = mode_of(parameters).map_or(protocol::SYMBOL_RATE, |m| m.symbol_rate);
        #[allow(clippy::cast_precision_loss)]
        let per_symbol = protocol::SYMBOLS_PER_BIT as f64;
        per_symbol * rate
    }

    fn build(
        &self,
        parameters: &ParameterSet,
        context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        let mode = mode_of(parameters)?;
        let config = Self::config(parameters, context.input_rate);
        let mut demod = Demodulator::new(&mode, &config).map_err(|e| link_refused(&e))?;
        if let Some(snapshot) = &self.constellation {
            demod.set_constellation(Arc::clone(snapshot));
        }
        let input_bound = context.block_samples().max(1) + BLOCK_MARGIN;
        let output_bound = demod.max_outputs(input_bound);
        Ok(Box::new(DemodStage {
            info: StageInfo {
                kind: DEMOD_KIND.to_owned(),
                name: "LRPT demodulator".to_owned(),
                version: Version::new(1, 0, 0),
                contract: STAGE_CONTRACT,
                input: Some(PortSpec {
                    kind: DataKind::Complex,
                    attributes: PortAttributes::default(),
                    max_unit: input_bound,
                }),
                output: Some(PortSpec {
                    kind: DataKind::SoftSymbols,
                    attributes: PortAttributes::default(),
                    max_unit: output_bound,
                }),
                max_outputs_per_input: 1,
            },
            mode,
            config,
            demod,
            input_bound,
            output_bound,
            output_rate: self.output_rate(parameters, context.input_rate),
            counters: StageCounters::default(),
            sequence: 0,
            report: Arc::clone(&self.report),
            constellation: self.constellation.clone(),
            pace: Pace::default(),
        }))
    }
}

struct DemodStage {
    info: StageInfo,
    mode: LrptMode,
    config: DemodConfig,
    demod: Demodulator,
    input_bound: usize,
    output_bound: usize,
    output_rate: f64,
    counters: StageCounters,
    sequence: u64,
    report: Arc<Report<DemodEstimates>>,
    constellation: Option<Arc<swr_core::SymbolSnapshot>>,
    pace: Pace,
}

impl Stage for DemodStage {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        if output.room() == 0 {
            return Outcome::OutputFull;
        }
        self.counters.units_in += 1;
        let header = input.header();
        let Unit::Complex(source) = input else {
            return data_error(&mut self.counters, header.discontinuity, output);
        };
        let samples = source.data();
        if samples.len() > self.input_bound {
            return data_error(&mut self.counters, header.discontinuity, output);
        }
        if header.discontinuity {
            // The loops re-acquire by themselves; the marker travels on.
            output.mark_discontinuity();
        }
        let spare = match output.spare(UnitKind::SoftBits) {
            Some(Unit::SoftBits(unit)) => Some(unit),
            _ => None,
        };
        let Some(mut unit) = spare.or_else(|| SoftBitsUnit::with_bound(self.output_bound).ok())
        else {
            return data_error(&mut self.counters, false, output);
        };
        let needed = self.demod.max_outputs(samples.len());
        let Ok(destination) = unit.fill(needed) else {
            return data_error(&mut self.counters, false, output);
        };
        let Ok(written) = self.demod.process(samples, destination) else {
            return data_error(&mut self.counters, false, output);
        };
        unit.truncate(written);
        if self.pace.due(self.report.interval()) {
            self.report.publish(self.demod.estimates());
        }
        if written == 0 {
            output.recycle(Unit::SoftBits(unit));
            return Outcome::NeedsMoreInput;
        }
        unit.header.sequence = self.sequence;
        unit.header.time = header.time;
        unit.header.quality = header.quality;
        unit.rate = self.output_rate;
        unit.center_frequency_hz = source.center_frequency_hz;
        self.sequence += 1;
        self.counters.units_out += 1;
        if output.push(Unit::SoftBits(unit)).is_some() {
            // Room was checked above; a refused push is a sizing fault of the engine.
            return Outcome::OutputFull;
        }
        Outcome::Processed
    }

    fn flush(&mut self, _output: &mut Output) -> Outcome {
        // The blocks hold at most a filter history: nothing that forms an output of its own.
        self.report.publish(self.demod.estimates());
        Outcome::Processed
    }

    fn reset(&mut self) {
        if let Ok(mut demod) = Demodulator::new(&self.mode, &self.config) {
            if let Some(snapshot) = &self.constellation {
                demod.set_constellation(Arc::clone(snapshot));
            }
            self.demod = demod;
        }
        self.counters = StageCounters::default();
        self.sequence = 0;
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        // No parameter is live: the loops are designed at build.
        Err(ParameterError::Unknown)
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }

    fn status(&self) -> StageStatus {
        let estimates = self.demod.estimates();
        if estimates.carrier_metric.is_some() && !estimates.carrier_locked {
            StageStatus::LockLost
        } else {
            StageStatus::Nominal
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Link decoder

/// Factory of `meteor-lrpt.link`: soft symbols in, transfer frames out. Uncorrectable frames are
/// delivered too, marked `corrected: Some(false)`, so that the packet stage counts them.
pub struct LinkFactory {
    parameters: Vec<ParameterDescriptor>,
    report: Arc<Report<LinkMetrics>>,
}

impl LinkFactory {
    /// The factory, publishing into `report`. Parameters: `mode` and the synchronization
    /// thresholds of [`LinkConfig`] with its defaults.
    #[must_use]
    pub fn new(report: Arc<Report<LinkMetrics>>) -> Self {
        let defaults = LinkConfig::default();
        let longest = protocol::sync_pattern(&LrptMode::OQPSK_72K)
            .map_or(52, |p| p.len())
            .saturating_sub(1);
        let longest = i64::try_from(longest).unwrap_or(51);
        let d = |v: u32| i64::from(v);
        Self {
            parameters: vec![
                mode_parameter(LINK_KIND),
                integer(
                    LINK_KIND,
                    "search_threshold",
                    0,
                    longest,
                    d(defaults.search_threshold),
                )
                .unit("symbols"),
                integer(
                    LINK_KIND,
                    "track_threshold",
                    0,
                    longest,
                    d(defaults.track_threshold),
                )
                .unit("symbols"),
                integer(LINK_KIND, "confirm", 1, 4, d(defaults.confirm)).unit("frames"),
                integer(LINK_KIND, "tolerate", 0, 64, d(defaults.tolerate)).unit("frames"),
                integer(
                    LINK_KIND,
                    "slip_window",
                    0,
                    64,
                    i64::try_from(defaults.slip_window).unwrap_or(2),
                )
                .unit("symbols"),
            ],
            report,
        }
    }
}

impl StageFactory for LinkFactory {
    fn kind(&self) -> &str {
        LINK_KIND
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &self.parameters
    }

    fn build(
        &self,
        parameters: &ParameterSet,
        _context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        let mode = mode_of(parameters)?;
        let config = LinkConfig {
            search_threshold: u32_of(parameters, "search_threshold"),
            track_threshold: u32_of(parameters, "track_threshold"),
            confirm: u32_of(parameters, "confirm"),
            tolerate: u32_of(parameters, "tolerate"),
            slip_window: usize_of(parameters, "slip_window"),
        };
        if config.track_threshold < config.search_threshold {
            return Err(refused(
                "track_threshold",
                &"must be at least search_threshold",
            ));
        }
        let decoder = LinkDecoder::new(&mode, &config).map_err(|e| link_refused(&e))?;
        let max_outputs = SOFT_INPUT_BOUND / protocol::frame_symbols() + 2;
        Ok(Box::new(LinkStage {
            info: StageInfo {
                kind: LINK_KIND.to_owned(),
                name: "LRPT link decoder".to_owned(),
                version: Version::new(1, 0, 0),
                contract: STAGE_CONTRACT,
                input: Some(PortSpec {
                    kind: DataKind::SoftSymbols,
                    attributes: PortAttributes::default(),
                    max_unit: SOFT_INPUT_BOUND,
                }),
                output: Some(PortSpec {
                    kind: DataKind::Frames,
                    attributes: PortAttributes::default(),
                    max_unit: TRANSFER_FRAME_OCTETS,
                }),
                max_outputs_per_input: max_outputs,
            },
            mode,
            config,
            decoder,
            counters: StageCounters::default(),
            sequence: 0,
            report: Arc::clone(&self.report),
            pace: Pace::default(),
        }))
    }
}

struct LinkStage {
    info: StageInfo,
    mode: LrptMode,
    config: LinkConfig,
    decoder: LinkDecoder,
    counters: StageCounters,
    sequence: u64,
    report: Arc<Report<LinkMetrics>>,
    pace: Pace,
}

const LINK_KNOWN: [WellKnown; 3] = [
    WellKnown::FramesSynchronized,
    WellKnown::DecodingErrors,
    WellKnown::SyncLosses,
];

impl Stage for LinkStage {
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
            return data_error(&mut self.counters, header.discontinuity, output);
        };
        let symbols = soft.data();
        if symbols.len() > SOFT_INPUT_BOUND {
            return data_error(&mut self.counters, header.discontinuity, output);
        }
        if header.discontinuity {
            output.mark_discontinuity();
        }
        let Self {
            decoder,
            counters,
            sequence,
            ..
        } = self;
        let mut lost = 0u64;
        decoder.push(symbols, &mut |frame| {
            let spare = match output.spare(UnitKind::Frame) {
                Some(Unit::Frame(unit)) => Some(unit),
                _ => None,
            };
            let Some(mut unit) =
                spare.or_else(|| FrameUnit::with_bound(TRANSFER_FRAME_OCTETS).ok())
            else {
                lost += 1;
                return;
            };
            let data = frame
                .data
                .get(..TRANSFER_FRAME_OCTETS)
                .unwrap_or(frame.data);
            if unit.set(data).is_err() {
                lost += 1;
                return;
            }
            unit.sync_errors = frame.sync.distance;
            unit.ambiguity = u8::try_from(frame.phase.degrees() / 90).ok();
            unit.corrected = Some(frame.result.valid);
            unit.header.sequence = *sequence;
            unit.header.time = header.time;
            unit.header.quality.corrected = Some(frame.result.viterbi_corrected);
            #[allow(clippy::cast_possible_truncation)]
            {
                unit.header.quality.error_rate = Some(frame.result.error_rate_estimate() as f32);
            }
            *sequence += 1;
            if output.push(Unit::Frame(unit)).is_some() {
                lost += 1;
            } else {
                counters.units_out += 1;
            }
        });
        if lost > 0 {
            counters.data_errors += lost;
        }
        if self.pace.due(self.report.interval()) {
            self.report.publish(self.decoder.metrics());
        }
        Outcome::Processed
    }

    fn flush(&mut self, _output: &mut Output) -> Outcome {
        // A partial frame is no frame.
        self.report.publish(self.decoder.metrics());
        Outcome::Processed
    }

    fn reset(&mut self) {
        if let Ok(decoder) = LinkDecoder::new(&self.mode, &self.config) {
            self.decoder = decoder;
        }
        self.counters = StageCounters::default();
        self.sequence = 0;
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        Err(ParameterError::Unknown)
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }

    fn status(&self) -> StageStatus {
        if self.decoder.metrics().state == SyncState::Lost {
            StageStatus::LockLost
        } else {
            StageStatus::Nominal
        }
    }

    fn well_known(&self) -> &'static [WellKnown] {
        &LINK_KNOWN
    }

    fn known_counters(&self, out: &mut KnownCounters) {
        let m = self.decoder.metrics();
        out.set(WellKnown::FramesSynchronized, m.correction.frames);
        out.set(WellKnown::DecodingErrors, m.correction.frames_uncorrectable);
        out.set(
            WellKnown::SyncLosses,
            m.sync_direct.losses + m.sync_rotated.losses,
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Packets

/// Factory of `meteor-lrpt.packets`: transfer frames in, whole source packets out (channel: the
/// virtual channel; application: the APID; the in-band gap marks packets lost on the counter
/// shared by every APID). No parameter.
pub struct PacketsFactory {
    report: Arc<Report<PacketMetrics>>,
}

impl PacketsFactory {
    /// The factory, publishing into `report`.
    #[must_use]
    pub fn new(report: Arc<Report<PacketMetrics>>) -> Self {
        Self { report }
    }
}

/// Largest packet unit: the largest packet of the protocol.
const PACKET_BOUND: usize = MAX_PACKET_OCTETS;

impl StageFactory for PacketsFactory {
    fn kind(&self) -> &str {
        PACKETS_KIND
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &[]
    }

    fn build(
        &self,
        _parameters: &ParameterSet,
        _context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        let decoder = PacketDecoder::new(&PacketConfig::default()).map_err(|e| link_refused(&e))?;
        Ok(Box::new(PacketsStage {
            info: StageInfo {
                kind: PACKETS_KIND.to_owned(),
                name: "LRPT packets".to_owned(),
                version: Version::new(1, 0, 0),
                contract: STAGE_CONTRACT,
                input: Some(PortSpec {
                    kind: DataKind::Frames,
                    attributes: PortAttributes::default(),
                    max_unit: TRANSFER_FRAME_OCTETS,
                }),
                output: Some(PortSpec {
                    kind: DataKind::Packets,
                    attributes: PortAttributes::default(),
                    max_unit: PACKET_BOUND,
                }),
                max_outputs_per_input: MAX_PACKETS_PER_FRAME,
            },
            decoder,
            counters: StageCounters::default(),
            sequence: 0,
            report: Arc::clone(&self.report),
            pace: Pace::default(),
        }))
    }
}

struct PacketsStage {
    info: StageInfo,
    decoder: PacketDecoder,
    counters: StageCounters,
    sequence: u64,
    report: Arc<Report<PacketMetrics>>,
    pace: Pace,
}

const PACKETS_KNOWN: [WellKnown; 2] = [WellKnown::PacketsReceived, WellKnown::PacketsLost];

impl Stage for PacketsStage {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        if output.room() == 0 {
            return Outcome::OutputFull;
        }
        self.counters.units_in += 1;
        let header = input.header();
        let Unit::Frame(frame) = input else {
            return data_error(&mut self.counters, header.discontinuity, output);
        };
        if header.discontinuity {
            output.mark_discontinuity();
        }
        let valid = frame.corrected != Some(false) && frame.data().len() == TRANSFER_FRAME_OCTETS;
        let Self {
            decoder,
            counters,
            sequence,
            ..
        } = self;
        let mut lost = 0u64;
        // The decoder flags counts that may be off by whole cycles of the shared counter.
        let estimate = decoder.metrics().lost_estimate;
        decoder.push_frame(frame.data(), valid, &mut |packet| {
            let spare = match output.spare(UnitKind::Packet) {
                Some(Unit::Packet(unit)) => Some(unit),
                _ => None,
            };
            let Some(mut unit) = spare.or_else(|| PacketUnit::with_bound(PACKET_BOUND).ok()) else {
                lost += 1;
                return;
            };
            if unit.extend(packet.bytes).is_err() {
                lost += 1;
                return;
            }
            unit.channel = u32::from(packet.virtual_channel);
            unit.application = u32::from(packet.apid);
            unit.header.sequence = *sequence;
            unit.header.time = header.time;
            unit.header.quality = header.quality;
            unit.header.gap = packet.missing_before.map(|missing| Gap {
                missing: Some(missing),
                estimate,
            });
            if unit.header.gap.is_some() {
                unit.header.discontinuity = true;
            }
            *sequence += 1;
            if output.push(Unit::Packet(unit)).is_some() {
                lost += 1;
            } else {
                counters.units_out += 1;
            }
        });
        counters.data_errors += lost;
        if self.pace.due(self.report.interval()) {
            self.report.publish(self.decoder.metrics());
        }
        Outcome::Processed
    }

    fn flush(&mut self, _output: &mut Output) -> Outcome {
        self.report.publish(self.decoder.metrics());
        Outcome::Processed
    }

    fn reset(&mut self) {
        self.decoder.reset();
        self.counters = StageCounters::default();
        self.sequence = 0;
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        Err(ParameterError::Unknown)
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }

    fn well_known(&self) -> &'static [WellKnown] {
        &PACKETS_KNOWN
    }

    fn known_counters(&self, out: &mut KnownCounters) {
        let m = self.decoder.metrics();
        out.set(WellKnown::PacketsReceived, m.packets);
        out.set(WellKnown::PacketsLost, m.packets_lost);
    }
}

// ---------------------------------------------------------------------------------------------
// Images

/// Progress of one channel image (measured).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChannelProgress {
    /// MSU-MR channel, 1…6; 0 for a channel not received.
    pub channel: u8,
    /// Segments placed.
    pub segments_received: u64,
    /// Segments missing inside the image's line blocks.
    pub segments_missing: u64,
}

/// Progress of the channel images of the pass in progress (measured).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageProgress {
    /// Counters of the assembler.
    pub counters: ImageCounters,
    /// Line blocks of the pass so far.
    pub line_blocks: usize,
    /// The channels received, in channel order (`channel` 0 for an unused slot).
    pub channels: [ChannelProgress; IMAGE_CHANNELS],
    /// The last segment placed: channel, line block, segment.
    pub last_placed: Option<(u8, usize, usize)>,
    /// Parts of the packets product written.
    pub packet_parts: u64,
    /// Channel images written (task 302).
    pub images_written: u64,
    /// Channel images that could not be encoded or delivered.
    pub images_failed: u64,
}

/// Factory of `meteor-lrpt.images`: source packets in, products out. The image segments are
/// assembled into the channel images of the pass ([`ChannelImages`], progress published); the
/// packets themselves are written as the original product of the pass, type
/// [`PACKETS_PRODUCT`], in parts of at most `part_octets`, each followed by its product record.
/// At the end of the pass (the flush) each channel image is written as a lossless 8-bit PNG,
/// type [`IMAGE_PRODUCT`], followed by its record ([`crate::pass_image`], task 302).
pub struct ImagesFactory {
    parameters: Vec<ParameterDescriptor>,
    report: Arc<Report<ImageProgress>>,
}

impl ImagesFactory {
    /// The factory, publishing into `report`. Parameter: `part_octets` (1 MiB to 32 MiB).
    #[must_use]
    pub fn new(report: Arc<Report<ImageProgress>>) -> Self {
        let max = i64::try_from(swr_core::MAX_FILE_UNIT_BOUND).unwrap_or(32 << 20);
        Self {
            parameters: vec![
                integer(
                    IMAGES_KIND,
                    "part_octets",
                    1 << 20,
                    max,
                    DEFAULT_PART_OCTETS,
                )
                .unit("B"),
            ],
            report,
        }
    }
}

impl StageFactory for ImagesFactory {
    fn kind(&self) -> &str {
        IMAGES_KIND
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &self.parameters
    }

    fn build(
        &self,
        parameters: &ParameterSet,
        _context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        let part_octets = usize_of(parameters, "part_octets");
        let config = ImageConfig::default();
        let images = ChannelImages::new(&config).map_err(|e| link_refused(&e))?;
        Ok(Box::new(ImagesStage {
            info: StageInfo {
                kind: IMAGES_KIND.to_owned(),
                name: "LRPT images".to_owned(),
                version: Version::new(1, 1, 0),
                contract: STAGE_CONTRACT,
                input: Some(PortSpec {
                    kind: DataKind::Packets,
                    attributes: PortAttributes::default(),
                    max_unit: PACKET_BOUND,
                }),
                output: Some(PortSpec {
                    kind: DataKind::Products,
                    attributes: PortAttributes::default(),
                    max_unit: part_octets.max(png_limit(config.max_line_blocks)),
                }),
                max_outputs_per_input: 2,
            },
            png_limit: png_limit(config.max_line_blocks),
            next_image: 0,
            images_written: 0,
            images_failed: 0,
            images,
            part_octets,
            part: None,
            part_packets: 0,
            part_lost: 0,
            parts: 0,
            counters: StageCounters::default(),
            sequence: 0,
            last_placed: None,
            report: Arc::clone(&self.report),
            pace: Pace::default(),
        }))
    }
}

/// The largest PNG of a channel image of `blocks` line blocks: the samples, one filter octet per
/// line and the overhead of stored DEFLATE blocks and chunks, within the bound of a file unit.
fn png_limit(blocks: usize) -> usize {
    let raw = blocks * BLOCK_SIDE * (IMAGE_WIDTH + 1);
    (raw + raw / 1024 + (64 << 10)).min(swr_core::MAX_FILE_UNIT_BOUND)
}

struct ImagesStage {
    info: StageInfo,
    images: ChannelImages,
    /// Largest PNG accepted.
    png_limit: usize,
    /// Channel slot (0…5) of the next image the flush writes.
    next_image: usize,
    images_written: u64,
    images_failed: u64,
    part_octets: usize,
    /// The part of the packets product being filled; allocated at its first packet (once per
    /// `part_octets` of packets).
    part: Option<FileUnit>,
    part_packets: u64,
    part_lost: u64,
    parts: u64,
    counters: StageCounters,
    sequence: u64,
    last_placed: Option<(u8, usize, usize)>,
    report: Arc<Report<ImageProgress>>,
    pace: Pace,
}

impl ImagesStage {
    fn progress(&self) -> ImageProgress {
        let mut channels = [ChannelProgress::default(); IMAGE_CHANNELS];
        for (slot, image) in channels.iter_mut().zip(self.images.channels()) {
            *slot = ChannelProgress {
                channel: image.channel(),
                segments_received: image.segments_received(),
                segments_missing: image.segments_missing(),
            };
        }
        ImageProgress {
            counters: self.images.counters(),
            line_blocks: self.images.line_blocks(),
            channels,
            last_placed: self.last_placed,
            packet_parts: self.parts,
            images_written: self.images_written,
            images_failed: self.images_failed,
        }
    }

    /// Writes the image of channel `channel` and its record; `false` when it could not be.
    fn write_image(&mut self, channel: u8, output: &mut Output) -> bool {
        let Some(image) = self.images.channel(channel) else {
            return false;
        };
        let name = format!("lrpt-channel-{channel}.png");
        let Ok(png) = swr_plugin::png::encode_gray(
            image.pixels(),
            image.width(),
            image.height(),
            8,
            self.png_limit,
        ) else {
            return false;
        };
        let coverage = PassCoverage::of(image.coverage());
        let facts = ImageFacts {
            name: &name,
            size: png.len(),
            channel,
            apid: image.apid(),
            line_blocks: self.images.line_blocks(),
            first_time_ms: self.images.first_time_ms(),
            last_time_ms: self.images.latest_time_ms(),
        };
        let (text, complete) = crate::pass_image::record(RECORD_FORMAT, &facts, &coverage);
        let file = FileUnit::with_bound(png.len()).ok().and_then(|mut u| {
            u.set_name(&name, IMAGE_PRODUCT).ok()?;
            u.extend(&png).ok()?;
            u.complete = complete;
            u.header.sequence = self.sequence;
            Some(u)
        });
        drop(png);
        let record = FileUnit::with_bound(MAX_IMAGE_RECORD_OCTETS)
            .ok()
            .and_then(|mut r| {
                r.set_name(&format!("{name}{RECORD_SUFFIX}"), RECORD_KIND)
                    .ok()?;
                r.extend(text.as_bytes()).ok()?;
                r.complete = true;
                r.header.sequence = self.sequence + 1;
                Some(r)
            });
        let (Some(file), Some(record)) = (file, record) else {
            return false;
        };
        self.sequence += 2;
        let written =
            output.push(Unit::File(file)).is_none() && output.push(Unit::File(record)).is_none();
        if written {
            self.counters.units_out += 2;
        }
        written
    }

    /// Writes the part in progress and its record; `false` when there was none.
    fn write_part(&mut self, header: &UnitHeader, output: &mut Output) -> bool {
        let Some(mut part) = self.part.take() else {
            return false;
        };
        let name = format!("lrpt-packets-{:03}.ccsds", self.parts);
        if part.set_name(&name, PACKETS_PRODUCT).is_err() {
            return false;
        }
        part.complete = self.part_lost == 0;
        part.header.sequence = self.sequence;
        part.header.time = header.time;
        let mut text = String::with_capacity(MAX_RECORD_OCTETS);
        let _ = write!(
            text,
            "format={RECORD_FORMAT}\nproduct={name}\ntype={PACKETS_PRODUCT}\nstatus={}\n\
             size={}\nlrpt.part={}\nlrpt.packets={}\nlrpt.packets_lost={}\n",
            if part.complete {
                "complete"
            } else {
                "incomplete"
            },
            part.content().len(),
            self.parts,
            self.part_packets,
            self.part_lost
        );
        self.parts += 1;
        self.part_packets = 0;
        self.part_lost = 0;
        let record = FileUnit::with_bound(MAX_RECORD_OCTETS)
            .ok()
            .and_then(|mut r| {
                r.set_name(&format!("{name}{RECORD_SUFFIX}"), RECORD_KIND)
                    .ok()?;
                r.extend(text.as_bytes()).ok()?;
                r.complete = true;
                r.header.sequence = self.sequence + 1;
                r.header.time = header.time;
                Some(r)
            });
        self.sequence += 2;
        let mut written = output.push(Unit::File(part)).is_none();
        if let Some(record) = record {
            written = output.push(Unit::File(record)).is_none() && written;
        }
        if written {
            self.counters.units_out += 2;
        }
        written
    }
}

impl Stage for ImagesStage {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        if output.room() < 2 {
            return Outcome::OutputFull;
        }
        self.counters.units_in += 1;
        let header = input.header();
        let Unit::Packet(packet) = input else {
            return data_error(&mut self.counters, header.discontinuity, output);
        };
        let bytes = packet.payload();
        if bytes.len() < 6 {
            return data_error(&mut self.counters, header.discontinuity, output);
        }
        if header.discontinuity {
            output.mark_discontinuity();
        }
        let apid = u16::try_from(packet.application).unwrap_or(u16::MAX);
        if let SegmentOutcome::Placed {
            channel,
            block,
            segment,
        } = self.images.push(apid, &bytes[6..])
        {
            self.last_placed = Some((channel, block, segment));
        }
        let mut written = false;
        let full = self
            .part
            .as_ref()
            .is_some_and(|p| p.content().len() + bytes.len() > self.part_octets);
        if full {
            written = self.write_part(&header, output);
        }
        if self.part.is_none() {
            match FileUnit::with_bound(self.part_octets) {
                Ok(unit) => self.part = Some(unit),
                Err(_) => return data_error(&mut self.counters, false, output),
            }
        }
        if let Some(part) = self.part.as_mut() {
            if part.extend(bytes).is_err() {
                return data_error(&mut self.counters, false, output);
            }
            self.part_packets += 1;
            self.part_lost += header.gap.and_then(|g| g.missing).unwrap_or(0);
        }
        if self.pace.due(self.report.interval()) {
            self.report.publish(self.progress());
        }
        if written {
            Outcome::Processed
        } else {
            Outcome::NeedsMoreInput
        }
    }

    fn flush(&mut self, output: &mut Output) -> Outcome {
        if self.part.is_some() {
            if output.room() < 2 {
                return Outcome::OutputFull;
            }
            self.write_part(&UnitHeader::default(), output);
        }
        // The channel images, one per call when the output holds only two units.
        while self.next_image < IMAGE_CHANNELS {
            let channel = u8::try_from(self.next_image + 1).unwrap_or(u8::MAX);
            if self.images.channel(channel).is_none() {
                self.next_image += 1;
                continue;
            }
            if output.room() < 2 {
                return Outcome::OutputFull;
            }
            if self.write_image(channel, output) {
                self.images_written += 1;
            } else {
                self.images_failed += 1;
            }
            self.next_image += 1;
        }
        self.report.publish(self.progress());
        // The pass is delivered: the next one starts with no image.
        self.images.reset();
        self.next_image = 0;
        self.last_placed = None;
        Outcome::Processed
    }

    fn reset(&mut self) {
        self.images.reset();
        self.next_image = 0;
        self.images_written = 0;
        self.images_failed = 0;
        self.part = None;
        self.part_packets = 0;
        self.part_lost = 0;
        self.parts = 0;
        self.counters = StageCounters::default();
        self.sequence = 0;
        self.last_placed = None;
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        Err(ParameterError::Unknown)
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }

    fn well_known(&self) -> &'static [WellKnown] {
        &[WellKnown::ImagesReceived]
    }

    fn known_counters(&self, out: &mut KnownCounters) {
        out.set(WellKnown::ImagesReceived, self.images_written);
    }
}
