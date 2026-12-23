// SPDX-License-Identifier: GPL-3.0-or-later

//! Physical values (task 244) through the real store, database and index: the calibration of a
//! product read from its record, the count of a pixel of the original, a missing line marked as not
//! received, and the decoded original kept for a short time only.

use std::fmt::Write as _;
use std::time::Instant;

use super::*;
use crate::calibration::{Direction, Quantity};
use crate::pixel::{KEEP, PixelLookup};
use crate::thumbnail::tests::encode_test_png;

const CH13: &str = include_str!("../../tests/data/data-functions/ch13.txt");

/// The function as the plugin writes it into a record value.
fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\n', "\\x0A")
}

/// A decodable 8-bit image whose pixel at (x, y) is `(x * 7 + y * 13) % 256`.
fn pixel_value(x: usize, y: usize) -> u32 {
    u32::try_from((x * 7 + y * 13) % 256).unwrap()
}

fn calibrated(name: &str, minute: u64, extra: &str) -> StoredProduct {
    let mut product = image(name, minute, "C13", "Full Disk", "complete");
    product.bytes = encode_test_png(19, 11, 8, 0, 0, pixel_value, |_| 0);
    product.record = product
        .record
        .replace("image.columns=8", "image.columns=19");
    product.record = product.record.replace("image.lines=8", "image.lines=11");
    let _ = write!(
        product.record,
        "lrit.data_function={}\n{extra}",
        escaped(CH13)
    );
    product
}

fn index_one(station: &Station, product: StoredProduct) -> IndexedProduct {
    station.offer(product);
    station.expect("indexed", |e| matches!(e, IndexEvent::Indexed { .. }));
    station.all().remove(0)
}

#[test]
fn the_calibration_of_a_product_comes_from_the_function_in_its_record() {
    let station = station();
    let product = index_one(&station, calibrated("a.png", 0, ""));
    let calibration = station.index.calibration(&product).unwrap().unwrap();
    assert_eq!(calibration.quantity(), Quantity::BrightnessTemperature);
    assert_eq!(calibration.unit(), "K");
    assert_eq!(calibration.direction(), Direction::Decreasing);
    assert!((calibration.value_of(255).unwrap() - 89.62).abs() < 1e-9);
    assert!((calibration.value_of(0).unwrap() - 340.3495).abs() < 1e-9);
    station.stop();
}

#[test]
fn a_product_without_a_function_or_with_a_broken_one_has_no_physical_value() {
    let station = station();
    // No function in the record: none, not an error.
    let plain = index_one(&station, image("a.png", 0, "C13", "Full Disk", "complete"));
    assert_eq!(station.index.calibration(&plain).unwrap(), None);
    // A function that is not a scale: refused.
    let mut broken = image("b.png", 1, "C13", "Full Disk", "complete");
    broken
        .record
        .push_str("lrit.data_function=$HALFTONE:=8\\x0A0:=1\\x0A1:=3\\x0A2:=2\\x0A\n");
    station.offer(broken);
    wait("two products", || station.all().len() == 2);
    let rows = station.all();
    let broken = rows.iter().find(|p| p.path.ends_with("b.png")).unwrap();
    assert!(station.index.calibration(broken).is_err());
    station.stop();
}

#[test]
fn the_count_of_a_pixel_is_the_transmitted_one() {
    let station = station();
    let product = index_one(&station, calibrated("a.png", 0, ""));
    for (x, y) in [(0, 0), (18, 10), (5, 3), (17, 0), (0, 10)] {
        match station.index.pixel(&product, x, y) {
            PixelLookup::Ready(pixel) => {
                assert_eq!((pixel.x, pixel.y), (x, y));
                assert_eq!(
                    u32::from(pixel.count.unwrap()),
                    pixel_value(x as usize, y as usize)
                );
                assert!(pixel.received);
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(
        station.index.pixel(&product, 19, 0),
        PixelLookup::OutOfRange {
            width: 19,
            height: 11
        }
    );
    assert_eq!(
        station.index.pixel(&product, 0, 11),
        PixelLookup::OutOfRange {
            width: 19,
            height: 11
        }
    );
    station.stop();
}

#[test]
fn a_line_that_was_not_received_is_not_a_measurement() {
    let station = station();
    let product = index_one(
        &station,
        calibrated(
            "a.png",
            0,
            "image.segments=2\nimage.segments_received=1\nimage.missing_lines=4-6\n",
        ),
    );
    let received = |y| match station.index.pixel(&product, 2, y) {
        PixelLookup::Ready(pixel) => pixel.received,
        other => panic!("{other:?}"),
    };
    assert!(received(3) && received(7));
    assert!(!received(4) && !received(5) && !received(6));
    station.stop();
}

#[test]
fn only_an_original_of_eight_bits_has_a_pixel_readout() {
    let station = station();
    let mut sixteen = calibrated("a.png", 0, "");
    sixteen.bytes = encode_test_png(
        19,
        11,
        16,
        0,
        0,
        |x, y| u32::try_from(x * 100 + y).unwrap(),
        |_| 0,
    );
    let product = index_one(&station, sixteen);
    assert!(matches!(
        station.index.pixel(&product, 0, 0),
        PixelLookup::Unavailable(reason) if reason.contains("8 bits")
    ));
    station.stop();
}

#[test]
fn a_file_that_is_not_an_image_or_cannot_be_decoded_gives_a_reason_not_a_value() {
    let station = station();
    station.offer(text("w.txt", 0));
    station.expect("indexed", |e| matches!(e, IndexEvent::Indexed { .. }));
    let words = station.all().remove(0);
    assert_eq!(station.index.pixel(&words, 0, 0), PixelLookup::NotAnImage);
    // The header says 8 bits, the data is not a PNG the decoder reads.
    let corrupt = calibrated("c.png", 1, "");
    let mut bytes = corrupt.bytes.clone();
    bytes.truncate(bytes.len() - 30);
    let product = index_one_more(&station, StoredProduct { bytes, ..corrupt }, "c.png");
    assert!(matches!(
        station.index.pixel(&product, 0, 0),
        PixelLookup::Unavailable(_)
    ));
    station.stop();
}

fn index_one_more(station: &Station, product: StoredProduct, name: &str) -> IndexedProduct {
    station.offer(product);
    wait("indexed", || {
        station.all().iter().any(|p| p.path.ends_with(name))
    });
    station
        .all()
        .into_iter()
        .find(|p| p.path.ends_with(name))
        .unwrap()
}

#[test]
fn two_originals_are_kept_for_the_next_pixel_and_released_when_idle_or_replaced() {
    let station = station();
    let first = index_one(&station, calibrated("a.png", 0, ""));
    let kept = || {
        station
            .index
            .shared
            .renditions
            .originals
            .lock()
            .unwrap()
            .is_kept()
    };
    assert!(!kept());
    let PixelLookup::Ready(_) = station.index.pixel(&first, 1, 1) else {
        panic!("no pixel");
    };
    assert!(kept());
    // Deleting the file does not matter while the decoded original is in memory: the second
    // request is answered from memory.
    let file = (station.index.shared.directories)(first.area).join(&first.path);
    let backup = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    assert!(matches!(
        station.index.pixel(&first, 2, 2),
        PixelLookup::Ready(_)
    ));
    std::fs::write(&file, backup).unwrap();
    // Idle: released after KEEP, not before.
    let now = Instant::now();
    station
        .index
        .shared
        .renditions
        .originals
        .lock()
        .unwrap()
        .release_idle(now + KEEP / 2);
    assert!(kept());
    station
        .index
        .shared
        .renditions
        .originals
        .lock()
        .unwrap()
        .release_idle(now + KEEP + std::time::Duration::from_secs(1));
    assert!(!kept());
    // Two originals are kept (a derived version and the source of its values, task 292); a third
    // replaces the least recent.
    let count = || {
        station
            .index
            .shared
            .renditions
            .originals
            .lock()
            .unwrap()
            .count()
    };
    let second = index_one_more(&station, calibrated("b.png", 1, ""), "b.png");
    let third = index_one_more(&station, calibrated("c.png", 2, ""), "c.png");
    let PixelLookup::Ready(_) = station.index.pixel(&first, 0, 0) else {
        panic!("no pixel");
    };
    let PixelLookup::Ready(pixel) = station.index.pixel(&second, 3, 4) else {
        panic!("no pixel");
    };
    assert_eq!(u32::from(pixel.count.unwrap()), pixel_value(3, 4));
    assert_eq!(count(), crate::pixel::KEPT);
    let PixelLookup::Ready(_) = station.index.pixel(&third, 0, 0) else {
        panic!("no pixel");
    };
    assert_eq!(count(), crate::pixel::KEPT);
    // The first was the least recent: it was released, so without its file it has no pixel.
    let backup = std::fs::read(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    assert!(matches!(
        station.index.pixel(&first, 0, 0),
        PixelLookup::Unavailable(_)
    ));
    std::fs::write(&file, backup).unwrap();
    station.stop();
}
