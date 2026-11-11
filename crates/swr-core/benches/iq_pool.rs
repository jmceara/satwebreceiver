// SPDX-License-Identifier: GPL-3.0-or-later

//! Benchmark of the block pool: one acquire, write of the metadata, freeze, one clone and the
//! release, on a single thread and with a consumer thread releasing the blocks.
//!
//! Run with `cargo bench -p swr-core --bench iq_pool`. Plain timing loop (no benchmark framework):
//! the result is the mean over many cycles, recorded in `docs/modules/swr-core.md`.

#![allow(clippy::unwrap_used, clippy::print_stdout)]

use std::hint::black_box;
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use swr_core::{BlockPool, Cf32, SharedBlock};

const CYCLES: u32 = 2_000_000;

fn single_thread(pool: &BlockPool<Cf32>) -> f64 {
    let start = Instant::now();
    for sequence in 0..CYCLES {
        let mut block = pool.try_acquire().unwrap();
        block.write().metadata_mut().sequence = u64::from(sequence);
        let shared = block.freeze();
        let consumer = shared.clone();
        drop(shared);
        black_box(consumer.metadata().sequence);
    }
    start.elapsed().as_secs_f64() * 1e9 / f64::from(CYCLES)
}

fn producer_consumer(pool: &BlockPool<Cf32>) -> (f64, u64) {
    let (tx, rx) = mpsc::sync_channel::<SharedBlock<Cf32>>(pool.capacity() / 2);
    let consumer = thread::spawn(move || {
        for block in rx {
            black_box(block.metadata().sequence);
        }
    });
    let start = Instant::now();
    let mut sent = 0;
    while sent < CYCLES {
        let Ok(mut block) = pool.try_acquire() else {
            thread::yield_now();
            continue;
        };
        block.write().metadata_mut().sequence = u64::from(sent);
        tx.send(block.freeze()).unwrap();
        sent += 1;
    }
    drop(tx);
    consumer.join().unwrap();
    let ns = start.elapsed().as_secs_f64() * 1e9 / f64::from(CYCLES);
    (ns, pool.stats().exhausted)
}

fn main() {
    let pool = BlockPool::<Cf32>::new(64, 32_768).unwrap();
    single_thread(&pool);
    println!(
        "iq_pool single thread: {:.1} ns per acquire/write/freeze/clone/release cycle",
        single_thread(&pool)
    );
    let (ns, exhausted) = producer_consumer(&pool);
    println!(
        "iq_pool producer to consumer thread: {ns:.1} ns per block ({exhausted} exhausted attempts)"
    );
}
