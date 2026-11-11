// SPDX-License-Identifier: GPL-3.0-or-later

//! Web API (layer 4).
//!
//! Exclusive resource: the HTTP and WebSocket listener.
//!
//! Not implemented yet: the crate only reports its module descriptor.

mod error;

pub use error::{ApiError, ERROR_CODES};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new("swr-api", "Web API", 4, StandardState::NotImplemented)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_not_implemented() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-api");
        assert_eq!(d.layer(), 4);
        assert_eq!(d.state(), &StandardState::NotImplemented);
    }
}
