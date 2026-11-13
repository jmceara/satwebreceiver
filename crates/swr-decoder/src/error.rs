// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the Decoder Engine.

use swr_core::ErrorClass;

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &["decoder.invalid_parameter"];

/// Errors of the Decoder Engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum DecoderError {
    /// A parameter of a decoder block is outside its documented range.
    #[error("parameter {parameter} of {block} is out of range")]
    InvalidParameter {
        /// Block (`frame_sync`, `convolutional_code`, …).
        block: &'static str,
        /// Name of the parameter.
        parameter: &'static str,
    },
}

impl DecoderError {
    pub(crate) fn invalid(block: &'static str, parameter: &'static str) -> Self {
        Self::InvalidParameter { block, parameter }
    }

    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidParameter { .. } => "decoder.invalid_parameter",
        }
    }

    /// Class.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::InvalidParameter { .. } => ErrorClass::InvalidInput,
        }
    }
}

impl From<DecoderError> for swr_core::Error {
    fn from(error: DecoderError) -> Self {
        swr_core::Error::new(
            "decoder",
            error.code(),
            error.class(),
            "A decoder parameter is out of range.",
        )
        .with_source(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_keeps_code_and_class() {
        let core: swr_core::Error = DecoderError::invalid("frame_sync", "frame_symbols").into();
        assert_eq!(core.code(), "decoder.invalid_parameter");
        assert_eq!(core.class(), ErrorClass::InvalidInput);
        assert_eq!(core.module(), "decoder");
        for code in ERROR_CODES {
            assert!(swr_core::is_valid_code("decoder", code));
        }
    }
}
