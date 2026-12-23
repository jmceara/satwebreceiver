// SPDX-License-Identifier: GPL-3.0-or-later

//! The tile pyramid of an image (task 219), for deep zoom. Level `levels - 1` is the image at full
//! resolution; each level below is half the one above (rounded up), down to level 0, the first that
//! fits in one tile. A level is cut in square tiles of the tile size; the tiles of the right and
//! bottom edges are smaller, never padded.
//!
//! The pyramid is built from the top: the tiles of a level are written, then the level is halved
//! into the next one, so the original is decoded once and only two levels are in memory at a time.
//! Every tile is written through the safe write of `swr_storage::cache`, and the manifest last: a
//! manifest on disk means the pyramid is complete, and a pyramid without one is treated as absent
//! and built again.

use std::io;
use std::path::Path;

use swr_storage::cache;

use super::downscale::halve;
use super::encode::tile as encode_tile;
use super::{Image, RenditionError};

/// The format name of the manifest.
pub const MANIFEST_FORMAT: &str = "swr-tiles/1";
/// The encoding name of the tiles: grayscale and RGB images.
pub const TILE_ENCODING: &str = "jpeg";
/// The encoding name of the tiles of an image with an alpha channel (task 251): a JPEG cannot carry
/// one.
pub const TILE_ENCODING_ALPHA: &str = "png";
/// Most levels a pyramid can have (a side of 65 536 pixels in tiles of 1 pixel).
const MAX_LEVELS: u32 = 17;

/// The shape of a pyramid: what follows from the size of the image and the tile size alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    /// Width of the image, in pixels.
    pub width: u32,
    /// Height of the image, in pixels.
    pub height: u32,
    /// Side of a tile, in pixels.
    pub tile_size: u32,
    /// Number of levels; level 0 is the smallest.
    pub levels: u32,
}

impl Geometry {
    /// The pyramid of a `width` by `height` image in tiles of `tile_size`.
    #[must_use]
    pub fn new(width: u32, height: u32, tile_size: u32) -> Self {
        let (width, height, tile_size) = (width.max(1), height.max(1), tile_size.max(1));
        let mut levels = 1;
        let mut side = width.max(height);
        while side > tile_size && levels < MAX_LEVELS {
            side = side.div_ceil(2);
            levels += 1;
        }
        Self {
            width,
            height,
            tile_size,
            levels,
        }
    }

    /// The size of level `z`, in pixels; `None` for a level the pyramid does not have.
    #[must_use]
    pub fn level_size(&self, z: u32) -> Option<(u32, u32)> {
        (z < self.levels).then(|| {
            let divisor = 1_u64 << (self.levels - 1 - z);
            let scale = |side: u32| {
                u32::try_from(u64::from(side).div_ceil(divisor))
                    .unwrap_or(u32::MAX)
                    .max(1)
            };
            (scale(self.width), scale(self.height))
        })
    }

    /// The number of tile columns and rows of level `z`.
    #[must_use]
    pub fn tiles(&self, z: u32) -> Option<(u32, u32)> {
        self.level_size(z)
            .map(|(w, h)| (w.div_ceil(self.tile_size), h.div_ceil(self.tile_size)))
    }

    /// The size of tile `x`, `y` of level `z`, in pixels; `None` for a tile the pyramid does not
    /// have.
    #[must_use]
    pub fn tile_size_at(&self, z: u32, x: u32, y: u32) -> Option<(u32, u32)> {
        let (width, height) = self.level_size(z)?;
        let (columns, rows) = self.tiles(z)?;
        (x < columns && y < rows).then(|| {
            (
                (width - x * self.tile_size).min(self.tile_size),
                (height - y * self.tile_size).min(self.tile_size),
            )
        })
    }

    /// The number of tiles of the whole pyramid.
    #[must_use]
    pub fn tile_count(&self) -> u64 {
        (0..self.levels)
            .filter_map(|z| self.tiles(z))
            .map(|(columns, rows)| u64::from(columns) * u64::from(rows))
            .sum()
    }
}

/// The manifest of a pyramid (`tiles/manifest.json`): what a client needs to ask for tiles, and
/// what tells a pyramid made from another original or with other settings from the current one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// Width of the image, in pixels.
    pub width: u32,
    /// Height of the image, in pixels.
    pub height: u32,
    /// Side of a tile, in pixels.
    pub tile_size: u32,
    /// Number of levels; level 0 is the smallest.
    pub levels: u32,
    /// JPEG quality the tiles were encoded with.
    pub quality: u8,
    /// The tiles have an alpha channel and are PNG files, not JPEG (a colour image with alpha).
    pub alpha: bool,
    /// SHA-256 of the original the pyramid was made from, lowercase hexadecimal.
    pub source_checksum: String,
}

impl Manifest {
    /// The encoding of the tiles, as the manifest names it.
    #[must_use]
    pub fn encoding(&self) -> &'static str {
        if self.alpha {
            TILE_ENCODING_ALPHA
        } else {
            TILE_ENCODING
        }
    }

    /// The shape of the pyramid.
    #[must_use]
    pub fn geometry(&self) -> Geometry {
        Geometry {
            width: self.width,
            height: self.height,
            tile_size: self.tile_size,
            levels: self.levels,
        }
    }

    /// The manifest as the JSON text of its file.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::json!({
            "format": MANIFEST_FORMAT,
            "width": self.width,
            "height": self.height,
            "tileSize": self.tile_size,
            "levels": self.levels,
            "encoding": self.encoding(),
            "quality": self.quality,
            "sourceChecksum": self.source_checksum,
        })
        .to_string()
    }

    /// Reads a manifest file; `None` for anything that is not a manifest of this format whose
    /// numbers describe a pyramid.
    #[must_use]
    pub fn parse(text: &[u8]) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_slice(text).ok()?;
        let number = |name: &str| {
            value
                .get(name)?
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
        };
        if value.get("format")?.as_str()? != MANIFEST_FORMAT {
            return None;
        }
        let alpha = match value.get("encoding")?.as_str()? {
            TILE_ENCODING => false,
            TILE_ENCODING_ALPHA => true,
            _ => return None,
        };
        let manifest = Self {
            width: number("width")?,
            height: number("height")?,
            tile_size: number("tileSize")?,
            levels: number("levels")?,
            quality: u8::try_from(number("quality")?).ok()?,
            alpha,
            source_checksum: value.get("sourceChecksum")?.as_str()?.to_owned(),
        };
        let expected = Geometry::new(manifest.width, manifest.height, manifest.tile_size);
        (manifest.width > 0
            && manifest.height > 0
            && manifest.tile_size > 0
            && manifest.geometry() == expected)
            .then_some(manifest)
    }
}

/// What takes each tile of a build: level, column, row and the JPEG.
pub type TileWriter<'a> = dyn FnMut(u32, u32, u32, &[u8]) -> io::Result<()> + 'a;

/// Why a pyramid was not built.
#[derive(Debug)]
pub enum BuildError {
    /// A tile could not be encoded.
    Rendition(RenditionError),
    /// A tile or the manifest could not be written.
    Write(io::Error),
    /// The build was asked to stop; what was written has no manifest.
    Cancelled,
}

/// Cuts `image` into the tiles of every level, from full resolution down, and hands each one
/// (level, column, row, JPEG) to `write`. `cancelled` is asked before each tile. Returns the shape
/// of the pyramid.
///
/// # Errors
///
/// [`BuildError`]; the tiles already handed to `write` stay where it put them.
pub fn build(
    image: Image,
    tile_size: u32,
    quality: u8,
    write: &mut TileWriter<'_>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Geometry, BuildError> {
    let geometry = Geometry::new(image.width, image.height, tile_size);
    let side = geometry.tile_size as usize;
    let channels = usize::from(image.channels);
    let mut level = image;
    let mut tile = Vec::with_capacity(side * side * channels);
    for z in (0..geometry.levels).rev() {
        let width = level.width as usize;
        let (columns, rows) = geometry.tiles(z).unwrap_or((0, 0));
        for y in 0..rows {
            for x in 0..columns {
                if cancelled() {
                    return Err(BuildError::Cancelled);
                }
                let Some((tile_w, tile_h)) = geometry.tile_size_at(z, x, y) else {
                    continue;
                };
                let (left, top) = (x as usize * side, y as usize * side);
                tile.clear();
                for row in top..top + tile_h as usize {
                    let start = (row * width + left) * channels;
                    tile.extend_from_slice(
                        &level.pixels[start..start + tile_w as usize * channels],
                    );
                }
                let encoded = encode_tile(&tile, tile_w, tile_h, level.channels, quality)
                    .map_err(BuildError::Rendition)?;
                write(z, x, y, &encoded).map_err(BuildError::Write)?;
            }
        }
        if z > 0 {
            level = halve(&level);
        }
    }
    Ok(geometry)
}

/// Builds the pyramid of product `id` from `image` into the cache directory `cache`: removes what a
/// previous build left, writes every tile, then the manifest. Returns the manifest.
///
/// # Errors
///
/// [`BuildError`]; without a manifest the pyramid is absent, whatever tiles were written.
pub fn write(
    cache: &Path,
    id: &str,
    image: Image,
    tile_size: u32,
    quality: u8,
    source_checksum: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Manifest, BuildError> {
    let invalid = || BuildError::Write(io::Error::from(io::ErrorKind::InvalidInput));
    let manifest_path = cache::tiles_manifest_path(cache, id).ok_or_else(invalid)?;
    cache::remove_tiles(cache, id).map_err(BuildError::Write)?;
    let mut write_tile = |z: u32, x: u32, y: u32, jpeg: &[u8]| -> io::Result<()> {
        let path = cache::tile_path(cache, id, z, x, y)
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        cache::write(&path, jpeg)
    };
    let alpha = image.has_alpha();
    let geometry = build(image, tile_size, quality, &mut write_tile, cancelled)?;
    let manifest = Manifest {
        width: geometry.width,
        height: geometry.height,
        tile_size: geometry.tile_size,
        levels: geometry.levels,
        quality,
        alpha,
        source_checksum: source_checksum.to_owned(),
    };
    cache::write(&manifest_path, manifest.to_json().as_bytes()).map_err(BuildError::Write)?;
    Ok(manifest)
}

/// The manifest of the pyramid of product `id`, when the pyramid is complete.
#[must_use]
pub fn manifest(cache: &Path, id: &str) -> Option<Manifest> {
    let path = cache::tiles_manifest_path(cache, id)?;
    Manifest::parse(&cache::read(&path)?)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::rendition::encode::tests::frame_of;

    fn gradient(width: u32, height: u32) -> Image {
        let pixels = (0..height)
            .flat_map(|y| (0..width).map(move |x| u8::try_from((x / 8 + y / 8) % 256).unwrap()))
            .collect();
        Image::gray(width, height, pixels)
    }

    #[test]
    fn a_full_disk_image_has_the_expected_levels_and_tiles() {
        let geometry = Geometry::new(5424, 5424, 512);
        assert_eq!(geometry.levels, 5);
        let sizes: Vec<_> = (0..5).map(|z| geometry.level_size(z).unwrap()).collect();
        assert_eq!(
            sizes,
            [
                (339, 339),
                (678, 678),
                (1356, 1356),
                (2712, 2712),
                (5424, 5424)
            ]
        );
        let tiles: Vec<_> = (0..5).map(|z| geometry.tiles(z).unwrap()).collect();
        assert_eq!(tiles, [(1, 1), (2, 2), (3, 3), (6, 6), (11, 11)]);
        assert_eq!(geometry.tile_count(), 1 + 4 + 9 + 36 + 121);
        assert_eq!(geometry.level_size(5), None);
        assert_eq!(geometry.tiles(5), None);
        // Edge tiles are smaller, never padded: 5424 = 10 * 512 + 304.
        assert_eq!(geometry.tile_size_at(4, 0, 0), Some((512, 512)));
        assert_eq!(geometry.tile_size_at(4, 10, 0), Some((304, 512)));
        assert_eq!(geometry.tile_size_at(4, 10, 10), Some((304, 304)));
        assert_eq!(geometry.tile_size_at(4, 11, 0), None);
        assert_eq!(geometry.tile_size_at(3, 5, 5), Some((152, 152)));
        assert_eq!(geometry.tile_size_at(1, 1, 1), Some((166, 166)));
        assert_eq!(geometry.tile_size_at(0, 0, 0), Some((339, 339)));
        assert_eq!(geometry.tile_size_at(0, 1, 0), None);
    }

    #[test]
    fn other_shapes_and_tile_sizes_follow_the_same_rule() {
        // With tiles of 256 the same image has one more level.
        let geometry = Geometry::new(5424, 5424, 256);
        assert_eq!(geometry.levels, 6);
        assert_eq!(geometry.level_size(0), Some((170, 170)));
        // An image that fits in one tile is one level of one tile.
        let small = Geometry::new(300, 200, 512);
        assert_eq!((small.levels, small.tile_count()), (1, 1));
        assert_eq!(small.tile_size_at(0, 0, 0), Some((300, 200)));
        // A wide image: the level count follows the longest side, and the short side never
        // reaches zero.
        let wide = Geometry::new(4000, 3, 512);
        assert_eq!(wide.levels, 4);
        assert_eq!(wide.level_size(0), Some((500, 1)));
        assert_eq!(wide.tiles(3), Some((8, 1)));
        // Exactly one tile size per side needs no second level.
        assert_eq!(Geometry::new(512, 512, 512).levels, 1);
        assert_eq!(Geometry::new(513, 512, 512).levels, 2);
    }

    #[test]
    fn building_the_pyramid_of_a_full_disk_image_writes_every_tile_at_its_size() {
        let mut written = BTreeMap::new();
        let mut write = |z: u32, x: u32, y: u32, jpeg: &[u8]| -> io::Result<()> {
            let (width, height, components) = frame_of(jpeg);
            assert_eq!(components, 1);
            assert!(
                written.insert((z, x, y), (width, height)).is_none(),
                "written once"
            );
            Ok(())
        };
        let geometry = build(gradient(5424, 5424), 512, 85, &mut write, &|| false).unwrap();
        assert_eq!(geometry, Geometry::new(5424, 5424, 512));
        assert_eq!(u64::try_from(written.len()).unwrap(), geometry.tile_count());
        for z in 0..geometry.levels {
            let (columns, rows) = geometry.tiles(z).unwrap();
            let count = written.keys().filter(|(level, _, _)| *level == z).count();
            assert_eq!(u32::try_from(count).unwrap(), columns * rows, "level {z}");
        }
        for ((z, x, y), size) in &written {
            assert_eq!(
                Some(*size),
                geometry.tile_size_at(*z, *x, *y),
                "{z}/{x}/{y}"
            );
        }
        assert_eq!(written[&(4, 10, 10)], (304, 304));
        assert_eq!(written[&(0, 0, 0)], (339, 339));
    }

    #[test]
    fn the_manifest_is_written_last_and_a_pyramid_without_it_is_absent() {
        let dir = tempfile::tempdir().unwrap();
        let id = "5a".repeat(16);
        // A build interrupted after some tiles leaves no manifest: the pyramid is absent.
        let tiles_written = std::cell::Cell::new(0_u32);
        let stop_after_three = || {
            tiles_written.set(tiles_written.get() + 1);
            tiles_written.get() > 3
        };
        let outcome = write(
            dir.path(),
            &id,
            gradient(700, 500),
            256,
            85,
            "abc",
            &stop_after_three,
        );
        assert!(matches!(outcome, Err(BuildError::Cancelled)));
        assert!(cache::tile_path(dir.path(), &id, 2, 0, 0).unwrap().exists());
        assert_eq!(manifest(dir.path(), &id), None);
        // A failing write is the same.
        let failing = &mut |_: u32, _: u32, _: u32, _: &[u8]| -> io::Result<()> {
            Err(io::Error::from(io::ErrorKind::StorageFull))
        };
        assert!(matches!(
            build(gradient(700, 500), 256, 85, failing, &|| false),
            Err(BuildError::Write(_))
        ));
        // The complete build removes what the interrupted one left and ends with the manifest.
        let stale = cache::tile_path(dir.path(), &id, 9, 9, 9).unwrap();
        cache::write(&stale, b"left behind").unwrap();
        let built = write(dir.path(), &id, gradient(700, 500), 256, 85, "abc", &|| {
            false
        })
        .unwrap();
        assert!(!stale.exists());
        assert_eq!(manifest(dir.path(), &id), Some(built.clone()));
        assert_eq!(
            (built.levels, built.geometry().tile_count()),
            (3, 6 + 2 + 1)
        );
        for z in 0..built.levels {
            let (columns, rows) = built.geometry().tiles(z).unwrap();
            for y in 0..rows {
                for x in 0..columns {
                    let tile = cache::read(&cache::tile_path(dir.path(), &id, z, x, y).unwrap());
                    let (w, h, _) = frame_of(&tile.unwrap());
                    assert_eq!(Some((w, h)), built.geometry().tile_size_at(z, x, y));
                }
            }
        }
    }

    #[test]
    fn building_again_gives_identical_files() {
        let dir = tempfile::tempdir().unwrap();
        let id = "6b".repeat(16);
        let read_all = |manifest: &Manifest| {
            let mut files = vec![cache::read(
                &cache::tiles_manifest_path(dir.path(), &id).unwrap(),
            )];
            for z in 0..manifest.levels {
                let (columns, rows) = manifest.geometry().tiles(z).unwrap();
                for y in 0..rows {
                    for x in 0..columns {
                        files.push(cache::read(
                            &cache::tile_path(dir.path(), &id, z, x, y).unwrap(),
                        ));
                    }
                }
            }
            assert!(files.iter().all(Option::is_some));
            files
        };
        let first = write(
            dir.path(),
            &id,
            gradient(1100, 600),
            256,
            85,
            "abc",
            &|| false,
        )
        .unwrap();
        let before = read_all(&first);
        cache::remove_tiles(dir.path(), &id).unwrap();
        let second = write(
            dir.path(),
            &id,
            gradient(1100, 600),
            256,
            85,
            "abc",
            &|| false,
        )
        .unwrap();
        assert_eq!(first, second);
        assert_eq!(read_all(&second), before);
    }

    #[test]
    fn the_manifest_has_the_documented_fields_and_refuses_what_is_not_one() {
        let manifest = Manifest {
            width: 5424,
            height: 5424,
            tile_size: 512,
            levels: 5,
            quality: 85,
            alpha: false,
            source_checksum: "ab".repeat(32),
        };
        let value: serde_json::Value = serde_json::from_str(&manifest.to_json()).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "format": "swr-tiles/1", "width": 5424, "height": 5424, "tileSize": 512,
                "levels": 5, "encoding": "jpeg", "quality": 85, "sourceChecksum": "ab".repeat(32),
            })
        );
        assert_eq!(
            Manifest::parse(manifest.to_json().as_bytes()),
            Some(manifest.clone())
        );
        for bad in [
            "",
            "{}",
            "not json",
            &manifest.to_json().replace("swr-tiles/1", "swr-tiles/2"),
            &manifest.to_json().replace("\"levels\":5", "\"levels\":9"),
            &manifest
                .to_json()
                .replace("\"tileSize\":512", "\"tileSize\":0"),
            &manifest
                .to_json()
                .replace("\"encoding\":\"jpeg\"", "\"encoding\":\"gif\""),
        ] {
            assert_eq!(Manifest::parse(bad.as_bytes()), None, "{bad}");
        }
    }

    fn colour_image(width: u32, height: u32, channels: u8) -> Image {
        let mut pixels = Vec::new();
        for y in 0..height as usize {
            for x in 0..width as usize {
                let pixel = [
                    u8::try_from((x / 4) % 256).unwrap(),
                    u8::try_from((y / 4) % 256).unwrap(),
                    90,
                    255,
                ];
                pixels.extend_from_slice(&pixel[..usize::from(channels)]);
            }
        }
        Image {
            width,
            height,
            channels,
            pixels,
        }
    }

    #[test]
    fn a_colour_pyramid_has_the_geometry_of_the_grayscale_one_with_colour_tiles() {
        for (channels, signature, components) in
            [(3_u8, [0xFF, 0xD8], Some(3_u8)), (4, [0x89, b'P'], None)]
        {
            let mut written = BTreeMap::new();
            let mut write = |z: u32, x: u32, y: u32, tile: &[u8]| -> io::Result<()> {
                assert_eq!(&tile[..2], &signature, "{channels} channels");
                let size = if let Some(count) = components {
                    let (width, height, found) = frame_of(tile);
                    assert_eq!(found, count);
                    (width, height)
                } else {
                    assert_eq!(tile[25], 6, "colour type RGBA");
                    (
                        u32::from_be_bytes([tile[16], tile[17], tile[18], tile[19]]),
                        u32::from_be_bytes([tile[20], tile[21], tile[22], tile[23]]),
                    )
                };
                assert!(written.insert((z, x, y), size).is_none());
                Ok(())
            };
            let geometry = build(
                colour_image(700, 500, channels),
                256,
                85,
                &mut write,
                &|| false,
            )
            .unwrap();
            assert_eq!(geometry, Geometry::new(700, 500, 256));
            assert_eq!(u64::try_from(written.len()).unwrap(), geometry.tile_count());
            for ((z, x, y), size) in &written {
                assert_eq!(
                    Some(*size),
                    geometry.tile_size_at(*z, *x, *y),
                    "{z}/{x}/{y}"
                );
            }
        }
    }

    #[test]
    fn the_manifest_of_a_pyramid_with_alpha_says_its_tiles_are_png() {
        let dir = tempfile::tempdir().unwrap();
        let id = "7c".repeat(16);
        let plain = write(
            dir.path(),
            &id,
            colour_image(300, 200, 3),
            128,
            85,
            "abc",
            &|| false,
        )
        .unwrap();
        assert!(!plain.alpha);
        assert_eq!(plain.encoding(), "jpeg");
        let value: serde_json::Value = serde_json::from_str(&plain.to_json()).unwrap();
        assert_eq!(value["encoding"], "jpeg");
        let with_alpha = write(
            dir.path(),
            &id,
            colour_image(300, 200, 4),
            128,
            85,
            "abc",
            &|| false,
        )
        .unwrap();
        assert!(with_alpha.alpha);
        let value: serde_json::Value = serde_json::from_str(&with_alpha.to_json()).unwrap();
        assert_eq!(value["encoding"], "png");
        assert_eq!(manifest(dir.path(), &id), Some(with_alpha.clone()));
        let tile = cache::read(&cache::tile_path(dir.path(), &id, 0, 0, 0).unwrap()).unwrap();
        assert_eq!(&tile[..8], &crate::thumbnail::SIGNATURE);
        // The files of a grayscale image are the ones of task 219: JPEG, manifest unchanged.
        let gray = write(dir.path(), &id, gradient(300, 200), 128, 85, "abc", &|| {
            false
        })
        .unwrap();
        assert!(!gray.alpha);
        let tile = cache::read(&cache::tile_path(dir.path(), &id, 0, 0, 0).unwrap()).unwrap();
        assert_eq!(frame_of(&tile).2, 1);
    }
}
