// SPDX-License-Identifier: GPL-3.0-or-later

//! Virtual channel inventory of the GOES-R HRIT plugin (task 086; `docs/requirements/goes-hrit.md`,
//! "Every channel of the broadcast"): VCDUs go through the plugin's frame decoding, packet
//! reconstruction and file reconstruction stages (built from the composition root's stage
//! registry, every handler registered), the product sink and the product store, and every virtual
//! channel present in the input must end as at least one stored product with a product type
//! (`type` and `source.channel` of its stored record). A virtual channel the decoder does not know
//! is stored as received, never dropped.
//!
//! - In the repository: the known VCDUs (`goes19-hrit-vcdu-nominal`), and a synthetic VCDU stream
//!   on virtual channel 45 (absent from the operational table) carrying an LRIT file of an
//!   unknown file type.
//! - External (`--ignored`, "Not executed" when the file is absent): the 40-minute capture of
//!   task 200 (`goes19-hrit-vcdu-long`, 15 virtual channels); the per-channel table is printed and
//!   recorded in `docs/protocols/goes-hrit-compatibility.md`.
//!
//! ```text
//! cargo test -p satwebreceiver --release --test goes_hrit_inventory -- --include-ignored --nocapture
//! ```

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::cast_possible_truncation,
    dead_code
)]

mod common;
#[path = "../src/goes_hrit.rs"]
mod goes_hrit;
#[path = "../src/products.rs"]
mod products;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::reference_sets::{external_input, root};
use swr_core::{
    EventBus, FrameUnit, OsFamily, Platform, PlatformDescription, PlatformInfo, ProfileOverrides,
    ThreadManager, Unit,
};
use swr_decoder::frame::FrameHeader;
use swr_decoder::packet::{Crc16, PacketHeader};
use swr_pipeline::{ProductSink, Refused, StageRegistry};
use swr_plugin::{BuildContext, Output, Stage, resolve};
use swr_plugin_goes_hrit::product::{RECORD_KIND, UNHANDLED_PREFIX};
use swr_plugin_goes_hrit::protocol::{CRC_INITIAL, CRC_POLYNOMIAL, SYMBOL_RATE, VCDU_OCTETS};
use swr_plugin_goes_hrit::{PLUGIN_ID, Reports};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::files;
use swr_storage::index::{self, IndexQuery};
use swr_storage::{Area, ProductStore, StoreOptions};

use products::{SinkCounters, StoreSink};

const PATIENCE: Duration = Duration::from_secs(600);
const SATELLITE: &str = "goes-19";
/// Fill virtual channel: discarded by design (HRIT-VCDU-03), not a channel of the broadcast.
const FILL_CHANNEL: u8 = 63;
/// A virtual channel absent from the operational table of `docs/protocols/goes-hrit.md`.
const UNKNOWN_CHANNEL: u8 = 45;
/// Octets of the `M_PDU` packet zone of a VCDU.
const ZONE_OCTETS: usize = VCDU_OCTETS - 6 - 2;
/// `M_PDU` first-header pointer: no packet header starts in this zone.
const NO_HEADER: u16 = 0x7FF;
/// APID of fill packets.
const FILL_APID: u16 = 2047;

fn platform() -> Platform {
    Platform::from_description(
        PlatformDescription::from_identification(PlatformInfo::detect(), OsFamily::Linux),
        &ProfileOverrides::new(),
    )
}

/// The plugin's frame decoding, packet reconstruction and file reconstruction stages, built
/// from the composition root's registry, feeding the product sink of the composition root.
struct Chain {
    stages: Vec<Box<dyn Stage>>,
    outputs: Vec<Output>,
    sink: Option<StoreSink>,
    store: ProductStore,
    delivered: u64,
}

impl Chain {
    fn new(data_dir: &Path, threads: &ThreadManager) -> Self {
        Self::with_options(data_dir, threads, StoreOptions::new(8))
    }

    fn with_options(data_dir: &Path, threads: &ThreadManager, options: StoreOptions) -> Self {
        let reports = Reports::new(Duration::from_secs(1));
        let mut registry = StageRegistry::with_catalog();
        goes_hrit::register_stages(&mut registry, &reports);
        let platform = platform();
        let stages: Vec<Box<dyn Stage>> = [
            "goes-hrit.frame_decoding",
            "goes-hrit.packet_reconstruction",
            "goes-hrit.file_reconstruction",
        ]
        .iter()
        .map(|kind| {
            let factory = registry.factory(kind).unwrap();
            let parameters = resolve(factory.parameters(), &BTreeMap::new()).unwrap();
            factory
                .build(
                    &parameters,
                    &BuildContext {
                        profile: platform.profile(),
                        input_rate: SYMBOL_RATE,
                    },
                )
                .unwrap()
        })
        .collect();
        let outputs = stages
            .iter()
            .map(|s| Output::with_capacity(s.info().max_outputs_per_input))
            .collect();
        let store = ProductStore::start(data_dir, options, threads).unwrap();
        let sink = Some(StoreSink::new(
            store.clone(),
            PLUGIN_ID,
            Some(SATELLITE),
            "reception",
            None,
            Arc::new(SinkCounters::default()),
        ));
        Self {
            stages,
            outputs,
            sink,
            store,
            delivered: 0,
        }
    }

    fn run(&mut self, level: usize, unit: &Unit) {
        if level == self.stages.len() {
            self.deliver(unit.clone());
            return;
        }
        self.stages[level].process(unit, &mut self.outputs[level]);
        let produced: Vec<Unit> = self.outputs[level].drain().collect();
        for u in &produced {
            self.run(level + 1, u);
        }
    }

    /// Delivers `unit` as the engine does: a refusal is offered again.
    fn deliver(&mut self, mut unit: Unit) {
        if let Unit::File(f) = &unit
            && f.kind() != RECORD_KIND
        {
            self.delivered += 1;
        }
        let deadline = Instant::now() + PATIENCE;
        loop {
            match self.sink.as_mut().unwrap().deliver(unit) {
                Ok(()) => return,
                Err(Refused { unit: back }) => {
                    assert!(Instant::now() < deadline, "the sink kept refusing");
                    std::thread::sleep(Duration::from_millis(2));
                    unit = back;
                }
            }
        }
    }

    fn vcdu(&mut self, bytes: &[u8]) {
        let mut frame = FrameUnit::with_bound(VCDU_OCTETS).unwrap();
        frame.set(bytes).unwrap();
        frame.corrected = Some(true);
        self.run(0, &Unit::Frame(frame));
    }

    /// Flushes the stages and waits until the store has written every product delivered.
    fn finish(mut self) {
        for level in 0..self.stages.len() {
            self.stages[level].flush(&mut self.outputs[level]);
            let produced: Vec<Unit> = self.outputs[level].drain().collect();
            for u in &produced {
                self.run(level + 1, u);
            }
        }
        // The sink hands its last product over when it is dropped.
        drop(self.sink.take());
        let delivered = self.delivered;
        let deadline = Instant::now() + PATIENCE;
        loop {
            let s = self.store.status();
            assert_eq!(s.rejected, 0, "products rejected by the store: {s:?}");
            if s.written == delivered {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "store: {s:?}, delivered {delivered}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(self.store.shutdown(PATIENCE));
    }
}

/// A stored record: its fields.
type Record = BTreeMap<String, String>;

/// Every record stored under `dir`, recursively.
fn stored_records(dir: &Path, out: &mut Vec<Record>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            stored_records(&path, out);
        } else if path.extension().is_some_and(|e| e == "record") {
            let text = std::fs::read_to_string(&path).unwrap();
            out.push(
                text.lines()
                    .filter_map(|l| l.split_once('='))
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect(),
            );
        }
    }
}

/// Per virtual channel: product type → stored products.
type Inventory = BTreeMap<u8, BTreeMap<String, u64>>;

fn inventory(records: &[Record]) -> Inventory {
    let mut inventory = Inventory::new();
    for r in records {
        let kind = r.get("type").cloned().unwrap_or_default();
        let Some(channel) = r.get("source.channel") else {
            // The original LRIT file a decoding handler forwards beside its product
            // (`plugins.goesHritStoreLritFiles`): the sink writes its record, without transport
            // identifiers. It is never the only product of its file.
            assert!(
                kind.starts_with("lrit-"),
                "record without source.channel: {r:?}"
            );
            continue;
        };
        let channel: u8 = channel.parse().unwrap();
        assert!(!kind.is_empty(), "record without a product type: {r:?}");
        *inventory
            .entry(channel)
            .or_default()
            .entry(kind)
            .or_default() += 1;
    }
    inventory
}

/// The data virtual channels of a VCDU stream (fill excluded).
fn channels_in(raw: &[u8]) -> BTreeMap<u8, u64> {
    let mut channels = BTreeMap::new();
    for v in raw.chunks(VCDU_OCTETS) {
        let h = FrameHeader::parse(v).unwrap();
        if h.virtual_channel != FILL_CHANNEL {
            *channels.entry(h.virtual_channel).or_default() += 1;
        }
    }
    channels
}

/// Runs `vcdus` (each `VCDU_OCTETS`) through the chain into a fresh store; returns the stored
/// records.
fn store_all(vcdus: &[u8]) -> Vec<Record> {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let mut chain = Chain::new(dir.path(), &threads);
    for v in vcdus.chunks(VCDU_OCTETS) {
        chain.vcdu(v);
    }
    chain.finish();
    let mut records = Vec::new();
    stored_records(dir.path(), &mut records);
    records
}

fn print_table(channels: &BTreeMap<u8, u64>, inventory: &Inventory) {
    println!("| VC | VCDUs | Stored products by type |");
    println!("|---|---|---|");
    for (vc, frames) in channels {
        let types = inventory.get(vc).map_or_else(
            || "none".to_owned(),
            |t| {
                t.iter()
                    .map(|(k, n)| format!("`{k}` {n}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            },
        );
        println!("| {vc} | {frames} | {types} |");
    }
}

/// Asserts that every data channel of `channels` has at least one stored product.
fn assert_every_channel_stored(channels: &BTreeMap<u8, u64>, inventory: &Inventory) {
    let missing: Vec<u8> = channels
        .keys()
        .filter(|vc| !inventory.contains_key(vc))
        .copied()
        .collect();
    assert!(
        missing.is_empty(),
        "virtual channels with no stored product: {missing:?}"
    );
    let extra: BTreeSet<&u8> = inventory
        .keys()
        .filter(|vc| !channels.contains_key(vc))
        .collect();
    assert!(extra.is_empty(), "products of absent channels: {extra:?}");
}

#[test]
fn every_channel_of_the_known_vcdus_ends_as_a_stored_product() {
    let raw = std::fs::read(root().join("goes19-hrit-vcdu-nominal/input/vcdu.raw")).unwrap();
    let channels = channels_in(&raw);
    let inventory = inventory(&store_all(&raw));
    print_table(&channels, &inventory);
    assert_every_channel_stored(&channels, &inventory);
    // The set's channels: EMWIN (20, 22) and DCS (32), decoded or stored as received.
    assert_eq!(channels.keys().copied().collect::<Vec<_>>(), [20, 22, 32]);
    assert!(inventory[&20].contains_key("emwin-text"), "{inventory:?}");
    assert_eq!(inventory[&32].keys().collect::<Vec<_>>(), ["unhandled-dcs"]);
}

// ---- Synthetic stream on an unknown virtual channel ----

/// An LRIT file of file type `file_type` (primary header and annotation `name`), data `data`.
fn lrit_file(file_type: u8, name: &str, data: &[u8]) -> Vec<u8> {
    let mut annotation = vec![4, 0, (3 + name.len()) as u8];
    annotation.extend_from_slice(name.as_bytes());
    let header_len = 16 + annotation.len();
    let mut f = vec![0, 0, 16, file_type];
    f.extend_from_slice(&(header_len as u32).to_be_bytes());
    f.extend_from_slice(&((data.len() * 8) as u64).to_be_bytes());
    f.extend_from_slice(&annotation);
    f.extend_from_slice(data);
    f
}

/// The packets (headers, data, CRC) of `file` on `apid`: transport header (file counter `counter`
/// and length in bits) then pieces of at most `piece` octets.
fn packets(file: &[u8], apid: u16, counter: u16, piece: usize) -> Vec<Vec<u8>> {
    let crc = Crc16::new(CRC_POLYNOMIAL, CRC_INITIAL);
    let mut transport = counter.to_be_bytes().to_vec();
    transport.extend_from_slice(&((file.len() * 8) as u64).to_be_bytes());
    transport.extend_from_slice(file);
    let pieces: Vec<&[u8]> = transport.chunks(piece).collect();
    pieces
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let flags = match (i == 0, i == pieces.len() - 1) {
                (true, true) => 3,
                (true, false) => 1,
                (false, true) => 2,
                (false, false) => 0,
            };
            let mut bytes = PacketHeader {
                apid,
                sequence_flags: flags,
                sequence_count: i as u16,
                data_length: (p.len() + 1) as u16,
                ..PacketHeader::default()
            }
            .to_bytes()
            .to_vec();
            bytes.extend_from_slice(p);
            bytes.extend_from_slice(&crc.compute(p).to_be_bytes());
            bytes
        })
        .collect()
}

/// The VCDUs of virtual channel `channel` carrying `packets`, the last zone completed by a fill
/// packet.
fn vcdus(channel: u8, packets: &[Vec<u8>]) -> Vec<u8> {
    let mut stream = Vec::new();
    let mut starts = Vec::new();
    for p in packets {
        starts.push(stream.len());
        stream.extend_from_slice(p);
    }
    let mut room = ZONE_OCTETS - stream.len() % ZONE_OCTETS;
    if room < 7 {
        room += ZONE_OCTETS;
    }
    starts.push(stream.len());
    stream.extend_from_slice(
        &PacketHeader {
            apid: FILL_APID,
            sequence_flags: 3,
            data_length: (room - 7) as u16,
            ..PacketHeader::default()
        }
        .to_bytes(),
    );
    stream.resize(stream.len() + room - 6, 0);
    assert_eq!(stream.len() % ZONE_OCTETS, 0);
    let mut out = Vec::new();
    for (i, zone) in stream.chunks(ZONE_OCTETS).enumerate() {
        let begin = i * ZONE_OCTETS;
        let pointer = starts
            .iter()
            .find(|&&s| s >= begin && s < begin + ZONE_OCTETS)
            .map_or(NO_HEADER, |&s| (s - begin) as u16);
        out.extend_from_slice(
            &FrameHeader {
                version: 1,
                spacecraft_id: 0,
                virtual_channel: channel,
                counter: i as u32,
                replay: false,
                spare: 0,
            }
            .to_bytes(),
        );
        out.extend_from_slice(&pointer.to_be_bytes());
        out.extend_from_slice(zone);
    }
    out
}

#[test]
fn a_channel_unknown_to_the_decoder_is_stored_as_received() {
    let data: Vec<u8> = (0..3000u32).map(|i| (i % 253) as u8).collect();
    let file = lrit_file(200, "UNKNOWN_CHANNEL_TEST.lrit", &data);
    let raw = vcdus(
        UNKNOWN_CHANNEL,
        &packets(&file, u16::from(UNKNOWN_CHANNEL) * 32 + 10, 7, 1000),
    );
    let channels = channels_in(&raw);
    assert_eq!(
        channels.keys().copied().collect::<Vec<_>>(),
        [UNKNOWN_CHANNEL]
    );

    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let mut chain = Chain::new(dir.path(), &threads);
    for v in raw.chunks(VCDU_OCTETS) {
        chain.vcdu(v);
    }
    chain.finish();
    let mut records = Vec::new();
    stored_records(dir.path(), &mut records);
    let inventory = inventory(&records);
    print_table(&channels, &inventory);
    assert_every_channel_stored(&channels, &inventory);

    assert_eq!(records.len(), 1, "{records:?}");
    let r = &records[0];
    let kind = &r["type"];
    assert!(kind.starts_with(UNHANDLED_PREFIX), "{r:?}");
    assert_eq!(r["status"], "complete", "{r:?}");
    assert_eq!(r["source.channel"], UNKNOWN_CHANNEL.to_string());
    // The product is the file as received, byte for byte.
    let mut found = Vec::new();
    find_named(dir.path(), &r["product"], &mut found);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(std::fs::read(&found[0]).unwrap(), file);
}

fn find_named(dir: &Path, name: &str, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            find_named(&path, name, out);
        } else if path.file_name().is_some_and(|n| n == name) {
            out.push(path);
        }
    }
}

#[test]
#[ignore = "external-data: goes19-hrit-vcdu-long"]
fn ext_every_channel_of_the_long_capture_ends_as_a_stored_product() {
    let raw = std::fs::read(external_input("goes19-hrit-vcdu-long", "vcdu-capture.raw")).unwrap();
    let channels = channels_in(&raw);
    let inventory = inventory(&store_all(&raw));
    print_table(&channels, &inventory);
    assert_every_channel_stored(&channels, &inventory);
}

#[test]
#[ignore = "external-data: goes19-hrit-text-admin"]
fn ext_every_channel_of_the_text_capture_ends_as_a_stored_product() {
    // Task 210: 39 minutes watched, 10 minutes of VCDUs kept around the administrative message.
    let raw = std::fs::read(external_input("goes19-hrit-text-admin", "vcdu-capture.raw")).unwrap();
    let channels = channels_in(&raw);
    let inventory = inventory(&store_all(&raw));
    print_table(&channels, &inventory);
    assert_every_channel_stored(&channels, &inventory);
    assert_eq!(
        inventory[&0].keys().collect::<Vec<_>>(),
        ["text-admin", "text-rendition"]
    );
}

// ---- Relayed images (task 243) ----

/// What one stored image looks like once indexed: its record, the satellite the index holds for it
/// and the satellite of the reception that stored it.
struct IndexedImage {
    record: Record,
    indexed: Option<String>,
    reception: Option<String>,
}

/// Every product stored from `vcdus` by a GOES-19 reception, indexed as the application indexes it
/// (the same extraction, the same tables), then queried as the gallery does.
struct IndexedImages {
    rows: Vec<IndexedImage>,
    /// The satellite facet of the gallery: value, count.
    facet: Vec<(String, u64)>,
    /// How many images the filter `satellite=<value>` lists, by value.
    by_filter: BTreeMap<String, usize>,
}

fn record_paths(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            record_paths(&path, out);
        } else if path.extension().is_some_and(|e| e == "record") {
            out.push(path);
        }
    }
}

fn index_stored_images(vcdus: &[u8]) -> IndexedImages {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let options = StoreOptions {
        database: Some(database.clone()),
        ..StoreOptions::new(8)
    };
    let mut chain = Chain::with_options(dir.path(), &threads, options);
    for v in vcdus.chunks(VCDU_OCTETS) {
        chain.vcdu(v);
    }
    chain.finish();

    let root = dir.path().join("products");
    let mut records = Vec::new();
    record_paths(&root, &mut records);
    let mut rows = Vec::new();
    for path in records {
        let text = std::fs::read_to_string(&path).unwrap();
        let product = path.with_extension("");
        let relative = product
            .strip_prefix(&root)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        let Some(reference) = files::find_blocking(&database, Area::Products, &relative).unwrap()
        else {
            continue;
        };
        let parsed = swr_image::extract::Record::parse(&text);
        let mut head = vec![0_u8; swr_image::extract::HEAD_BYTES];
        let read =
            std::io::Read::read(&mut std::fs::File::open(&product).unwrap(), &mut head).unwrap();
        head.truncate(read);
        let entry = swr_image::extract::extract(
            &reference,
            parsed.as_ref(),
            &head,
            std::time::SystemTime::now(),
        );
        index::upsert_blocking(&database, &entry).unwrap();
        if entry.media == index::Media::Image {
            rows.push(IndexedImage {
                record: text
                    .lines()
                    .filter_map(|l| l.split_once('='))
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect(),
                indexed: entry.satellite.clone(),
                reception: reference.satellite.clone(),
            });
        }
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let facets = runtime
        .block_on(index::facets(&database, &IndexQuery::default()))
        .unwrap();
    let facet: Vec<(String, u64)> = facets
        .satellite
        .values
        .iter()
        .map(|v| (v.value.clone(), v.count))
        .collect();
    let mut by_filter = BTreeMap::new();
    for (value, _) in &facet {
        let query = IndexQuery {
            satellite: vec![value.clone()],
            media: Some(index::Media::Image),
            limit: 200,
            ..IndexQuery::default()
        };
        let page = runtime.block_on(index::list(&database, &query)).unwrap();
        by_filter.insert(value.clone(), page.items.len());
    }
    let _ = database.shutdown(Duration::from_secs(5));
    let _ = threads.shutdown(Duration::from_secs(5));
    IndexedImages {
        rows,
        facet,
        by_filter,
    }
}

fn print_images(images: &IndexedImages) {
    println!(
        "| VC | product_id | type | region | channel | status | image time | indexed satellite | reception |"
    );
    println!("|---|---|---|---|---|---|---|---|---|");
    let mut lines: Vec<String> = images
        .rows
        .iter()
        .map(|i| {
            let get = |k: &str| i.record.get(k).map_or("-", String::as_str);
            format!(
                "| {} | {} | {} | {} | {} | {} | {} | {} | {} |",
                get("source.channel"),
                get("noaa.product_id"),
                get("type"),
                get("image.region"),
                get("image.channel"),
                get("status"),
                get("image.time_utc"),
                i.indexed.as_deref().unwrap_or("-"),
                i.reception.as_deref().unwrap_or("-"),
            )
        })
        .collect();
    lines.sort();
    for line in lines {
        println!("{line}");
    }
    println!("satellite facet of the gallery: {:?}", images.facet);
    println!("images each satellite filter lists: {:?}", images.by_filter);
}

/// Task 243, on the real broadcast: the 40-minute capture of a GOES-19 station holds one GOES-18
/// full disk (virtual channel 17, NOAA `product_id` 18). Stored by a GOES-19 reception and indexed,
/// it is listed under GOES-18 (it was listed under GOES-19 before the fix: the index took the
/// satellite of the reception before the satellite of the image), and the images of GOES-19 stay
/// under GOES-19.
#[test]
#[ignore = "external-data: goes19-hrit-vcdu-long"]
fn ext_relayed_images_of_the_long_capture_are_listed_under_their_own_satellite() {
    let raw = std::fs::read(external_input("goes19-hrit-vcdu-long", "vcdu-capture.raw")).unwrap();
    let images = index_stored_images(&raw);
    print_images(&images);
    let relayed: Vec<&IndexedImage> = images
        .rows
        .iter()
        .filter(|i| i.record.get("noaa.product_id").map(String::as_str) == Some("18"))
        .collect();
    assert!(!relayed.is_empty(), "no GOES-18 image in the capture");
    for image in &relayed {
        assert_eq!(image.record["image.satellite"], "GOES-18");
        assert_eq!(
            image.record["source.channel"], "17",
            "GOES-18 images arrive on virtual channel 17"
        );
        assert_eq!(
            image.record["status"], "complete",
            "the capture holds the 16 segments"
        );
        assert_eq!(image.indexed.as_deref(), Some("goes-18"));
        assert_eq!(
            image.reception.as_deref(),
            Some(SATELLITE),
            "the reception is the GOES-19 one"
        );
    }
    assert_eq!(images.by_filter["goes-18"], relayed.len());
    assert!(images.by_filter["goes-19"] > 0);
    assert_eq!(
        images.by_filter.values().sum::<usize>(),
        images.rows.len(),
        "every image is under one satellite: {:?}",
        images.by_filter
    );
}
