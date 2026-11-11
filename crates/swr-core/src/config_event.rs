// SPDX-License-Identifier: GPL-3.0-or-later

//! The configuration-changed notification, published by the Configuration Manager on an
//! [`EventBus`](crate::EventBus) when a new configuration document is applied.
//!
//! It lives in the core so that any module can subscribe without depending on the crate that
//! owns the configuration file. It carries no setting value: a subscriber that needs one reads
//! the new snapshot from the manager.

use std::sync::Arc;

/// A new configuration document was applied. Cloning copies two pointers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigurationChanged {
    revision: Arc<str>,
    sections: Arc<[&'static str]>,
    restart_pending: bool,
}

impl ConfigurationChanged {
    /// A notification for the document with the given revision token, listing the changed
    /// sections by their key (`network`, `general`, ...).
    #[must_use]
    pub fn new(
        revision: impl Into<Arc<str>>,
        sections: impl Into<Arc<[&'static str]>>,
        restart_pending: bool,
    ) -> Self {
        Self {
            revision: revision.into(),
            sections: sections.into(),
            restart_pending,
        }
    }

    /// Revision token of the applied document.
    #[must_use]
    pub fn revision(&self) -> &str {
        &self.revision
    }

    /// Keys of the sections whose content changed, in schema order.
    #[must_use]
    pub fn sections(&self) -> &[&'static str] {
        &self.sections
    }

    /// Whether the section with the given key changed.
    #[must_use]
    pub fn touches(&self, section: &str) -> bool {
        self.sections.contains(&section)
    }

    /// Whether a stored option differs from the value in effect since startup and needs a
    /// restart to take effect.
    #[must_use]
    pub fn restart_pending(&self) -> bool {
        self.restart_pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn carries_revision_sections_and_restart_flag() {
        let event = ConfigurationChanged::new("abc-2", vec!["network"], true);
        assert_eq!(event.revision(), "abc-2");
        assert_eq!(event.sections(), ["network"]);
        assert!(event.touches("network"));
        assert!(!event.touches("general"));
        assert!(event.restart_pending());
        assert_eq!(event.clone(), event);
    }
}
