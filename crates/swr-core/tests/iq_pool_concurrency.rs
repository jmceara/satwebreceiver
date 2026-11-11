// SPDX-License-Identifier: GPL-3.0-or-later

//! Stress test of the block pool: several producers lend blocks to several consumers that share
//! them. No block may be lent twice while held, none may be lost, and every exhaustion is counted.

#![allow(clippy::unwrap_used)]

use std::sync::mpsc;
use std::thread;

use swr_core::{BlockError, BlockPool, Cs16, SharedBlock};

const PRODUCERS: usize = 4;
const CONSUMERS: usize = 3;
const BLOCKS_PER_PRODUCER: u64 = 20_000;
const BLOCK_LEN: usize = 64;

#[test]
fn producers_and_consumers_never_alias_or_lose_a_block() {
    let pool = BlockPool::<Cs16>::new(16, BLOCK_LEN).unwrap();
    let mut senders = Vec::new();
    let mut consumers = Vec::new();
    for _ in 0..CONSUMERS {
        let (tx, rx) = mpsc::sync_channel::<SharedBlock<Cs16>>(4);
        senders.push(tx);
        consumers.push(thread::spawn(move || {
            let mut read = 0u64;
            for block in rx {
                let reader = block.read();
                let tag = reader.metadata().sequence;
                let expected = i16::try_from(tag % 30_000).unwrap();
                assert_eq!(reader.samples().len(), BLOCK_LEN);
                assert!(
                    reader
                        .samples()
                        .iter()
                        .all(|s| s.i == expected && s.q == -expected),
                    "block {tag} was overwritten while shared"
                );
                read += 1;
            }
            read
        }));
    }

    let producers: Vec<_> = (0..PRODUCERS)
        .map(|p| {
            let pool = pool.clone();
            let senders = senders.clone();
            thread::spawn(move || {
                let mut exhausted = 0u64;
                let mut sent = 0u64;
                let mut sequence = p as u64;
                while sent < BLOCKS_PER_PRODUCER {
                    let mut block = match pool.try_acquire() {
                        Ok(block) => block,
                        Err(BlockError::Exhausted) => {
                            exhausted += 1;
                            thread::yield_now();
                            continue;
                        }
                        Err(other) => panic!("unexpected error {other}"),
                    };
                    let value = i16::try_from(sequence % 30_000).unwrap();
                    {
                        let mut writer = block.write();
                        for sample in writer.buffer_mut() {
                            *sample = Cs16 {
                                i: value,
                                q: -value,
                            };
                        }
                        writer.set_len(BLOCK_LEN).unwrap();
                        writer.metadata_mut().sequence = sequence;
                    }
                    let shared = block.freeze();
                    for tx in &senders {
                        tx.send(shared.clone()).unwrap();
                    }
                    drop(shared);
                    sequence += PRODUCERS as u64;
                    sent += 1;
                }
                exhausted
            })
        })
        .collect();
    drop(senders);

    let exhausted: u64 = producers.into_iter().map(|h| h.join().unwrap()).sum();
    let read: Vec<u64> = consumers.into_iter().map(|h| h.join().unwrap()).collect();

    let total = PRODUCERS as u64 * BLOCKS_PER_PRODUCER;
    assert!(read.iter().all(|&r| r == total));
    let stats = pool.stats();
    assert_eq!(stats.acquired, total);
    assert_eq!(stats.exhausted, exhausted);
    assert_eq!(stats.in_use, 0);
    assert!(stats.high_water <= 16);
    assert_eq!(pool.available(), 16);
}

#[test]
fn concurrent_acquirers_never_receive_the_same_block() {
    let pool = BlockPool::<Cs16>::new(70, 1).unwrap();
    let workers: Vec<_> = (0..8)
        .map(|w| {
            let pool = pool.clone();
            thread::spawn(move || {
                for round in 0..5_000u64 {
                    let Ok(mut block) = pool.try_acquire() else {
                        continue;
                    };
                    let tag = w * 10_000 + round;
                    block.write().metadata_mut().sequence = tag;
                    thread::yield_now();
                    assert_eq!(block.write().metadata().sequence, tag);
                }
            })
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
    assert_eq!(pool.stats().in_use, 0);
    assert_eq!(pool.available(), 70);
}
