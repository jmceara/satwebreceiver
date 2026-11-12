// SPDX-License-Identifier: GPL-3.0-or-later

//! Benchmark of the bounded queues: push and pop on one thread, and pool blocks from a producer
//! thread to a consumer thread blocked in `pop_timeout`, for each overflow policy.
//!
//! Run with `cargo bench -p swr-core --bench queue`. Plain timing loop (no benchmark framework);
//! results recorded in `docs/modules/swr-core.md#bounded-queues`.

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::cast_precision_loss)]

use std::hint::black_box;
use std::thread;
use std::time::{Duration, Instant};

use swr_core::{BlockPool, Cf32, OverflowPolicy, SharedBlock, bounded};

const ITEMS: u64 = 2_000_000;

fn single_thread() {
    let (mut tx, mut rx) = bounded::<u64>(64, OverflowPolicy::DropNewest).unwrap();
    let start = Instant::now();
    for n in 0..ITEMS {
        tx.push(n);
        black_box(rx.try_pop().unwrap().item);
    }
    let ns = start.elapsed().as_secs_f64() * 1e9 / ITEMS as f64;
    println!("one thread, push + pop: {ns:.1} ns per item");
}

fn two_threads(policy: OverflowPolicy) {
    let pool = BlockPool::<Cf32>::new(64, 1024).unwrap();
    let (mut tx, mut rx) = bounded::<SharedBlock<Cf32>>(32, policy).unwrap();
    let consumer = thread::spawn(move || {
        let mut received = 0u64;
        let mut lost = 0u64;
        while let Ok(r) = rx.pop_timeout(Duration::from_secs(5)) {
            black_box(r.item.metadata().sequence);
            received += 1;
            lost += r.lost;
        }
        (received, lost)
    });
    let start = Instant::now();
    let mut exhausted = 0u64;
    for _ in 0..ITEMS {
        match pool.try_acquire() {
            Ok(block) => {
                let _ = tx.push(block.freeze());
            }
            Err(_) => exhausted += 1,
        }
    }
    let seconds = start.elapsed().as_secs_f64();
    let stats = tx.stats();
    drop(tx);
    let (received, lost) = consumer.join().unwrap();
    println!(
        "two threads, {:<11}: {:.1} ns per offered block; delivered {received}, lost {lost} (queue {}), pool exhausted {exhausted}",
        policy.as_str(),
        seconds * 1e9 / ITEMS as f64,
        stats.lost()
    );
}

fn main() {
    single_thread();
    for policy in [
        OverflowPolicy::DropNewest,
        OverflowPolicy::DropOldest,
        OverflowPolicy::Reject,
    ] {
        two_threads(policy);
    }
}
