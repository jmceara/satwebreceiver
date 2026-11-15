// SPDX-License-Identifier: GPL-3.0-or-later

//! Rate planner and resampler chain.
//!
//! [`plan`] turns an input and a target rate into stages: integer decimation stages first (each a
//! [`DecimatingFir`] with factor 2–8, its stopband placed at `fs' − f_p` so that only the band the
//! last stage removes may alias), then one rational stage when the remaining ratio reduces to factors
//! up to [`MAX_RATIONAL_FACTOR`], else one arbitrary-ratio stage. The plan carries its cost in
//! multiply-adds per input sample; the pipeline compares `macs_per_second` with the DSP budget of the
//! performance profile (task 067) at configuration time. [`ResamplerChain`] runs a plan and updates
//! block metadata.

use std::time::Duration;

use swr_core::{Cf32, SharedBlock, WritableBlock};

use super::{
    ArbitraryResampler, MAX_RATIONAL_FACTOR, RationalResampler, ResamplerSpec, gcd, invalid,
};
use crate::error::DspError;
use crate::filter::design::{LowpassSpec, kaiser_taps, lowpass};
use crate::filter::{DecimatingFir, MAX_TAPS};

/// One stage of a plan.
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    /// Low-pass and keep one sample in `factor`.
    Decimate {
        /// Decimation factor, 2 to 8.
        factor: u32,
        /// Input rate of the stage.
        input_rate: f64,
        /// Passband edge (protected band).
        passband_hz: f64,
        /// Stopband edge (`input_rate / factor − passband_hz`).
        stopband_hz: f64,
        /// Taps of the designed filter.
        taps: usize,
    },
    /// Rational resampler.
    Rational {
        /// Interpolation factor `L`.
        interpolation: u32,
        /// Decimation factor `M`.
        decimation: u32,
        /// Taps per polyphase branch.
        taps_per_branch: usize,
    },
    /// Arbitrary-ratio resampler.
    Arbitrary {
        /// Output rate / input rate of the stage.
        ratio: f64,
        /// Taps per polyphase branch.
        taps_per_branch: usize,
    },
}

/// A resampling plan from `input_rate` to `output_rate`.
#[derive(Clone, Debug, PartialEq)]
pub struct RatePlan {
    /// Input rate, samples per second.
    pub input_rate: u64,
    /// Output rate, samples per second.
    pub output_rate: u64,
    /// Stages in order; empty when the rates are equal.
    pub stages: Vec<Stage>,
    /// Real multiply-adds per complex input sample, all stages together.
    pub macs_per_input_sample: f64,
    /// Design used by every stage.
    pub spec: ResamplerSpec,
}

impl RatePlan {
    /// Real multiply-adds per second at the input rate (cost to compare with the profile).
    #[must_use]
    pub fn macs_per_second(&self) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let rate = self.input_rate as f64;
        self.macs_per_input_sample * rate
    }
}

/// Factors of `d` grouped into stages of at most 8, largest first; `None` if a prime factor
/// exceeds 7.
fn stage_factors(mut d: u64) -> Option<Vec<u32>> {
    let mut primes = Vec::new();
    for p in [7u64, 5, 3, 2] {
        while d.is_multiple_of(p) {
            primes.push(p);
            d /= p;
        }
    }
    if d != 1 {
        return None;
    }
    let mut groups: Vec<u64> = Vec::new();
    for p in primes {
        match groups.iter_mut().find(|g| **g * p <= 8) {
            Some(group) => *group *= p,
            None => groups.push(p),
        }
    }
    groups.sort_unstable_by(|a, b| b.cmp(a));
    groups.into_iter().map(|g| u32::try_from(g).ok()).collect()
}

/// Plans the conversion from `input_rate` to `output_rate` (ratio within `[1/4096, 64]`).
///
/// # Errors
///
/// `InvalidParameter` for a rate of 0, a ratio out of range, or a design beyond the tap limits.
pub fn plan(input_rate: u64, output_rate: u64, spec: &ResamplerSpec) -> Result<RatePlan, DspError> {
    if input_rate == 0 || output_rate == 0 {
        return Err(invalid("rate"));
    }
    #[allow(clippy::cast_precision_loss)]
    let (fin, fout) = (input_rate as f64, output_rate as f64);
    let ratio = fout / fin;
    if !(1.0 / 4096.0..=64.0).contains(&ratio) {
        return Err(invalid("ratio"));
    }
    if !(spec.passband_fraction > 0.0 && spec.passband_fraction < 1.0) {
        return Err(invalid("passband_fraction"));
    }
    let passband = spec.passband_fraction * fin.min(fout) / 2.0;
    let mut stages = Vec::new();
    let mut macs = 0.0;
    // Integer pre-decimation: the largest D = floor(in/out) made of factors up to 8, else the
    // greedy largest factors that keep the rate at or above the output.
    let mut total: u64 = 1;
    if input_rate > output_rate {
        let floor = input_rate / output_rate;
        let factors = (2..=floor)
            .rev()
            .find_map(stage_factors)
            .unwrap_or_default();
        let mut rate = fin;
        for factor in factors {
            let next = rate / f64::from(factor);
            let stopband = next - passband;
            let taps = kaiser_taps(
                spec.attenuation_db + crate::filter::design::DESIGN_MARGIN_DB,
                (stopband - passband) / rate,
            );
            if taps > MAX_TAPS {
                return Err(invalid("attenuation_db"));
            }
            #[allow(clippy::cast_precision_loss)]
            {
                macs += 2.0 * taps as f64 / f64::from(factor) * (rate / fin);
            }
            stages.push(Stage::Decimate {
                factor,
                input_rate: rate,
                passband_hz: passband,
                stopband_hz: stopband,
                taps,
            });
            rate = next;
            total *= u64::from(factor);
        }
    }
    // Remaining ratio: output · D / input, reduced.
    let numerator = u128::from(output_rate) * u128::from(total);
    let denominator = u128::from(input_rate);
    let divisor = u128::from(gcd(
        u64::try_from(numerator).map_err(|_| invalid("rate"))?,
        input_rate,
    ));
    let (l, m) = (numerator / divisor, denominator / divisor);
    #[allow(clippy::cast_precision_loss)]
    let stage_rate = fin / total as f64;
    if l != m {
        let rational = (l <= u128::from(MAX_RATIONAL_FACTOR)
            && m <= u128::from(MAX_RATIONAL_FACTOR))
        .then(|| {
            #[allow(clippy::cast_possible_truncation)] // both ≤ MAX_RATIONAL_FACTOR
            RationalResampler::new(l as u32, m as u32, spec).ok()
        })
        .flatten();
        if let Some(resampler) = rational {
            let (interpolation, decimation) = resampler.factors();
            #[allow(clippy::cast_precision_loss)]
            {
                macs += 2.0 * resampler.taps_per_branch() as f64 * fout / fin;
            }
            stages.push(Stage::Rational {
                interpolation,
                decimation,
                taps_per_branch: resampler.taps_per_branch(),
            });
        } else {
            let stage_ratio = fout / stage_rate;
            let resampler = ArbitraryResampler::new(stage_ratio, spec)?;
            #[allow(clippy::cast_precision_loss)]
            {
                macs += 4.0 * resampler.taps_per_branch() as f64 * fout / fin;
            }
            stages.push(Stage::Arbitrary {
                ratio: stage_ratio,
                taps_per_branch: resampler.taps_per_branch(),
            });
        }
    }
    Ok(RatePlan {
        input_rate,
        output_rate,
        stages,
        macs_per_input_sample: macs,
        spec: *spec,
    })
}

#[derive(Clone, Debug)]
enum Runner {
    Decimate(DecimatingFir<f32>),
    Rational(RationalResampler),
    Arbitrary(ArbitraryResampler),
}

impl Runner {
    fn outputs_for(&self, n: usize) -> usize {
        match self {
            Self::Decimate(s) => s.outputs_for(n),
            Self::Rational(s) => s.outputs_for(n),
            Self::Arbitrary(s) => s.outputs_for(n),
        }
    }

    fn process(&mut self, input: &[Cf32], output: &mut [Cf32]) -> Result<usize, DspError> {
        match self {
            Self::Decimate(s) => s.process(input, output),
            Self::Rational(s) => s.process(input, output),
            Self::Arbitrary(s) => s.process(input, output),
        }
    }

    fn reset(&mut self) {
        match self {
            Self::Decimate(s) => s.reset(),
            Self::Rational(s) => s.reset(),
            Self::Arbitrary(s) => s.reset(),
        }
    }
}

/// Runs a [`RatePlan`]: the stages in order with intermediate buffers sized at construction.
#[derive(Clone, Debug)]
pub struct ResamplerChain {
    plan: RatePlan,
    runners: Vec<Runner>,
    buffers: Vec<Vec<Cf32>>,
    max_block: usize,
    /// Total group delay in input samples.
    delay: f64,
    inputs: u64,
    outputs: u64,
}

impl ResamplerChain {
    /// Builds the stages of `plan` for input blocks of up to `max_block` samples (longer inputs are
    /// processed in pieces). Allocates; configuration time only.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for a `max_block` of 0 or a stage that cannot be built.
    pub fn new(plan: &RatePlan, max_block: usize) -> Result<Self, DspError> {
        if max_block == 0 {
            return Err(invalid("max_block"));
        }
        let mut runners = Vec::new();
        let mut buffers = Vec::new();
        let mut delay = 0.0;
        #[allow(clippy::cast_precision_loss)]
        let fin = plan.input_rate as f64;
        let mut rate = fin;
        let mut len = max_block;
        for stage in &plan.stages {
            let (runner, stage_delay, next_rate) = match stage {
                Stage::Decimate {
                    factor,
                    input_rate,
                    passband_hz,
                    stopband_hz,
                    ..
                } => {
                    let taps = lowpass(&LowpassSpec {
                        sample_rate: *input_rate,
                        passband_hz: *passband_hz,
                        transition_hz: stopband_hz - passband_hz,
                        attenuation_db: plan.spec.attenuation_db,
                    })?;
                    #[allow(clippy::cast_precision_loss)]
                    let d = (taps.len() - 1) as f64 / 2.0;
                    let fir = DecimatingFir::new(&taps, *factor as usize)?;
                    (Runner::Decimate(fir), d, rate / f64::from(*factor))
                }
                Stage::Rational {
                    interpolation,
                    decimation,
                    ..
                } => {
                    let r = RationalResampler::new(*interpolation, *decimation, &plan.spec)?;
                    let d = r.delay_input_samples();
                    let next = rate * f64::from(*interpolation) / f64::from(*decimation);
                    (Runner::Rational(r), d, next)
                }
                Stage::Arbitrary { ratio, .. } => {
                    let r = ArbitraryResampler::new(*ratio, &plan.spec)?;
                    let d = r.delay_input_samples();
                    (Runner::Arbitrary(r), d, rate * ratio)
                }
            };
            delay += stage_delay * fin / rate;
            // Most outputs a block of `len` can produce from any phase: the fresh count plus one.
            len = runner.outputs_for(len) + 1;
            runners.push(runner);
            buffers.push(vec![Cf32::default(); len]);
            rate = next_rate;
        }
        Ok(Self {
            plan: plan.clone(),
            runners,
            buffers,
            max_block,
            delay,
            inputs: 0,
            outputs: 0,
        })
    }

    /// The plan.
    #[must_use]
    pub fn plan(&self) -> &RatePlan {
        &self.plan
    }

    /// Group delay of all stages, in input samples.
    #[must_use]
    pub fn delay_input_samples(&self) -> f64 {
        self.delay
    }

    /// Outputs that `input_len` more inputs produce (exact): each stage's count does not depend on
    /// how its input is split, so the counts compose.
    #[must_use]
    pub fn outputs_for(&self, input_len: usize) -> usize {
        if self.runners.is_empty() {
            return input_len;
        }
        self.runners
            .iter()
            .fold(input_len, |n, runner| runner.outputs_for(n))
    }

    /// Resamples `input` into `output`; returns the number of outputs
    /// ([`ResamplerChain::outputs_for`]). Allocates nothing.
    ///
    /// # Errors
    ///
    /// `DestinationTooSmall` when `output` cannot hold them; nothing is processed.
    pub fn process(&mut self, input: &[Cf32], output: &mut [Cf32]) -> Result<usize, DspError> {
        let needed = self.outputs_for(input.len());
        if output.len() < needed {
            return Err(DspError::DestinationTooSmall {
                needed,
                available: output.len(),
            });
        }
        let mut written = 0;
        for piece in input.chunks(self.max_block) {
            let produced = self.process_piece(piece, &mut output[written..])?;
            written += produced;
        }
        Ok(written)
    }

    fn process_piece(&mut self, input: &[Cf32], output: &mut [Cf32]) -> Result<usize, DspError> {
        let stages = self.runners.len();
        if stages == 0 {
            if output.len() < input.len() {
                return Err(DspError::DestinationTooSmall {
                    needed: input.len(),
                    available: output.len(),
                });
            }
            output[..input.len()].copy_from_slice(input);
            self.inputs += input.len() as u64;
            self.outputs += input.len() as u64;
            return Ok(input.len());
        }
        // Check the final count before touching any state.
        let mut n = input.len();
        for runner in &self.runners {
            n = runner.outputs_for(n);
        }
        if output.len() < n {
            return Err(DspError::DestinationTooSmall {
                needed: n,
                available: output.len(),
            });
        }
        let mut len = input.len();
        for index in 0..stages {
            let (before, after) = self.buffers.split_at_mut(index);
            let source: &[Cf32] = if index == 0 {
                input
            } else {
                &before[index - 1][..len]
            };
            let target: &mut [Cf32] = if index + 1 == stages {
                &mut *output
            } else {
                &mut after[0][..]
            };
            len = self.runners[index].process(source, target)?;
        }
        self.inputs += input.len() as u64;
        self.outputs += len as u64;
        Ok(len)
    }

    /// Resamples a pool block into another and fills the output metadata: the output rate, the
    /// same sequence, center frequency and discontinuity flag, and the times of the signal instant
    /// of the first output sample (input time, plus the offset of that output, minus the group
    /// delay). Allocates nothing.
    ///
    /// # Errors
    ///
    /// As [`ResamplerChain::process`]; the output block is then empty.
    pub fn process_block(
        &mut self,
        input: &SharedBlock<Cf32>,
        output: &mut WritableBlock<Cf32>,
    ) -> Result<usize, DspError> {
        let reader = input.read();
        let mut writer = output.write();
        let first_output = self.outputs;
        let first_input = self.inputs;
        let result = self.process(reader.samples(), writer.buffer_mut());
        let mut metadata = *reader.metadata();
        #[allow(clippy::cast_precision_loss)]
        {
            metadata.sample_rate_hz = self.plan.output_rate as f64;
        }
        // Offset of the first output's instant from the first input sample, in input samples:
        // m·in/out − n − delay.
        let exact = i128::from(first_output) * i128::from(self.plan.input_rate)
            - i128::from(first_input) * i128::from(self.plan.output_rate);
        #[allow(clippy::cast_precision_loss)]
        let offset_samples = exact as f64 / self.plan.output_rate as f64 - self.delay;
        #[allow(clippy::cast_precision_loss)]
        let seconds = offset_samples / self.plan.input_rate as f64;
        let shift = Duration::from_secs_f64(seconds.abs());
        let forward = seconds >= 0.0;
        metadata.monotonic_time = metadata.monotonic_time.and_then(|t| {
            if forward {
                t.checked_add(shift)
            } else {
                t.checked_sub(shift)
            }
        });
        metadata.wall_time = metadata.wall_time.and_then(|t| {
            if forward {
                t.checked_add(shift)
            } else {
                t.checked_sub(shift)
            }
        });
        match result {
            Ok(written) => {
                *writer.metadata_mut() = metadata;
                // `process` wrote `written` samples into the buffer, so the length fits.
                let _ = writer.set_len(written);
                Ok(written)
            }
            Err(error) => {
                let _ = writer.set_len(0);
                Err(error)
            }
        }
    }

    /// Restarts every stage and the counters (a new stream).
    pub fn reset(&mut self) {
        for runner in &mut self.runners {
            runner.reset();
        }
        self.inputs = 0;
        self.outputs = 0;
    }
}
