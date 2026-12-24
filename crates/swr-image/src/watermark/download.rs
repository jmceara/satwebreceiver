// SPDX-License-Identifier: GPL-3.0-or-later

//! The marked file of a download (task 397, ADR-043): when the scope covers the exports, what a user
//! downloads is a marked copy, made when it is asked for if it does not exist. The original is only
//! read, and what the private viewer shows is not touched.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use swr_storage::index::{IndexedProduct, Media};
use swr_storage::read::StoredFile;
use swr_storage::{Area, cache};

use super::views::view_id;
use super::{Mark, MarkError, Source, apply_watermark};
use crate::ImageIndex;
use crate::coverage::RowMask;
use crate::export::{Export, ExportError, content_type_of, file_name, label_of};

/// Why a marked download cannot be given.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DownloadError {
    /// The marked copy could not be made.
    Mark(MarkError),
    /// The marked copy could not be opened.
    Open(ExportError),
}

impl ImageIndex {
    /// The cache directory.
    #[must_use]
    pub fn cache_directory(&self) -> std::path::PathBuf {
        (self.shared.directories)(Area::Cache)
    }

    /// The file of a stored version in `area` at `path` (as the index reads it).
    #[must_use]
    pub fn version_path(&self, area: Area, path: &str) -> std::path::PathBuf {
        (self.shared.directories)(area).join(path)
    }

    /// Opens the marked copy of the original of `product` for a download, making it first when it
    /// does not exist. It decodes and encodes the whole image: for a thread that may block.
    ///
    /// # Errors
    ///
    /// [`DownloadError`].
    pub fn open_marked_original(
        &self,
        product: &IndexedProduct,
        mark: &Mark,
        jpeg_quality: u8,
    ) -> Result<Export, DownloadError> {
        if product.entry.media != Media::Image {
            return Err(DownloadError::Mark(MarkError::NotAStillImage));
        }
        let path = if product.entry.product_type == crate::animation::KIND {
            self.mark_animation(product, mark, &Arc::new(AtomicBool::new(false)))
        } else {
            self.mark_product(product, mark, jpeg_quality)
        }
        .map_err(DownloadError::Mark)?;
        Self::open_marked(product, &path, &label_of(product))
    }

    /// Opens the marked copy of a derived version of `product` (the display rendition or a stored
    /// version, `version` its identifier) whose file is `source`, for a download.
    ///
    /// # Errors
    ///
    /// [`DownloadError`].
    pub fn open_marked_version(
        &self,
        product: &IndexedProduct,
        version: &str,
        source: &Path,
        label: &str,
        mark: &Mark,
        jpeg_quality: u8,
    ) -> Result<Export, DownloadError> {
        let id = view_id(&format!("{}/{version}", product.entry.id), mark.hash());
        let facts = mark.facts(&product.entry);
        let path = apply_watermark(
            Source {
                path: source,
                id: &id,
                facts: &facts,
                missing: &RowMask::none(),
            },
            &(self.shared.directories)(Area::Cache),
            mark,
            jpeg_quality,
        )
        .map_err(DownloadError::Mark)?;
        Self::open_marked(product, &path, label)
    }

    fn open_marked(
        product: &IndexedProduct,
        path: &Path,
        label: &str,
    ) -> Result<Export, DownloadError> {
        let directory = path
            .parent()
            .ok_or(DownloadError::Open(ExportError::Missing))?;
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(DownloadError::Open(ExportError::Missing))?;
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default();
        debug_assert!(cache::MARKED_EXTENSIONS.contains(&extension));
        let file = StoredFile::open(directory, name)
            .map_err(|_| DownloadError::Open(ExportError::Missing))?;
        Ok(Export {
            file,
            content_type: content_type_of(extension),
            checksum: None,
            file_name: file_name(&product.entry, label, Some(extension)),
            label: label.to_owned(),
        })
    }
}
