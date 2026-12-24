// SPDX-License-Identifier: GPL-3.0-or-later

//! The marked view of a product (task 397, ADR-043): the thumbnail, the preview, the zoom tiles and
//! the browser image of a public product are made from its **marked file**, never from the original.
//!
//! A *view* is a stand-in product: the row of the original with another identifier (a digest of the
//! identifier and of the hash of the mark, so another look is another view), whose file is the marked
//! file in the cache. Every rendition worker reads a product through [`resolve`], which knows the views
//! before the database, so the existing renditions (queue, `Retry-After`, pyramid, sweeps) work on a
//! view unchanged, and their cache keys carry the hash because the identifier does. A view is
//! registered only by [`crate::ImageIndex::marked_view`], which a server calls for a published product
//! whose marked file exists: no request can name a view, and the database does not know it.
//!
//! Each view has a small file, `view.txt`, in its rendition directory saying whose view it is; the
//! sweep of the marking thread deletes the views of products that are gone and of marks that are not
//! the current one ([`remove_dead_views`]).

use std::collections::{HashMap, VecDeque};
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use swr_storage::files::checksum_of;
use swr_storage::index::{self, IndexedProduct};
use swr_storage::{Area, cache};

use super::{Mark, marked_file};
use crate::manager::Shared;

/// The file in the rendition directory of a view that names its product and mark.
pub(crate) const VIEW_FILE: &str = "view.txt";
/// Views kept: one more evicts the oldest (it is registered again by the next request).
const CAPACITY: usize = 512;

/// The registry of the views.
#[derive(Default)]
pub(crate) struct Views {
    inner: Mutex<(HashMap<String, IndexedProduct>, VecDeque<String>)>,
}

impl Views {
    fn insert(&self, view: IndexedProduct) {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let id = view.entry.id.clone();
        if inner.0.insert(id.clone(), view).is_none() {
            inner.1.push_back(id);
            while inner.1.len() > CAPACITY {
                if let Some(oldest) = inner.1.pop_front() {
                    inner.0.remove(&oldest);
                }
            }
        }
    }

    fn get(&self, id: &str) -> Option<IndexedProduct> {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .0
            .get(id)
            .cloned()
    }
}

/// The identifier of the view of product `id` under the mark `hash`: 32 lowercase hexadecimal
/// characters, as every cache file name needs.
#[must_use]
pub fn view_id(id: &str, hash: &str) -> String {
    let digest = checksum_of(format!("marked-view:{id}:{hash}").as_bytes());
    digest[..32].to_owned()
}

/// The product `id` as the workers read it: a registered view first, else the index row.
pub(crate) fn resolve(shared: &Shared, id: &str) -> Option<IndexedProduct> {
    if let Some(view) = shared.views.get(id) {
        return Some(view);
    }
    index::get_blocking(&shared.database, id).ok().flatten()
}

impl crate::ImageIndex {
    /// The marked view of `product` for `mark`: a stand-in product whose file is the marked file, to
    /// give to [`crate::ImageIndex::thumbnail`], `preview`, `content`, `tiles_manifest`, `tile` and
    /// `open_original` so that everything they make or send comes from the marked file. `None` when the
    /// marked file does not exist: the original is never the answer.
    #[must_use]
    pub fn marked_view(&self, product: &IndexedProduct, mark: &Mark) -> Option<IndexedProduct> {
        let cache_directory = (self.shared.directories)(Area::Cache);
        let file = marked_file(&cache_directory, &product.entry.id, mark)?;
        let relative = file.strip_prefix(&cache_directory).ok()?;
        // The paths of the index use `/` on every platform.
        let relative = relative
            .components()
            .map(|part| part.as_os_str().to_str())
            .collect::<Option<Vec<_>>>()?
            .join("/");
        let extension = file.extension()?.to_str()?.to_owned();
        let size = std::fs::metadata(&file).ok()?.len();
        let id = view_id(&product.entry.id, mark.hash());
        let mut entry = product.entry.clone();
        entry.id.clone_from(&id);
        entry.format = Some(extension);
        let view = IndexedProduct {
            entry,
            area: Area::Cache,
            path: relative,
            size,
            // The tag of the `ETag` and of the pyramid manifest: the mark and the original, so a
            // replaced original or another look is never a match.
            checksum: checksum_of(format!("{}:{}", mark.hash(), product.checksum).as_bytes()),
            plugin: product.plugin.clone(),
            received_checksum: None,
            reception_satellite: None,
            parent_id: None,
        };
        // The note of whose view it is: written once, for the sweep.
        if let Some(directory) = cache::rendition_directory(&cache_directory, &id) {
            let note = directory.join(VIEW_FILE);
            if !note.exists() {
                let text = format!("{} {}\n", product.entry.id, mark.hash());
                let _ = cache::write(&note, text.as_bytes());
            }
        }
        self.shared.views.insert(view.clone());
        Some(view)
    }
}

/// Reads the note of a view directory: the product and the hash.
fn note_of(directory: &Path) -> Option<(String, String)> {
    let text = std::fs::read_to_string(directory.join(VIEW_FILE)).ok()?;
    let mut parts = text.split_whitespace();
    Some((parts.next()?.to_owned(), parts.next()?.to_owned()))
}

/// Deletes the view directories (and the thumbnails) under the cache directory `cache_directory` whose
/// mark is not `current` or whose product `exists` no more. Returns how many it deleted.
pub(crate) fn remove_dead_views(
    cache_directory: &Path,
    current: Option<&str>,
    exists: &dyn Fn(&str) -> bool,
) -> usize {
    let root = cache_directory.join(cache::RENDITIONS_DIR);
    let mut removed = 0;
    let Ok(buckets) = std::fs::read_dir(&root) else {
        return 0;
    };
    for bucket in buckets.flatten() {
        let Ok(entries) = std::fs::read_dir(bucket.path()) else {
            continue;
        };
        for entry in entries.flatten() {
            let Some((product, hash)) = note_of(&entry.path()) else {
                continue;
            };
            if Some(hash.as_str()) == current && exists(&product) {
                continue;
            }
            let id = entry.file_name().to_string_lossy().into_owned();
            let _ = cache::remove_renditions(cache_directory, &id);
            let _ = cache::remove_thumbnails(cache_directory, &id);
            removed += 1;
        }
    }
    removed
}

/// Deletes the view of product `id` under the mark `hash` (the product was removed).
pub(crate) fn remove_view(cache_directory: &Path, id: &str, hash: &str) {
    let view = view_id(id, hash);
    let _ = cache::remove_renditions(cache_directory, &view);
    let _ = cache::remove_thumbnails(cache_directory, &view);
}
