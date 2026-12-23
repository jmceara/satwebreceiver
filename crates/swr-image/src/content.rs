// SPDX-License-Identifier: GPL-3.0-or-later

//! The image content of the viewer (task 090): a browser-displayable picture of a product.
//!
//! When the stored original is a PNG, GIF or JPEG a browser shows faithfully (a PNG of at most
//! 8 bits), it is sent **as stored**. Otherwise (a deeper PNG, whose 10-bit samples would look
//! black in a browser, or a size reduction the caller asked for) a **display rendition** is made
//! once by the rendition worker, written to the regenerable cache and sent: an 8-bit grayscale PNG
//! of the same pixels, reduced only as far as the display format or the asked size requires. The
//! original is only read. A rendition is always identified as one ([`Variant`]), with the original
//! dimensions and depth left in the product information; it is never presented as the original.

use std::fs::File;
use std::io::Read;

use crate::coverage::Coverage;
use swr_storage::Area;
use swr_storage::cache;
use swr_storage::index::{IndexEntry, IndexedProduct, Media};

use crate::rendition::{Lookup, RenditionError};
use crate::thumbnails::{Kind, MAX_ORIGINAL_BYTES};

/// The longest sides a caller may ask a display rendition for, in pixels: nothing else is accepted,
/// so the cache cannot grow with arbitrary requests.
pub const DISPLAY_SIDES: [u32; 3] = [1024, 2048, 4096];

/// What the viewer is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// The file as stored.
    Original,
    /// A display rendition made from the original.
    Display,
    /// A display rendition with the lines that were never received transparent (task 094).
    Partial,
}

impl Variant {
    /// Stable name, for the `X-Image-Variant` header.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Original => "original",
            Self::Display => "display-rendition",
            Self::Partial => "partial-rendition",
        }
    }
}

/// What a request for the content of a product is answered with, decided from the index alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentPlan {
    /// The file as stored.
    Original,
    /// A display rendition with this longest side (`0`: not reduced).
    Display {
        /// Longest side in pixels, `0` for the full size.
        max_side: u32,
    },
    /// The display rendition of an image some of whose lines were never received (task 094):
    /// grayscale with alpha, transparent where nothing was received, made from the coverage
    /// `token` names ([`Coverage::token_value`]).
    Partial {
        /// Longest side in pixels, `0` for the full size.
        max_side: u32,
        /// The coverage the rendition is made from.
        token: u32,
    },
}

impl ContentPlan {
    /// The plan for `entry`, or `None` when it is not an image. `max_side` is the longest side the
    /// caller asked for, one of [`DISPLAY_SIDES`] (validated by the caller); an image that is not
    /// larger is sent as it is.
    #[must_use]
    pub fn of(entry: &IndexEntry, max_side: Option<u32>) -> Option<Self> {
        if entry.media != Media::Image {
            return None;
        }
        let longest = match (entry.width, entry.height) {
            (Some(width), Some(height)) => Some(width.max(height)),
            _ => None,
        };
        let reduce = max_side.filter(|side| longest.is_none_or(|longest| longest > *side));
        let faithful = displayable_format(entry) && entry.bit_depth.is_none_or(|depth| depth <= 8);
        Some(match reduce {
            None if faithful => Self::Original,
            _ => Self::Display {
                max_side: reduce.unwrap_or(0),
            },
        })
    }

    /// The plan for `entry` knowing its `coverage`: an image whose coverage is known and has
    /// missing lines is shown as a partial rendition (the fill the producer put in the missing
    /// lines is never sent as image data), any other as [`ContentPlan::of`] decides.
    #[must_use]
    pub fn of_covered(
        entry: &IndexEntry,
        max_side: Option<u32>,
        coverage: &Coverage,
    ) -> Option<Self> {
        let plan = Self::of(entry, max_side)?;
        if !coverage.is_partial() || coverage.height != entry.height {
            return Some(plan);
        }
        let max_side = match plan {
            Self::Display { max_side } | Self::Partial { max_side, .. } => max_side,
            Self::Original => 0,
        };
        Some(Self::Partial {
            max_side,
            token: coverage.token_value(),
        })
    }

    /// The part of an `ETag` that names the variant.
    #[must_use]
    pub fn tag(self) -> String {
        match self {
            Self::Original => "original".to_owned(),
            Self::Display { max_side: 0 } => "display-full".to_owned(),
            Self::Display { max_side } => format!("display-{max_side}"),
            Self::Partial { max_side: 0, token } => format!("partial-full-{token:08x}"),
            Self::Partial { max_side, token } => format!("partial-{max_side}-{token:08x}"),
        }
    }
}

fn displayable_format(entry: &IndexEntry) -> bool {
    matches!(
        entry.format.as_deref(),
        Some("png" | "webp" | "gif" | "jpg" | "jpeg")
    )
}

/// The content of a product.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Content {
    /// The file.
    pub bytes: Vec<u8>,
    /// The media type, fixed by the server from the content (never from a name).
    pub content_type: &'static str,
    /// The original or its display rendition.
    pub variant: Variant,
}

/// The media type of a PNG, WebP (a compacted original, task 223), GIF or JPEG, from its first
/// octets.
fn media_type(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if crate::compaction::is_webp(head) {
        Some("image/webp")
    } else if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else {
        None
    }
}

impl crate::ImageIndex {
    /// The content `plan` describes for `product`: the original as stored, or the display
    /// rendition, or why there is none yet. A rendition that is not in the cache is queued. This
    /// reads files and is meant for a thread that may block.
    #[must_use]
    pub fn content(&self, product: &IndexedProduct, plan: ContentPlan) -> Lookup<Content> {
        if product.entry.media != Media::Image {
            return Lookup::NotAnImage;
        }
        match plan {
            ContentPlan::Original => self.original(product),
            ContentPlan::Partial { max_side, token } => {
                let id = &product.entry.id;
                let directory = (self.shared.directories)(Area::Cache);
                if let Some(bytes) =
                    cache::partial_display_path(&directory, id, max_side, &format!("{token:08x}"))
                        .and_then(|path| cache::read_display(&path))
                {
                    return Lookup::Ready(Content {
                        bytes,
                        content_type: "image/png",
                        variant: Variant::Partial,
                    });
                }
                let kind = Kind::PartialDisplay(max_side);
                if let Some(reason) = self.shared.thumbnails.failure_of(id, kind) {
                    return Lookup::Unavailable(reason);
                }
                self.shared.thumbnails.enqueue(id, kind);
                Lookup::Pending
            }
            ContentPlan::Display { max_side } => {
                let id = &product.entry.id;
                let directory = (self.shared.directories)(Area::Cache);
                if let Some(bytes) = cache::display_path(&directory, id, max_side)
                    .and_then(|path| cache::read_display(&path))
                {
                    return Lookup::Ready(Content {
                        bytes,
                        content_type: "image/png",
                        variant: Variant::Display,
                    });
                }
                let kind = Kind::Display(max_side);
                if let Some(reason) = self.shared.thumbnails.failure_of(id, kind) {
                    // A picture this version cannot decode (colour, interlaced) but a browser can
                    // show is sent as stored, and said to be so; a reduction cannot be made.
                    if max_side == 0
                        && reason == RenditionError::Unsupported.reason()
                        && displayable_format(&product.entry)
                    {
                        return self.original(product);
                    }
                    return Lookup::Unavailable(reason);
                }
                self.shared.thumbnails.enqueue(id, kind);
                Lookup::Pending
            }
        }
    }

    fn original(&self, product: &IndexedProduct) -> Lookup<Content> {
        const UNREADABLE: &str = "the original cannot be read";
        let path = (self.shared.directories)(product.area).join(&product.path);
        let Ok(file) = File::open(path) else {
            return Lookup::Unavailable(UNREADABLE);
        };
        let mut bytes = Vec::new();
        if file
            .take(MAX_ORIGINAL_BYTES + 1)
            .read_to_end(&mut bytes)
            .is_err()
        {
            return Lookup::Unavailable(UNREADABLE);
        }
        if bytes.len() as u64 > MAX_ORIGINAL_BYTES {
            return Lookup::Unavailable(RenditionError::TooLarge.reason());
        }
        match media_type(&bytes) {
            Some(content_type) => Lookup::Ready(Content {
                bytes,
                content_type,
                variant: Variant::Original,
            }),
            None => Lookup::Unavailable("the original is not a PNG, WebP, GIF or JPEG image"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swr_storage::index::ReceptionStatus;

    fn entry(
        format: Option<&str>,
        depth: Option<u32>,
        side: Option<u32>,
        media: Media,
    ) -> IndexEntry {
        IndexEntry {
            id: "a".repeat(32),
            satellite: None,
            channel: None,
            region: None,
            product_type: "image".to_owned(),
            format: format.map(str::to_owned),
            status: ReceptionStatus::Complete,
            media,
            product_time: std::time::SystemTime::UNIX_EPOCH,
            time_from_reception: false,
            width: side,
            height: side,
            bit_depth: depth,
            reception: None,
            indexed_at: std::time::SystemTime::UNIX_EPOCH,
            rule: None,
            title: None,
        }
    }

    #[test]
    fn a_displayable_original_is_sent_as_stored_and_the_rest_gets_a_display_rendition() {
        let plan = |e: &IndexEntry, side| ContentPlan::of(e, side);
        let png8 = entry(Some("png"), Some(8), Some(3000), Media::Image);
        assert_eq!(plan(&png8, None), Some(ContentPlan::Original));
        let gif = entry(Some("gif"), None, None, Media::Image);
        assert_eq!(plan(&gif, None), Some(ContentPlan::Original));
        let png10 = entry(Some("png"), Some(16), Some(3000), Media::Image);
        assert_eq!(
            plan(&png10, None),
            Some(ContentPlan::Display { max_side: 0 })
        );
        let other = entry(Some("tif"), Some(8), Some(3000), Media::Image);
        assert_eq!(
            plan(&other, None),
            Some(ContentPlan::Display { max_side: 0 })
        );
        // A reduction is made only when the image is larger than the asked side.
        assert_eq!(
            plan(&png8, Some(2048)),
            Some(ContentPlan::Display { max_side: 2048 })
        );
        assert_eq!(plan(&png8, Some(4096)), Some(ContentPlan::Original));
        assert_eq!(
            plan(&png10, Some(4096)),
            Some(ContentPlan::Display { max_side: 0 })
        );
        let text = entry(Some("txt"), None, None, Media::Other);
        assert_eq!(plan(&text, None), None);
    }

    #[test]
    fn the_media_type_comes_from_the_content() {
        assert_eq!(
            media_type(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]),
            Some("image/png")
        );
        assert_eq!(media_type(b"GIF89a.."), Some("image/gif"));
        assert_eq!(media_type(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(media_type(b"<svg onload=alert(1)>"), None);
        assert_eq!(media_type(b""), None);
    }

    #[test]
    fn tags_differ_per_variant() {
        assert_eq!(ContentPlan::Original.tag(), "original");
        assert_eq!(ContentPlan::Display { max_side: 0 }.tag(), "display-full");
        assert_eq!(
            ContentPlan::Display { max_side: 1024 }.tag(),
            "display-1024"
        );
    }
}
