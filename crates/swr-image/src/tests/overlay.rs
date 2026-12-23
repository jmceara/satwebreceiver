// SPDX-License-Identifier: GPL-3.0-or-later

//! Map overlays in the native projection (task 246): the coastlines of the packaged data against the
//! landmarks read on the real GOES-19 full disk of 2026-11-14 (the same ones as task 245), the layers
//! the viewer draws, and the `overlay` operation burned into a derived version through the real store,
//! database, index and worker, the original untouched.

use std::fmt::Write as _;

use swr_image_proc::map::{self, Layer};

use super::navigation::{LANDMARKS, full_disk_navigation};
use super::*;
use crate::EnhanceError;
use crate::navigation::Navigation;
use crate::overlay::{OverlayLookup, project_navigation};
use crate::thumbnail::tests::encode_test_png;

/// The side of the test images: a full disk of 60 pixels (0.3 degrees a pixel).
pub(super) const SIDE: u32 = 60;
pub(super) const NAVIGATION: &str = "lrit.segment.start_column=0\nlrit.segment.start_line=0\n\
    lrit.navigation.projection=geos(-75.0)\nlrit.navigation.column_scaling=218453\n\
    lrit.navigation.line_scaling=218453\nlrit.navigation.column_offset=30\n\
    lrit.navigation.line_offset=30\n";

fn chain(value: &serde_json::Value) -> swr_image_proc::Chain {
    ImageIndex::enhancement_chain(value).unwrap()
}

/// A 60-pixel full disk with its navigation, or the same without it.
pub(super) fn disk(name: &str, navigated: bool) -> StoredProduct {
    let mut product = image(name, 0, "13", "FD", "complete");
    product.bytes = encode_test_png(
        SIDE,
        SIDE,
        8,
        0,
        0,
        |x, y| u32::try_from(60 + (x + y) % 40).unwrap(),
        |_| 0,
    );
    product.record = product
        .record
        .replace("image.columns=8", &format!("image.columns={SIDE}"))
        .replace("image.lines=8", &format!("image.lines={SIDE}"));
    if navigated {
        let _ = write!(product.record, "{NAVIGATION}");
    }
    product
}

fn index_one(station: &Station, product: StoredProduct) -> IndexedProduct {
    let before = station.all().len();
    station.offer(product);
    wait("the product is indexed", || {
        station.all().len() == before + 1
    });
    station.all().remove(0)
}

fn original_bytes(station: &Station, product: &IndexedProduct) -> Vec<u8> {
    std::fs::read(station.root.join(&product.path)).unwrap()
}

// ---- alignment on the real full disk -----------------------------------------------------------

/// The distance, in pixels, from `(column, line)` to the nearest of `lines`.
fn nearest(lines: &[map::Polyline], column: f64, line: f64) -> f64 {
    #[allow(clippy::cast_possible_truncation)]
    let p = (column as f32, line as f32);
    lines
        .iter()
        .flat_map(|l| l.windows(2))
        .map(|w| f64::from(distance(p, w[0], w[1])))
        .fold(f64::MAX, f64::min)
}

fn distance(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length2 = dx * dx + dy * dy;
    let t = if length2 == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length2).clamp(0.0, 1.0)
    };
    (p.0 - (a.0 + t * dx)).hypot(p.1 - (a.1 + t * dy))
}

/// Coastline points read by eye on the real full disk (the landmarks of task 245) must lie on the
/// borders layer within 3 pixels (6 km at nadir: the precision of reading a coast on 2 km pixels); the
/// lake is a shore ring within 20 pixels of its centre (its radius is about 12 pixels).
#[test]
fn the_coastlines_of_the_map_land_on_the_landmarks_of_the_real_full_disk() {
    let navigation = full_disk_navigation();
    let georef: std::sync::Arc<dyn swr_image_proc::Georeference> = std::sync::Arc::new(navigation);
    let borders = map::projected(&georef, Layer::Borders, 10);
    assert!(borders.len() > 200, "{} runs", borders.len());
    let mut worst = 0.0_f64;
    for (name, _latitude, _longitude, column, line) in LANDMARKS {
        let d = nearest(&borders, *column, *line);
        if name.starts_with("Lake") {
            assert!(d < 20.0, "{name}: {d:.1} px from a shore");
        } else {
            worst = worst.max(d);
            assert!(d <= 3.0, "{name}: the nearest line is {d:.1} px away");
        }
    }
    println!("worst coastline landmark distance: {worst:.2} px");
}

#[test]
fn the_borders_stay_on_the_disk_and_end_on_its_limb() {
    let navigation = full_disk_navigation();
    let georef: std::sync::Arc<dyn swr_image_proc::Georeference> =
        std::sync::Arc::new(navigation.clone());
    let borders = map::projected(&georef, Layer::Borders, 10);
    let mut inside = 0_usize;
    for line in borders.iter() {
        for &(x, y) in line {
            // Every point is on the disk: the line of sight meets the Earth within a pixel of it.
            let on_earth = [(0.0, 0.0), (1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)]
                .iter()
                .any(|(dx, dy)| {
                    navigation
                        .to_geographic(f64::from(x) + dx, f64::from(y) + dy)
                        .is_some()
                });
            assert!(on_earth, "({x}, {y}) is off the disk");
            if (0.0..5424.0).contains(&x) && (0.0..5424.0).contains(&y) {
                inside += 1;
            }
        }
    }
    assert!(inside > 20_000, "{inside} points on the image");
}

#[test]
fn the_viewer_gets_simplified_lines_inside_the_image_and_the_graticule_of_the_step() {
    let navigation = full_disk_navigation();
    let OverlayLookup::Ready(geometry) = project_navigation(
        &navigation,
        &[Layer::Borders, Layer::States, Layer::Grid],
        15,
    ) else {
        panic!("not ready");
    };
    assert_eq!(
        (geometry.width, geometry.height, geometry.grid_step),
        (5424, 5424, 15)
    );
    assert_eq!(geometry.layers.len(), 3);
    let counts: Vec<usize> = geometry
        .layers
        .iter()
        .map(|(_, lines)| lines.iter().map(Vec::len).sum())
        .collect();
    // Simplified: far fewer points than the data has, but a real map.
    assert!(counts[0] > 5_000 && counts[0] < 80_000, "{counts:?}");
    assert!(counts[1] > 500, "{counts:?}");
    assert!(counts[2] > 200, "{counts:?}");
    for (_, lines) in &geometry.layers {
        for line in lines {
            assert!(line.len() >= 2);
            assert!(
                line.iter()
                    .all(|&(x, y)| (-17.0..5441.0).contains(&x) && (-17.0..5441.0).contains(&y))
            );
        }
    }
    // A finer graticule has more lines.
    let OverlayLookup::Ready(fine) = project_navigation(&navigation, &[Layer::Grid], 5) else {
        panic!("not ready");
    };
    assert!(fine.layers[0].1.len() > geometry.layers[2].1.len());
}

// ---- the layers of a product -------------------------------------------------------------------

#[test]
fn the_layers_of_an_original_a_derived_version_and_an_image_without_navigation() {
    let station = station();
    let product = index_one(&station, disk("a.png", true));
    let OverlayLookup::Ready(geometry) = station.index.overlay(&product, &[Layer::Borders], 10)
    else {
        panic!("not ready");
    };
    assert_eq!((geometry.width, geometry.height), (SIDE, SIDE));
    assert!(!geometry.layers[0].1.is_empty());
    // A derived version whose pixels did not move has the layers of its source (task 292); one
    // whose pixels moved has none.
    let saved = station
        .index
        .enhance_save(&product, &chain(&serde_json::json!([{"id": "invert"}])))
        .unwrap();
    wait("the version is indexed", || station.all().len() == 2);
    let version = station
        .all()
        .into_iter()
        .find(|p| p.entry.id == saved.id)
        .unwrap();
    let OverlayLookup::Ready(inherited) = station.index.overlay(&version, &[Layer::Borders], 10)
    else {
        panic!("not ready");
    };
    assert_eq!(inherited.layers, geometry.layers);
    let flipped = station
        .index
        .enhance_save(&product, &chain(&serde_json::json!([{"id": "flip"}])))
        .unwrap();
    wait("the version is indexed", || station.all().len() == 3);
    let flipped = station
        .all()
        .into_iter()
        .find(|p| p.entry.id == flipped.id)
        .unwrap();
    assert_eq!(
        station.index.overlay(&flipped, &[Layer::Borders], 10),
        OverlayLookup::NotGeoreferenced(crate::inherited::MOVED)
    );
    station.stop();

    let station = super::station();
    let plain = index_one(&station, disk("b.png", false));
    assert!(matches!(
        station.index.overlay(&plain, &[Layer::Borders], 10),
        OverlayLookup::NotGeoreferenced(_)
    ));
    let text = {
        station.offer(super::text("t.txt", 3));
        wait("the text is indexed", || station.all().len() == 2);
        station
            .all()
            .into_iter()
            .find(|p| p.entry.media != swr_storage::index::Media::Image)
            .unwrap()
    };
    assert_eq!(
        station.index.overlay(&text, &[Layer::Borders], 10),
        OverlayLookup::NotAnImage
    );
    station.stop();
}

// ---- the overlay operation ---------------------------------------------------------------------

#[test]
fn the_overlay_is_previewed_and_stored_as_a_version_and_the_original_is_untouched() {
    let station = station();
    let product = index_one(&station, disk("a.png", true));
    let before = original_bytes(&station, &product);
    let steps = chain(
        &serde_json::json!([{"id": "overlay", "parameters": {"states": true, "grid": true, "gridStep": 15}}]),
    );

    let preview = station.index.enhance_preview(&product, &steps, 64).unwrap();
    assert_eq!(
        (preview.width, preview.height, preview.channels),
        (SIDE, SIDE, 1)
    );
    // The same picture without the overlay differs from it.
    let plain = station
        .index
        .enhance_preview(&product, &chain(&serde_json::json!([{"id": "gamma"}])), 64)
        .unwrap();
    assert_ne!(preview.png, plain.png);

    let saved = station.index.enhance_save(&product, &steps).unwrap();
    assert!(saved.created);
    assert_eq!(
        (saved.width, saved.height, saved.bits, saved.channels),
        (SIDE, SIDE, 8, 1)
    );
    // The stored version is the overlay on the pixels of the original: lines of white over the original.
    let bytes = std::fs::read(
        station
            .dir
            .path()
            .join("derived")
            .join(&saved.reference.path),
    )
    .unwrap();
    let version = crate::rendition::decode::decode_samples(bytes).unwrap();
    let original = crate::rendition::decode::decode_samples(before.clone()).unwrap();
    assert_eq!(
        (version.width, version.height),
        (original.width, original.height)
    );
    let changed = version
        .samples
        .iter()
        .zip(&original.samples)
        .filter(|(a, b)| a != b)
        .count();
    assert!(changed > 100, "{changed} pixels changed");
    assert!(
        version
            .samples
            .iter()
            .zip(&original.samples)
            .all(|(a, b)| a >= b),
        "white lines never darken"
    );
    // The same chain again is the same version; the original is byte for byte what it was.
    assert!(
        !station
            .index
            .enhance_save(&product, &steps)
            .unwrap()
            .created
    );
    assert_eq!(original_bytes(&station, &product), before);
    station.stop();
}

#[test]
fn the_overlay_needs_the_navigation_and_pixels_that_were_not_moved() {
    let station = station();
    let plain = index_one(&station, disk("plain.png", false));
    let error = station
        .index
        .enhance_preview(&plain, &chain(&serde_json::json!([{"id": "overlay"}])), 64)
        .unwrap_err();
    assert!(
        matches!(
            error,
            EnhanceError::Chain(swr_image_proc::ChainError::Operation {
                step: 0,
                error: swr_image_proc::OperationError::NoGeoreference
            })
        ),
        "{error:?}"
    );
    station.stop();

    let station = super::station();
    let product = index_one(&station, disk("navigated.png", true));
    // A crop before it moved the pixels: the navigation no longer describes them.
    let moved = station
        .index
        .enhance_preview(
            &product,
            &chain(&serde_json::json!([{"id": "crop", "parameters": {"left": 1000}}, {"id": "overlay"}])),
            64,
        )
        .unwrap_err();
    assert!(
        matches!(
            moved,
            EnhanceError::Chain(swr_image_proc::ChainError::Operation {
                step: 1,
                error: swr_image_proc::OperationError::NoGeoreference
            })
        ),
        "{moved:?}"
    );
    // After a step that keeps the pixels it works.
    station
        .index
        .enhance_preview(
            &product,
            &chain(&serde_json::json!([{"id": "gamma", "parameters": {"gamma": 150}}, {"id": "overlay", "parameters": {"colour": "black"}}])),
            64,
        )
        .unwrap();
    station.stop();
}

/// The burned-in overlay on the real GOES-19 full disk of 2026-11-14, channel 13, and the pictures
/// written to `SWR_OVERLAY_OUT`. Run with `SWR_OVERLAY_DIR` set to the folder that holds the PNG and its
/// `.record` file. Ignored: it needs a real image.
#[test]
#[ignore = "needs a real image: set SWR_OVERLAY_DIR"]
fn measure_the_overlay_on_the_real_full_disk() {
    let Ok(directory) = std::env::var("SWR_OVERLAY_DIR") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    let name = "GOES19_FD_CH13_20261114T170020Z.png";
    let station = station();
    let mut product = image(name, 0, "13", "FD", "complete");
    product.bytes = std::fs::read(directory.join(name)).unwrap();
    product.record = std::fs::read_to_string(directory.join(format!("{name}.record"))).unwrap();
    let product = index_one(&station, product);
    let before = original_bytes(&station, &product);
    let steps = chain(&serde_json::json!([{"id": "overlay", "parameters": {"states": true}}]));
    let started = std::time::Instant::now();
    let preview = station
        .index
        .enhance_preview(&product, &steps, 2_048)
        .unwrap();
    println!("overlay preview 2048: {:.2?}", started.elapsed());
    let started = std::time::Instant::now();
    let saved = station.index.enhance_save(&product, &steps).unwrap();
    println!(
        "overlay save: {:.2?}, {}x{} {} bits, {} octets",
        started.elapsed(),
        saved.width,
        saved.height,
        saved.bits,
        saved.reference.size
    );
    let geometry = {
        let started = std::time::Instant::now();
        let found =
            station
                .index
                .overlay(&product, &[Layer::Borders, Layer::States, Layer::Grid], 10);
        println!("viewer layers: {:.2?}", started.elapsed());
        found
    };
    if let OverlayLookup::Ready(g) = &geometry {
        let points: usize = g
            .layers
            .iter()
            .map(|(_, l)| l.iter().map(Vec::len).sum::<usize>())
            .sum();
        println!("viewer layers hold {points} points");
    }
    if let Ok(out) = std::env::var("SWR_OVERLAY_OUT") {
        std::fs::write(
            std::path::Path::new(&out).join("overlay-preview.png"),
            &preview.png,
        )
        .unwrap();
        let bytes = std::fs::read(
            station
                .dir
                .path()
                .join("derived")
                .join(&saved.reference.path),
        )
        .unwrap();
        std::fs::write(
            std::path::Path::new(&out).join("overlay-version.png"),
            bytes,
        )
        .unwrap();
    }
    assert_eq!(
        original_bytes(&station, &product),
        before,
        "the original is unchanged"
    );
    let _: Option<Navigation> = None;
    station.stop();
}
