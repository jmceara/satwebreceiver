// SPDX-License-Identifier: GPL-3.0-or-later

//! The legend and the caption band (task 248) through the real store and workers: the legend of a
//! channel 13 gradient is read from the chain, and the chain with `annotate` stores a picture with
//! the band below the image.

use std::fmt::Write as _;

use serde_json::json;

use super::*;
use crate::thumbnail::tests::encode_test_png;

const CH13: &str = include_str!("../../tests/data/data-functions/ch13.txt");

fn value(x: usize, y: usize) -> u32 {
    u32::try_from((x * 7 + y * 5) % 256).unwrap()
}

fn channel_13(name: &str, width: u32, height: u32) -> StoredProduct {
    let mut product = image(name, 0, "C13", "Full Disk", "complete");
    product.bytes = encode_test_png(width, height, 8, 0, 0, value, |_| 0);
    product.record = product
        .record
        .replace("image.columns=8", &format!("image.columns={width}"))
        .replace("image.lines=8", &format!("image.lines={height}"));
    let text = CH13.replace('\\', "\\\\").replace('\n', "\\x0A");
    let _ = writeln!(product.record, "lrit.data_function={text}");
    product
}

fn index_one(station: &Station, product: StoredProduct) -> IndexedProduct {
    station.offer(product);
    wait("the product is indexed", || !station.all().is_empty());
    station.all().remove(0)
}

#[test]
fn the_legend_of_a_channel_13_chain_has_the_238_kelvin_step_and_the_facts_of_the_product() {
    let station = station();
    let product = index_one(&station, channel_13("legend.png", 300, 40));
    let chain = json!([{"id": "gradient", "parameters": {"preset": "goestools-ir"}},
                       {"id": "annotate"}]);
    let view = station.index.enhance_legend(&product, &chain).unwrap();
    let legend = view.legend.unwrap();
    assert_eq!(legend.unit(), "K");
    assert_eq!(legend.hard_steps(), [238_000]);
    let ticks = legend.ticks(7);
    assert!(ticks.iter().any(|t| t.hard_step && t.text == "238"));
    let facts = view.facts.unwrap();
    assert_eq!(facts.get("satellite"), Some("goes-19"));
    assert_eq!(facts.get("channel"), Some("C13"));
    assert!(facts.get("time").unwrap().ends_with(" UTC"));
    // A grayscale chain has no legend.
    let gray = station
        .index
        .enhance_legend(&product, &json!([{"id": "invert"}]))
        .unwrap();
    assert!(gray.legend.is_none());
    station.stop();
}

#[test]
fn a_chain_with_annotate_stores_the_image_with_the_band_below_it() {
    let station = station();
    let product = index_one(&station, channel_13("band.png", 300, 40));
    let plain = ImageIndex::enhancement_chain(&json!([{"id": "gradient"}])).unwrap();
    let with_band =
        ImageIndex::enhancement_chain(&json!([{"id": "gradient"}, {"id": "annotate"}])).unwrap();
    let a = station.index.enhance_save(&product, &plain).unwrap();
    let b = station.index.enhance_save(&product, &with_band).unwrap();
    assert!(b.created);
    assert_ne!(a.id, b.id);
    assert_eq!((b.width, b.channels), (300, 3));
    assert_eq!(a.height, 40);
    assert!(b.height > 40);
    station.stop();
}
