// SPDX-License-Identifier: GPL-3.0-or-later

//! Image enhancement (task 096) through the real store, database, index and worker: the preview, the
//! derived version stored with its parent and its chain, the original left byte for byte as it was,
//! the depth the original was transmitted with, the refusals, and the bounded queue.

use serde_json::{Value, json};
use swr_storage::metadata;

use super::*;
use crate::enhance::{EnhanceError, Enhancer, QUEUE_CAPACITY};
use crate::rendition::decode::{decode, decode_samples};
use crate::thumbnail::tests::encode_test_png;

fn value(x: usize, y: usize) -> u32 {
    u32::try_from((x * 7 + y * 5) % 256).unwrap()
}

fn real(name: &str, minute: u64, width: u32, height: u32) -> StoredProduct {
    let mut product = image(name, minute, "C13", "Full Disk", "complete");
    product.bytes = encode_test_png(width, height, 8, 0, 0, value, |_| 0);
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

fn chain(value: &Value) -> swr_image_proc::Chain {
    ImageIndex::enhancement_chain(value).unwrap()
}

fn derived_of(station: &Station, id: &str) -> Vec<(String, FileReference)> {
    runtime()
        .block_on(files::derived_of(&station.database, id))
        .unwrap()
}

fn original_bytes(station: &Station, product: &IndexedProduct) -> Vec<u8> {
    std::fs::read(station.root.join(&product.path)).unwrap()
}

#[test]
fn a_preview_shows_the_chain_on_the_original_and_an_empty_chain_shows_the_original() {
    let station = station();
    let product = index_one(&station, real("a.png", 0, 40, 30));
    let inverted = station
        .index
        .enhance_preview(&product, &chain(&json!([{"id": "invert"}])), 2_048)
        .unwrap();
    assert_eq!((inverted.width, inverted.height), (40, 30));
    assert_eq!((inverted.source_width, inverted.source_height), (40, 30));
    assert!(!inverted.reduced);
    let picture = decode(inverted.png).unwrap();
    for y in 0..30 {
        for x in 0..40 {
            assert_eq!(u32::from(picture.pixels[y * 40 + x]), 255 - value(x, y));
        }
    }
    let plain = station
        .index
        .enhance_preview(&product, &chain(&json!([])), 2_048)
        .unwrap();
    let plain = decode(plain.png).unwrap();
    assert_eq!(u32::from(plain.pixels[3 * 40 + 5]), value(5, 3));
    assert_eq!(station.index.enhance_status().previews, 2);
    station.stop();
}

#[test]
fn a_preview_is_made_on_a_reduced_image_and_shows_the_area_the_version_will_have() {
    let station = station();
    let product = index_one(&station, real("a.png", 0, 400, 300));
    let steps =
        json!([{"id": "crop", "parameters": {"left": 2500, "right": 2500}}, {"id": "rotate"}]);
    let preview = station
        .index
        .enhance_preview(&product, &chain(&steps), 100)
        .unwrap();
    assert!(preview.reduced);
    assert_eq!((preview.source_width, preview.source_height), (400, 300));
    // 100 x 75 reduced, half of the width kept (50), turned: 75 x 50.
    assert_eq!((preview.width, preview.height), (75, 50));
    let saved = station
        .index
        .enhance_save(&product, &chain(&steps))
        .unwrap();
    // 400 x 300, half of the width kept (200), turned: 300 x 200.
    assert_eq!((saved.width, saved.height), (300, 200));
    station.stop();
}

#[test]
fn the_preview_of_the_whole_image_is_the_display_of_the_stored_version() {
    let station = station();
    let product = index_one(&station, real("a.png", 0, 64, 48));
    let steps = json!([{"id": "levels", "parameters": {"blackPoint": 1000, "whitePoint": 8000}}, {"id": "flip"}]);
    let preview = station
        .index
        .enhance_preview(&product, &chain(&steps), 2_048)
        .unwrap();
    let saved = station
        .index
        .enhance_save(&product, &chain(&steps))
        .unwrap();
    let stored = std::fs::read(
        station
            .dir
            .path()
            .join("derived")
            .join(&saved.reference.path),
    )
    .unwrap();
    let stored = decode(stored).unwrap();
    assert_eq!(decode(preview.png).unwrap(), stored);
    station.stop();
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_derived_version_has_its_parent_its_chain_and_a_history_entry_and_the_original_is_untouched() {
    let station = station();
    let product = index_one(&station, real("a.png", 0, 40, 30));
    let before = original_bytes(&station, &product);
    let record_before =
        std::fs::read(station.root.join(format!("{}.record", product.path))).unwrap();
    let steps = json!([{"id": "invert"}, {"id": "levels", "parameters": {"blackPoint": 2000}}]);
    let saved = station
        .index
        .enhance_save(&product, &chain(&steps))
        .unwrap();
    assert!(saved.created);
    assert_eq!((saved.width, saved.height, saved.bits), (40, 30, 8));

    // The original, byte for byte, and its record.
    assert_eq!(original_bytes(&station, &product), before);
    assert_eq!(
        std::fs::read(station.root.join(format!("{}.record", product.path))).unwrap(),
        record_before
    );
    assert_eq!(
        files::checksum_of_file(&station.root.join(&product.path)).unwrap(),
        product.checksum
    );

    // The reference: derived area, the original as parent, the kind, the digest in the name.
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
        reference.path.starts_with("goes-19/2023/11/14/enhanced/"),
        "{}",
        reference.path
    );
    assert!(
        reference
            .path
            .ends_with(&format!("_enh-{}.png", saved.digest)),
        "{}",
        reference.path
    );
    let file = station.dir.path().join("derived").join(&reference.path);
    assert_eq!(files::checksum_of_file(&file).unwrap(), reference.checksum);

    // The pixels are the chain's.
    let samples = decode_samples(std::fs::read(&file).unwrap()).unwrap();
    let source = decode_samples(before).unwrap();
    let expected = chain(&steps)
        .apply(swr_image_proc::Image::new(40, 30, 8, source.samples).unwrap())
        .unwrap();
    assert_eq!(samples.samples, expected.samples());

    // The chain is in the metadata of the version, in the file, and the index knows it.
    let fields = metadata::list_blocking(&station.database, &saved.id).unwrap();
    let get = |name: &str| {
        fields
            .iter()
            .find(|f| f.name == name)
            .map(|f| f.value.clone())
    };
    assert_eq!(
        get("enhance.parent").as_deref(),
        Some(product.entry.id.as_str())
    );
    assert_eq!(
        get("enhance.parent_checksum"),
        Some(product.checksum.clone())
    );
    assert_eq!(get("enhance.step_count").as_deref(), Some("2"));
    let first_step: Value = serde_json::from_str(&get("enhance.step.1").unwrap()).unwrap();
    assert_eq!(
        first_step,
        json!({"id": "invert", "version": 1, "parameters": {}})
    );
    let second_step: Value = serde_json::from_str(&get("enhance.step.2").unwrap()).unwrap();
    assert_eq!(
        second_step["parameters"],
        json!({"blackPoint": 2000, "whitePoint": 10_000})
    );
    let described = station.index.describe_enhancement(id, reference);
    assert_eq!(described.chain, Some(chain(&steps).to_json()));
    assert_eq!(
        (described.width, described.height, described.bits),
        (Some(40), Some(30), Some(8))
    );
    assert_eq!(described.digest.as_deref(), Some(saved.digest.as_str()));
    let png = std::fs::read(&file).unwrap();
    let parts = crate::thumbnail::chunks(&png).unwrap();
    let text = parts.iter().find(|(k, _)| k == b"tEXt").unwrap().1;
    let text = std::str::from_utf8(text)
        .unwrap()
        .strip_prefix("SWR-Chain\0")
        .unwrap()
        .to_owned();
    assert_eq!(
        serde_json::from_str::<Value>(&text).unwrap(),
        chain(&steps).to_json()
    );

    // The history of the original says a version was made, with the operations and not the pixels.
    wait("the history is written", || {
        swr_storage::history::list_blocking(&station.database, &product.entry.id, 50)
            .is_ok_and(|entries| entries.iter().any(|e| e.kind == "derived_created"))
    });
    assert!(station.index.is_enhancement_of(id, &product.entry.id));
    assert!(!station.index.is_enhancement_of(id, &"0".repeat(32)));
    station.stop();
}

#[test]
fn the_same_chain_on_the_same_original_is_the_same_version_and_is_stored_once() {
    let station = station();
    let product = index_one(&station, real("a.png", 0, 24, 24));
    let steps = chain(&json!([{"id": "rotate", "parameters": {"angle": "180"}}]));
    let first = station.index.enhance_save(&product, &steps).unwrap();
    let second = station.index.enhance_save(&product, &steps).unwrap();
    assert!(first.created && !second.created);
    assert_eq!(first.id, second.id);
    assert_eq!(derived_of(&station, &product.entry.id).len(), 1);
    assert_eq!(station.index.enhance_status().saved, 1);
    // Another chain is another version.
    let other = station
        .index
        .enhance_save(&product, &chain(&json!([{"id": "invert"}])))
        .unwrap();
    assert_ne!(other.id, first.id);
    assert_eq!(derived_of(&station, &product.entry.id).len(), 2);
    station.stop();
}

#[test]
fn the_work_is_done_at_the_bit_depth_the_original_was_transmitted_with() {
    let station = station();
    let mut ten = image("t.png", 0, "C13", "Full Disk", "complete");
    // A 10-bit image in a 16-bit PNG with an sBIT chunk.
    let mut bytes = encode_test_png(
        30,
        20,
        16,
        0,
        0,
        |x, y| u32::try_from((x * 31 + y * 17) % 1024).unwrap(),
        |_| 0,
    );
    let table = crate::thumbnail::crc32_table();
    let mut sbit = Vec::new();
    sbit.extend_from_slice(&1_u32.to_be_bytes());
    sbit.extend_from_slice(b"sBIT");
    sbit.push(10);
    sbit.extend_from_slice(&crate::thumbnail::crc32(&table, &[b"sBIT", &[10]]).to_be_bytes());
    bytes.splice(33..33, sbit);
    ten.bytes = bytes.clone();
    let product = index_one(&station, ten);
    let steps =
        chain(&json!([{"id": "levels", "parameters": {"blackPoint": 1000, "whitePoint": 9000}}]));
    let saved = station.index.enhance_save(&product, &steps).unwrap();
    assert_eq!(saved.bits, 10);
    let file = station
        .dir
        .path()
        .join("derived")
        .join(&saved.reference.path);
    let stored = decode_samples(std::fs::read(file).unwrap()).unwrap();
    assert_eq!(stored.bits, 10);
    let source = decode_samples(bytes).unwrap();
    let expected = steps
        .apply(swr_image_proc::Image::new(30, 20, 10, source.samples).unwrap())
        .unwrap();
    assert_eq!(stored.samples, expected.samples());
    // Values above 255 are in the result: nothing was reduced to 8 bits.
    assert!(stored.samples.iter().any(|&s| s > 255));
    station.stop();
}

#[test]
fn what_cannot_be_enhanced_is_refused_with_a_reason() {
    let station = station();
    station.offer(text("w.txt", 0));
    wait("indexed", || station.all().len() == 1);
    let words = station.all().remove(0);
    let invert = chain(&json!([{"id": "invert"}]));
    assert_eq!(
        station.index.enhance_preview(&words, &invert, 512),
        Err(EnhanceError::NotAnImage)
    );
    assert_eq!(
        station.index.enhance_save(&words, &invert),
        Err(EnhanceError::NotAnImage)
    );
    // A header with no image data behind it.
    let stub = index_one(&station, image("b.png", 1, "C13", "Full Disk", "complete"));
    assert!(matches!(
        station.index.enhance_save(&stub, &invert),
        Err(EnhanceError::Unavailable(_))
    ));
    // An empty chain stores nothing.
    let product = index_one(&station, real("c.png", 2, 8, 8));
    assert!(matches!(
        station.index.enhance_save(&product, &chain(&json!([]))),
        Err(EnhanceError::Chain(swr_image_proc::ChainError::Empty))
    ));
    // A step that leaves no image.
    assert!(matches!(
        station.index.enhance_save(
            &product,
            &chain(&json!([{"id": "crop", "parameters": {"left": 9999}}]))
        ),
        Err(EnhanceError::Chain(
            swr_image_proc::ChainError::Operation { .. }
        ))
    ));
    let tiny = index_one(&station, real("d.png", 3, 1, 1));
    assert!(matches!(
        station.index.enhance_save(
            &tiny,
            &chain(&json!([{"id": "crop", "parameters": {"left": 5000}}]))
        ),
        Err(EnhanceError::Chain(
            swr_image_proc::ChainError::Operation { .. }
        ))
    ));
    assert_eq!(derived_of(&station, &tiny.entry.id), []);
    // A chain that is not valid never reaches the worker.
    assert!(ImageIndex::enhancement_chain(&json!([{"id": "nope"}])).is_err());
    station.stop();
}

#[test]
fn the_picture_of_a_stored_version_is_an_eight_bit_display_picture() {
    let station = station();
    let product = index_one(&station, real("a.png", 0, 60, 40));
    let saved = station
        .index
        .enhance_save(&product, &chain(&json!([{"id": "invert"}])))
        .unwrap();
    let full = station
        .index
        .enhancement_picture(&saved.reference, 0)
        .unwrap();
    assert_eq!((full.width, full.height, full.reduced), (60, 40, false));
    let small = station
        .index
        .enhancement_picture(&saved.reference, 30)
        .unwrap();
    assert_eq!((small.width, small.height, small.reduced), (30, 20, true));
    assert_eq!(
        u32::from(decode(full.png).unwrap().pixels[0]),
        255 - value(0, 0)
    );
    station.stop();
}

#[test]
fn the_queue_is_bounded_and_a_stopped_index_answers_stopped() {
    // No worker takes the jobs: the first ones wait in the queue (and time out), the one after the
    // capacity is refused at once.
    let enhancer = Enhancer::default();
    for _ in 0..QUEUE_CAPACITY {
        let result = enhancer.submit_for_test(std::time::Duration::from_millis(1));
        assert_eq!(result, Err(EnhanceError::TimedOut));
    }
    assert_eq!(
        enhancer.submit_for_test(std::time::Duration::from_millis(1)),
        Err(EnhanceError::Busy)
    );
    enhancer.stop();
    assert_eq!(
        enhancer.submit_for_test(std::time::Duration::from_millis(1)),
        Err(EnhanceError::Stopped)
    );

    let station = station();
    let product = index_one(&station, real("a.png", 0, 8, 8));
    let index = station.index.clone();
    assert!(index.shutdown_within(hang_bound()));
    assert_eq!(
        index.enhance_preview(&product, &chain(&json!([{"id": "invert"}])), 512),
        Err(EnhanceError::Stopped)
    );
    let _ = station.store.shutdown(Duration::from_secs(5));
    let _ = station.database.shutdown(Duration::from_secs(5));
    let _ = station.threads.shutdown(Duration::from_secs(5));
}

/// Measures the enhancement of a real full disk end to end (the preview, the stored version): run
/// with `SWR_ENHANCE_SAMPLE` set to the path of a PNG. Ignored: it needs a real image.
#[test]
#[ignore = "needs a real image: set SWR_ENHANCE_SAMPLE"]
fn measure_the_enhancement_of_a_real_image() {
    let Ok(path) = std::env::var("SWR_ENHANCE_SAMPLE") else {
        return;
    };
    let bytes = std::fs::read(path).unwrap();
    let station = station();
    let mut product = real("sample.png", 0, 8, 8);
    product.bytes = bytes;
    let product = index_one(&station, product);
    let steps = chain(&json!([
        {"id": "levels", "parameters": {"blackPoint": 1500, "whitePoint": 8500}},
        {"id": "crop", "parameters": {"left": 500, "right": 500, "top": 500, "bottom": 500}},
        {"id": "rotate"},
        {"id": "invert"}
    ]));
    for side in [1_024, 2_048] {
        let first = Instant::now();
        let preview = station
            .index
            .enhance_preview(&product, &steps, side)
            .unwrap();
        let first = first.elapsed();
        let again = Instant::now();
        station
            .index
            .enhance_preview(&product, &steps, side)
            .unwrap();
        println!(
            "preview {side}: first {first:.2?} (decode and reduce), second {:.2?}, {}x{}, {} octets",
            again.elapsed(),
            preview.width,
            preview.height,
            preview.png.len()
        );
    }
    let started = Instant::now();
    let saved = station.index.enhance_save(&product, &steps).unwrap();
    println!(
        "save: {:.2?}, {}x{} {} bits, {} octets (original {} octets)",
        started.elapsed(),
        saved.width,
        saved.height,
        saved.bits,
        saved.reference.size,
        product.size
    );
    station.stop();
}

/// Measures CLAHE on a real full disk end to end: run with `SWR_ENHANCE_SAMPLE` set to the path of a
/// PNG. Ignored: it needs a real image.
#[test]
#[ignore = "needs a real image: set SWR_ENHANCE_SAMPLE"]
fn measure_clahe_on_a_real_image() {
    let Ok(path) = std::env::var("SWR_ENHANCE_SAMPLE") else {
        return;
    };
    let bytes = std::fs::read(path).unwrap();
    let station = station();
    let mut product = real("sample.png", 0, 8, 8);
    product.bytes = bytes.clone();
    let product = index_one(&station, product);
    let steps = chain(&json!([{"id": "clahe"}]));
    let started = Instant::now();
    let preview = station
        .index
        .enhance_preview(&product, &steps, 2_048)
        .unwrap();
    println!(
        "clahe preview 2048: {:.2?}, {}x{}",
        started.elapsed(),
        preview.width,
        preview.height
    );
    if let Ok(out) = std::env::var("SWR_ENHANCE_OUT") {
        std::fs::write(out, &preview.png).unwrap();
    }
    let started = Instant::now();
    let saved = station.index.enhance_save(&product, &steps).unwrap();
    println!(
        "clahe save: {:.2?}, {}x{} {} bits, {} octets (original {} octets)",
        started.elapsed(),
        saved.width,
        saved.height,
        saved.bits,
        saved.reference.size,
        product.size
    );
    // The original is the same file.
    assert_eq!(
        std::fs::read(station.root.join(&product.path)).unwrap(),
        bytes
    );
    station.stop();
}

#[test]
fn a_stored_version_is_listed_in_the_index_beside_its_original_and_shown_like_any_image() {
    let station = station();
    let product = index_one(&station, real("a.png", 0, 40, 30));
    let saved = station
        .index
        .enhance_save(
            &product,
            &chain(&json!([{"id": "invert"}, {"id": "rotate"}])),
        )
        .unwrap();
    wait("the version is indexed", || station.all().len() == 2);
    let rows = station.all();
    let version = rows.iter().find(|p| p.entry.id == saved.id).unwrap();
    let original = rows
        .iter()
        .find(|p| p.entry.id == product.entry.id)
        .unwrap();
    assert_eq!(original.parent_id, None);
    assert_eq!(
        version.parent_id.as_deref(),
        Some(product.entry.id.as_str())
    );
    assert_eq!(version.area, Area::Derived);
    let (e, o) = (&version.entry, &original.entry);
    assert_eq!(e.product_type, "enhanced");
    assert_eq!(
        (e.satellite.as_ref(), e.channel.as_ref(), e.region.as_ref()),
        (o.satellite.as_ref(), o.channel.as_ref(), o.region.as_ref())
    );
    assert_eq!(
        (e.product_time, e.status, e.media),
        (o.product_time, o.status, o.media)
    );
    assert_eq!(
        (e.width, e.height, e.bit_depth),
        (Some(30), Some(40), Some(8))
    );
    assert_eq!(e.format.as_deref(), Some("png"));
    // Its source headers are the enhancement metadata, and its history says where it came from.
    let fields = metadata::list_blocking(&station.database, &saved.id).unwrap();
    assert!(fields.iter().any(|f| f.name == "enhance.parent"));
    wait("the history", || {
        swr_storage::history::list_blocking(&station.database, &saved.id, 50).is_ok_and(|h| {
            h.iter().any(|x| x.kind == "derived_created") && h.iter().any(|x| x.kind == "indexed")
        })
    });
    // The thumbnail and the content of the version are made from its own file.
    wait("the thumbnail", || {
        matches!(
            station.index.thumbnail(version),
            ThumbnailLookup::Ready { .. }
        )
    });
    let content = station.index.content(
        version,
        crate::ContentPlan::of(&version.entry, None).unwrap(),
    );
    assert!(
        matches!(content, crate::RenditionLookup::Ready(_)),
        "{content:?}"
    );
    // Saving again changes nothing; the original's row is untouched.
    station
        .index
        .enhance_save(
            &product,
            &chain(&json!([{"id": "invert"}, {"id": "rotate"}])),
        )
        .unwrap();
    assert_eq!(station.all().len(), 2);
    // Removing the original with its versions is the retention's job and removes the row of the
    // version through the same event.
    station.stop();
}
