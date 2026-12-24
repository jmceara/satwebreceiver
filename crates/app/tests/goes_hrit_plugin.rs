// SPDX-License-Identifier: GPL-3.0-or-later

//! The GOES-R HRIT plugin end to end (task 168, `docs/modules/swr-plugin-goes-hrit.md`), with the
//! wiring of the composition root: the highest-level vectors of the repository (the known VCDUs)
//! through the plugin's stages and the product sink give the expected stored products and
//! counters; the product sink never waits for a slow or failing store; the whole pipeline runs
//! from a simulated receiver tuned from the satellite profile, stops, restarts, survives the loss
//! of its source, and an insufficient receiver is refused as `Unsupported`. With the external
//! reference recording, the IQ file gives the stored products through the instance manager
//! (`--ignored`, reported "Not executed" when the file is absent). No hardware.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::print_stdout,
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
#[allow(dead_code)]
#[path = "../src/meteor_lrpt.rs"]
mod meteor_lrpt;
#[path = "../src/pass_gate.rs"]
mod pass_gate;
#[path = "../src/plugins.rs"]
mod plugins;
#[path = "../src/products.rs"]
mod products;
#[path = "../src/reception_history.rs"]
mod reception_history;
#[path = "../src/tuning.rs"]
mod tuning;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use common::reference_sets::{self, external_input, root};
use swr_config::{ConfigManager, PipelineInstance, PipelineSource, Settings, Validator};
use swr_core::{
    EventBus, FrameUnit, OsFamily, Parameter, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, SampleFormat, ThreadManager, Unit,
};
use swr_device::{
    ConnectionError, ConnectionManager, ConnectionSettings, ConsumerClass, DeviceId, DeviceManager,
    DiscoverySettings, DriverSource, SubscriberSpec,
};
use swr_monitor::Provenance;
use swr_pipeline::{InstanceManager, Pipelines, ProductSink, Refused, StageRegistry, StateKind};
use swr_plugin::{BuildContext, KnownCounters, Output, PluginState, Stage, WellKnown, resolve};
use swr_plugin_goes_hrit::protocol::{SYMBOL_RATE, VCDU_OCTETS};
use swr_plugin_goes_hrit::{PIPELINE_ID, PLUGIN_ID, Reports, Selection, StoredKind};
use swr_satellite::{Catalog, SatelliteManager};
use swr_sdr_hal::contract::{
    AgcSetting, DeviceSetting, DeviceSettings, GainMode, Hertz, SamplesPerSecond, SettingValue,
    ValueSet,
};
use swr_sdr_hal::simulated::{self, Pacing, Profile, SimulatedUnit};
use swr_storage::products::WriteHook;
use swr_storage::{ProductStore, StoreOptions};

use products::{SinkCounters, StoreSink};

const PATIENCE: Duration = Duration::from_secs(600);
const SATELLITE: &str = "goes-19";
/// The frequency the `goes-19` profile declares for its HRIT transmission.
const HRIT_HZ: u64 = 1_694_100_000;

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

/// [`wait`] whose timeout message carries `state()`, so a stall names what it waited on.
fn wait_reporting(what: &str, mut done: impl FnMut() -> bool, state: impl Fn() -> String) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}: {}", state());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn read_dir(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| {
            let path = e.unwrap().path();
            (
                path.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read(path).unwrap(),
            )
        })
        .collect()
}

/// The EMWIN products goesproc wrote from the reference LRIT files.
fn expected_emwin() -> BTreeMap<String, Vec<u8>> {
    read_dir(&root().join("goes19-hrit-lrit-nominal/expected/emwin"))
}

/// The DCS files goeslrit wrote (no handler yet: stored as received).
fn reference_dcs() -> BTreeMap<String, Vec<u8>> {
    read_dir(&root().join("goes19-hrit-lrit-nominal/input/lrit"))
        .into_iter()
        .filter(|(name, _)| name.starts_with("pH-"))
        .collect()
}

/// The directory of one product type under the single date directory of a run
/// (`<satellite>/<YYYY>/<MM>/<DD>/<kind>`).
fn kind_dir(data_dir: &Path, satellite: &str, kind: &str) -> PathBuf {
    let base = data_dir.join(swr_storage::PRODUCTS_DIR).join(satellite);
    let subdirs = |dir: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
            .map(|e| e.unwrap().path())
            .collect()
    };
    // <satellite>/<YYYY>/<MM>/<DD>/<kind> (task 087).
    let days: Vec<PathBuf> = subdirs(&base)
        .iter()
        .flat_map(|year| subdirs(year))
        .flat_map(|month| subdirs(&month))
        .collect();
    assert_eq!(days.len(), 1, "one reception date: {days:?}");
    days[0].join(kind)
}

/// Splits a stored directory into products and records (by name without `.record`).
fn stored(dir: &Path) -> (BTreeMap<String, Vec<u8>>, BTreeMap<String, String>) {
    let mut products = BTreeMap::new();
    let mut records = BTreeMap::new();
    for (name, bytes) in read_dir(dir) {
        match name.strip_suffix(".record") {
            Some(product) => {
                records.insert(product.to_owned(), String::from_utf8(bytes).unwrap());
            }
            None => {
                products.insert(name, bytes);
            }
        }
    }
    (products, records)
}

fn registry(reports: &Reports) -> StageRegistry {
    let mut registry = StageRegistry::with_catalog();
    goes_hrit::register_stages(&mut registry, reports);
    registry
}

fn build_stage(registry: &StageRegistry, kind: &str) -> Box<dyn Stage> {
    let factory = registry.factory(kind).unwrap();
    let parameters = resolve(factory.parameters(), &BTreeMap::new()).unwrap();
    factory
        .build(
            &parameters,
            &BuildContext {
                profile: platform().profile(),
                input_rate: SYMBOL_RATE,
            },
        )
        .unwrap()
}

fn drive(stage: &mut dyn Stage, inputs: &[Unit]) -> Vec<Unit> {
    let mut output = Output::with_capacity(stage.info().max_outputs_per_input);
    let mut out = Vec::new();
    for unit in inputs {
        stage.process(unit, &mut output);
        out.extend(output.drain());
    }
    stage.flush(&mut output);
    out.extend(output.drain());
    out
}

fn known(stage: &dyn Stage, key: WellKnown) -> Option<u64> {
    let mut counters = KnownCounters::default();
    stage.known_counters(&mut counters);
    counters.get(key)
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

/// The known VCDUs through frame decoding, packet reconstruction and file reconstruction (with
/// the EMWIN handler), built from the registry of the composition root.
fn reference_products(reports: &Reports) -> (Vec<Unit>, [Option<u64>; 4]) {
    let registry = registry(reports);
    let vcdus: Vec<Unit> = std::fs::read(root().join("goes19-hrit-vcdu-nominal/input/vcdu.raw"))
        .unwrap()
        .chunks(VCDU_OCTETS)
        .map(|v| {
            let mut frame = FrameUnit::with_bound(VCDU_OCTETS).unwrap();
            frame.set(v).unwrap();
            frame.corrected = Some(true);
            Unit::Frame(frame)
        })
        .collect();
    let mut frames = build_stage(&registry, "goes-hrit.frame_decoding");
    let mut packets = build_stage(&registry, "goes-hrit.packet_reconstruction");
    let mut files = build_stage(&registry, "goes-hrit.file_reconstruction");
    let a = drive(frames.as_mut(), &vcdus);
    let b = drive(packets.as_mut(), &a);
    let out = drive(files.as_mut(), &b);
    let counters = [
        known(packets.as_ref(), WellKnown::PacketsReceived),
        known(packets.as_ref(), WellKnown::PacketsLost),
        known(files.as_ref(), WellKnown::FilesReconstructed),
        known(files.as_ref(), WellKnown::ImagesReceived),
    ];
    (out, counters)
}

#[test]
fn the_reference_vcdus_give_the_expected_stored_products_and_counters() {
    let reports = Reports::new(Duration::from_secs(1));
    let (units, counters) = reference_products(&reports);
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let store = ProductStore::start(dir.path(), StoreOptions::new(8), &threads).unwrap();
    let sink_counters = Arc::new(SinkCounters::default());
    let mut sink = StoreSink::new(
        store.clone(),
        PLUGIN_ID,
        Some(SATELLITE),
        "reception",
        None,
        Arc::clone(&sink_counters),
    );
    for unit in units.clone() {
        deliver(&mut sink, unit);
    }
    drop(sink);
    wait("44 products stored", || store.status().written == 44);
    assert!(store.shutdown(PATIENCE));

    // The 30 EMWIN products goesproc wrote, by name and byte for byte, each beside its record.
    let expected = expected_emwin();
    assert_eq!(expected.len(), 30);
    let (emwin, records) = stored(&kind_dir(dir.path(), SATELLITE, "emwin-text"));
    assert_eq!(emwin, expected);
    assert_eq!(
        records.keys().collect::<Vec<_>>(),
        expected.keys().collect::<Vec<_>>()
    );
    for (name, record) in &records {
        let lines: Vec<&str> = record.lines().collect();
        assert_eq!(lines[0], "format=swr-product-record/1", "{name}");
        assert!(
            lines.contains(&format!("product={name}").as_str()),
            "{name}"
        );
        assert!(lines.contains(&"type=emwin-text"), "{name}");
        assert!(lines.contains(&"status=complete"), "{name}");
        assert!(lines.contains(&"emwin.originator=KWIN"), "{name}");
        // Stamped by the sink.
        assert!(lines.contains(&"plugin=goes-hrit"), "{name}");
        assert!(lines.contains(&"satellite=goes-19"), "{name}");
        let received = lines
            .iter()
            .find_map(|l| l.strip_prefix("received="))
            .unwrap_or_else(|| panic!("{name}: no reception time"));
        assert!(
            received.len() == 20 && received.ends_with('Z'),
            "{received}"
        );
    }
    // The 14 DCS files have no documented content format (task 169): stored as received, with
    // the record of the unhandled-kind handler (header metadata, never decoded).
    let reference = reference_dcs();
    assert_eq!(reference.len(), 14);
    let (dcs, dcs_records) = stored(&kind_dir(dir.path(), SATELLITE, "unhandled-dcs"));
    assert_eq!(dcs, reference);
    for (name, record) in &dcs_records {
        assert!(
            record.starts_with(&format!(
                "format=swr-product-record/1\nproduct={name}\ntype=unhandled-dcs\nstatus=complete\n"
            )),
            "{record}"
        );
        assert!(
            record.contains("\nsatellite=goes-19\nreceived="),
            "{record}"
        );
    }
    assert_eq!(dcs_records.len(), 14);
    // Nothing else was written.
    let kinds: BTreeSet<String> = std::fs::read_dir(
        kind_dir(dir.path(), SATELLITE, "emwin-text")
            .parent()
            .unwrap(),
    )
    .unwrap()
    .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
    .collect();
    assert_eq!(
        kinds,
        BTreeSet::from(["emwin-text".to_owned(), "unhandled-dcs".to_owned()])
    );

    // Counters: the recorded expectations of the reference run (tasks 082–084); the image handler
    // (task 085) publishes images received, 0 here: the known VCDUs carry no image file.
    assert_eq!(counters, [Some(44), Some(0), Some(44), Some(0)]);
    let status = store.status();
    assert_eq!(
        (status.written, status.rejected, status.failed_attempts),
        (44, 0, 0)
    );
    assert_eq!(sink_counters.delivered.load(Ordering::Relaxed), 44);
    assert_eq!(sink_counters.orphans.load(Ordering::Relaxed), 0);
    assert_eq!(sink_counters.lost.load(Ordering::Relaxed), 0);
    let files = reports.files.snapshot().unwrap();
    assert_eq!(files.files_reconstructed, 44);
    assert_eq!(files.by_kind, [0, 30, 0, 14, 0]);
    // Every file has a handler: the raw delivery of the DCS files is counted by its own cell.
    assert_eq!(files.unhandled, [0, 0, 0, 0, 0]);
    assert_eq!(reports.unhandled_dcs.snapshot().unwrap().files, 14);
    assert!(
        reports
            .unhandled_other
            .snapshot()
            .is_none_or(|u| u.files == 0)
    );
    let text_status = reports.text.snapshot();
    assert!(text_status.is_none_or(|t| t.messages == 0));
    let emwin_status = reports.emwin.snapshot().unwrap();
    assert_eq!((emwin_status.files, emwin_status.archives), (30, 2));
    assert_eq!(emwin_status.products, [30, 0, 0]);
    // The measurements of the dashboard read the same cells; what has no source is unavailable.
    let readings = goes_hrit::readings(&reports);
    let value = |name: &str| {
        readings
            .iter()
            .find(|r| r.name == name)
            .unwrap_or_else(|| panic!("{name}"))
    };
    assert_eq!(
        value(goes_hrit::EMWIN_PRODUCTS).value,
        Some(swr_monitor::Value::Integer(30))
    );
    assert_eq!(
        value(goes_hrit::FILES_UNHANDLED).value,
        Some(swr_monitor::Value::Integer(14))
    );
    assert_eq!(
        value(goes_hrit::SIGNAL_LEVEL).provenance,
        Provenance::Unavailable
    );

    // With `plugins.goesHritStoreLritFiles` off, the files with no handler are counted, not
    // stored.
    let dir = tempfile::tempdir().unwrap();
    let store = ProductStore::start(dir.path(), StoreOptions::new(8), &threads).unwrap();
    let sink_counters = Arc::new(SinkCounters::default());
    let mut sink = StoreSink::new(
        store.clone(),
        PLUGIN_ID,
        None,
        "reception",
        // What `plugins.goesHritStoreLritFiles` off kept before task 255.
        Some(Selection::of([
            StoredKind::EmwinText,
            StoredKind::EmwinGraphics,
            StoredKind::TextMessages,
        ])),
        Arc::clone(&sink_counters),
    );
    for unit in units {
        deliver(&mut sink, unit);
    }
    drop(sink);
    wait("30 products stored", || store.status().written == 30);
    assert!(store.shutdown(PATIENCE));
    assert_eq!(sink_counters.skipped.load(Ordering::Relaxed), 14);
    let (emwin, _) = stored(&kind_dir(dir.path(), "unknown-satellite", "emwin-text"));
    assert_eq!(emwin, expected);
    assert!(
        !kind_dir(dir.path(), "unknown-satellite", "unhandled-dcs").exists(),
        "no raw file stored"
    );
}

#[test]
fn the_product_sink_never_waits_for_a_slow_or_failing_store() {
    let reports = Reports::new(Duration::from_secs(1));
    let (units, _) = reference_products(&reports);
    let threads = ThreadManager::new();

    // A store whose medium takes 50 ms per product, with room for two.
    let dir = tempfile::tempdir().unwrap();
    let slow: WriteHook = Arc::new(|_: &Path| {
        std::thread::sleep(Duration::from_millis(50));
        Ok(())
    });
    let store = ProductStore::start(
        dir.path(),
        StoreOptions {
            before_write: Some(slow),
            ..StoreOptions::new(2)
        },
        &threads,
    )
    .unwrap();
    let counters = Arc::new(SinkCounters::default());
    let mut sink = StoreSink::new(
        store.clone(),
        PLUGIN_ID,
        Some(SATELLITE),
        "reception",
        None,
        Arc::clone(&counters),
    );
    let mut refusals = 0_u64;
    let mut longest = Duration::ZERO;
    for mut unit in units.clone() {
        loop {
            let started = Instant::now();
            let result = sink.deliver(unit);
            longest = longest.max(started.elapsed());
            match result {
                Ok(()) => break,
                Err(Refused { unit: back }) => {
                    refusals += 1;
                    unit = back;
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }
    drop(sink);
    // The sink refused instead of waiting: no call took as long as one write.
    assert!(refusals > 0, "the slow store was never full");
    assert!(longest < Duration::from_millis(40), "{longest:?}");
    wait("every product stored", || store.status().written == 44);
    assert_eq!(counters.lost.load(Ordering::Relaxed), 0);
    assert!(store.shutdown(PATIENCE));

    // A store whose medium fails (a file stands where its directory should be): the sink
    // refuses at once, again and again, and nothing blocks; the failure is counted.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(swr_storage::PRODUCTS_DIR), b"").unwrap();
    let store = ProductStore::start(
        dir.path(),
        StoreOptions {
            retry_delay: Duration::from_millis(10),
            ..StoreOptions::new(2)
        },
        &threads,
    )
    .unwrap();
    let counters = Arc::new(SinkCounters::default());
    let mut sink = StoreSink::new(
        store.clone(),
        PLUGIN_ID,
        Some(SATELLITE),
        "reception",
        None,
        Arc::clone(&counters),
    );
    let started = Instant::now();
    let mut taken = 0;
    let mut refused = 0;
    for unit in units.clone() {
        match sink.deliver(unit) {
            Ok(()) => taken += 1,
            Err(_) => refused += 1,
        }
    }
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(refused > taken, "{taken} taken, {refused} refused");
    wait("the failure counted", || store.status().failing);
    assert_eq!(store.status().written, 0);
    // The writer may not have taken the first product off the queue when the loop ended (it
    // takes it at its own pace), which leaves a place in the queue until it has. By now it holds
    // that product, and a second pass fills the queue again: the sink holds what the full queue
    // refuses, whatever the timing.
    for unit in units {
        let _ = sink.deliver(unit);
    }
    drop(sink);
    assert!(counters.lost.load(Ordering::Relaxed) > 0);
    assert!(store.shutdown(PATIENCE));
}

/// The binding of the composition root (`crates/app/src/pipelines.rs`).
fn pipelines(
    connections: &ConnectionManager,
    capacity: usize,
    threads: ThreadManager,
) -> Pipelines {
    let source = connections.clone();
    Pipelines::new(
        threads,
        Arc::new(move |device: &str| {
            let source = source.clone();
            let device = device.to_owned();
            Box::new(move || {
                let id = DeviceId::parse(&device).unwrap();
                let receiver = source
                    .subscribe(
                        &id,
                        &SubscriberSpec::new("pipeline", ConsumerClass::Processing, capacity),
                    )
                    .map_err(|e| Box::new(swr_core::Error::from(e)))?;
                match source.start_stream(&id) {
                    Ok(()) | Err(ConnectionError::StreamBusy) => {}
                    Err(e) => return Err(Box::new(swr_core::Error::from(e))),
                }
                Ok(receiver)
            })
        }),
    )
}

fn instance(source: PipelineSource, satellite: Option<&str>) -> PipelineInstance {
    PipelineInstance {
        plugin: PLUGIN_ID.to_owned(),
        pipeline: PIPELINE_ID.to_owned(),
        source,
        satellite: satellite.map(str::to_owned),
        parameters: BTreeMap::new(),
        autostart: false,
        pass_gate: None,
    }
}

/// Everything the composition root wires for the instances, over `connections`.
struct Station {
    manager: InstanceManager,
    pipelines: Pipelines,
    plugins: Arc<swr_plugin::PluginRegistry>,
    store: ProductStore,
    reports: Reports,
    data_dir: tempfile::TempDir,
}

fn station(
    connections: &ConnectionManager,
    platform: &Platform,
    instances: Vec<(&str, PipelineInstance)>,
) -> Station {
    station_linked(connections, platform, instances, None)
}

/// [`station`] whose products carry the identifier of the reception in progress (task 170).
fn station_linked(
    connections: &ConnectionManager,
    platform: &Platform,
    instances: Vec<(&str, PipelineInstance)>,
    links: Option<Arc<products::ReceptionLinks>>,
) -> Station {
    let mut settings = Settings::default();
    // The default stores only the satellite images (task 255), which drops every EMWIN and DCS
    // product before the store; these tests check all the products.
    settings.storage.keep_only_images = false;
    for (name, instance) in instances {
        settings
            .pipelines
            .instances
            .insert(name.to_owned(), instance);
    }
    let configuration = Arc::new(ConfigManager::with_validator(
        settings,
        EventBus::new(),
        Validator::default(),
    ));
    let threads = ThreadManager::new();
    let pipelines = pipelines(
        connections,
        platform.profile().count(Parameter::ProcessingQueueCapacity),
        threads.clone(),
    );
    let plugins = plugins::registry(&pipelines);
    let reports = goes_hrit::reports(platform.profile());
    let data_dir = tempfile::tempdir().unwrap();
    let store = ProductStore::start(
        data_dir.path(),
        StoreOptions::new(platform.profile().count(Parameter::ProductQueueCapacity)),
        &threads,
    )
    .unwrap();
    let manager = instances::manager(
        Arc::clone(&plugins),
        platform.profile(),
        pipelines.clone(),
        connections,
        &configuration,
        instances::Reception {
            stages: registry(&reports),
            sinks: Some(products::sink_factory(
                store.clone(),
                data_dir.path().to_path_buf(),
                Arc::clone(&configuration),
                Arc::new(SinkCounters::default()),
                links,
            )),
            prepare: Some(tuning::source_preparer(
                connections.clone(),
                Arc::new(SatelliteManager::new(Catalog::builtin())),
                Arc::clone(&configuration),
            )),
        },
    );
    Station {
        manager,
        pipelines,
        plugins,
        store,
        reports,
        data_dir,
    }
}

fn settings(frequency: u64, rate: u64, bandwidth: Option<u64>) -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(frequency),
        sample_rate: SamplesPerSecond(rate),
        bandwidth: bandwidth.map(Hertz),
        gain: GainMode::Stages(Vec::new()),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cu8,
        device_settings: Vec::new(),
    }
}

#[test]
fn the_pipeline_runs_from_a_receiver_tuned_from_the_profile_and_an_insufficient_one_is_refused() {
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new("goes-hrit-e2e", Profile::Full)
    })
    .unwrap();
    let source = "simulated:sn:SIM-goes-hrit-e2e";
    let id = DeviceId::parse(source).unwrap();
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    devices.scan_now();
    let platform = platform();
    let connections = ConnectionManager::new(
        devices,
        ConnectionSettings::default().with_profile(platform.profile()),
        None,
    );
    connections.connect(&id).unwrap();
    // Tuned elsewhere, at 2 MS/s with a bandwidth that passes the signal.
    connections
        .configure(&id, &settings(137_100_000, 2_000_000, Some(1_600_000)))
        .unwrap();
    let device = || PipelineSource::Device(source.to_owned());
    let station = station(
        &connections,
        &platform,
        vec![
            ("goes", instance(device(), Some(SATELLITE))),
            (
                "unknown-satellite",
                instance(device(), Some("no-such-satellite")),
            ),
        ],
    );
    let manager = &station.manager;
    let plugin_state = || {
        let entry = station.plugins.get(PLUGIN_ID).unwrap();
        station.plugins.state(entry)
    };
    assert_eq!(
        manager.view("goes").unwrap().state.kind(),
        StateKind::Available
    );
    assert_eq!(plugin_state(), PluginState::Available);
    // The 14 stages are known with their parameters before any start.
    assert_eq!(manager.view("goes").unwrap().stages.len(), 14);

    // A satellite profile that does not exist is refused before the receiver is touched.
    let error = manager.start("unknown-satellite").unwrap_err();
    assert_eq!(error.code, "pipeline.satellite_invalid");
    assert_eq!(
        manager.view("unknown-satellite").unwrap().state.kind(),
        StateKind::Error
    );
    let frequency = || {
        connections
            .status(&id)
            .unwrap()
            .settings
            .unwrap()
            .frequency
            .0
    };
    assert_eq!(frequency(), 137_100_000);

    // Start: the receiver is tuned to the frequency of the profile and the pipeline runs.
    manager.start("goes").unwrap();
    assert_eq!(frequency(), HRIT_HZ);
    let controller = station.pipelines.controller(source).unwrap();
    assert_eq!(controller.id(), PIPELINE_ID);
    wait("blocks reach the pipeline", || {
        controller.status().source.is_some_and(|s| s.delivered >= 4)
    });
    let view = manager.view("goes").unwrap();
    assert!(view.last_error.is_none());
    // A receiver with no HRIT signal: running, or warning because the lock is lost; never an
    // error.
    assert!(
        matches!(
            view.state.kind(),
            StateKind::Initializing | StateKind::Running | StateKind::Warning
        ),
        "{:?}",
        view.state
    );
    assert_eq!(view.stages.len(), 14);
    assert!(view.stages.iter().all(|s| s.version.is_some()));
    assert_eq!(plugin_state(), PluginState::Running);
    // Acquisition goes on whatever the pipeline does with the samples.
    let blocks = connections.acquisition(&id).unwrap().stream.blocks;
    wait("the acquisition goes on", || {
        connections.acquisition(&id).unwrap().stream.blocks > blocks + 8
    });
    // The demodulator published its estimates: a level, labeled an estimate.
    wait("the demodulator estimates", || {
        station
            .reports
            .telemetry
            .snapshot()
            .signal_level_dbfs
            .is_some()
    });
    let level = goes_hrit::readings(&station.reports)
        .into_iter()
        .find(|r| r.name == goes_hrit::SIGNAL_LEVEL)
        .unwrap();
    assert_eq!(level.provenance, Provenance::Estimate);

    // Stop frees the source; restart runs again.
    manager.stop("goes").unwrap();
    assert_eq!(
        manager.view("goes").unwrap().state.kind(),
        StateKind::Stopped
    );
    assert!(station.pipelines.controller(source).is_none());
    assert_eq!(plugin_state(), PluginState::Available);
    manager.restart("goes").unwrap();
    let controller = station.pipelines.controller(source).unwrap();
    wait("blocks reach the pipeline again", || {
        controller.status().source.is_some_and(|s| s.delivered >= 2)
    });

    manager.stop("goes").unwrap();
    // The stream the pipeline started keeps running for other consumers: stopped here, as the
    // operator does before changing the rate of a receiver.
    let reconfigure = |settings: &DeviceSettings| {
        let _ = connections.stop_stream(&id);
        connections.configure(&id, settings).unwrap();
    };

    // A bandwidth narrower than the signal: refused with the reason, `Unsupported`.
    reconfigure(&settings(HRIT_HZ, 2_000_000, Some(500_000)));
    let error = manager.start("goes").unwrap_err();
    assert_eq!(error.code, "pipeline.hardware_insufficient");
    assert!(error.message.contains("bandwidth"), "{}", error.message);
    let view = manager.view("goes").unwrap();
    assert_eq!(view.state.kind(), StateKind::Unsupported);
    assert_eq!(
        view.last_error.unwrap().code,
        "pipeline.hardware_insufficient"
    );
    // A sample rate below two samples per symbol: refused the same way.
    reconfigure(&settings(HRIT_HZ, 1_000_000, Some(800_000)));
    let error = manager.start("goes").unwrap_err();
    assert_eq!(error.code, "pipeline.hardware_insufficient");
    assert!(error.message.contains("samples/s"), "{}", error.message);
    assert_eq!(
        manager.view("goes").unwrap().state.kind(),
        StateKind::Unsupported
    );
    assert!(station.pipelines.controller(source).is_none());

    // A sufficient receiver again, then its source fails: the run ends or is recovered by the
    // engine; the manager keeps answering and the operator can stop the instance.
    reconfigure(&settings(HRIT_HZ, 2_000_000, Some(1_600_000)));
    manager.start("goes").unwrap();
    assert!(manager.view("goes").unwrap().last_error.is_none());
    let controller = station.pipelines.controller(source).unwrap();
    wait("blocks reach the pipeline a third time", || {
        controller.status().source.is_some_and(|s| s.delivered >= 2)
    });
    let before = controller.transitions().len();
    installed.faults().disconnect();
    wait("the loss of the source is seen", || {
        !controller.status().running
            || controller.metrics().recoveries > 0
            || controller.transitions().len() > before
    });
    assert!(manager.view("goes").is_ok());
    manager.stop("goes").unwrap();
    assert_eq!(
        manager.view("goes").unwrap().state.kind(),
        StateKind::Stopped
    );
    installed.faults().clear();

    assert!(station.store.shutdown(PATIENCE));
    // Noise decodes to nothing: no product, and nothing made up.
    assert_eq!(station.store.status().written, 0);
    let _ = station.pipelines.shutdown_all(Duration::from_secs(10));
    connections.shutdown(Duration::from_secs(10));
    simulated::uninstall(installed.descriptor());
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-nominal"]
fn ext_the_nominal_recording_gives_the_stored_products_through_the_instance_manager() {
    let set = "goes19-hrit-iq-nominal";
    let _serial = reference_sets::serial();
    let data = external_input(set, ".sigmf-data");
    // The file source pairs the metadata of the repository with the external data.
    let directory = data.parent().unwrap().to_path_buf();
    let stem = data.file_stem().unwrap().to_string_lossy().into_owned();
    let meta_source = root().join(set).join(format!("input/{stem}.sigmf-meta"));
    let meta_target = directory.join(format!("{stem}.sigmf-meta"));
    if std::fs::read(&meta_target).ok() != std::fs::read(&meta_source).ok() {
        std::fs::copy(&meta_source, &meta_target).unwrap();
    }
    swr_sdr_hal::file::configure(swr_sdr_hal::file::FileSources {
        directories: vec![directory],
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
    let source = format!("file:sn:{stem}");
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
    let station = station(
        &connections,
        &platform,
        vec![(
            "goes",
            instance(PipelineSource::File(stem), Some(SATELLITE)),
        )],
    );
    let manager = &station.manager;
    println!("{set}: starting the instance");
    let started = Instant::now();
    manager.start("goes").unwrap();
    println!("{set}: started");
    let controller = station.pipelines.controller(&source).unwrap();
    // Every sample of the recording reaches the pipeline (the file source is paced by its
    // consumers: nothing is dropped); the stream ends with the file.
    let samples = std::fs::metadata(&data).unwrap().len() / 4;
    wait("the recording is read to its end", || {
        let stream = connections.acquisition(&id).unwrap().stream;
        stream.samples == samples
            && controller
                .status()
                .source
                .is_some_and(|s| s.delivered == stream.blocks)
    });
    let stream = connections.acquisition(&id).unwrap().stream;
    assert_eq!(stream.total_lost(), 0);
    let before = chain::chain_of(&controller.metrics()).unwrap();
    // The operator's stop drains every link and flushes every stage.
    manager.stop("goes").unwrap();
    let elapsed = started.elapsed();
    let metrics = controller.metrics();
    // Task 413: the chain of the replayed pass balances stage by stage and never goes down.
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
    let report = controller.status().last.unwrap();
    assert!(report.graceful, "{report:?}");
    assert!(report.fault.is_none(), "{report:?}");
    assert_eq!(
        (report.discarded, report.left_in_source),
        (0, 0),
        "{report:?}"
    );
    wait_reporting(
        "the products are written",
        || {
            let status = station.store.status();
            status.queued == 0 && status.written >= 45
        },
        || format!("{:?}", station.store.status()),
    );
    assert!(station.store.shutdown(PATIENCE));

    // The products: the 30 EMWIN products of goesproc, byte for byte, and the DCS files of
    // goeslrit plus the one assembled from frames goesrecv lost (task 083).
    let dir = station.data_dir.path();
    let (emwin, records) = stored(&kind_dir(dir, SATELLITE, "emwin-text"));
    assert_eq!(emwin, expected_emwin());
    assert_eq!(records.len(), 30);
    let (dcs, dcs_records) = stored(&kind_dir(dir, SATELLITE, "unhandled-dcs"));
    let reference = reference_dcs();
    for (name, bytes) in &reference {
        assert_eq!(dcs.get(name), Some(bytes), "{name}");
    }
    let beyond: Vec<&String> = dcs.keys().filter(|n| !reference.contains_key(*n)).collect();
    assert_eq!(beyond, ["pH-26315233952-A.lrit"]);
    assert_eq!(dcs_records.len(), 15);

    // The counters of the dashboard after the reference run: the recorded expectations.
    let known = |key| metrics.known.get(key);
    println!(
        "{set}: {:.1} s; packets {:?} lost {:?}; decoding errors {:?}; files {:?}; frames {:?}; \
         images {:?}",
        elapsed.as_secs_f64(),
        known(WellKnown::PacketsReceived),
        known(WellKnown::PacketsLost),
        known(WellKnown::DecodingErrors),
        known(WellKnown::FilesReconstructed),
        known(WellKnown::FramesSynchronized),
        known(WellKnown::ImagesReceived),
    );
    assert_eq!(known(WellKnown::PacketsReceived), Some(45));
    assert_eq!(known(WellKnown::PacketsLost), Some(0));
    assert_eq!(known(WellKnown::DecodingErrors), Some(0));
    assert_eq!(known(WellKnown::FilesReconstructed), Some(45));
    assert_eq!(known(WellKnown::FramesSynchronized), Some(3_394));
    // The image handler (task 085) counts the images delivered: the recording carries none.
    assert_eq!(known(WellKnown::ImagesReceived), Some(0));
    let status = station.store.status();
    assert_eq!(
        (status.written, status.rejected, status.abandoned),
        (45, 0, 0)
    );
    assert!(status.last_written.is_some());
    let correction = station.reports.correction.snapshot();
    assert_eq!(correction.totals.frames_valid, 3_394);
    assert_eq!(correction.totals.frames_uncorrectable, 0);
    let frames = station.reports.frames.snapshot().unwrap();
    println!(
        "spacecraft identifier {:?}; data frames {}; fill frames {}",
        frames.link.spacecraft_id, frames.link.data_frames, frames.link.fill_frames
    );
    let _ = station.pipelines.shutdown_all(Duration::from_secs(10));
    connections.shutdown(Duration::from_secs(10));
}

/// The reception history over a real pipeline run (task 170): the playback of an IQ file through
/// the GOES HRIT pipeline is one record flagged as playback, whose statistics are the metrics of
/// the pipeline and whose products are the files the store wrote; the record closes when the
/// operator stops the instance.
#[test]
fn a_playback_run_is_one_flagged_reception_record_whose_statistics_are_the_pipeline_metrics() {
    use products::ReceptionLinks;
    use reception_history::{AppObserver, Recorder};
    use swr_storage::db::{Database, DatabaseOptions};
    use swr_storage::receptions::{self, EndReason, SourceKind};

    let _serial = reference_sets::serial();
    let dir = tempfile::tempdir().unwrap();
    // Noise at 2 MS/s in a raw cu8 file: it decodes to nothing, which is what the statistics
    // must say.
    let name = "history-noise";
    let path = dir.path().join("history-noise.cu8");
    let mut state = 0x1234_5678_u32;
    let bytes: Vec<u8> = (0..4_000_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 24) as u8
        })
        .collect();
    std::fs::write(&path, &bytes).unwrap();
    swr_sdr_hal::file::configure(swr_sdr_hal::file::FileSources {
        directories: vec![dir.path().to_path_buf()],
        raw: vec![swr_sdr_hal::file::RawFile {
            name: name.to_owned(),
            path,
            format: SampleFormat::Cu8,
            sample_rate: 2_000_000,
            frequency_hz: HRIT_HZ,
        }],
        metadata: None,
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
    let links = Arc::new(ReceptionLinks::new());
    let station = station_linked(
        &connections,
        &platform,
        vec![(
            "replay",
            instance(PipelineSource::File(name.to_owned()), Some(SATELLITE)),
        )],
        Some(Arc::clone(&links)),
    );
    let threads = ThreadManager::new();
    let database_dir = tempfile::tempdir().unwrap();
    let database = Database::open_config(
        &swr_config::Database::default(),
        database_dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let satellites = Arc::new(SatelliteManager::new(Catalog::builtin()));
    let configuration = Arc::new(ConfigManager::with_validator(
        Settings::default(),
        EventBus::new(),
        Validator::default(),
    ));
    let constellation = Arc::new(constellation::Constellation::new(
        Arc::clone(&station.reports.telemetry),
        station.pipelines.clone(),
        station.manager.clone(),
    ));
    let observer = Arc::new(AppObserver::new(
        station.manager.clone(),
        station.pipelines.clone(),
        connections.clone(),
        Arc::clone(&station.plugins),
        satellites,
        configuration,
        constellation,
    ));
    let mut recorder = Recorder::new(
        database.clone(),
        observer,
        Arc::clone(&links),
        EventBus::new(),
        Duration::from_secs(30),
    );

    let manager = &station.manager;
    manager.start("replay").unwrap();
    let controller = station.pipelines.controller(&source).unwrap();
    // The recorder looks while the instance runs: one record, open, flagged as playback.
    wait("the instance runs", || {
        recorder.reconcile(Instant::now());
        recorder.is_open("replay")
    });
    let reception = links.current("replay");
    let open = receptions::get_blocking(&database, &reception)
        .unwrap()
        .unwrap();
    assert!(open.in_progress());
    assert_eq!(open.open.source_kind, SourceKind::Playback);
    assert_eq!(open.open.source_id, source);
    assert_eq!(open.open.satellite.as_deref(), Some(SATELLITE));
    assert_eq!(open.open.plugin, PLUGIN_ID);
    assert_eq!(open.open.pipeline, PIPELINE_ID);
    assert!(open.open.plugin_version.is_some() && open.open.pipeline_version.is_some());
    assert!(open.open.satellite_version.is_some());

    let samples = bytes.len() as u64 / 2;
    wait("the recording is read to its end", || {
        let stream = connections.acquisition(&id).unwrap().stream;
        stream.samples == samples
            && controller
                .status()
                .source
                .is_some_and(|s| s.delivered == stream.blocks)
    });
    manager.stop("replay").unwrap();
    let metrics = controller.metrics();
    recorder.reconcile(Instant::now());
    assert!(!recorder.is_open("replay"));

    let closed = receptions::get_blocking(&database, &reception)
        .unwrap()
        .unwrap();
    assert_eq!(closed.end_reason, Some(EndReason::Stopped));
    assert!(closed.ended.is_some());
    // Exactly one record for the run.
    let page = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(receptions::list(
            &database,
            &receptions::ReceptionQuery::default(),
        ))
        .unwrap();
    assert_eq!(page.total, 1);
    // The statistics are the counters of the pipeline; a counter no stage declares stays
    // unavailable.
    let known = |key| metrics.known.get(key);
    assert_eq!(
        closed.statistics.packets_received,
        known(WellKnown::PacketsReceived)
    );
    assert_eq!(
        closed.statistics.packets_lost,
        known(WellKnown::PacketsLost)
    );
    assert_eq!(
        closed.statistics.decoding_errors,
        known(WellKnown::DecodingErrors)
    );
    assert_eq!(
        closed.statistics.files_reconstructed,
        known(WellKnown::FilesReconstructed)
    );
    assert_eq!(
        closed.statistics.images_received,
        known(WellKnown::ImagesReceived)
    );
    // Nothing was lost reading the file, and the products are the files the store wrote.
    assert_eq!(closed.statistics.sample_loss, Some(0));
    assert!(station.store.shutdown(PATIENCE));
    assert_eq!(closed.products, station.store.status().written);
    let _ = station.pipelines.shutdown_all(Duration::from_secs(10));
    connections.shutdown(Duration::from_secs(10));
}

/// The pass gate on a simulated clock over a real pipeline run (task 303): a gated instance that
/// plays an IQ file is started by the gate at the predicted rise minus its margin and stopped at
/// the set plus its margin, without an operator, and its reception record keeps the predicted
/// pass. The passes come from a fixed planner (the prediction itself is tested in
/// `src/pass_gate_tests.rs`); the instance manager, the pipeline and the recorder are real.
#[test]
fn a_predicted_pass_starts_and_stops_a_gated_playback_and_its_reception_keeps_the_pass() {
    use std::time::{SystemTime, UNIX_EPOCH};

    use pass_gate::{Gated, ManagedInstances, PassBoard, PassGate, Planner, Refusal, Stamp};
    use products::ReceptionLinks;
    use reception_history::{AppObserver, Recorder};
    use swr_storage::db::{Database, DatabaseOptions};
    use swr_storage::receptions::{self, EndReason, PassMetadata};

    struct Fixed(PassMetadata);
    impl Planner for Fixed {
        fn stamp(&self, _: &str, _: SystemTime) -> Result<Stamp, Refusal> {
            Ok(Stamp {
                epoch: UNIX_EPOCH,
                fetched_at: UNIX_EPOCH,
            })
        }
        fn passes(
            &self,
            _: &str,
            _: SystemTime,
            _: SystemTime,
            _: SystemTime,
        ) -> Result<Vec<PassMetadata>, Refusal> {
            Ok(vec![self.0])
        }
    }
    let at = |second: u64| UNIX_EPOCH + Duration::from_secs(1_800_000_000 + second);

    let _serial = reference_sets::serial();
    let dir = tempfile::tempdir().unwrap();
    let name = "gated-noise";
    let path = dir.path().join("gated-noise.cu8");
    let mut state = 0x8765_4321_u32;
    let bytes: Vec<u8> = (0..4_000_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state >> 24) as u8
        })
        .collect();
    std::fs::write(&path, &bytes).unwrap();
    swr_sdr_hal::file::configure(swr_sdr_hal::file::FileSources {
        directories: vec![dir.path().to_path_buf()],
        raw: vec![swr_sdr_hal::file::RawFile {
            name: name.to_owned(),
            path,
            format: SampleFormat::Cu8,
            sample_rate: 2_000_000,
            frequency_hz: HRIT_HZ,
        }],
        metadata: None,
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
    let mut gated_instance = instance(PipelineSource::File(name.to_owned()), Some(SATELLITE));
    gated_instance.autostart = false;
    gated_instance.pass_gate = Some(swr_config::PassGate {
        start_margin_seconds: 120,
        stop_margin_seconds: 60,
        record_iq: false,
    });
    let links = Arc::new(ReceptionLinks::new());
    let station = station_linked(
        &connections,
        &platform,
        vec![("gated", gated_instance.clone())],
        Some(Arc::clone(&links)),
    );
    let threads = ThreadManager::new();
    let database_dir = tempfile::tempdir().unwrap();
    let database = Database::open_config(
        &swr_config::Database::default(),
        database_dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let mut settings = Settings::default();
    settings
        .pipelines
        .instances
        .insert("gated".to_owned(), gated_instance);
    let configuration = Arc::new(ConfigManager::with_validator(
        settings,
        EventBus::new(),
        Validator::default(),
    ));
    assert_eq!(
        pass_gate::gated_of(configuration.snapshot().settings()),
        [Gated {
            instance: "gated".to_owned(),
            satellite: Some(SATELLITE.to_owned()),
            start_margin: Duration::from_secs(120),
            stop_margin: Duration::from_secs(60),
            record_iq: false,
        }]
    );
    let constellation = Arc::new(constellation::Constellation::new(
        Arc::clone(&station.reports.telemetry),
        station.pipelines.clone(),
        station.manager.clone(),
    ));
    let board = PassBoard::default();
    let lookup = board.clone();
    let observer = Arc::new(
        AppObserver::new(
            station.manager.clone(),
            station.pipelines.clone(),
            connections.clone(),
            Arc::clone(&station.plugins),
            Arc::new(SatelliteManager::new(Catalog::builtin())),
            Arc::clone(&configuration),
            constellation,
        )
        .with_passes(Arc::new(move |instance: &str| lookup.get(instance))),
    );
    let mut recorder = Recorder::new(
        database.clone(),
        observer,
        Arc::clone(&links),
        EventBus::new(),
        Duration::from_secs(30),
    );
    let predicted = PassMetadata {
        aos: at(1_000),
        los: at(1_600),
        max_elevation_deg: 38.5,
    };
    let mut gate = PassGate::new(
        Fixed(predicted),
        ManagedInstances::new(station.manager.clone(), Arc::clone(&configuration)),
        board.clone(),
    );
    let manager = &station.manager;
    let running = |manager: &swr_pipeline::InstanceManager| {
        matches!(
            manager.view("gated").unwrap().state,
            swr_pipeline::State::Running | swr_pipeline::State::Warning(_)
        )
    };

    // One second before the start margin: nothing runs.
    gate.tick(at(879));
    assert!(!running(manager));
    recorder.reconcile(Instant::now());
    assert!(!recorder.is_open("gated"));
    // At the rise minus 120 s the gate starts the reception; the recorder opens its record with
    // the predicted pass.
    gate.tick(at(880));
    wait("the gated instance runs", || {
        recorder.reconcile(Instant::now());
        recorder.is_open("gated")
    });
    let reception = links.current("gated");
    let open = receptions::get_blocking(&database, &reception)
        .unwrap()
        .unwrap();
    assert!(open.in_progress());
    assert_eq!(open.open.pass, Some(predicted));
    // During the pass nothing changes; one second before the set plus 60 s it still runs.
    gate.tick(at(1_300));
    gate.tick(at(1_659));
    assert!(running(manager));
    // At the set plus 60 s the gate stops it and the record closes.
    gate.tick(at(1_660));
    assert!(!running(manager));
    recorder.reconcile(Instant::now());
    assert!(!recorder.is_open("gated"));
    let closed = receptions::get_blocking(&database, &reception)
        .unwrap()
        .unwrap();
    assert_eq!(closed.end_reason, Some(EndReason::Stopped));
    assert_eq!(closed.open.pass, Some(predicted));
    assert_eq!(board.get("gated"), None);
    // The pass is not started again.
    gate.tick(at(1_661));
    assert!(!running(manager));
    let page = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(receptions::list(
            &database,
            &receptions::ReceptionQuery::default(),
        ))
        .unwrap();
    assert_eq!(page.total, 1, "one record for the pass");
    assert!(station.store.shutdown(PATIENCE));
    let _ = station.pipelines.shutdown_all(Duration::from_secs(10));
    connections.shutdown(Duration::from_secs(10));
}
