// SPDX-License-Identifier: GPL-3.0-or-later

//! `images` section (task 089): the thumbnails of the image gallery. More options join it with the
//! tasks that implement them (renditions, tiles, enhancement).

use serde::Serialize;

/// Default length of the longer side of a thumbnail, in pixels.
pub const DEFAULT_THUMBNAIL_SIZE: u32 = 256;
/// Smallest accepted thumbnail size, in pixels.
pub const MIN_THUMBNAIL_SIZE: u32 = 64;
/// Largest accepted thumbnail size, in pixels.
pub const MAX_THUMBNAIL_SIZE: u32 = 1024;

/// `images` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Images {
    /// Length of the longer side of a gallery thumbnail, in pixels; the other side keeps the
    /// proportion of the image.
    pub thumbnail_size: u32,
}

impl Default for Images {
    fn default() -> Self {
        Self {
            thumbnail_size: DEFAULT_THUMBNAIL_SIZE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_written_with_its_key_and_inside_the_limits() {
        assert_eq!(
            serde_json::to_value(Images::default()).unwrap(),
            serde_json::json!({ "thumbnailSize": 256 })
        );
        assert!((MIN_THUMBNAIL_SIZE..=MAX_THUMBNAIL_SIZE).contains(&DEFAULT_THUMBNAIL_SIZE));
    }
}
