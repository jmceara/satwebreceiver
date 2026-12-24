// SPDX-License-Identifier: GPL-3.0-or-later

//! The marked file (task 394) of a product of the real store and index: made beside the renditions,
//! never listed as a product, and gone when the product is removed.

use super::*;
use crate::thumbnail::tests::encode_test_png;
use crate::watermark::Mark;

#[test]
fn a_product_gets_a_marked_file_that_is_no_product_and_goes_with_it() {
    let station = station();
    let mut stored = image("a.png", 0, "C13", "Full Disk", "complete");
    stored.bytes = encode_test_png(200, 100, 8, 0, 0, |_, _| 10, |_| 0);
    stored.record = stored
        .record
        .replace("image.columns=8", "image.columns=200")
        .replace("image.lines=8", "image.lines=100");
    station.offer(stored);
    wait("the product is indexed", || !station.all().is_empty());
    let product = station.all().remove(0);

    let mut settings = swr_config::Watermark::default();
    settings.text.content = "{station} {satellite} {channel} {time}".to_owned();
    let mark = Mark::new(&settings, "My station", station.dir.path()).unwrap();
    let facts = mark.facts(&product.entry);
    assert_eq!(facts.get("station"), Some("My station"));
    assert_eq!(facts.get("satellite"), Some("GOES-19"));
    assert_eq!(facts.get("channel"), Some("C13"));
    assert!(facts.get("time").unwrap().ends_with(" UTC"));

    let original = station.root.join(&product.path);
    let before = std::fs::read(&original).unwrap();
    assert_eq!(station.index.marked_file(&product, &mark), None);
    let path = station.index.mark_product(&product, &mark, 85).unwrap();
    assert_eq!(
        station.index.marked_file(&product, &mark),
        Some(path.clone())
    );
    assert!(!path.starts_with(&station.root));
    assert_ne!(std::fs::read(&path).unwrap(), before);
    assert_eq!(std::fs::read(&original).unwrap(), before);
    assert_eq!(station.all().len(), 1);

    station.removed.publish(ProductRemoved {
        id: product.entry.id.clone(),
    });
    wait("the marked file is deleted", || !path.exists());
    assert_eq!(station.index.marked_file(&product, &mark), None);
    station.stop();
}
