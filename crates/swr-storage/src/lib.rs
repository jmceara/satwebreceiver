// SPDX-License-Identifier: GPL-3.0-or-later

//! Storage Manager (layer 1).
//!
//! Exclusive resource: the database and the file layout on disk.
//!
//! Delivered: the product store ([`products`], tasks 168 and 087) with the versioned file layout
//! ([`layout`]), the disk-space guard ([`guard`]) and the database reference of every stored file
//! ([`files`]); and the database store ([`db`], task 154): the backend-neutral contract, the SQLite
//! backend, versioned migrations, integrity check, snapshots and the database threads. The image
//! index repository ([`index`], task 088) holds the product index table and [`renditions`] (task 219) the access times of the zoom tiles; the retention ([`retention`], task 171) is the only deleter of received files and, with [`compaction`] (task 223), the only one that stores an original again as a smaller lossless file. The reception history ([`receptions`], task 170) holds one record for each run of a pipeline, and [`setting_changes`] (task 262) the gain, AGC and Bias-T applied during each run. The alert history ([`alerts`], task 313) holds one row for each alert, inside its own bounds.

pub mod alerts;
pub mod alignment;
pub mod assistant;
pub mod backup;
pub mod bulletins;
pub mod cache;
pub mod compaction;
pub mod credentials;
pub mod db;
pub mod derived;
mod error;
pub mod files;
pub mod guard;
pub mod history;
pub mod index;
pub mod layout;
pub mod metadata;
pub mod orbital;
pub mod processing;
pub mod products;
pub mod quality;
pub mod read;
pub mod receptions;
pub mod receptions_export;
pub mod recovery;
pub mod renditions;
pub mod retention;
pub mod secrets;
pub mod setting_changes;
pub mod table;
pub mod text_filters;
pub mod text_index;
pub mod ui_preferences;

pub use error::{ERROR_CODES, StorageError};
pub use files::ProductRemoved;
pub use guard::{FreeSpace, SpaceLevel};
pub use layout::{Area, LAYOUT_VERSION};
pub use products::{
    PRODUCTS_DIR, ProductStore, ProductStored, Rejection, StoreEvent, StoreOptions, StoreStatus,
    StoredProduct,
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
