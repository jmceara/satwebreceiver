// SPDX-License-Identifier: GPL-3.0-or-later

//! Analysis windows of the FFT engine, with their coherent gain and equivalent noise bandwidth.
//!
//! Windows are periodic (DFT-even): `w[n]` is evaluated at `n / N` for `n` in `0..N`, so a tone at a
//! bin center leaks nothing into the other bins with the rectangular window and the Hann and
//! Blackman-Harris coefficients sum exactly to `N · a0`. Conventions: `docs/modules/swr-dsp.md#fft-engine`.

use std::f64::consts::TAU;

/// 4-term Blackman-Harris coefficients (-92 dB side lobes; F. J. Harris, "On the use of windows for
/// harmonic analysis with the discrete Fourier transform", Proc. IEEE 66(1), 1978).
const BLACKMAN_HARRIS: [f64; 4] = [0.358_75, 0.488_29, 0.141_28, 0.011_68];

/// Analysis window of the FFT engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Window {
    /// No weighting: best resolution, highest leakage (-13 dB side lobes).
    Rectangular,
    /// Hann (raised cosine): -31 dB side lobes.
    Hann,
    /// 4-term Blackman-Harris: -92 dB side lobes, widest main lobe.
    BlackmanHarris,
}

impl Window {
    /// Every window, in a stable order.
    pub const ALL: [Self; 3] = [Self::Rectangular, Self::Hann, Self::BlackmanHarris];

    /// Stable `snake_case` identifier.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rectangular => "rectangular",
            Self::Hann => "hann",
            Self::BlackmanHarris => "blackman_harris",
        }
    }

    /// The window of a stable identifier.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|w| w.as_str() == text)
    }

    /// Cosine-sum coefficients `a0, a1, a2, a3` of `w[n] = Σ (-1)^k a_k cos(2πkn/N)`.
    fn cosine_terms(self) -> [f64; 4] {
        match self {
            Self::Rectangular => [1.0, 0.0, 0.0, 0.0],
            Self::Hann => [0.5, 0.5, 0.0, 0.0],
            Self::BlackmanHarris => BLACKMAN_HARRIS,
        }
    }

    /// Coherent gain: mean of the coefficients, the amplitude a bin-centered tone keeps.
    #[must_use]
    pub fn coherent_gain(self) -> f64 {
        self.cosine_terms()[0]
    }

    /// Equivalent noise bandwidth in bins: `N · Σw² / (Σw)²`.
    #[must_use]
    pub fn enbw_bins(self) -> f64 {
        let [a0, a1, a2, a3] = self.cosine_terms();
        (a0 * a0 + (a1 * a1 + a2 * a2 + a3 * a3) / 2.0) / (a0 * a0)
    }

    /// The `size` coefficients of the periodic window.
    #[must_use]
    pub fn coefficients(self, size: usize) -> Vec<f32> {
        let terms = self.cosine_terms();
        #[allow(clippy::cast_precision_loss)] // sizes are at most 2^16
        let n = size as f64;
        (0..size)
            .map(|index| {
                #[allow(clippy::cast_precision_loss)]
                let phase = TAU * index as f64 / n;
                let value = terms[0] - terms[1] * phase.cos() + terms[2] * (2.0 * phase).cos()
                    - terms[3] * (3.0 * phase).cos();
                #[allow(clippy::cast_possible_truncation)] // coefficients are within [0, 1]
                let value = value as f32;
                value
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_round_trip() {
        for window in Window::ALL {
            assert_eq!(Window::parse(window.as_str()), Some(window));
        }
        assert_eq!(Window::parse("kaiser"), None);
    }

    #[test]
    fn coherent_gain_and_enbw_match_the_coefficients() {
        for window in Window::ALL {
            for size in [16, 256, 4096] {
                let w = window.coefficients(size);
                let sum: f64 = w.iter().map(|&x| f64::from(x)).sum();
                let sum_sq: f64 = w.iter().map(|&x| f64::from(x) * f64::from(x)).sum();
                #[allow(clippy::cast_precision_loss)]
                let n = size as f64;
                assert!(
                    (sum / n - window.coherent_gain()).abs() < 1e-6,
                    "{window:?}"
                );
                assert!(
                    (n * sum_sq / (sum * sum) - window.enbw_bins()).abs() < 1e-5,
                    "{window:?} {size}"
                );
            }
        }
    }

    #[test]
    fn documented_values() {
        assert!((Window::Rectangular.enbw_bins() - 1.0).abs() < 1e-12);
        assert!((Window::Hann.coherent_gain() - 0.5).abs() < 1e-12);
        assert!((Window::Hann.enbw_bins() - 1.5).abs() < 1e-12);
        assert!((Window::BlackmanHarris.coherent_gain() - 0.358_75).abs() < 1e-12);
        assert!((Window::BlackmanHarris.enbw_bins() - 2.004_3).abs() < 1e-4);
        let hann = Window::Hann.coefficients(8);
        assert!(hann[0].abs() < 1e-7);
        assert!((hann[4] - 1.0).abs() < 1e-7);
    }
}
