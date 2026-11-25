// SPDX-License-Identifier: GPL-3.0-or-later

//! Carrier recovery for QPSK (and offset QPSK before its components are re-aligned): a
//! second-order decision-directed Costas loop of order 4 (task 289).
//!
//! Each sample is rotated by the loop phase, `y = x·e^{−jφ}`. The constellation is taken on the
//! diagonals (`(±1 ± j)/√2` up to scale), where the phase error
//! `e = clip(sgn(Re y)·Im y − sgn(Im y)·Re y, −1, 1)` is zero; it is zero at the four rotations by
//! a multiple of 90°, so the 90° ambiguity is left to frame synchronization. The loop filter is
//! the proportional-integral filter of the BPSK loop ([`super::LoopGains`]), updated per sample:
//! `f ← clip(f + K_i·e, ±f_max)`, `φ ← φ + f + K_p·e`. `f` (radians per sample) is the estimate of
//! the carrier offset; `f_max` bounds the acquisition range. The input is expected at a mean
//! magnitude near 1 (after [`super::Agc`]), so the error is in the unit range.
//!
//! The loop frequency is averaged over each window ([`QpskCostasLoop::mean_frequency_hz`]).
//!
//! Lock indicator, measured over windows of `lock_window` samples:
//! `−Re(Σ y⁴) / Σ |y|⁴`: 1 when the energy lies on the diagonals (locked, high signal-to-noise
//! ratio; `y⁴` of a diagonal point is real and negative), near 0 for noise or a carrier that still
//! rotates.
//!
//! The loop is per sample (no group update): the rates of the signals it serves are a few hundred
//! thousand samples per second, where the serial recursion is not a bottleneck.

use std::f32::consts::PI;

use swr_core::Cf32;

use super::{CostasConfig, LockDetector, LoopGains, invalid};
use crate::error::DspError;

/// QPSK Costas loop (order 4).
#[derive(Clone, Debug)]
pub struct QpskCostasLoop {
    sample_rate: f64,
    gains: (f32, f32),
    max_frequency: f32,
    phase: f32,
    frequency: f32,
    lock_window: usize,
    window_count: usize,
    window_fourth: f64,
    window_power: f64,
    window_frequency: f64,
    mean_frequency: Option<f64>,
    lock: LockDetector,
}

impl QpskCostasLoop {
    /// A loop at `sample_rate` samples per second, with the configuration of the BPSK loop.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for any value outside the ranges of [`CostasConfig`].
    pub fn new(sample_rate: f64, config: &CostasConfig) -> Result<Self, DspError> {
        if !(sample_rate.is_finite() && sample_rate > 0.0) {
            return Err(invalid("qpsk_costas", "sample_rate"));
        }
        let gains = LoopGains::new(config.loop_bandwidth, config.damping)?;
        if !(config.max_offset_hz.is_finite()
            && config.max_offset_hz >= 0.0
            && config.max_offset_hz < sample_rate / 2.0)
        {
            return Err(invalid("qpsk_costas", "max_offset_hz"));
        }
        if config.lock_window < 64 {
            return Err(invalid("qpsk_costas", "lock_window"));
        }
        if !(config.lock_on > 0.0 && config.lock_on < 1.0) {
            return Err(invalid("qpsk_costas", "lock_on"));
        }
        let lock = LockDetector::new(config.lock_on, config.lock_off)?;
        #[allow(clippy::cast_possible_truncation)]
        Ok(Self {
            sample_rate,
            gains: (gains.proportional as f32, gains.integral as f32),
            max_frequency: (2.0 * std::f64::consts::PI * config.max_offset_hz / sample_rate) as f32,
            phase: 0.0,
            frequency: 0.0,
            lock_window: config.lock_window,
            window_count: 0,
            window_fourth: 0.0,
            window_power: 0.0,
            window_frequency: 0.0,
            mean_frequency: None,
            lock,
        })
    }

    #[inline]
    fn one(&mut self, x: Cf32) -> Cf32 {
        let (sin, cos) = crate::simd::sin_cos(self.phase);
        let re = x.re * cos + x.im * sin;
        let im = x.im * cos - x.re * sin;
        let error = (re.signum() * im - im.signum() * re).clamp(-1.0, 1.0);
        let (kp, ki) = self.gains;
        let before = self.frequency;
        self.frequency = (before + ki * error).clamp(-self.max_frequency, self.max_frequency);
        let mut phase = self.phase + before + kp * error;
        if phase > PI {
            phase -= 2.0 * PI;
        } else if phase < -PI {
            phase += 2.0 * PI;
        }
        self.phase = phase;
        // y² = (re² − im²) + j·2·re·im; y⁴ = (y²)².
        let (a, b) = (re * re - im * im, 2.0 * re * im);
        let power = re * re + im * im;
        self.window_fourth += f64::from(a * a - b * b);
        self.window_power += f64::from(power * power);
        self.window_frequency += f64::from(before);
        self.window_count += 1;
        if self.window_count >= self.lock_window {
            #[allow(clippy::cast_precision_loss)]
            let mean = self.window_frequency / self.window_count as f64;
            self.mean_frequency = Some(mean);
            #[allow(clippy::cast_possible_truncation)]
            let metric = if self.window_power > 0.0 {
                (-self.window_fourth / self.window_power) as f32
            } else {
                0.0
            };
            self.lock.update(metric);
            self.window_count = 0;
            self.window_fourth = 0.0;
            self.window_power = 0.0;
            self.window_frequency = 0.0;
        }
        Cf32::new(re, im)
    }

    /// Removes the carrier in place.
    pub fn process(&mut self, samples: &mut [Cf32]) {
        for s in samples {
            *s = self.one(*s);
        }
    }

    /// Removes the carrier from `input` into `output`, which must be at least as long.
    ///
    /// # Errors
    ///
    /// `DestinationTooSmall`: nothing is written and the state is unchanged.
    pub fn process_into(&mut self, input: &[Cf32], output: &mut [Cf32]) -> Result<(), DspError> {
        if output.len() < input.len() {
            return Err(DspError::DestinationTooSmall {
                needed: input.len(),
                available: output.len(),
            });
        }
        for (x, y) in input.iter().zip(output.iter_mut()) {
            *y = self.one(*x);
        }
        Ok(())
    }

    /// **Estimate:** carrier frequency offset, hertz (the loop frequency).
    #[must_use]
    pub fn frequency_hz(&self) -> f64 {
        f64::from(self.frequency) * self.sample_rate / (2.0 * std::f64::consts::PI)
    }

    /// **Estimate:** carrier frequency offset averaged over the last lock window, hertz; `None`
    /// before the first window.
    #[must_use]
    pub fn mean_frequency_hz(&self) -> Option<f64> {
        self.mean_frequency
            .map(|f| f * self.sample_rate / (2.0 * std::f64::consts::PI))
    }

    /// Loop phase, radians in `[−π, π]`.
    #[must_use]
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// Whether the lock indicator says locked.
    #[must_use]
    pub fn locked(&self) -> bool {
        self.lock.locked()
    }

    /// **Estimate:** lock indicator of the last completed window, `[−1, 1]`; `None` before it.
    #[must_use]
    pub fn lock_metric(&self) -> Option<f32> {
        self.lock.metric()
    }

    /// Back to a new loop: phase and frequency 0, unlocked.
    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.frequency = 0.0;
        self.window_count = 0;
        self.window_fourth = 0.0;
        self.window_power = 0.0;
        self.window_frequency = 0.0;
        self.mean_frequency = None;
        self.lock.reset();
    }
}

/// Delays the in-phase (real) component of a complex stream by a whole number of samples and
/// leaves the quadrature component as it is: re-aligns the components of an offset QPSK signal,
/// whose quadrature component lags by half a symbol, when the delay is half a symbol in samples
/// (task 289). The delayed values are kept across calls (the output does not depend on the block
/// split); the first `delay` outputs carry a zero in-phase component. Allocates only at
/// construction.
#[derive(Clone, Debug)]
pub struct InPhaseDelay {
    line: Vec<f32>,
    position: usize,
}

impl InPhaseDelay {
    /// A delay of `delay` samples, 1 to 64.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` outside that range.
    pub fn new(delay: usize) -> Result<Self, DspError> {
        if !(1..=64).contains(&delay) {
            return Err(invalid("in_phase_delay", "delay"));
        }
        Ok(Self {
            line: vec![0.0; delay],
            position: 0,
        })
    }

    /// Delay, samples.
    #[must_use]
    pub fn delay(&self) -> usize {
        self.line.len()
    }

    /// Delays the in-phase component in place.
    pub fn process(&mut self, samples: &mut [Cf32]) {
        let n = self.line.len();
        for s in samples {
            std::mem::swap(&mut self.line[self.position], &mut s.re);
            self.position += 1;
            if self.position == n {
                self.position = 0;
            }
        }
    }

    /// Forgets the delayed values.
    pub fn reset(&mut self) {
        self.line.fill(0.0);
        self.position = 0;
    }
}

#[cfg(test)]
mod tests {
    //! Every signal is **synthetic** (`super::super::testing`, fixed seeds).

    #![allow(
        clippy::unwrap_used,
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::float_cmp
    )]

    use super::super::testing::{BpskSpec, Rng, qpsk_signal};
    use super::*;

    const FS: f64 = 144_000.0;

    fn config() -> CostasConfig {
        CostasConfig {
            loop_bandwidth: 0.008,
            damping: std::f64::consts::FRAC_1_SQRT_2,
            max_offset_hz: 8_000.0,
            lock_window: 4096,
            lock_on: 0.3,
            lock_off: 0.2,
        }
    }

    fn signal(frequency_hz: f64, phase: f64, es_n0_db: Option<f64>, symbols: usize) -> Vec<Cf32> {
        let mut rng = Rng::new(289);
        let i = rng.bpsk_symbols(symbols);
        let q = rng.bpsk_symbols(symbols);
        let spec = BpskSpec {
            samples_per_symbol: 2.0,
            roll_off: 0.5,
            frequency: frequency_hz / FS,
            phase,
            amplitude: 0.7,
            es_n0_db,
            ..BpskSpec::default()
        };
        qpsk_signal(&spec, &i, &q, false, &mut rng)
    }

    #[test]
    fn it_acquires_the_carrier_offsets_of_a_pass_and_locks() {
        // Measured: with 0.008 rad/sample at 2 samples per symbol and Es/N0 10 dB per component,
        // ±3.3 kHz (the largest Doppler shift of a pass plus margin) is acquired within 72 000
        // samples (0.5 s at 144 kS/s); larger offsets take longer and are not guaranteed.
        for offset in [-3_300.0, -1_800.0, 0.0, 1_800.0, 3_300.0] {
            let mut x = signal(offset, 1.0, Some(10.0), 50_000);
            let mut costas = QpskCostasLoop::new(FS, &config()).unwrap();
            costas.process(&mut x);
            let estimate = costas.mean_frequency_hz().unwrap();
            assert!(
                (estimate - offset).abs() < 60.0,
                "{offset} Hz: {estimate} Hz"
            );
            assert!(costas.locked(), "{offset} Hz: {:?}", costas.lock_metric());
        }
    }

    #[test]
    fn the_locked_constellation_lies_on_the_diagonals() {
        let mut x = signal(500.0, 0.3, None, 60_000);
        let mut costas = QpskCostasLoop::new(FS, &config()).unwrap();
        costas.process(&mut x);
        // The four stable phases put the energy on the diagonals: |Re| ≈ |Im|.
        let tail = &x[x.len() - 20_000..];
        let (re, im) = tail.iter().fold((0.0f64, 0.0f64), |(a, b), y| {
            (a + f64::from(y.re.abs()), b + f64::from(y.im.abs()))
        });
        assert!((re / im - 1.0).abs() < 0.05, "{re} / {im}");
        assert!(costas.lock_metric().unwrap() > 0.5);
    }

    #[test]
    fn noise_alone_does_not_lock() {
        let mut rng = Rng::new(7);
        let mut x: Vec<Cf32> = (0..50_000)
            .map(|_| Cf32::new(rng.gaussian() as f32, rng.gaussian() as f32))
            .collect();
        let mut costas = QpskCostasLoop::new(FS, &config()).unwrap();
        costas.process(&mut x);
        assert!(!costas.locked());
        assert!(costas.lock_metric().unwrap().abs() < 0.1);
        assert!(costas.frequency_hz().abs() <= 8_000.0 + 1e-6);
    }

    #[test]
    fn the_output_does_not_depend_on_the_block_split() {
        let x = signal(1_200.0, 2.0, Some(8.0), 20_000);
        let mut whole = QpskCostasLoop::new(FS, &config()).unwrap();
        let mut a = vec![Cf32::default(); x.len()];
        whole.process_into(&x, &mut a).unwrap();
        let mut split = QpskCostasLoop::new(FS, &config()).unwrap();
        let mut b = x.clone();
        let mut at = 0;
        for size in [1, 7, 4096, 13, 9000].iter().cycle() {
            if at >= b.len() {
                break;
            }
            let end = (at + size).min(b.len());
            split.process(&mut b[at..end]);
            at = end;
        }
        assert_eq!(a, b);
        assert!(whole.process_into(&x, &mut a[..10]).is_err());
    }

    #[test]
    fn invalid_values_are_refused() {
        let bad = |c: CostasConfig| QpskCostasLoop::new(FS, &c).is_err();
        assert!(bad(CostasConfig {
            max_offset_hz: FS,
            ..config()
        }));
        assert!(bad(CostasConfig {
            lock_window: 10,
            ..config()
        }));
        assert!(bad(CostasConfig {
            loop_bandwidth: 0.0,
            ..config()
        }));
        assert!(QpskCostasLoop::new(0.0, &config()).is_err());
        assert!(InPhaseDelay::new(0).is_err());
        assert!(InPhaseDelay::new(65).is_err());
    }

    #[test]
    fn the_in_phase_delay_delays_only_the_real_part_across_calls() {
        let x: Vec<Cf32> = (0..10).map(|k| Cf32::new(k as f32, -(k as f32))).collect();
        let mut delay = InPhaseDelay::new(3).unwrap();
        assert_eq!(delay.delay(), 3);
        let mut y = x.clone();
        delay.process(&mut y[..4]);
        delay.process(&mut y[4..]);
        for (k, v) in y.iter().enumerate() {
            let expected = if k < 3 { 0.0 } else { (k - 3) as f32 };
            assert_eq!((v.re, v.im), (expected, -(k as f32)));
        }
        delay.reset();
        let mut z = x.clone();
        delay.process(&mut z);
        assert_eq!(z, y);
    }
}
