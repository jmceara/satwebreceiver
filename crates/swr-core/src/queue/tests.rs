// SPDX-License-Identifier: GPL-3.0-or-later

//! Unit and concurrency tests of the bounded queues: capacity, each overflow policy, counters and
//! gap reporting, fan-out isolation, shutdown, blocking pop and multi-thread stress.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::*;
use crate::{BlockPool, Cf32};

fn drain<T>(rx: &mut Receiver<T>) -> Vec<(T, u64)> {
    let mut out = Vec::new();
    while let Ok(r) = rx.try_pop() {
        out.push((r.item, r.lost));
    }
    out
}

#[test]
fn a_zero_capacity_is_refused() {
    assert_eq!(
        bounded::<u32>(0, OverflowPolicy::DropNewest).err(),
        Some(QueueError::InvalidCapacity)
    );
    assert!(fan_out::<u32>(&[]).is_err());
    assert!(
        fan_out::<u32>(&[(4, OverflowPolicy::DropOldest), (0, OverflowPolicy::Reject)]).is_err()
    );
}

#[test]
fn the_capacity_is_never_exceeded() {
    for capacity in [1, 2, 3, 16] {
        for policy in [
            OverflowPolicy::DropNewest,
            OverflowPolicy::DropOldest,
            OverflowPolicy::Reject,
        ] {
            let (mut tx, rx) = bounded(capacity, policy).unwrap();
            for n in 0..100u32 {
                let _ = tx.push(n);
                assert!(rx.stats().len <= capacity);
            }
            let stats = tx.stats();
            assert_eq!(stats.len, capacity);
            assert_eq!(stats.high_water, capacity);
            assert_eq!(stats.offered, 100);
            assert_eq!(stats.lost(), 100 - capacity as u64);
        }
    }
}

#[test]
fn drop_newest_keeps_the_queued_items_and_flags_the_gap_after_them() {
    let (mut tx, mut rx) = bounded(3, OverflowPolicy::DropNewest).unwrap();
    for n in 0..5 {
        let outcome = tx.push(n);
        if n < 3 {
            assert_eq!(outcome, Pushed::Accepted);
        } else {
            assert_eq!(outcome, Pushed::DroppedNewest);
        }
    }
    assert_eq!(drain(&mut rx), vec![(0, 0), (1, 0), (2, 0)]);
    assert_eq!(tx.push(5), Pushed::Accepted);
    // 3 and 4 were lost before 5.
    assert_eq!(drain(&mut rx), vec![(5, 2)]);
    let stats = rx.stats();
    assert_eq!(stats.dropped_newest, 2);
    assert_eq!(stats.dropped_oldest, 0);
    assert_eq!(stats.delivered, 4);
}

#[test]
fn drop_oldest_keeps_the_most_recent_items() {
    let (mut tx, mut rx) = bounded(3, OverflowPolicy::DropOldest).unwrap();
    for n in 0..5 {
        let outcome = tx.push(n);
        assert!(outcome.is_queued());
        assert_eq!(outcome == Pushed::DroppedOldest, n >= 3);
    }
    // 0 and 1 were displaced: 2 carries the gap.
    assert_eq!(drain(&mut rx), vec![(2, 2), (3, 0), (4, 0)]);
    assert_eq!(rx.stats().dropped_oldest, 2);
}

#[test]
fn reject_hands_the_item_back_and_counts_it() {
    let (mut tx, mut rx) = bounded(1, OverflowPolicy::Reject).unwrap();
    assert_eq!(tx.push("a"), Pushed::Accepted);
    assert_eq!(tx.push("b"), Pushed::Rejected("b"));
    assert_eq!(tx.stats().rejected, 1);
    assert_eq!(drain(&mut rx), vec![("a", 0)]);
    // A retry is a new item: the earlier refusal stays reported.
    assert_eq!(tx.push("b"), Pushed::Accepted);
    assert_eq!(drain(&mut rx), vec![("b", 1)]);
}

#[test]
fn pool_blocks_dropped_by_a_queue_return_to_the_pool() {
    let pool = BlockPool::<Cf32>::new(4, 8).unwrap();
    let (mut tx, mut rx) = bounded(2, OverflowPolicy::DropOldest).unwrap();
    for _ in 0..10 {
        let block = pool.try_acquire().unwrap().freeze();
        let _ = tx.push(block);
    }
    assert_eq!(pool.available(), 2);
    assert_eq!(drain(&mut rx).len(), 2);
    assert_eq!(pool.available(), 4);
}

#[test]
fn closing_drains_then_reports_closed() {
    let (mut tx, mut rx) = bounded(4, OverflowPolicy::DropNewest).unwrap();
    tx.push(1);
    tx.push(2);
    tx.close();
    assert!(rx.is_closed());
    assert_eq!(tx.push(3), Pushed::Closed(3));
    assert_eq!(rx.try_pop().unwrap().item, 1);
    assert_eq!(rx.pop_timeout(Duration::from_secs(5)).unwrap().item, 2);
    assert_eq!(rx.try_pop().err(), Some(TryPopError::Closed));
    assert_eq!(
        rx.pop_timeout(Duration::from_secs(5)).err(),
        Some(PopTimeoutError::Closed)
    );
    // Pushes after close are not offers.
    assert_eq!(rx.stats().offered, 2);
}

#[test]
fn dropping_either_end_closes_the_queue() {
    let (tx, mut rx) = bounded::<u8>(2, OverflowPolicy::DropNewest).unwrap();
    drop(tx);
    assert_eq!(rx.try_pop().err(), Some(TryPopError::Closed));
    let (mut tx, rx) = bounded::<u8>(2, OverflowPolicy::DropNewest).unwrap();
    drop(rx);
    assert!(tx.is_closed());
    assert_eq!(tx.push(1), Pushed::Closed(1));
}

#[test]
fn an_empty_queue_times_out() {
    let (_tx, mut rx) = bounded::<u8>(2, OverflowPolicy::DropNewest).unwrap();
    assert_eq!(rx.try_pop().err(), Some(TryPopError::Empty));
    let start = Instant::now();
    assert_eq!(
        rx.pop_timeout(Duration::from_millis(30)).err(),
        Some(PopTimeoutError::Timeout)
    );
    assert!(start.elapsed() >= Duration::from_millis(30));
}

#[test]
fn a_waiting_consumer_is_woken_by_a_push_and_by_a_close() {
    let (mut tx, mut rx) = bounded(4, OverflowPolicy::DropNewest).unwrap();
    let consumer = thread::spawn(move || {
        let first = rx.pop_timeout(Duration::from_secs(10)).map(|r| r.item);
        let second = rx.pop_timeout(Duration::from_secs(10)).map(|r| r.item);
        (first, second, Instant::now())
    });
    thread::sleep(Duration::from_millis(50));
    tx.push(7u32);
    thread::sleep(Duration::from_millis(50));
    let closed_at = Instant::now();
    tx.close();
    let (first, second, ended) = consumer.join().unwrap();
    assert_eq!(first, Ok(7));
    assert_eq!(second, Err(PopTimeoutError::Closed));
    assert!(ended.duration_since(closed_at) < Duration::from_secs(5));
}

#[test]
fn a_consumer_moved_to_another_thread_still_receives() {
    let (mut tx, mut rx) = bounded(4, OverflowPolicy::DropNewest).unwrap();
    assert!(rx.pop_timeout(Duration::from_millis(1)).is_err()); // binds this thread
    let consumer = thread::spawn(move || rx.pop_timeout(Duration::from_secs(10)).map(|r| r.item));
    thread::sleep(Duration::from_millis(20));
    tx.push(3u8);
    assert_eq!(consumer.join().unwrap(), Ok(3));
}

#[test]
fn a_producer_waiting_for_room_is_woken_by_a_pop_and_by_a_close() {
    let (mut tx, mut rx) = bounded(2, OverflowPolicy::Reject).unwrap();
    assert_eq!(tx.wait_room(Duration::from_millis(1)), Room::Available);
    tx.push(1u32);
    tx.push(2u32);
    let start = Instant::now();
    assert_eq!(tx.wait_room(Duration::from_millis(30)), Room::Timeout);
    assert!(start.elapsed() >= Duration::from_millis(30));
    let waiting = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let signal = std::sync::Arc::clone(&waiting);
    let producer = thread::spawn(move || {
        // Wait without a deadline that matters: a pop must wake this thread.
        signal.store(true, std::sync::atomic::Ordering::SeqCst);
        let first = tx.wait_room(Duration::from_secs(10));
        let pushed = tx.push(3);
        let woken_at = Instant::now();
        // Full again: only the close ends this wait.
        let second = tx.wait_room(Duration::from_secs(10));
        (first, pushed, second, woken_at, Instant::now())
    });
    // Conditions, not times: the producer thread is started (and had a moment to block), the pop
    // happens, the producer pushed its item (the queue is full again), and only then the close.
    // On a saturated machine the producer can be scheduled far later than any fixed sleep, and a
    // close that came first would end its first wait.
    while !waiting.load(std::sync::atomic::Ordering::SeqCst) {
        thread::sleep(Duration::from_millis(1));
    }
    thread::sleep(Duration::from_millis(50));
    let popped_at = Instant::now();
    assert_eq!(rx.try_pop().unwrap().item, 1);
    let deadline = Instant::now() + Duration::from_secs(120);
    while rx.stats().len < 2 {
        assert!(Instant::now() < deadline, "the pop never woke the producer");
        thread::sleep(Duration::from_millis(1));
    }
    let closed_at = Instant::now();
    rx.close();
    let (first, pushed, second, woken_at, ended) = producer.join().unwrap();
    assert_eq!(first, Room::Available);
    assert_eq!(pushed, Pushed::Accepted);
    assert_eq!(second, Room::Closed);
    assert!(woken_at.duration_since(popped_at) < Duration::from_secs(5));
    assert!(ended.duration_since(closed_at) < Duration::from_secs(5));
    // Waiting never pushed: nothing was rejected or lost.
    assert_eq!(rx.stats().lost(), 0);
}

#[test]
fn a_producer_waiting_for_room_never_loses_an_item() {
    const ITEMS: u64 = 50_000;
    let (mut tx, mut rx) = bounded::<u64>(4, OverflowPolicy::Reject).unwrap();
    let producer = thread::spawn(move || {
        for n in 0..ITEMS {
            loop {
                match tx.wait_room(Duration::from_secs(10)) {
                    Room::Available => break,
                    Room::Timeout => {}
                    Room::Closed => return,
                }
            }
            assert_eq!(tx.push(n), Pushed::Accepted);
        }
    });
    let mut expected = 0;
    while let Ok(received) = rx.pop_timeout(Duration::from_secs(10)) {
        assert_eq!(received.item, expected);
        assert_eq!(received.lost, 0);
        expected += 1;
        if expected % 997 == 0 {
            // A slow consumer now and then: the producer waits instead of losing.
            thread::sleep(Duration::from_millis(1));
        }
    }
    producer.join().unwrap();
    assert_eq!(expected, ITEMS);
    let stats = rx.stats();
    assert_eq!(stats.lost(), 0);
    assert!(stats.high_water <= 4);
}

#[test]
fn a_slow_fan_out_consumer_only_loses_its_own_items() {
    let (mut tx, mut rxs) = fan_out::<u32>(&[
        (64, OverflowPolicy::DropNewest),
        (2, OverflowPolicy::DropOldest),
    ])
    .unwrap();
    assert_eq!(tx.outputs(), 2);
    for n in 0..50 {
        let outcome = tx.push(&n);
        assert_eq!(outcome.queued, 2);
        assert_eq!(outcome.closed, 0);
        // The fast consumer keeps up.
        assert_eq!(rxs[0].try_pop().unwrap(), Received { item: n, lost: 0 });
    }
    assert_eq!(tx.stats(0).unwrap().lost(), 0);
    assert_eq!(tx.stats(1).unwrap().dropped_oldest, 48);
    assert_eq!(drain(&mut rxs[1]), vec![(48, 48), (49, 0)]);
    assert_eq!(tx.stats(2), None);
}

#[test]
fn a_dropped_fan_out_consumer_is_skipped_and_close_reaches_the_others() {
    let (mut tx, mut rxs) =
        fan_out::<u32>(&[(4, OverflowPolicy::DropNewest), (4, OverflowPolicy::Reject)]).unwrap();
    let second = rxs.pop().unwrap();
    drop(second);
    let outcome = tx.push(&1);
    assert_eq!(
        outcome,
        FanOutPushed {
            queued: 1,
            lost: 0,
            closed: 1
        }
    );
    assert!(!tx.all_closed());
    drop(tx);
    assert_eq!(rxs[0].try_pop().unwrap().item, 1);
    assert_eq!(rxs[0].try_pop().err(), Some(TryPopError::Closed));
}

#[test]
fn stats_report_fill_percent() {
    let (mut tx, _rx) = bounded(4, OverflowPolicy::DropNewest).unwrap();
    assert_eq!(tx.stats().fill_percent(), 0);
    tx.push(1u8);
    assert_eq!(tx.stats().fill_percent(), 25);
    for n in 0..10 {
        tx.push(n);
    }
    assert_eq!(tx.stats().fill_percent(), 100);
    assert_eq!(OverflowPolicy::DropOldest.as_str(), "drop_oldest");
}

/// Producer and consumer on two threads: every offered item is either delivered once, in order, or
/// counted as lost exactly once, for each policy.
#[test]
fn stress_every_item_is_delivered_in_order_or_counted() {
    const ITEMS: u64 = 200_000;
    for policy in [
        OverflowPolicy::DropNewest,
        OverflowPolicy::DropOldest,
        OverflowPolicy::Reject,
    ] {
        let (mut tx, mut rx) = bounded::<u64>(8, policy).unwrap();
        let consumer = thread::spawn(move || {
            let mut delivered = 0u64;
            let mut lost = 0u64;
            let mut newest = None;
            loop {
                match rx.pop_timeout(Duration::from_secs(10)) {
                    Ok(r) => {
                        if let Some(previous) = newest {
                            assert!(r.item > previous);
                            assert_eq!(r.item - previous - 1, r.lost);
                        } else {
                            assert_eq!(r.item, r.lost);
                        }
                        newest = Some(r.item);
                        delivered += 1;
                        lost += r.lost;
                        if delivered.is_multiple_of(1000) {
                            thread::yield_now();
                        }
                    }
                    Err(PopTimeoutError::Closed) => break,
                    Err(PopTimeoutError::Timeout) => panic!("stalled"),
                }
            }
            (delivered, lost, newest)
        });
        for n in 0..ITEMS {
            let _ = tx.push(n);
        }
        let stats = tx.stats();
        drop(tx);
        let (delivered, lost, newest) = consumer.join().unwrap();
        // Items lost after the last delivered one are counted by the queue but not by the reader.
        let tail = ITEMS - 1 - newest.unwrap_or(0);
        assert_eq!(delivered + lost + tail, ITEMS, "{policy:?}");
        assert_eq!(stats.offered, ITEMS);
        assert_eq!(stats.lost(), lost + tail, "{policy:?}");
        assert!(stats.high_water <= 8);
    }
}

#[test]
fn stress_fan_out_consumers_are_independent() {
    const ITEMS: u64 = 100_000;
    let (mut tx, rxs) = fan_out::<u64>(&[
        (1024, OverflowPolicy::DropNewest),
        (4, OverflowPolicy::DropOldest),
        (16, OverflowPolicy::DropNewest),
    ])
    .unwrap();
    let totals = Arc::new([AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)]);
    let consumers: Vec<_> = rxs
        .into_iter()
        .enumerate()
        .map(|(index, mut rx)| {
            let totals = Arc::clone(&totals);
            thread::spawn(move || {
                let mut last = None;
                while let Ok(r) = rx.pop_timeout(Duration::from_secs(10)) {
                    if index == 1 {
                        thread::sleep(Duration::from_micros(50)); // the slow tap
                    }
                    if let Some(previous) = last {
                        assert_eq!(r.item - previous - 1, r.lost);
                    }
                    last = Some(r.item);
                    totals[index].fetch_add(1 + r.lost, Ordering::Relaxed);
                }
                last
            })
        })
        .collect();
    for n in 0..ITEMS {
        tx.push(&n);
        if n.is_multiple_of(64) {
            thread::yield_now();
        }
    }
    let stats: Vec<_> = (0..3).map(|i| tx.stats(i).unwrap()).collect();
    drop(tx);
    for (index, consumer) in consumers.into_iter().enumerate() {
        let last = consumer.join().unwrap().unwrap();
        let tail = ITEMS - 1 - last;
        assert_eq!(totals[index].load(Ordering::Relaxed) + tail, ITEMS);
        assert_eq!(stats[index].offered, ITEMS);
    }
    assert!(stats[1].lost() > 0, "the slow consumer lost items");
}

#[test]
fn dropping_the_receiver_releases_the_queued_items_at_once() {
    let marker = Arc::new(());
    let (mut tx, rx) = bounded::<Arc<()>>(4, OverflowPolicy::DropNewest).unwrap();
    for _ in 0..3 {
        assert!(tx.push(Arc::clone(&marker)).is_queued());
    }
    assert_eq!(Arc::strong_count(&marker), 4);
    drop(rx);
    // The producer still holds its end: the items are released by the receiver's drop.
    assert_eq!(Arc::strong_count(&marker), 1);
    assert!(matches!(tx.push(Arc::clone(&marker)), Pushed::Closed(_)));
}

#[test]
fn a_monitor_reads_the_counters_after_both_ends_are_gone() {
    let (mut tx, rx) = bounded::<u32>(2, OverflowPolicy::DropOldest).unwrap();
    let monitor = tx.monitor();
    let from_rx = rx.monitor();
    for n in 0..5 {
        tx.push(n);
    }
    assert_eq!(monitor.policy(), OverflowPolicy::DropOldest);
    assert!(!monitor.is_closed());
    drop(rx);
    drop(tx);
    assert!(monitor.is_closed());
    let stats = monitor.stats();
    assert_eq!(stats.offered, 5);
    assert_eq!(stats.dropped_oldest, 3);
    assert_eq!(from_rx.clone().stats(), stats);
}
