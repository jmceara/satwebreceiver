// SPDX-License-Identifier: GPL-3.0-or-later

//! The LRPT demodulator: IQ at any integer sample rate in, soft symbols out (two per channel
//! symbol: the in-phase then the quadrature component). Each step is an `swr-dsp` block; the
//! protocol values come from an [`LrptMode`], the loop values from a [`DemodConfig`]
//! (`docs/modules/swr-plugin-meteor-lrpt.md#demodulator`).
//!
//! | Step | Block |
//! |---|---|
//! | Working rate | `ResamplerChain` to `samples_per_symbol × symbol_rate` |
//! | Gain control | `Agc` |
//! | Matched filter | `root_raised_cosine` + `Fir` |
//! | Carrier recovery and Doppler tracking | `QpskCostasLoop` (order 4), on the filtered samples |
//! | Offset QPSK only | `InPhaseDelay` of half a symbol: the components are re-aligned |
//! | Symbol timing | `SymbolSync` (Mueller & Müller on complex decisions) |
//! | Soft symbols | `SoftQuantizer` over the in-phase and quadrature values in turn |
//!
//! The output does not depend on how the input is split into calls; nothing allocates after
//! construction.

use swr_core::Cf32;
use swr_dsp::demod::{
    Agc, AgcConfig, CostasConfig, InPhaseDelay, QpskCostasLoop, SoftConfig, SoftQuantizer,
    SymbolSync, SymbolSyncConfig,
};
use swr_dsp::filter::{Fir, root_raised_cosine};
use swr_dsp::resample::{ResamplerChain, ResamplerSpec, plan};

use crate::link::LinkError;
use crate::protocol::{LrptMode, Modulation};

/// Interpolator of the timing loop: 8 taps, 128 phases, designed over ±0.4 cycles per sample (the
/// design of the GOES-R HRIT demodulator, `docs/modules/swr-dsp.md#demodulation`).
const INTERPOLATOR: (usize, usize, f64) = (8, 128, 0.4);

/// Loop and filter configuration of the demodulator (no protocol value: those are in
/// [`LrptMode`]). [`DemodConfig::new`] gives the documented defaults.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DemodConfig {
    /// Input sample rate, samples per second (an integer value).
    pub input_rate: f64,
    /// Samples per symbol at the working rate, even, 2 to 8.
    pub samples_per_symbol: usize,
    /// Stop-band attenuation of the rate conversion, dB.
    pub attenuation_db: f64,
    /// Time constant of the gain control (attack and decay), seconds.
    pub agc_time_s: f64,
    /// Carrier loop bandwidth, radians per sample at the working rate.
    pub carrier_bandwidth: f64,
    /// Damping of both loops.
    pub damping: f64,
    /// Largest carrier offset tracked, hertz (the tuning error plus the Doppler shift).
    pub max_offset_hz: f64,
    /// Samples per carrier lock window.
    pub carrier_lock_window: usize,
    /// Carrier lock thresholds (on, off).
    pub carrier_lock: (f32, f32),
    /// Span of the matched filter, symbols.
    pub span_symbols: usize,
    /// Timing loop bandwidth, radians per symbol.
    pub timing_bandwidth: f64,
    /// Largest relative deviation of the symbol rate.
    pub max_deviation: f64,
    /// Symbols per timing lock window.
    pub timing_lock_window: usize,
    /// Timing lock thresholds (on, off).
    pub timing_lock: (f32, f32),
    /// Mean magnitude of the soft symbols.
    pub soft_target: f32,
    /// Time constant of the soft-symbol level, soft symbols.
    pub soft_time_constant: f64,
    /// Largest input block, samples (longer inputs are split).
    pub max_block: usize,
}

impl DemodConfig {
    /// The defaults for `input_rate`: 2 samples per symbol, 60 dB, AGC 10 ms, carrier loop
    /// 0.008 rad/sample (about 180 Hz natural frequency at 144 kS/s) with ±8 kHz range, damping
    /// √2/2, matched filter over 16 symbols, timing loop 0.002 rad/symbol and ±0.5 %, soft
    /// symbols at a mean magnitude of 44 (the scale of the GOES-R HRIT chain), blocks of 16 384
    /// samples. Lock thresholds measured on the reference recording
    /// (`docs/modules/swr-plugin-meteor-lrpt.md#demodulator`).
    #[must_use]
    pub fn new(input_rate: f64) -> Self {
        Self {
            input_rate,
            samples_per_symbol: 2,
            attenuation_db: 60.0,
            agc_time_s: 0.01,
            carrier_bandwidth: 0.008,
            damping: std::f64::consts::FRAC_1_SQRT_2,
            max_offset_hz: 8_000.0,
            carrier_lock_window: 4096,
            carrier_lock: (0.30, 0.20),
            span_symbols: 16,
            timing_bandwidth: 0.002,
            max_deviation: 0.005,
            timing_lock_window: 4096,
            timing_lock: (0.82, 0.80),
            soft_target: 44.0,
            soft_time_constant: 4096.0,
            max_block: 16_384,
        }
    }

    /// The working rate: `samples_per_symbol × symbol_rate`.
    #[must_use]
    pub fn working_rate(&self, mode: &LrptMode) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let sps = self.samples_per_symbol as f64;
        sps * mode.symbol_rate
    }
}

/// What the demodulator measures (every value an **estimate**).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DemodEstimates {
    /// Carrier loop locked.
    pub carrier_locked: bool,
    /// Carrier lock indicator of the last window.
    pub carrier_metric: Option<f32>,
    /// Carrier offset averaged over the last window, hertz (tuning error plus Doppler).
    pub carrier_offset_hz: Option<f64>,
    /// Timing loop locked.
    pub timing_locked: bool,
    /// Timing lock indicator of the last window.
    pub timing_metric: Option<f32>,
    /// Relative deviation of the symbol rate from nominal.
    pub rate_deviation: f64,
}

/// The demodulator.
#[derive(Debug)]
pub struct Demodulator {
    rate: ResamplerChain,
    agc: Agc,
    carrier: QpskCostasLoop,
    matched: Fir<f32>,
    align: Option<InPhaseDelay>,
    timing: SymbolSync,
    soft: SoftQuantizer,
    max_block: usize,
    working: Vec<Cf32>,
    filtered: Vec<Cf32>,
    symbols: Vec<Cf32>,
    components: Vec<Cf32>,
    constellation: Option<std::sync::Arc<swr_core::SymbolSnapshot>>,
}

impl Demodulator {
    /// A demodulator of `mode`.
    ///
    /// # Errors
    ///
    /// `LinkError` for a value a block refuses, a non-integer input rate, or an odd or out-of-range
    /// `samples_per_symbol`.
    pub fn new(mode: &LrptMode, config: &DemodConfig) -> Result<Self, LinkError> {
        let sps = config.samples_per_symbol;
        if !(2..=8).contains(&sps) || !sps.is_multiple_of(2) {
            return Err(LinkError::Configuration("samples_per_symbol"));
        }
        let input = config.input_rate;
        if !(input.is_finite() && input >= 1.0 && input.fract() == 0.0) {
            return Err(LinkError::Configuration("input_rate"));
        }
        if config.max_block == 0 {
            return Err(LinkError::Configuration("max_block"));
        }
        let working = config.working_rate(mode);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let rate_plan = plan(
            input as u64,
            working.round() as u64,
            &ResamplerSpec {
                attenuation_db: config.attenuation_db,
                transition_aliasing: true,
                ..ResamplerSpec::default()
            },
        )?;
        let rate = ResamplerChain::new(&rate_plan, config.max_block)?;
        let working_block = rate.outputs_for(config.max_block) + 16;
        let agc = Agc::new(
            working,
            &AgcConfig {
                attack_s: config.agc_time_s,
                decay_s: config.agc_time_s,
                ..AgcConfig::default()
            },
        )?;
        let carrier = QpskCostasLoop::new(
            working,
            &CostasConfig {
                loop_bandwidth: config.carrier_bandwidth,
                damping: config.damping,
                max_offset_hz: config.max_offset_hz,
                lock_window: config.carrier_lock_window,
                lock_on: config.carrier_lock.0,
                lock_off: config.carrier_lock.1,
            },
        )?;
        let matched = Fir::new(&root_raised_cosine(
            sps,
            mode.roll_off,
            config.span_symbols,
        )?)?;
        let align = match mode.modulation {
            Modulation::Qpsk => None,
            Modulation::Oqpsk => Some(InPhaseDelay::new(sps / 2)?),
        };
        #[allow(clippy::cast_precision_loss)]
        let timing = SymbolSync::new(
            &SymbolSyncConfig {
                samples_per_symbol: sps as f64,
                loop_bandwidth: config.timing_bandwidth,
                damping: config.damping,
                max_deviation: config.max_deviation,
                interpolator_taps: INTERPOLATOR.0,
                interpolator_phases: INTERPOLATOR.1,
                interpolator_bandwidth: INTERPOLATOR.2,
                lock_window: config.timing_lock_window,
                lock_on: config.timing_lock.0,
                lock_off: config.timing_lock.1,
            },
            working_block,
        )?;
        let soft = SoftQuantizer::new(&SoftConfig {
            target_mean_abs: config.soft_target,
            time_constant_symbols: config.soft_time_constant,
        })?;
        let symbol_block = timing.max_outputs(working_block);
        Ok(Self {
            rate,
            agc,
            carrier,
            matched,
            align,
            timing,
            soft,
            max_block: config.max_block,
            working: vec![Cf32::default(); working_block],
            filtered: vec![Cf32::default(); working_block],
            symbols: vec![Cf32::default(); symbol_block],
            components: vec![Cf32::default(); 2 * symbol_block],
            constellation: None,
        })
    }

    /// Offers the symbols after the timing loop to `snapshot` (task 413): they are copied only
    /// while a reader asked for a frame, otherwise this costs one atomic load per block.
    pub fn set_constellation(&mut self, snapshot: std::sync::Arc<swr_core::SymbolSnapshot>) {
        self.constellation = Some(snapshot);
    }

    /// Most soft symbols `input_len` more samples can produce (a bound).
    #[must_use]
    pub fn max_outputs(&self, input_len: usize) -> usize {
        let pieces = input_len.div_ceil(self.max_block).max(1);
        2 * pieces * self.symbols.len()
    }

    /// Demodulates `input` into `output`; returns the number of soft symbols written (always
    /// even: the in-phase then the quadrature value of each channel symbol).
    ///
    /// # Errors
    ///
    /// `LinkError::Dsp` when `output` is shorter than [`Demodulator::max_outputs`]; nothing is
    /// processed then.
    pub fn process(&mut self, input: &[Cf32], output: &mut [i8]) -> Result<usize, LinkError> {
        let needed = self.max_outputs(input.len());
        if output.len() < needed {
            return Err(LinkError::Dsp(swr_dsp::DspError::DestinationTooSmall {
                needed,
                available: output.len(),
            }));
        }
        let mut written = 0;
        for piece in input.chunks(self.max_block) {
            let n = self.rate.process(piece, &mut self.working)?;
            let working = &mut self.working[..n];
            self.agc.process(working);
            self.matched.process(working, &mut self.filtered[..n])?;
            let filtered = &mut self.filtered[..n];
            self.carrier.process(filtered);
            if let Some(align) = &mut self.align {
                align.process(filtered);
            }
            let count = self.timing.process(filtered, &mut self.symbols)?;
            if let Some(snapshot) = &self.constellation {
                snapshot.offer(&self.symbols[..count]);
            }
            for (s, pair) in self.symbols[..count]
                .iter()
                .zip(self.components.as_chunks_mut::<2>().0.iter_mut())
            {
                pair[0] = Cf32::new(s.re, 0.0);
                pair[1] = Cf32::new(s.im, 0.0);
            }
            let soft = 2 * count;
            self.soft.process(
                &self.components[..soft],
                &mut output[written..written + soft],
            )?;
            written += soft;
        }
        Ok(written)
    }

    /// The estimates of the loops.
    #[must_use]
    pub fn estimates(&self) -> DemodEstimates {
        DemodEstimates {
            carrier_locked: self.carrier.locked(),
            carrier_metric: self.carrier.lock_metric(),
            carrier_offset_hz: self.carrier.mean_frequency_hz(),
            timing_locked: self.timing.locked(),
            timing_metric: self.timing.lock_metric(),
            rate_deviation: self.timing.rate_deviation(),
        }
    }
}
