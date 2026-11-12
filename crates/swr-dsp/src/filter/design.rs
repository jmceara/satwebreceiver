// SPDX-License-Identifier: GPL-3.0-or-later

//! Filter design: Kaiser-windowed sinc low-pass and complex band-pass, and root-raised cosine.
//!
//! Designs are deterministic (pure functions of their parameters, computed in double precision and
//! rounded once to `f32`) and linear phase (odd length, symmetric; group delay `(len − 1) / 2`).
//! Normalization: low-pass and band-pass have unit gain at the center of their passband; RRC has
//! unit energy, so two cascaded RRC filters have a peak of 1. Conventions:
//! `docs/modules/swr-dsp.md#filtering`.

use std::f64::consts::{PI, TAU};

use swr_core::Cf32;

use crate::error::DspError;

/// Longest filter the design functions produce.
pub const MAX_TAPS: usize = 4095;

/// Margin added to the requested attenuation when sizing and shaping a Kaiser design: Kaiser's
/// formulas are approximate (the passband ripple of a 40 dB design measured 14 % above the target),
/// so designing for `A + 2` dB makes both bands meet the specification.
pub const DESIGN_MARGIN_DB: f64 = 2.0;

fn invalid(parameter: &'static str) -> DspError {
    DspError::InvalidParameter {
        block: "filter_design",
        parameter,
    }
}

/// Zeroth-order modified Bessel function of the first kind (power series, converges for all x).
fn bessel_i0(x: f64) -> f64 {
    let half = x / 2.0;
    let mut term = 1.0;
    let mut sum = 1.0;
    for k in 1..200 {
        let factor = half / f64::from(k);
        term *= factor * factor;
        sum += term;
        if term < sum * 1e-17 {
            break;
        }
    }
    sum
}

/// Kaiser `β` for a stopband attenuation in dB (Kaiser's empirical formula).
#[must_use]
pub fn kaiser_beta(attenuation_db: f64) -> f64 {
    if attenuation_db > 50.0 {
        0.1102 * (attenuation_db - 8.7)
    } else if attenuation_db >= 21.0 {
        0.5842 * (attenuation_db - 21.0).powf(0.4) + 0.078_86 * (attenuation_db - 21.0)
    } else {
        0.0
    }
}

/// Odd number of taps for an attenuation and a transition width given as a fraction of the
/// sample rate (Kaiser's estimate `(A − 7.95) / (14.36 · Δf) + 1`, rounded up to odd).
#[must_use]
pub fn kaiser_taps(attenuation_db: f64, transition: f64) -> usize {
    let estimate = ((attenuation_db - 7.95) / (14.36 * transition)).ceil() + 1.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // validated by callers
    let taps = estimate.max(3.0) as usize;
    taps | 1
}

/// Kaiser window of `len` points.
#[must_use]
pub fn kaiser_window(len: usize, beta: f64) -> Vec<f64> {
    if len == 1 {
        return vec![1.0];
    }
    #[allow(clippy::cast_precision_loss)]
    let m = (len - 1) as f64;
    let denominator = bessel_i0(beta);
    (0..len)
        .map(|n| {
            #[allow(clippy::cast_precision_loss)]
            let r = 2.0 * n as f64 / m - 1.0;
            bessel_i0(beta * (1.0 - r * r).max(0.0).sqrt()) / denominator
        })
        .collect()
}

/// Specification of a low-pass filter. The response is flat up to `passband_hz`, then falls to
/// `−attenuation_db` at `passband_hz + transition_hz`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LowpassSpec {
    /// Sample rate.
    pub sample_rate: f64,
    /// Edge of the passband.
    pub passband_hz: f64,
    /// Width of the transition band.
    pub transition_hz: f64,
    /// Stopband attenuation, in dB (21 to 150).
    pub attenuation_db: f64,
}

/// Longest prototype of a polyphase filter bank (resamplers): its branches are each at most
/// [`MAX_TAPS`] long.
pub(crate) const MAX_PROTOTYPE_TAPS: usize = 65_535;

impl LowpassSpec {
    fn validate(&self, max_taps: usize) -> Result<usize, DspError> {
        if !(self.sample_rate.is_finite() && self.sample_rate > 0.0) {
            return Err(invalid("sample_rate"));
        }
        if !(self.attenuation_db.is_finite() && (21.0..=150.0).contains(&self.attenuation_db)) {
            return Err(invalid("attenuation_db"));
        }
        if !(self.transition_hz.is_finite() && self.transition_hz > 0.0) {
            return Err(invalid("transition_hz"));
        }
        if !(self.passband_hz.is_finite()
            && self.passband_hz >= 0.0
            && self.passband_hz + self.transition_hz <= self.sample_rate / 2.0)
        {
            return Err(invalid("passband_hz"));
        }
        let taps = kaiser_taps(
            self.attenuation_db + DESIGN_MARGIN_DB,
            self.transition_hz / self.sample_rate,
        );
        if taps > max_taps {
            return Err(invalid("transition_hz"));
        }
        Ok(taps)
    }
}

/// Real low-pass prototype in double precision, unit DC gain, at most `max_taps` taps.
pub(crate) fn lowpass_prototype(spec: &LowpassSpec, max_taps: usize) -> Result<Vec<f64>, DspError> {
    let len = spec.validate(max_taps)?;
    let cutoff = (spec.passband_hz + spec.transition_hz / 2.0) / spec.sample_rate; // cycles/sample
    let window = kaiser_window(len, kaiser_beta(spec.attenuation_db + DESIGN_MARGIN_DB));
    #[allow(clippy::cast_precision_loss)]
    let center = (len - 1) as f64 / 2.0;
    let mut taps: Vec<f64> = window
        .iter()
        .enumerate()
        .map(|(n, w)| {
            #[allow(clippy::cast_precision_loss)]
            let t = n as f64 - center;
            let sinc = if t == 0.0 {
                2.0 * cutoff
            } else {
                (TAU * cutoff * t).sin() / (PI * t)
            };
            sinc * w
        })
        .collect();
    let sum: f64 = taps.iter().sum();
    for tap in &mut taps {
        *tap /= sum;
    }
    Ok(taps)
}

/// Real low-pass filter (applied to complex samples with [`super::Fir`]).
///
/// # Errors
///
/// `InvalidParameter` for a spec outside its ranges, or one that needs more than [`MAX_TAPS`].
pub fn lowpass(spec: &LowpassSpec) -> Result<Vec<f32>, DspError> {
    #[allow(clippy::cast_possible_truncation)]
    Ok(lowpass_prototype(spec, MAX_TAPS)?
        .into_iter()
        .map(|t| t as f32)
        .collect())
}

/// Complex band-pass filter centered on `center_hz` (negative allowed): the low-pass prototype of
/// `spec` moved to the center, so its passband is `center ± passband_hz` with unit gain at the
/// center.
///
/// # Errors
///
/// As [`lowpass`]; `InvalidParameter` for a center beyond the Nyquist frequency.
pub fn bandpass(spec: &LowpassSpec, center_hz: f64) -> Result<Vec<Cf32>, DspError> {
    if !(center_hz.is_finite() && center_hz.abs() <= spec.sample_rate / 2.0) {
        return Err(invalid("center_hz"));
    }
    let prototype = lowpass_prototype(spec, MAX_TAPS)?;
    #[allow(clippy::cast_precision_loss)]
    let middle = (prototype.len() - 1) as f64 / 2.0;
    Ok(prototype
        .iter()
        .enumerate()
        .map(|(n, &h)| {
            #[allow(clippy::cast_precision_loss)]
            let angle = TAU * center_hz / spec.sample_rate * (n as f64 - middle);
            #[allow(clippy::cast_possible_truncation)]
            Cf32::new((h * angle.cos()) as f32, (h * angle.sin()) as f32)
        })
        .collect())
}

/// Root-raised-cosine filter of `samples_per_symbol` (at least 2), roll-off in `(0, 1]` and a span
/// of `span_symbols` symbols (taps = `span · sps + 1`, odd). Unit energy.
///
/// # Errors
///
/// `InvalidParameter` for values outside those ranges or more than [`MAX_TAPS`] taps.
pub fn root_raised_cosine(
    samples_per_symbol: usize,
    roll_off: f64,
    span_symbols: usize,
) -> Result<Vec<f32>, DspError> {
    if samples_per_symbol < 2 {
        return Err(invalid("samples_per_symbol"));
    }
    if !(roll_off.is_finite() && roll_off > 0.0 && roll_off <= 1.0) {
        return Err(invalid("roll_off"));
    }
    let len = span_symbols
        .checked_mul(samples_per_symbol)
        .map(|n| n | 1)
        .filter(|&n| span_symbols >= 2 && n <= MAX_TAPS)
        .ok_or_else(|| invalid("span_symbols"))?;
    #[allow(clippy::cast_precision_loss)]
    let sps = samples_per_symbol as f64;
    #[allow(clippy::cast_precision_loss)]
    let center = (len - 1) as f64 / 2.0;
    let b = roll_off;
    let mut taps: Vec<f64> = (0..len)
        .map(|n| {
            #[allow(clippy::cast_precision_loss)]
            let t = (n as f64 - center) / sps; // in symbols
            if t.abs() < 1e-12 {
                1.0 - b + 4.0 * b / PI
            } else if (t.abs() - 1.0 / (4.0 * b)).abs() < 1e-9 {
                b / 2f64.sqrt()
                    * ((1.0 + 2.0 / PI) * (PI / (4.0 * b)).sin()
                        + (1.0 - 2.0 / PI) * (PI / (4.0 * b)).cos())
            } else {
                ((PI * t * (1.0 - b)).sin() + 4.0 * b * t * (PI * t * (1.0 + b)).cos())
                    / (PI * t * (1.0 - (4.0 * b * t).powi(2)))
            }
        })
        .collect();
    let energy = taps.iter().map(|h| h * h).sum::<f64>().sqrt();
    for tap in &mut taps {
        *tap /= energy;
    }
    #[allow(clippy::cast_possible_truncation)]
    Ok(taps.into_iter().map(|t| t as f32).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Magnitude response in dB of real taps at `f` cycles per sample (double-precision DTFT).
    pub(crate) fn response_db(taps: &[f32], f: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (n, &h) in taps.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let angle = -TAU * f * n as f64;
            re += f64::from(h) * angle.cos();
            im += f64::from(h) * angle.sin();
        }
        20.0 * (re * re + im * im).sqrt().log10()
    }

    fn complex_response_db(taps: &[Cf32], f: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (n, h) in taps.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let angle = -TAU * f * n as f64;
            let (c, s) = (angle.cos(), angle.sin());
            re += f64::from(h.re) * c - f64::from(h.im) * s;
            im += f64::from(h.re) * s + f64::from(h.im) * c;
        }
        20.0 * (re * re + im * im).sqrt().log10()
    }

    #[test]
    fn bessel_and_beta_match_reference_values() {
        assert!((bessel_i0(0.0) - 1.0).abs() < 1e-15);
        assert!((bessel_i0(1.0) - 1.266_065_877_752_008_4).abs() < 1e-12);
        assert!((bessel_i0(5.0) - 27.239_871_823_604_45).abs() < 1e-9);
        assert!((kaiser_beta(60.0) - 5.653_26).abs() < 1e-5);
        assert!((kaiser_beta(30.0) - 2.116_68).abs() < 1e-4);
        assert!(kaiser_beta(20.0).abs() < f64::EPSILON);
        assert_eq!(kaiser_taps(60.0, 0.05) % 2, 1);
    }

    #[test]
    fn low_pass_designs_meet_their_specification() {
        for (passband, transition, attenuation) in [
            (100_000.0, 50_000.0, 60.0),
            (300_000.0, 100_000.0, 40.0),
            (20_000.0, 10_000.0, 80.0),
            (600_000.0, 200_000.0, 50.0),
        ] {
            let fs = 2_000_000.0;
            let spec = LowpassSpec {
                sample_rate: fs,
                passband_hz: passband,
                transition_hz: transition,
                attenuation_db: attenuation,
            };
            let taps = lowpass(&spec).unwrap();
            assert_eq!(taps.len() % 2, 1);
            // Symmetric (linear phase) and unit DC gain.
            for (a, b) in taps.iter().zip(taps.iter().rev()) {
                assert!((a - b).abs() <= f32::EPSILON);
            }
            assert!(response_db(&taps, 0.0).abs() < 1e-5);
            let ripple_db = 20.0 * (1.0 + 10f64.powf(-attenuation / 20.0)).log10();
            for k in 0..=200 {
                let f = passband * f64::from(k) / 200.0 / fs;
                let r = response_db(&taps, f);
                assert!(r.abs() <= ripple_db + 0.01, "{spec:?}: {r} dB at {f}");
            }
            for k in 0..=400 {
                let f = (passband
                    + transition
                    + (fs / 2.0 - passband - transition) * f64::from(k) / 400.0)
                    / fs;
                let r = response_db(&taps, f);
                assert!(r <= -attenuation + 0.5, "{spec:?}: {r} dB at {f}");
            }
        }
    }

    #[test]
    fn a_complex_band_pass_passes_its_band_only() {
        let fs = 1_000_000.0;
        let spec = LowpassSpec {
            sample_rate: fs,
            passband_hz: 20_000.0,
            transition_hz: 20_000.0,
            attenuation_db: 60.0,
        };
        let taps = bandpass(&spec, -200_000.0).unwrap();
        assert!(complex_response_db(&taps, -0.2).abs() < 1e-4);
        assert!(complex_response_db(&taps, -0.215).abs() < 0.01);
        assert!(complex_response_db(&taps, 0.2) < -59.5);
        assert!(complex_response_db(&taps, -0.15) < -59.5);
        assert!(complex_response_db(&taps, 0.0) < -59.5);
        assert!(bandpass(&spec, 600_000.0).is_err());
    }

    #[test]
    fn rrc_has_unit_energy_and_cascades_without_intersymbol_interference() {
        for (sps, roll_off, span) in [(4, 0.3, 16), (8, 0.35, 12), (2, 0.5, 20), (4, 0.25, 20)] {
            let h = root_raised_cosine(sps, roll_off, span).unwrap();
            assert_eq!(h.len(), (span * sps) | 1);
            let energy: f64 = h.iter().map(|&x| f64::from(x) * f64::from(x)).sum();
            assert!((energy - 1.0).abs() < 1e-6);
            // Raised cosine = RRC * RRC; samples at whole symbols away from the center vanish.
            let n = h.len();
            let mut cascade = vec![0.0f64; 2 * n - 1];
            for (i, &a) in h.iter().enumerate() {
                for (j, &b) in h.iter().enumerate() {
                    cascade[i + j] += f64::from(a) * f64::from(b);
                }
            }
            let middle = n - 1;
            assert!(
                (cascade[middle] - 1.0).abs() < 1e-3,
                "peak {}",
                cascade[middle]
            );
            for k in 1..span {
                for index in [middle - k * sps, middle + k * sps] {
                    assert!(
                        cascade[index].abs() < 5e-3,
                        "sps {sps} β {roll_off}: ISI {} at {k} symbols",
                        cascade[index]
                    );
                }
            }
        }
    }

    #[test]
    fn rrc_handles_the_singular_points() {
        // β = 0.25 and sps 4: t = ±1/(4β) = ±1 symbol falls on a tap.
        let h = root_raised_cosine(4, 0.25, 8).unwrap();
        assert!(h.iter().all(|x| x.is_finite()));
        let peak = h.iter().copied().fold(f32::MIN, f32::max);
        assert!((peak - h[h.len() / 2]).abs() < f32::EPSILON);
    }

    #[test]
    fn invalid_specifications_are_refused() {
        let ok = LowpassSpec {
            sample_rate: 1e6,
            passband_hz: 1e5,
            transition_hz: 1e5,
            attenuation_db: 60.0,
        };
        assert!(lowpass(&ok).is_ok());
        for spec in [
            LowpassSpec {
                sample_rate: 0.0,
                ..ok
            },
            LowpassSpec {
                passband_hz: 450_000.0,
                ..ok
            },
            LowpassSpec {
                transition_hz: 0.0,
                ..ok
            },
            LowpassSpec {
                transition_hz: 10.0,
                ..ok
            }, // too many taps
            LowpassSpec {
                attenuation_db: 10.0,
                ..ok
            },
            LowpassSpec {
                attenuation_db: f64::NAN,
                ..ok
            },
        ] {
            assert!(lowpass(&spec).is_err(), "{spec:?}");
        }
        assert!(root_raised_cosine(1, 0.3, 10).is_err());
        assert!(root_raised_cosine(4, 0.0, 10).is_err());
        assert!(root_raised_cosine(4, 1.5, 10).is_err());
        assert!(root_raised_cosine(4, 0.3, 1).is_err());
        assert!(root_raised_cosine(64, 0.3, 100).is_err());
    }
}
