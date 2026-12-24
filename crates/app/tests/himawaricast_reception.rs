// SPDX-License-Identifier: GPL-3.0-or-later

//! `HimawariCast` end to end (task 374, `docs/modules/swr-plugin-himawaricast.md`), with the wiring of
//! the composition root: two received segments and another file, sent by the **synthetic** transmitter
//! of the plugin's tests as an IQ recording at 6 MS/s, played from the IQ file source through the
//! instance manager with the profile of the transmitting satellite, to the products stored and indexed.
//! It shows that the parts fit together; it is not a reception of the real signal.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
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

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use swr_config::{ConfigManager, PipelineInstance, PipelineSource, Settings, Validator};
use swr_core::{
    EventBus, OsFamily, Parameter, Platform, PlatformDescription, PlatformInfo, ProfileOverrides,
    StandardState, ThreadManager,
};
use swr_device::{ConnectionError, ConnectionManager, ConnectionSettings, DeviceId, DeviceManager};
use swr_device::{ConsumerClass, DiscoverySettings, DriverSource, SubscriberSpec};
use swr_image::{ImageIndex, WorkerOptions};
use swr_pipeline::{Command, Pipelines, StageRegistry};
use swr_plugin::WellKnown;
use swr_plugin_himawaricast::images::{HRIT_IMAGE, OTHER_FILE};
use swr_plugin_himawaricast::testing::transmission;
use swr_plugin_himawaricast::{PIPELINE_ID, PLUGIN_ID};
use swr_satellite::{Catalog, SatelliteManager};
use swr_sdr_hal::contract::{
    AgcSetting, DeviceSetting, DeviceSettings, GainMode, SettingValue, ValueSet,
};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::index::{self, IndexQuery, IndexedProduct, ReceptionStatus};
use swr_storage::{Area, ProductStore, StoreOptions};

use products::SinkCounters;

const PATIENCE: Duration = Duration::from_secs(600);
const RATE: u32 = 6_000_000;
const RECORDING: &str = "himawaricast-synthetic";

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

    fn stop(self) {
        assert!(self.index.shutdown());
        let _ = self.store.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

fn received_segment(name: &str) -> (String, Vec<u8>) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/himawaricast/himawaricast-hrit-segments-2020-09-20/input");
    (name.to_owned(), std::fs::read(folder.join(name)).unwrap())
}

/// Sends `files` and writes the samples as a `SigMF` recording in `dir`; returns the sample count.
fn record(files: &[(String, Vec<u8>)], dir: &Path) -> u64 {
    let samples = transmission(files, f64::from(RATE));
    let peak = samples
        .iter()
        .fold(0.0_f32, |m, s| m.max(s.re.abs()).max(s.im.abs()));
    let data: Vec<u8> = samples
        .iter()
        .flat_map(|s| [s.re, s.im])
        .flat_map(|v| ((v / peak * 30_000.0) as i16).to_le_bytes())
        .collect();
    std::fs::write(dir.join(format!("{RECORDING}.sigmf-data")), data).unwrap();
    // The intermediate frequency of the LNB, not the one of the satellite.
    let meta = format!(
        "{{\"global\":{{\"core:datatype\":\"ci16_le\",\"core:sample_rate\":{RATE},\
         \"core:version\":\"1.0.0\"}},\"captures\":[{{\"core:sample_start\":0,\
         \"core:frequency\":1002000000}}],\"annotations\":[]}}"
    );
    std::fs::write(dir.join(format!("{RECORDING}.sigmf-meta")), meta).unwrap();
    samples.len() as u64
}

#[test]
fn a_synthetic_transmission_of_received_files_ends_as_indexed_products() {
    let notice = b"another file of the service".repeat(100);
    let files = [
        received_segment("IMG_DK01B05_202009201110_010.hrit.bz2"),
        ("notice.txt".to_owned(), notice.clone()),
        received_segment("IMG_DK01B06_202009201110_010.hrit.bz2"),
    ];
    let recordings = tempfile::tempdir().unwrap();
    let samples = record(&files, recordings.path());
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
    let source = format!("file:sn:{RECORDING}");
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

    let instance = PipelineInstance {
        plugin: PLUGIN_ID.to_owned(),
        pipeline: PIPELINE_ID.to_owned(),
        source: PipelineSource::File(RECORDING.to_owned()),
        satellite: Some("jcsat-2b".to_owned()),
        parameters: BTreeMap::new(),
        autostart: false,
        pass_gate: None,
    };
    let mut settings = Settings::default();
    settings
        .pipelines
        .instances
        .insert("himawaricast".to_owned(), instance);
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
    let mut registry = StageRegistry::with_catalog();
    plugins::register_himawaricast_stages(&mut registry);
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
                None,
            )),
            prepare: Some(tuning::source_preparer(
                connections.clone(),
                Arc::new(SatelliteManager::new(Catalog::builtin())),
                Arc::clone(&configuration),
            )),
        },
    );

    manager.start("himawaricast").unwrap();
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
    let known = |counter| controller.metrics().known.get(counter);
    let before = chain::chain_of(&controller.metrics()).unwrap();
    // The stop drains every link and flushes every stage: the two open images are closed there. How
    // long the images of an unoptimized build take is not what is tested.
    let stop = Command::Stop { deadline: PATIENCE };
    assert!(controller.execute_blocking(stop, PATIENCE).is_ok());
    let report = controller.status().last.unwrap();
    assert!(report.graceful, "{report:?}");
    assert!(report.fault.is_none(), "{report:?}");
    assert_eq!(known(WellKnown::DecodingErrors), Some(0));
    assert_eq!(known(WellKnown::PacketsLost), Some(0));
    assert_eq!(known(WellKnown::FilesReconstructed), Some(3));
    assert_eq!(known(WellKnown::ImagesReceived), Some(2));
    // Task 413: the chain of the replayed recording balances stage by stage and never goes down.
    let metrics = controller.metrics();
    let after = chain::chain_of(&metrics).unwrap();
    let samples_taken = metrics.run.as_ref().and_then(|r| r.input_samples);
    let checked = common::chain_checks::assert_balanced(&after, samples_taken);
    assert!(
        checked.contains(&swr_pipeline::ChainStageId::ErrorCorrection)
            && checked.contains(&swr_pipeline::ChainStageId::Packets),
        "{checked:?}"
    );
    common::chain_checks::assert_monotonic(&before, &after);

    let all = gallery.indexed(3);
    let mut images: Vec<_> = all
        .iter()
        .filter(|p| p.entry.product_type == HRIT_IMAGE)
        .map(|p| {
            // One segment of ten, of the satellite that made it.
            assert_eq!(p.entry.status, ReceptionStatus::Incomplete);
            assert_eq!(p.entry.satellite.as_deref(), Some("himawari-9"));
            assert_eq!((p.entry.width, p.entry.height), (Some(2750), Some(2750)));
            p.entry.channel.clone().unwrap()
        })
        .collect();
    images.sort();
    assert_eq!(images, ["B05", "B06"]);
    let other = all
        .iter()
        .find(|p| p.entry.product_type == OTHER_FILE)
        .unwrap();
    let stored = gallery.data.join("products").join(&other.path);
    assert_eq!(std::fs::read(stored).unwrap(), notice);

    let _ = pipelines.shutdown_all(Duration::from_secs(10));
    connections.shutdown(Duration::from_secs(10));
    gallery.stop();
}
