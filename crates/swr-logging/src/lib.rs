// SPDX-License-Identifier: GPL-3.0-or-later

//! Logging (layer 1).
//!
//! Exclusive resource: the log files and the subscriber that stores log records.
//!
//! Not implemented yet: the crate only reports its module descriptor.

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new("swr-logging", "Logging", 1, StandardState::NotImplemented)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_not_implemented() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-logging");
        assert_eq!(d.layer(), 1);
        assert_eq!(d.state(), &StandardState::NotImplemented);
    }
}
