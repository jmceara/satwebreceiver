// SPDX-License-Identifier: GPL-3.0-or-later

//! The stage adapters of the demodulator: parameter mapping and unit handling around the
//! `swr-dsp` blocks; no signal processing of their own.

use std::sync::Arc;

use swr_core::{ComplexUnit, SoftBitsUnit, Unit, UnitKind};
use swr_dsp::DspError;
use swr_dsp::demod::{
    Agc, AgcConfig, CostasConfig, CostasLoop, SoftConfig, SoftQuantizer, SymbolSync,
    SymbolSyncConfig,
};
use swr_dsp::filter::{Fir, root_raised_cosine};
use swr_dsp::resample::{ResamplerChain, ResamplerSpec, plan};
use swr_plugin::{
    BuildContext, BuildError, DataKind, Outcome, Output, ParameterDescriptor, ParameterError,
    ParameterSet, ParameterValue, PortAttributes, PortSpec, STAGE_CONTRACT, Stage, StageCounters,
    StageFactory, StageInfo, StageStatus, Version,
};

use super::telemetry::{Field, Telemetry};
use super::{
    CARRIER_LOCK_THRESHOLDS, CARRIER_LOCK_WINDOW, DemodStage, TIMING_LOCK_THRESHOLDS,
    TIMING_LOCK_WINDOW,
};
use crate::protocol::HritSignal;

/// Elements added to the profile's block size for the bound of every port, so that a unit of a
/// full block plus the few samples a resampler or a timing loop may add is accepted.
pub const BLOCK_MARGIN: usize = 64;

/// Interpolator of the timing loop: 8 taps, 128 phases, designed over ±0.4 cycles per sample
/// (`docs/modules/swr-dsp.md#demodulation`).
const INTERPOLATOR: (usize, usize, f64) = (8, 128, 0.4);

/// Factory of one demodulator stage.
pub(crate) struct Factory {
    stage: DemodStage,
    signal: HritSignal,
    parameters: Vec<ParameterDescriptor>,
    telemetry: Arc<Telemetry>,
}

impl Factory {
    pub(crate) fn new(stage: DemodStage, signal: HritSignal, telemetry: Arc<Telemetry>) -> Self {
        Self {
            stage,
            parameters: stage.parameters(&signal),
            signal,
            telemetry,
        }
    }

    fn working_rate(&self, parameters: &ParameterSet) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let sps = parameters.integer("samples_per_symbol").unwrap_or(2) as f64;
        sps * self.signal.symbol_rate
    }

    /// The block of the stage, designed from the parameter set and the loop parameters.
    fn block(
        &self,
        parameters: &ParameterSet,
        rate: f64,
        bound: usize,
    ) -> Result<Block, BuildError> {
        let float = |key| parameters.float(key).unwrap_or(0.0);
        let integer = |key| {
            parameters
                .integer(key)
                .and_then(|v| usize::try_from(v).ok())
                .unwrap_or(0)
        };
        let symbol_rate = self.signal.symbol_rate;
        Ok(match self.stage {
            DemodStage::Rate => {
                let working = self.working_rate(parameters);
                if rate < working.max(self.signal.min_sample_rate()) {
                    return Err(refused(
                        "samples_per_symbol",
                        "the input sample rate is below samples_per_symbol × symbol rate",
                    ));
                }
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let (input, output) = (rate.round() as u64, working.round() as u64);
                // The matched filter removes everything above the signal band: aliases may fall
                // into the transition band (passband 80 % of the working Nyquist frequency: the
                // signal band plus the carrier stage's default offset range).
                let spec = ResamplerSpec {
                    attenuation_db: float("attenuation_db"),
                    transition_aliasing: true,
                    ..ResamplerSpec::default()
                };
                let rate_plan = plan(input, output, &spec).map_err(dsp("attenuation_db"))?;
                Block::Rate(ResamplerChain::new(&rate_plan, bound).map_err(dsp("attenuation_db"))?)
            }
            DemodStage::Agc => {
                #[allow(clippy::cast_possible_truncation)]
                let config = AgcConfig {
                    attack_s: float("attack_s"),
                    decay_s: float("decay_s"),
                    ..AgcConfig::default()
                };
                Block::Agc(Agc::new(rate, &config).map_err(dsp("attack_s"))?)
            }
            DemodStage::Carrier => {
                let config = CostasConfig {
                    loop_bandwidth: float("loop_bandwidth"),
                    damping: float("damping"),
                    max_offset_hz: float("max_offset_hz"),
                    lock_window: CARRIER_LOCK_WINDOW,
                    lock_on: CARRIER_LOCK_THRESHOLDS.0,
                    lock_off: CARRIER_LOCK_THRESHOLDS.1,
                };
                Block::Carrier(CostasLoop::new(rate, &config).map_err(dsp("max_offset_hz"))?)
            }
            DemodStage::MatchedFilter => {
                let sps = integer_sps(rate, symbol_rate).ok_or_else(|| {
                    refused(
                        "roll_off",
                        "the input rate is not a whole number of samples per symbol",
                    )
                })?;
                let taps = root_raised_cosine(sps, float("roll_off"), integer("span_symbols"))
                    .map_err(dsp("span_symbols"))?;
                Block::Matched(Fir::new(&taps).map_err(dsp("span_symbols"))?)
            }
            DemodStage::Timing => {
                let config = SymbolSyncConfig {
                    samples_per_symbol: rate / symbol_rate,
                    loop_bandwidth: float("loop_bandwidth"),
                    damping: float("damping"),
                    max_deviation: float("max_deviation"),
                    interpolator_taps: INTERPOLATOR.0,
                    interpolator_phases: INTERPOLATOR.1,
                    interpolator_bandwidth: INTERPOLATOR.2,
                    lock_window: TIMING_LOCK_WINDOW,
                    lock_on: TIMING_LOCK_THRESHOLDS.0,
                    lock_off: TIMING_LOCK_THRESHOLDS.1,
                };
                Block::Timing(SymbolSync::new(&config, bound).map_err(dsp("loop_bandwidth"))?)
            }
            DemodStage::SoftSymbols => {
                #[allow(clippy::cast_possible_truncation)]
                let config = SoftConfig {
                    target_mean_abs: float("target_mean_abs") as f32,
                    #[allow(clippy::cast_precision_loss)]
                    time_constant_symbols: integer("time_constant_symbols") as f64,
                };
                Block::Soft(SoftQuantizer::new(&config).map_err(dsp("target_mean_abs"))?)
            }
        })
    }
}

fn refused(parameter: &str, reason: &str) -> BuildError {
    BuildError {
        code: "goes_hrit.stage_build_failed",
        message: format!("parameter `{parameter}`: {reason}"),
    }
}

fn dsp(parameter: &str) -> impl Fn(DspError) -> BuildError + '_ {
    move |error| refused(parameter, &error.to_string())
}

/// Integer samples per symbol of `rate`, when it is one (within 10⁻⁶).
fn integer_sps(rate: f64, symbol_rate: f64) -> Option<usize> {
    let sps = rate / symbol_rate;
    let rounded = sps.round();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    ((sps - rounded).abs() < 1e-6 && rounded >= 2.0).then_some(rounded as usize)
}

impl StageFactory for Factory {
    fn kind(&self) -> &str {
        self.stage.kind()
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &self.parameters
    }

    fn output_rate(&self, parameters: &ParameterSet, input_rate: f64) -> f64 {
        match self.stage {
            DemodStage::Rate => self.working_rate(parameters),
            DemodStage::Timing => self.signal.symbol_rate,
            _ => input_rate,
        }
    }

    fn build(
        &self,
        parameters: &ParameterSet,
        context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        let rate = context.input_rate;
        let bound = context.block_samples().max(1) + BLOCK_MARGIN;
        if !(rate.is_finite() && rate > 0.0) {
            return Err(refused("input_rate", "the input sample rate is unknown"));
        }
        let block = self.block(parameters, rate, bound)?;
        let output_kind = if self.stage == DemodStage::SoftSymbols {
            DataKind::SoftSymbols
        } else {
            DataKind::Complex
        };
        let port = |kind| PortSpec {
            kind,
            attributes: PortAttributes::default(),
            max_unit: bound,
        };
        Ok(Box::new(DemodulatorStage {
            info: StageInfo {
                kind: self.stage.kind().to_owned(),
                name: self.stage.name().to_owned(),
                version: Version::new(1, 0, 0),
                contract: STAGE_CONTRACT,
                input: Some(port(DataKind::Complex)),
                output: Some(port(output_kind)),
                max_outputs_per_input: 1,
            },
            block,
            bound,
            output_rate: self.output_rate(parameters, rate),
            counters: StageCounters::default(),
            sequence: 0,
            interval: self.telemetry.interval_samples(rate),
            since_report: 0,
            produced_since_report: 0,
            input_rate: rate,
            telemetry: Arc::clone(&self.telemetry),
            pending: None,
            stash: (self.stage == DemodStage::SoftSymbols)
                .then(|| SoftBitsUnit::with_bound(bound).ok())
                .flatten(),
            scratch: vec![0; bound],
        }))
    }
}

/// The wrapped block.
enum Block {
    Rate(ResamplerChain),
    Agc(Agc),
    Carrier(CostasLoop),
    Matched(Fir<f32>),
    Timing(SymbolSync),
    Soft(SoftQuantizer),
}

impl Block {
    /// Most outputs for `n` inputs.
    fn outputs_for(&self, n: usize) -> usize {
        match self {
            Self::Rate(chain) => chain.outputs_for(n),
            Self::Timing(sync) => sync.max_outputs(n),
            _ => n,
        }
    }

    /// The samples no longer follow the previous ones: forget the history that depends on
    /// continuity (filters, symbol position). Tracking estimates (level, carrier frequency, symbol
    /// rate) are kept: the loops re-acquire from them.
    fn discontinuity(&mut self) {
        match self {
            Self::Rate(chain) => chain.reset(),
            Self::Matched(fir) => fir.reset(),
            Self::Timing(sync) => sync.reset_history(false),
            Self::Agc(_) | Self::Carrier(_) | Self::Soft(_) => {}
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Rate(chain) => chain.reset(),
            Self::Agc(agc) => agc.reset(),
            Self::Carrier(costas) => costas.reset(),
            Self::Matched(fir) => fir.reset(),
            Self::Timing(sync) => sync.reset(),
            Self::Soft(soft) => soft.reset(),
        }
    }

    /// Complex samples in, complex samples out; returns the count written.
    fn complex(
        &mut self,
        input: &[swr_core::Cf32],
        output: &mut [swr_core::Cf32],
    ) -> Option<usize> {
        match self {
            Self::Rate(chain) => chain.process(input, output).ok(),
            Self::Agc(agc) => agc.process_into(input, output).ok().map(|()| input.len()),
            Self::Carrier(costas) => costas
                .process_into(input, output)
                .ok()
                .map(|()| input.len()),
            Self::Matched(fir) => fir
                .process(input, &mut output[..input.len()])
                .ok()
                .map(|()| input.len()),
            Self::Timing(sync) => sync.process(input, output).ok(),
            Self::Soft(_) => None,
        }
    }

    /// Stores the block's estimates; `rate_ratio` is the measured output-to-input count ratio of
    /// the interval relative to nominal (the timing stage's symbol rate).
    fn publish(&self, telemetry: &Telemetry, rate_ratio: f64) {
        let db = |v: f32| (v > 0.0).then(|| 20.0 * f64::from(v).log10());
        match self {
            Self::Rate(_) | Self::Matched(_) => return,
            Self::Agc(agc) => {
                telemetry.store(Field::SignalLevel, db(agc.level()));
                telemetry.store(Field::Gain, db(agc.gain()));
            }
            Self::Carrier(costas) => {
                let metric = costas.lock_metric();
                telemetry.store(Field::CarrierOffset, costas.mean_frequency_hz());
                telemetry.store(Field::CarrierLockIndicator, metric.map(f64::from));
                telemetry.store_flag(Field::CarrierLocked, metric.map(|_| costas.locked()));
            }
            Self::Timing(sync) => {
                let metric = sync.lock_metric();
                // Symbols out per sample in over the interval, relative to nominal: an average
                // over the interval, steadier than the loop's instantaneous rate.
                telemetry.store(Field::SymbolRateOffset, Some((rate_ratio - 1.0) * 1e6));
                telemetry.store(Field::TimingLockIndicator, metric.map(f64::from));
                telemetry.store_flag(Field::TimingLocked, metric.map(|_| sync.locked()));
            }
            Self::Soft(soft) => telemetry.store(Field::SoftLevel, Some(f64::from(soft.level()))),
        }
        telemetry.published();
    }

    fn status(&self) -> StageStatus {
        let lost = match self {
            Self::Carrier(costas) => costas.lock_metric().is_some() && !costas.locked(),
            Self::Timing(sync) => sync.lock_metric().is_some() && !sync.locked(),
            _ => false,
        };
        if lost {
            StageStatus::LockLost
        } else {
            StageStatus::Nominal
        }
    }
}

/// A demodulator stage.
struct DemodulatorStage {
    info: StageInfo,
    block: Block,
    bound: usize,
    output_rate: f64,
    counters: StageCounters,
    sequence: u64,
    telemetry: Arc<Telemetry>,
    interval: u64,
    since_report: u64,
    produced_since_report: u64,
    input_rate: f64,
    /// Soft symbols gathered from short input units, not yet written (soft-symbols stage only):
    /// the link to the decoding unit carries few large units whatever the size of the units
    /// inside the signal unit.
    pending: Option<SoftBitsUnit>,
    /// A second empty unit of the soft-symbols stage: at a discontinuity the gathered unit is
    /// written and the next one starts in the same call, before the engine recycled any.
    stash: Option<SoftBitsUnit>,
    /// Where the quantizer writes before the symbols are appended to `pending`.
    scratch: Vec<i8>,
}

impl DemodulatorStage {
    fn data_error(&mut self, discontinuity: bool, output: &mut Output) -> Outcome {
        self.counters.data_errors += 1;
        if discontinuity {
            output.mark_discontinuity();
        }
        Outcome::DataError { count: 1 }
    }

    /// Counts an input of `consumed` samples that gave `produced` elements and publishes the
    /// block's estimates once per telemetry interval.
    fn report(&mut self, consumed: usize, produced: usize) {
        self.since_report += consumed as u64;
        self.produced_since_report += produced as u64;
        if self.since_report >= self.interval {
            #[allow(clippy::cast_precision_loss)]
            let ratio = (self.produced_since_report as f64 * self.input_rate)
                / (self.since_report as f64 * self.output_rate);
            self.block.publish(&self.telemetry, ratio);
            self.since_report = 0;
            self.produced_since_report = 0;
        }
    }

    /// Writes the gathered soft symbols as one unit.
    fn write_pending(&mut self, output: &mut Output) -> bool {
        let Some(mut unit) = self.pending.take() else {
            return false;
        };
        unit.header.sequence = self.sequence;
        self.sequence += 1;
        self.counters.units_out += 1;
        // The caller checked the room; a refused push is a sizing fault of the engine.
        output.push(Unit::SoftBits(unit)).is_none()
    }

    /// The soft-symbols stage: quantizes `source` and appends the result to the gathered unit,
    /// written when the next input may not fit or at a discontinuity.
    fn soft(
        &mut self,
        source: &ComplexUnit,
        header: swr_core::UnitHeader,
        output: &mut Output,
    ) -> Outcome {
        let samples = source.data();
        let n = samples.len();
        if self.stash.is_none()
            && let Some(Unit::SoftBits(unit)) = output.spare(UnitKind::SoftBits)
        {
            self.stash = Some(unit);
        }
        let held = self.pending.as_ref().map_or(0, |unit| unit.data().len());
        let mut written = false;
        if header.discontinuity {
            // The stage contract puts the marker on the next output: that is the unit gathered
            // before the gap, written now. The unit that starts at the gap carries it too.
            output.mark_discontinuity();
        }
        if held > 0 && (header.discontinuity || held + n > self.bound) {
            written = self.write_pending(output);
        }
        if header.discontinuity {
            output.mark_discontinuity();
        }
        let Block::Soft(soft) = &mut self.block else {
            return self.data_error(false, output);
        };
        // The constellation view: a copy only when a reader asked for one (task 228); never
        // blocks, never allocates.
        self.telemetry.constellation().offer(samples);
        if soft.process(samples, &mut self.scratch[..n]).is_err() {
            return self.data_error(false, output);
        }
        if self.pending.is_none() {
            let spare = match output.spare(UnitKind::SoftBits) {
                Some(Unit::SoftBits(unit)) => Some(unit),
                _ => None,
            };
            let Some(mut unit) = spare
                .or_else(|| self.stash.take())
                .or_else(|| SoftBitsUnit::with_bound(self.bound).ok())
            else {
                return self.data_error(false, output);
            };
            unit.header.time = header.time;
            unit.header.quality = header.quality;
            unit.rate = self.output_rate;
            unit.center_frequency_hz = source.center_frequency_hz;
            self.pending = Some(unit);
        }
        let Some(unit) = self.pending.as_mut() else {
            return self.data_error(false, output);
        };
        if unit.extend(&self.scratch[..n]).is_err() {
            return self.data_error(false, output);
        }
        let held = unit.data().len();
        self.report(n, n);
        // An input of the same size would not fit any more: the unit is complete.
        if !written && held + n > self.bound {
            written = self.write_pending(output);
        }
        if written {
            Outcome::Processed
        } else {
            Outcome::NeedsMoreInput
        }
    }

    /// Runs the block on `samples` into a unit taken from the spares (or allocated during the
    /// warm-up); `None` when the output does not fit.
    fn run(&mut self, samples: &[swr_core::Cf32], output: &mut Output) -> Option<Unit> {
        let n = self.block.outputs_for(samples.len());
        let spare = match output.spare(UnitKind::Complex) {
            Some(Unit::Complex(unit)) => Some(unit),
            _ => None,
        };
        let mut unit = spare.or_else(|| ComplexUnit::with_bound(self.bound).ok())?;
        let dst = unit.fill(n).ok()?;
        let written = self.block.complex(samples, dst)?;
        unit.truncate(written);
        Some(Unit::Complex(unit))
    }
}

impl Stage for DemodulatorStage {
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
            return self.data_error(header.discontinuity, output);
        };
        let samples = source.data();
        if samples.len() > self.bound {
            return self.data_error(header.discontinuity, output);
        }
        if matches!(self.block, Block::Soft(_)) {
            return self.soft(source, header, output);
        }
        if header.discontinuity {
            self.block.discontinuity();
            output.mark_discontinuity();
        }
        let Some(mut unit) = self.run(samples, output) else {
            return self.data_error(false, output);
        };
        self.report(samples.len(), unit.len());
        if unit.is_empty() {
            output.recycle(unit);
            return Outcome::NeedsMoreInput;
        }
        if let Some(h) = unit.header_mut() {
            h.sequence = self.sequence;
            h.time = header.time;
            h.quality = header.quality;
        }
        match &mut unit {
            Unit::Complex(u) => {
                u.rate = self.output_rate;
                u.center_frequency_hz = source.center_frequency_hz;
            }
            Unit::SoftBits(u) => {
                u.rate = self.output_rate;
                u.center_frequency_hz = source.center_frequency_hz;
            }
            _ => {}
        }
        self.sequence += 1;
        self.counters.units_out += 1;
        if output.push(unit).is_some() {
            // Room was checked above; a refused push is a sizing fault of the engine.
            return Outcome::OutputFull;
        }
        Outcome::Processed
    }

    fn flush(&mut self, output: &mut Output) -> Outcome {
        // The blocks hold at most a filter history or a fraction of a symbol: nothing that forms
        // an output of its own. The soft-symbols stage writes what it gathered.
        if self.pending.as_ref().is_some_and(|u| !u.data().is_empty()) {
            if output.room() == 0 {
                return Outcome::OutputFull;
            }
            self.write_pending(output);
        }
        Outcome::Processed
    }

    fn reset(&mut self) {
        self.block.reset();
        self.counters = StageCounters::default();
        self.sequence = 0;
        self.since_report = 0;
        self.produced_since_report = 0;
        self.pending = None;
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        // No parameter is live: a change needs a restart (the loops are designed at build).
        Err(ParameterError::Unknown)
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }

    fn status(&self) -> StageStatus {
        self.block.status()
    }
}
