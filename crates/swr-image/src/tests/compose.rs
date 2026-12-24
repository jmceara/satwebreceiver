// SPDX-License-Identifier: GPL-3.0-or-later

//! RGB composition (task 104) through the real store, database, index and worker: several originals
//! of one scan in a temporary store are composed into one colour version with all its parents, the
//! sources that do not belong together are refused with a role and a reason, a source of half the
//! size is enlarged, the preview has the geometry of the stored version, and the version is stored
//! once. The originals are compared byte for byte before and after.

use std::fmt::Write as _;

use serde_json::{Value, json};
use swr_image_proc::Image;
use swr_image_proc::compose::{
    Inputs, MismatchReason, Recipe, Role, SCAN_TOLERANCE_SECONDS, compose,
};
use swr_storage::metadata;

use super::*;
use crate::enhance::EnhanceError;
use crate::enhance::compose::{
    CompositionError, Resolution, Sources, info_from_fields, parents_of, recipe_digest,
};
use crate::rendition::decode::{decode, decode_samples, decode_samples_any};
use crate::thumbnail::tests::encode_test_png;

/// The value of the pixel (x, y) of the plane `k`: every plane is different.
fn plane(k: usize, x: usize, y: usize) -> u32 {
    u32::try_from((x * 7 + y * 5 + k * 61) % 256).unwrap()
}

/// What a test source is.
#[derive(Clone, Copy)]
struct Spec {
    channel: &'static str,
    width: u32,
    height: u32,
    /// Seconds after the base time.
    seconds: u64,
    region: &'static str,
    satellite: &'static str,
    status: &'static str,
    /// The plane its pixels come from.
    k: usize,
}

impl Spec {
    const fn new(channel: &'static str, k: usize) -> Self {
        Self {
            channel,
            width: 40,
            height: 30,
            seconds: 0,
            region: "FD",
            satellite: "GOES-19",
            status: "complete",
            k,
        }
    }

    fn name(&self) -> String {
        format!(
            "c{}-{}-{}-{}-{}.png",
            self.channel,
            self.seconds,
            self.region,
            self.satellite.replace('-', ""),
            self.status
        )
    }

    fn product(&self) -> StoredProduct {
        let mut product = image(&self.name(), 0, self.channel, self.region, self.status);
        let k = self.k;
        product.bytes = encode_test_png(
            self.width,
            self.height,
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
            );
        product.product_time = Some(UNIX_EPOCH + Duration::from_secs(BASE_TIME + self.seconds));
        product.received = UNIX_EPOCH + Duration::from_secs(BASE_TIME + self.seconds + 30);
        product
    }
}

/// Offers the sources and returns their indexed products, in the order of `specs`.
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

fn parse(value: &Value) -> Recipe {
    ImageIndex::composition_recipe(value).unwrap()
}

/// Red 13 inverted, green 2, blue 7, a mild brightening at the end.
fn standard() -> Value {
    json!({"schema": 1, "name": "Test composition", "description": "for the tests",
        "roles": {
            "red": {"channel": "13", "chain": [{"id": "invert"}]},
            "green": {"channel": "2"},
            "blue": {"channel": "7"}},
        "finish": [{"id": "gamma", "parameters": {"gamma": 120}}]})
}

fn scan() -> [Spec; 3] {
    [Spec::new("13", 0), Spec::new("2", 1), Spec::new("7", 2)]
}

fn trio(products: &[IndexedProduct]) -> Sources {
    Sources {
        red: products[0].clone(),
        green: products[1].clone(),
        blue: products[2].clone(),
    }
}

fn derived_of(station: &Station, id: &str) -> Vec<(String, FileReference)> {
    runtime()
        .block_on(files::derived_of(&station.database, id))
        .unwrap()
}

fn also_in(station: &Station, id: &str) -> Vec<(String, FileReference)> {
    runtime()
        .block_on(files::derived_named_in_metadata(
            &station.database,
            &crate::enhance::compose::PARENT_FIELDS,
            id,
        ))
        .unwrap()
}

fn derived_files(station: &Station) -> BTreeMap<String, String> {
    let directory = station.dir.path().join("derived");
    if directory.exists() {
        files_of(&directory)
    } else {
        BTreeMap::new()
    }
}

fn original_bytes(station: &Station, product: &IndexedProduct) -> Vec<u8> {
    std::fs::read(station.root.join(&product.path)).unwrap()
}

/// The composition the engine makes of the decoded files of `products`: what the Image Manager must
/// store.
fn expected(station: &Station, recipe: &Recipe, products: &[IndexedProduct]) -> Image {
    let mut inputs = Inputs::new();
    for (role, product) in [Role::Red, Role::Green, Role::Blue]
        .into_iter()
        .zip(products)
    {
        let samples = decode_samples(original_bytes(station, product)).unwrap();
        inputs.insert(
            role,
            Image::new(samples.width, samples.height, samples.bits, samples.samples).unwrap(),
        );
    }
    compose(recipe, inputs, &|| false).unwrap()
}

fn mismatch(result: Result<impl std::fmt::Debug, CompositionError>) -> (MismatchReason, Role) {
    match result {
        Err(CompositionError::Mismatch(m)) => (m.reason, m.role),
        Err(other) => panic!("refused, but not as a mismatch: {other:?}"),
        Ok(_) => panic!("not refused"),
    }
}

#[test]
#[allow(clippy::too_many_lines, clippy::cast_possible_truncation)]
fn three_channels_of_one_scan_become_a_colour_version_linked_to_all_their_parents() {
    let station = station();
    let products = index_all(&station, &scan());
    let before: Vec<Vec<u8>> = products
        .iter()
        .map(|p| original_bytes(&station, p))
        .collect();
    let records: Vec<Vec<u8>> = products
        .iter()
        .map(|p| std::fs::read(station.root.join(format!("{}.record", p.path))).unwrap())
        .collect();
    let recipe = parse(&standard());
    let sources = trio(&products);

    let saved = station.index.compose_save(&sources, &recipe).unwrap();
    assert!(saved.version.created);
    assert_eq!(
        (
            saved.version.width,
            saved.version.height,
            saved.version.bits,
            saved.version.channels
        ),
        (40, 30, 8, 3)
    );
    assert_eq!(saved.grid, (40, 30));
    assert_eq!(saved.recipe_digest, recipe_digest(&recipe));
    assert_eq!(
        saved
            .parents
            .iter()
            .map(|p| (p.role, p.id.clone()))
            .collect::<Vec<_>>(),
        [
            (Role::Red, products[0].entry.id.clone()),
            (Role::Green, products[1].entry.id.clone()),
            (Role::Blue, products[2].entry.id.clone()),
        ]
    );

    // The originals and their records, byte for byte.
    for (n, product) in products.iter().enumerate() {
        assert_eq!(original_bytes(&station, product), before[n]);
        assert_eq!(
            std::fs::read(station.root.join(format!("{}.record", product.path))).unwrap(),
            records[n]
        );
        assert_eq!(
            files::checksum_of_file(&station.root.join(&product.path)).unwrap(),
            product.checksum
        );
    }

    // The file: derived area, the stem of the red source, the digest of recipe and sources.
    let reference = &saved.version.reference;
    assert_eq!(reference.area, Area::Derived);
    assert_eq!(reference.product_type, "enhanced");
    assert!(
        reference.path.starts_with("goes-19/2023/11/14/enhanced/"),
        "{}",
        reference.path
    );
    assert!(
        reference
            .path
            .ends_with(&format!("_rgb-{}.png", saved.version.digest)),
        "{}",
        reference.path
    );
    assert!(
        reference.path.contains("c13-0-FD-GOES19-complete_rgb-"),
        "named after the red source: {}",
        reference.path
    );
    assert_ne!(saved.version.digest, saved.recipe_digest);
    // The red source is the primary parent.
    assert_eq!(
        reference.parent_id.as_deref(),
        Some(products[0].entry.id.as_str())
    );

    // The pixels are the engine's, 8-bit RGB.
    let file = station.dir.path().join("derived").join(&reference.path);
    let bytes = std::fs::read(&file).unwrap();
    assert_eq!(files::checksum_of(&bytes), reference.checksum);
    let stored = decode_samples_any(bytes.clone()).unwrap();
    let engine = expected(&station, &recipe, &products);
    assert_eq!(
        (stored.width, stored.height, stored.channels, stored.bits),
        (40, 30, 3, 8)
    );
    assert_eq!(stored.samples, engine.samples());
    // Spot check by hand: red is the inverted channel 13, green and blue are as received.
    let (x, y) = (5, 3);
    let at = (y * 40 + x) * 3;
    let gamma = |v: u32| {
        // The gamma of 1.20 of the recipe: out = max * (in / max)^(1 / 1.2).
        let out = 255.0 * (f64::from(v) / 255.0).powf(1.0 / 1.2);
        out.round() as i64
    };
    for (channel, raw) in [
        (0, 255 - plane(0, x, y)),
        (1, plane(1, x, y)),
        (2, plane(2, x, y)),
    ] {
        let got = i64::from(stored.samples[at + channel]);
        assert!(
            (got - gamma(raw)).abs() <= 1,
            "{channel}: {got} against {}",
            gamma(raw)
        );
    }
    // The file says what it was made with: the canonical recipe, in a text chunk.
    let parts = crate::thumbnail::chunks(&bytes).unwrap();
    let text = parts.iter().find(|(k, _)| k == b"tEXt").unwrap().1;
    assert_eq!(
        std::str::from_utf8(text).unwrap(),
        format!("SWR-Recipe\0{}", recipe.canonical())
    );

    // Every parent is recorded: in the metadata of the version, with the checksum of each file.
    let fields = metadata::list_blocking(&station.database, &saved.version.id).unwrap();
    let get = |name: &str| {
        fields
            .iter()
            .find(|f| f.name == name)
            .map(|f| f.value.clone())
    };
    assert_eq!(get("enhance.kind").as_deref(), Some("composition"));
    assert_eq!(
        get("enhance.parent").as_deref(),
        Some(products[0].entry.id.as_str())
    );
    for (role, product) in ["red", "green", "blue"].into_iter().zip(&products) {
        assert_eq!(
            get(&format!("enhance.parent.{role}")),
            Some(product.entry.id.clone())
        );
        assert_eq!(
            get(&format!("enhance.parent_checksum.{role}")),
            Some(product.checksum.clone())
        );
    }
    assert_eq!(get("enhance.channel.green").as_deref(), Some("2"));
    assert_eq!(
        get("enhance.tolerance_seconds"),
        Some(SCAN_TOLERANCE_SECONDS.to_string())
    );
    assert_eq!(
        (
            get("enhance.grid_width").as_deref(),
            get("enhance.grid_height").as_deref()
        ),
        (Some("40"), Some("30"))
    );
    assert_eq!(get("enhance.engine").as_deref(), Some("swr-image-proc"));
    assert_eq!(
        (
            get("enhance.channels").as_deref(),
            get("enhance.bit_depth").as_deref()
        ),
        (Some("3"), Some("8"))
    );
    assert_eq!(
        get("enhance.step_count"),
        None,
        "a composition has a recipe, not a chain"
    );

    // Every source lists the version among its enhancements: the red one as its derived file, the
    // others through the metadata.
    let id = &saved.version.id;
    assert_eq!(
        derived_of(&station, &products[0].entry.id)
            .iter()
            .map(|d| &d.0)
            .collect::<Vec<_>>(),
        [id]
    );
    for product in &products[1..] {
        assert_eq!(derived_of(&station, &product.entry.id), []);
        assert_eq!(
            also_in(&station, &product.entry.id)
                .iter()
                .map(|d| &d.0)
                .collect::<Vec<_>>(),
            [id]
        );
    }
    assert_eq!(
        parents_of(&fields)
            .iter()
            .map(|(role, _)| *role)
            .collect::<Vec<_>>(),
        [Role::Red, Role::Green, Role::Blue]
    );
    // The version describes itself: its parents with their roles, the recipe it was made with.
    let described = station.index.describe_composition(id).unwrap();
    assert_eq!(described.recipe, Some(recipe.to_json()));
    assert_eq!(
        described.recipe_digest.as_deref(),
        Some(saved.recipe_digest.as_str())
    );
    assert_eq!(described.tolerance_seconds, Some(60));
    assert_eq!(described.grid, Some((40, 30)));
    assert_eq!(
        described
            .parents
            .iter()
            .map(|p| (
                p.role,
                p.id.as_str(),
                p.checksum.as_deref(),
                p.channel.as_deref(),
                p.available
            ))
            .collect::<Vec<_>>(),
        [
            (
                Role::Red,
                products[0].entry.id.as_str(),
                Some(products[0].checksum.as_str()),
                Some("13"),
                true
            ),
            (
                Role::Green,
                products[1].entry.id.as_str(),
                Some(products[1].checksum.as_str()),
                Some("2"),
                true
            ),
            (
                Role::Blue,
                products[2].entry.id.as_str(),
                Some(products[2].checksum.as_str()),
                Some("7"),
                true
            ),
        ]
    );
    let plain = station.index.describe_enhancement(id, reference);
    assert_eq!(
        (plain.channels, plain.bits, plain.chain),
        (3, Some(8), None)
    );
    assert_eq!(plain.digest.as_deref(), Some(saved.version.digest.as_str()));
    // An original, and a version made by a chain, are not compositions.
    assert!(
        station
            .index
            .describe_composition(&products[0].entry.id)
            .is_none()
    );

    // Listed in the index beside its red source: an 8-bit version of kind enhanced, no single channel.
    wait("the version is indexed", || station.all().len() == 4);
    let rows = station.all();
    let version = rows.iter().find(|p| p.entry.id == *id).unwrap();
    let (e, red) = (&version.entry, &products[0].entry);
    assert_eq!(e.product_type, "enhanced");
    assert_eq!(e.channel, None);
    // Task 270: with no channel and no rule it is named after its recipe and the channels it mixes.
    let title = e.title.as_deref().unwrap();
    assert!(title.contains('('), "{title}");
    assert_eq!(
        (e.satellite.as_ref(), e.region.as_ref()),
        (red.satellite.as_ref(), red.region.as_ref())
    );
    assert_eq!(
        (e.product_time, e.status, e.media),
        (red.product_time, red.status, red.media)
    );
    assert_eq!(
        (e.width, e.height, e.bit_depth),
        (Some(40), Some(30), Some(8))
    );
    assert_eq!(
        version.parent_id.as_deref(),
        Some(products[0].entry.id.as_str())
    );
    wait("the thumbnail", || {
        matches!(
            station.index.thumbnail(version),
            ThumbnailLookup::Ready { .. }
        )
    });

    // The history of every parent and of the version says a composition was made.
    for product in &products {
        wait("the history of a parent", || {
            swr_storage::history::list_blocking(&station.database, &product.entry.id, 50).is_ok_and(
                |h| {
                    h.iter().any(|x| {
                        x.kind == "derived_created"
                            && serde_json::from_str::<Value>(&x.detail).is_ok_and(|d| {
                                d["kind"] == "composition" && d["version"] == id.as_str()
                            })
                    })
                },
            )
        });
    }
    wait("the history of the version", || {
        swr_storage::history::list_blocking(&station.database, id, 50).is_ok_and(|h| {
            h.iter().any(|x| {
                x.kind == "derived_created"
                    && serde_json::from_str::<Value>(&x.detail)
                        .is_ok_and(|d| d["parents"].as_array().is_some_and(|p| p.len() == 3))
            })
        })
    });
    assert_eq!(station.index.enhance_status().saved, 1);
    station.stop();
}

#[test]
fn the_same_recipe_on_the_same_sources_is_the_same_version_and_stored_once() {
    let station = station();
    let products = index_all(&station, &scan());
    let sources = trio(&products);
    let first = station
        .index
        .compose_save(&sources, &parse(&standard()))
        .unwrap();
    let files_after_first = derived_files(&station);
    let fields_after_first = metadata::list_blocking(&station.database, &first.version.id).unwrap();
    let second = station
        .index
        .compose_save(&sources, &parse(&standard()))
        .unwrap();
    assert!(first.version.created && !second.version.created);
    assert_eq!(first.version.id, second.version.id);
    assert_eq!(first.version.digest, second.version.digest);
    assert_eq!(derived_of(&station, &products[0].entry.id).len(), 1);
    assert_eq!(station.index.enhance_status().saved, 1);
    assert_eq!(derived_files(&station), files_after_first);
    // The record the version was given the first time is not rewritten.
    assert_eq!(
        metadata::list_blocking(&station.database, &first.version.id).unwrap(),
        fields_after_first
    );

    // A renamed recipe does the same to the pixels: the same version.
    let mut renamed = standard();
    renamed["name"] = json!("Another name");
    renamed["description"] = json!("");
    let third = station
        .index
        .compose_save(&sources, &parse(&renamed))
        .unwrap();
    assert!(!third.version.created);
    assert_eq!(third.version.id, first.version.id);

    // Another parameter is another version; so are other sources with the same recipe.
    let mut other = standard();
    other["finish"] = json!([{"id": "gamma", "parameters": {"gamma": 150}}]);
    let different = station
        .index
        .compose_save(&sources, &parse(&other))
        .unwrap();
    assert!(different.version.created);
    assert_ne!(different.version.id, first.version.id);
    assert_ne!(different.version.digest, first.version.digest);
    assert_ne!(different.recipe_digest, first.recipe_digest);
    assert_eq!(derived_of(&station, &products[0].entry.id).len(), 2);

    let later: Vec<Spec> = scan()
        .into_iter()
        .map(|spec| Spec {
            seconds: 900,
            k: spec.k + 20,
            ..spec
        })
        .collect();
    let later = index_all(&station, &later);
    let next = station
        .index
        .compose_save(&trio(&later), &parse(&standard()))
        .unwrap();
    assert!(next.version.created);
    assert_ne!(next.version.digest, first.version.digest);
    assert_ne!(next.version.id, first.version.id);
    assert_eq!(
        next.recipe_digest, first.recipe_digest,
        "the recipe is the same"
    );
    station.stop();
}

#[test]
#[allow(clippy::too_many_lines)]
fn sources_that_do_not_belong_together_are_refused_with_the_role_and_the_reason() {
    let station = station();
    let good = index_all(&station, &scan());
    let recipe = parse(&standard());

    // Each case: the sources, and the refusal the rules give.
    let mut cases: Vec<(&str, Vec<IndexedProduct>, MismatchReason, Role)> = Vec::new();
    // A scan time too far from the others.
    let far = index_all(
        &station,
        &[Spec {
            seconds: 61,
            ..Spec::new("7", 13)
        }],
    );
    cases.push((
        "time",
        vec![good[0].clone(), good[1].clone(), far[0].clone()],
        MismatchReason::TimeApart,
        Role::Blue,
    ));
    // Another region and another satellite.
    let region = index_all(
        &station,
        &[Spec {
            region: "M1",
            ..Spec::new("2", 11)
        }],
    );
    cases.push((
        "region",
        vec![good[0].clone(), region[0].clone(), good[2].clone()],
        MismatchReason::DifferentRegion,
        Role::Green,
    ));
    let satellite = index_all(
        &station,
        &[Spec {
            satellite: "GOES-18",
            ..Spec::new("7", 12)
        }],
    );
    cases.push((
        "satellite",
        vec![good[0].clone(), good[1].clone(), satellite[0].clone()],
        MismatchReason::DifferentSatellite,
        Role::Blue,
    ));
    // An incomplete image: its missing lines would show as black.
    let incomplete = index_all(
        &station,
        &[Spec {
            status: "incomplete",
            ..Spec::new("2", 14)
        }],
    );
    cases.push((
        "incomplete",
        vec![good[0].clone(), incomplete[0].clone(), good[2].clone()],
        MismatchReason::Incomplete,
        Role::Green,
    ));
    // The wrong channel for the role.
    cases.push((
        "channel",
        vec![good[1].clone(), good[0].clone(), good[2].clone()],
        MismatchReason::WrongChannel,
        Role::Red,
    ));
    // A derived version: it was already processed.
    let made = station
        .index
        .enhance_save(
            &good[1],
            &ImageIndex::enhancement_chain(&json!([{"id": "invert"}])).unwrap(),
        )
        .unwrap();
    wait("the version is indexed", || {
        index::get_blocking(&station.database, &made.id)
            .unwrap()
            .is_some()
    });
    let derived = index::get_blocking(&station.database, &made.id)
        .unwrap()
        .unwrap();
    // It has the channel of its original, so only the rule about derived versions can refuse it.
    assert_eq!(derived.entry.channel.as_deref(), Some("2"));
    cases.push((
        "derived",
        vec![good[0].clone(), derived, good[2].clone()],
        MismatchReason::Derived,
        Role::Green,
    ));
    let derived_before = derived_files(&station);

    for (what, products, reason, role) in cases {
        let sources = trio(&products);
        assert_eq!(
            mismatch(station.index.compose_preview(&sources, &recipe, 512)),
            (reason, role),
            "preview, {what}"
        );
        assert_eq!(
            mismatch(station.index.compose_save(&sources, &recipe)),
            (reason, role),
            "save, {what}"
        );
    }
    // Nothing was stored for any of them.
    assert_eq!(derived_files(&station), derived_before);
    assert_eq!(
        station.index.enhance_status().saved,
        1,
        "only the chain version of the test"
    );

    // What is not an image is refused before anything is read.
    station.offer(text("w.txt", 0));
    wait("the text is indexed", || {
        station.all().iter().any(|p| p.entry.media == Media::Other)
    });
    let words = station
        .all()
        .into_iter()
        .find(|p| p.entry.media == Media::Other)
        .unwrap();
    let mut with_words = trio(&good);
    with_words.green = words;
    assert_eq!(
        station
            .index
            .compose_save(&with_words, &recipe)
            .unwrap_err(),
        CompositionError::Enhance(EnhanceError::NotAnImage)
    );
    station.stop();
}

#[test]
fn a_file_that_changed_since_it_was_matched_is_refused() {
    let station = station();
    let products = index_all(&station, &scan());
    let mut stale = trio(&products);
    stale.green.checksum = "0".repeat(64);
    assert_eq!(
        station
            .index
            .compose_save(&stale, &parse(&standard()))
            .unwrap_err(),
        CompositionError::Changed(Role::Green)
    );
    assert_eq!(derived_files(&station), BTreeMap::new());
    assert_eq!(derived_of(&station, &products[0].entry.id), []);
    station.stop();
}

#[test]
fn a_source_of_half_the_size_is_enlarged_and_the_preview_has_the_geometry_of_the_version() {
    let station = station();
    let big = |channel, k| Spec {
        width: 400,
        height: 300,
        ..Spec::new(channel, k)
    };
    let specs = [
        big("13", 0),
        big("2", 1),
        Spec {
            width: 200,
            height: 150,
            ..Spec::new("7", 2)
        },
    ];
    let products = index_all(&station, &specs);
    let recipe = parse(&standard());
    let sources = trio(&products);

    let saved = station.index.compose_save(&sources, &recipe).unwrap();
    // The grid is the largest source's; the small one was enlarged to it.
    assert_eq!((saved.version.width, saved.version.height), (400, 300));
    assert_eq!(saved.grid, (400, 300));
    let stored = std::fs::read(
        station
            .dir
            .path()
            .join("derived")
            .join(&saved.version.reference.path),
    )
    .unwrap();
    let stored = decode_samples_any(stored).unwrap();
    assert_eq!(
        stored.samples,
        expected(&station, &recipe, &products).samples()
    );

    // The preview reduces every source before its chain, and the three come out the same size.
    let preview = station
        .index
        .compose_preview(&sources, &recipe, 100)
        .unwrap();
    assert_eq!((preview.width, preview.height), (100, 75));
    assert_eq!((preview.source_width, preview.source_height), (400, 300));
    assert_eq!((preview.bits, preview.channels), (8, 3));
    assert!(preview.reduced);
    // The geometry is the stored version's, scaled: 400 x 300 to 100 x 75.
    assert_eq!(
        (preview.width * 4, preview.height * 4),
        (saved.version.width, saved.version.height)
    );
    // A preview that is not reduced is the stored version.
    let whole = station
        .index
        .compose_preview(&sources, &recipe, 2_048)
        .unwrap();
    assert!(!whole.reduced);
    assert_eq!((whole.width, whole.height), (400, 300));
    // The preview is made from the same files and the same recipe.
    let picture = decode_samples_any(whole.png).unwrap();
    assert_eq!(picture.samples, stored.samples);
    // A preview stores nothing.
    assert_eq!(derived_of(&station, &products[0].entry.id).len(), 1);
    assert_eq!(station.index.enhance_status().previews, 2);

    // A second preview of the same sources (another finish) is made from the reduced sources kept.
    let mut other = standard();
    other["finish"] = json!([{"id": "invert"}]);
    let again = station
        .index
        .compose_preview(&sources, &parse(&other), 100)
        .unwrap();
    assert_eq!((again.width, again.height), (100, 75));
    station.stop();
}

#[test]
fn a_preview_of_a_scan_in_two_sizes_enlarges_below_the_requested_side() {
    let station = station();
    let specs = [
        Spec {
            width: 400,
            height: 300,
            ..Spec::new("13", 0)
        },
        Spec {
            width: 400,
            height: 300,
            ..Spec::new("2", 1)
        },
        Spec {
            width: 200,
            height: 150,
            ..Spec::new("7", 2)
        },
    ];
    let products = index_all(&station, &specs);
    // The side asked is between the two sizes: the small source is enlarged to the reduced large one.
    let preview = station
        .index
        .compose_preview(&trio(&products), &parse(&standard()), 300)
        .unwrap();
    assert_eq!((preview.width, preview.height), (300, 225));
    assert_eq!(decode(preview.png).unwrap().pixels.len(), 300 * 225 * 3);
    station.stop();
}

#[test]
fn a_step_that_cannot_be_applied_to_the_image_names_its_place_in_the_recipe() {
    let station = station();
    let products = index_all(&station, &scan());
    // 0.10 % and 0.15 % of 255 round to the same count: not a valid pair at 8 bits.
    let mut thin = standard();
    thin["roles"]["green"]["chain"] =
        json!([{"id": "levels", "parameters": {"blackPoint": 10, "whitePoint": 15}}]);
    let sources = trio(&products);
    for result in [
        station
            .index
            .compose_preview(&sources, &parse(&thin), 512)
            .map(|_| ()),
        station
            .index
            .compose_save(&sources, &parse(&thin))
            .map(|_| ()),
    ] {
        match result {
            Err(CompositionError::Step { field, message }) => {
                assert_eq!(field, "roles.green.chain[0]");
                assert!(!message.is_empty());
            }
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(derived_of(&station, &products[0].entry.id), []);
    station.stop();
}

#[test]
#[allow(clippy::too_many_lines)]
fn the_files_of_a_scan_are_found_one_per_channel_and_a_recipe_finds_its_sources() {
    let station = station();
    let specs = [
        Spec::new("13", 0),
        Spec {
            seconds: 30,
            ..Spec::new("13", 3)
        },
        Spec::new("2", 1),
        Spec::new("7", 2),
        Spec {
            status: "incomplete",
            ..Spec::new("15", 4)
        },
        // Not of this scan: another region, another satellite, the next scan.
        Spec {
            region: "M1",
            ..Spec::new("9", 5)
        },
        Spec {
            satellite: "GOES-18",
            ..Spec::new("9", 6)
        },
        Spec {
            seconds: 600,
            ..Spec::new("9", 7)
        },
    ];
    let products = index_all(&station, &specs);
    let anchor = &products[0];

    let siblings = station.index.scan_siblings(anchor).unwrap();
    let summary: Vec<_> = siblings
        .iter()
        .map(|s| {
            (
                s.product.entry.channel.clone().unwrap(),
                s.product.path.rsplit('/').next().unwrap().to_owned(),
                s.offset_ms,
                s.usable,
                s.reason,
                s.anchor,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("2".to_owned(), specs[2].name(), 0, true, None, false),
            ("7".to_owned(), specs[3].name(), 0, true, None, false),
            // Two files of channel 13: the closest in time to the anchor, which is the anchor.
            ("13".to_owned(), specs[0].name(), 0, true, None, true),
            (
                "15".to_owned(),
                specs[4].name(),
                0,
                false,
                Some(MismatchReason::Incomplete),
                false
            ),
        ]
    );
    // From the other file of channel 13 the scan is the same but its own file is the one of 13.
    let from_other = station.index.scan_siblings(&products[1]).unwrap();
    let thirteen = from_other
        .iter()
        .find(|s| s.product.entry.channel.as_deref() == Some("13"))
        .unwrap();
    assert!(thirteen.anchor);
    assert_eq!(from_other.len(), 4);

    // Every channel of a recipe found: the sources of the standard recipe.
    let found = station
        .index
        .resolve_recipe(&parse(&standard()), anchor)
        .unwrap();
    assert_eq!(
        found.iter().map(|r| r.channel.as_str()).collect::<Vec<_>>(),
        ["13", "2", "7"]
    );
    for (resolved, product) in found.iter().zip([&products[0], &products[2], &products[3]]) {
        match &resolved.resolution {
            Resolution::Found {
                product: found,
                offset_ms,
            } => {
                assert_eq!(found.entry.id, product.entry.id);
                assert_eq!(*offset_ms, 0);
            }
            other => panic!("{:?}: {other:?}", resolved.role),
        }
    }
    // A channel that was not received, a channel that is incomplete.
    let mut wants = standard();
    wants["roles"]["green"]["channel"] = json!("9");
    wants["roles"]["blue"]["channel"] = json!("15");
    let found = station
        .index
        .resolve_recipe(&parse(&wants), anchor)
        .unwrap();
    assert!(matches!(found[0].resolution, Resolution::Found { .. }));
    assert!(matches!(found[1].resolution, Resolution::Missing));
    assert!(matches!(
        &found[2].resolution,
        Resolution::Refused(m) if m.reason == MismatchReason::Incomplete && m.role == Role::Blue
    ));
    // A scan with no satellite or region, and no reception to stand for it (ADR-037), has no
    // siblings.
    let mut nameless = anchor.clone();
    nameless.entry.region = None;
    nameless.entry.reception = None;
    assert!(station.index.scan_siblings(&nameless).unwrap().is_empty());
    station.stop();
}

#[test]
fn each_file_near_the_anchor_is_not_enough_when_the_three_are_too_far_apart() {
    let station = station();
    // The anchor in the middle, the two others 50 s before and after: each within 60 s of the
    // anchor and 100 s of each other.
    let specs = [
        Spec {
            seconds: 100,
            ..Spec::new("13", 0)
        },
        Spec {
            seconds: 50,
            ..Spec::new("2", 1)
        },
        Spec {
            seconds: 150,
            ..Spec::new("7", 2)
        },
    ];
    let products = index_all(&station, &specs);
    let found = station
        .index
        .resolve_recipe(&parse(&standard()), &products[0])
        .unwrap();
    let refused: Vec<_> = found
        .iter()
        .filter_map(|r| match &r.resolution {
            Resolution::Refused(m) => Some((m.reason, m.role)),
            _ => None,
        })
        .collect();
    assert_eq!(refused, [(MismatchReason::TimeApart, Role::Blue)]);
    // The offsets are signed.
    let green = found.iter().find(|r| r.role == Role::Green).unwrap();
    assert!(matches!(
        &green.resolution,
        Resolution::Found {
            offset_ms: -50_000,
            ..
        }
    ));
    station.stop();
}

#[test]
fn a_parent_that_was_removed_is_reported_and_the_version_stays_whole() {
    let station = station();
    let products = index_all(&station, &scan());
    let saved = station
        .index
        .compose_save(&trio(&products), &parse(&standard()))
        .unwrap();
    assert!(index::remove_blocking(&station.database, &products[1].entry.id).unwrap());
    let described = station
        .index
        .describe_composition(&saved.version.id)
        .unwrap();
    let green = described
        .parents
        .iter()
        .find(|p| p.role == Role::Green)
        .unwrap();
    assert_eq!(green.id, products[1].entry.id);
    assert!(!green.available);
    assert_eq!(described.parents.iter().filter(|p| p.available).count(), 2);
    assert!(described.recipe.is_some());
    // The file and its record are still there.
    let file = station
        .dir
        .path()
        .join("derived")
        .join(&saved.version.reference.path);
    assert!(file.is_file());
    assert_eq!(
        derived_of(&station, &products[0].entry.id).len(),
        1,
        "the red source still lists it"
    );
    station.stop();
}

#[test]
fn the_record_of_a_composition_is_read_back_and_a_damaged_one_is_not_believed() {
    let station = station();
    let products = index_all(&station, &scan());
    let saved = station
        .index
        .compose_save(&trio(&products), &parse(&standard()))
        .unwrap();
    let mut fields = metadata::list_blocking(&station.database, &saved.version.id).unwrap();
    let info = info_from_fields(&fields).unwrap();
    assert_eq!(info.recipe, Some(parse(&standard()).to_json()));
    // A step that does not parse: the recipe is not offered, the parents still are.
    for field in &mut fields {
        if field.name == "enhance.recipe.red.step.1" {
            field.value = "{\"id\": \"inv".to_owned();
        }
    }
    let damaged = info_from_fields(&fields).unwrap();
    assert_eq!(damaged.recipe, None);
    assert_eq!(damaged.parents.len(), 3);
    // A version that is not a composition has no composition info.
    fields.retain(|f| f.name != "enhance.kind");
    assert!(info_from_fields(&fields).is_none());
    assert!(parents_of(&[]).is_empty());
    station.stop();
}

#[test]
fn composition_jobs_wait_in_the_same_bounded_queue_as_every_other_enhancement() {
    let station = station();
    let products = index_all(&station, &scan());
    let sources = trio(&products);
    let recipe = parse(&standard());
    let enhancer = &station.index.shared.enhancer;
    // The worker is held by one job; eight more fill the queue (their callers give up, the jobs stay).
    let (release, hold) = std::sync::mpsc::channel();
    let (taken, begun) = std::sync::mpsc::channel();
    let outcome = std::thread::scope(|scope| {
        let worker_job = scope
            .spawn(move || enhancer.submit_hold_for_test(Duration::from_secs(20), taken, hold));
        begun.recv_timeout(Duration::from_secs(20)).unwrap();
        for _ in 0..crate::enhance::QUEUE_CAPACITY {
            assert_eq!(
                enhancer.submit_for_test(Duration::from_millis(1)),
                Err(EnhanceError::TimedOut)
            );
        }
        // A preview and a save are refused at once, not kept waiting.
        let refused_before = station.index.enhance_status().refused;
        assert_eq!(
            station
                .index
                .compose_preview(&sources, &recipe, 512)
                .unwrap_err(),
            CompositionError::Enhance(EnhanceError::Busy)
        );
        assert_eq!(
            station.index.compose_save(&sources, &recipe).unwrap_err(),
            CompositionError::Enhance(EnhanceError::Busy)
        );
        assert_eq!(station.index.enhance_status().refused, refused_before + 2);
        drop(release);
        worker_job.join().unwrap()
    });
    assert_eq!(outcome, Ok(()));
    // The queue drains and the same request is served.
    wait("the queue drains", || {
        station.index.enhance_status().queued == 0
    });
    assert!(
        station
            .index
            .compose_preview(&sources, &recipe, 512)
            .is_ok()
    );
    assert_eq!(derived_of(&station, &products[0].entry.id), []);
    station.stop();
}

#[test]
fn a_stopped_index_answers_stopped_to_a_composition() {
    let station = station();
    let products = index_all(&station, &scan());
    let index = station.index.clone();
    assert!(index.shutdown_within(hang_bound()));
    assert_eq!(
        index
            .compose_preview(&trio(&products), &parse(&standard()), 512)
            .unwrap_err(),
        CompositionError::Enhance(EnhanceError::Stopped)
    );
    let _ = station.store.shutdown(Duration::from_secs(5));
    let _ = station.database.shutdown(Duration::from_secs(5));
    let _ = station.threads.shutdown(Duration::from_secs(5));
}

/// Measures the composition of three real-size full-disk channels end to end (5424 x 5424, 10 bits in
/// a 16-bit PNG, a recipe with a chain on each role and a finish chain): the preview, then the stored
/// version. Prints the times and the wall-clock instants of the full-size work, so a process monitor
/// can be read for the memory of that phase. Run in release mode:
/// `cargo test --release -p swr-image --lib measure_a_full_disk_composition -- --ignored --nocapture`.
#[test]
#[ignore = "builds three full-disk images: run in release mode with --ignored --nocapture"]
fn measure_a_full_disk_composition() {
    fn now_ms() -> u128 {
        std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis()
    }
    let station = station();
    let side = 5_424_u32;
    let specs = [("13", 0_usize), ("2", 1), ("7", 2)];
    for (channel, k) in specs {
        let mut product = image(&format!("full-{channel}.png"), 0, channel, "FD", "complete");
        product.bytes = encode_test_png(
            side,
            side,
            16,
            0,
            0,
            move |x, y| u32::try_from((x * 7 + y * 5 + k * 61) % 1_024).unwrap(),
            |_| 0,
        );
        println!("original {channel}: {} octets", product.bytes.len());
        station.offer(product);
    }
    wait("the products are indexed", || station.all().len() == 3);
    let all = station.all();
    let find = |channel: &str| {
        all.iter()
            .find(|p| p.entry.channel.as_deref() == Some(channel))
            .unwrap()
            .clone()
    };
    let sources = Sources {
        red: find("13"),
        green: find("2"),
        blue: find("7"),
    };
    // Let the thumbnails and the renditions of the originals finish, so they are not in the numbers.
    for product in [&sources.red, &sources.green, &sources.blue] {
        wait("the thumbnail", || {
            matches!(
                station.index.thumbnail(product),
                ThumbnailLookup::Ready { .. }
            )
        });
    }
    std::thread::sleep(Duration::from_secs(20));
    let recipe = parse(&standard());
    let started = Instant::now();
    let preview = station
        .index
        .compose_preview(&sources, &recipe, 1_024)
        .unwrap();
    println!(
        "preview 1024: first {:.2?}, {}x{}, {} octets",
        started.elapsed(),
        preview.width,
        preview.height,
        preview.png.len()
    );
    let again = Instant::now();
    station
        .index
        .compose_preview(&sources, &recipe, 1_024)
        .unwrap();
    println!(
        "preview 1024: second (sources kept) {:.2?}",
        again.elapsed()
    );
    std::thread::sleep(Duration::from_secs(5));
    println!("SAVE_START_MS {}", now_ms());
    let started = Instant::now();
    let saved = station.index.compose_save(&sources, &recipe).unwrap();
    let elapsed = started.elapsed();
    println!("SAVE_END_MS {}", now_ms());
    println!(
        "save: {elapsed:.2?}, {}x{} {} channels, {} octets",
        saved.version.width,
        saved.version.height,
        saved.version.channels,
        saved.version.reference.size
    );
    std::thread::sleep(Duration::from_secs(5));
    station.stop();
}

#[test]
fn a_false_colour_recipe_looks_up_two_channels_and_never_decodes_the_blue_source() {
    let station = station();
    let products = index_all(&station, &[Spec::new("2", 0), Spec::new("13", 1)]);
    let recipe = parse(&json!({"schema": 1, "name": "FC", "roles": {
        "red": {"channel": "2"}, "green": {"channel": "13"}, "blue": {"channel": "13"}},
        "merge": {"kind": "lookup2d", "table": "wxstar", "curve": "wxstar"}}));
    let sources = Sources {
        red: products[0].clone(),
        green: products[1].clone(),
        blue: products[1].clone(),
    };

    let saved = station.index.compose_save(&sources, &recipe).unwrap();
    assert_eq!(
        (
            saved.version.width,
            saved.version.height,
            saved.version.channels
        ),
        (40, 30, 3)
    );

    let file = station
        .dir
        .path()
        .join("derived")
        .join(&saved.version.reference.path);
    let stored = decode_samples_any(std::fs::read(file).unwrap()).unwrap();
    let rows = decode_samples(original_bytes(&station, &products[0])).unwrap();
    let columns = decode_samples(original_bytes(&station, &products[1])).unwrap();
    let table = swr_image_proc::false_colour::entry("wxstar")
        .unwrap()
        .table()
        .unwrap();
    let (curve, _) = swr_image_proc::false_colour::curve("wxstar").unwrap();
    let expected = swr_image_proc::false_colour::lookup(
        &Image::new(rows.width, rows.height, rows.bits, rows.samples).unwrap(),
        &Image::new(columns.width, columns.height, columns.bits, columns.samples).unwrap(),
        Some(&curve),
        &table,
        &|| false,
    )
    .unwrap();
    assert_eq!(stored.samples, expected.samples());
    // A pixel by hand: the row is the curve of channel 02, the column channel 13.
    let (col, row) = (5, 3);
    let [r, g, b] = table.at(
        curve.get(u8::try_from(plane(0, col, row)).unwrap()),
        u8::try_from(plane(1, col, row)).unwrap(),
    );
    let at = (row * 40 + col) * 3;
    let got: Vec<u32> = stored.samples[at..at + 3]
        .iter()
        .map(|&v| u32::from(v))
        .collect();
    assert_eq!(got, [u32::from(r), u32::from(g), u32::from(b)]);
}

#[test]
fn a_recipe_finds_an_imported_table_and_one_that_is_missing_names_the_member() {
    use swr_image_proc::false_colour::Table2d;
    let station = station();
    let products = index_all(&station, &[Spec::new("2", 0), Spec::new("13", 1)]);
    let sources = Sources {
        red: products[0].clone(),
        green: products[1].clone(),
        blue: products[1].clone(),
    };
    let recipe = parse(&json!({"schema": 1, "name": "Mine", "roles": {
        "red": {"channel": "2"}, "green": {"channel": "13"}, "blue": {"channel": "13"}},
        "merge": {"kind": "lookup2d", "table": "mine"}}));

    // Not imported yet: refused with the member at fault, nothing stored.
    let missing = station.index.compose_save(&sources, &recipe).unwrap_err();
    assert!(
        matches!(&missing, CompositionError::Step { field, .. } if field == "merge.table"),
        "{missing:?}"
    );

    // A table whose colour is its row, its column and 9.
    let mut rgb = Vec::new();
    for r in 0..=255_u8 {
        for c in 0..=255_u8 {
            rgb.extend([r, c, 9]);
        }
    }
    let folder = station.dir.path().join("tables2d");
    crate::table2d::Library::new(folder.clone())
        .save(
            "mine",
            "Mine",
            &Table2d::from_rgb(&rgb).unwrap(),
            None,
            false,
        )
        .unwrap();
    station.index.set_table_directory(folder);
    let saved = station.index.compose_save(&sources, &recipe).unwrap();
    let file = station
        .dir
        .path()
        .join("derived")
        .join(&saved.version.reference.path);
    let stored = decode_samples_any(std::fs::read(file).unwrap()).unwrap();
    let (x, y) = (7, 2);
    let at = (y * 40 + x) * 3;
    // Fill sides aside, the row is channel 02's value, the column channel 13's.
    assert_eq!(
        stored.samples[at..at + 3],
        [
            u16::try_from(plane(0, x, y)).unwrap(),
            u16::try_from(plane(1, x, y)).unwrap(),
            9
        ]
    );
}

#[test]
fn a_composition_is_in_the_processing_history_of_each_of_its_three_originals() {
    let station = station();
    let products = index_all(&station, &scan());
    let saved = station
        .index
        .compose_save(&trio(&products), &parse(&standard()))
        .unwrap();
    for product in &products {
        let tree = station.index.processing_history(&product.entry.id);
        assert_eq!(tree.len(), 1, "{}", product.path);
        assert_eq!(tree[0].id, saved.version.id);
        assert_eq!(tree[0].kind, "composition");
        let parents: Vec<(&str, &str)> = tree[0]
            .parents
            .iter()
            .map(|(role, id, present)| {
                assert!(present);
                (role.as_str(), id.as_str())
            })
            .collect();
        let expected: Vec<(&str, &str)> = ["red", "green", "blue"]
            .into_iter()
            .zip(&products)
            .map(|(role, p)| (role, p.entry.id.as_str()))
            .collect();
        assert_eq!(parents, expected);
        assert_eq!(
            tree[0].recipe.as_ref().unwrap()["roles"]["green"]["channel"],
            "2"
        );
    }
    // A recipe version is not a chain: it cannot be applied again as one.
    assert_eq!(
        station
            .index
            .processing_reapply(&saved.version.id, &products[0]),
        Err(crate::processing::ReapplyError::NotAChain)
    );
    station.stop();
}

// ---- the channel images of a pass (ADR-037) ----------------------------------------------------

/// A channel image of a pass as the Meteor LRPT plugin stores it: no satellite or region, one
/// reception, the missing parts listed in `areas` (`x0-x1:y0-y1`), or nothing said about them.
fn pass_image(
    channel: &str,
    k: usize,
    status: &str,
    areas: Option<&str>,
    reception: &str,
) -> StoredProduct {
    let name = format!("lrpt-{reception}-{channel}-{status}.png");
    let mut record = format!(
        "format=swr-product-record/1\nproduct={name}\ntype=lrpt-image\nstatus={status}\n\
         image.channel={channel}\nimage.format=png\nimage.columns=40\nimage.lines=30\n"
    );
    if let Some(areas) = areas {
        let _ = writeln!(record, "image.missing_areas={areas}");
    }
    StoredProduct {
        plugin: "meteor-lrpt".to_owned(),
        satellite: None,
        kind: "lrpt-image".to_owned(),
        name,
        bytes: encode_test_png(40, 30, 8, 0, 0, move |x, y| plane(k, x, y), |_| 0),
        record,
        received: UNIX_EPOCH + Duration::from_secs(BASE_TIME + 120),
        product_time: Some(UNIX_EPOCH + Duration::from_secs(BASE_TIME)),
        reception: Some(reception.to_owned()),
    }
}

/// Offers `products` and returns their indexed rows, in the same order.
fn index_products(station: &Station, products: Vec<StoredProduct>) -> Vec<IndexedProduct> {
    let before = station.all().len();
    let names: Vec<String> = products.iter().map(|p| p.name.clone()).collect();
    let count = products.len();
    for product in products {
        station.offer(product);
    }
    wait("the products are indexed", || {
        station.all().len() == before + count
    });
    let all = station.all();
    names
        .iter()
        .map(|name| {
            all.iter()
                .find(|p| p.path.ends_with(name.as_str()) && p.parent_id.is_none())
                .unwrap()
                .clone()
        })
        .collect()
}

/// Channels 2, 2 and 1 as red, green and blue.
fn two_two_one() -> Value {
    json!({"schema": 1, "name": "Pass 2-2-1", "roles": {
        "red": {"channel": "2"}, "green": {"channel": "2"}, "blue": {"channel": "1"}}, "finish": []})
}

#[test]
fn the_channel_images_of_one_pass_compose_and_the_composition_carries_their_missing_parts() {
    let station = station();
    // Channel 1 lost segments inside the pass; channel 2 only at its edges (complete).
    let products = index_products(
        &station,
        vec![
            pass_image("1", 0, "incomplete", Some("0-19:10-12,0-39:0-1"), "r-pass"),
            pass_image("2", 1, "complete", Some("0-39:0-1"), "r-pass"),
        ],
    );
    let (one, two) = (&products[0], &products[1]);
    assert_eq!(one.entry.region, None);
    assert_eq!(one.entry.satellite, None);
    let recipe = parse(&two_two_one());
    let sources = Sources {
        red: two.clone(),
        green: two.clone(),
        blue: one.clone(),
    };
    let saved = station.index.compose_save(&sources, &recipe).unwrap();
    assert!(saved.version.created);

    // Stored incomplete, whatever the red source is, with the missing parts of every source.
    let version = station
        .all()
        .into_iter()
        .find(|p| p.entry.id == saved.version.id)
        .unwrap();
    assert_eq!(version.entry.status, ReceptionStatus::Incomplete);
    assert_eq!(version.entry.channel, None);
    let fields = metadata::list_blocking(&station.database, &saved.version.id).unwrap();
    let value = |name: &str| {
        fields
            .iter()
            .find(|f| f.name == name)
            .map(|f| f.value.clone())
    };
    assert_eq!(
        value("image.missing_areas").as_deref(),
        Some("0-39:0-1,0-19:10-12")
    );
    assert_eq!(
        value("reason").as_deref(),
        Some("composed from an incomplete source")
    );
    let coverage = crate::coverage::Coverage::of(&version.entry, &fields);
    assert!(coverage.known && coverage.regions_complete);
    assert_eq!(coverage.regions.len(), 2);
    assert!(coverage.has_gaps());

    // The scan of a pass is its reception: both channels, the incomplete one usable.
    let siblings = station.index.scan_siblings(one).unwrap();
    let summary: Vec<(String, bool, bool)> = siblings
        .iter()
        .map(|s| {
            (
                s.product.entry.channel.clone().unwrap(),
                s.usable,
                s.coverage_known,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [("1".to_owned(), true, true), ("2".to_owned(), true, false)]
    );
    // The operator's resolution finds the three roles; the strict one (automatic products) refuses
    // the incomplete channel.
    let operator = station
        .index
        .resolve_recipe_for_operator(&recipe, one)
        .unwrap();
    assert!(
        operator
            .iter()
            .all(|r| matches!(r.resolution, Resolution::Found { .. }))
    );
    let strict = station.index.resolve_recipe(&recipe, one).unwrap();
    assert!(matches!(
        &strict[2].resolution,
        Resolution::Refused(m) if m.reason == MismatchReason::Incomplete && m.role == Role::Blue
    ));
    station.stop();
}

#[test]
fn an_incomplete_image_whose_missing_parts_are_not_known_and_another_reception_are_refused() {
    let station = station();
    let products = index_products(
        &station,
        vec![
            pass_image("1", 0, "incomplete", None, "r-pass"),
            pass_image("2", 1, "complete", None, "r-pass"),
            pass_image("1", 2, "complete", None, "r-other"),
        ],
    );
    let recipe = parse(&two_two_one());
    let unknown = Sources {
        red: products[1].clone(),
        green: products[1].clone(),
        blue: products[0].clone(),
    };
    assert!(matches!(
        station.index.compose_save(&unknown, &recipe),
        Err(CompositionError::Mismatch(m)) if m.reason == MismatchReason::Incomplete && m.role == Role::Blue
    ));
    // Two receptions and no satellite or region: nothing says they belong together.
    let apart = Sources {
        blue: products[2].clone(),
        ..unknown
    };
    assert!(matches!(
        station.index.compose_save(&apart, &recipe),
        Err(CompositionError::Mismatch(m)) if m.reason == MismatchReason::UnknownSatellite
    ));
    station.stop();
}
