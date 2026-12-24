// SPDX-License-Identifier: GPL-3.0-or-later

//! Cost of the signal chain read side (task 413): deriving the chain of a GOES HRIT pipeline from
//! its metrics, encoding the `pipelines.chain` message, and encoding a full constellation frame;
//! with the size of each message (the bandwidth of the feed to one client is the size times the
//! rate: the chain at most once a second, the constellation at most five times a second).
//!
//! Run with `cargo bench -p swr-api --bench chain`. Plain timing loop; results in
//! `docs/modules/swr-api.md#signal-chain`.

#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use std::time::{Duration, Instant, SystemTime};

use swr_api::{ConstellationFrame, InstanceChain, encode_chains, encode_constellation};
use swr_core::Cf32;
use swr_pipeline::{
    ChainLayout, PipelineMetrics, Role, RoleSpec, RunMetrics, StageMetrics, derive_chain,
};
use swr_plugin::{KnownCounters, WellKnown};

const ROLES: [RoleSpec; 8] = [
    RoleSpec {
        role: Role::Receiver,
        stages: &["convert"],
        frames_from: None,
    },
    RoleSpec {
        role: Role::Demodulator,
        stages: &["rate", "soft-symbols"],
        frames_from: None,
    },
    RoleSpec {
        role: Role::FrameSync,
        stages: &["frame-sync"],
        frames_from: None,
    },
    RoleSpec {
        role: Role::ErrorCorrection,
        stages: &["error-correction"],
        frames_from: Some("frame-sync"),
    },
    RoleSpec {
        role: Role::Packets,
        stages: &["packets"],
        frames_from: None,
    },
    RoleSpec {
        role: Role::Files,
        stages: &["files"],
        frames_from: None,
    },
    RoleSpec {
        role: Role::Images,
        stages: &["files"],
        frames_from: None,
    },
    RoleSpec {
        role: Role::Storage,
        stages: &[],
        frames_from: None,
    },
];

fn stage(id: &str, known: &[(WellKnown, u64)]) -> StageMetrics {
    let mut counters = KnownCounters::default();
    for &(key, value) in known {
        counters.set(key, value);
    }
    StageMetrics {
        stage: id.to_owned(),
        units_in: 1,
        units_out: 1,
        items_in: 180_000_000,
        items_out: 55_000_000,
        items_in_unit: Some("samples"),
        items_out_unit: Some("symbols"),
        units_in_per_second: None,
        units_out_per_second: None,
        items_in_per_second: None,
        items_out_per_second: None,
        batches: 1,
        batch_time_mean: None,
        batch_time_max: None,
        busy: Duration::ZERO,
        busy_percent: None,
        discontinuities: 0,
        resets: 1,
        known: counters,
    }
}

fn metrics() -> PipelineMetrics {
    let stages = vec![
        stage("convert", &[]),
        stage("rate", &[]),
        stage("soft-symbols", &[]),
        stage(
            "frame-sync",
            &[
                (WellKnown::FramesSynchronized, 3394),
                (WellKnown::SyncLosses, 0),
                (WellKnown::SyncSlips, 0),
                (WellKnown::MarkersWithErrors, 2351),
            ],
        ),
        stage("error-correction", &[(WellKnown::DecodingErrors, 3)]),
        stage(
            "packets",
            &[
                (WellKnown::PacketsReceived, 45),
                (WellKnown::PacketsLost, 1),
            ],
        ),
        stage(
            "files",
            &[
                (WellKnown::FilesReconstructed, 45),
                (WellKnown::ImagesReceived, 2),
            ],
        ),
    ];
    PipelineMetrics {
        pipeline: "goes-hrit-reception".to_owned(),
        sequence: 1,
        time: SystemTime::now(),
        interval: Duration::from_secs(1),
        stretch: 1,
        run: Some(RunMetrics {
            number: 1,
            started: SystemTime::now(),
            running: true,
            collected: true,
            window: None,
            input_samples: Some(180_000_000),
            input_samples_per_second: None,
            sample_rate: None,
            processing_ratio: None,
            latency: None,
            time_running: None,
            last_output: None,
            outputs: None,
            discarded: 0,
            stages,
            links: Vec::new(),
        }),
        known: KnownCounters::default(),
        runs: 1,
        recoveries: 0,
        discarded: 0,
        errors: swr_pipeline_errors(),
    }
}

fn swr_pipeline_errors() -> swr_pipeline::ErrorReport {
    swr_pipeline::ErrorReport::default()
}

fn time(iterations: u32, mut f: impl FnMut()) -> f64 {
    let started = Instant::now();
    for _ in 0..iterations {
        f();
    }
    started.elapsed().as_secs_f64() * 1e9 / f64::from(iterations)
}

fn main() {
    let layout = ChainLayout {
        pipeline: "goes-hrit-reception",
        roles: &ROLES,
    };
    let m = metrics();
    let chain = derive_chain(&m, &layout);
    let chains = vec![InstanceChain {
        instance: "goes-east".to_owned(),
        chain: chain.clone(),
    }];
    let message = encode_chains(&chains);
    let frame = ConstellationFrame {
        instance: "goes-east".to_owned(),
        time: SystemTime::now(),
        locked: Some(true),
        mer_db: Some(13.2),
        modulation: "bpsk",
        points: (0..1024)
            .map(|i| Cf32::new(if i % 2 == 0 { -1.0 } else { 1.0 }, 0.1))
            .collect(),
    };
    let constellation = encode_constellation(Some(&frame));
    let n = 200_000;
    let derive = time(n, || {
        std::hint::black_box(derive_chain(std::hint::black_box(&m), &layout));
    });
    let encode = time(n, || {
        std::hint::black_box(encode_chains(std::hint::black_box(&chains)));
    });
    let encode_c = time(n / 10, || {
        std::hint::black_box(encode_constellation(Some(std::hint::black_box(&frame))));
    });
    println!("derive_chain (8 roles):        {derive:>9.0} ns");
    println!(
        "encode pipelines.chain:        {encode:>9.0} ns, {} bytes",
        message.len()
    );
    println!(
        "encode pipelines.constellation: {encode_c:>8.0} ns, {} bytes (1 024 points)",
        constellation.len()
    );
    println!(
        "feed to one client: chain {:.1} KiB/s at 1 Hz, constellation {:.1} KiB/s at 5 Hz",
        message.len() as f64 / 1024.0,
        constellation.len() as f64 * 5.0 / 1024.0
    );
    println!(
        "per second on the server (1 chain read + 5 constellation frames): {:.3} ms",
        (derive + encode + 5.0 * encode_c) / 1e6
    );
}
