// SPDX-License-Identifier: GPL-3.0-or-later

//! `images` section: the thumbnails of the image gallery (task 089) and the renditions of an image
//! (task 219: the preview and the zoom tiles). More options join it with the tasks that implement
//! them (enhancement).

use std::collections::BTreeMap;

use serde::Serialize;

use super::enhancement::{EnhancementRule, default_rules, default_rules_following};
use super::public_gallery::PublicGallery;
use super::watermark::Watermark;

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

/// Default largest exported animation file, in MiB (task 222).
pub const DEFAULT_ANIMATION_MAX_EXPORT_MIB: u32 = 200;
/// Smallest accepted size, in MiB.
pub const MIN_ANIMATION_MAX_EXPORT_MIB: u32 = 1;
/// Largest accepted size, in MiB.
pub const MAX_ANIMATION_MAX_EXPORT_MIB: u32 = 2048;
/// Most octets of the path of the `ffmpeg` program.
pub const MAX_FFMPEG_PATH_BYTES: usize = 4096;

/// Default minutes the easy mode waits for the second channel of a scan (task 252).
pub const DEFAULT_COLOUR_WAIT_MINUTES: u32 = 5;
/// Fewest accepted minutes.
pub const MIN_COLOUR_WAIT_MINUTES: u32 = 1;
/// Most accepted minutes.
pub const MAX_COLOUR_WAIT_MINUTES: u32 = 60;

/// Default floor, in percent of the segments received, below which an incomplete image is discarded
/// when `discardIncomplete` is on (task 256): 100 keeps only images that arrived whole.
pub const DEFAULT_MINIMUM_COMPLETE_PERCENT: u8 = 100;
/// Smallest accepted floor, in percent.
pub const MIN_MINIMUM_COMPLETE_PERCENT: u8 = 1;
/// Largest accepted floor, in percent.
pub const MAX_MINIMUM_COMPLETE_PERCENT: u8 = 100;

/// `images` section.
// The easy mode switches (task 252) are independent options of a flat section.
#[allow(clippy::struct_excessive_bools)]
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
    /// Task 222: the absolute path of an external `ffmpeg` program that makes the MP4 export;
    /// empty (the default) means none, and MP4 is then `Unsupported`.
    pub animation_ffmpeg_path: String,
    /// Task 222: the largest exported animation file, in MiB; a larger export is aborted.
    pub animation_max_export_mib: u32,
    /// Easy mode (task 252): produce the false colour image (channels 02 and 13 of one scan) by
    /// itself as scans arrive. Off by default.
    pub colour_false_colour: bool,
    /// Easy mode: produce the enhanced infrared images (channels 07, 08, 09, 13, 14 and 15, each
    /// through its Goestools gradient). Off by default.
    pub colour_infrared: bool,
    /// Easy mode: the full disk (`FD`) is a region the colour images are made for.
    pub colour_region_fd: bool,
    /// Easy mode: the first mesoscale region (`M1`).
    pub colour_region_m1: bool,
    /// Easy mode: the second mesoscale region (`M2`).
    pub colour_region_m2: bool,
    /// Minutes the easy mode waits for the second channel of a scan before giving the scan up.
    pub colour_wait_minutes: u32,
    /// Task 256: do not store an image that did not arrive whole. Off by default: an incomplete
    /// image is delivered with its missing parts filled and listed (difference D-07 of the HRIT
    /// compatibility document).
    pub discard_incomplete: bool,
    /// With `discard_incomplete` on: the least share of segments received, in percent, an
    /// incomplete image needs to be kept (1 to 100; 100 keeps complete images only).
    pub minimum_complete_percent: u8,
    /// Task 249: the master switch of the automatic enhanced products ("colour images like
    /// Goestools"). Off by default; without the key it follows the switches of the easy mode.
    pub enhanced_products: bool,
    /// The types of picture the Simple mode shows (task 452). They hide or show only: the rules say
    /// what the station makes.
    pub simple_type_colour: bool,
    /// Shows clouds there.
    pub simple_type_clouds: bool,
    /// Shows moisture in the air there.
    pub simple_type_moisture: bool,
    /// Shows storms there.
    pub simple_type_storms: bool,
    /// Shows sea temperature there.
    pub simple_type_sea_temperature: bool,
    /// Shows ground temperature there.
    pub simple_type_ground_temperature: bool,
    /// Shows cloud height there.
    pub simple_type_cloud_height: bool,
    /// Task 249: the rules of automatic enhanced products, by identifier
    /// (`schema::enhancement`). Without the key, the default set.
    pub enhancement_rules: BTreeMap<String, EnhancementRule>,
    /// Task 274 (ADR-036): the public gallery, off by default.
    pub public_gallery: PublicGallery,
    /// Task 394 (ADR-043): the watermark of the public gallery and the exports, off by default.
    pub watermark: Watermark,
}

impl Images {
    /// The floor of the share of segments an incomplete image must have to be kept, in percent;
    /// `None` when incomplete images are kept whatever they have (`discard_incomplete` off).
    #[must_use]
    pub fn incomplete_floor(&self) -> Option<u8> {
        self.discard_incomplete
            .then_some(self.minimum_complete_percent)
    }

    /// Whether one of the switches of the easy mode of task 252 is on.
    #[must_use]
    pub fn easy_mode_on(&self) -> bool {
        self.colour_false_colour || self.colour_infrared
    }

    /// The default rules as they follow the switches of the easy mode (task 249): what an older
    /// file without `enhancementRules` gets.
    #[must_use]
    pub fn following_rules(&self) -> BTreeMap<String, EnhancementRule> {
        default_rules_following(
            self.colour_false_colour,
            self.colour_infrared,
            [
                self.colour_region_fd,
                self.colour_region_m1,
                self.colour_region_m2,
            ],
            self.colour_wait_minutes,
        )
    }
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
            animation_ffmpeg_path: String::new(),
            animation_max_export_mib: DEFAULT_ANIMATION_MAX_EXPORT_MIB,
            colour_false_colour: false,
            colour_infrared: false,
            colour_region_fd: true,
            colour_region_m1: true,
            colour_region_m2: true,
            colour_wait_minutes: DEFAULT_COLOUR_WAIT_MINUTES,
            discard_incomplete: false,
            minimum_complete_percent: DEFAULT_MINIMUM_COMPLETE_PERCENT,
            enhanced_products: false,
            simple_type_colour: true,
            simple_type_clouds: true,
            simple_type_moisture: true,
            simple_type_storms: false,
            simple_type_sea_temperature: false,
            simple_type_ground_temperature: false,
            simple_type_cloud_height: false,
            enhancement_rules: default_rules(),
            public_gallery: PublicGallery::default(),
            watermark: Watermark::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_written_with_its_keys_and_inside_the_limits() {
        let mut written = serde_json::to_value(Images::default()).unwrap();
        let rules = written
            .as_object_mut()
            .and_then(|map| map.remove("enhancementRules"))
            .unwrap();
        assert_eq!(rules, serde_json::to_value(default_rules()).unwrap());
        let gallery = written
            .as_object_mut()
            .and_then(|map| map.get_mut("publicGallery"))
            .and_then(|gallery| gallery.as_object_mut())
            .and_then(|gallery| gallery.remove("products"))
            .unwrap();
        // The Animations group of the public gallery is selected by default (task 400).
        assert_eq!(gallery.as_array().unwrap().len(), 24);
        let watermark = written
            .as_object_mut()
            .and_then(|map| map.remove("watermark"));
        assert_eq!(watermark, serde_json::to_value(Watermark::default()).ok());
        assert_eq!(
            written,
            serde_json::json!({
                "thumbnailSize": 256,
                "previewMaxSide": 2048,
                "tileSize": 512,
                "jpegQuality": 85,
                "tilesKeepDays": 7,
                "animationMaxFrames": 96,
                "animationFfmpegPath": "",
                "animationMaxExportMib": 200,
                "colourFalseColour": false,
                "colourInfrared": false,
                "colourRegionFd": true,
                "colourRegionM1": true,
                "colourRegionM2": true,
                "colourWaitMinutes": 5,
                "discardIncomplete": false,
                "minimumCompletePercent": 100,
                "enhancedProducts": false,
                "simpleTypeColour": true,
                "simpleTypeClouds": true,
                "simpleTypeMoisture": true,
                "simpleTypeStorms": false,
                "simpleTypeSeaTemperature": false,
                "simpleTypeGroundTemperature": false,
                "simpleTypeCloudHeight": false,
                "publicGallery": {
                    "enabled": false,
                    "title": "",
                    "maxAgeDays": 7,
                    "showStationLocation": false
                }
            })
        );
        assert!(
            (MIN_MINIMUM_COMPLETE_PERCENT..=MAX_MINIMUM_COMPLETE_PERCENT)
                .contains(&DEFAULT_MINIMUM_COMPLETE_PERCENT)
        );
        assert!(
            (MIN_COLOUR_WAIT_MINUTES..=MAX_COLOUR_WAIT_MINUTES)
                .contains(&DEFAULT_COLOUR_WAIT_MINUTES)
        );
        assert!(
            (MIN_ANIMATION_MAX_FRAMES..=MAX_ANIMATION_MAX_FRAMES)
                .contains(&DEFAULT_ANIMATION_MAX_FRAMES)
        );
        assert!(
            (MIN_ANIMATION_MAX_EXPORT_MIB..=MAX_ANIMATION_MAX_EXPORT_MIB)
                .contains(&DEFAULT_ANIMATION_MAX_EXPORT_MIB)
        );
        assert!((MIN_THUMBNAIL_SIZE..=MAX_THUMBNAIL_SIZE).contains(&DEFAULT_THUMBNAIL_SIZE));
        assert!((MIN_PREVIEW_MAX_SIDE..=MAX_PREVIEW_MAX_SIDE).contains(&DEFAULT_PREVIEW_MAX_SIDE));
        assert!((MIN_JPEG_QUALITY..=MAX_JPEG_QUALITY).contains(&DEFAULT_JPEG_QUALITY));
        assert!((MIN_TILES_KEEP_DAYS..=MAX_TILES_KEEP_DAYS).contains(&DEFAULT_TILES_KEEP_DAYS));
        assert!(TILE_SIZES.contains(&DEFAULT_TILE_SIZE));
    }
}
