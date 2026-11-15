// SPDX-License-Identifier: GPL-3.0-or-later

//! Storage Manager (layer 1).
//!
//! Exclusive resource: the database and the file layout on disk.
//!
//! Delivered: the minimal product store ([`products`], task 168), which writes received products
//! and their metadata records to the data directory, and the database store ([`db`], task 154):
//! the backend-neutral contract, the SQLite backend, versioned migrations, integrity check,
//! snapshots and the database threads. The index and the retention are not implemented yet
//! (tasks 087, 171, 088).

pub mod db;
mod error;
pub mod products;

pub use error::{ERROR_CODES, StorageError};
pub use products::{
    PRODUCTS_DIR, ProductStore, Rejection, StoreEvent, StoreOptions, StoreStatus, StoredProduct,
};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-storage",
        "Storage Manager",
        1,
        StandardState::Available,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_the_module() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-storage");
        assert_eq!(d.layer(), 1);
        assert_eq!(d.state(), &StandardState::Available);
    }
}
