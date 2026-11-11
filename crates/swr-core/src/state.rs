// SPDX-License-Identifier: GPL-3.0-or-later

//! Standard states shared by modules, devices, pipelines and services.

use std::fmt;

/// Reason attached to a `Warning` or `Error` state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateReason {
    code: String,
    message: String,
}

impl StateReason {
    /// Creates a reason from a stable machine-readable code and a human-readable message.
    #[must_use]
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// Human-readable message.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// The eight standard states. Their names are a stable contract, identical in every language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StandardState {
    /// Ready for use, stopped because it has not been started.
    Available,
    /// Running.
    Running,
    /// Stopped by operator action.
    Stopped,
    /// Starting.
    Initializing,
    /// Working with a problem that requires attention.
    Warning(StateReason),
    /// Failed.
    Error(StateReason),
    /// Does not exist yet in this version.
    NotImplemented,
    /// Not supported by this hardware or platform.
    Unsupported,
}

impl StandardState {
    /// Exact name of the state, as used in the API and the interface.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Available => "Available",
            Self::Running => "Running",
            Self::Stopped => "Stopped",
            Self::Initializing => "Initializing",
            Self::Warning(_) => "Warning",
            Self::Error(_) => "Error",
            Self::NotImplemented => "Not Implemented",
            Self::Unsupported => "Unsupported",
        }
    }

    /// Reason of a `Warning` or `Error` state; `None` for every other state.
    #[must_use]
    pub fn reason(&self) -> Option<&StateReason> {
        match self {
            Self::Warning(reason) | Self::Error(reason) => Some(reason),
            _ => None,
        }
    }
}

impl fmt::Display for StandardState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Identity and state of a module, as reported to the composition root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleDescriptor {
    id: &'static str,
    name: &'static str,
    layer: u8,
    state: StandardState,
}

impl ModuleDescriptor {
    /// Creates a descriptor.
    #[must_use]
    pub fn new(id: &'static str, name: &'static str, layer: u8, state: StandardState) -> Self {
        Self {
            id,
            name,
            layer,
            state,
        }
    }

    /// Identifier (the crate name).
    #[must_use]
    pub fn id(&self) -> &'static str {
        self.id
    }

    /// Display name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.name
    }

    /// Layer in the dependency order of `docs/architecture/modules.md`.
    #[must_use]
    pub fn layer(&self) -> u8 {
        self.layer
    }

    /// Current state.
    #[must_use]
    pub fn state(&self) -> &StandardState {
        &self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason() -> StateReason {
        StateReason::new("test.reason", "a reason")
    }

    #[test]
    fn state_names_are_exact() {
        let cases = [
            (StandardState::Available, "Available"),
            (StandardState::Running, "Running"),
            (StandardState::Stopped, "Stopped"),
            (StandardState::Initializing, "Initializing"),
            (StandardState::Warning(reason()), "Warning"),
            (StandardState::Error(reason()), "Error"),
            (StandardState::NotImplemented, "Not Implemented"),
            (StandardState::Unsupported, "Unsupported"),
        ];
        assert_eq!(cases.len(), 8);
        for (state, name) in cases {
            assert_eq!(state.name(), name);
            assert_eq!(state.to_string(), name);
        }
    }

    #[test]
    fn warning_and_error_carry_a_reason_and_others_do_not() {
        let warning = StandardState::Warning(reason());
        let error = StandardState::Error(reason());
        assert_eq!(warning.reason().map(StateReason::code), Some("test.reason"));
        assert_eq!(error.reason().map(StateReason::message), Some("a reason"));
        for state in [
            StandardState::Available,
            StandardState::Running,
            StandardState::Stopped,
            StandardState::Initializing,
            StandardState::NotImplemented,
            StandardState::Unsupported,
        ] {
            assert!(state.reason().is_none());
        }
    }

    #[test]
    fn descriptor_exposes_its_fields() {
        let d = ModuleDescriptor::new("swr-x", "X", 1, StandardState::Running);
        assert_eq!((d.id(), d.name(), d.layer()), ("swr-x", "X", 1));
        assert_eq!(d.state(), &StandardState::Running);
    }
}
