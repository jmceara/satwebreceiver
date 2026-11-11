// SPDX-License-Identifier: GPL-3.0-or-later

//! Authentication and Authorization (layer 4).
//!
//! Exclusive resource: credentials, sessions and permissions.
//!
//! Not implemented yet: the crate only reports its module descriptor.

mod error;

pub use error::{AuthError, ERROR_CODES};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-auth",
        "Authentication and Authorization",
        4,
        StandardState::NotImplemented,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_not_implemented() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-auth");
        assert_eq!(d.layer(), 4);
        assert_eq!(d.state(), &StandardState::NotImplemented);
    }
}
