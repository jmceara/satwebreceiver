// SPDX-License-Identifier: GPL-3.0-or-later

//! The regenerable cache (task 089): files in `<data root>/cache/` that can be rebuilt from the
//! originals, such as the gallery thumbnails. They are not received files: nothing here is
//! referenced in the database, deleting the directory loses nothing, and a file is replaced when
//! it is made again. An original is only ever read.
//!
//! A cache file is named from a **product identifier** (32 lowercase hexadecimal characters) and a
//! variant number, never from any text of a product, so the path cannot leave the directory.
//!
//! The renditions of task 219 (the preview and the zoom tiles of an image) live in one directory per
//! product, `renditions/<first two characters>/<id>/`, which is deleted when the product is removed;
//! the tile pyramid inside it is deleted by the daily sweep when nobody asked for it.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::layout::{CACHE_DIR, PARTIAL_SUFFIX};

/// Directory of the thumbnails inside the cache.
pub const THUMBNAILS_DIR: &str = "thumbnails";
/// Largest cache file read back, in octets.
pub const MAX_READ_BYTES: u64 = 16 * 1024 * 1024;
/// Largest display rendition read back by [`read_display`], in octets.
pub const MAX_DISPLAY_READ_BYTES: u64 = 128 * 1024 * 1024;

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

/// Directory of the renditions (previews and zoom tiles, task 219) inside the cache.
pub const RENDITIONS_DIR: &str = "renditions";
/// Directory of the tile pyramid inside the rendition directory of a product.
pub const TILES_DIR: &str = "tiles";
/// Name of the manifest of a tile pyramid; it is written last, so its presence means the pyramid
/// is complete.
pub const TILES_MANIFEST: &str = "manifest.json";

/// The directory of the renditions of product `id` under the cache directory `cache`
/// (`<cache>/renditions/<first two characters>/<id>`); `None` for an identifier that is not one.
#[must_use]
pub fn rendition_directory(cache: &Path, id: &str) -> Option<PathBuf> {
    is_product_id(id).then(|| cache.join(RENDITIONS_DIR).join(&id[..2]).join(id))
}

/// The path of the preview of product `id` made with the longest side `max_side` at JPEG quality
/// `quality` (`<rendition directory>/preview-<max_side>-q<quality>.jpg`): the settings are in the
/// name, so a changed setting never serves a file made with the previous one.
#[must_use]
pub fn preview_path(cache: &Path, id: &str, max_side: u32, quality: u8) -> Option<PathBuf> {
    rendition_directory(cache, id)
        .map(|directory| directory.join(format!("preview-{max_side}-q{quality}.jpg")))
}

/// The path of the display rendition of product `id` (task 090): the full-size image when
/// `max_side` is `0`, else reduced to at most `max_side` pixels on the longer side
/// (`<rendition directory>/display-full.png` or `display-<max_side>.png`).
#[must_use]
pub fn display_path(cache: &Path, id: &str, max_side: u32) -> Option<PathBuf> {
    rendition_directory(cache, id).map(|directory| {
        if max_side == 0 {
            directory.join("display-full.png")
        } else {
            directory.join(format!("display-{max_side}.png"))
        }
    })
}

/// The path of the partial display rendition of product `id` (task 094): the image with its
/// missing lines transparent, named after the coverage it was made from (`token`), so a changed
/// coverage never serves a rendition made from the previous one
/// (`<rendition directory>/display-partial-<full|max_side>-<token>.png`).
#[must_use]
pub fn partial_display_path(cache: &Path, id: &str, max_side: u32, token: &str) -> Option<PathBuf> {
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    rendition_directory(cache, id).map(|directory| {
        let side = if max_side == 0 {
            "full".to_owned()
        } else {
            max_side.to_string()
        };
        directory.join(format!("display-partial-{side}-{token}.png"))
    })
}

/// Deletes the partial display renditions of product `id` except the one named `keep`.
///
/// # Errors
///
/// The I/O error.
pub fn remove_stale_partial_displays(cache: &Path, id: &str, keep: &str) -> io::Result<()> {
    let Some(directory) = rendition_directory(cache, id) else {
        return Ok(());
    };
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with("display-partial-") && !name.ends_with(&format!("-{keep}.png")) {
            std::fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// The formats a marked file can have, by extension: those of an image, then those of an animation.
pub const MARKED_EXTENSIONS: [&str; 5] = ["png", "jpg", "webp", "gif", "mp4"];
/// Hexadecimal characters of the hash in the name of a marked file.
pub const MARKED_HASH_LENGTH: usize = 16;

/// Whether `hash` can be in the name of a marked file.
fn is_marked_hash(hash: &str) -> bool {
    hash.len() == MARKED_HASH_LENGTH && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The path of the marked file of product `id` (task 394, ADR-043): the copy with the watermark whose
/// hash is `hash`, in the format of `extension` ([`MARKED_EXTENSIONS`]),
/// `<rendition directory>/marked-<hash>.<extension>`. The hash is in the name, so a changed watermark
/// never serves a file made with the previous one.
#[must_use]
pub fn marked_path(cache: &Path, id: &str, hash: &str, extension: &str) -> Option<PathBuf> {
    if !is_marked_hash(hash) || !MARKED_EXTENSIONS.contains(&extension) {
        return None;
    }
    rendition_directory(cache, id)
        .map(|directory| directory.join(format!("marked-{hash}.{extension}")))
}

/// The marked file of product `id` for the watermark `hash`, whatever its format; `None` when there
/// is none. It is written whole or not at all ([`write`]).
#[must_use]
pub fn find_marked(cache: &Path, id: &str, hash: &str) -> Option<PathBuf> {
    MARKED_EXTENSIONS
        .iter()
        .filter_map(|extension| marked_path(cache, id, hash, extension))
        .find(|path| fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file()))
}

/// Deletes the marked files of product `id` but those of the watermark `keep`. Returns how many.
///
/// # Errors
///
/// The I/O error of a deletion.
pub fn remove_stale_marked(cache: &Path, id: &str, keep: Option<&str>) -> io::Result<usize> {
    let Some(entries) = rendition_directory(cache, id).and_then(|path| fs::read_dir(path).ok())
    else {
        return Ok(0);
    };
    let kept = keep.map(|hash| format!("marked-{hash}."));
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let current = kept.as_ref().is_some_and(|kept| name.starts_with(kept));
        if name.starts_with("marked-") && !current {
            fs::remove_file(entry.path())?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// The directory of the tile pyramid of product `id` (`<rendition directory>/tiles`).
#[must_use]
pub fn tiles_directory(cache: &Path, id: &str) -> Option<PathBuf> {
    rendition_directory(cache, id).map(|directory| directory.join(TILES_DIR))
}

/// The path of the manifest of the tile pyramid of product `id`.
#[must_use]
pub fn tiles_manifest_path(cache: &Path, id: &str) -> Option<PathBuf> {
    tiles_directory(cache, id).map(|directory| directory.join(TILES_MANIFEST))
}

/// The path of the tile `x`, `y` of level `z` of product `id` (`<tiles>/<z>/<x>_<y>.jpg`). The
/// numbers are the caller's to validate against the manifest; whatever they are, the path stays
/// inside the tile directory.
#[must_use]
pub fn tile_path(cache: &Path, id: &str, z: u32, x: u32, y: u32) -> Option<PathBuf> {
    tiles_directory(cache, id)
        .map(|directory| directory.join(z.to_string()).join(format!("{x}_{y}.jpg")))
}

/// Removes a directory of the cache and everything in it; a directory that does not exist is not
/// an error, and a symbolic link in its place is removed, never followed.
fn remove_tree(path: &Path) -> io::Result<bool> {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return Ok(false);
    };
    if metadata.is_dir() {
        fs::remove_dir_all(path)?;
    } else {
        fs::remove_file(path)?;
    }
    Ok(true)
}

/// Deletes the tile pyramid of product `id` (regenerable: it is rebuilt on the next request); the
/// preview and the thumbnail stay. Returns whether there was one.
///
/// # Errors
///
/// The I/O error.
pub fn remove_tiles(cache: &Path, id: &str) -> io::Result<bool> {
    match tiles_directory(cache, id) {
        Some(directory) => remove_tree(&directory),
        None => Ok(false),
    }
}

/// Deletes every rendition of product `id` (preview and tiles), for a product that was removed.
/// Returns whether there was any.
///
/// # Errors
///
/// The I/O error.
pub fn remove_renditions(cache: &Path, id: &str) -> io::Result<bool> {
    match rendition_directory(cache, id) {
        Some(directory) => remove_tree(&directory),
        None => Ok(false),
    }
}

/// Deletes every thumbnail of product `id` (`thumbnails/<first two characters>/<id>-<size>.png`,
/// whatever the size), for a product that was removed (task 171). Returns how many were deleted.
///
/// # Errors
///
/// The I/O error of a deletion.
pub fn remove_thumbnails(cache: &Path, id: &str) -> io::Result<usize> {
    if !is_product_id(id) {
        return Ok(0);
    }
    let Ok(entries) = fs::read_dir(cache.join(THUMBNAILS_DIR).join(&id[..2])) else {
        return Ok(0);
    };
    let prefix = format!("{id}-");
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
        if is_file && name.starts_with(&prefix) && name.ends_with(".png") {
            fs::remove_file(entry.path())?;
            removed += 1;
        }
    }
    Ok(removed)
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
    swr_core::permissions::create_data_dirs(parent)?;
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
    read_bounded(path, MAX_READ_BYTES)
}

/// Reads a display rendition (a full-size image can be larger than any other cache file); `None`
/// when it does not exist, is not a file or is over [`MAX_DISPLAY_READ_BYTES`].
#[must_use]
pub fn read_display(path: &Path) -> Option<Vec<u8>> {
    read_bounded(path, MAX_DISPLAY_READ_BYTES)
}

fn read_bounded(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > limit {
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
            cache
                .join("thumbnails")
                .join("ab")
                .join(format!("{id}-256.png"))
        );
        for bad in [
            "",
            "../../x",
            &"AB".repeat(16),
            &"a".repeat(31),
            &"a".repeat(33),
        ] {
            assert_eq!(thumbnail_path(cache, bad, 256), None, "{bad}");
        }
    }

    #[test]
    fn a_marked_file_is_found_by_its_hash_and_the_stale_ones_are_deleted() {
        let directory = tempfile::tempdir().unwrap();
        let cache = directory.path();
        let id = "ab".repeat(16);
        let (old, new) = ("0".repeat(16), "1".repeat(16));
        for hash in [&old, &new] {
            assert_eq!(find_marked(cache, &id, hash), None);
            write(&marked_path(cache, &id, hash, "webp").unwrap(), b"x").unwrap();
        }
        write(&display_path(cache, &id, 0).unwrap(), b"x").unwrap();
        assert_eq!(remove_stale_marked(cache, &id, Some(&new)).unwrap(), 1);
        assert_eq!(find_marked(cache, &id, &old), None);
        assert_eq!(
            find_marked(cache, &id, &new),
            marked_path(cache, &id, &new, "webp")
        );
        assert!(display_path(cache, &id, 0).unwrap().is_file());
        // A name made of anything but a hash and a known format has no path.
        for (hash, extension) in [("../../x", "png"), ("", "png"), (new.as_str(), "exe")] {
            assert_eq!(marked_path(cache, &id, hash, extension), None);
        }
        assert_eq!(marked_path(cache, "../x", &new, "png"), None);
        // The renditions of a removed or changed product take its marked files with them.
        remove_renditions(cache, &id).unwrap();
        assert_eq!(find_marked(cache, &id, &new), None);
    }

    #[test]
    fn a_partial_display_is_named_after_its_coverage_and_the_stale_ones_are_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path();
        let id = "d5".repeat(16);
        let old = partial_display_path(cache, &id, 2048, "0000000a").unwrap();
        let new = partial_display_path(cache, &id, 2048, "0000000b").unwrap();
        let full = partial_display_path(cache, &id, 0, "0000000b").unwrap();
        assert!(old.starts_with(rendition_directory(cache, &id).unwrap()));
        assert_ne!(old, new);
        assert!(full.ends_with("display-partial-full-0000000b.png"));
        for path in [&old, &new, &full] {
            write(path, b"x").unwrap();
        }
        let plain = display_path(cache, &id, 2048).unwrap();
        write(&plain, b"y").unwrap();
        remove_stale_partial_displays(cache, &id, "0000000b").unwrap();
        assert!(
            !old.exists() && new.exists() && full.exists(),
            "only the named coverage stays"
        );
        assert!(
            plain.exists(),
            "the plain display rendition is not a partial one"
        );
        // A token that is not hexadecimal, and an identifier that is not one, name nothing.
        assert_eq!(partial_display_path(cache, &id, 0, "../x"), None);
        assert_eq!(partial_display_path(cache, &id, 0, ""), None);
        assert_eq!(partial_display_path(cache, "nope", 0, "0a"), None);
    }

    #[test]
    fn rendition_paths_stay_under_the_directory_of_the_product_and_are_removed_with_it() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path();
        let id = "c4".repeat(16);
        let base = cache.join("renditions").join("c4").join(&id);
        assert_eq!(rendition_directory(cache, &id).unwrap(), base);
        assert_eq!(
            preview_path(cache, &id, 2048, 85).unwrap(),
            base.join("preview-2048-q85.jpg")
        );
        assert_eq!(
            display_path(cache, &id, 0).unwrap(),
            base.join("display-full.png")
        );
        assert_eq!(
            display_path(cache, &id, 2048).unwrap(),
            base.join("display-2048.png")
        );
        assert_eq!(display_path(cache, "../x", 0), None);
        assert_eq!(
            tiles_manifest_path(cache, &id).unwrap(),
            base.join("tiles").join("manifest.json")
        );
        assert_eq!(
            tile_path(cache, &id, 3, 10, 7).unwrap(),
            base.join("tiles").join("3").join("10_7.jpg")
        );
        for bad in ["", "../../x", &"C4".repeat(16), &"a".repeat(31)] {
            assert_eq!(rendition_directory(cache, bad), None, "{bad}");
            assert_eq!(tile_path(cache, bad, 0, 0, 0), None, "{bad}");
            assert!(!remove_renditions(cache, bad).unwrap());
        }
        // Nothing to remove is not an error.
        assert!(!remove_tiles(cache, &id).unwrap());
        let preview = preview_path(cache, &id, 2048, 85).unwrap();
        write(&preview, b"preview").unwrap();
        write(&tile_path(cache, &id, 0, 0, 0).unwrap(), b"tile").unwrap();
        write(&tiles_manifest_path(cache, &id).unwrap(), b"{}").unwrap();
        // The tiles go and the preview stays; then everything of the product goes.
        assert!(remove_tiles(cache, &id).unwrap());
        assert!(!base.join("tiles").exists());
        assert_eq!(read(&preview).as_deref(), Some(&b"preview"[..]));
        assert!(remove_renditions(cache, &id).unwrap());
        assert!(!base.exists());
        assert!(
            cache.join("renditions").join("c4").exists(),
            "only the product's own directory"
        );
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
