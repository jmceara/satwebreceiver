// SPDX-License-Identifier: GPL-3.0-or-later

//! Level 2 (real hardware): a sustained pipeline run fed by an Airspy Mini receiving the GOES HRIT
//! band (docs/modules/swr-pipeline.md#execution-control). Run on the machine the unit is plugged
//! into:
//!
//! ```text
//! SWR_HW_SECONDS=300 cargo test -p satwebreceiver --features driver-airspy --test hw_pipeline -- --ignored hw_ --nocapture
//! ```
//!
//! `SWR_HW_DEVICE` selects the unit by serial; `SWR_HW_SECONDS` is the duration (default 300). The
//! pipeline (conversion, DC removal, low-pass, resampling by 1/2) runs with the placement of the
//! machine's profile; the acquisition loss counters, the processing queue and the links are
//! printed and recorded in the Execution log of the task.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::too_many_lines
)]

use std::sync::Arc;
use std::time::Duration;

use swr_core::{EventBus, Platform, ProfileOverrides, SampleFormat, ThreadManager};
use swr_device::{
    ConnectionError, ConnectionManager, ConnectionSettings, ConsumerClass, DeviceManager,
    DiscoverySettings, DriverSource, SubscriberSpec,
};
use swr_pipeline::{
    BuildRequest, Command, CommandOutcome, ExecutionPlan, Pipelines, PlacementPolicy,
    StageRegistry, StageValues, build, validate,
};
use swr_plugin::{
    CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity, LinkDescriptor,
    ParameterValue, PipelineDescriptor, PortDescriptor, StageDescriptor, Version,
};
use swr_sdr_hal::contract::{AgcSetting, DeviceSettings, GainMode, Hertz, SamplesPerSecond};

#[test]
#[ignore = "hardware: airspy mini receiving the goes hrit band"]
fn hw_pipeline_runs_on_a_real_receiver_without_holding_acquisition() {
    let wanted = std::env::var("SWR_HW_DEVICE").ok();
    let seconds = std::env::var("SWR_HW_SECONDS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(300);
    let platform = Platform::detect(std::path::Path::new("."), &ProfileOverrides::new());
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings::default(),
        EventBus::new(),
    );
    devices.scan_now();
    let entry = devices
        .list()
        .devices
        .iter()
        .find(|e| {
            !e.descriptor.simulated
                && wanted
                    .as_deref()
                    .is_none_or(|serial| e.descriptor.serial.as_deref() == Some(serial))
        })
        .cloned()
        .expect("no real receiver found: plug it in, or set SWR_HW_DEVICE to its serial");
    let id = entry.id.clone();
    println!("device {id}: {:?}", entry.descriptor);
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
                sample_rate: SamplesPerSecond(3_000_000),
                bandwidth: None,
                gain: GainMode::Preset {
                    name: "linearity".to_owned(),
                    index: 10,
                },
                agc: AgcSetting::Off,
                bias_tee: false,
                format: SampleFormat::Cs16,
                device_settings: Vec::new(),
            },
        )
        .unwrap();

    let capacity = platform
        .profile()
        .count(swr_core::Parameter::ProcessingQueueCapacity);
    let source = connections.clone();
    let threads = ThreadManager::new();
    let pipelines = Pipelines::new(
        threads.clone(),
        Arc::new(move |device: &str| {
            let source = source.clone();
            let device = device.to_owned();
            Box::new(move || {
                let id = swr_device::DeviceId::parse(&device).unwrap();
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
    );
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
    let graph = validate(&PipelineDescriptor {
        id: "hw-test".to_owned(),
        name: "Hardware test".to_owned(),
        version: Version::new(1, 0, 0),
        contract_version: CONTRACT_VERSION,
        stages: vec![
            stage("convert", "engine.convert", DataKind::Iq, false),
            stage("dc", "engine.dc_block", DataKind::Complex, false),
            stage("filter", "engine.lowpass", DataKind::Complex, false),
            stage("resample", "engine.resample", DataKind::Complex, true),
        ],
        links: vec![
            LinkDescriptor::new(
                Endpoint::Source,
                Endpoint::stage("convert", "in"),
                LinkCapacity::Class(CapacityClass::Processing),
            ),
            link(Endpoint::stage("convert", "out"), "dc"),
            link(Endpoint::stage("dc", "out"), "filter"),
            link(Endpoint::stage("filter", "out"), "resample"),
        ],
    })
    .unwrap_or_else(|e| panic!("{:?}", e.issues()));
    let mut values = StageValues::new();
    values
        .entry("resample".to_owned())
        .or_default()
        .insert("decimation".to_owned(), ParameterValue::Integer(2));
    let instance = build(
        &BuildRequest {
            graph: &graph,
            values: &values,
            profile: platform.profile(),
            source_rate: 3_000_000.0,
        },
        &StageRegistry::with_catalog(),
    )
    .unwrap();
    let policy = PlacementPolicy::from_profile(platform.profile());
    let plan = ExecutionPlan::new(&graph, platform.profile(), policy);
    println!("placement {:?}, units {:?}", policy, plan.units());
    let controller = pipelines
        .create(id.as_str(), instance, plan, None, None)
        .unwrap();
    assert_eq!(
        controller
            .execute_blocking(Command::Start, Duration::from_secs(60))
            .unwrap(),
        CommandOutcome::Started
    );
    std::thread::sleep(Duration::from_secs(seconds));
    let status = controller.status();
    let acquisition = connections.acquisition(&id).unwrap();
    let stopped = controller
        .execute_blocking(
            Command::Stop {
                deadline: Duration::from_secs(5),
            },
            Duration::from_secs(30),
        )
        .unwrap();
    println!("pipeline: {status:#?}");
    println!("stop: {stopped:#?}");
    println!("acquisition: {acquisition:#?}");
    let _ = pipelines.shutdown_all(Duration::from_secs(5));
    connections.shutdown(Duration::from_secs(10));
    assert_eq!(
        acquisition.stream.total_lost(),
        0,
        "the receiver lost samples"
    );
    let source = status.source.unwrap();
    assert_eq!(source.lost(), 0, "the pipeline fell behind the receiver");
    assert!(acquisition.stream.samples >= 3_000_000 * seconds * 99 / 100);
    assert!(matches!(stopped, CommandOutcome::Stopped(ref r) if r.graceful));
}
