// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the Signal Processing Engine.

use swr_core::ErrorClass;

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &[
    "dsp.destination_too_small",
    "dsp.fft_size_not_allowed",
    "dsp.fft_rate_not_allowed",
    "dsp.fft_parameter_invalid",
    "dsp.invalid_parameter",
    "dsp.recording_busy",
    "dsp.recording_limit",
    "dsp.recording_not_found",
    "dsp.recording_low_space",
    "dsp.recording_invalid_limit",
    "dsp.recording_io",
    "dsp.recording_stop_timeout",
    "dsp.spectrum_limit",
    "dsp.spectrum_unavailable",
];

/// Errors of the Signal Processing Engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DspError {
    /// The output buffer cannot hold the converted samples. A sizing mistake of the caller: pools
    /// feeding a conversion have the same block length.
    #[error("destination holds {available} samples, {needed} are needed")]
    DestinationTooSmall {
        /// Samples to write.
        needed: usize,
        /// Capacity of the destination.
        available: usize,
    },
    /// The FFT size is not a power of two within the allowed range (the upper bound is the
    /// performance profile's `fftMaxSize`).
    #[error("FFT size {size} is not a power of two in [{min}, {max}]")]
    FftSizeNotAllowed {
        /// Requested size.
        size: usize,
        /// Smallest size.
        min: usize,
        /// Largest size of the profile.
        max: usize,
    },
    /// The spectrum rate is 0 or above the performance profile's `fftMaxFramesPerSecond`.
    #[error("{frames_per_second} spectra per second is outside [1, {max}]")]
    FftRateNotAllowed {
        /// Requested rate.
        frames_per_second: u32,
        /// Highest rate of the profile.
        max: u32,
    },
    /// Another FFT parameter is outside its range (`overlap`, `sample_rate`).
    #[error("FFT parameter {parameter} is out of range")]
    FftParameterInvalid {
        /// Name of the parameter.
        parameter: &'static str,
    },
    /// A parameter of a DSP block is outside its range (not finite, or beyond its documented
    /// limit).
    #[error("parameter {parameter} of {block} is out of range")]
    InvalidParameter {
        /// Block (`mixer`, `ppm_correction`, …).
        block: &'static str,
        /// Name of the parameter.
        parameter: &'static str,
    },
}

impl DspError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::DestinationTooSmall { .. } => "dsp.destination_too_small",
            Self::FftSizeNotAllowed { .. } => "dsp.fft_size_not_allowed",
            Self::FftRateNotAllowed { .. } => "dsp.fft_rate_not_allowed",
            Self::FftParameterInvalid { .. } => "dsp.fft_parameter_invalid",
            Self::InvalidParameter { .. } => "dsp.invalid_parameter",
        }
    }

    /// Class, the only thing the API maps to a status.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::DestinationTooSmall { .. } => ErrorClass::Internal,
            Self::FftSizeNotAllowed { .. } | Self::FftRateNotAllowed { .. } => {
                ErrorClass::ResourceLimitExceeded
            }
            Self::FftParameterInvalid { .. } | Self::InvalidParameter { .. } => {
                ErrorClass::InvalidInput
            }
        }
    }

    fn safe_message(&self) -> &'static str {
        match self {
            Self::DestinationTooSmall { .. } => "Signal processing buffers are misconfigured.",
            Self::FftSizeNotAllowed { .. } => {
                "The FFT size is not allowed on this platform profile."
            }
            Self::FftRateNotAllowed { .. } => {
                "The spectrum rate is not allowed on this platform profile."
            }
            Self::FftParameterInvalid { .. } => "An FFT parameter is out of range.",
            Self::InvalidParameter { .. } => "A signal processing parameter is out of range.",
        }
    }
}

impl From<DspError> for swr_core::Error {
    fn from(error: DspError) -> Self {
        swr_core::Error::new("dsp", error.code(), error.class(), error.safe_message())
            .with_source(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_preserves_code_class_and_cause() {
        let error = DspError::DestinationTooSmall {
            needed: 4,
            available: 2,
        };
        let core: swr_core::Error = error.into();
        assert_eq!(core.code(), "dsp.destination_too_small");
        assert_eq!(core.class(), ErrorClass::Internal);
        assert_eq!(core.module(), "dsp");
        assert_eq!(core.causes(), ["destination holds 2 samples, 4 are needed"]);
    }

    #[test]
    fn every_variant_code_is_listed_and_valid() {
        let codes = [
            DspError::DestinationTooSmall {
                needed: 0,
                available: 0,
            }
            .code(),
            DspError::FftSizeNotAllowed {
                size: 0,
                min: 0,
                max: 0,
            }
            .code(),
            DspError::FftRateNotAllowed {
                frames_per_second: 0,
                max: 0,
            }
            .code(),
            DspError::FftParameterInvalid { parameter: "x" }.code(),
            DspError::InvalidParameter {
                block: "x",
                parameter: "y",
            }
            .code(),
        ];
        // The recording errors (task 064) have codes of their own.
        let recording = [
            crate::recording::RecordingError::AlreadyRecording.code(),
            crate::recording::RecordingError::TooMany { limit: 1 }.code(),
            crate::recording::RecordingError::NotFound.code(),
            crate::recording::RecordingError::LowSpace.code(),
            crate::recording::RecordingError::StopTimedOut.code(),
            crate::recording::RecordingError::InvalidLimit { parameter: "x" }.code(),
            crate::recording::RecordingError::Io {
                detail: String::new(),
            }
            .code(),
        ];
        // So have the spectrum errors (task 048); its configuration errors are the FFT's.
        let spectrum = [
            crate::spectrum::SpectrumError::TooMany { limit: 1 }.code(),
            crate::spectrum::SpectrumError::Unavailable {
                detail: String::new(),
            }
            .code(),
        ];
        for code in codes.iter().chain(&recording).chain(&spectrum) {
            assert!(ERROR_CODES.contains(code));
            assert!(swr_core::is_valid_code("dsp", code));
        }
        assert_eq!(
            ERROR_CODES.len(),
            codes.len() + recording.len() + spectrum.len()
        );
    }
}
