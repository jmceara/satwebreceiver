// SPDX-License-Identifier: GPL-3.0-or-later

//! Image Manager (layer 3).
//!
//! Exclusive resource: the product index (the `product_index` table, through the repository of
//! `swr-storage`). Task 088 delivers the index: attribute extraction ([`extract`]), indexing on
//! arrival and removal, the cancellable re-indexing from the files ([`reindex`]) and the service
//! that runs them ([`ImageIndex`]). The queries are [`swr_storage::index`].

pub mod animation;
pub mod auto_products;
pub mod calibration;
pub mod catalog;
mod colour;
pub mod compaction;
pub mod content;
pub mod coverage;
pub mod enhance;
pub mod export;
pub mod extract;
pub mod gif_source;
pub mod history;
pub mod inherited;
mod manager;
pub mod metadata;
pub mod navigation;
pub mod normalize;
pub mod overlay;
pub mod pixel;
pub mod processing;
pub mod recipe_library;
pub mod reduction;
pub mod reindex;
pub mod rendition;
pub mod rules;
pub mod series;
pub mod table2d;
pub mod table_import;
pub mod thumbnail;
mod thumbnails;
pub mod watermark;

/// Error codes of the image index and its resources, namespaced `image.` and never reused.
pub const ERROR_CODES: &[&str] = &[
    "image.invalid_query",
    "image.invalid_identifier",
    "image.product_not_found",
    "image.not_in_listing",
    "image.reindex_running",
    "image.reindex_not_running",
    "image.index_unavailable",
    "image.thumbnail_not_ready",
    "image.thumbnail_unavailable",
    "image.rendition_not_ready",
    "image.rendition_unavailable",
    "image.not_an_image",
    "image.invalid_tile",
    "image.invalid_size",
    // Physical values (task 244).
    "image.pixel_out_of_range",
    "image.pixel_unavailable",
    "image.invalid_coordinate",
    // Export (task 095).
    "image.version_not_found",
    "image.not_a_chain",
    "image.not_a_derived_version",
    "image.version_in_use",
    "image.file_missing",
    "image.file_unreadable",
    "image.too_many_downloads",
    "image.range_not_satisfiable",
    // Enhancement (task 096).
    "image.invalid_chain",
    "image.enhancement_busy",
    "image.enhancement_unavailable",
    "image.enhancement_failed",
    "image.too_many_versions",
    // RGB composition (task 104).
    "image.invalid_recipe",
    "image.composition_mismatch",
    "image.recipe_not_found",
    "image.recipe_library_full",
    "image.recipe_exists",
    "image.recipes_unavailable",
    // Automatic enhanced products (task 249).
    "image.invalid_rule",
    "image.rule_not_found",
    "image.backfill_running",
    "image.backfill_not_running",
    // Animation export (task 222).
    "image.invalid_export",
    "image.export_busy",
    "image.export_not_found",
    "image.export_unsupported",
    "image.export_no_frames",
    "image.export_too_large",
    "image.export_failed",
    "image.export_unavailable",
    // Codes of the fields of an invalid query (`image.invalid_query`).
    "image.invalid_filter",
    "image.invalid_time",
    "image.invalid_sort",
    "image.invalid_page",
    "image.unknown_parameter",
    "image.repeated_parameter",
    "image.malformed_query",
    // State reasons of the index.
    "image.database_unavailable",
    "image.indexing_failing",
    // Failures of a re-indexing (`reindex::ReindexReport::failure`).
    "image.products_directory_unreadable",
    "image.products_directory_incomplete",
];

pub use auto_products::{
    AutoProducts, BackfillCount, BackfillRefused, BackfillStatus, ProductEvent, ProductSettings,
    ProductSettingsSource, ProductStatus, RuleStatus,
};
pub use calibration::{Calibration, CalibrationError, Direction, Quantity};
pub use catalog::{Catalog, CatalogSet};
pub use content::{Content, ContentPlan, DISPLAY_SIDES, Variant};
pub use coverage::{Coverage, Region, RegionKind, RowMask};
pub use enhance::{
    EnhanceError, EnhanceStatus, EnhancedPreview, Enhancement, LegendView, Output, POST_OPERATIONS,
    PostError, RuleTag, SavedEnhancement, post_chain,
};
pub use history::HistoryRefused;
pub use inherited::{Inherited, InheritedLookup, SourcePixel, SourceRef};
pub use manager::{Directories, ImageIndex, IndexEvent, IndexStatus, ReindexRefused};
pub use navigation::{GeoPoint, Navigation, NavigationLookup, NavigationSource, Sweep};
pub use pixel::{Pixel, PixelLookup};
pub use rendition::{
    Lookup as RenditionLookup, Preview, RenditionSettings, RenditionSettingsSource,
    RenditionStatus, Tile, WorkerOptions, worker_count,
};
pub use thumbnails::{ThumbnailLookup, ThumbnailSize, ThumbnailStatus};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new("swr-image", "Image Manager", 3, StandardState::Available)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod code_tests {
    use super::ERROR_CODES;

    #[test]
    fn every_code_is_well_formed_and_listed_once() {
        for code in ERROR_CODES {
            assert!(swr_core::is_valid_code("image", code), "{code}");
        }
        let mut sorted = ERROR_CODES.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), ERROR_CODES.len());
    }
}
