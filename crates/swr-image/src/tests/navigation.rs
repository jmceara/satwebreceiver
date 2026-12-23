// SPDX-License-Identifier: GPL-3.0-or-later

//! Native navigation (task 245) through the real store, database and index, and on the real
//! GOES-19 full disk of the capture of 2026-11-14: its limb (external file, ignored test) and
//! landmarks read on it.

use std::fmt::Write as _;
use std::path::PathBuf;

use super::*;
use crate::navigation::{GeoPoint, Navigation, NavigationLookup, NavigationSource};

/// The navigation headers of the real full disk (segment 0), as the plugin writes them.
pub(super) const FULL_DISK: &str = "lrit.segment.start_column=0\nlrit.segment.start_line=0\n\
    lrit.navigation.projection=geos(-75.0)\nlrit.navigation.column_scaling=20425338\n\
    lrit.navigation.line_scaling=20425338\nlrit.navigation.column_offset=2711\n\
    lrit.navigation.line_offset=2711\n\
    lrit.ancillary=Satellite = G19;Region = Full Disk;perspective_point_height = 35786023.000000 meter;\
semi_major_axis = 6378137.000000 meter;semi_minor_axis = 6356752.314140 meter;sweep_angle_axis = x;\
x_scale_factor = 0.000056000 radian;x_add_offset = -0.151843995 radian;\
y_scale_factor = -0.000056000 radian;y_add_offset = 0.151843995 radian\n";

#[test]
fn the_navigation_of_a_product_comes_from_its_record() {
    let station = station();
    let mut product = image("a.png", 0, "C13", "Full Disk", "complete");
    product.record = product.record.replace(
        "image.columns=8\nimage.lines=8\n",
        "image.columns=5424\nimage.lines=5424\n",
    );
    let _ = write!(product.record, "{FULL_DISK}");
    station.offer(product);
    station.expect("indexed", |e| matches!(e, IndexEvent::Indexed { .. }));
    let product = station.all().remove(0);
    let NavigationLookup::Georeferenced(n) = station.index.navigation(&product) else {
        panic!("not georeferenced");
    };
    assert_eq!(n.source(), NavigationSource::FixedGrid);
    assert_eq!(n.size(), (5424, 5424));
    station.stop();
}

#[test]
fn a_product_without_navigation_is_not_georeferenced() {
    let station = station();
    station.offer(image("a.png", 0, "C13", "Full Disk", "complete"));
    station.offer(text("t.txt", 1));
    wait("two products", || station.all().len() == 2);
    for product in station.all() {
        assert!(matches!(
            station.index.navigation(&product),
            NavigationLookup::NotGeoreferenced(_)
        ));
    }
    station.stop();
}

/// The real GOES-19 channel 13 full disk of 2026-11-14 17:00:20 UTC, reconstructed by task 085
/// (`SWR_NAVIGATION_IMAGE`, or `samples/gallery-demo/png/` of the working copy).
fn real_full_disk() -> Option<crate::rendition::Image> {
    let path = std::env::var_os("SWR_NAVIGATION_IMAGE").map_or_else(
        || {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../samples/gallery-demo/png/GOES19_FD_CH13_20261114T170020Z.png")
        },
        PathBuf::from,
    );
    let bytes = std::fs::read(path).ok()?;
    Some(crate::rendition::decode::decode(bytes).unwrap())
}

pub(super) fn full_disk_navigation() -> Navigation {
    let record = crate::extract::Record::parse(&format!(
        "format=swr-product-record/1\nimage.columns=5424\nimage.lines=5424\n{FULL_DISK}"
    ))
    .unwrap();
    match Navigation::from_record(&record) {
        NavigationLookup::Georeferenced(n) => n,
        NavigationLookup::NotGeoreferenced(reason) => panic!("{reason}"),
    }
}

/// Space around the disk is one count (0 in this image, the value of its first pixel); the Earth is not. On
/// every line the first and last pixels that are not space must be where the navigation puts the
/// limb, to within 2 pixels.
#[test]
#[ignore = "needs the reconstructed real full disk of 2026-11-14 (samples/, not in the repository)"]
fn ext_the_limb_of_the_real_full_disk_is_where_the_navigation_puts_it() {
    let image = real_full_disk().expect("the real full disk");
    assert_eq!((image.width, image.height, image.channels), (5424, 5424, 1));
    let n = full_disk_navigation();
    let width = image.width;
    let space = image.pixels[0];
    let (mut lines, mut worst) = (0, 0_u32);
    for line in (40..5384_u32).step_by(16) {
        let start = (line * width) as usize;
        let row = &image.pixels[start..start + width as usize];
        let Some(first) = row.iter().position(|&v| v != space) else {
            continue;
        };
        let last = row.iter().rposition(|&v| v != space).unwrap();
        let seen = |c: &u32| n.to_geographic(f64::from(*c), f64::from(line)).is_some();
        let limb_left = (0..width).find(seen).unwrap();
        let limb_right = (0..width).rev().find(seen).unwrap();
        let first = u32::try_from(first).unwrap();
        let last = u32::try_from(last).unwrap();
        worst = worst
            .max(first.abs_diff(limb_left))
            .max(last.abs_diff(limb_right));
        lines += 1;
    }
    // On 2026-11-18: 334 lines, the largest difference 1 pixel.
    assert!(lines > 300, "{lines} lines");
    assert!(worst <= 2, "{lines} lines, worst difference {worst} pixels");
}

/// Coastline points and a lake read by eye on the real full disk of 2026-11-14 17:00:20 UTC (the
/// land and sea contrast of channel 13), at the pixel where each is seen on the image. The
/// navigation must put each within 3 pixels of that (6 km at nadir): the precision of reading a coast
/// on 2 km pixels. On 2026-11-18 the largest difference was 1.8 pixels (Cabo San Lucas). Florida,
/// Yucatán, Cuba, Cape Horn and the Valdés peninsula were under cloud and are not used.
pub(super) const LANDMARKS: &[(&str, f64, f64, f64, f64)] = &[
    // (name, latitude, longitude, column on the image, line on the image)
    (
        "Cabo San Lucas, tip of Baja California",
        22.88,
        -109.91,
        1108.5,
        1534.0,
    ),
    (
        "Punta Pariñas, westernmost point of South America",
        -4.68,
        -81.33,
        2364.0,
        2969.0,
    ),
    ("Cap-Vert, Dakar", 14.72, -17.50, 5088.0, 1971.5),
    ("Lake Titicaca, centre", -15.90, -69.40, 3006.8, 3570.3),
    (
        "Brazilian east coast at 5.48° S (Cabo de São Roque)",
        -5.48,
        -35.26,
        4648.5,
        3001.0,
    ),
];

#[test]
fn landmarks_read_on_the_real_full_disk_are_where_the_navigation_puts_them() {
    let n = full_disk_navigation();
    for (name, latitude, longitude, column, line) in LANDMARKS {
        let (c, l) = n
            .to_pixel(GeoPoint {
                latitude: *latitude,
                longitude: *longitude,
            })
            .unwrap();
        assert!(
            (c - column).abs() <= 3.0 && (l - line).abs() <= 3.0,
            "{name}: navigation {c:.1}, {l:.1}; image {column}, {line}"
        );
        // And back: the pixel read on the image is within 0.1° of the landmark.
        let p = n.to_geographic(*column, *line).unwrap();
        assert!(
            (p.latitude - latitude).abs() < 0.1 && (p.longitude - longitude).abs() < 0.1,
            "{name}: {p:?}"
        );
    }
}
