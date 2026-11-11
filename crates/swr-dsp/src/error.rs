// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the Signal Processing Engine.

use swr_core::ErrorClass;

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &["dsp.destination_too_small"];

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
}

impl DspError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::DestinationTooSmall { .. } => "dsp.destination_too_small",
        }
    }

    /// Class, the only thing the API maps to a status.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::DestinationTooSmall { .. } => ErrorClass::Internal,
        }
    }

    fn safe_message(&self) -> &'static str {
        match self {
            Self::DestinationTooSmall { .. } => "Signal processing buffers are misconfigured.",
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
        let codes = [DspError::DestinationTooSmall {
            needed: 0,
            available: 0,
        }
        .code()];
        for code in codes {
            assert!(ERROR_CODES.contains(&code));
            assert!(swr_core::is_valid_code("dsp", code));
        }
        assert_eq!(ERROR_CODES.len(), codes.len());
    }
}
