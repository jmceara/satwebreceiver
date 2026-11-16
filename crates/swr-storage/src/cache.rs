// SPDX-License-Identifier: GPL-3.0-or-later

//! The regenerable cache (task 089): files in `<data root>/cache/` that can be rebuilt from the
//! originals, such as the gallery thumbnails. They are not received files: nothing here is
//! referenced in the database, deleting the directory loses nothing, and a file is replaced when
//! it is made again. An original is only ever read.
//!
//! A cache file is named from a **product identifier** (32 lowercase hexadecimal characters) and a
//! variant number, never from any text of a product, so the path cannot leave the directory.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::layout::{CACHE_DIR, PARTIAL_SUFFIX};

/// Directory of the thumbnails inside the cache.
pub const THUMBNAILS_DIR: &str = "thumbnails";
/// Largest cache file read back, in octets.
pub const MAX_READ_BYTES: u64 = 16 * 1024 * 1024;

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Whether `id` is a product identifier.
#[must_use]
pub fn is_product_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The path of the thumbnail of product `id` at `size` pixels, under the cache directory `cache`
/// (`<cache>/thumbnails/<first two characters>/<id>-<size>.png`); `None` for an identifier that is
/// not one.
#[must_use]
pub fn thumbnail_path(cache: &Path, id: &str, size: u32) -> Option<PathBuf> {
    is_product_id(id).then(|| {
        cache
            .join(THUMBNAILS_DIR)
            .join(&id[..2])
            .join(format!("{id}-{size}.png"))
    })
}

/// The cache directory under a data root.
#[must_use]
pub fn directory(data_root: &Path) -> PathBuf {
    data_root.join(CACHE_DIR)
}

/// Writes `bytes` to `path` safely: to a hidden partial file beside it, synchronized, then renamed,
/// so a reader never sees half a file. An existing file is replaced.
///
/// # Errors
///
/// The I/O error.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    fs::create_dir_all(parent)?;
    let partial = parent.join(format!(
        ".{}-{}{PARTIAL_SUFFIX}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut file = fs::File::create_new(&partial)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&partial, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result
}

/// Reads a cache file; `None` when it does not exist, is not a file or is over [`MAX_READ_BYTES`].
#[must_use]
pub fn read(path: &Path) -> Option<Vec<u8>> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > MAX_READ_BYTES {
        return None;
    }
    fs::read(path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_path_is_built_from_the_identifier_and_the_size_only() {
        let cache = Path::new("cache");
        let id = "ab".repeat(16);
        assert_eq!(
            thumbnail_path(cache, &id, 256).unwrap(),
            cache.join("thumbnails").join("ab").join(format!("{id}-256.png"))
        );
        for bad in ["", "../../x", &"AB".repeat(16), &"a".repeat(31), &"a".repeat(33)] {
            assert_eq!(thumbnail_path(cache, bad, 256), None, "{bad}");
        }
    }

    #[test]
    fn a_file_is_written_whole_replaced_and_read_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = thumbnail_path(dir.path(), &"0f".repeat(16), 64).unwrap();
        assert_eq!(read(&path), None);
        write(&path, b"first").unwrap();
        assert_eq!(read(&path).as_deref(), Some(&b"first"[..]));
        write(&path, b"second").unwrap();
        assert_eq!(read(&path).as_deref(), Some(&b"second"[..]));
        // No partial file is left behind.
        let left: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left.len(), 1);
    }
}
