// SPDX-License-Identifier: GPL-3.0-or-later

//! Blended and layered composites (task 247) through the real store, database, index and worker:
//! originals of one scan in a temporary store are combined into one colour version linked to every
//! source, sources that do not belong together are refused with a slot and a reason, the sun
//! elevation of a day/night merge comes from the navigation of the image, and the version is stored
//! once. The originals are compared byte for byte before and after.

use std::fmt::Write as _;

use swr_image_proc::composite::{CompositeRecipe, MismatchReason, Mode, Part, examples};
use swr_storage::metadata;

use super::*;
use crate::enhance::compose::Resolution;
use crate::enhance::composite::{
    COMPOSITE, CompositeSources, MixError, PARENT_FIELDS, info_from_fields, recipe_digest,
};
use crate::thumbnail::tests::encode_test_png;

const CH13: &str = include_str!("../../tests/data/data-functions/ch13.txt");
/// The side of the test images: a full disk of 60 pixels (0.3 degrees a pixel), as the HRIT
/// navigation record of the GOES-R full disk is written for 5 424.
const SIDE: u32 = 60;
const NAVIGATION: &str = "lrit.segment.start_column=0\nlrit.segment.start_line=0\n\
    lrit.navigation.projection=geos(-75.0)\nlrit.navigation.column_scaling=218453\n\
    lrit.navigation.line_scaling=218453\nlrit.navigation.column_offset=30\n\
    lrit.navigation.line_offset=30\n";

fn plane(k: usize, x: usize, y: usize) -> u32 {
    u32::try_from((x * 5 + y * 3 + k * 47) % 256).unwrap()
}

/// What a test source is.
#[derive(Clone, Copy)]
struct Spec {
    channel: &'static str,
    side: u32,
    seconds: u64,
    satellite: &'static str,
    status: &'static str,
    /// Whether its record has the navigation of the full disk.
    navigated: bool,
    k: usize,
}

impl Spec {
    const fn new(channel: &'static str, k: usize) -> Self {
        Self {
            channel,
            side: SIDE,
            seconds: 0,
            satellite: "GOES-19",
            status: "complete",
            navigated: true,
            k,
        }
    }

    fn name(&self) -> String {
        format!(
            "c{}-{}-{}-{}-{}.png",
            self.channel,
            self.seconds,
            self.side,
            self.satellite.replace('-', ""),
            self.status
        )
    }

    fn product(&self) -> StoredProduct {
        let mut product = image(&self.name(), 0, self.channel, "FD", self.status);
        let k = self.k;
        product.bytes = encode_test_png(
            self.side,
            self.side,
            8,
            0,
            0,
            move |x, y| plane(k, x, y),
            |_| 0,
        );
        let stamp = |seconds: u64| {
            swr_storage::layout::utc_timestamp(UNIX_EPOCH + Duration::from_secs(seconds))
        };
        product.record = product
            .record
            .replace(&stamp(BASE_TIME), &stamp(BASE_TIME + self.seconds))
            .replace(
                "image.satellite=GOES-19",
                &format!("image.satellite={}", self.satellite),
            )
            .replace("image.columns=8", &format!("image.columns={}", self.side))
            .replace("image.lines=8", &format!("image.lines={}", self.side));
        if self.navigated {
            product.record.push_str(NAVIGATION);
        }
        // Every channel is calibrated like channel 13, so a gradient in kelvin can be applied.
        let text = CH13.replace('\\', "\\\\").replace('\n', "\\x0A");
        let _ = writeln!(product.record, "lrit.data_function={text}");
        product.product_time = Some(UNIX_EPOCH + Duration::from_secs(BASE_TIME + self.seconds));
        product.received = UNIX_EPOCH + Duration::from_secs(BASE_TIME + self.seconds + 30);
        product
    }
}

fn scan() -> [Spec; 3] {
    [Spec::new("2", 1), Spec::new("13", 0), Spec::new("15", 2)]
}

fn index_all(station: &Station, specs: &[Spec]) -> Vec<IndexedProduct> {
    let before = station.all().len();
    for spec in specs {
        station.offer(spec.product());
    }
    wait("the products are indexed", || {
        station.all().len() == before + specs.len()
    });
    let all = station.all();
    specs
        .iter()
        .map(|spec| {
            all.iter()
                .find(|p| p.path.ends_with(&spec.name()) && p.parent_id.is_none())
                .unwrap()
                .clone()
        })
        .collect()
}

fn example(id: &str) -> CompositeRecipe {
    let found = examples().into_iter().find(|e| e.id == id).unwrap();
    ImageIndex::composite_recipe(&found.recipe).unwrap()
}

/// The sources of `recipe` from the originals of one scan, by channel.
fn sources_of(recipe: &CompositeRecipe, products: &[IndexedProduct]) -> CompositeSources {
    CompositeSources::new(
        recipe
            .slots()
            .into_iter()
            .map(|slot| {
                let product = products
                    .iter()
                    .find(|p| p.entry.channel.as_deref() == Some(slot.channel.as_str()))
                    .unwrap_or_else(|| panic!("no source for {}", slot.label()))
                    .clone();
                (slot, product)
            })
            .collect(),
    )
}

fn derived_of(station: &Station, id: &str) -> Vec<(String, FileReference)> {
    runtime()
        .block_on(files::derived_of(&station.database, id))
        .unwrap()
}

fn original_bytes(station: &Station, product: &IndexedProduct) -> Vec<u8> {
    std::fs::read(station.root.join(&product.path)).unwrap()
}

fn also_in(station: &Station, id: &str) -> Vec<(String, FileReference)> {
    runtime()
        .block_on(files::derived_named_in_metadata(
            &station.database,
            &PARENT_FIELDS,
            id,
        ))
        .unwrap()
}

fn rgb_of(png: &[u8]) -> (u32, u32, Vec<u8>) {
    let image = crate::rendition::decode::decode(png.to_vec()).unwrap();
    (image.width, image.height, image.pixels)
}

fn refused(result: Result<impl std::fmt::Debug, MixError>) -> (MismatchReason, String) {
    match result {
        Err(MixError::Mismatch(m)) => (m.reason, m.slot),
        Err(other) => panic!("refused, but not as a mismatch: {other:?}"),
        Ok(_) => panic!("not refused"),
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_blend_is_stored_once_with_every_source_as_a_parent_and_the_originals_are_untouched() {
    let station = station();
    let products = index_all(&station, &scan());
    let before: Vec<Vec<u8>> = products
        .iter()
        .map(|p| original_bytes(&station, p))
        .collect();
    let recipe = example("fc-ir-cold-tops-blend");
    let sources = sources_of(&recipe, &products);
    assert_eq!(sources.parts().len(), recipe.slots().len());

    let saved = station.index.composite_save(&sources, &recipe).unwrap();
    assert!(saved.version.created);
    assert_eq!(
        (
            saved.version.width,
            saved.version.height,
            saved.version.bits,
            saved.version.channels
        ),
        (SIDE, SIDE, 8, 3)
    );
    assert_eq!(saved.recipe_digest, recipe_digest(&recipe));
    assert_eq!(saved.parents.len(), recipe.slots().len());
    let parent_ids: Vec<&str> = saved.parents.iter().map(|p| p.id.as_str()).collect();
    for product in &products {
        assert!(parent_ids.contains(&product.entry.id.as_str()));
    }
    assert!(
        saved
            .parents
            .iter()
            .all(|p| p.available && p.checksum.is_some())
    );

    // The originals, byte for byte.
    for (n, product) in products.iter().enumerate() {
        assert_eq!(original_bytes(&station, product), before[n]);
    }

    // The file: derived area, the stem of the first source, the digest.
    let reference = &saved.version.reference;
    assert_eq!(reference.area, Area::Derived);
    assert!(reference.path.contains("_mix-"), "{}", reference.path);
    assert!(
        reference
            .path
            .ends_with(&format!("_mix-{}.png", saved.version.digest))
    );

    // Listed in the index beside its first source, as an 8-bit colour image with no channel.
    wait("the version is indexed", || {
        station.all().len() == products.len() + 1
    });
    let all = station.all();
    let version = all.iter().find(|p| p.entry.id == saved.version.id).unwrap();
    assert_eq!(
        version.parent_id.as_deref(),
        Some(sources.parts()[0].1.entry.id.as_str())
    );
    assert_eq!(version.entry.product_type, "enhanced");
    assert_eq!(version.entry.channel, None);
    assert_eq!(version.entry.bit_depth, Some(8));
    // Task 270: with no channel and no rule it is named after its recipe and the channels it mixes.
    let title = version.entry.title.as_deref().unwrap();
    assert!(title.starts_with(recipe.name()), "{title}");
    assert!(title.contains('('), "{title}");

    // What its metadata says, and the recipe read back from it.
    let fields = metadata::list_blocking(&station.database, &saved.version.id).unwrap();
    let info = info_from_fields(&fields).unwrap();
    assert_eq!(info.parents.len(), recipe.slots().len());
    assert_eq!(
        info.recipe_digest.as_deref(),
        Some(saved.recipe_digest.as_str())
    );
    assert_eq!(info.recipe, Some(recipe.to_json()));
    assert!(
        fields
            .iter()
            .any(|f| f.name == "enhance.kind" && f.value == COMPOSITE)
    );
    let described = station.index.describe_composite(&saved.version.id).unwrap();
    assert!(described.parents.iter().all(|p| p.available));

    // Every source lists the version among its enhancements, the top source included.
    for product in &products {
        let listed = also_in(&station, &product.entry.id);
        let direct = derived_of(&station, &product.entry.id);
        assert!(
            listed
                .iter()
                .chain(direct.iter())
                .any(|(id, _)| *id == saved.version.id),
            "channel {:?} does not list the version",
            product.entry.channel
        );
    }

    // The history of the version and of a parent.
    wait("the history", || {
        swr_storage::history::list_blocking(&station.database, &saved.version.id, 50)
            .is_ok_and(|h| h.iter().any(|x| x.kind == "derived_created"))
    });

    // The same recipe on the same sources is the same version: nothing is stored twice.
    let again = station.index.composite_save(&sources, &recipe).unwrap();
    assert!(!again.version.created);
    assert_eq!(again.version.id, saved.version.id);
    assert_eq!(station.all().len(), products.len() + 1);

    // Another opacity is another version.
    let softer = recipe.with_mode(Mode::Blend { opacity: 2_000 });
    let other = station
        .index
        .composite_save(&sources_of(&softer, &products), &softer)
        .unwrap();
    assert!(other.version.created);
    assert_ne!(other.version.id, saved.version.id);

    // The stored file decodes as RGB of the size of the sources.
    let bytes = std::fs::read(
        station
            .dir
            .path()
            .join("derived")
            .join(&saved.version.reference.path),
    )
    .unwrap();
    let (w, h, samples) = rgb_of(&bytes);
    assert_eq!((w, h), (SIDE, SIDE));
    assert_eq!(samples.len(), (SIDE * SIDE * 3) as usize);
    station.stop();
}

#[test]
fn the_preview_has_the_geometry_and_the_pixels_of_the_stored_version() {
    let station = station();
    let products = index_all(&station, &scan());
    let recipe = example("fc-ir-cold-tops-blend");
    let sources = sources_of(&recipe, &products);
    let preview = station
        .index
        .composite_preview(&sources, &recipe, 1_024)
        .unwrap();
    assert_eq!(
        (preview.width, preview.height, preview.channels),
        (SIDE, SIDE, 3)
    );
    assert!(!preview.reduced);
    let saved = station.index.composite_save(&sources, &recipe).unwrap();
    let stored = std::fs::read(
        station
            .dir
            .path()
            .join("derived")
            .join(&saved.version.reference.path),
    )
    .unwrap();
    assert_eq!(
        rgb_of(&preview.png),
        rgb_of(&stored),
        "the preview of an unreduced image is the version"
    );
    // A reduced preview is a smaller picture of the same composite.
    let small = station
        .index
        .composite_preview(&sources, &recipe, 64)
        .unwrap();
    assert_eq!((small.source_width, small.source_height), (SIDE, SIDE));
    station.stop();
}

#[test]
fn a_layer_shows_only_the_transparent_gradient_over_the_false_colour() {
    let station = station();
    let products = index_all(&station, &scan());
    let layer = example("fc-ir-cold-tops-layer");
    let sources = sources_of(&layer, &products);
    let over = station
        .index
        .composite_preview(&sources, &layer, 1_024)
        .unwrap();
    // With the top at no opacity the picture is the false colour alone.
    let blend = |opacity| {
        let r = layer.with_mode(Mode::Blend { opacity });
        station
            .index
            .composite_preview(&sources_of(&r, &products), &r, 1_024)
            .unwrap()
    };
    let base = rgb_of(&blend(0).png);
    let top_over = rgb_of(&over.png);
    assert_eq!(base.0, top_over.0);
    let changed = base
        .2
        .iter()
        .zip(&top_over.2)
        .filter(|(a, b)| a != b)
        .count();
    let total = base.2.len();
    // The cold tops change part of the picture, not all of it, and not none of it.
    assert!(changed > 0, "the layer changed nothing");
    assert!(changed < total, "the layer replaced everything");
    station.stop();
}

#[test]
fn a_day_night_merge_follows_the_sun_elevation_from_the_navigation() {
    let station = station();
    let products = index_all(&station, &scan());
    let recipe = example("fc-day-ir-night");
    let sources = sources_of(&recipe, &products);
    let merged = rgb_of(
        &station
            .index
            .composite_preview(&sources, &recipe, 1_024)
            .unwrap()
            .png,
    );
    let only = |opacity| {
        let r = recipe.with_mode(Mode::Blend { opacity });
        rgb_of(
            &station
                .index
                .composite_preview(&sources_of(&r, &products), &r, 1_024)
                .unwrap()
                .png,
        )
    };
    let (day, night) = (only(0), only(10_000));
    assert_ne!(day.2, night.2, "the two renditions are the same picture");
    let pixels = (SIDE * SIDE) as usize;
    let at = |v: &[u8], i: usize| [v[i * 3], v[i * 3 + 1], v[i * 3 + 2]];
    let (mut as_day, mut as_night) = (0, 0);
    for i in 0..pixels {
        let m = at(&merged.2, i);
        if m == at(&day.2, i) && m != at(&night.2, i) {
            as_day += 1;
        }
        if m == at(&night.2, i) && m != at(&day.2, i) {
            as_night += 1;
        }
    }
    // At 22:13 UTC the sun is west of the sub-satellite point: the west of the disk is lit, the
    // east is dark, and so are the pixels off the disk.
    assert!(as_day > 0, "no pixel is the day rendition");
    assert!(as_night > 0, "no pixel is the night rendition");
    // The lit pixels are on the west (left) side, the dark ones on the east (right) side.
    let columns_of = |wanted_day: bool| -> Vec<usize> {
        (0..pixels)
            .filter(|&i| {
                let m = at(&merged.2, i);
                if wanted_day {
                    m == at(&day.2, i) && m != at(&night.2, i)
                } else {
                    m == at(&night.2, i) && m != at(&day.2, i)
                }
            })
            .map(|i| i % SIDE as usize)
            .collect()
    };
    #[allow(clippy::cast_precision_loss)] // Small pixel counts.
    let mean = |v: &[usize]| v.iter().sum::<usize>() as f64 / v.len() as f64;
    assert!(
        mean(&columns_of(true)) < mean(&columns_of(false)),
        "the day side is not west of the night side"
    );
    station.stop();
}

#[test]
fn a_day_night_merge_of_an_image_without_navigation_is_refused() {
    let station = station();
    let mut specs = scan();
    for spec in &mut specs {
        spec.navigated = false;
    }
    let products = index_all(&station, &specs);
    let recipe = example("fc-day-ir-night");
    let result = station
        .index
        .composite_preview(&sources_of(&recipe, &products), &recipe, 1_024);
    assert!(
        matches!(result, Err(MixError::NotGeoreferenced(_))),
        "{result:?}"
    );
    // A blend of the same files needs none.
    let blend = example("fc-ir-cold-tops-blend");
    station
        .index
        .composite_preview(&sources_of(&blend, &products), &blend, 1_024)
        .unwrap();
    station.stop();
}

#[test]
fn sources_that_do_not_belong_to_one_scan_are_refused_with_the_slot_and_the_reason() {
    let recipe = example("fc-ir-cold-tops-blend");
    // A station for each case: the same file names would not be indexed twice.
    let case = |change: &dyn Fn(&mut [Spec; 3])| {
        let station = station();
        let mut specs = scan();
        change(&mut specs);
        let products = index_all(&station, &specs);
        let sources = sources_of(&recipe, &products);
        let answers = (
            station.index.composite_preview(&sources, &recipe, 1_024),
            station.index.composite_save(&sources, &recipe),
        );
        station.stop();
        answers
    };
    // The infrared of another scan, two minutes apart.
    let (preview, save) = case(&|s| s[2].seconds = 120);
    assert_eq!(
        refused(preview),
        (MismatchReason::TimeApart, "top".to_owned())
    );
    assert_eq!(refused(save).0, MismatchReason::TimeApart);
    // Another satellite.
    let (preview, _) = case(&|s| s[2].satellite = "GOES-18");
    assert_eq!(
        refused(preview),
        (MismatchReason::DifferentSatellite, "top".to_owned())
    );
    // An incomplete original.
    let (preview, _) = case(&|s| s[0].status = "incomplete");
    assert_eq!(refused(preview).0, MismatchReason::Incomplete);
}

#[test]
fn renditions_of_another_size_and_a_layer_with_nothing_transparent_are_refused() {
    let station = station();
    let recipe = example("fc-ir-cold-tops-blend");
    let mut specs = scan();
    specs[2].side = 40;
    let products = index_all(&station, &specs);
    let result = station
        .index
        .composite_preview(&sources_of(&recipe, &products), &recipe, 1_024);
    assert_eq!(result.unwrap_err(), MixError::Shape);
    // A layer on alpha whose top is an opaque gradient.
    let opaque = recipe.with_mode(Mode::Layer {
        key: swr_image_proc::composite::Key::Alpha,
    });
    let products = index_all(
        &station,
        &[
            Spec {
                seconds: 1,
                ..scan()[0]
            },
            Spec {
                seconds: 1,
                ..scan()[1]
            },
            Spec {
                seconds: 1,
                ..scan()[2]
            },
        ],
    );
    let result = station
        .index
        .composite_preview(&sources_of(&opaque, &products), &opaque, 1_024);
    match result {
        Err(MixError::Step { field, .. }) => assert_eq!(field, "mode.key"),
        other => panic!("{other:?}"),
    }
    station.stop();
}

#[test]
fn a_file_that_changed_since_it_was_matched_is_not_used_and_the_sources_must_fit_the_recipe() {
    let station = station();
    let products = index_all(&station, &scan());
    let recipe = example("fc-ir-cold-tops-blend");
    let mut sources = sources_of(&recipe, &products);
    // The checksum matched is not the file's.
    let mut parts = sources.parts().to_vec();
    parts[1].1.checksum = "0".repeat(64);
    sources = CompositeSources::new(parts);
    match station.index.composite_save(&sources, &recipe) {
        Err(MixError::Changed(label)) => assert_eq!(label, sources.parts()[1].0.label()),
        other => panic!("{other:?}"),
    }
    // Fewer sources than the recipe reads.
    let short = CompositeSources::new(sources.parts()[..1].to_vec());
    assert_eq!(
        station
            .index
            .composite_preview(&short, &recipe, 1_024)
            .unwrap_err(),
        MixError::Shape
    );
    station.stop();
}

#[test]
fn the_slots_of_a_recipe_are_found_in_the_scan_of_an_anchor() {
    let station = station();
    let products = index_all(&station, &scan());
    let recipe = example("fc-ir-cold-tops-blend");
    let found = station
        .index
        .resolve_composite(&recipe, &products[0])
        .unwrap();
    assert_eq!(found.len(), recipe.slots().len());
    assert!(
        found
            .iter()
            .all(|r| matches!(r.resolution, Resolution::Found { .. }) && r.refusal.is_none())
    );
    // Without the infrared of channel 15 the top slot is missing and the others are found.
    let station2 = super::station();
    let two = index_all(&station2, &scan()[..2]);
    let found = station2.index.resolve_composite(&recipe, &two[0]).unwrap();
    let top = found.iter().find(|r| r.slot.part == Part::Top).unwrap();
    assert!(matches!(top.resolution, Resolution::Missing));
    assert!(
        found
            .iter()
            .filter(|r| r.slot.part == Part::Base)
            .all(|r| matches!(r.resolution, Resolution::Found { .. }))
    );
    // A refused pair is named: a top two minutes apart is not within the scan of the anchor, so it
    // is missing; one within the tolerance of the anchor but not of another source is refused.
    let station3 = super::station();
    let mut specs = scan();
    specs[1].seconds = 50;
    specs[2].seconds = 100;
    let apart = index_all(&station3, &specs);
    let found = station3
        .index
        .resolve_composite(&recipe, &apart[1])
        .unwrap();
    let refusals: Vec<_> = found.iter().filter_map(|r| r.refusal.as_ref()).collect();
    assert!(
        refusals
            .iter()
            .any(|m| m.reason == MismatchReason::TimeApart)
            || found
                .iter()
                .any(|r| matches!(r.resolution, Resolution::Missing)),
        "{found:?}"
    );
    station.stop();
    station2.stop();
    station3.stop();
}

/// The three examples on a real GOES-19 full disk scan (2026-11-14 17:00:20 UTC, channels 2 and 13
/// of the capture of task 200): the time of the preview and of the stored version and the pictures
/// written to `SWR_COMPOSITE_OUT`. Run with `SWR_COMPOSITE_DIR` set to the folder that holds the
/// `GOES19_FD_CH*_20261114T170020Z.png` files and their `.record` files. The infrared of the blend
/// is channel 13 in place of channel 15: the complete originals of this scan are channels 2 and 13
/// (channel 14 of it is incomplete, 6 of 16 segments) and the capture has no channel 15 of it.
/// Ignored: it needs real images.
#[test]
#[ignore = "needs real images: set SWR_COMPOSITE_DIR"]
fn measure_the_composites_on_a_real_scan() {
    let Ok(directory) = std::env::var("SWR_COMPOSITE_DIR") else {
        return;
    };
    let directory = std::path::PathBuf::from(directory);
    let station = station();
    let scan_time = UNIX_EPOCH + Duration::from_secs(1_794_675_620);
    for channel in ["02", "13"] {
        let name = format!("GOES19_FD_CH{channel}_20261114T170020Z.png");
        let mut product = image(&name, 0, channel, "FD", "complete");
        product.bytes = std::fs::read(directory.join(&name)).unwrap();
        product.record = std::fs::read_to_string(directory.join(format!("{name}.record"))).unwrap();
        product.product_time = Some(scan_time);
        product.received = scan_time + Duration::from_secs(600);
        station.offer(product);
    }
    wait("the real products are indexed", || station.all().len() == 2);
    let products = station.all();
    for (id, tweak) in [
        ("fc-ir-cold-tops-blend", Some(("top", "13"))),
        ("fc-ir-cold-tops-layer", None),
        ("fc-day-ir-night", None),
    ] {
        let mut value = examples().into_iter().find(|e| e.id == id).unwrap().recipe;
        if let Some((part, channel)) = tweak {
            value[part]["channel"] = serde_json::json!(channel);
        }
        let recipe = ImageIndex::composite_recipe(&value).unwrap();
        let sources = CompositeSources::new(
            recipe
                .slots()
                .into_iter()
                .map(|slot| {
                    let product = products
                        .iter()
                        .find(|p| {
                            p.entry.channel.as_deref().is_some_and(|c| {
                                swr_image_proc::compose::same_channel(c, &slot.channel)
                            })
                        })
                        .unwrap_or_else(|| panic!("no real source for {}", slot.label()))
                        .clone();
                    (slot, product)
                })
                .collect(),
        );
        let started = std::time::Instant::now();
        let preview = station
            .index
            .composite_preview(&sources, &recipe, 1_024)
            .unwrap();
        let first = started.elapsed();
        let started = std::time::Instant::now();
        let saved = station.index.composite_save(&sources, &recipe).unwrap();
        println!(
            "{id}: preview 1024 {first:.2?}; save {:.2?}, {}x{} {} channels, {} octets",
            started.elapsed(),
            saved.version.width,
            saved.version.height,
            saved.version.channels,
            saved.version.reference.size
        );
        if let Ok(out) = std::env::var("SWR_COMPOSITE_OUT") {
            std::fs::write(
                std::path::Path::new(&out).join(format!("{id}.png")),
                &preview.png,
            )
            .unwrap();
        }
    }
    station.stop();
}
