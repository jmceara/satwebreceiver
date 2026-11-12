// SPDX-License-Identifier: GPL-3.0-or-later

//! PPM correction: the error of the receiver's reference oscillator, which scales both the local
//! oscillator and the sample clock (one crystal drives both in the supported receivers).
//!
//! With `e = ppm · 10⁻⁶` the actual reference is `nominal · (1 + e)`. A tuning request `R` gives an
//! actual LO of `R · (1 + e)` and a requested rate `fs` an actual rate of `fs · (1 + e)`. A signal at
//! RF `F` then appears, read at the nominal rate, at `F / (1 + e) − R` hertz.
//!
//! Policy (documented in `docs/modules/swr-dsp.md#frequency-correction`): the frequency is corrected
//! at the device by requesting [`PpmCorrection::tuning_request`]; what the device cannot apply (it
//! tunes in whole hertz, or ignores the request) is corrected digitally with a [`super::Mixer`] of
//! shift [`PpmCorrection::digital_shift_hz`]. The sample-rate error is not corrected here: the
//! supported devices offer fixed rates, and the timing recovery of the demodulator (task 078) or the
//! resampler (task 063) absorbs it.

use crate::error::DspError;

/// Largest accepted correction, in parts per million (well above any crystal of the supported
/// receivers; a typo such as 10 000 is refused).
pub const MAX_PPM: f64 = 1000.0;

/// Reference oscillator error of a receiver.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PpmCorrection {
    ppm: f64,
}

impl PpmCorrection {
    /// A correction of `ppm` parts per million (positive: the oscillator runs fast).
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for a value that is not finite or beyond ±[`MAX_PPM`].
    pub fn new(ppm: f64) -> Result<Self, DspError> {
        if !ppm.is_finite() || ppm.abs() > MAX_PPM {
            return Err(DspError::InvalidParameter {
                block: "ppm_correction",
                parameter: "ppm",
            });
        }
        Ok(Self { ppm })
    }

    /// The correction in parts per million.
    #[must_use]
    pub fn ppm(&self) -> f64 {
        self.ppm
    }

    fn factor(self) -> f64 {
        1.0 + self.ppm * 1e-6
    }

    /// Frequency to request from the device so that its LO lands on `target_hz`.
    #[must_use]
    pub fn tuning_request(&self, target_hz: f64) -> f64 {
        target_hz / self.factor()
    }

    /// Sample rate to request so that the actual rate is `rate`, for a device with a free rate.
    #[must_use]
    pub fn sample_rate_request(&self, rate: f64) -> f64 {
        rate / self.factor()
    }

    /// Actual sample rate when `requested` is asked for.
    #[must_use]
    pub fn actual_sample_rate(&self, requested: f64) -> f64 {
        requested * self.factor()
    }

    /// Where a signal at RF `target_hz` appears, in hertz read at the nominal rate, when the device
    /// was asked for `requested_hz`.
    #[must_use]
    pub fn apparent_offset_hz(&self, target_hz: f64, requested_hz: f64) -> f64 {
        target_hz / self.factor() - requested_hz
    }

    /// Mixer shift that brings the signal at `target_hz` to 0 Hz after the device was asked for
    /// `requested_hz` (the residual of rounding, or the whole correction if the device was asked
    /// for the uncorrected frequency).
    #[must_use]
    pub fn digital_shift_hz(&self, target_hz: f64, requested_hz: f64) -> f64 {
        -self.apparent_offset_hz(target_hz, requested_hz)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tolerance: f64) -> bool {
        (a - b).abs() <= tolerance
    }

    #[test]
    fn device_and_digital_corrections_agree() {
        // GOES HRIT at 1694.1 MHz with a +1.5 ppm crystal.
        let ppm = PpmCorrection::new(1.5).unwrap();
        let target = 1_694_100_000.0;
        let request = ppm.tuning_request(target);
        // The LO lands on the target: R · (1 + e) = F.
        assert!(close(request * 1.000_001_5, target, 1e-3));
        assert!(close(target - request, 2_541.146_188, 1e-3));
        // Tuned exactly: nothing left to correct.
        assert!(close(ppm.apparent_offset_hz(target, request), 0.0, 1e-6));
        // Device tunes in whole hertz: the residual is below 1 Hz and the mixer removes it.
        let rounded = request.round();
        let residual = ppm.digital_shift_hz(target, rounded);
        assert!(residual.abs() < 1.0);
        assert!(close(
            ppm.apparent_offset_hz(target, rounded) + residual,
            0.0,
            1e-9
        ));
        // Uncorrected tuning: the whole error is digital, F·e/(1+e).
        let digital = ppm.digital_shift_hz(target, target);
        assert!(close(digital, target * 1.5e-6 / 1.000_001_5, 1e-6));
    }

    #[test]
    fn sample_rate_requests_and_actual_rates() {
        let ppm = PpmCorrection::new(-20.0).unwrap();
        let requested = ppm.sample_rate_request(2_400_000.0);
        assert!(close(ppm.actual_sample_rate(requested), 2_400_000.0, 1e-6));
        assert!(close(
            ppm.actual_sample_rate(3_000_000.0),
            2_999_940.0,
            1e-6
        ));
        assert!(close(
            PpmCorrection::new(0.0).unwrap().tuning_request(137e6),
            137e6,
            0.0
        ));
    }

    #[test]
    fn out_of_range_values_are_refused() {
        for ppm in [f64::NAN, f64::INFINITY, 1000.1, -2000.0] {
            assert!(PpmCorrection::new(ppm).is_err());
        }
        assert_eq!(PpmCorrection::new(-1000.0).unwrap().ppm(), -1000.0);
    }
}
