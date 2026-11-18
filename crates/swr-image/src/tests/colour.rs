// SPDX-License-Identifier: GPL-3.0-or-later

//! Colour derived versions (task 251) through the real store, database, index and workers: a colour
//! chain is stored like a grayscale one (file, parent, chain, history, idempotence), listed in the
//! index, and gets its thumbnail, preview and tiles; the pixel readout answers the colour and no
//! count; a grayscale version is the file it always was.

use std::fmt::Write as _;

use serde_json::json;
use swr_storage::metadata;

use super::*;
use crate::enhance::png;
use crate::pixel::PixelLookup;
use crate::rendition::decode::{decode, decode_samples_any};
use crate::rendition::encode::tests::frame_of;
use crate::thumbnail::tests::encode_test_png;
use crate::{RenditionLookup, thumbnail};

const CH13: &str = include_str!("../../tests/data/data-functions/ch13.txt");

fn value(x: usize, y: usize) -> u32 {
    u32::try_from((x * 7 + y * 5) % 256).unwrap()
}

/// An 8-bit original of `width` by `height`; with `calibrated` its record has the data function of
/// channel 13, so a gradient in kelvin can be applied.
fn original(name: &str, width: u32, height: u32, calibrated: bool) -> StoredProduct {
    let mut product = image(name, 0, "C13", "Full Disk", "complete");
    product.bytes = encode_test_png(width, height, 8, 0, 0, value, |_| 0);
    product.record = product
        .record
        .replace("image.columns=8", &format!("image.columns={width}"))
        .replace("image.lines=8", &format!("image.lines={height}"));
    if calibrated {
        let text = CH13.replace('\\', "\\\\").replace('\n', "\\x0A");
        let _ = writeln!(product.record, "lrit.data_function={text}");
    }
    product
}

fn index_one(station: &Station, product: StoredProduct) -> IndexedProduct {
    station.offer(product);
    wait("the product is indexed", || !station.all().is_empty());
    station.all().remove(0)
}

fn chain(value: &serde_json::Value) -> swr_image_proc::Chain {
    ImageIndex::enhancement_chain(value).unwrap()
}

fn derived_of(station: &Station, id: &str) -> Vec<(String, FileReference)> {
    runtime()
        .block_on(files::derived_of(&station.database, id))
        .unwrap()
}

/// The version as the product index lists it.
fn listed(station: &Station, id: &str) -> IndexedProduct {
    let mut found = None;
    wait("the version is listed", || {
        found = index::get_blocking(&station.database, id).unwrap();
        found.is_some()
    });
    found.unwrap()
}

fn file_of(station: &Station, reference: &FileReference) -> Vec<u8> {
    std::fs::read(station.dir.path().join("derived").join(&reference.path)).unwrap()
}

/// The unfiltered 8-bit samples of a PNG the encoders of the project wrote, and its colour type.
fn picture(png: &[u8]) -> (u8, u32, u32, Vec<u8>) {
    let parts = thumbnail::chunks(png).unwrap();
    let ihdr = parts[0].1;
    let (width, height) = (
        u32::from_be_bytes(ihdr[0..4].try_into().unwrap()),
        u32::from_be_bytes(ihdr[4..8].try_into().unwrap()),
    );
    assert_eq!(ihdr[8], 8, "8 bits");
    let image = decode(png.to_vec()).unwrap();
    (ihdr[9], width, height, image.pixels)
}

/// The mean of the boxes a thumbnail takes, worked out here from the pixels (alpha weighted).
fn expected_thumbnail(
    pixels: &[u8],
    (width, height): (usize, usize),
    channels: usize,
    (out_w, out_h): (usize, usize),
) -> Vec<u8> {
    let mut out = Vec::new();
    for oy in 0..out_h {
        for ox in 0..out_w {
            let (mut weighted, mut weight, mut alpha, mut count) =
                ([0_u64; 3], 0_u64, 0_u64, 0_u64);
            for y in (0..height).filter(|y| y * out_h / height == oy) {
                for x in (0..width).filter(|x| x * out_w / width == ox) {
                    let pixel = &pixels[(y * width + x) * channels..(y * width + x + 1) * channels];
                    let a = if channels == 4 {
                        u64::from(pixel[3])
                    } else {
                        255
                    };
                    for k in 0..3 {
                        weighted[k] += a * u64::from(pixel[k]);
                    }
                    weight += a;
                    alpha += a;
                    count += 1;
                }
            }
            for sum in weighted {
                out.push(
                    u8::try_from((sum + weight / 2).checked_div(weight).unwrap_or(0)).unwrap(),
                );
            }
            if channels == 4 {
                out.push(u8::try_from((alpha + count / 2) / count).unwrap());
            }
        }
    }
    out
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_colour_chain_is_stored_like_a_grayscale_version_and_listed_with_its_renditions() {
    let station = station();
    let product = index_one(&station, original("a.png", 40, 30, false));
    let before = std::fs::read(station.root.join(&product.path)).unwrap();
    let steps = chain(&json!([{"id": "colormap", "parameters": {"preset": "viridis"}}]));

    let saved = station.index.enhance_save(&product, &steps).unwrap();
    assert!(saved.created);
    assert_eq!(
        (saved.width, saved.height, saved.bits, saved.channels),
        (40, 30, 8, 3)
    );
    // The original is as it was.
    assert_eq!(
        std::fs::read(station.root.join(&product.path)).unwrap(),
        before
    );

    // The file: derived area, parent, kind, name with the digest, 8-bit RGB with the chain in it.
    let derived = derived_of(&station, &product.entry.id);
    assert_eq!(derived.len(), 1);
    let (id, reference) = &derived[0];
    assert_eq!(*id, saved.id);
    assert_eq!(reference.area, Area::Derived);
    assert_eq!(reference.product_type, "enhanced");
    assert_eq!(
        reference.parent_id.as_deref(),
        Some(product.entry.id.as_str())
    );
    assert!(
        reference
            .path
            .ends_with(&format!("_enh-{}.png", saved.digest))
    );
    let bytes = file_of(&station, reference);
    assert_eq!(
        files::checksum_of_file(&station.dir.path().join("derived").join(&reference.path)).unwrap(),
        reference.checksum
    );
    let expected = steps
        .apply(
            swr_image_proc::Image::new(
                40,
                30,
                8,
                (0..30)
                    .flat_map(|y| (0..40).map(move |x| u16::try_from(value(x, y)).unwrap()))
                    .collect(),
            )
            .unwrap(),
        )
        .unwrap();
    assert_eq!(expected.channels(), 3);
    // The bytes are exactly what the writer of the derived PNG makes of the chain's result.
    let text = serde_json::to_string(&steps.to_json()).unwrap();
    assert_eq!(bytes, png::encode(&expected, Some(&text)));
    let (colour_type, width, height, samples) = picture(&bytes);
    assert_eq!((colour_type, width, height), (2, 40, 30));
    assert_eq!(
        samples,
        expected
            .samples()
            .iter()
            .map(|&s| u8::try_from(s).unwrap())
            .collect::<Vec<_>>()
    );
    let stored = decode_samples_any(bytes.clone()).unwrap();
    assert_eq!((stored.bits, stored.channels), (8, 3));

    // The record: channels and the 8-bit depth, in the metadata and in what the index lists.
    let fields = metadata::list_blocking(&station.database, &saved.id).unwrap();
    let get = |name: &str| {
        fields
            .iter()
            .find(|f| f.name == name)
            .map(|f| f.value.clone())
    };
    assert_eq!(get("enhance.channels").as_deref(), Some("3"));
    assert_eq!(get("enhance.bit_depth").as_deref(), Some("8"));
    assert_eq!(get("enhance.step_count").as_deref(), Some("1"));
    let described = station.index.describe_enhancement(id, reference);
    assert_eq!(
        (
            described.width,
            described.height,
            described.bits,
            described.channels
        ),
        (Some(40), Some(30), Some(8), 3)
    );
    assert_eq!(described.chain, Some(steps.to_json()));
    let version = listed(&station, id);
    assert_eq!(
        (
            version.entry.width,
            version.entry.height,
            version.entry.bit_depth
        ),
        (Some(40), Some(30), Some(8))
    );
    assert_eq!(version.entry.product_type, "enhanced");
    wait("the history is written", || {
        swr_storage::history::list_blocking(&station.database, &product.entry.id, 50)
            .is_ok_and(|entries| entries.iter().any(|e| e.kind == "derived_created"))
    });

    // The same chain is the same version.
    let again = station.index.enhance_save(&product, &steps).unwrap();
    assert!(!again.created);
    assert_eq!((again.id.as_str(), again.channels), (saved.id.as_str(), 3));
    assert_eq!(derived_of(&station, &product.entry.id).len(), 1);
    assert_eq!(station.index.enhance_status().saved, 1);
    assert_eq!(station.index.enhance_status().failed, 0);

    // The thumbnail is an RGB PNG that is the mean of the boxes of the version.
    let (thumb, _) = wait_for_thumbnail(&station, &version);
    let (colour_type, out_w, out_h, pixels) = picture(&thumb);
    assert_eq!((colour_type, out_w, out_h), (2, 16, 12));
    let flat: Vec<u8> = expected
        .samples()
        .iter()
        .map(|&s| u8::try_from(s).unwrap())
        .collect();
    assert_eq!(pixels, expected_thumbnail(&flat, (40, 30), 3, (16, 12)));

    // The preview is a three-component JPEG of the whole version (it fits in the preview size).
    let mut preview = None;
    wait("the preview is made", || {
        if let RenditionLookup::Ready(found) = station.index.preview(&version) {
            preview = Some(found);
        }
        preview.is_some()
    });
    let preview = preview.unwrap();
    assert_eq!(preview.content_type(), "image/jpeg");
    assert_eq!(frame_of(&preview.jpeg), (40, 30, 3));
    // An image that fits in its preview has no tiles.
    assert!(matches!(
        station.index.tiles_manifest(&version),
        RenditionLookup::Unavailable(_)
    ));

    // The viewer's picture of the version is the RGB the file holds.
    let shown = station.index.enhancement_picture(reference, 0).unwrap();
    assert_eq!(
        (shown.channels, shown.bits, shown.width, shown.height),
        (3, 8, 40, 30)
    );
    assert_eq!(picture(&shown.png).3, flat);

    // The pixel readout is the colour; there is no count and no calibration.
    for (x, y) in [(0_u32, 0_u32), (39, 29), (7, 12)] {
        let PixelLookup::Ready(pixel) = station.index.pixel(&version, x, y) else {
            panic!("pixel {x},{y}");
        };
        let at = (y as usize * 40 + x as usize) * 3;
        assert_eq!(pixel.channels, 3);
        assert_eq!(pixel.count, None);
        assert_eq!(
            pixel.colour.map(|c| c[..3].to_vec()),
            Some(flat[at..at + 3].to_vec())
        );
        assert!(pixel.received);
    }
    assert!(matches!(
        station.index.pixel(&version, 40, 0),
        PixelLookup::OutOfRange {
            width: 40,
            height: 30
        }
    ));
    assert_eq!(station.index.calibration(&version).unwrap(), None);

    // It survives a re-indexing from the files.
    let report = station.reindex_and_wait();
    assert_eq!(report.failure, None);
    let after = listed(&station, id);
    assert_eq!(after.entry.bit_depth, Some(8));
    station.stop();
}

#[test]
fn a_grayscale_version_is_the_file_it_always_was_and_says_it_has_one_channel() {
    let station = station();
    let product = index_one(&station, original("a.png", 40, 30, false));
    let steps = chain(&json!([{"id": "invert"}]));
    let saved = station.index.enhance_save(&product, &steps).unwrap();
    assert_eq!((saved.bits, saved.channels), (8, 1));
    let derived = derived_of(&station, &product.entry.id);
    let bytes = file_of(&station, &derived[0].1);
    let source = swr_image_proc::Image::new(
        40,
        30,
        8,
        (0..30)
            .flat_map(|y| (0..40).map(move |x| u16::try_from(value(x, y)).unwrap()))
            .collect(),
    )
    .unwrap();
    let expected = steps.apply(source).unwrap();
    let text = serde_json::to_string(&steps.to_json()).unwrap();
    assert_eq!(bytes, png::encode(&expected, Some(&text)));
    assert_eq!(bytes[25], 0, "colour type gray");
    let described = station.index.describe_enhancement(&saved.id, &derived[0].1);
    assert_eq!(described.channels, 1);
    // A version stored before the field existed has none: it is grayscale.
    let fields = metadata::list_blocking(&station.database, &saved.id).unwrap();
    let rest: Vec<_> = fields
        .into_iter()
        .filter(|f| f.name != "enhance.channels")
        .collect();
    metadata::replace_blocking(&station.database, &saved.id, &rest).unwrap();
    assert_eq!(
        station
            .index
            .describe_enhancement(&saved.id, &derived[0].1)
            .channels,
        1
    );
    // The pixel readout of a grayscale version is the count.
    let version = listed(&station, &saved.id);
    let PixelLookup::Ready(pixel) = station.index.pixel(&version, 3, 4) else {
        panic!("pixel");
    };
    assert_eq!((pixel.channels, pixel.colour), (1, None));
    assert_eq!(pixel.count, Some(u8::try_from(255 - value(3, 4)).unwrap()));
    station.stop();
}

#[test]
fn an_rgba_gradient_is_stored_with_four_channels_and_its_renditions_keep_the_alpha() {
    let station = station();
    // 2100 pixels wide: larger than the preview, so the version has tiles.
    let product = index_one(&station, original("wide.png", 2_100, 24, true));
    let steps = chain(&json!([{
        "id": "gradient",
        "parameters": {"preset": "custom", "custom": "unit K\nstop 340.35 #00000000\nstop 89.62 #ffffffff\n"}
    }]));
    let saved = station.index.enhance_save(&product, &steps).unwrap();
    assert_eq!((saved.bits, saved.channels), (8, 4));
    let derived = derived_of(&station, &product.entry.id);
    let bytes = file_of(&station, &derived[0].1);
    let (colour_type, width, height, samples) = picture(&bytes);
    assert_eq!((colour_type, width, height), (6, 2_100, 24));
    // Count 0 is 340 K: transparent; count 255 is 89 K: opaque white.
    let count_at = |x: usize, y: usize| value(x, y);
    let alpha_at = |x: usize, y: usize| samples[(y * 2_100 + x) * 4 + 3];
    let first_zero = (0..2_100).find(|&x| count_at(x, 0) == 0).unwrap();
    assert_eq!(alpha_at(first_zero, 0), 0);
    let first_full = (0..2_100).find(|&x| count_at(x, 0) == 255).unwrap();
    assert_eq!(alpha_at(first_full, 0), 255);
    assert_eq!(
        station
            .index
            .describe_enhancement(&saved.id, &derived[0].1)
            .channels,
        4
    );
    let version = listed(&station, &saved.id);

    // The thumbnail is RGBA and does not darken where the version is transparent.
    let (thumb, _) = wait_for_thumbnail(&station, &version);
    let (colour_type, out_w, out_h, pixels) = picture(&thumb);
    assert_eq!((colour_type, out_w, out_h), (6, 16, 1));
    assert_eq!(
        pixels,
        expected_thumbnail(&samples, (2_100, 24), 4, (16, 1))
    );

    // The preview and the tiles of an image with alpha are PNG files, not JPEG.
    let mut preview = None;
    wait("the preview is made", || {
        if let RenditionLookup::Ready(found) = station.index.preview(&version) {
            preview = Some(found);
        }
        preview.is_some()
    });
    let preview = preview.unwrap();
    assert_eq!(preview.content_type(), "image/png");
    let (colour_type, preview_width, _, _) = picture(&preview.jpeg);
    assert_eq!((colour_type, preview_width), (6, 2_048));
    let mut manifest = None;
    wait("the pyramid is built", || {
        if let RenditionLookup::Ready(found) = station.index.tiles_manifest(&version) {
            manifest = Some(found);
        }
        manifest.is_some()
    });
    let manifest = manifest.unwrap();
    assert!(manifest.alpha);
    assert_eq!((manifest.width, manifest.height), (2_100, 24));
    let RenditionLookup::Ready(tile) = station.index.tile(&version, manifest.levels - 1, 0, 0)
    else {
        panic!("tile");
    };
    assert_eq!(tile.content_type(), "image/png");
    assert_eq!((tile.manifest.alpha, picture(&tile.jpeg).0), (true, 6));

    // The readout of the pixel has the four samples and no count.
    let PixelLookup::Ready(pixel) =
        station
            .index
            .pixel(&version, u32::try_from(first_zero).unwrap(), 0)
    else {
        panic!("pixel");
    };
    assert_eq!((pixel.channels, pixel.count), (4, None));
    assert_eq!(pixel.colour.unwrap()[3], 0);
    station.stop();
}

#[test]
fn a_colour_tile_pyramid_is_made_of_three_component_jpeg_tiles() {
    let station = station();
    let product = index_one(&station, original("wide.png", 2_100, 40, false));
    let steps = chain(&json!([{"id": "colormap", "parameters": {"preset": "plasma"}}]));
    let saved = station.index.enhance_save(&product, &steps).unwrap();
    assert_eq!(saved.channels, 3);
    let version = listed(&station, &saved.id);
    let mut manifest = None;
    wait("the pyramid is built", || {
        if let RenditionLookup::Ready(found) = station.index.tiles_manifest(&version) {
            manifest = Some(found);
        }
        manifest.is_some()
    });
    let manifest = manifest.unwrap();
    assert!(!manifest.alpha);
    assert_eq!((manifest.width, manifest.height), (2_100, 40));
    let geometry = manifest.geometry();
    for z in 0..manifest.levels {
        let (columns, rows) = geometry.tiles(z).unwrap();
        for y in 0..rows {
            for x in 0..columns {
                let RenditionLookup::Ready(tile) = station.index.tile(&version, z, x, y) else {
                    panic!("tile {z}/{x}/{y}");
                };
                assert_eq!(tile.content_type(), "image/jpeg");
                let (width, height, components) = frame_of(&tile.jpeg);
                assert_eq!(components, 3);
                assert_eq!(Some((width, height)), geometry.tile_size_at(z, x, y));
            }
        }
    }
    assert!(matches!(
        station.index.tile(&version, manifest.levels, 0, 0),
        RenditionLookup::OutOfRange
    ));
    station.stop();
}

#[test]
fn a_colour_version_cannot_be_the_input_of_another_chain() {
    let station = station();
    let product = index_one(&station, original("a.png", 40, 30, false));
    let saved = station
        .index
        .enhance_save(&product, &chain(&json!([{"id": "colormap"}])))
        .unwrap();
    let version = listed(&station, &saved.id);
    let result = station
        .index
        .enhance_save(&version, &chain(&json!([{"id": "invert"}])));
    assert!(
        matches!(&result, Err(crate::EnhanceError::Unavailable(reason)) if reason.contains("grayscale")),
        "{result:?}"
    );
    station.stop();
}
