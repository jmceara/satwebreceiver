// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded single-producer, single-consumer ring of pool blocks, shared by the native drivers whose
//! library hands samples to a callback (Airspy, RTL-SDR), by the network transport (`net/`), whose
//! reader thread decodes the bytes of the socket into it, and by the `SoapySDR` driver, whose thread
//! reads the library.
//!
//! The producer (the library callback, acquisition context) takes a block of a pre-allocated
//! `swr_core::BlockPool`, copies the samples into it and queues it; it never blocks and never
//! allocates. The queue is a ring of slots as long as the pool: a slot is written only by the
//! producer and taken only by the reader, each slot behind a mutex that the protocol never lets two
//! parties hold at once (the same argument as the block pool's own locks), so taking it is one
//! uncontended atomic operation and the ring needs no code outside the safe subset of Rust.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use swr_core::{BlockPool, Sample, SharedBlock};

/// A queued block and the samples lost just before it.
pub(crate) struct Queued<T: Sample> {
    pub(crate) block: SharedBlock<T>,
    pub(crate) lost_before: u64,
}

/// Bounded single-producer, single-consumer ring of pool blocks.
pub(crate) struct Ring<T: Sample> {
    pool: BlockPool<T>,
    slots: Box<[Mutex<Option<Queued<T>>>]>,
    /// Blocks queued since the start (written by the producer only).
    head: AtomicU64,
    /// Blocks taken since the start (written by the reader only).
    tail: AtomicU64,
}

impl<T: Sample> Ring<T> {
    /// A ring of `blocks` blocks of `block_len` samples; `None` when the pool cannot be allocated.
    pub(crate) fn new(blocks: usize, block_len: usize) -> Option<Self> {
        let pool = BlockPool::new(blocks, block_len).ok()?;
        let slots = (0..blocks).map(|_| Mutex::new(None)).collect();
        Some(Self {
            pool,
            slots,
            head: AtomicU64::new(0),
            tail: AtomicU64::new(0),
        })
    }

    fn slot(&self, position: u64) -> &Mutex<Option<Queued<T>>> {
        #[allow(clippy::cast_possible_truncation)] // the remainder is below the slot count
        let index = (position % self.slots.len() as u64) as usize;
        &self.slots[index]
    }

    /// Producer: copies `samples` into one block and queues it. `false` when no block is free.
    ///
    /// A free block means at most `capacity - 1` blocks are queued, so the slot at `head` was
    /// already taken by the reader, which released its lock before it returned that block.
    #[cfg_attr(
        not(any(feature = "driver-airspy", feature = "driver-rtlsdr", test)),
        allow(dead_code)
    )]
    pub(crate) fn push(&self, samples: &[T], lost_before: u64, received_at: Instant) -> bool {
        let Ok(mut block) = self.pool.try_acquire() else {
            return false;
        };
        {
            let mut writer = block.write();
            if writer.copy_from(samples).is_err() {
                return false;
            }
            let metadata = writer.metadata_mut();
            metadata.discontinuity = lost_before > 0;
            metadata.monotonic_time = Some(received_at);
        }
        self.queue(block.freeze(), lost_before);
        true
    }

    /// Producer: fills one block in place and queues it. `fill` writes samples at the start of the
    /// block's whole buffer and returns their count (at most the buffer length); it is not called
    /// when no block is free. `false` when no block is free or `fill` wrote nothing. Used by the
    /// network transport, which decodes bytes straight into the block (task 279), and by the
    /// `SoapySDR` driver, whose losses may have no sample count (task 161). The block is a
    /// discontinuity when discontinuity is set or samples were lost before it.
    #[cfg_attr(
        not(any(feature = "driver-soapysdr", feature = "test-support", test)),
        allow(dead_code)
    )]
    pub(crate) fn push_with(
        &self,
        lost_before: u64,
        discontinuity: bool,
        received_at: Instant,
        fill: impl FnOnce(&mut [T]) -> usize,
    ) -> bool {
        let Ok(mut block) = self.pool.try_acquire() else {
            return false;
        };
        {
            let mut writer = block.write();
            let written = fill(writer.buffer_mut());
            if written == 0 || writer.set_len(written).is_err() {
                return false;
            }
            let metadata = writer.metadata_mut();
            metadata.discontinuity = discontinuity || lost_before > 0;
            metadata.monotonic_time = Some(received_at);
        }
        self.queue(block.freeze(), lost_before);
        true
    }

    fn queue(&self, block: SharedBlock<T>, lost_before: u64) {
        let head = self.head.load(Ordering::Relaxed);
        *self
            .slot(head)
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Queued { block, lost_before });
        self.head.store(head + 1, Ordering::Release);
    }

    /// Reader: the oldest queued block, if any.
    pub(crate) fn pop(&self) -> Option<Queued<T>> {
        let tail = self.tail.load(Ordering::Relaxed);
        if tail == self.head.load(Ordering::Acquire) {
            return None;
        }
        let queued = self
            .slot(tail)
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        self.tail.store(tail + 1, Ordering::Release);
        queued
    }

    /// Samples per block.
    #[cfg_attr(
        not(any(
            feature = "driver-airspy",
            feature = "driver-rtlsdr",
            feature = "driver-soapysdr",
            test
        )),
        allow(dead_code)
    )]
    pub(crate) fn block_len(&self) -> usize {
        self.pool.block_len()
    }
}

#[cfg(test)]
mod tests {
    use swr_core::Cu8;

    use super::*;

    fn samples(value: u8, len: usize) -> Vec<Cu8> {
        vec![Cu8 { i: value, q: value }; len]
    }

    #[test]
    fn blocks_come_out_in_order_and_a_full_ring_refuses() {
        let ring = Ring::<Cu8>::new(2, 4).unwrap();
        let now = Instant::now();
        assert!(ring.push(&samples(1, 4), 0, now));
        assert!(ring.push(&samples(2, 3), 5, now));
        assert!(!ring.push(&samples(3, 4), 0, now), "no free block");
        let first = ring.pop().unwrap();
        assert_eq!(first.block.read().samples()[0].i, 1);
        assert_eq!(first.lost_before, 0);
        drop(first);
        let second = ring.pop().unwrap();
        assert_eq!(second.block.len(), 3);
        assert_eq!(second.lost_before, 5);
        assert!(second.block.metadata().discontinuity);
        assert!(ring.pop().is_none());
        drop(second);
        // The blocks went back to the pool: the ring takes two more.
        assert!(ring.push(&samples(4, 4), 0, now));
        assert!(ring.push(&samples(5, 4), 0, now));
        assert_eq!(ring.block_len(), 4);
    }

    #[test]
    fn a_block_filled_in_place_is_queued_with_its_length() {
        let ring = Ring::<Cu8>::new(1, 4).unwrap();
        let now = Instant::now();
        assert!(!ring.push_with(0, false, now, |_| 0), "nothing written");
        assert!(ring.push_with(3, false, now, |buffer| {
            assert_eq!(buffer.len(), 4);
            buffer[0] = Cu8 { i: 7, q: 8 };
            1
        }));
        assert!(
            !ring.push_with(0, true, now, |_| unreachable!("no free block")),
            "a full ring does not call the filler"
        );
        let queued = ring.pop().unwrap();
        assert_eq!(queued.block.len(), 1);
        assert_eq!(queued.lost_before, 3);
        assert_eq!(queued.block.read().samples()[0].q, 8);
    }

    #[test]
    fn a_transfer_longer_than_a_block_is_refused() {
        let ring = Ring::<Cu8>::new(1, 2).unwrap();
        assert!(!ring.push(&samples(1, 3), 0, Instant::now()));
        assert!(ring.pop().is_none());
    }
}
