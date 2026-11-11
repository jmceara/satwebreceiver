// SPDX-License-Identifier: GPL-3.0-or-later

//! Lifecycle contract of long-running services.

use std::error::Error;
use std::fmt;

use crate::ShutdownSignal;

/// Failure to start a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceError {
    message: String,
}

impl ServiceError {
    /// Creates an error with a human-readable message that contains no secret.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// The message.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl Error for ServiceError {}

/// A long-running service owned by the composition root.
///
/// The composition root starts services in a fixed order and stops them in the reverse order.
pub trait Service: Send {
    /// Stable name used in logs.
    fn name(&self) -> &'static str;

    /// Starts the service. It must observe `shutdown` and wind down by itself when it triggers.
    ///
    /// # Errors
    /// Returns an error when the service cannot start; startup is then aborted.
    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError>;

    /// Blocks until the service has stopped completely. Called after the shutdown signal was
    /// triggered; the composition root bounds the wait with a timeout.
    fn stop(&mut self);
}
