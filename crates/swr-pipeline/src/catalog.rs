// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine catalog (task 069): protocol-independent stages that wrap the `swr-dsp` blocks of
//! Phase 6, so plugins reference them instead of duplicating them. No signal processing here: each
//! adapter maps parameters and moves samples between units and the block.
//!
//! | Kind | Block | Input → output |
//! |---|---|---|
//! | `engine.convert` | `cu8_to_cf32`, `cs16_to_cf32` (task 057) | `iq` → `complex` |
//! | `engine.dc_block` | `DcBlocker` (task 163) | `complex` → `complex` |
//! | `engine.frequency_shift` | `Mixer` (task 061) | `complex` → `complex` |
//! | `engine.lowpass` | `lowpass` design + `Fir` (task 062) | `complex` → `complex` |
//! | `engine.resample` | `RationalResampler` (task 063) | `complex` → `complex` |

use std::sync::Arc;

use swr_core::{ComplexUnit, IqBlock, Unit, UnitKind};
use swr_dsp::filter::{Fir, LowpassSpec, lowpass};
use swr_dsp::freq::Mixer;
use swr_dsp::resample::{RationalResampler, ResamplerSpec};
use swr_dsp::{DspError, cs16_to_cf32, cu8_to_cf32};
use swr_plugin::{
    BuildContext, BuildError, DataKind, Outcome, Output, ParameterDescriptor, ParameterError,
    ParameterKind, ParameterSet, ParameterValue, PortAttributes, PortSpec, STAGE_CONTRACT, Stage,
    StageCounters, StageFactory, StageInfo, Version,
};

/// Every factory of the catalog.
#[must_use]
pub fn factories() -> Vec<Arc<dyn StageFactory>> {
    vec![
        Arc::new(Catalog::Convert.factory()),
        Arc::new(Catalog::DcBlock.factory()),
        Arc::new(Catalog::FrequencyShift.factory()),
        Arc::new(Catalog::Lowpass.factory()),
        Arc::new(Catalog::Resample.factory()),
    ]
}

/// The stages of the catalog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Catalog {
    /// `engine.convert`.
    Convert,
    /// `engine.dc_block`.
    DcBlock,
    /// `engine.frequency_shift`.
    FrequencyShift,
    /// `engine.lowpass`.
    Lowpass,
    /// `engine.resample`.
    Resample,
}

impl Catalog {
    /// Stage kind.
    #[must_use]
    pub fn kind(self) -> &'static str {
        match self {
            Self::Convert => "engine.convert",
            Self::DcBlock => "engine.dc_block",
            Self::FrequencyShift => "engine.frequency_shift",
            Self::Lowpass => "engine.lowpass",
            Self::Resample => "engine.resample",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Convert => "Format conversion",
            Self::DcBlock => "DC offset removal",
            Self::FrequencyShift => "Frequency shift",
            Self::Lowpass => "Low-pass filter",
            Self::Resample => "Rational resampler",
        }
    }

    fn parameters(self) -> Vec<ParameterDescriptor> {
        let float = |key: &str, min: f64, max: f64, default: f64, unit: &str| {
            ParameterDescriptor::new(
                key,
                ParameterKind::Float { min, max },
                ParameterValue::Float(default),
            )
            .unit(unit)
            .described_by(&format!("stage.{}.{key}", self.kind()))
        };
        let factor = |key: &str| {
            ParameterDescriptor::new(
                key,
                ParameterKind::Integer {
                    min: 1,
                    max: 256,
                    step: 1,
                },
                ParameterValue::Integer(1),
            )
            .described_by(&format!("stage.{}.{key}", self.kind()))
        };
        match self {
            Self::Convert => Vec::new(),
            Self::DcBlock => vec![float("time_constant_s", 1e-4, 60.0, 0.05, "s")],
            Self::FrequencyShift => vec![float("shift_hz", -5e8, 5e8, 0.0, "Hz").live()],
            Self::Lowpass => vec![
                float("passband_hz", 0.0, 5e8, 400_000.0, "Hz"),
                float("transition_hz", 1.0, 5e8, 100_000.0, "Hz"),
                float("attenuation_db", 21.0, 150.0, 60.0, "dB"),
            ],
            Self::Resample => vec![
                factor("interpolation"),
                factor("decimation"),
                float("attenuation_db", 21.0, 150.0, 60.0, "dB"),
            ],
        }
    }

    fn factory(self) -> CatalogFactory {
        CatalogFactory {
            stage: self,
            parameters: self.parameters(),
        }
    }
}

/// The factory of one catalog stage.
pub struct CatalogFactory {
    stage: Catalog,
    parameters: Vec<ParameterDescriptor>,
}

fn failed(error: DspError, parameter: &str) -> BuildError {
    BuildError {
        code: "pipeline.stage_build_failed",
        message: format!("parameter `{parameter}` does not suit the sample rate ({error})"),
    }
}

fn factors(parameters: &ParameterSet) -> (u32, u32) {
    let get = |key| {
        parameters
            .integer(key)
            .and_then(|v| u32::try_from(v).ok())
            .unwrap_or(1)
    };
    (get("interpolation"), get("decimation"))
}

impl StageFactory for CatalogFactory {
    fn kind(&self) -> &str {
        self.stage.kind()
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &self.parameters
    }

    fn output_rate(&self, parameters: &ParameterSet, input_rate: f64) -> f64 {
        if self.stage == Catalog::Resample {
            let (l, m) = factors(parameters);
            input_rate * f64::from(l) / f64::from(m)
        } else {
            input_rate
        }
    }

    fn build(
        &self,
        parameters: &ParameterSet,
        context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        let rate = context.input_rate;
        let block = context.block_samples().max(1);
        let float = |key| parameters.float(key).unwrap_or(0.0);
        let (adapter, bound) = match self.stage {
            Catalog::Convert => (Adapter::Convert, block),
            Catalog::DcBlock => (
                Adapter::Dc(
                    swr_dsp::dc::DcBlocker::new(rate, float("time_constant_s"))
                        .map_err(|e| failed(e, "time_constant_s"))?,
                ),
                block,
            ),
            Catalog::FrequencyShift => (
                Adapter::Shift(
                    Mixer::new(rate, float("shift_hz")).map_err(|e| failed(e, "shift_hz"))?,
                ),
                block,
            ),
            Catalog::Lowpass => {
                let taps = lowpass(&LowpassSpec {
                    sample_rate: rate,
                    passband_hz: float("passband_hz"),
                    transition_hz: float("transition_hz"),
                    attenuation_db: float("attenuation_db"),
                })
                .map_err(|e| failed(e, "passband_hz"))?;
                (
                    Adapter::Lowpass(Fir::new(&taps).map_err(|e| failed(e, "transition_hz"))?),
                    block,
                )
            }
            Catalog::Resample => {
                let (l, m) = factors(parameters);
                let resampler = RationalResampler::new(
                    l,
                    m,
                    &ResamplerSpec {
                        attenuation_db: float("attenuation_db"),
                        ..ResamplerSpec::default()
                    },
                )
                .map_err(|e| failed(e, "interpolation"))?;
                let bound = resampler.outputs_for(block) + l as usize + 1;
                (Adapter::Resample(resampler), bound)
            }
        };
        let input_kind = if self.stage == Catalog::Convert {
            DataKind::Iq
        } else {
            DataKind::Complex
        };
        let port = |kind, max_unit| PortSpec {
            kind,
            attributes: PortAttributes::default(),
            max_unit,
        };
        Ok(Box::new(CatalogStage {
            info: StageInfo {
                kind: self.stage.kind().to_owned(),
                name: self.stage.name().to_owned(),
                version: Version::new(1, 0, 0),
                contract: STAGE_CONTRACT,
                input: Some(port(input_kind, block)),
                output: Some(port(DataKind::Complex, bound)),
                max_outputs_per_input: 1,
            },
            adapter,
            output_rate: self.output_rate(parameters, rate),
            bound,
            counters: StageCounters::default(),
            sequence: 0,
            cursor: 0,
        }))
    }
}

/// The wrapped block.
enum Adapter {
    Convert,
    Dc(swr_dsp::dc::DcBlocker),
    Shift(Mixer),
    Lowpass(Fir<f32>),
    Resample(RationalResampler),
}

/// A catalog stage.
struct CatalogStage {
    info: StageInfo,
    adapter: Adapter,
    output_rate: f64,
    bound: usize,
    counters: StageCounters,
    sequence: u64,
    /// Samples of the current IQ block already converted (`engine.convert` only).
    cursor: usize,
}

/// Samples per unit `engine.convert` writes: an IQ block is split into pieces that stay in the
/// processor's cache through every stage after it (task 239).
const PIECE_SAMPLES: usize = 4096;

/// Most pieces one IQ block is split into (below the engine's limit of `OutputFull` answers).
const MAX_PIECES: usize = 256;

/// The piece length for an IQ block of `len` samples.
fn piece_len(len: usize) -> usize {
    PIECE_SAMPLES.max(len.div_ceil(MAX_PIECES))
}

impl CatalogStage {
    /// Runs the block from `input` into `out`; `false` when the input does not fit.
    fn run(&mut self, input: &Unit, out: &mut ComplexUnit, discontinuity: bool) -> bool {
        match (&mut self.adapter, input) {
            (Adapter::Convert, Unit::Iq(block)) => {
                let end = block.len().min(self.cursor + piece_len(block.len()));
                let done = convert(block, self.cursor..end, out);
                self.cursor = end;
                done
            }
            (adapter, Unit::Complex(unit)) => {
                let samples = unit.data();
                let n = match adapter {
                    Adapter::Resample(r) => {
                        if discontinuity {
                            r.reset();
                        }
                        r.outputs_for(samples.len())
                    }
                    _ => samples.len(),
                };
                let Ok(dst) = out.fill(n) else {
                    return false;
                };
                let written = match adapter {
                    Adapter::Dc(dc) => {
                        dst.copy_from_slice(samples);
                        dc.process_flagged(dst, discontinuity);
                        Ok(n)
                    }
                    Adapter::Shift(mixer) => mixer.process_into(samples, dst).map(|()| n),
                    Adapter::Lowpass(fir) => {
                        if discontinuity {
                            fir.reset();
                        }
                        fir.process(samples, dst).map(|()| n)
                    }
                    Adapter::Resample(r) => r.process(samples, dst),
                    Adapter::Convert => Ok(0),
                };
                match written {
                    Ok(written) => {
                        out.truncate(written);
                        true
                    }
                    Err(_) => false,
                }
            }
            _ => false,
        }
    }
}

/// Converts the samples `range` of `block` into `out`.
fn convert(block: &IqBlock, range: std::ops::Range<usize>, out: &mut ComplexUnit) -> bool {
    let Ok(dst) = out.fill(range.len()) else {
        return false;
    };
    let done = match block {
        IqBlock::Cu8(b) => b
            .read()
            .samples()
            .get(range)
            .is_some_and(|src| cu8_to_cf32(src, dst).is_ok()),
        IqBlock::Cs16(b) => b
            .read()
            .samples()
            .get(range)
            .is_some_and(|src| cs16_to_cf32(src, dst).is_ok()),
        IqBlock::Cf32(b) => b.read().samples().get(range).is_some_and(|src| {
            dst.copy_from_slice(src);
            true
        }),
    };
    let metadata = block.metadata();
    out.rate = metadata.sample_rate_hz;
    out.center_frequency_hz = Some(metadata.center_frequency_hz);
    done
}

impl Stage for CatalogStage {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        if output.room() == 0 {
            return Outcome::OutputFull;
        }
        // An IQ block is converted piece by piece: the first call of a block counts it and
        // carries its discontinuity marker, the following ones continue it.
        let first = self.cursor == 0;
        let mut header = input.header();
        if first {
            self.counters.units_in += 1;
        } else {
            header.discontinuity = false;
        }
        let spare = match output.spare(UnitKind::Complex) {
            Some(Unit::Complex(unit)) => Some(unit),
            _ => None,
        };
        let Some(mut unit) = spare.or_else(|| ComplexUnit::with_bound(self.bound).ok()) else {
            self.counters.data_errors += 1;
            return Outcome::DataError { count: 1 };
        };
        if !self.run(input, &mut unit, header.discontinuity) {
            self.cursor = 0;
            self.counters.data_errors += 1;
            if header.discontinuity {
                output.mark_discontinuity();
            }
            return Outcome::DataError { count: 1 };
        }
        if let Unit::Complex(source) = input {
            unit.rate = if self.output_rate > 0.0 {
                self.output_rate
            } else {
                source.rate
            };
            unit.center_frequency_hz = source.center_frequency_hz;
        }
        unit.header.sequence = self.sequence;
        unit.header.time = header.time;
        unit.header.quality = header.quality;
        self.sequence += 1;
        if header.discontinuity {
            output.mark_discontinuity();
        }
        // More of the IQ block is left: the engine drains the output and calls again with it.
        let more = matches!(input, Unit::Iq(block) if self.cursor < block.len());
        if !more {
            self.cursor = 0;
        }
        if unit.data().is_empty() {
            return Outcome::NeedsMoreInput;
        }
        self.counters.units_out += 1;
        if output.push(Unit::Complex(unit)).is_some() || more {
            return Outcome::OutputFull;
        }
        Outcome::Processed
    }

    fn flush(&mut self, _output: &mut Output) -> Outcome {
        Outcome::Processed
    }

    fn reset(&mut self) {
        match &mut self.adapter {
            Adapter::Convert => {}
            Adapter::Dc(dc) => dc.reset(),
            Adapter::Shift(mixer) => mixer.reset(),
            Adapter::Lowpass(fir) => fir.reset(),
            Adapter::Resample(r) => r.reset(),
        }
        self.counters = StageCounters::default();
        self.sequence = 0;
        self.cursor = 0;
    }

    fn apply(&mut self, name: &str, value: &ParameterValue) -> Result<(), ParameterError> {
        match (&mut self.adapter, name, value) {
            (Adapter::Shift(mixer), "shift_hz", ParameterValue::Float(shift)) => mixer
                .set_shift(*shift)
                .map_err(|_| ParameterError::Rejected("beyond half the sample rate")),
            _ => Err(ParameterError::Unknown),
        }
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }
}
