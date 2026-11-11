// SPDX-License-Identifier: GPL-3.0-or-later

//! Configuration Manager (layer 1).
//!
//! Exclusive resource: the `satwebreceiver.json` file (the only reader and writer).
//!
//! Not implemented yet: the crate only reports its module descriptor.

mod error;

pub use error::{ConfigError, ERROR_CODES};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-config",
        "Configuration Manager",
        1,
        StandardState::NotImplemented,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_not_implemented() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-config");
        assert_eq!(d.layer(), 1);
        assert_eq!(d.state(), &StandardState::NotImplemented);
    }
}
