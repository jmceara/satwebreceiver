// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the SDR-HAL: registry errors (task 035) and device error kinds (task 036).
//!
//! Operator messages are fixed English text; settings, accepted values and library context go to
//! the detail of `swr_core::Error`, which only the log reads.

use std::fmt;

use swr_core::{ErrorClass, SampleFormat};

use crate::contract::{
    Decibels, GainScale, Hertz, Operation, SamplesPerSecond, SettingKind, StreamError, ValueSet,
};

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &[
    "sdr.unknown_driver",
    "sdr.driver_not_compiled",
    "sdr.driver_not_implemented",
    "sdr.device_not_found",
    "sdr.device_busy",
    "sdr.permission_denied",
    "sdr.device_disconnected",
    "sdr.unsupported",
    "sdr.out_of_range",
    "sdr.invalid_state",
    "sdr.timeout",
    "sdr.driver_unavailable",
    "sdr.library_error",
];

/// The values a setting accepts, carried by [`SdrHalError::OutOfRange`].
#[derive(Debug, Clone, PartialEq)]
pub enum AcceptedValues {
    /// Frequencies or bandwidths.
    Hertz(ValueSet<Hertz>),
    /// Sample rates.
    SamplesPerSecond(ValueSet<SamplesPerSecond>),
    /// Gains in decibels (overall gain).
    Decibels(ValueSet<Decibels>),
    /// Levels of a gain stage.
    GainStage(GainScale),
    /// Indexes of a gain preset, from 0.
    Index {
        /// Highest index.
        max: u32,
    },
    /// Stable identifiers (AGC modes, stage or preset names, setting keys).
    Names(Vec<String>),
    /// Sample formats.
    Formats(Vec<SampleFormat>),
    /// Values of a device-specific setting.
    Setting(SettingKind),
}

/// Errors of the SDR-HAL.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum SdrHalError {
    /// No known driver has the requested identifier.
    UnknownDriver,
    /// The driver is known but its build feature was not enabled for this binary.
    DriverNotCompiled,
    /// The driver is compiled in but does not provide an entry point yet.
    DriverNotImplemented,
    /// No unit matches the descriptor (unplugged since Discovery, or never present).
    DeviceNotFound,
    /// The unit is open elsewhere (another process or another handle).
    DeviceBusy,
    /// The operating system refuses access to the unit (device permissions).
    PermissionDenied,
    /// The unit was lost during an operation; the handle must be dropped and the unit reopened.
    Disconnected,
    /// The unit does not have the feature.
    Unsupported {
        /// Operation that needed the feature.
        operation: Operation,
        /// Stable name of the feature (`bias_tee`, `agc`, `bandwidth`, a setting key).
        feature: &'static str,
    },
    /// A value outside what the unit accepts; nothing was changed.
    OutOfRange {
        /// Operation that received the value.
        operation: Operation,
        /// Stable name of the setting (`frequency`, `sample_rate`, a stage name, a setting key).
        setting: String,
        /// The values the setting accepts.
        accepted: AcceptedValues,
    },
    /// The operation is not valid in the current state (closed, not configured, already
    /// streaming, a change not allowed while streaming).
    InvalidState {
        /// Operation refused.
        operation: Operation,
        /// Fixed English reason.
        reason: &'static str,
    },
    /// The operation did not finish in time.
    Timeout {
        /// Operation that timed out.
        operation: Operation,
    },
    /// The driver's library cannot operate (initialization failed, a required module missing).
    DriverUnavailable,
    /// The library reported an error, mapped by the driver.
    LibraryError {
        /// Operation that failed.
        operation: Operation,
        /// Stable `snake_case` code chosen by the driver for the library error.
        code: &'static str,
        /// Context for the log: library call, return value, bounded library text.
        context: String,
    },
}

impl SdrHalError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownDriver => "sdr.unknown_driver",
            Self::DriverNotCompiled => "sdr.driver_not_compiled",
            Self::DriverNotImplemented => "sdr.driver_not_implemented",
            Self::DeviceNotFound => "sdr.device_not_found",
            Self::DeviceBusy => "sdr.device_busy",
            Self::PermissionDenied => "sdr.permission_denied",
            Self::Disconnected => "sdr.device_disconnected",
            Self::Unsupported { .. } => "sdr.unsupported",
            Self::OutOfRange { .. } => "sdr.out_of_range",
            Self::InvalidState { .. } => "sdr.invalid_state",
            Self::Timeout { .. } => "sdr.timeout",
            Self::DriverUnavailable => "sdr.driver_unavailable",
            Self::LibraryError { .. } => "sdr.library_error",
        }
    }

    /// Class, the only thing the API maps to a status.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::UnknownDriver | Self::DeviceNotFound => ErrorClass::NotFound,
            Self::DriverNotCompiled | Self::Unsupported { .. } => ErrorClass::Unsupported,
            Self::DriverNotImplemented => ErrorClass::NotImplemented,
            Self::DeviceBusy | Self::InvalidState { .. } => ErrorClass::Conflict,
            Self::PermissionDenied => ErrorClass::NotPermitted,
            Self::Disconnected | Self::Timeout { .. } | Self::DriverUnavailable => {
                ErrorClass::TemporarilyUnavailable
            }
            Self::OutOfRange { .. } => ErrorClass::InvalidInput,
            Self::LibraryError { .. } => ErrorClass::Internal,
        }
    }

    fn safe_message(&self) -> &'static str {
        match self {
            Self::UnknownDriver => "The SDR driver does not exist.",
            Self::DriverNotCompiled => "This build does not include the SDR driver.",
            Self::DriverNotImplemented => "The SDR driver is not implemented in this version.",
            Self::DeviceNotFound => "The SDR device was not found.",
            Self::DeviceBusy => "The SDR device is in use.",
            Self::PermissionDenied => "Access to the SDR device is not permitted.",
            Self::Disconnected => "The SDR device was disconnected.",
            Self::Unsupported { .. } => "The SDR device does not support this feature.",
            Self::OutOfRange { .. } => "The value is outside what the SDR device accepts.",
            Self::InvalidState { .. } => "The SDR device cannot do this in its current state.",
            Self::Timeout { .. } => "The SDR device did not respond in time.",
            Self::DriverUnavailable => "The SDR driver cannot operate.",
            Self::LibraryError { .. } => "The SDR library reported an error.",
        }
    }

    /// Detail for the log; `None` for the kinds that carry nothing.
    fn detail(&self) -> Option<String> {
        match self {
            Self::Unsupported { operation, feature } => {
                Some(format!("operation {operation}, feature {feature}"))
            }
            Self::OutOfRange {
                operation,
                setting,
                accepted,
            } => Some(format!(
                "operation {operation}, setting {setting}, accepted {accepted:?}"
            )),
            Self::InvalidState { operation, reason } => {
                Some(format!("operation {operation}: {reason}"))
            }
            Self::Timeout { operation } => Some(format!("operation {operation}")),
            Self::LibraryError {
                operation,
                code,
                context,
            } => Some(format!(
                "operation {operation}, library error {code}: {context}"
            )),
            _ => None,
        }
    }
}

impl fmt::Display for SdrHalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.safe_message())
    }
}

impl std::error::Error for SdrHalError {}

impl From<SdrHalError> for swr_core::Error {
    fn from(error: SdrHalError) -> Self {
        let mut core =
            swr_core::Error::new("sdr", error.code(), error.class(), error.safe_message());
        if let Some(detail) = error.detail() {
            core = core.with_detail(detail);
        }
        core.with_source(error)
    }
}

impl From<StreamError> for SdrHalError {
    fn from(error: StreamError) -> Self {
        let operation = Operation::ReadSamples;
        match error {
            StreamError::Timeout => Self::Timeout { operation },
            StreamError::Stopped => Self::InvalidState {
                operation,
                reason: "the stream is stopped",
            },
            StreamError::Disconnected => Self::Disconnected,
            StreamError::FormatMismatch { .. } => Self::InvalidState {
                operation,
                reason: "the buffer is not in the format of the stream",
            },
            StreamError::EmptyBuffer => Self::InvalidState {
                operation,
                reason: "the buffer has no room for a sample",
            },
            StreamError::Fault => Self::LibraryError {
                operation,
                code: "stream_fault",
                context: String::from("the driver failed while streaming"),
            },
            StreamError::EndOfStream => Self::InvalidState {
                operation,
                reason: "the source has no more samples",
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<SdrHalError> {
        let operation = Operation::SetFrequency;
        vec![
            SdrHalError::UnknownDriver,
            SdrHalError::DriverNotCompiled,
            SdrHalError::DriverNotImplemented,
            SdrHalError::DeviceNotFound,
            SdrHalError::DeviceBusy,
            SdrHalError::PermissionDenied,
            SdrHalError::Disconnected,
            SdrHalError::Unsupported {
                operation: Operation::SetBiasTee,
                feature: "bias_tee",
            },
            SdrHalError::OutOfRange {
                operation,
                setting: "frequency".into(),
                accepted: AcceptedValues::Hertz(ValueSet::List(vec![Hertz(1)])),
            },
            SdrHalError::InvalidState {
                operation,
                reason: "the device is closed",
            },
            SdrHalError::Timeout { operation },
            SdrHalError::DriverUnavailable,
            SdrHalError::LibraryError {
                operation,
                code: "usb_io",
                context: "rtlsdr_set_center_freq returned -1".into(),
            },
        ]
    }

    #[test]
    fn conversion_preserves_code_class_and_message() {
        let core: swr_core::Error = SdrHalError::DriverNotCompiled.into();
        assert_eq!(core.code(), "sdr.driver_not_compiled");
        assert_eq!(core.class(), ErrorClass::Unsupported);
        assert_eq!(core.module(), "sdr");
        assert_eq!(
            core.message(),
            "This build does not include the SDR driver."
        );
        assert_eq!(core.detail(), None);
    }

    #[test]
    fn every_variant_code_is_listed_and_valid() {
        let codes: Vec<_> = all().iter().map(SdrHalError::code).collect();
        assert_eq!(codes, ERROR_CODES);
        for code in ERROR_CODES {
            assert!(swr_core::is_valid_code("sdr", code), "{code}");
        }
    }

    #[test]
    fn device_kinds_have_their_classes() {
        let classes: Vec<_> = all().iter().map(SdrHalError::class).collect();
        assert_eq!(
            classes,
            [
                ErrorClass::NotFound,
                ErrorClass::Unsupported,
                ErrorClass::NotImplemented,
                ErrorClass::NotFound,
                ErrorClass::Conflict,
                ErrorClass::NotPermitted,
                ErrorClass::TemporarilyUnavailable,
                ErrorClass::Unsupported,
                ErrorClass::InvalidInput,
                ErrorClass::Conflict,
                ErrorClass::TemporarilyUnavailable,
                ErrorClass::TemporarilyUnavailable,
                ErrorClass::Internal,
            ]
        );
    }

    #[test]
    fn context_goes_to_the_detail_never_to_the_message() {
        let error = SdrHalError::LibraryError {
            operation: Operation::SetFrequency,
            code: "usb_io",
            context: "rtlsdr_set_center_freq returned -1".into(),
        };
        let core: swr_core::Error = error.into();
        assert_eq!(core.message(), "The SDR library reported an error.");
        let detail = core.detail().unwrap_or_default();
        assert!(detail.contains("set_frequency") && detail.contains("usb_io"));
        assert!(detail.contains("returned -1"));

        let out_of_range: swr_core::Error = all()[8].clone().into();
        assert!(!out_of_range.message().contains("frequency"));
        assert!(
            out_of_range
                .detail()
                .unwrap_or_default()
                .contains("frequency")
        );
    }

    #[test]
    fn stream_errors_map_to_device_kinds() {
        assert_eq!(
            SdrHalError::from(StreamError::Timeout).code(),
            "sdr.timeout"
        );
        assert_eq!(
            SdrHalError::from(StreamError::Disconnected),
            SdrHalError::Disconnected
        );
        assert_eq!(
            SdrHalError::from(StreamError::Stopped).code(),
            "sdr.invalid_state"
        );
        assert_eq!(
            SdrHalError::from(StreamError::Fault).code(),
            "sdr.library_error"
        );
        assert_eq!(
            SdrHalError::from(StreamError::EmptyBuffer).class(),
            ErrorClass::Conflict
        );
    }
}
