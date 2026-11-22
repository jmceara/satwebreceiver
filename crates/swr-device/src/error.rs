// SPDX-License-Identifier: GPL-3.0-or-later

//! Errors of connection management. Driver errors are carried as they are; the others are the
//! manager's own, namespaced `device.*`.

use std::fmt;

use swr_core::{ErrorClass, StateReason};
use swr_sdr_hal::SdrHalError;
use swr_sdr_hal::contract::Operation;

use crate::bias_tee::BiasTeeRefusal;

/// Codes of this crate (errors and state reasons), namespaced and never reused.
pub const ERROR_CODES: &[&str] = &[
    "device.discovery_timeout",
    "device.not_listed",
    "device.already_connected",
    "device.limit_reached",
    "device.not_connected",
    "device.stream_busy",
    "device.queue_full",
    "device.not_responding",
    "device.reconnecting",
    "device.shutting_down",
    "device.absent",
    "device.ambiguous_identity",
    "device.stream_failed",
    "device.bias_tee_unsupported",
    "device.bias_tee_unknown",
    "device.bias_tee_not_connected",
    "device.subscriber_limit",
    "device.invalid_subscription",
    "device.consumer_overloaded",
    "device.identity_changed",
    "device.identity_incompatible",
    "device.remote_source_in_use",
];

/// Code of the state reason of a device absent from discovery while reconnecting, or found
/// absent by discovery while open.
pub const ABSENT_CODE: &str = "device.absent";
/// Code of the state reason of a reconnection attempt refused because the match is ambiguous.
pub const AMBIGUOUS_CODE: &str = "device.ambiguous_identity";
/// Code of the state reason of a device whose driver call did not return in time.
pub const NOT_RESPONDING_CODE: &str = "device.not_responding";
/// Code of the state reason of a stream that ended by itself without a loss of the unit.
pub const STREAM_FAILED_CODE: &str = "device.stream_failed";
/// Code of the state reason of a processing or recording consumer that drops reception data.
pub const CONSUMER_OVERLOADED_CODE: &str = "device.consumer_overloaded";

/// Code of the warning of a remote source whose server now serves another, compatible receiver
/// (ADR-034 decision 3); kept until the operator disconnects it.
pub const IDENTITY_CHANGED_CODE: &str = "device.identity_changed";
/// Code of the reason of a remote source whose server serves a receiver the stored settings do
/// not suit, met by an automatic connection: it is retried (ADR-034 decision 3).
pub const IDENTITY_INCOMPATIBLE_CODE: &str = "device.identity_incompatible";
/// Code of a configuration change refused because it reaches a remote source the manager owns.
pub const REMOTE_SOURCE_IN_USE_CODE: &str = "device.remote_source_in_use";

/// An error of a connection-management command.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum ConnectionError {
    /// The device is not in the device list.
    NotListed,
    /// The device is owned already (connected, connecting or reconnecting).
    AlreadyConnected,
    /// The limit of simultaneously connected devices is reached.
    LimitReached {
        /// The limit.
        limit: usize,
    },
    /// The device is not connected.
    NotConnected,
    /// The stream of the device is already leased.
    StreamBusy,
    /// The command queue of the device is full.
    QueueFull,
    /// The driver did not answer in time; the device is reported `Error`.
    NotResponding {
        /// Operation that did not return.
        operation: Operation,
    },
    /// The device is waiting for automatic reconnection; only Disconnect and the status work.
    Reconnecting,
    /// A Connect of a remote source met a network failure: the device is owned and
    /// `Reconnecting` with this reason, retried by its policy (ADR-034 decision 4).
    ReconnectingAfter(StateReason),
    /// A configuration change reaches a remote source the manager owns: disconnect it first.
    RemoteSourceInUse {
        /// The device of the source.
        device: String,
    },
    /// The application is stopping.
    ShuttingDown,
    /// The Bias-T policy refused a command: no Bias-T, device not open, or not connected.
    BiasTee(BiasTeeRefusal),
    /// The limit of acquisition subscribers of the device is reached.
    SubscriberLimit {
        /// The limit.
        limit: usize,
    },
    /// A subscription with a queue capacity of 0.
    InvalidSubscription,
    /// The driver refused or failed.
    Driver(SdrHalError),
}

impl ConnectionError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotListed => "device.not_listed",
            Self::AlreadyConnected => "device.already_connected",
            Self::LimitReached { .. } => "device.limit_reached",
            Self::NotConnected => "device.not_connected",
            Self::StreamBusy => "device.stream_busy",
            Self::QueueFull => "device.queue_full",
            Self::NotResponding { .. } => NOT_RESPONDING_CODE,
            Self::Reconnecting | Self::ReconnectingAfter(_) => "device.reconnecting",
            Self::RemoteSourceInUse { .. } => REMOTE_SOURCE_IN_USE_CODE,
            Self::ShuttingDown => "device.shutting_down",
            Self::BiasTee(refusal) => refusal.code(),
            Self::SubscriberLimit { .. } => "device.subscriber_limit",
            Self::InvalidSubscription => "device.invalid_subscription",
            Self::Driver(error) => error.code(),
        }
    }

    /// Class, the only thing the API maps to a status.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::NotListed => ErrorClass::NotFound,
            Self::AlreadyConnected
            | Self::LimitReached { .. }
            | Self::NotConnected
            | Self::StreamBusy
            | Self::RemoteSourceInUse { .. } => ErrorClass::Conflict,
            Self::QueueFull
            | Self::NotResponding { .. }
            | Self::Reconnecting
            | Self::ReconnectingAfter(_)
            | Self::ShuttingDown => ErrorClass::TemporarilyUnavailable,
            Self::BiasTee(refusal) => refusal.class(),
            Self::SubscriberLimit { .. } => ErrorClass::ResourceLimitExceeded,
            Self::InvalidSubscription => ErrorClass::InvalidInput,
            Self::Driver(error) => error.class(),
        }
    }

    fn safe_message(&self) -> String {
        match self {
            Self::NotListed => "The SDR device is not in the device list.".to_owned(),
            Self::AlreadyConnected => "The SDR device is already connected.".to_owned(),
            Self::LimitReached { limit } => {
                format!("At most {limit} SDR devices can be connected at the same time.")
            }
            Self::NotConnected => "The SDR device is not connected.".to_owned(),
            Self::StreamBusy => "The stream of the SDR device is already in use.".to_owned(),
            Self::QueueFull => "The SDR device has too many pending commands.".to_owned(),
            Self::NotResponding { .. } => "The SDR device did not respond in time.".to_owned(),
            Self::Reconnecting => "The SDR device is being reconnected.".to_owned(),
            Self::ReconnectingAfter(reason) => format!(
                "The SDR device could not be reached and is being reconnected: {}",
                reason.message()
            ),
            Self::RemoteSourceInUse { device } => format!(
                "The remote source {device} is connected: disconnect it before removing it or \
                 changing its host, port, protocol, timeouts or options."
            ),
            Self::ShuttingDown => "The application is stopping.".to_owned(),
            Self::BiasTee(refusal) => refusal.message().to_owned(),
            Self::SubscriberLimit { limit } => {
                format!("At most {limit} consumers can receive the samples of an SDR device.")
            }
            Self::InvalidSubscription => {
                "A sample consumer needs a queue of at least one block.".to_owned()
            }
            Self::Driver(error) => error.to_string(),
        }
    }
}

impl fmt::Display for ConnectionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.safe_message())
    }
}

impl std::error::Error for ConnectionError {}

impl From<SdrHalError> for ConnectionError {
    fn from(error: SdrHalError) -> Self {
        Self::Driver(error)
    }
}

impl From<ConnectionError> for swr_core::Error {
    fn from(error: ConnectionError) -> Self {
        match error {
            ConnectionError::Driver(error) => error.into(),
            ConnectionError::ReconnectingAfter(reason) => swr_core::Error::new(
                "device",
                "device.reconnecting",
                ErrorClass::TemporarilyUnavailable,
                "The SDR device could not be reached and is being reconnected.",
            )
            .with_detail(format!("cause {}", reason.code())),
            ConnectionError::NotResponding { operation } => swr_core::Error::new(
                "device",
                NOT_RESPONDING_CODE,
                ErrorClass::TemporarilyUnavailable,
                "The SDR device did not respond in time.",
            )
            .with_detail(format!("operation {operation}")),
            other => {
                swr_core::Error::new("device", other.code(), other.class(), other.safe_message())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own() -> Vec<ConnectionError> {
        vec![
            ConnectionError::NotListed,
            ConnectionError::AlreadyConnected,
            ConnectionError::LimitReached { limit: 1 },
            ConnectionError::NotConnected,
            ConnectionError::StreamBusy,
            ConnectionError::QueueFull,
            ConnectionError::NotResponding {
                operation: Operation::SetGain,
            },
            ConnectionError::Reconnecting,
            ConnectionError::ShuttingDown,
            ConnectionError::BiasTee(BiasTeeRefusal::Unsupported),
            ConnectionError::BiasTee(BiasTeeRefusal::Unknown),
            ConnectionError::BiasTee(BiasTeeRefusal::NotConnected),
            ConnectionError::SubscriberLimit { limit: 8 },
            ConnectionError::InvalidSubscription,
            ConnectionError::ReconnectingAfter(StateReason::new("sdr.connection_refused", "x")),
            ConnectionError::RemoteSourceInUse {
                device: "rtltcp:net:a".to_owned(),
            },
        ]
    }

    #[test]
    fn every_own_code_is_listed_and_namespaced() {
        assert!(ERROR_CODES.contains(&CONSUMER_OVERLOADED_CODE));
        assert!(ERROR_CODES.contains(&IDENTITY_CHANGED_CODE));
        assert!(ERROR_CODES.contains(&IDENTITY_INCOMPATIBLE_CODE));
        for error in own() {
            assert!(ERROR_CODES.contains(&error.code()), "{}", error.code());
            assert!(swr_core::is_valid_code("device", error.code()));
            let core: swr_core::Error = error.into();
            assert_eq!(core.module(), "device");
        }
        for code in ERROR_CODES {
            assert!(swr_core::is_valid_code("device", code), "{code}");
        }
    }

    #[test]
    fn driver_errors_keep_their_code_and_class() {
        let busy = ConnectionError::from(SdrHalError::DeviceBusy);
        assert_eq!(busy.code(), "sdr.device_busy");
        assert_eq!(busy.class(), ErrorClass::Conflict);
        let core: swr_core::Error = busy.into();
        assert_eq!(core.code(), "sdr.device_busy");
    }
}
