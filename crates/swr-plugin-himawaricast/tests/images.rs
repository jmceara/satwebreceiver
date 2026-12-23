// SPDX-License-Identifier: GPL-3.0-or-later

//! The products (task 373): the three received segments, and whole images made of synthetic segments
//! laid out as the received ones.

#![allow(clippy::unwrap_used, clippy::cast_possible_truncation)]

mod common;

use common::received_segments;
use proptest::prelude::*;
use swr_plugin_himawaricast::bzip2::decompress;
use swr_plugin_himawaricast::images::{
    GRID_FILE, HRIT_IMAGE, LRIT_IMAGE, MAX_RECORD_OCTETS, OBSERVATION_FILE, OTHER_FILE, Product,
    Products, ProductsConfig, SEGMENT_FILE, WIND_FILE,
};
use swr_plugin_himawaricast::protocol::MAX_DECOMPRESSED_OCTETS;
use swr_plugin_himawaricast::segment::{Segment, SegmentName};
use swr_plugin_himawaricast::testing::image_segment;

const COLUMNS: u16 = 30;
const LINES: u16 = 3;

fn name(band: &str, time: &str, number: u8) -> String {
    format!("IMG_DK01{band}_{time}_{number:03}.bz2")
}

fn segment(number: u8) -> Vec<u8> {
    image_segment(number, 10, COLUMNS, LINES, |x, y| x * 7 + y * 11)
}

fn drain(products: &mut Products) -> Vec<Product> {
    std::iter::from_fn(|| products.next_product()).collect()
}

fn value<'a>(product: &'a Product, key: &str) -> Option<&'a str> {
    product
        .record
        .lines()
        .find_map(|l| l.strip_prefix(key)?.strip_prefix('='))
}

/// Size, significant bits and samples of a 16-bit grayscale PNG.
fn read_png(png: &[u8]) -> (usize, usize, u8, Vec<u16>) {
    let be = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap()) as usize;
    let (width, height) = (be(16), be(20));
    assert_eq!(png[24..26], [16, 0]);
    let (mut at, mut stream, mut bits) = (8, Vec::new(), 16);
    while at < png.len() {
        let data = &png[at + 8..at + 8 + be(at)];
        match &png[at + 4..at + 8] {
            b"IDAT" => stream.extend_from_slice(data),
            b"sBIT" => bits = data[0],
            _ => {}
        }
        at += 12 + data.len();
    }
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib(&stream).unwrap();
    let stride = width * 2 + 1;
    let mut rows = vec![vec![0_u8; width * 2]; height + 1];
    for y in 0..height {
        let line = &raw[y * stride..(y + 1) * stride];
        for i in 0..width * 2 {
            let left = if i < 2 { 0 } else { rows[y + 1][i - 2] };
            let corner = if i < 2 { 0 } else { rows[y][i - 2] };
            let up = rows[y][i];
            let predicted = match line[0] {
                0 => 0,
                1 => left,
                2 => up,
                3 => left.midpoint(up),
                _ => {
                    let p = i32::from(left) + i32::from(up) - i32::from(corner);
                    [left, up, corner]
                        .into_iter()
                        .min_by_key(|v| (p - i32::from(*v)).abs())
                        .unwrap()
                }
            };
            rows[y + 1][i] = line[i + 1].wrapping_add(predicted);
        }
    }
    let samples = rows[1..].concat();
    let samples = samples
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_be_bytes(*c))
        .collect();
    (width, height, bits, samples)
}

#[test]
fn the_headers_of_the_received_segments_are_read() {
    for (name, data) in received_segments() {
        let file = decompress(&data, MAX_DECOMPRESSED_OCTETS).unwrap();
        let segment = Segment::read(&file).unwrap();
        let g = segment.geometry;
        assert_eq!((g.columns, g.lines, g.sample_octets), (2750, 275, 2));
        assert_eq!((g.segments, segment.number), (10, 10));
        assert_eq!(segment.projection, "GEOS(140.70)");
        assert_eq!(segment.navigation, [10_233_137, 10_233_137, 1375, 1375]);
        assert!(segment.data_function.starts_with(b"$HALFTONE:=16"));
        assert_eq!(SegmentName::parse(&name).unwrap().number, 10);
    }
}

#[test]
fn a_received_segment_alone_gives_an_incomplete_image_with_its_own_samples() {
    for (name, data) in received_segments() {
        let file = decompress(&data, MAX_DECOMPRESSED_OCTETS).unwrap();
        let sent: Vec<u16> = file[file.len() - 2750 * 275 * 2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes(*c))
            .collect();
        let mut products = Products::default();
        products.push(&name, data);
        assert!(drain(&mut products).is_empty());
        products.finish();
        let found = drain(&mut products);
        let [image] = &found[..] else {
            panic!("{} products", found.len());
        };
        let (width, height, bits, samples) = read_png(&image.data);
        assert_eq!((width, height, bits), (2750, 2750, 10));
        assert!(samples[..2750 * 2475].iter().all(|&s| s == 0));
        assert_eq!(samples[2750 * 2475..], sent);
        assert!(!image.complete);
        assert_eq!(value(image, "status"), Some("incomplete"));
        assert_eq!(value(image, "image.closed"), Some("end-of-stream"));
        assert_eq!(value(image, "image.missing_lines"), Some("0-2474"));
        assert_eq!(value(image, "image.segments_received"), Some("1"));
        assert_eq!(value(image, "image.satellite"), Some("HIMAWARI-9"));
        assert_eq!(value(image, "image.channel"), Some(&name[8..11]));
        assert_eq!(value(image, "image.time_utc"), Some("2020-09-20T11:10:00Z"));
        let function = value(image, "lrit.data_function").unwrap();
        assert!(function.contains("\\x0D_UNIT:="), "{function}");
        assert!(image.record.len() < MAX_RECORD_OCTETS);
    }
}

#[test]
fn ten_segments_in_any_order_are_one_image() {
    let mut products = Products::default();
    for number in [3, 10, 1, 7, 2, 9, 4, 6, 8, 5] {
        assert!(drain(&mut products).is_empty());
        products.push(&name("IR1", "202612231500", number), segment(number));
    }
    let found = drain(&mut products);
    assert_eq!(found.len(), 1);
    let image = &found[0];
    assert_eq!(image.name, "IMG_DK01IR1_202612231500.png");
    assert_eq!(image.kind, HRIT_IMAGE);
    assert!(image.complete);
    assert_eq!(value(image, "status"), Some("complete"));
    assert_eq!(value(image, "image.closed"), Some("complete"));
    assert_eq!(value(image, "image.missing_segments"), None);
    assert_eq!(value(image, "reason"), None);
    let (width, height, _, samples) = read_png(&image.data);
    assert_eq!((width, height), (30, 30));
    let expected: Vec<u16> = (0..30)
        .flat_map(|y| (0..30).map(move |x| x * 7 + y * 11))
        .collect();
    assert_eq!(samples, expected);
    products.finish();
    assert!(drain(&mut products).is_empty());
}

#[test]
fn missing_segments_are_named_and_repeated_ones_ignored() {
    let mut products = Products::default();
    for number in [1, 2, 2, 5, 6, 7, 8, 10] {
        products.push(&name("B09", "202612231500", number), segment(number));
    }
    products.finish();
    let found = drain(&mut products);
    let image = &found[0];
    assert_eq!(value(image, "image.missing_segments"), Some("3,4,9"));
    assert_eq!(value(image, "image.missing_lines"), Some("6-11,24-26"));
    assert_eq!(value(image, "image.missing_line_count"), Some("9"));
    // A segment that comes after its image was closed opens nothing.
    products.push(&name("B09", "202612231500", 3), segment(3));
    products.finish();
    assert!(drain(&mut products).is_empty());
    let counters = products.counters();
    assert_eq!((counters.segments, counters.repeated), (7, 2));
    assert_eq!(counters.images_incomplete, 1);
}

#[test]
fn the_lrit_copy_is_an_image_of_its_own_with_the_time_of_the_observation() {
    let mut products = Products::default();
    for number in 1..=10 {
        products.push(&name("VIS", "202612231500", number), segment(number));
        products.push(&name("VIS", "202612231501", number), segment(number));
    }
    let found = drain(&mut products);
    let kinds: Vec<_> = found.iter().map(|p| p.kind).collect();
    assert_eq!(kinds, [HRIT_IMAGE, LRIT_IMAGE]);
    for image in &found {
        assert_eq!(value(image, "image.time_utc"), Some("2026-12-23T15:00:00Z"));
    }
}

#[test]
fn an_old_image_is_closed_by_a_newer_observation() {
    let mut products = Products::default();
    products.push(&name("IR1", "202612312340", 1), segment(1));
    products.push(&name("IR1", "202701010000", 1), segment(1));
    assert_eq!((drain(&mut products).len(), products.open_images()), (0, 2));
    products.push(&name("IR3", "202701010010", 1), segment(1));
    let found = drain(&mut products);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].name, "IMG_DK01IR1_202612312340.png");
    assert_eq!(value(&found[0], "image.closed"), Some("superseded"));
    assert_eq!(products.open_images(), 2);
}

#[test]
fn the_bounds_close_the_oldest_image() {
    let small = ProductsConfig {
        max_open_images: 1,
        ..ProductsConfig::default()
    };
    let light = ProductsConfig {
        max_held_octets: segment(1).len(),
        ..ProductsConfig::default()
    };
    for config in [small, light] {
        let mut products = Products::new(config);
        products.push(&name("IR1", "202612231510", 1), segment(1));
        products.push(&name("IR1", "202612231500", 1), segment(1));
        let found = drain(&mut products);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "IMG_DK01IR1_202612231500.png");
        assert_eq!(value(&found[0], "image.closed"), Some("evicted"));
    }
}

#[test]
fn an_image_too_large_is_delivered_as_its_segments() {
    let pixels = ProductsConfig {
        max_pixels: 899,
        ..ProductsConfig::default()
    };
    let octets = ProductsConfig {
        max_image_octets: 100,
        ..ProductsConfig::default()
    };
    for config in [pixels, octets] {
        let mut products = Products::new(config);
        for number in 1..=10 {
            products.push(&name("VIS", "202612231500", number), segment(number));
        }
        let found = drain(&mut products);
        assert_eq!(found.len(), 10);
        for (product, number) in found.iter().zip(1..) {
            assert_eq!(product.name, name("VIS", "202612231500", number));
            assert_eq!(product.kind, SEGMENT_FILE);
            assert_eq!(product.data, segment(number));
            assert!(product.complete);
            assert!(value(product, "reason").unwrap().contains("larger"));
            assert_eq!(value(product, "image.satellite"), Some("HIMAWARI-9"));
            assert_eq!(value(product, "image.format"), None);
        }
        assert_eq!(products.counters().unusable, 0);
    }
}

#[test]
fn a_segment_that_contradicts_itself_is_delivered_as_received() {
    let good = segment(4);
    let at = 16 + 9 + 51;
    let changed = |offset: usize, octet: u8| {
        let mut file = good.clone();
        file[offset] = octet;
        file
    };
    let cases = [
        ("another number", segment(5)),
        ("compressed", changed(16 + 8, 1)),
        ("12 bits", changed(16 + 3, 12)),
        ("file type", changed(3, 2)),
        ("no segment", changed(at + 3, 0)),
        ("another place", changed(at + 6, 9)),
        ("cut", good[..good.len() - 1].to_vec()),
        ("no headers", b"BZh".to_vec()),
        ("empty", Vec::new()),
    ];
    for (what, file) in cases {
        let mut products = Products::default();
        products.push(&name("IR1", "202612231500", 4), file.clone());
        let found = drain(&mut products);
        assert_eq!(found.len(), 1, "{what}");
        assert_eq!((found[0].kind, &found[0].data), (SEGMENT_FILE, &file));
        assert_eq!(value(&found[0], "status"), Some("not-extracted"), "{what}");
        assert!(!found[0].complete);
        assert_eq!(
            (products.open_images(), products.counters().unusable),
            (0, 1)
        );
    }
    // One of another size than the segments already there.
    let mut products = Products::default();
    products.push(&name("IR1", "202612231500", 1), segment(1));
    let foreign = image_segment(2, 10, COLUMNS + 1, LINES, |_, _| 0);
    products.push(&name("IR1", "202612231500", 2), foreign);
    assert_eq!(drain(&mut products)[0].kind, SEGMENT_FILE);
    assert_eq!(products.open_images(), 1);
}

#[test]
fn other_files_are_delivered_as_received_and_said_not_decoded() {
    let mut products = Products::default();
    let cases = [
        ("GS200706.Z06.bz2", GRID_FILE),
        ("essential_1_202007060900.tar.bz2", OBSERVATION_FILE),
        ("essential_2_202007060900.tar.bz2", WIND_FILE),
        ("GSM.bz2", OTHER_FILE),
        ("IMG_DK01B01_202007060900_001.bz2", OTHER_FILE),
    ];
    for (name, kind) in cases {
        products.push(name, b"not read".to_vec());
        let found = drain(&mut products);
        assert_eq!((found[0].name.as_str(), found[0].kind), (name, kind));
        assert_eq!(found[0].data, b"not read");
        assert_eq!(value(&found[0], "size"), Some("8"));
        assert!(found[0].record.contains("not decoded"));
        assert_eq!(value(&found[0], "image.satellite"), None);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Any name and any octets give one product or an open image, never a panic, and a record of
    /// whole lines.
    #[test]
    fn any_file_is_accounted_for(
        name in "(IMG_DK01(VIS|IR1|B0[0-9])_[0-9]{12}_0[0-9]{2}|[A-Za-z0-9._é-]{0,40})(\\.bz2)?",
        data in prop::collection::vec(any::<u8>(), 0..300),
        real in any::<bool>(),
        change in prop::option::of((0_usize..120, any::<u8>())),
    ) {
        let mut file = if real { segment(3) } else { data };
        if let Some((at, octet)) = change
            && let Some(place) = file.get_mut(at)
        {
            *place = octet;
        }
        let mut products = Products::default();
        products.push(&name, file);
        products.finish();
        let found = drain(&mut products);
        prop_assert_eq!(found.len(), 1);
        for line in found[0].record.lines() {
            prop_assert!(line.contains('=') && line.is_ascii());
        }
    }

    /// A segment is placed only where its record says, whatever the record.
    #[test]
    fn a_segment_record_is_taken_only_when_it_agrees(record in any::<[u8; 4]>()) {
        let mut file = segment(3);
        let at = 16 + 9 + 51 + 3;
        file[at..at + 4].copy_from_slice(&record);
        let first = u32::from(u16::from_be_bytes([record[2], record[3]]));
        let agrees = record[0] >= 1
            && record[0] <= record[1]
            && record[1] <= 40
            && first == (u32::from(record[0]) - 1) * u32::from(LINES) + 1;
        prop_assert_eq!(Segment::read(&file).is_ok(), agrees);
    }
}
