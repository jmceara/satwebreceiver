// SPDX-License-Identifier: GPL-3.0-or-later

//! The `HimawariCast` images as the Image Manager reads them (task 373): the received segments of
//! `tests/data/himawaricast`, through the products of the plugin, to the attributes of the index, the
//! navigation, the coverage and the thumbnail.

#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::time::{Duration, SystemTime};

use swr_image::extract::{Record, extract};
use swr_image::{GeoPoint, Navigation, NavigationLookup};
use swr_plugin_himawaricast::images::{HRIT_IMAGE, Product, Products};
use swr_plugin_himawaricast::{PLUGIN_ID, PRODUCT_CATALOG};
use swr_storage::index::ReceptionStatus;
use swr_storage::{Area, files::FileReference};

/// The products of the three received files: one image each, with one segment of ten.
fn received_images() -> Vec<Product> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/himawaricast/himawaricast-hrit-segments-2020-09-20/input");
    let mut products = Products::default();
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        products.push(name, std::fs::read(&path).unwrap());
    }
    products.finish();
    std::iter::from_fn(|| products.next_product()).collect()
}

fn reference(product: &Product) -> FileReference {
    FileReference {
        area: Area::Products,
        path: format!("jcsat-2b/2020/09/20/{}/{}", product.kind, product.name),
        size: product.data.len() as u64,
        checksum: "00".repeat(32),
        layout_version: 1,
        satellite: Some("jcsat-2b".to_owned()),
        plugin: PLUGIN_ID.to_owned(),
        product_type: product.kind.to_owned(),
        product_time: SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_600_201),
        time_from_reception: false,
        stored_at: SystemTime::UNIX_EPOCH,
        reception: None,
        parent_id: None,
    }
}

#[test]
fn an_image_is_indexed_under_himawari_and_never_under_the_transmitting_satellite() {
    let images = received_images();
    let mut bands = Vec::new();
    for image in &images {
        let record = Record::parse(&image.record).unwrap();
        let entry = extract(
            &reference(image),
            Some(&record),
            &image.data,
            SystemTime::UNIX_EPOCH,
        );
        assert_eq!(entry.satellite.as_deref(), Some("himawari-9"));
        assert_eq!(entry.region.as_deref(), Some("FD"));
        assert_eq!(entry.product_type, HRIT_IMAGE);
        assert_eq!(entry.status, ReceptionStatus::Incomplete);
        assert_eq!((entry.width, entry.height), (Some(2750), Some(2750)));
        bands.push(entry.channel.unwrap());
    }
    bands.sort();
    assert_eq!(bands, ["B05", "B06", "B11"]);
}

#[test]
fn the_navigation_puts_the_disk_under_the_satellite() {
    for image in received_images() {
        let record = Record::parse(&image.record).unwrap();
        let NavigationLookup::Georeferenced(navigation) = Navigation::from_record(&record) else {
            panic!("no navigation: {}", image.record);
        };
        // [LRIT-IMG-18]: the centre of the 4 km images is at 1 374.5, counted from 0.
        let below = navigation.to_geographic(1374.5, 1374.5).unwrap();
        assert!(below.latitude.abs() < 0.01, "{below:?}");
        assert!((below.longitude - 140.7).abs() < 0.01, "{below:?}");
        // Hobart is in the last segment, which is the one received.
        let hobart = GeoPoint {
            latitude: -42.88,
            longitude: 147.33,
        };
        let (column, line) = navigation.to_pixel(hobart).unwrap();
        assert!((1374.5..2000.0).contains(&column) && (2200.0..2750.0).contains(&line));
    }
}

#[test]
fn a_thumbnail_is_made_of_the_sixteen_bit_image() {
    for image in received_images() {
        assert!(swr_image::thumbnail::make(&image.data, 64).is_ok());
    }
}

#[test]
fn the_catalog_describes_every_product_type_and_band() {
    let catalog = swr_image::Catalog::parse(PRODUCT_CATALOG).unwrap();
    let kinds: Vec<_> = catalog
        .product_kinds
        .iter()
        .map(|k| k.id.as_str())
        .collect();
    assert_eq!(kinds, swr_plugin_himawaricast::images::PRODUCT_TYPES);
    assert_eq!(
        catalog.channels.len(),
        swr_plugin_himawaricast::protocol::BANDS.len()
    );
    for band in swr_plugin_himawaricast::protocol::BANDS {
        assert!(catalog.channel(band).is_some(), "{band}");
    }
}
