// SPDX-License-Identifier: GPL-3.0-or-later

//! Benchmark of the per-batch overhead of the execution engine: blocks through chains of
//! pass-through stages that share the block (no signal processing), merged on one thread or one
//! thread per stage, fed as fast as the pipeline takes them.
//!
//! Each case runs with the metrics collection off and on (task 073).
//!
//! Run with `cargo bench -p swr-pipeline --bench execution`. Plain timing loop (no benchmark
//! framework); results recorded in `docs/modules/swr-pipeline.md#execution-control`.

#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::panic
)]

#[path = "../tests/support/mod.rs"]
mod support;

use std::time::{Duration, Instant};

use swr_core::{Room, ThreadManager};
use swr_pipeline::{
    Command, ExecutionPlan, MetricsPolicy, Pipeline, PipelineIo, Placement, PlacementPolicy,
    StageRegistry, StageValues, SupervisorOptions,
};
use swr_plugin::DataKind;
use swr_plugin::testing::PassThrough;

use support::{BLOCK, Events, Feed, TestFactory, chain, instance, platform};

const BLOCKS: u64 = 200_000;

fn run(stages: usize, placement: Placement, metrics: bool) {
    let mut registry = StageRegistry::new();
    registry
        .register(TestFactory::new("test.pass_through", || {
            Box::new(PassThrough::new(DataKind::Iq, BLOCK))
        }))
        .unwrap();
    let ids: Vec<String> = (0..stages).map(|n| format!("s{n}")).collect();
    let steps: Vec<support::Step<'_>> = ids
        .iter()
        .map(|id| {
            (
                id.as_str(),
                "test.pass_through",
                DataKind::Iq,
                DataKind::Iq,
                Some(32),
            )
        })
        .collect();
    let graph = chain(&steps, false);
    let feed = Feed::new(256);
    let events = Events::default();
    let threads = ThreadManager::new();
    let policy = PlacementPolicy {
        placement,
        max_units: stages,
    };
    let pipeline = Pipeline::spawn_with(
        instance(&graph, &registry, &StageValues::new()),
        ExecutionPlan::new(&graph, platform().profile(), policy),
        PipelineIo {
            source: feed.opener(64, 0, false),
            sink: None,
            observer: Some(events.observer()),
        },
        &threads,
        SupervisorOptions {
            metrics: MetricsPolicy {
                enabled: metrics,
                ..MetricsPolicy::default()
            },
            ..SupervisorOptions::default()
        },
    )
    .unwrap();
    pipeline
        .controller()
        .execute_blocking(Command::Start, Duration::from_secs(60))
        .unwrap();
    let mut sender = feed.sender.lock().unwrap().take().unwrap();
    let start = Instant::now();
    let mut n = 0;
    while n < BLOCKS {
        assert_eq!(
            sender.wait_room(Duration::from_secs(10)),
            Room::Available,
            "the pipeline stopped taking blocks"
        );
        let Some(block) = feed.block(n) else {
            std::thread::yield_now();
            continue;
        };
        assert!(sender.push(block).is_queued());
        n += 1;
    }
    drop(sender);
    let _ = events.wait_ended(1);
    let seconds = start.elapsed().as_secs_f64();
    println!(
        "{stages} stage(s), {:<13}, metrics {:<3}: {:.0} ns per block ({:.0} ns per block and stage)",
        placement.as_str(),
        if metrics { "on" } else { "off" },
        seconds * 1e9 / BLOCKS as f64,
        seconds * 1e9 / (BLOCKS as f64 * stages as f64),
    );
    pipeline.shutdown(Duration::from_secs(10)).unwrap();
}

/// The same feeding into a queue drained by a bare thread: what the engine's numbers include
/// besides the engine.
fn baseline() {
    let feed = Feed::new(256);
    let mut opener = feed.opener(64, 0, false);
    let mut queue = opener().unwrap();
    let consumer = std::thread::spawn(move || {
        let mut count = 0u64;
        while let Ok(r) = queue.pop_timeout(Duration::from_secs(10)) {
            std::hint::black_box(r.item.metadata().sequence);
            count += 1;
        }
        count
    });
    let mut sender = feed.sender.lock().unwrap().take().unwrap();
    let start = Instant::now();
    let mut n = 0;
    while n < BLOCKS {
        assert_eq!(
            sender.wait_room(Duration::from_secs(10)),
            Room::Available,
            "the consumer stopped"
        );
        let Some(block) = feed.block(n) else {
            std::thread::yield_now();
            continue;
        };
        assert!(sender.push(block).is_queued());
        n += 1;
    }
    drop(sender);
    assert_eq!(consumer.join().unwrap(), BLOCKS);
    println!(
        "baseline (feeder + bare consumer): {:.0} ns per block",
        start.elapsed().as_secs_f64() * 1e9 / BLOCKS as f64
    );
}

fn main() {
    println!("{BLOCKS} blocks of {BLOCK} cs16 samples (block writing by the feeder included)");
    baseline();
    for metrics in [false, true] {
        run(1, Placement::Merged, metrics);
        run(4, Placement::Merged, metrics);
        run(4, Placement::PerStage, metrics);
    }
}
