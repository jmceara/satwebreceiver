// SPDX-License-Identifier: GPL-3.0-or-later

//! Map layers and values under the cursor of a derived version (task 292) through the real store,
//! database, index and worker: an enhanced channel inherits the navigation and the counts of its
//! source pixel for pixel; a false colour whose infrared source is half the size of its grid reads
//! the infrared count of the source pixel that holds the centre of the pointed pixel, and takes the
//! navigation of the source of its size, or the one of the other source scaled; a version whose
//! pixels moved, whose sources are gone, whose size does not match or that has no recipe says why.

use std::fmt::Write as _;

use serde_json::json;
use swr_image_proc::compose::examples;
use swr_image_proc::map::Layer;

use super::*;
use crate::calibration::Quantity;
use crate::enhance::compose::Sources;
use crate::inherited::{
    InheritedLookup, MOVED, NO_NAVIGATION, NO_RECIPE, NOT_DERIVED, SIZE_MISMATCH, SOURCES_GONE,
};
use crate::navigation::{Navigation, NavigationLookup};
use crate::overlay::OverlayLookup;
use crate::pixel::PixelLookup;
use crate::thumbnail::tests::encode_test_png;

const CH13: &str = include_str!("../../tests/data/data-functions/ch13.txt");

/// The count of the infrared test image at (x, y): different almost everywhere.
fn infrared(x: usize, y: usize) -> u32 {
    u32::try_from((x * 7 + y * 13) % 256).unwrap()
}

/// A full disk of `side` pixels of `channel` (the test disk of task 246 at another size), with its
/// navigation when `navigated`, the infrared calibrated with the counts of [`infrared`].
fn disk(channel: &str, side: u32, navigated: bool) -> StoredProduct {
    let mut product = image(&format!("disk-{channel}.png"), 0, channel, "FD", "complete");
    product.bytes = if channel == "2" {
        encode_test_png(
            side,
            side,
            8,
            0,
            0,
            |x, y| u32::try_from(100 + (x + y) % 50).unwrap(),
            |_| 0,
        )
    } else {
        encode_test_png(side, side, 8, 0, 0, infrared, |_| 0)
    };
    product.record = product
        .record
        .replace("image.columns=8", &format!("image.columns={side}"))
        .replace("image.lines=8", &format!("image.lines={side}"));
    if navigated {
        // 0.3 degrees a pixel at 60 pixels: the scaling grows with the side.
        let scaling = 218_453 * side / 60;
        let offset = side / 2;
        let _ = write!(
            product.record,
            "lrit.segment.start_column=0\nlrit.segment.start_line=0\n\
             lrit.navigation.projection=geos(-75.0)\nlrit.navigation.column_scaling={scaling}\n\
             lrit.navigation.line_scaling={scaling}\nlrit.navigation.column_offset={offset}\n\
             lrit.navigation.line_offset={offset}\n"
        );
    }
    if channel != "2" {
        let text = CH13.replace('\\', "\\\\").replace('\n', "\\x0A");
        let _ = writeln!(product.record, "lrit.data_function={text}");
    }
    product
}

fn of(station: &Station, channel: &str) -> IndexedProduct {
    station
        .all()
        .into_iter()
        .find(|p| p.entry.channel.as_deref() == Some(channel) && p.parent_id.is_none())
        .unwrap()
}

fn version(station: &Station, id: &str) -> IndexedProduct {
    wait("the version is indexed", || {
        station.all().iter().any(|p| p.entry.id == id)
    });
    station
        .all()
        .into_iter()
        .find(|p| p.entry.id == id)
        .unwrap()
}

fn navigation_of(station: &Station, product: &IndexedProduct) -> Navigation {
    match station.index.navigation(product) {
        NavigationLookup::Georeferenced(n) => n,
        NavigationLookup::NotGeoreferenced(reason) => panic!("{reason}"),
    }
}

fn ready(found: InheritedLookup) -> crate::inherited::Inherited {
    match found {
        InheritedLookup::Ready(inherited) => *inherited,
        InheritedLookup::Unavailable(reason) => panic!("{reason}"),
    }
}

fn count_at(station: &Station, inherited: &crate::inherited::Inherited, x: u32, y: u32) -> u32 {
    let found = station.index.inherited_pixel(inherited, x, y).unwrap();
    let PixelLookup::Ready(pixel) = found.pixel else {
        panic!("{:?}", found.pixel);
    };
    u32::from(pixel.count.unwrap())
}

/// The false colour of the two channels, stored.
fn false_colour(station: &Station) -> IndexedProduct {
    let value = examples()
        .into_iter()
        .find(|e| e.id == "false-colour-fc")
        .unwrap()
        .recipe;
    let recipe = ImageIndex::composition_recipe(&value).unwrap();
    let sources = Sources {
        red: of(station, "2"),
        green: of(station, "13"),
        blue: of(station, "13"),
    };
    let saved = station.index.compose_save(&sources, &recipe).unwrap();
    version(station, &saved.version.id)
}

#[test]
fn an_enhanced_channel_inherits_the_navigation_and_the_counts_of_its_source() {
    let station = station();
    station.offer(disk("13", 60, true));
    wait("the original is indexed", || station.all().len() == 1);
    let source = of(&station, "13");
    let saved = station
        .index
        .enhance_save(
            &source,
            &ImageIndex::enhancement_chain(&json!([{"id": "invert"}])).unwrap(),
        )
        .unwrap();
    let derived = version(&station, &saved.id);
    let inherited = ready(station.index.inherited(&derived));
    assert_eq!((inherited.size, inherited.grid), ((60, 60), (60, 60)));
    let (from, navigation) = inherited.navigation.clone().unwrap();
    assert_eq!(from.id, source.entry.id);
    assert_eq!(from.channel.as_deref(), Some("13"));
    let own = navigation_of(&station, &source);
    for (x, y) in [(30, 30), (12, 41), (45, 20)] {
        let a = navigation
            .to_geographic(f64::from(x), f64::from(y))
            .unwrap();
        let b = own.to_geographic(f64::from(x), f64::from(y)).unwrap();
        assert_eq!(
            (a.latitude, a.longitude),
            (b.latitude, b.longitude),
            "({x}, {y})"
        );
    }
    let (values, _, calibration) = inherited.values.as_ref().unwrap();
    assert_eq!(values.id, source.entry.id);
    assert_eq!(calibration.quantity(), Quantity::BrightnessTemperature);
    for (x, y) in [(0, 0), (12, 41), (59, 59)] {
        assert_eq!(
            count_at(&station, &inherited, x, y),
            infrared(x as usize, y as usize)
        );
    }
    // The map layers of the version are those of its source, named.
    let OverlayLookup::Ready(geometry) = station.index.overlay(&derived, &[Layer::Borders], 10)
    else {
        panic!("not ready");
    };
    let OverlayLookup::Ready(original) = station.index.overlay(&source, &[Layer::Borders], 10)
    else {
        panic!("not ready");
    };
    assert_eq!(geometry.layers, original.layers);
    assert_eq!(geometry.navigation_from.unwrap().id, source.entry.id);
    assert_eq!(original.navigation_from, None);
    station.stop();
}

#[test]
fn a_false_colour_reads_the_infrared_where_the_pointed_pixel_is_after_the_alignment() {
    let station = station();
    // The visible channel has twice the pixels of the infrared: the grid is its size.
    station.offer(disk("2", 120, true));
    station.offer(disk("13", 60, true));
    wait("both originals are indexed", || station.all().len() == 2);
    let derived = false_colour(&station);
    let inherited = ready(station.index.inherited(&derived));
    assert_eq!((inherited.size, inherited.grid), ((120, 120), (120, 120)));
    // The navigation is the one of the source of the grid's size.
    let visible = of(&station, "2");
    let (from, navigation) = inherited.navigation.clone().unwrap();
    assert_eq!(from.id, visible.entry.id);
    assert_eq!(navigation, navigation_of(&station, &visible));
    // The values are the infrared's, read at the source pixel that holds the centre of the pointed
    // pixel: the grid pixel X is in source pixel floor((2X + 1) / 4).
    let (values, _, _) = inherited.values.as_ref().unwrap();
    assert_eq!(values.channel.as_deref(), Some("13"));
    assert_eq!(values.size, (60, 60));
    for ((x, y), (sx, sy)) in [
        ((0, 0), (0, 0)),
        ((1, 1), (0, 0)),
        ((2, 3), (1, 1)),
        ((77, 40), (38, 20)),
        ((119, 119), (59, 59)),
    ] {
        assert_eq!(
            count_at(&station, &inherited, x, y),
            infrared(sx, sy),
            "({x}, {y})"
        );
    }
    // Outside the version: no source pixel.
    assert!(station.index.inherited_pixel(&inherited, 120, 0).is_none());
    // Two originals stay decoded together: the version and its infrared source.
    let PixelLookup::Ready(colour) = station.index.pixel(&derived, 77, 40) else {
        panic!("no colour");
    };
    assert!(colour.colour.is_some());
    assert_eq!(count_at(&station, &inherited, 77, 40), infrared(38, 20));
    assert_eq!(
        station
            .index
            .shared
            .renditions
            .originals
            .lock()
            .unwrap()
            .count(),
        2
    );
    station.stop();
}

#[test]
fn a_grid_without_navigation_takes_the_navigation_of_the_other_source_scaled() {
    let station = station();
    station.offer(disk("2", 120, false));
    station.offer(disk("13", 60, true));
    wait("both originals are indexed", || station.all().len() == 2);
    let derived = false_colour(&station);
    let inherited = ready(station.index.inherited(&derived));
    let infrared_source = of(&station, "13");
    let (from, navigation) = inherited.navigation.clone().unwrap();
    assert_eq!(from.id, infrared_source.entry.id);
    assert_eq!(navigation.size(), (120, 120));
    let own = navigation_of(&station, &infrared_source);
    for (x, y) in [(60.0, 60.0), (30.0, 81.0), (95.0, 44.0)] {
        let a = navigation.to_geographic(x, y).unwrap();
        let b = own
            .to_geographic(x.mul_add(0.5, -0.25), y.mul_add(0.5, -0.25))
            .unwrap();
        assert!((a.latitude - b.latitude).abs() < 1e-9 && (a.longitude - b.longitude).abs() < 1e-9);
    }
    let OverlayLookup::Ready(geometry) = station.index.overlay(&derived, &[Layer::Borders], 10)
    else {
        panic!("not ready");
    };
    assert_eq!((geometry.width, geometry.height), (120, 120));
    assert!(!geometry.layers[0].1.is_empty());
    station.stop();
}

#[test]
fn a_version_that_cannot_inherit_says_why() {
    let station = station();
    station.offer(disk("2", 60, false));
    station.offer(disk("13", 60, true));
    wait("both originals are indexed", || station.all().len() == 2);
    let infrared_source = of(&station, "13");
    let reason = |product: &IndexedProduct| match station.index.inherited(product) {
        InheritedLookup::Unavailable(reason) => reason,
        InheritedLookup::Ready(_) => "ready",
    };
    // An original has its own record.
    assert_eq!(reason(&infrared_source), NOT_DERIVED);
    // A crop moved the pixels: no layers, and the overlay says why.
    let cropped = station
        .index
        .enhance_save(
            &infrared_source,
            &ImageIndex::enhancement_chain(
                &json!([{"id": "crop", "parameters": {"left": 2500, "right": 2500}}]),
            )
            .unwrap(),
        )
        .unwrap();
    let cropped = version(&station, &cropped.id);
    assert_eq!(reason(&cropped), MOVED);
    assert_eq!(
        station.index.overlay(&cropped, &[Layer::Borders], 10),
        OverlayLookup::NotGeoreferenced(MOVED)
    );
    // A version with no record (made before the processing history), or not of its sources' size.
    let inverted = station
        .index
        .enhance_save(
            &infrared_source,
            &ImageIndex::enhancement_chain(&json!([{"id": "invert"}])).unwrap(),
        )
        .unwrap();
    let inverted = version(&station, &inverted.id);
    let mut unrecorded = inverted.clone();
    unrecorded.entry.id = "0".repeat(32);
    assert_eq!(reason(&unrecorded), NO_RECIPE);
    let mut resized = inverted.clone();
    resized.entry.width = Some(59);
    assert_eq!(reason(&resized), SIZE_MISMATCH);
    // A false colour whose infrared source is gone: the infrared was both its only navigated and
    // its only calibrated source, so it has neither, and the overlay says why.
    let derived = false_colour(&station);
    swr_storage::index::remove_blocking(&station.index.shared.database, &infrared_source.entry.id)
        .unwrap();
    let inherited = ready(station.index.inherited(&derived));
    assert_eq!(inherited.navigation.as_ref().err(), Some(&NO_NAVIGATION));
    assert!(inherited.values.is_err());
    assert_eq!(
        station.index.overlay(&derived, &[Layer::Borders], 10),
        OverlayLookup::NotGeoreferenced(NO_NAVIGATION)
    );
    // The chain version of the removed source has no source left.
    assert_eq!(reason(&inverted), SOURCES_GONE);
    station.stop();
}
