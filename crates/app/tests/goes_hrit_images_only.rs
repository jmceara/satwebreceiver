// SPDX-License-Identifier: GPL-3.0-or-later

//! Images-only reception (task 255): VCDUs through the plugin's frame decoding, packet
//! reconstruction and file reconstruction stages, built from the composition root's stage registry
//! with the selection of the configuration, then the product sink and the product store.
//!
//! - In the repository: the known VCDUs (`goes19-hrit-vcdu-nominal`: EMWIN on 20 and 22, DCS on
//!   32). With images only, their channels are never reassembled and nothing reaches the sink,
//!   the store, its writer or its database (a write hook that counts every call stands in for
//!   them). The same VCDUs moved to channels no table lists are judged file by file: every file is
//!   dropped right after its headers, counted by class, and the counts equal the files the run
//!   with every kind delivers.
//! - External (`--ignored`): the 40-minute capture of task 200 (`goes19-hrit-vcdu-long`), with
//!   every kind and with images only: the products of each run, the EMWIN products of the run with
//!   every kind by name and SHA-256 against goesproc (`goes19-hrit-emwin-long`), the images equal
//!   in both runs, the counters of what was not stored, and the processing time of the stages; then
//!   the automatic false colour (task 252) made from the images-only store.
//!
//! ```text
//! cargo test -p satwebreceiver --release --test goes_hrit_images_only -- --include-ignored --nocapture --test-threads 1
//! ```

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    dead_code
)]

mod common;
#[path = "../src/goes_hrit.rs"]
mod goes_hrit;
#[path = "../src/images.rs"]
mod images;
#[path = "../src/products.rs"]
mod products;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use common::reference_sets::{external_input, root};
use sha2::{Digest, Sha256};
use swr_config::{ConfigManager, Settings, Validator};
use swr_core::{
    EventBus, FrameUnit, OsFamily, Platform, PlatformDescription, PlatformInfo, ProfileOverrides,
    Service, ThreadManager, Unit,
};
use swr_decoder::frame::FrameHeader;
use swr_pipeline::{ProductSink, Refused, StageRegistry};
use swr_plugin::{BuildContext, Output, Stage, resolve};
use swr_plugin_goes_hrit::lrit::ProductKind;
use swr_plugin_goes_hrit::product::RECORD_KIND;
use swr_plugin_goes_hrit::protocol::{SYMBOL_RATE, VCDU_OCTETS};
use swr_plugin_goes_hrit::selection::{self, CHANNELS};
use swr_plugin_goes_hrit::{PLUGIN_ID, Reports, Selection};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::{ProductStore, StoreOptions};

use products::{SinkCounters, StoreSink};

const PATIENCE: Duration = Duration::from_mins(15);
const SATELLITE: &str = "goes-19";
/// Fill virtual channel: discarded by design (HRIT-VCDU-03).
const FILL_CHANNEL: u8 = 63;

fn platform() -> Platform {
    Platform::from_description(
        PlatformDescription::from_identification(PlatformInfo::detect(), OsFamily::Linux),
        &ProfileOverrides::new(),
    )
}

/// The plugin's frame, packet and file stages built from the composition root's registry with
/// `selection`, feeding the composition root's product sink.
struct Chain {
    stages: Vec<Box<dyn Stage>>,
    outputs: Vec<Output>,
    sink: Option<StoreSink>,
    store: ProductStore,
    reports: Reports,
    counters: Arc<SinkCounters>,
    delivered: u64,
    /// Time spent in the stages (one thread: the processing time of the plugin).
    processing: Duration,
}

impl Chain {
    fn new(selection: Selection, store: ProductStore) -> Self {
        let reports = Reports::new(Duration::from_secs(1));
        let mut registry = StageRegistry::with_catalog();
        goes_hrit::register_stages_with(&mut registry, &reports, &selection::fixed(selection));
        let keep = (selection != Selection::EVERYTHING).then_some(selection);
        Self::build(&registry, reports, keep, store)
    }

    fn build(
        registry: &StageRegistry,
        reports: Reports,
        keep: Option<Selection>,
        store: ProductStore,
    ) -> Self {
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
        let counters = Arc::new(SinkCounters::default());
        let sink = Some(StoreSink::new(
            store.clone(),
            PLUGIN_ID,
            Some(SATELLITE),
            "reception",
            keep,
            Arc::clone(&counters),
        ));
        Self {
            stages,
            outputs,
            sink,
            store,
            reports,
            counters,
            delivered: 0,
            processing: Duration::ZERO,
        }
    }

    fn run(&mut self, level: usize, unit: &Unit) {
        if level == self.stages.len() {
            self.deliver(unit.clone());
            return;
        }
        let started = Instant::now();
        self.stages[level].process(unit, &mut self.outputs[level]);
        let produced: Vec<Unit> = self.outputs[level].drain().collect();
        self.processing += started.elapsed();
        for u in &produced {
            self.run(level + 1, u);
        }
    }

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

    fn vcdus(&mut self, raw: &[u8]) {
        for v in raw.chunks(VCDU_OCTETS) {
            let mut frame = FrameUnit::with_bound(VCDU_OCTETS).unwrap();
            frame.set(v).unwrap();
            frame.corrected = Some(true);
            self.run(0, &Unit::Frame(frame));
        }
    }

    /// Flushes the stages and waits until the store has written every product the sink took.
    fn finish(mut self) -> Finished {
        for level in 0..self.stages.len() {
            let started = Instant::now();
            self.stages[level].flush(&mut self.outputs[level]);
            let produced: Vec<Unit> = self.outputs[level].drain().collect();
            self.processing += started.elapsed();
            for u in &produced {
                self.run(level + 1, u);
            }
        }
        drop(self.sink.take());
        let skipped = self.counters.skipped.load(Ordering::Relaxed);
        let taken = self.delivered - skipped;
        let deadline = Instant::now() + PATIENCE;
        while self.store.status().written < taken {
            assert!(
                Instant::now() < deadline,
                "store: {:?}",
                self.store.status()
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        Finished {
            delivered: self.delivered,
            sink_skipped: skipped,
            files: self.reports.files.snapshot().unwrap_or_default(),
            vcdus_skipped: self
                .reports
                .packets
                .snapshot()
                .map_or(0, |p| p.vcdus_skipped),
            originals: self.reports.images.snapshot().unwrap_or_default(),
            emwin_not_stored: self
                .reports
                .emwin
                .snapshot()
                .map_or([0; 3], |e| e.not_stored),
            processing: self.processing,
            store: self.store,
        }
    }
}

struct Finished {
    /// Products (records apart) that left the stages.
    delivered: u64,
    /// Products the sink did not store (the last check by product type).
    sink_skipped: u64,
    files: swr_plugin_goes_hrit::file_reconstruction::FileStatus,
    vcdus_skipped: u64,
    originals: swr_plugin_goes_hrit::image::ImageStatus,
    emwin_not_stored: [u64; 3],
    processing: Duration,
    store: ProductStore,
}

/// A store under `dir` whose every write first calls a hook that counts it, failing when `fail`.
fn counted_store(
    dir: &Path,
    threads: &ThreadManager,
    database: Option<Database>,
    fail: bool,
) -> (ProductStore, Arc<AtomicU64>) {
    let calls = Arc::new(AtomicU64::new(0));
    let seen = Arc::clone(&calls);
    let options = StoreOptions {
        before_write: Some(Arc::new(move |_: &Path| {
            seen.fetch_add(1, Ordering::Relaxed);
            if fail {
                Err(std::io::Error::other("the dropped path must not write"))
            } else {
                Ok(())
            }
        })),
        retry_delay: Duration::from_millis(5),
        database,
        ..StoreOptions::new(8)
    };
    (ProductStore::start(dir, options, threads).unwrap(), calls)
}

/// The data virtual channels of a VCDU stream (fill excluded), with their VCDUs.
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

/// `raw` with its VCDUs of channel `from` moved to channel `to` (the low six bits of octet 1).
fn moved(raw: &[u8], moves: &[(u8, u8)]) -> Vec<u8> {
    let mut out = raw.to_vec();
    for v in out.chunks_mut(VCDU_OCTETS) {
        let channel = v[1] & 0x3F;
        if let Some(&(_, to)) = moves.iter().find(|(from, _)| *from == channel) {
            v[1] = (v[1] & 0xC0) | to;
        }
    }
    out
}

fn nominal() -> Vec<u8> {
    std::fs::read(root().join("goes19-hrit-vcdu-nominal/input/vcdu.raw")).unwrap()
}

/// Every stored file under `dir` (records apart: they carry the reception time), by its path
/// relative to `dir`, with its SHA-256.
fn stored(dir: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(base, &path, out);
            } else if path.extension().is_none_or(|e| e != "record") {
                let relative = path
                    .strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                let digest = Sha256::digest(std::fs::read(&path).unwrap());
                out.insert(relative, hex(&digest));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// The product type of a stored path (`products/<satellite>/<Y>/<M>/<D>/<type>/<name>`).
fn type_of(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').collect();
    parts[parts.len() - 2].to_owned()
}

fn by_type(files: &BTreeMap<String, String>) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    for path in files.keys() {
        *out.entry(type_of(path)).or_default() += 1;
    }
    out
}

#[test]
fn with_images_only_the_channels_without_images_never_reach_the_sink_or_the_store() {
    let raw = nominal();
    let channels = channels_in(&raw);
    assert_eq!(channels.keys().copied().collect::<Vec<_>>(), [20, 22, 32]);
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let (store, writes) = counted_store(dir.path(), &threads, Some(database), true);
    let mut chain = Chain::new(Selection::IMAGES_ONLY, store);
    chain.vcdus(&raw);
    let done = chain.finish();

    // Every VCDU of the three channels is counted and none is reassembled: no packet, no file.
    assert_eq!(done.vcdus_skipped, channels.values().sum::<u64>());
    assert_eq!(done.files.assembly.packets, 0, "{:?}", done.files);
    assert_eq!(done.files.not_stored, [0; 5]);
    // Nothing reached the sink, the store, its writer or its database.
    assert_eq!((done.delivered, done.sink_skipped), (0, 0));
    assert_eq!(writes.load(Ordering::Relaxed), 0);
    let status = done.store.status();
    assert_eq!(
        (status.written, status.failed_attempts),
        (0, 0),
        "{status:?}"
    );
    assert!(done.store.shutdown(PATIENCE));
    assert!(stored(&dir.path().join("products")).is_empty());
}

#[test]
fn on_a_channel_no_table_lists_each_file_is_dropped_after_its_headers_and_counted() {
    // The EMWIN and DCS channels moved to channels absent from the table: judged file by file.
    let raw = moved(&nominal(), &[(20, 23), (22, 26), (32, 33)]);
    for (vc, _) in CHANNELS {
        assert!(!channels_in(&raw).contains_key(&vc));
    }
    let threads = ThreadManager::new();

    // Every kind: the files of each class, delivered and stored.
    let everything_dir = tempfile::tempdir().unwrap();
    let (store, _) = counted_store(everything_dir.path(), &threads, None, false);
    let mut chain = Chain::new(Selection::EVERYTHING, store);
    chain.vcdus(&raw);
    let everything = chain.finish();
    assert!(everything.store.shutdown(PATIENCE));
    assert_eq!(everything.files.by_kind[ProductKind::Emwin.index()], 30);
    assert_eq!(everything.files.by_kind[ProductKind::Dcs.index()], 14);
    assert_eq!(everything.delivered, 44);

    // Images only: the same files counted by class, none delivered, nothing written.
    let dir = tempfile::tempdir().unwrap();
    let (store, writes) = counted_store(dir.path(), &threads, None, true);
    let mut chain = Chain::new(Selection::IMAGES_ONLY, store);
    chain.vcdus(&raw);
    let done = chain.finish();
    assert_eq!(done.vcdus_skipped, 0);
    assert_eq!(done.files.not_stored, everything.files.by_kind);
    assert_eq!(done.files.by_kind, [0; 5]);
    assert_eq!(
        done.files.files_reconstructed + done.files.files_recovered,
        0
    );
    assert_eq!((done.delivered, done.sink_skipped), (0, 0));
    assert_eq!(writes.load(Ordering::Relaxed), 0);
    assert!(done.store.shutdown(PATIENCE));

    // A partial choice: EMWIN graphics only. The EMWIN files are decoded (they may hold graphics);
    // their text products are counted, not delivered; the DCS files are dropped by class.
    let partial_dir = tempfile::tempdir().unwrap();
    let (store, _) = counted_store(partial_dir.path(), &threads, None, false);
    let mut chain = Chain::new(
        Selection::of([swr_plugin_goes_hrit::StoredKind::EmwinGraphics]),
        store,
    );
    chain.vcdus(&raw);
    let partial = chain.finish();
    assert!(partial.store.shutdown(PATIENCE));
    assert_eq!(partial.files.by_kind[ProductKind::Emwin.index()], 30);
    assert_eq!(partial.files.not_stored[ProductKind::Dcs.index()], 14);
    assert_eq!(
        partial.emwin_not_stored.iter().sum::<u64>(),
        30,
        "every EMWIN product is text"
    );
    assert_eq!((partial.delivered, partial.sink_skipped), (0, 0));
}

#[test]
fn with_every_kind_the_stored_products_are_those_of_the_plugin_without_a_selection() {
    // The option off stores what the stages stored before task 255: the same files, byte for byte,
    // as the registry the reference tests use (no selection at all).
    let raw = nominal();
    let threads = ThreadManager::new();
    let run = |selected: bool| {
        let dir = tempfile::tempdir().unwrap();
        let store = ProductStore::start(dir.path(), StoreOptions::new(8), &threads).unwrap();
        let reports = Reports::new(Duration::from_secs(1));
        let mut registry = StageRegistry::with_catalog();
        if selected {
            goes_hrit::register_stages_with(
                &mut registry,
                &reports,
                &selection::fixed(Selection::EVERYTHING),
            );
        } else {
            goes_hrit::register_stages(&mut registry, &reports);
        }
        let mut chain = Chain::build(&registry, reports, None, store);
        chain.vcdus(&raw);
        let done = chain.finish();
        assert!(done.store.shutdown(PATIENCE));
        stored(&dir.path().join("products"))
    };
    let selected = run(true);
    assert_eq!(selected.len(), 44);
    assert_eq!(selected, run(false));
}

// ---- Text decoded for the search database (task 386) ----

/// What the text consumers of a chain received.
#[derive(Default)]
struct TextSeen {
    /// DCS messages that passed the platform filter.
    dcs: AtomicU64,
    /// Bulletins offered to the retention (their raw copy is stored).
    filed: AtomicU64,
    /// Bulletins offered to the search database only.
    indexed: AtomicU64,
}

fn watched(chain: &Chain) -> Arc<TextSeen> {
    let seen = Arc::new(TextSeen::default());
    let s = Arc::clone(&seen);
    chain.reports.dcs.set_sink(Arc::new(move |_, _| {
        s.dcs.fetch_add(1, Ordering::Relaxed);
    }));
    let s = Arc::clone(&seen);
    chain.reports.bulletins.set(Arc::new(move |_, _| {
        s.filed.fetch_add(1, Ordering::Relaxed);
    }));
    let s = Arc::clone(&seen);
    chain
        .reports
        .bulletins
        .set_index_only(Arc::new(move |_, _| {
            s.indexed.fetch_add(1, Ordering::Relaxed);
        }));
    seen
}

/// The default configuration: images only, search database on.
fn default_selection() -> Selection {
    goes_hrit::selection_with_text_index(
        goes_hrit::selection_of(swr_config::KeptKinds::IMAGES_ONLY),
        true,
    )
}

#[test]
fn with_the_defaults_the_text_reaches_the_index_sinks_and_the_raw_files_are_still_dropped() {
    let raw = nominal();
    let threads = ThreadManager::new();
    let dir = tempfile::tempdir().unwrap();
    // A write hook that fails and counts: nothing may be written under the products directory.
    let (store, writes) = counted_store(dir.path(), &threads, None, true);
    let mut chain = Chain::new(default_selection(), store);
    let seen = watched(&chain);
    chain.vcdus(&raw);
    let hub = Arc::clone(&chain.reports.dcs);
    let done = chain.finish();

    // The EMWIN and DCS channels are reassembled and their files decoded.
    assert_eq!(done.vcdus_skipped, 0);
    assert_eq!(done.files.by_kind[ProductKind::Emwin.index()], 30);
    assert_eq!(done.files.by_kind[ProductKind::Dcs.index()], 14);
    assert_eq!(done.files.decoded_only[ProductKind::Emwin.index()], 30);
    assert_eq!(done.files.decoded_only[ProductKind::Dcs.index()], 14);
    assert_eq!(done.files.not_stored[ProductKind::Dcs.index()], 14);
    // The bulletins and the DCS messages reached the search database sinks, never the retention.
    assert!(
        seen.indexed.load(Ordering::Relaxed) > 0,
        "no bulletin reached the index"
    );
    assert_eq!(seen.filed.load(Ordering::Relaxed), 0);
    let status = hub.status();
    assert_eq!(status.files, 14);
    assert!(
        status.messages > 0,
        "the repository's DCS files hold messages"
    );
    assert_eq!(seen.dcs.load(Ordering::Relaxed), status.kept);
    assert_eq!(status.kept, status.messages);
    // The raw files are dropped exactly as before: nothing reached the sink, the store or disk.
    assert_eq!((done.delivered, done.sink_skipped), (0, 0));
    assert_eq!(writes.load(Ordering::Relaxed), 0);
    assert!(done.store.shutdown(PATIENCE));
    assert!(stored(&dir.path().join("products")).is_empty());
}

#[test]
fn a_platform_outside_the_filter_is_counted_and_never_reaches_the_index() {
    let raw = nominal();
    let threads = ThreadManager::new();
    let dir = tempfile::tempdir().unwrap();
    let (store, _) = counted_store(dir.path(), &threads, None, true);
    let mut chain = Chain::new(default_selection(), store);
    let seen = watched(&chain);
    chain
        .reports
        .dcs
        .set_settings(Arc::new(|| swr_plugin_goes_hrit::dcs_hub::DcsSettings {
            all_platforms: false,
            filter_file: None,
        }));
    chain.vcdus(&raw);
    let hub = Arc::clone(&chain.reports.dcs);
    let done = chain.finish();
    let status = hub.status();
    assert_eq!(status.files, 14);
    assert_eq!(status.kept, 0);
    assert_eq!(status.skipped_by_filter, status.messages);
    assert_eq!(seen.dcs.load(Ordering::Relaxed), 0);
    assert_eq!((done.delivered, done.sink_skipped), (0, 0));
    assert!(done.store.shutdown(PATIENCE));
}

#[test]
fn with_the_search_database_off_the_text_channels_are_not_reassembled_and_no_handler_runs() {
    let raw = nominal();
    let channels = channels_in(&raw);
    let threads = ThreadManager::new();
    let dir = tempfile::tempdir().unwrap();
    let (store, writes) = counted_store(dir.path(), &threads, None, true);
    let selection = goes_hrit::selection_with_text_index(
        goes_hrit::selection_of(swr_config::KeptKinds::IMAGES_ONLY),
        false,
    );
    assert_eq!(selection, Selection::IMAGES_ONLY);
    let mut chain = Chain::new(selection, store);
    let seen = watched(&chain);
    chain.vcdus(&raw);
    let hub = Arc::clone(&chain.reports.dcs);
    let done = chain.finish();
    assert_eq!(done.vcdus_skipped, channels.values().sum::<u64>());
    assert_eq!(done.files.assembly.packets, 0);
    assert_eq!(done.files.decoded_only, [0; 5]);
    assert_eq!(hub.status().files, 0);
    assert_eq!(done.emwin_not_stored, [0; 3]);
    for n in [&seen.dcs, &seen.filed, &seen.indexed] {
        assert_eq!(n.load(Ordering::Relaxed), 0);
    }
    assert_eq!(writes.load(Ordering::Relaxed), 0);
    assert!(done.store.shutdown(PATIENCE));
}

#[test]
fn with_every_kind_stored_the_text_is_delivered_as_before_and_the_index_only_path_stays_idle() {
    let raw = nominal();
    let threads = ThreadManager::new();
    let run = |selection: Selection| {
        let dir = tempfile::tempdir().unwrap();
        let (store, _) = counted_store(dir.path(), &threads, None, false);
        let mut chain = Chain::new(selection, store);
        let seen = watched(&chain);
        chain.vcdus(&raw);
        let done = chain.finish();
        assert!(done.store.shutdown(PATIENCE));
        (
            stored(&dir.path().join("products")),
            seen,
            done.files.decoded_only,
        )
    };
    let (plain, plain_seen, _) = run(Selection::EVERYTHING);
    let (decoding, decoding_seen, decoded_only) = run(goes_hrit::selection_with_text_index(
        Selection::EVERYTHING,
        true,
    ));
    assert_eq!(plain.len(), 44);
    assert_eq!(plain, decoding, "what is stored does not change");
    assert_eq!(decoded_only, [0; 5]);
    for seen in [&plain_seen, &decoding_seen] {
        assert!(seen.filed.load(Ordering::Relaxed) > 0);
        assert_eq!(seen.indexed.load(Ordering::Relaxed), 0);
    }
    assert_eq!(
        plain_seen.filed.load(Ordering::Relaxed),
        decoding_seen.filed.load(Ordering::Relaxed)
    );
}

// ---- The 40-minute capture (external) ----

/// The name and SHA-256 of each EMWIN product goesproc wrote from the capture.
fn goesproc_emwin() -> BTreeMap<String, String> {
    let text = std::fs::read_to_string(
        root().join("goes19-hrit-emwin-long/expected/emwin-products.sha256"),
    )
    .unwrap();
    text.lines()
        .filter_map(|l| l.split_once("  "))
        .map(|(sha, name)| (name.trim_start_matches('*').to_owned(), sha.to_owned()))
        .collect()
}

fn named(files: &BTreeMap<String, String>, prefix: &str) -> BTreeMap<String, String> {
    files
        .iter()
        .filter(|(path, _)| type_of(path).starts_with(prefix))
        .map(|(path, sha)| (path.rsplit('/').next().unwrap().to_owned(), sha.clone()))
        .collect()
}

#[test]
#[ignore = "external-data: goes19-hrit-vcdu-long"]
fn ext_the_long_capture_with_images_only_stores_the_images_and_counts_the_rest() {
    let raw = std::fs::read(external_input("goes19-hrit-vcdu-long", "vcdu-capture.raw")).unwrap();
    let channels = channels_in(&raw);
    let threads = ThreadManager::new();

    let off_dir = tempfile::tempdir().unwrap();
    let off_store = ProductStore::start(off_dir.path(), StoreOptions::new(8), &threads).unwrap();
    let mut chain = Chain::new(Selection::EVERYTHING, off_store);
    chain.vcdus(&raw);
    let off = chain.finish();
    assert!(off.store.shutdown(PATIENCE));
    let off_files = stored(&off_dir.path().join("products"));

    let on_dir = tempfile::tempdir().unwrap();
    let on_store = ProductStore::start(on_dir.path(), StoreOptions::new(8), &threads).unwrap();
    let mut chain = Chain::new(Selection::IMAGES_ONLY, on_store);
    chain.vcdus(&raw);
    let on = chain.finish();
    assert!(on.store.shutdown(PATIENCE));
    let on_files = stored(&on_dir.path().join("products"));

    println!("| Run | Products stored | By type | Stage time |");
    println!("|---|---|---|---|");
    for (name, files, done) in [
        ("every kind", &off_files, &off),
        ("images only", &on_files, &on),
    ] {
        println!(
            "| {name} | {} | {:?} | {:.2} s |",
            files.len(),
            by_type(files),
            done.processing.as_secs_f64()
        );
    }
    println!(
        "images only: VCDUs not reassembled {}, files not stored by class {:?}, originals not stored {}, sink skipped {}",
        on.vcdus_skipped, on.files.not_stored, on.originals.originals_not_stored, on.sink_skipped
    );
    let mut digest = Sha256::new();
    for (path, sha) in &off_files {
        digest.update(format!("{sha}  {path}\n"));
    }
    println!(
        "every kind: SHA-256 of the list of stored files {}",
        hex(&digest.finalize())
    );

    // With every kind: the 912 EMWIN products of goesproc, by name and byte for byte.
    let emwin = named(&off_files, "emwin-");
    assert_eq!(emwin.len(), 912);
    assert_eq!(emwin, goesproc_emwin());

    // With images only: no folder of another kind, and the images are those of the run with
    // every kind, byte for byte.
    let kinds: BTreeSet<String> = on_files.keys().map(|p| type_of(p)).collect();
    assert!(kinds.iter().all(|k| k.starts_with("image-")), "{kinds:?}");
    assert_eq!(named(&on_files, "image-"), named(&off_files, "image-"));
    assert!(!named(&on_files, "image-abi").is_empty());

    // What was not stored is counted, and equals what the run with every kind made of it: every
    // VCDU of the skipped channels, every original image file; no file of a class was left to drop
    // (the capture has no non-image file on another channel), and the sink had nothing to check.
    let skipped: u64 = channels
        .iter()
        .filter(|(vc, _)| Selection::IMAGES_ONLY.skips_channel(**vc))
        .map(|(_, n)| n)
        .sum();
    assert_eq!(on.vcdus_skipped, skipped);
    assert_eq!(
        on.originals.originals_not_stored,
        off.originals.originals_forwarded
    );
    assert_eq!(on.files.not_stored, [0; 5]);
    assert_eq!(on.sink_skipped, 0);
    let non_image: u64 = by_type(&off_files)
        .iter()
        .filter(|(k, _)| !k.starts_with("image-"))
        .map(|(_, n)| n)
        .sum();
    assert_eq!(
        off_files.len() as u64 - non_image,
        on_files.len() as u64,
        "the images-only store holds exactly the images"
    );
    println!(
        "saving: {} products not stored, stage time {:.2} s instead of {:.2} s",
        non_image,
        on.processing.as_secs_f64(),
        off.processing.as_secs_f64()
    );
}

/// Task 249 (the acceptance test): with the master switch on and the default rules, the capture yields,
/// next to each original, the outputs of every default rule whose sources it carries (the enhanced
/// infrared images, the false colour of each scan with channels 2 and 13, the Level 2+ products in
/// colour), with the borders; the originals are byte for byte as they were stored.
#[test]
#[ignore = "external-data: goes19-hrit-vcdu-long"]
#[allow(clippy::too_many_lines, reason = "one acceptance run with its report")]
fn ext_the_default_rules_make_their_products_from_the_capture() {
    let raw = std::fs::read(external_input("goes19-hrit-vcdu-long", "vcdu-capture.raw")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let mut settings = Settings::default();
    assert!(
        settings.storage.keep_only_images,
        "the default stores images only"
    );
    assert!(!settings.images.enhanced_products, "off by default");
    settings.images.enhanced_products = true;
    let configuration = Arc::new(ConfigManager::with_validator(
        settings,
        EventBus::new(),
        Validator::default(),
    ));
    let store = ProductStore::start(
        dir.path(),
        StoreOptions {
            database: Some(database.clone()),
            ..StoreOptions::new(8)
        },
        &threads,
    )
    .unwrap();
    let mut service = images::start(
        &database,
        &store,
        PathBuf::from(dir.path()),
        &configuration,
        &EventBus::new(),
        None,
        &threads,
    )
    .unwrap();
    let runner = service.products().unwrap();
    let index = service.index();
    let selection = goes_hrit::selection_source(Arc::clone(&configuration))();
    assert_eq!(selection, Selection::IMAGES_ONLY);
    let started = Instant::now();
    let mut chain = Chain::new(selection, store);
    chain.vcdus(&raw);
    let done = chain.finish();
    // The runner is done when nothing changed for a while and no scan waits.
    let deadline = Instant::now() + PATIENCE;
    let mut last = (u64::MAX, Instant::now());
    loop {
        let status = runner.status();
        let progress = status.done + status.skipped + status.failed + status.given_up;
        if progress != last.0 {
            last = (progress, Instant::now());
        } else if status.waiting == 0 && last.1.elapsed() > Duration::from_secs(20) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the runner did not settle: {status:?}"
        );
        std::thread::sleep(Duration::from_millis(500));
    }
    let elapsed = started.elapsed();
    let status = runner.status();
    let per_rule = runner.rule_status();

    // What the capture carries, and what each default rule should have made from it.
    let far = std::time::UNIX_EPOCH + Duration::from_secs(4_000_000_000);
    let originals = index
        .originals_in_range(std::time::UNIX_EPOCH, far, None, 200)
        .unwrap();
    let rules: Vec<swr_image::rules::Rule> = images::product_settings(&configuration).rules;
    let mut expected: BTreeMap<String, u64> = BTreeMap::new();
    let mut scans: BTreeMap<(String, String, String), Vec<String>> = BTreeMap::new();
    for product in &originals {
        let entry = &product.entry;
        let code = index.product_code(product);
        println!(
            "original: {:?} {:?} {:?} {:?} {:?} {}x{}",
            entry.satellite,
            entry.region,
            entry.channel,
            code,
            entry.status.name(),
            entry.width.unwrap_or(0),
            entry.height.unwrap_or(0)
        );
        if entry.status != swr_storage::index::ReceptionStatus::Complete {
            continue;
        }
        let attributes = swr_image::rules::Attributes {
            satellite: entry.satellite.as_deref(),
            region: entry.region.as_deref(),
            channel: entry.channel.as_deref(),
            product: code.as_deref(),
        };
        for rule in &rules {
            if matches!(rule.recipe, swr_image::rules::RecipeSpec::Chain(_))
                && rule.selects(&attributes, &[])
            {
                *expected.entry(rule.id.clone()).or_default() += 1;
            }
        }
        // A scan is identified to the minute (the channels of one scan are within seconds).
        let stamp = swr_storage::layout::utc_timestamp(entry.product_time);
        scans
            .entry((
                entry.satellite.clone().unwrap_or_default(),
                entry.region.clone().unwrap_or_default(),
                stamp.get(..16).unwrap_or_default().to_owned(),
            ))
            .or_default()
            .push(entry.channel.clone().unwrap_or_default());
    }
    let fc_scans = scans
        .values()
        .filter(|channels| channels.iter().any(|c| c == "2") && channels.iter().any(|c| c == "13"))
        .count() as u64;
    if fc_scans > 0 {
        expected.insert("fc".to_owned(), fc_scans);
    }
    println!(
        "{} originals; {} products stored; runner {status:?}; {:.1} s",
        originals.len(),
        done.store.status().written,
        elapsed.as_secs_f64()
    );
    for (id, rule) in &per_rule {
        println!(
            "rule {id}: done {} skipped {} failed {} given up {} last error {:?}",
            rule.done, rule.skipped, rule.failed, rule.given_up, rule.last_error
        );
    }
    println!("expected outputs: {expected:?}");
    assert!(
        !expected.is_empty(),
        "the capture carries products the default rules select"
    );
    for (id, count) in &expected {
        let made = per_rule.get(id).map_or(0, |r| r.done);
        assert!(
            made >= *count,
            "rule {id}: {made} made, {count} expected ({per_rule:?})"
        );
    }
    assert_eq!(status.failed, 0, "{per_rule:?}");
    // Every output is listed with its rule and its borders were drawn.
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let query = swr_storage::index::IndexQuery {
        product_type: vec!["enhanced".to_owned()],
        limit: 200,
        ..swr_storage::index::IndexQuery::default()
    };
    let listed = rt
        .block_on(swr_storage::index::list(&database, &query))
        .unwrap();
    assert_eq!(listed.total, status.done);
    for item in &listed.items {
        assert!(item.entry.rule.is_some());
        let fields = rt
            .block_on(swr_storage::metadata::list(&database, &item.entry.id))
            .unwrap();
        let drawn = fields.iter().any(|f| {
            (f.name == "enhance.post" || f.name.starts_with("enhance.step."))
                && f.value.contains("overlay")
        });
        assert!(drawn, "{:?}: no overlay", item.entry.rule);
    }
    // The originals were not touched: their files still have the checksums of their references.
    for product in &originals {
        let bytes = std::fs::read(dir.path().join("products").join(&product.path))
            .or_else(|_| std::fs::read(dir.path().join(&product.path)));
        if let Ok(bytes) = bytes {
            assert_eq!(swr_storage::files::checksum_of(&bytes), product.checksum);
        }
    }
    // The cost of each default rule on the real full disk of the capture (5424 x 5424): the time of one
    // run (decoding, the chain or the composition, the borders, the encoding; the version is found
    // again, so nothing more is written), and the peak working set of the process at the end.
    let full_disk = |channel: &str| {
        originals.iter().find(|p| {
            p.entry.region.as_deref() == Some("FD")
                && p.entry.satellite.as_deref() == Some("goes-19")
                && p.entry.channel.as_deref() == Some(channel)
                && p.entry.status == swr_storage::index::ReceptionStatus::Complete
        })
    };
    for rule in &rules {
        let Ok(prepared) = rule.prepare() else {
            continue;
        };
        let started = Instant::now();
        let outcome = match &prepared.work {
            swr_image::rules::Work::Chain(chain) => {
                let Some(channel) = rule.channels.first() else {
                    continue;
                };
                let Some(product) = full_disk(channel) else {
                    continue;
                };
                index
                    .enhance_save_as(product, chain, None)
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}"))
            }
            swr_image::rules::Work::Composition(recipe) => {
                let Some(anchor) = full_disk("13") else {
                    continue;
                };
                let resolved = index.resolve_recipe(recipe, anchor).unwrap();
                let found: Vec<_> = resolved
                    .into_iter()
                    .filter_map(|r| match r.resolution {
                        swr_image::enhance::compose::Resolution::Found { product, .. } => {
                            Some(product)
                        }
                        _ => None,
                    })
                    .collect();
                let Ok([red, green, blue]) = <[_; 3]>::try_from(found) else {
                    continue;
                };
                let sources = swr_image::enhance::compose::Sources { red, green, blue };
                index
                    .compose_save_with(&sources, recipe, &prepared.output)
                    .map(|_| ())
                    .map_err(|e| format!("{e:?}"))
            }
            swr_image::rules::Work::Composite(_) => continue,
        };
        println!(
            "MEASURE rule {} on the full disk: {:.2} s ({outcome:?})",
            rule.id,
            started.elapsed().as_secs_f64()
        );
    }
    #[cfg(windows)]
    {
        let pid = std::process::id();
        if let Ok(out) = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!("(Get-Process -Id {pid}).PeakWorkingSet64"),
            ])
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Ok(bytes) = text.trim().parse::<u64>() {
                println!(
                    "MEASURE peak working set of the test process: {} MiB",
                    bytes >> 20
                );
            }
        }
    }
    service.stop();
    assert!(done.store.shutdown(PATIENCE));
}
