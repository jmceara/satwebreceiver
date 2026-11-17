// SPDX-License-Identifier: GPL-3.0-or-later

//! `images` section: the thumbnails of the image gallery (task 089) and the renditions of an image
//! (task 219: the preview and the zoom tiles). More options join it with the tasks that implement
//! them (enhancement).

use serde::Serialize;

/// Default length of the longer side of a thumbnail, in pixels.
pub const DEFAULT_THUMBNAIL_SIZE: u32 = 256;
/// Smallest accepted thumbnail size, in pixels.
pub const MIN_THUMBNAIL_SIZE: u32 = 64;
/// Largest accepted thumbnail size, in pixels.
pub const MAX_THUMBNAIL_SIZE: u32 = 1024;

/// Default length of the longest side of a preview, in pixels.
pub const DEFAULT_PREVIEW_MAX_SIDE: u32 = 2048;
/// Smallest accepted preview side, in pixels.
pub const MIN_PREVIEW_MAX_SIDE: u32 = 512;
/// Largest accepted preview side, in pixels.
pub const MAX_PREVIEW_MAX_SIDE: u32 = 4096;
/// Default side of a zoom tile, in pixels.
pub const DEFAULT_TILE_SIZE: u32 = 512;
/// The accepted tile sizes, in pixels.
pub const TILE_SIZES: [u32; 2] = [256, 512];
/// Default JPEG quality of the renditions.
pub const DEFAULT_JPEG_QUALITY: u8 = 85;
/// Lowest accepted JPEG quality.
pub const MIN_JPEG_QUALITY: u8 = 50;
/// Highest accepted JPEG quality.
pub const MAX_JPEG_QUALITY: u8 = 95;
/// Default number of days the zoom tiles of a product are kept after their last request.
pub const DEFAULT_TILES_KEEP_DAYS: u32 = 7;
/// Fewest accepted days.
pub const MIN_TILES_KEEP_DAYS: u32 = 1;
/// Most accepted days.
pub const MAX_TILES_KEEP_DAYS: u32 = 365;

/// Default most frames an image animation loads (task 221).
pub const DEFAULT_ANIMATION_MAX_FRAMES: u32 = 96;
/// Fewest accepted frames.
pub const MIN_ANIMATION_MAX_FRAMES: u32 = 10;
/// Most accepted frames.
pub const MAX_ANIMATION_MAX_FRAMES: u32 = 300;

/// `images` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Images {
    /// Length of the longer side of a gallery thumbnail, in pixels; the other side keeps the
    /// proportion of the image.
    pub thumbnail_size: u32,
    /// Length of the longest side of the preview of an image, in pixels; an image that is not
    /// larger has a preview of its own size and no zoom tiles.
    pub preview_max_side: u32,
    /// Side of a zoom tile, in pixels: one of [`TILE_SIZES`].
    pub tile_size: u32,
    /// JPEG quality of the preview and of the zoom tiles.
    pub jpeg_quality: u8,
    /// Days the zoom tiles of a product are kept after they were last asked for.
    pub tiles_keep_days: u32,
    /// Most frames the series of an image animation returns; the newest ones when more match.
    pub animation_max_frames: u32,
}

impl Default for Images {
    fn default() -> Self {
        Self {
            thumbnail_size: DEFAULT_THUMBNAIL_SIZE,
            preview_max_side: DEFAULT_PREVIEW_MAX_SIDE,
            tile_size: DEFAULT_TILE_SIZE,
            jpeg_quality: DEFAULT_JPEG_QUALITY,
            tiles_keep_days: DEFAULT_TILES_KEEP_DAYS,
            animation_max_frames: DEFAULT_ANIMATION_MAX_FRAMES,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_written_with_its_keys_and_inside_the_limits() {
        assert_eq!(
            serde_json::to_value(Images::default()).unwrap(),
            serde_json::json!({
                "thumbnailSize": 256,
                "previewMaxSide": 2048,
                "tileSize": 512,
                "jpegQuality": 85,
                "tilesKeepDays": 7,
                "animationMaxFrames": 96
            })
        );
        assert!(
            (MIN_ANIMATION_MAX_FRAMES..=MAX_ANIMATION_MAX_FRAMES).contains(&DEFAULT_ANIMATION_MAX_FRAMES)
        );
        assert!((MIN_THUMBNAIL_SIZE..=MAX_THUMBNAIL_SIZE).contains(&DEFAULT_THUMBNAIL_SIZE));
        assert!((MIN_PREVIEW_MAX_SIDE..=MAX_PREVIEW_MAX_SIDE).contains(&DEFAULT_PREVIEW_MAX_SIDE));
        assert!((MIN_JPEG_QUALITY..=MAX_JPEG_QUALITY).contains(&DEFAULT_JPEG_QUALITY));
        assert!((MIN_TILES_KEEP_DAYS..=MAX_TILES_KEEP_DAYS).contains(&DEFAULT_TILES_KEEP_DAYS));
        assert!(TILE_SIZES.contains(&DEFAULT_TILE_SIZE));
    }
}
