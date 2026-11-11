// SPDX-License-Identifier: GPL-3.0-or-later

//! Storage Manager (layer 1).
//!
//! Exclusive resource: the SQLite database and the file layout on disk.
//!
//! Not implemented yet: the crate only reports its module descriptor.

mod error;

pub use error::{ERROR_CODES, StorageError};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-storage",
        "Storage Manager",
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
        assert_eq!(d.id(), "swr-storage");
        assert_eq!(d.layer(), 1);
        assert_eq!(d.state(), &StandardState::NotImplemented);
    }
}
