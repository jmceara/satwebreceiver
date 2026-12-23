// SPDX-License-Identifier: GPL-3.0-or-later

//! End to end through the acquisition path (docs/modules/swr-pipeline.md#execution-control): a
//! recorded IQ file played as fast as its consumers take it feeds a catalog pipeline on its worker
//! threads through a processing subscription, every block of the file is processed and the
//! pipeline stops cleanly; a deliberately slow pipeline on a simulated receiver never holds the
//! acquisition; and a pipeline whose stage panics again and again, then hangs, never stops the
//! acquisition, the spectrum tap or the asynchronous runtime of the Web API. No hardware.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_possible_truncation
)]

#[path = "../src/pipeline_metrics.rs"]
mod pipeline_metrics;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use swr_sdr_hal::simulated::{self, Pacing, Profile, SimulatedUnit};

use swr_core::{EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo, ProfileOverrides};
use swr_core::{SampleFormat, ThreadManager};
use swr_device::{
    ConnectionError, ConnectionManager, ConnectionSettings, ConsumerClass, DeviceId, DeviceManager,
    DiscoverySettings, DriverSource, SubscriberSpec,
};
use swr_pipeline::{
    BuildRequest, Command, CommandOutcome, ExecutionPlan, Pipelines, PlacementPolicy,
    RecoveryPolicy, StageRegistry, StageValues, build, validate,
};
use swr_plugin::{
    CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity, LinkDescriptor,
    PipelineDescriptor, PortDescriptor, StageDescriptor, Version,
};
use swr_sdr_hal::contract::{AgcSetting, DeviceSettings, GainMode, Hertz, SamplesPerSecond};

const RATE: u32 = 250_000;
/// Samples per acquisition block (the default acquisition settings).
const BLOCK: usize = 65_536;
const BLOCKS: u64 = 12;
const PATIENCE: Duration = Duration::from_secs(300);

/// The binding of the composition root (`crates/app/src/pipelines.rs`): each pipeline's source is
/// a processing subscription of its device, the stream started at the pipeline's start.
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

/// Writes a `cu8` recording of `BLOCKS` blocks named `id` into a new directory.
fn recording(id: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("app-pipeline");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let samples = BLOCK * BLOCKS as usize;
    let data: Vec<u8> = (0..samples * 2).map(|n| (n * 31 % 251) as u8).collect();
    std::fs::write(dir.join(format!("{id}.sigmf-data")), data).unwrap();
    let meta = format!(
        r#"{{"global":{{"core:datatype":"cu8","core:sample_rate":{RATE}.0,"core:version":"1.0.0"}},"captures":[{{"core:sample_start":0,"core:frequency":1694100000.0}}],"annotations":[]}}"#
    );
    std::fs::write(dir.join(format!("{id}.sigmf-meta")), meta).unwrap();
    dir
}

fn catalog_pipeline() -> swr_pipeline::PipelineGraph {
    let stage = |id: &str, kind: &str, input, last: bool| StageDescriptor {
        id: id.to_owned(),
        kind: kind.to_owned(),
        inputs: vec![PortDescriptor::new("in", input)],
        outputs: if last {
            Vec::new()
        } else {
            vec![PortDescriptor::new("out", DataKind::Complex)]
        },
    };
    let link = |from: Endpoint, to: &str| {
        LinkDescriptor::new(
            from,
            Endpoint::stage(to, "in"),
            LinkCapacity::Class(CapacityClass::Decode),
        )
    };
    validate(&PipelineDescriptor {
        id: "file-test".to_owned(),
        name: "File test".to_owned(),
        version: Version::new(1, 0, 0),
        contract_version: CONTRACT_VERSION,
        stages: vec![
            stage("convert", "engine.convert", DataKind::Iq, false),
            stage("dc", "engine.dc_block", DataKind::Complex, false),
            stage("shift", "engine.frequency_shift", DataKind::Complex, false),
            stage("filter", "engine.lowpass", DataKind::Complex, true),
        ],
        links: vec![
            LinkDescriptor::new(
                Endpoint::Source,
                Endpoint::stage("convert", "in"),
                LinkCapacity::Class(CapacityClass::Processing),
            ),
            link(Endpoint::stage("convert", "out"), "dc"),
            link(Endpoint::stage("dc", "out"), "shift"),
            link(Endpoint::stage("shift", "out"), "filter"),
        ],
    })
    .unwrap_or_else(|e| panic!("{:?}", e.issues()))
}

#[test]
fn a_recorded_iq_file_is_processed_to_the_end_and_the_pipeline_stops_cleanly() {
    let dir = recording("pipeline-input");
    swr_sdr_hal::file::configure(swr_sdr_hal::file::FileSources {
        directories: vec![dir],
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
    let id = DeviceId::parse("file:sn:pipeline-input").unwrap();
    let connections = ConnectionManager::new(devices, ConnectionSettings::default(), None);
    connections.connect(&id).unwrap();
    connections
        .configure(
            &id,
            &DeviceSettings {
                frequency: Hertz(1_694_100_000),
                sample_rate: SamplesPerSecond(u64::from(RATE)),
                bandwidth: None,
                gain: GainMode::Stages(Vec::new()),
                agc: AgcSetting::Off,
                bias_tee: false,
                format: SampleFormat::Cu8,
                // As fast as the consumers take it: nothing is dropped.
                device_settings: vec![swr_sdr_hal::contract::DeviceSetting {
                    key: swr_sdr_hal::file::PACING_KEY.to_owned(),
                    value: swr_sdr_hal::contract::SettingValue::Choice("fast".to_owned()),
                }],
            },
        )
        .unwrap();

    // The stages bound their input by the block size of the profile, which differs between
    // machines: the recording is made of blocks of the default acquisition settings.
    let mut overrides = ProfileOverrides::new();
    overrides
        .set(swr_core::Parameter::BlockSizeSamples, BLOCK as u32)
        .unwrap();
    let platform = Platform::from_description(
        PlatformDescription::from_identification(PlatformInfo::detect(), OsFamily::Linux),
        &overrides,
    );
    let threads = ThreadManager::new();
    let pipelines = pipelines(&connections, 8, threads.clone());
    let graph = catalog_pipeline();
    let mut values = StageValues::new();
    let filter = values.entry("filter".to_owned()).or_default();
    filter.insert(
        "passband_hz".to_owned(),
        swr_plugin::ParameterValue::Float(50_000.0),
    );
    filter.insert(
        "transition_hz".to_owned(),
        swr_plugin::ParameterValue::Float(20_000.0),
    );
    let instance = build(
        &BuildRequest {
            graph: &graph,
            values: &values,
            profile: platform.profile(),
            source_rate: f64::from(RATE),
        },
        &StageRegistry::with_catalog(),
    )
    .unwrap();
    let plan = ExecutionPlan::new(
        &graph,
        platform.profile(),
        PlacementPolicy {
            placement: swr_pipeline::Placement::PerStage,
            max_units: 4,
        },
    );
    let controller = pipelines
        .create(id.as_str(), instance, plan, None, None)
        .unwrap();
    assert_eq!(
        controller
            .execute_blocking(Command::Start, PATIENCE)
            .unwrap(),
        CommandOutcome::Started
    );
    // Every block of the file reaches the first unit; the stream ends with the file.
    let deadline = Instant::now() + PATIENCE;
    loop {
        let taken = controller.status().source.map_or(0, |s| s.delivered);
        if taken == BLOCKS {
            break;
        }
        assert!(taken <= BLOCKS, "{taken}");
        assert!(Instant::now() < deadline, "only {taken} blocks taken");
        std::thread::sleep(Duration::from_millis(10));
    }
    let stream = connections.acquisition(&id).unwrap().stream;
    assert_eq!(stream.blocks, BLOCKS);
    assert_eq!(stream.total_lost(), 0);
    // A graceful stop drains every link and flushes every stage: nothing is discarded, nothing
    // was left in the processing queue.
    let stopped = controller
        .execute_blocking(
            Command::Stop {
                deadline: Duration::from_secs(60),
            },
            PATIENCE,
        )
        .unwrap();
    let CommandOutcome::Stopped(report) = stopped else {
        panic!("{stopped:?}");
    };
    assert!(report.graceful, "{report:?}");
    assert_eq!(report.discarded, 0);
    assert_eq!(report.left_in_source, 0);
    assert!(report.fault.is_none());
    // Metrics (task 073): every block of the file counted by the first stage, every stage
    // measured, the sample rate taken from the blocks; the run ended, so no rate.
    let metrics = controller.metrics();
    let run = metrics.run.clone().unwrap();
    assert!(!run.running && run.collected);
    assert_eq!(run.input_samples, Some(BLOCKS * BLOCK as u64));
    assert_eq!(run.sample_rate, Some(f64::from(RATE)));
    assert_eq!(run.input_samples_per_second, None);
    assert_eq!(run.stages.len(), 4);
    assert_eq!(run.stages[0].units_in, BLOCKS);
    for stage in &run.stages {
        assert!(stage.units_in > 0 && stage.batches > 0, "{stage:?}");
        assert!(stage.busy > Duration::ZERO, "{stage:?}");
    }
    assert_eq!(run.links.len(), 3);
    assert_eq!(metrics.runs, 1);
    // The monitor's view: nothing runs, nothing is invented.
    let readings = pipeline_metrics::readings(&[metrics]);
    let reading = |name: &str| readings.iter().find(|r| r.name == name).unwrap().clone();
    assert_eq!(
        reading(pipeline_metrics::RUNNING).value,
        Some(swr_monitor::Value::Integer(0))
    );
    assert_eq!(reading(pipeline_metrics::INPUT_RATE).value, None);
    assert_eq!(
        reading(pipeline_metrics::DATA_ERRORS).value,
        Some(swr_monitor::Value::Integer(0))
    );
    assert_eq!(
        reading(pipeline_metrics::known_name(
            swr_plugin::WellKnown::PacketsReceived
        ))
        .value,
        None
    );
    let stopped = pipelines.shutdown_all(Duration::from_secs(10));
    assert_eq!(stopped.len(), 1);
    assert!(
        threads
            .threads()
            .iter()
            .all(|t| t.state != swr_core::ThreadState::Running),
        "{:?}",
        threads.threads()
    );
    connections.shutdown(Duration::from_secs(10));
}

/// `convert` → `slow` (200 ms per unit, input link of 2 units).
fn slow_pipeline() -> (swr_pipeline::PipelineGraph, StageRegistry) {
    struct SlowFactory;

    impl swr_plugin::StageFactory for SlowFactory {
        fn kind(&self) -> &'static str {
            "test.slow"
        }

        fn parameters(&self) -> &[swr_plugin::ParameterDescriptor] {
            &[]
        }

        fn build(
            &self,
            _parameters: &swr_plugin::ParameterSet,
            context: &swr_plugin::BuildContext<'_>,
        ) -> Result<Box<dyn swr_plugin::Stage>, swr_plugin::BuildError> {
            Ok(Box::new(swr_plugin::testing::SlowStage::new(
                DataKind::Complex,
                context.profile.count(swr_core::Parameter::BlockSizeSamples),
                Duration::from_millis(200),
            )))
        }
    }

    let mut registry = StageRegistry::with_catalog();
    registry.register(Arc::new(SlowFactory)).unwrap();
    let graph = validate(&PipelineDescriptor {
        id: "app-slow".to_owned(),
        name: "Slow".to_owned(),
        version: Version::new(1, 0, 0),
        contract_version: CONTRACT_VERSION,
        stages: vec![
            StageDescriptor {
                id: "convert".to_owned(),
                kind: "engine.convert".to_owned(),
                inputs: vec![PortDescriptor::new("in", DataKind::Iq)],
                outputs: vec![PortDescriptor::new("out", DataKind::Complex)],
            },
            StageDescriptor {
                id: "slow".to_owned(),
                kind: "test.slow".to_owned(),
                inputs: vec![PortDescriptor::new("in", DataKind::Complex)],
                outputs: Vec::new(),
            },
        ],
        links: vec![
            LinkDescriptor::new(
                Endpoint::Source,
                Endpoint::stage("convert", "in"),
                LinkCapacity::Class(CapacityClass::Processing),
            ),
            LinkDescriptor::new(
                Endpoint::stage("convert", "out"),
                Endpoint::stage("slow", "in"),
                LinkCapacity::Fixed(2),
            ),
        ],
    })
    .unwrap_or_else(|e| panic!("{:?}", e.issues()));
    (graph, registry)
}

#[test]
fn a_slow_pipeline_never_holds_the_acquisition_of_its_device() {
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new("app-pipeline", Profile::Minimal)
    })
    .unwrap();
    let id = DeviceId::parse("simulated:sn:SIM-app-pipeline").unwrap();
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    devices.scan_now();
    // Blocks of 16 384 samples (about 15 a second at 250 kS/s) and a processing queue of 2; the
    // slow stage takes 200 ms per block (5 a second).
    let mut overrides = ProfileOverrides::new();
    overrides
        .set(swr_core::Parameter::BlockSizeSamples, 16_384)
        .unwrap();
    overrides
        .set(swr_core::Parameter::ProcessingQueueCapacity, 2)
        .unwrap();
    let platform = Platform::from_description(
        PlatformDescription::from_identification(PlatformInfo::detect(), OsFamily::Linux),
        &overrides,
    );
    let connections = ConnectionManager::new(
        devices,
        ConnectionSettings::default().with_profile(platform.profile()),
        None,
    );
    connections.connect(&id).unwrap();
    connections
        .configure(
            &id,
            &DeviceSettings {
                frequency: Hertz(1_694_100_000),
                sample_rate: SamplesPerSecond(250_000),
                bandwidth: None,
                gain: GainMode::Stages(Vec::new()),
                agc: AgcSetting::Off,
                bias_tee: false,
                format: SampleFormat::Cu8,
                device_settings: Vec::new(),
            },
        )
        .ok();
    let pipelines = pipelines(
        &connections,
        platform
            .profile()
            .count(swr_core::Parameter::ProcessingQueueCapacity),
        ThreadManager::new(),
    );
    let (graph, stages) = slow_pipeline();
    let instance = build(
        &BuildRequest {
            graph: &graph,
            values: &StageValues::new(),
            profile: platform.profile(),
            source_rate: 250_000.0,
        },
        &stages,
    )
    .unwrap();
    let plan = ExecutionPlan::new(
        &graph,
        platform.profile(),
        PlacementPolicy {
            placement: swr_pipeline::Placement::PerStage,
            max_units: 2,
        },
    );
    let controller = pipelines
        .create(id.as_str(), instance, plan, None, None)
        .unwrap();
    assert_eq!(
        controller
            .execute_blocking(Command::Start, PATIENCE)
            .unwrap(),
        CommandOutcome::Started
    );
    // Wait for the processing queue to lose blocks, then for the acquisition to go on.
    let deadline = Instant::now() + PATIENCE;
    let mut blocks_at_first_loss = None;
    loop {
        let status = connections.acquisition(&id).unwrap();
        let subscriber = status
            .subscribers
            .iter()
            .find(|s| s.name == "pipeline")
            .unwrap_or_else(|| panic!("the pipeline subscribed"))
            .clone();
        assert_eq!(subscriber.class, ConsumerClass::Processing);
        match blocks_at_first_loss {
            None if subscriber.queue.lost() > 0 => {
                blocks_at_first_loss = Some(status.stream.blocks);
            }
            Some(blocks) if status.stream.blocks > blocks + 30 => break,
            _ => {}
        }
        assert!(Instant::now() < deadline, "{status:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    let run = controller.status();
    let link = run.links[0];
    assert!(link.high_water <= 2, "{link:?}");
    assert_eq!(link.lost(), 0, "{link:?}");
    // No queue grows: the processing queue stays within its capacity.
    let source = run.source.unwrap();
    assert!(source.high_water <= source.capacity, "{source:?}");
    // What the shutdown service does: the subscription goes away with the run.
    let stopped = pipelines.shutdown_all(swr_pipeline::DEFAULT_STOP_DEADLINE);
    assert_eq!(stopped.len(), 1);
    assert_eq!(pipelines.devices(), Vec::<String>::new());
    // The acquisition drops the closed output at its next block, the worker at its next snapshot.
    let deadline = Instant::now() + PATIENCE;
    while connections
        .acquisition(&id)
        .is_some_and(|status| status.subscribers.iter().any(|s| s.name == "pipeline"))
    {
        assert!(
            Instant::now() < deadline,
            "the subscription was never released"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    connections.shutdown(Duration::from_secs(10));
    simulated::uninstall(installed.descriptor());
}

/// `convert` → `hostile`: a stage that panics every fifth unit of a run (mode 1) or never returns
/// (mode 2), as `mode` says.
fn hostile_pipeline(mode: &Arc<AtomicU8>) -> (swr_pipeline::PipelineGraph, StageRegistry) {
    struct Hostile {
        inner: swr_plugin::testing::PassThrough,
        info: swr_plugin::StageInfo,
        mode: Arc<AtomicU8>,
        seen: u64,
    }

    impl swr_plugin::Stage for Hostile {
        fn info(&self) -> &swr_plugin::StageInfo {
            &self.info
        }

        fn process(
            &mut self,
            input: &swr_core::Unit,
            output: &mut swr_plugin::Output,
        ) -> swr_plugin::Outcome {
            self.seen += 1;
            // The injected defect.
            assert!(
                !(self.mode.load(Ordering::Relaxed) == 1 && self.seen.is_multiple_of(5)),
                "injected defect in the hostile test stage"
            );
            while self.mode.load(Ordering::Relaxed) == 2 {
                std::thread::sleep(Duration::from_millis(5));
            }
            self.inner.process(input, output)
        }

        fn flush(&mut self, output: &mut swr_plugin::Output) -> swr_plugin::Outcome {
            self.inner.flush(output)
        }

        fn reset(&mut self) {
            self.inner.reset();
            self.seen = 0;
        }

        fn apply(
            &mut self,
            name: &str,
            value: &swr_plugin::ParameterValue,
        ) -> Result<(), swr_plugin::ParameterError> {
            self.inner.apply(name, value)
        }

        fn counters(&self) -> swr_plugin::StageCounters {
            self.inner.counters()
        }
    }

    struct HostileFactory(Arc<AtomicU8>);

    impl swr_plugin::StageFactory for HostileFactory {
        fn kind(&self) -> &'static str {
            "test.hostile"
        }

        fn parameters(&self) -> &[swr_plugin::ParameterDescriptor] {
            &[]
        }

        fn build(
            &self,
            _parameters: &swr_plugin::ParameterSet,
            context: &swr_plugin::BuildContext<'_>,
        ) -> Result<Box<dyn swr_plugin::Stage>, swr_plugin::BuildError> {
            use swr_plugin::Stage as _;
            let inner = swr_plugin::testing::PassThrough::new(
                DataKind::Complex,
                context.profile.count(swr_core::Parameter::BlockSizeSamples),
            );
            let mut info = inner.info().clone();
            "test.hostile".clone_into(&mut info.kind);
            Ok(Box::new(Hostile {
                inner,
                info,
                mode: Arc::clone(&self.0),
                seen: 0,
            }))
        }
    }

    let mut registry = StageRegistry::with_catalog();
    registry
        .register(Arc::new(HostileFactory(Arc::clone(mode))))
        .unwrap();
    let graph = validate(&PipelineDescriptor {
        id: "app-hostile".to_owned(),
        name: "Hostile".to_owned(),
        version: Version::new(1, 0, 0),
        contract_version: CONTRACT_VERSION,
        stages: vec![
            StageDescriptor {
                id: "convert".to_owned(),
                kind: "engine.convert".to_owned(),
                inputs: vec![PortDescriptor::new("in", DataKind::Iq)],
                outputs: vec![PortDescriptor::new("out", DataKind::Complex)],
            },
            StageDescriptor {
                id: "hostile".to_owned(),
                kind: "test.hostile".to_owned(),
                inputs: vec![PortDescriptor::new("in", DataKind::Complex)],
                outputs: Vec::new(),
            },
        ],
        links: vec![
            LinkDescriptor::new(
                Endpoint::Source,
                Endpoint::stage("convert", "in"),
                LinkCapacity::Class(CapacityClass::Processing),
            ),
            LinkDescriptor::new(
                Endpoint::stage("convert", "out"),
                Endpoint::stage("hostile", "in"),
                LinkCapacity::Fixed(2),
            ),
        ],
    })
    .unwrap_or_else(|e| panic!("{:?}", e.issues()));
    (graph, registry)
}

/// While `check` lasts: the acquisition keeps publishing, the spectrum tap keeps receiving and the
/// asynchronous runtime (where the Web API runs) keeps answering, the pipeline's controller
/// included.
fn everything_else_goes_on(
    connections: &ConnectionManager,
    id: &DeviceId,
    tap: &Arc<AtomicU64>,
    runtime: &tokio::runtime::Runtime,
    controller: &swr_pipeline::Controller,
    what: &str,
) {
    let blocks = connections.acquisition(id).unwrap().stream.blocks;
    let tapped = tap.load(Ordering::Relaxed);
    let begun = Instant::now();
    // About 15 blocks a second: two seconds give about 30.
    while begun.elapsed() < Duration::from_secs(2) {
        let asked = Instant::now();
        let answer = runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), async {
                let state = controller.state();
                tokio::task::yield_now().await;
                state
            })
            .await
        });
        assert!(answer.is_ok(), "{what}: the runtime did not answer");
        assert!(
            asked.elapsed() < Duration::from_millis(500),
            "{what}: {:?}",
            asked.elapsed()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    let now = connections.acquisition(id).unwrap();
    assert!(now.stream.blocks >= blocks + 15, "{what}: {now:?}");
    assert!(
        tap.load(Ordering::Relaxed) >= tapped + 10,
        "{what}: the spectrum tap stopped"
    );
}

#[test]
fn a_failing_pipeline_never_stops_the_acquisition_the_tap_or_the_api() {
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new("app-isolation", Profile::Minimal)
    })
    .unwrap();
    let id = DeviceId::parse("simulated:sn:SIM-app-isolation").unwrap();
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    devices.scan_now();
    let mut overrides = ProfileOverrides::new();
    overrides
        .set(swr_core::Parameter::BlockSizeSamples, 16_384)
        .unwrap();
    let platform = Platform::from_description(
        PlatformDescription::from_identification(PlatformInfo::detect(), OsFamily::Linux),
        &overrides,
    );
    let connections = ConnectionManager::new(
        devices,
        ConnectionSettings::default().with_profile(platform.profile()),
        None,
    );
    connections.connect(&id).unwrap();
    connections
        .configure(
            &id,
            &DeviceSettings {
                frequency: Hertz(1_694_100_000),
                sample_rate: SamplesPerSecond(250_000),
                bandwidth: None,
                gain: GainMode::Stages(Vec::new()),
                agc: AgcSetting::Off,
                bias_tee: false,
                format: SampleFormat::Cu8,
                device_settings: Vec::new(),
            },
        )
        .ok();
    // The spectrum tap: another subscriber of the same acquisition.
    let spectrum = connections
        .subscribe(
            &id,
            &SubscriberSpec::new("spectrum", ConsumerClass::Spectrum, 4),
        )
        .unwrap();
    let tap = Arc::new(AtomicU64::new(0));
    let tap_stop = Arc::new(AtomicBool::new(false));
    let tapping = {
        let tap = Arc::clone(&tap);
        let stop = Arc::clone(&tap_stop);
        let mut spectrum = spectrum;
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                if spectrum.pop_timeout(Duration::from_millis(20)).is_ok() {
                    tap.fetch_add(1, Ordering::Relaxed);
                }
            }
        })
    };
    let pipelines = pipelines(
        &connections,
        platform
            .profile()
            .count(swr_core::Parameter::ProcessingQueueCapacity),
        ThreadManager::new(),
    )
    .with_recovery(RecoveryPolicy {
        initial_delay: Duration::from_millis(200),
        max_delay: Duration::from_millis(200),
        max_attempts: 1000,
        stall_after: Duration::from_millis(500),
        ..RecoveryPolicy::default()
    });
    let mode = Arc::new(AtomicU8::new(0));
    let (graph, stages) = hostile_pipeline(&mode);
    let instance = build(
        &BuildRequest {
            graph: &graph,
            values: &StageValues::new(),
            profile: platform.profile(),
            source_rate: 250_000.0,
        },
        &stages,
    )
    .unwrap();
    let plan = ExecutionPlan::new(
        &graph,
        platform.profile(),
        PlacementPolicy {
            placement: swr_pipeline::Placement::PerStage,
            max_units: 2,
        },
    );
    let controller = pipelines
        .create(id.as_str(), instance, plan, None, None)
        .unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    assert_eq!(
        controller
            .execute_blocking(Command::Start, PATIENCE)
            .unwrap(),
        CommandOutcome::Started
    );
    // A stage that panics again and again: the pipeline recovers, the rest goes on.
    mode.store(1, Ordering::Relaxed);
    let deadline = Instant::now() + PATIENCE;
    while controller.errors().stages[1].panics < 2 {
        assert!(Instant::now() < deadline, "{:?}", controller.errors());
        std::thread::sleep(Duration::from_millis(20));
    }
    everything_else_goes_on(&connections, &id, &tap, &runtime, &controller, "panics");
    assert!(controller.errors().recovery.restarts >= 2);
    // A stage that never returns: abandoned, the instance in Error, the rest goes on.
    mode.store(2, Ordering::Relaxed);
    let deadline = Instant::now() + PATIENCE;
    while controller
        .state()
        .state
        .reason()
        .map(swr_pipeline::Reason::code)
        != Some("pipeline.stage_unresponsive")
    {
        assert!(Instant::now() < deadline, "{:?}", controller.state());
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(controller.errors().abandoned_threads, 1);
    everything_else_goes_on(&connections, &id, &tap, &runtime, &controller, "stall");
    mode.store(0, Ordering::Relaxed);
    let stopped = pipelines.shutdown_all(swr_pipeline::DEFAULT_STOP_DEADLINE);
    assert_eq!(stopped.len(), 1);
    tap_stop.store(true, Ordering::Relaxed);
    tapping.join().unwrap();
    connections.shutdown(Duration::from_secs(10));
    simulated::uninstall(installed.descriptor());
}
