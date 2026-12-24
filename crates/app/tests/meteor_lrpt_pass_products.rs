// SPDX-License-Identifier: GPL-3.0-or-later

//! The products of a Meteor LRPT pass stored and indexed (task 302,
//! `docs/modules/swr-plugin-meteor-lrpt.md#pass-products`), with the wiring of the composition
//! root: the images stage built from its stage registry, the product sink of the instances, the
//! product store with the database and the image index of the gallery.
//!
//! - In the repository: a **synthetic** pass (the packet layer of the plugin's tests) with a
//!   segment lost inside the pass and a channel joined late gives three channel images and the
//!   packets part, stored and indexed: the gallery lists the images (`lrpt-image`, media `image`,
//!   1568 pixels wide, the channel of the record), the reception lists all its products, and the
//!   coverage of each image is the one its record gives (a partial line block is an area, never
//!   received lines).
//! - External (`--ignored`): the reference recording (Meteor-M N2, QPSK 72k, third-party) played
//!   from the IQ file source through the instance manager: the channel images of the pass end in
//!   the gallery with the gaps measured by task 290.
//!
//! ```text
//! cargo test -p satwebreceiver --test meteor_lrpt_pass_products -- --include-ignored --nocapture
//! ```

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    dead_code
)]

mod common;
#[path = "../src/chain.rs"]
mod chain;
#[path = "../src/constellation.rs"]
mod constellation;
#[path = "../src/goes_hrit.rs"]
mod goes_hrit;
#[path = "../src/instances.rs"]
mod instances;
#[path = "../src/meteor_link.rs"]
mod meteor_link;
#[path = "../src/meteor_lrpt.rs"]
mod meteor_lrpt;
#[path = "../src/plugins.rs"]
mod plugins;
#[path = "../src/products.rs"]
mod products;
#[path = "../src/reception_history.rs"]
mod reception_history;
#[path = "../src/tuning.rs"]
mod tuning;

/// The synthetic packet layer of the plugin's own tests (never real data).
// Declared at the root of this test so that the `#[path]` of each file resolves from `tests/` on
// every platform: inside an inline module the base is a `tests/lrpt/` directory that does not exist.
#[rustfmt::skip]
#[path = "../../swr-plugin-meteor-lrpt/tests/common/msumr_vectors.rs"]
mod msumr_vectors;
#[path = "../../swr-plugin-meteor-lrpt/tests/common/pass.rs"]
mod pass;
mod lrpt {
    pub(super) use super::pass;
}

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use swr_config::{
    ConfigManager, PipelineInstance, PipelineParameter, PipelineSource, Settings, Validator,
};
use swr_core::{
    EventBus, OsFamily, PacketUnit, Parameter, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager, Unit,
};
use swr_device::{ConnectionError, ConnectionManager, ConnectionSettings, DeviceId, DeviceManager};
use swr_device::{ConsumerClass, DiscoverySettings, DriverSource, SubscriberSpec};
use swr_image::{Coverage, ImageIndex, RegionKind, WorkerOptions};
use swr_pipeline::{Pipelines, ProductSink, Refused, StageRegistry};
use swr_plugin::{BuildContext, KnownCounters, Output, Stage, WellKnown, resolve};
use swr_plugin_meteor_lrpt::packets::{PacketConfig, PacketDecoder};
use swr_plugin_meteor_lrpt::pass_image::IMAGE_PRODUCT;
use swr_plugin_meteor_lrpt::protocol::MODE_QPSK_72K;
use swr_plugin_meteor_lrpt::stages::{IMAGES_KIND, MODE_PARAMETER, PACKETS_PRODUCT};
use swr_plugin_meteor_lrpt::{PIPELINE_ID, PLUGIN_ID, Reports};
use swr_satellite::{Catalog, SatelliteManager};
use swr_sdr_hal::contract::{
    AgcSetting, DeviceSetting, DeviceSettings, GainMode, SettingValue, ValueSet,
};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::index::{self, IndexQuery, IndexedProduct, Media, ReceptionStatus};
use swr_storage::{Area, ProductStore, StoreOptions};

use products::{SinkCounters, StoreSink};

const PATIENCE: Duration = Duration::from_secs(600);
/// A built-in profile of the plugin: the reception's satellite of the synthetic pass.
const SATELLITE: &str = "meteor-m2-3";

fn platform() -> Platform {
    Platform::from_description(
        PlatformDescription::from_identification(PlatformInfo::detect(), OsFamily::Linux),
        &ProfileOverrides::new(),
    )
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// The product store with the database and the image index of the gallery, as the composition
/// root starts them.
struct Gallery {
    _dir: tempfile::TempDir,
    data: PathBuf,
    threads: ThreadManager,
    database: Database,
    store: ProductStore,
    index: ImageIndex,
}

impl Gallery {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().to_path_buf();
        let threads = ThreadManager::new();
        let database = Database::open_config(
            &swr_config::Database::default(),
            &data,
            DatabaseOptions::default(),
            &threads,
            EventBus::new(),
        );
        assert_eq!(database.state(), StandardState::Running);
        let root = data.join("products");
        let store = ProductStore::start_at(
            root.clone(),
            StoreOptions {
                database: Some(database.clone()),
                ..StoreOptions::new(64)
            },
            &threads,
        )
        .unwrap();
        let cache = data.join("cache");
        let index = ImageIndex::start(
            database.clone(),
            Arc::new(move |area| {
                if area == Area::Cache {
                    cache.clone()
                } else {
                    root.clone()
                }
            }),
            &store.stored_events(),
            &EventBus::new(),
            64,
            WorkerOptions::fixed(16),
            &threads,
        )
        .unwrap();
        Self {
            _dir: dir,
            data,
            threads,
            database,
            store,
            index,
        }
    }

    fn list(&self, query: &IndexQuery) -> Vec<IndexedProduct> {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(index::list(&self.database, query))
            .unwrap()
            .items
    }

    /// Waits until `count` products are indexed, with their record fields.
    fn indexed(&self, count: usize) -> Vec<IndexedProduct> {
        let all = IndexQuery {
            limit: 200,
            ..IndexQuery::default()
        };
        let mut found = Vec::new();
        wait("the products are indexed", || {
            found = self.list(&all);
            found.len() == count
                && found.iter().all(|p| {
                    !swr_storage::metadata::list_blocking(&self.database, &p.entry.id)
                        .unwrap()
                        .is_empty()
                })
        });
        found
    }

    fn coverage(&self, product: &IndexedProduct) -> Coverage {
        let fields =
            swr_storage::metadata::list_blocking(&self.database, &product.entry.id).unwrap();
        Coverage::of(&product.entry, &fields)
    }

    fn stop(self) {
        assert!(self.index.shutdown());
        let _ = self.store.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

/// Delivers `unit` as the engine does: a refusal is offered again.
fn deliver(sink: &mut dyn ProductSink, mut unit: Unit) {
    let deadline = Instant::now() + PATIENCE;
    loop {
        match sink.deliver(unit) {
            Ok(()) => return,
            Err(Refused { unit: back }) => {
                assert!(Instant::now() < deadline, "the sink kept refusing");
                std::thread::sleep(Duration::from_millis(2));
                unit = back;
            }
        }
    }
}

/// The images stage from the registry of the composition root.
fn images_stage(reports: &Reports) -> Box<dyn Stage> {
    let mut registry = StageRegistry::with_catalog();
    meteor_lrpt::register_stages(&mut registry, reports);
    let factory = registry.factory(IMAGES_KIND).unwrap();
    let parameters = resolve(factory.parameters(), &BTreeMap::new()).unwrap();
    factory
        .build(
            &parameters,
            &BuildContext {
                profile: platform().profile(),
                input_rate: 0.0,
            },
        )
        .unwrap()
}

/// The source packets of a synthetic pass, as the packets stage delivers them.
fn packet_units(pass: &lrpt::pass::Pass) -> Vec<Unit> {
    let mut decoder = PacketDecoder::new(&PacketConfig::default()).unwrap();
    let mut units = Vec::new();
    for frame in &pass.frames {
        decoder.push_frame(frame, true, &mut |p| {
            let mut unit = PacketUnit::with_bound(4096).unwrap();
            unit.extend(p.bytes).unwrap();
            unit.channel = u32::from(p.virtual_channel);
            unit.application = u32::from(p.apid);
            units.push(Unit::Packet(unit));
        });
    }
    units
}

#[test]
fn a_synthetic_pass_ends_as_indexed_channel_images_in_the_gallery_and_the_reception() {
    // Four line blocks of channels 1, 2 and 4. Channel 2 loses segments 3 and 4 of block 2
    // (inside the pass); channel 4 is joined late (block 0 and segments 0–4 of block 1).
    let pass = lrpt::pass::build(&[0, 1, 2, 3], &[64, 65, 67], 0, 1000);
    let mut inputs = packet_units(&pass);
    let mut seen: BTreeMap<u32, usize> = BTreeMap::new();
    inputs.retain(|u| {
        let Unit::Packet(p) = u else { return true };
        let k = seen.entry(p.application).or_insert(0);
        let (block, segment) = (*k / 14, *k % 14);
        *k += 1;
        match p.application {
            65 => !(block == 2 && (3..=4).contains(&segment)),
            67 => !(block == 0 || (block == 1 && segment < 5)),
            _ => true,
        }
    });

    let reports = meteor_lrpt::reports(platform().profile());
    let mut stage = images_stage(&reports);
    let mut output = Output::with_capacity(stage.info().max_outputs_per_input);
    let mut products = Vec::new();
    for unit in &inputs {
        stage.process(unit, &mut output);
        products.extend(output.drain());
    }
    for _ in 0..16 {
        let outcome = stage.flush(&mut output);
        products.extend(output.drain());
        if outcome != swr_plugin::Outcome::OutputFull {
            break;
        }
    }
    // The packets part and three images, each with its record.
    assert_eq!(products.len(), 8);
    let mut known = KnownCounters::default();
    stage.known_counters(&mut known);
    assert_eq!(known.get(WellKnown::ImagesReceived), Some(3));

    let gallery = Gallery::new();
    let mut sink = StoreSink::new(
        gallery.store.clone(),
        PLUGIN_ID,
        Some(SATELLITE),
        "lrpt-pass",
        None,
        Arc::new(SinkCounters::default()),
    );
    for unit in products {
        deliver(&mut sink, unit);
    }
    drop(sink);
    let all = gallery.indexed(4);

    // The gallery: the images of the pass.
    let images = gallery.list(&IndexQuery {
        media: Some(Media::Image),
        limit: 200,
        ..IndexQuery::default()
    });
    let mut by_channel: BTreeMap<String, &IndexedProduct> = BTreeMap::new();
    for image in &images {
        assert_eq!(image.entry.product_type, IMAGE_PRODUCT);
        assert_eq!(image.entry.format.as_deref(), Some("png"));
        assert_eq!(image.entry.satellite.as_deref(), Some(SATELLITE));
        assert_eq!(
            (image.entry.width, image.entry.height),
            (Some(1568), Some(32))
        );
        assert_eq!(image.entry.bit_depth, Some(8));
        // No observation time is claimed: the onboard time scale is not verified.
        assert!(image.entry.time_from_reception);
        by_channel.insert(image.entry.channel.clone().unwrap(), image);
    }
    assert_eq!(
        by_channel.keys().map(String::as_str).collect::<Vec<_>>(),
        ["1", "2", "4"]
    );
    assert_eq!(by_channel["1"].entry.status, ReceptionStatus::Complete);
    assert!(!gallery.coverage(by_channel["1"]).has_gaps());

    // Inside the pass: incomplete, and the partial line block is an area, not received lines.
    let two = by_channel["2"];
    assert_eq!(two.entry.status, ReceptionStatus::Incomplete);
    let coverage = gallery.coverage(two);
    assert!(coverage.known && coverage.regions_complete);
    assert_eq!(
        (coverage.segments_expected, coverage.segments_received),
        (Some(56), Some(54))
    );
    assert_eq!(coverage.regions.len(), 1);
    let area = coverage.regions[0];
    assert_eq!(
        (area.x, area.y, area.width, area.height, area.kind),
        (336, 16, 224, 8, RegionKind::Missing)
    );
    assert!(coverage.missing_rows().is_empty());

    // At the edges: complete, the missing block and the partial one marked.
    let four = by_channel["4"];
    assert_eq!(four.entry.status, ReceptionStatus::Complete);
    let coverage = gallery.coverage(four);
    assert!(coverage.known);
    assert_eq!(coverage.missing_rows(), [(0, 7)]);
    let regions: Vec<(u32, u32, u32, u32)> = coverage
        .regions
        .iter()
        .map(|r| (r.x, r.y, r.width, r.height))
        .collect();
    assert_eq!(regions, [(0, 0, 1568, 8), (0, 8, 560, 8)]);

    // The reception lists every product of the pass, the packets as a non-image product.
    let reception = gallery.list(&IndexQuery {
        reception: Some("lrpt-pass".to_owned()),
        limit: 200,
        ..IndexQuery::default()
    });
    assert_eq!(reception.len(), all.len());
    let packets: Vec<&IndexedProduct> = reception
        .iter()
        .filter(|p| p.entry.product_type == PACKETS_PRODUCT)
        .collect();
    assert_eq!(packets.len(), 1);
    assert_eq!(packets[0].entry.media, Media::Other);
    gallery.stop();
}

// ---------------------------------------------------------------------------------------------
// The reference recording through the IQ file source (external)

const SET: &str = "meteor-m2-lrpt-iq-72k-third-party";

fn reference_file() -> PathBuf {
    let root = std::env::var_os("SWR_REFERENCE_DATA").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/meteor-lrpt"),
        PathBuf::from,
    );
    root.join(SET).join("external/meteor_m2_72k.wav")
}

/// Writes the `data` chunk of the 16-bit I/Q WAV file as a `SigMF` recording (`ci16_le`) in
/// `dir`, the format the IQ file source plays; returns its name and sample count.
fn as_sigmf(wav: &Path, dir: &Path) -> (String, u64) {
    let bytes = std::fs::read(wav).unwrap();
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WAVE");
    let mut at = 12;
    let mut rate = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &bytes[at + 8..(at + 8 + len).min(bytes.len())];
        if id == b"fmt " {
            assert_eq!(
                (
                    u16::from_le_bytes([body[2], body[3]]),
                    u16::from_le_bytes([body[14], body[15]])
                ),
                (2, 16)
            );
            rate = Some(u32::from_le_bytes(body[4..8].try_into().unwrap()));
        } else if id == b"data" {
            let name = "meteor-m2-reference";
            std::fs::write(dir.join(format!("{name}.sigmf-data")), body).unwrap();
            let meta = format!(
                "{{\"global\":{{\"core:datatype\":\"ci16_le\",\"core:sample_rate\":{},\
                 \"core:version\":\"1.0.0\"}},\"captures\":[{{\"core:sample_start\":0,\
                 \"core:frequency\":137100000}}],\"annotations\":[]}}",
                rate.unwrap()
            );
            std::fs::write(dir.join(format!("{name}.sigmf-meta")), meta).unwrap();
            return (name.to_owned(), body.len() as u64 / 4);
        }
        at += 8 + len + (len & 1);
    }
    panic!("no data chunk");
}

#[test]
#[ignore = "external reference recording (task 288); run with --ignored"]
fn ext_the_reference_pass_from_the_iq_file_source_ends_as_indexed_channel_images() {
    let wav = reference_file();
    assert!(
        wav.is_file(),
        "Not executed: {} is absent; obtain it as tests/data/meteor-lrpt/README.md says",
        wav.display()
    );
    let _serial = common::reference_sets::serial();
    let recordings = tempfile::tempdir().unwrap();
    let (name, samples) = as_sigmf(&wav, recordings.path());
    swr_sdr_hal::file::configure(swr_sdr_hal::file::FileSources {
        directories: vec![recordings.path().to_path_buf()],
        raw: Vec::new(),
        metadata: Some(Arc::new(|bytes: &[u8]| {
            swr_dsp::recording::read_metadata(bytes).map(|m| swr_sdr_hal::file::SigmfSummary {
                datatype: m.datatype,
                sample_rate: m.sample_rate,
                frequency_hz: m.frequency_hz,
                losses: m.losses,
            })
        })),
    });
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings::default(),
        EventBus::new(),
    );
    devices.scan_now();
    let source = format!("file:sn:{name}");
    let id = DeviceId::parse(&source).unwrap();
    let platform = platform();
    let connections = ConnectionManager::new(
        devices,
        ConnectionSettings::default().with_profile(platform.profile()),
        None,
    );
    connections.connect(&id).unwrap();
    let capabilities = connections.capabilities(&id).unwrap();
    let (ValueSet::List(frequencies), ValueSet::List(rates)) =
        (&capabilities.frequencies, &capabilities.sample_rates)
    else {
        panic!("a recording has one frequency and one rate");
    };
    connections
        .configure(
            &id,
            &DeviceSettings {
                frequency: frequencies[0],
                sample_rate: rates[0],
                bandwidth: None,
                gain: GainMode::Stages(Vec::new()),
                agc: AgcSetting::Off,
                bias_tee: false,
                format: capabilities.formats[0].format,
                device_settings: vec![DeviceSetting {
                    key: swr_sdr_hal::file::PACING_KEY.to_owned(),
                    value: SettingValue::Choice("fast".to_owned()),
                }],
            },
        )
        .unwrap();

    // The recording is Meteor-M N2, which has no built-in profile: the instance names no
    // satellite and sets the mode of the recording itself.
    let mode = BTreeMap::from([(
        MODE_PARAMETER.to_owned(),
        PipelineParameter::Text(MODE_QPSK_72K.to_owned()),
    )]);
    let instance = PipelineInstance {
        plugin: PLUGIN_ID.to_owned(),
        pipeline: PIPELINE_ID.to_owned(),
        source: PipelineSource::File(name.clone()),
        satellite: None,
        parameters: BTreeMap::from([
            ("demod".to_owned(), mode.clone()),
            ("link".to_owned(), mode),
        ]),
        autostart: false,
        pass_gate: None,
    };
    let mut settings = Settings::default();
    settings
        .pipelines
        .instances
        .insert("lrpt".to_owned(), instance);
    let configuration = Arc::new(ConfigManager::with_validator(
        settings,
        EventBus::new(),
        Validator::default(),
    ));
    let threads = ThreadManager::new();
    let capacity = platform.profile().count(Parameter::ProcessingQueueCapacity);
    let feed = connections.clone();
    let pipelines = Pipelines::new(
        threads.clone(),
        Arc::new(move |device: &str| {
            let feed = feed.clone();
            let device = device.to_owned();
            Box::new(move || {
                let id = DeviceId::parse(&device).unwrap();
                let receiver = feed
                    .subscribe(
                        &id,
                        &SubscriberSpec::new("pipeline", ConsumerClass::Processing, capacity),
                    )
                    .map_err(|e| Box::new(swr_core::Error::from(e)))?;
                match feed.start_stream(&id) {
                    Ok(()) | Err(ConnectionError::StreamBusy) => {}
                    Err(e) => return Err(Box::new(swr_core::Error::from(e))),
                }
                Ok(receiver)
            })
        }),
    );
    let plugins = plugins::registry(&pipelines);
    let reports = meteor_lrpt::reports(platform.profile());
    let mut registry = StageRegistry::with_catalog();
    meteor_lrpt::register_stages(&mut registry, &reports);
    let gallery = Gallery::new();
    let manager = instances::manager(
        Arc::clone(&plugins),
        platform.profile(),
        pipelines.clone(),
        &connections,
        &configuration,
        instances::Reception {
            stages: registry,
            sinks: Some(products::sink_factory(
                gallery.store.clone(),
                gallery.data.clone(),
                Arc::clone(&configuration),
                Arc::new(SinkCounters::default()),
                // The products of the pass carry its reception, as in the application (the
                // composite of task 304 finds the channels of the pass by it).
                Some(Arc::new(products::ReceptionLinks::new())),
            )),
            prepare: Some(tuning::source_preparer(
                connections.clone(),
                Arc::new(SatelliteManager::new(Catalog::builtin())),
                Arc::clone(&configuration),
            )),
        },
    );

    let started = Instant::now();
    manager.start("lrpt").unwrap();
    let controller = pipelines.controller(&source).unwrap();
    wait("the recording is read to its end", || {
        let stream = connections.acquisition(&id).unwrap().stream;
        stream.samples == samples
            && controller
                .status()
                .source
                .is_some_and(|s| s.delivered == stream.blocks)
    });
    assert_eq!(connections.acquisition(&id).unwrap().stream.total_lost(), 0);
    let before = chain::chain_of(&controller.metrics()).unwrap();
    // The operator's stop drains every link and flushes every stage: the pass ends there.
    manager.stop("lrpt").unwrap();
    let report = controller.status().last.unwrap();
    assert!(report.graceful, "{report:?}");
    assert!(report.fault.is_none(), "{report:?}");
    let metrics = controller.metrics();
    println!(
        "{SET}: {:.1} s; packets {:?} lost {:?}; images {:?}",
        started.elapsed().as_secs_f64(),
        metrics.known.get(WellKnown::PacketsReceived),
        metrics.known.get(WellKnown::PacketsLost),
        metrics.known.get(WellKnown::ImagesReceived),
    );
    assert_eq!(metrics.known.get(WellKnown::ImagesReceived), Some(3));
    // Task 413: the chain of the replayed pass balances stage by stage.
    let after = chain::chain_of(&metrics).unwrap();
    let samples_taken = metrics.run.as_ref().and_then(|r| r.input_samples);
    let checked = common::chain_checks::assert_balanced(&after, samples_taken);
    println!("chain: {after:?}");
    assert!(
        checked.contains(&swr_pipeline::ChainStageId::ErrorCorrection)
            && checked.contains(&swr_pipeline::ChainStageId::Packets),
        "{checked:?}"
    );
    common::chain_checks::assert_monotonic(&before, &after);

    // Task 310: the link summary of the pass, read from the cells the stages published into. The
    // stop flushed every stage, so the cells are fresh; the figures are those of task 289 and 290
    // (922 valid frames of 924 on this recording).
    let mut tracker = meteor_link::LinkTracker::new();
    tracker.observe(started.elapsed(), &meteor_link::Reading::of(&reports));
    let summary: serde_json::Value =
        serde_json::from_str(&tracker.summary().expect("the stages published")).unwrap();
    println!("link summary: {summary}");
    assert_eq!(summary["version"], 1);
    assert_eq!(summary["link"]["framesValid"], 922);
    assert!(summary["link"]["framesDecoded"].as_u64().unwrap() >= 922);
    assert!(summary["packets"]["delivered"].as_u64().unwrap() > 0);
    assert_eq!(summary["images"]["channels"].as_array().unwrap().len(), 3);

    // One packets part and three channel images (task 290: channels 1, 2 and 5).
    let all = gallery.indexed(4);
    let images: Vec<&IndexedProduct> = all
        .iter()
        .filter(|p| p.entry.media == Media::Image)
        .collect();
    let channels: Vec<&str> = images
        .iter()
        .map(|p| p.entry.channel.as_deref().unwrap())
        .collect();
    assert_eq!(images.len(), 3, "{channels:?}");
    for image in &images {
        let coverage = gallery.coverage(image);
        let channel = image.entry.channel.clone().unwrap();
        println!(
            "channel {channel}: {:?} {}x{} received {:?} of {:?}, regions {:?}",
            image.entry.status,
            image.entry.width.unwrap(),
            image.entry.height.unwrap(),
            coverage.segments_received,
            coverage.segments_expected,
            coverage.regions
        );
        assert_eq!(image.entry.product_type, IMAGE_PRODUCT);
        assert_eq!(
            (image.entry.width, image.entry.height),
            (Some(1568), Some(680))
        );
        assert!(coverage.known);
        // The segments missing measured by task 290 (docs/modules/swr-plugin-meteor-lrpt.md).
        let missing = coverage.segments_expected.unwrap() - coverage.segments_received.unwrap();
        let expected = match channel.as_str() {
            "1" => 22,
            "2" | "5" => 14,
            other => panic!("channel {other}"),
        };
        assert_eq!(missing, expected, "channel {channel}");
        // Channel 1 lost packets inside the pass; channels 2 and 5 only at its edges.
        let status = if channel == "1" {
            ReceptionStatus::Incomplete
        } else {
            ReceptionStatus::Complete
        };
        assert_eq!(image.entry.status, status, "channel {channel}");
        assert!(coverage.has_gaps());
    }

    // Task 304, ADR-037: the RGB composite of the pass through the composition of Phase 10, with
    // the recipe of the built-in example `meteor-lrpt-2-2-1` (channel 2 as red and green, channel 1
    // as blue). Channel 1 is incomplete (segments lost inside the pass) with every missing part
    // known: it composes, and the composite is stored incomplete with the missing parts of both
    // channels.
    let channel = |c: &str| {
        images
            .iter()
            .find(|p| p.entry.channel.as_deref() == Some(c))
            .map(|p| (*p).clone())
            .unwrap()
    };
    let stretch = serde_json::json!([{"id": "levels", "parameters": {"blackPoint": 500, "whitePoint": 9500}}]);
    let recipe = ImageIndex::composition_recipe(&serde_json::json!({
        "schema": 1,
        "name": "Meteor LRPT 2 / 2 / 1",
        "description": "Example: MSU-MR channel 2 as red and green, channel 1 as blue.",
        "roles": {
            "red": {"channel": "2", "chain": stretch},
            "green": {"channel": "2", "chain": stretch},
            "blue": {"channel": "1", "chain": stretch}
        },
        "finish": []
    }))
    .unwrap();
    // The scan of a pass is its reception: the operator's resolution finds the three roles.
    let resolved = gallery
        .index
        .resolve_recipe_for_operator(&recipe, &channel("1"))
        .unwrap();
    assert!(
        resolved.iter().all(|r| matches!(
            r.resolution,
            swr_image::enhance::compose::Resolution::Found { .. }
        )),
        "{resolved:?}"
    );
    let sources = swr_image::enhance::compose::Sources {
        red: channel("2"),
        green: channel("2"),
        blue: channel("1"),
    };
    let started = Instant::now();
    let saved = gallery.index.compose_save(&sources, &recipe).unwrap();
    let version = gallery
        .indexed(5)
        .into_iter()
        .find(|p| p.entry.id == saved.version.id)
        .unwrap();
    let coverage = gallery.coverage(&version);
    println!(
        "composite: {:.1} s, {}x{}x{}, {:?}, {} regions, complete list {}",
        started.elapsed().as_secs_f64(),
        saved.version.width,
        saved.version.height,
        saved.version.channels,
        version.entry.status,
        coverage.regions.len(),
        coverage.regions_complete
    );
    // `SWR_COMPOSITE_OUT` names a folder to keep a copy of the composite in, to look at it.
    if let Some(out) = std::env::var_os("SWR_COMPOSITE_OUT") {
        let file = gallery
            .data
            .join("products")
            .join(&saved.version.reference.path);
        std::fs::copy(&file, PathBuf::from(out).join("meteor-lrpt-2-2-1.png")).unwrap();
    }
    assert_eq!(
        (
            saved.version.width,
            saved.version.height,
            saved.version.channels
        ),
        (1568, 680, 3)
    );
    assert_eq!(version.entry.status, ReceptionStatus::Incomplete);
    assert!(coverage.known && coverage.has_gaps());
    let _ = pipelines.shutdown_all(Duration::from_secs(10));
    connections.shutdown(Duration::from_secs(10));
    gallery.stop();
}
