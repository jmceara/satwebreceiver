// SPDX-License-Identifier: GPL-3.0-or-later

//! Export of products (task 095): the files an operator can download, found by product and version
//! identifier only, never by a path.
//!
//! A product has one **original**, the file as it was received and stored, and zero or more
//! **derived versions**: the files of the store whose parent is the original (the versions the
//! enhancement of Phase 10 creates, which appear here without a change) and the display rendition
//! of task 090 when it is in the cache. Nothing is converted or regenerated here: a derived version
//! is only ever an existing file, and a missing original is reported, never rebuilt.
//!
//! Every read goes through [`swr_storage::read`]: the file is opened read-only from the directory
//! of its area, by the relative path of its reference.

use std::time::SystemTime;

use swr_storage::Area;
use swr_storage::files::FileReference;
use swr_storage::index::{IndexEntry, IndexedProduct};
use swr_storage::layout::utc_timestamp;
use swr_storage::read::{ReadError, StoredFile};

use crate::manager::ImageIndex;

/// The identifier of the display rendition among the derived versions of a product.
pub const DISPLAY_VERSION: &str = "display";
/// The kind the display rendition is listed with.
pub const DISPLAY_KIND: &str = "display-rendition";
/// The label of the original in file names and in the interface.
pub const ORIGINAL_LABEL: &str = "original";

/// The label of the file of `product` when it is downloaded as the file of its own row: `original`
/// for a received product, `derived-<kind>` for a derived version listed in the gallery (task 096),
/// so a derived version never carries the name of an original.
#[must_use]
pub fn label_of(product: &IndexedProduct) -> String {
    if product.parent_id.is_some() {
        format!("derived-{}", product.entry.product_type)
    } else {
        ORIGINAL_LABEL.to_owned()
    }
}
/// Longest part of a download file name, in characters.
const MAX_PART: usize = 48;

/// Whether `id` names a derived version: the display rendition, or a stored file (32 lowercase
/// hexadecimal characters).
#[must_use]
pub fn is_version_id(id: &str) -> bool {
    id == DISPLAY_VERSION
        || (id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

/// One derived version of a product.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DerivedVersion {
    /// The identifier: [`DISPLAY_VERSION`] or the identifier of the stored file.
    pub id: String,
    /// What it is (`display-rendition`, or the product type of a stored file).
    pub kind: String,
    /// The format, from the extension of the file.
    pub format: Option<String>,
    /// Width in pixels, when the format says it.
    pub width: Option<u32>,
    /// Height in pixels, when the format says it.
    pub height: Option<u32>,
    /// Size in octets.
    pub size: u64,
    /// When it was created.
    pub created_at: SystemTime,
    /// The stored SHA-256, when the store holds one (the renditions of the cache have none).
    pub checksum: Option<String>,
    /// Whether the file is on disk now.
    pub available: bool,
}

/// Why a file could not be opened for export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportError {
    /// The product has no such version.
    NoSuchVersion,
    /// The reference exists and its file does not: the index and the disk disagree.
    Missing,
    /// The file cannot be read.
    Unreadable,
}

/// A file opened for export, with what the answer says about it.
#[derive(Debug)]
pub struct Export {
    /// The open file.
    pub file: StoredFile,
    /// The media type, fixed by the server from the format.
    pub content_type: &'static str,
    /// The stored SHA-256, when there is one.
    pub checksum: Option<String>,
    /// The name the file is offered under.
    pub file_name: String,
    /// `original`, or `derived-<kind>`.
    pub label: String,
}

/// The media type of a format: a fixed set, never taken from the file.
#[must_use]
pub fn content_type_of(format: &str) -> &'static str {
    match format {
        "png" => "image/png",
        "webp" => "image/webp",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "mp4" => "video/mp4",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// `text` with every character outside `A-Z a-z 0-9 - _` replaced, runs collapsed, the ends
/// trimmed and the length limited; empty when nothing is left.
fn safe_part(text: &str) -> String {
    let mut out = String::new();
    let mut last_separator = true;
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || c == '-' {
            out.push(c);
            last_separator = false;
        } else if !last_separator {
            out.push('_');
            last_separator = true;
        }
        if out.len() >= MAX_PART {
            break;
        }
    }
    out.trim_matches(|c| c == '_' || c == '-').to_owned()
}

/// The extension of a format: letters and digits only, at most 8, `bin` when nothing is left.
fn safe_extension(format: Option<&str>) -> String {
    let extension: String = format
        .unwrap_or("")
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(8)
        .collect::<String>()
        .to_ascii_lowercase();
    if extension.is_empty() {
        "bin".to_owned()
    } else {
        extension
    }
}

/// The name a file is offered under: `<satellite>_<type>_<channel>_<UTC time>_<label>.<ext>`, each
/// part from the index attributes with every character outside `A-Z a-z 0-9 -` replaced (a part
/// that is empty or unknown is left out). `label` is `original` or `derived-<kind>`; it is
/// sanitized the same way, so a derived version never carries the name of the original.
#[must_use]
pub fn file_name(entry: &IndexEntry, label: &str, format: Option<&str>) -> String {
    let stamp: String = utc_timestamp(entry.product_time)
        .chars()
        .filter(|c| *c != '-' && *c != ':')
        .collect();
    let mut parts: Vec<String> = [
        entry.satellite.as_deref(),
        Some(entry.product_type.as_str()),
        entry.channel.as_deref(),
    ]
    .into_iter()
    .flatten()
    .map(safe_part)
    .filter(|part| !part.is_empty())
    .collect();
    parts.push(stamp);
    let label = safe_part(label);
    parts.push(if label.is_empty() {
        "file".to_owned()
    } else {
        label
    });
    format!("{}.{}", parts.join("_"), safe_extension(format))
}

/// The width and height a PNG says in its header, when `head` is one.
fn png_size(head: &[u8]) -> Option<(u32, u32)> {
    if head.len() < 24 || !head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return None;
    }
    let word = |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
    Some((word(16), word(20)))
}

fn extension_of(path: &str) -> Option<String> {
    let name = path.rsplit('/').next()?;
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty() && !extension.is_empty()).then(|| extension.to_ascii_lowercase())
}

impl ImageIndex {
    fn directory_of(&self, area: Area) -> std::path::PathBuf {
        (self.shared.directories)(area)
    }

    fn read_error(error: ReadError) -> ExportError {
        match error {
            ReadError::Missing | ReadError::Invalid => ExportError::Missing,
            ReadError::Unreadable => ExportError::Unreadable,
        }
    }

    /// Opens the original of `product` for reading. Meant for a thread that may block.
    ///
    /// # Errors
    ///
    /// [`ExportError::Missing`] when the file is not on disk, [`ExportError::Unreadable`].
    pub fn open_original(&self, product: &IndexedProduct) -> Result<Export, ExportError> {
        let file = StoredFile::open(&self.directory_of(product.area), &product.path)
            .map_err(Self::read_error)?;
        let format = product
            .entry
            .format
            .clone()
            .or_else(|| extension_of(&product.path));
        Ok(Export {
            file,
            content_type: content_type_of(format.as_deref().unwrap_or("")),
            checksum: Some(product.checksum.clone()),
            file_name: file_name(&product.entry, &label_of(product), format.as_deref()),
            label: label_of(product),
        })
    }

    /// Describes a stored derived file (the files whose parent is the original), checking that it
    /// is on disk. Meant for a thread that may block.
    #[must_use]
    pub fn describe_stored(&self, id: &str, reference: &FileReference) -> DerivedVersion {
        let opened = StoredFile::open(&self.directory_of(reference.area), &reference.path);
        let (width, height, available) = match opened {
            Ok(mut file) => {
                let size = file.head(24).ok().as_deref().and_then(png_size);
                (size.map(|s| s.0), size.map(|s| s.1), true)
            }
            Err(_) => (None, None, false),
        };
        DerivedVersion {
            id: id.to_owned(),
            kind: reference.product_type.clone(),
            format: extension_of(&reference.path),
            width,
            height,
            size: reference.size,
            created_at: reference.stored_at,
            checksum: Some(reference.checksum.clone()),
            available,
        }
    }

    /// The display rendition of `product` when it is in the cache (task 090). It is listed only
    /// once it exists: listing never asks for one to be made. Meant for a thread that may block.
    #[must_use]
    pub fn display_version(&self, product: &IndexedProduct) -> Option<DerivedVersion> {
        let cache = self.directory_of(Area::Cache);
        let path = swr_storage::cache::display_path(&cache, &product.entry.id, 0)?;
        let metadata = std::fs::metadata(&path)
            .ok()
            .filter(std::fs::Metadata::is_file)?;
        let (width, height) = StoredFile::open(path.parent()?, path.file_name()?.to_str()?)
            .ok()
            .and_then(|mut file| file.head(24).ok())
            .as_deref()
            .and_then(png_size)
            .unzip();
        Some(DerivedVersion {
            id: DISPLAY_VERSION.to_owned(),
            kind: DISPLAY_KIND.to_owned(),
            format: Some("png".to_owned()),
            width,
            height,
            size: metadata.len(),
            created_at: metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            checksum: None,
            available: true,
        })
    }

    /// Opens the display rendition of `product` for reading; its SHA-256 is computed from the
    /// file (the cache keeps none). Meant for a thread that may block.
    ///
    /// # Errors
    ///
    /// [`ExportError::NoSuchVersion`] when it is not in the cache.
    pub fn open_display(&self, product: &IndexedProduct) -> Result<Export, ExportError> {
        let cache = self.directory_of(Area::Cache);
        let path = swr_storage::cache::display_path(&cache, &product.entry.id, 0)
            .ok_or(ExportError::NoSuchVersion)?;
        let directory = path.parent().ok_or(ExportError::NoSuchVersion)?;
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(ExportError::NoSuchVersion)?;
        let mut file = StoredFile::open(directory, name).map_err(|error| match error {
            ReadError::Missing | ReadError::Invalid => ExportError::NoSuchVersion,
            ReadError::Unreadable => ExportError::Unreadable,
        })?;
        let checksum = file.checksum().map_err(|_| ExportError::Unreadable)?;
        let label = format!("derived-{DISPLAY_KIND}");
        Ok(Export {
            file,
            content_type: content_type_of("png"),
            checksum: Some(checksum),
            file_name: file_name(&product.entry, &label, Some("png")),
            label,
        })
    }

    /// Opens a stored derived file for reading. The caller has checked that `reference` is a
    /// derived version of `product`. Meant for a thread that may block.
    ///
    /// # Errors
    ///
    /// [`ExportError::Missing`] when the file is not on disk, [`ExportError::Unreadable`].
    pub fn open_stored_version(
        &self,
        product: &IndexedProduct,
        reference: &FileReference,
    ) -> Result<Export, ExportError> {
        let file = StoredFile::open(&self.directory_of(reference.area), &reference.path)
            .map_err(Self::read_error)?;
        let format = extension_of(&reference.path);
        let label = format!("derived-{}", reference.product_type);
        Ok(Export {
            file,
            content_type: content_type_of(format.as_deref().unwrap_or("")),
            checksum: Some(reference.checksum.clone()),
            file_name: file_name(&product.entry, &label, format.as_deref()),
            label,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swr_storage::index::{Media, ReceptionStatus};

    fn entry(satellite: Option<&str>, channel: Option<&str>) -> IndexEntry {
        IndexEntry {
            id: "a".repeat(32),
            satellite: satellite.map(str::to_owned),
            channel: channel.map(str::to_owned),
            region: None,
            product_type: "image-abi".to_owned(),
            format: Some("png".to_owned()),
            status: ReceptionStatus::Complete,
            media: Media::Image,
            product_time: SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000),
            time_from_reception: false,
            width: None,
            height: None,
            bit_depth: None,
            reception: None,
            indexed_at: SystemTime::UNIX_EPOCH,
            rule: None,
            title: None,
        }
    }

    #[test]
    fn the_name_follows_the_pattern() {
        assert_eq!(
            file_name(
                &entry(Some("goes-19"), Some("C13")),
                "original",
                Some("png")
            ),
            "goes-19_image-abi_C13_20231114T221320Z_original.png"
        );
        assert_eq!(
            file_name(&entry(None, None), "derived-display-rendition", Some("png")),
            "image-abi_20231114T221320Z_derived-display-rendition.png"
        );
    }

    #[test]
    fn hostile_attributes_leave_only_safe_characters() {
        let name = file_name(
            &entry(
                Some("../../etc/passwd\r\nSet-Cookie: x=1"),
                Some("C\"13\\;\0é"),
            ),
            "original",
            Some("p/n\"g\n"),
        );
        assert!(
            name.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.'),
            "{name}"
        );
        assert!(!name.contains(".."), "{name}");
        assert!(name.ends_with("_original.png"), "{name}");
        let long = file_name(
            &entry(Some(&"x".repeat(500)), None),
            "original",
            Some("png"),
        );
        assert!(long.len() < 120, "{long}");
        assert_eq!(
            file_name(&entry(None, None), "original", Some("../")),
            "image-abi_20231114T221320Z_original.bin"
        );
    }

    #[test]
    fn a_derived_label_is_never_the_original_label() {
        let entry = entry(Some("goes-19"), None);
        assert_ne!(
            file_name(&entry, "original", Some("png")),
            file_name(&entry, "derived-enhanced", Some("png"))
        );
    }

    #[test]
    fn version_identifiers_are_the_display_token_or_a_file_identifier() {
        assert!(is_version_id("display"));
        assert!(is_version_id(&"0".repeat(32)));
        for bad in [
            "",
            "../x",
            "Display",
            &"A".repeat(32),
            &"0".repeat(31),
            "original",
        ] {
            assert!(!is_version_id(bad), "{bad}");
        }
    }

    #[test]
    fn content_types_are_fixed_per_format() {
        assert_eq!(content_type_of("png"), "image/png");
        assert_eq!(content_type_of("lrit"), "application/octet-stream");
        assert_eq!(content_type_of("html"), "application/octet-stream");
    }
}
