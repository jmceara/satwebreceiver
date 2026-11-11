// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixed-size pool of sample blocks.
//!
//! Every block and every buffer is allocated by [`BlockPool::new`]. Afterwards:
//!
//! - free blocks are tracked in a bitmap of atomic words: acquiring claims a bit with one
//!   compare-and-swap, releasing sets it back with one `fetch_or`. No lock, no allocation; an empty
//!   pool returns [`BlockError::Exhausted`] and counts it.
//! - a [`WritableBlock`] is the only handle to its block; [`WritableBlock::freeze`] turns it into a
//!   [`SharedBlock`], which only gives read access. Cloning a shared block increments a per-block
//!   holder count (and the reference count of the pool), so it allocates nothing; the holder that
//!   drops the count to zero returns the block.
//! - the samples of a block sit behind a `RwLock`. The handle protocol guarantees it is never
//!   contended (one writer before sharing, readers only after), so taking it is a single atomic
//!   operation on the uncontended path of the standard library, with no system call. It gives safe
//!   shared mutability without `unsafe` code.

use std::fmt;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering, fence};
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

use super::metadata::{BlockError, BlockMetadata};
use super::sample::{Sample, SampleFormat};
use crate::platform::{Parameter, PerformanceProfile};

const WORD_BITS: usize = 64;

/// Statistics of a pool, read from atomic counters: the hook of the processing metrics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoolStats {
    /// Number of blocks of the pool.
    pub capacity: usize,
    /// Samples per block.
    pub block_len: usize,
    /// Blocks currently held by a producer or by consumers.
    pub in_use: usize,
    /// Highest `in_use` value observed since the pool was created.
    pub high_water: usize,
    /// Successful acquisitions since the pool was created.
    pub acquired: u64,
    /// Acquisitions refused because every block was in use.
    pub exhausted: u64,
}

struct BlockData<T> {
    samples: Box<[T]>,
    len: usize,
    metadata: BlockMetadata,
}

struct Slot<T> {
    data: RwLock<BlockData<T>>,
    holders: AtomicUsize,
}

struct Inner<T> {
    slots: Box<[Slot<T>]>,
    free: Box<[AtomicU64]>,
    hint: AtomicUsize,
    block_len: usize,
    in_use: AtomicUsize,
    high_water: AtomicUsize,
    acquired: AtomicU64,
    exhausted: AtomicU64,
}

impl<T> Inner<T> {
    fn claim(&self) -> Option<usize> {
        let words = self.free.len();
        let start = self.hint.load(Ordering::Relaxed) % words;
        for offset in 0..words {
            let word = (start + offset) % words;
            let mut current = self.free[word].load(Ordering::Relaxed);
            while current != 0 {
                let bit = current.trailing_zeros() as usize;
                let mask = 1u64 << bit;
                match self.free[word].compare_exchange_weak(
                    current,
                    current & !mask,
                    Ordering::Acquire,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => {
                        self.hint.store(word, Ordering::Relaxed);
                        return Some(word * WORD_BITS + bit);
                    }
                    Err(actual) => current = actual,
                }
            }
        }
        None
    }

    fn release(&self, index: usize) {
        self.in_use.fetch_sub(1, Ordering::Relaxed);
        self.free[index / WORD_BITS].fetch_or(1u64 << (index % WORD_BITS), Ordering::Release);
    }

    fn write(&self, index: usize) -> RwLockWriteGuard<'_, BlockData<T>> {
        self.slots[index]
            .data
            .write()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn read(&self, index: usize) -> RwLockReadGuard<'_, BlockData<T>> {
        self.slots[index]
            .data
            .read()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// Pool of `block_count` blocks of `block_len` samples of type `T`, all allocated up front.
///
/// Cloning shares the pool. The memory is freed when the pool and every block handle are dropped.
pub struct BlockPool<T: Sample> {
    inner: Arc<Inner<T>>,
}

impl<T: Sample> Clone for BlockPool<T> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<T: Sample> fmt::Debug for BlockPool<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BlockPool")
            .field("format", &T::FORMAT)
            .field("stats", &self.stats())
            .finish()
    }
}

impl<T: Sample> BlockPool<T> {
    /// Allocates every block of the pool. The only allocation the pool ever makes.
    pub fn new(block_count: usize, block_len: usize) -> Result<Self, BlockError> {
        let invalid = BlockError::InvalidSize {
            block_count,
            block_len,
        };
        let bytes = block_count
            .checked_mul(block_len)
            .and_then(|samples| samples.checked_mul(size_of::<T>()));
        if block_count == 0 || block_len == 0 || bytes.is_none_or(|b| isize::try_from(b).is_err()) {
            return Err(invalid);
        }
        let slots = (0..block_count)
            .map(|_| Slot {
                data: RwLock::new(BlockData {
                    samples: vec![T::default(); block_len].into_boxed_slice(),
                    len: 0,
                    metadata: BlockMetadata::default(),
                }),
                holders: AtomicUsize::new(0),
            })
            .collect();
        let free = (0..block_count.div_ceil(WORD_BITS))
            .map(|word| {
                let first = word * WORD_BITS;
                let bits = (block_count - first).min(WORD_BITS);
                AtomicU64::new(if bits == WORD_BITS {
                    u64::MAX
                } else {
                    (1u64 << bits) - 1
                })
            })
            .collect();
        Ok(Self {
            inner: Arc::new(Inner {
                slots,
                free,
                hint: AtomicUsize::new(0),
                block_len,
                in_use: AtomicUsize::new(0),
                high_water: AtomicUsize::new(0),
                acquired: AtomicU64::new(0),
                exhausted: AtomicU64::new(0),
            }),
        })
    }

    /// A pool sized by the performance profile: `poolBlockCount` blocks of `blockSizeSamples`
    /// samples.
    pub fn from_profile(profile: &PerformanceProfile) -> Result<Self, BlockError> {
        Self::new(
            profile.count(Parameter::PoolBlockCount),
            profile.count(Parameter::BlockSizeSamples),
        )
    }

    /// Lends a free block to the producer, without blocking and without allocating. An empty pool
    /// returns [`BlockError::Exhausted`] and increments the `exhausted` counter.
    pub fn try_acquire(&self) -> Result<WritableBlock<T>, BlockError> {
        let Some(index) = self.inner.claim() else {
            self.inner.exhausted.fetch_add(1, Ordering::Relaxed);
            return Err(BlockError::Exhausted);
        };
        let in_use = self.inner.in_use.fetch_add(1, Ordering::Relaxed) + 1;
        self.inner.high_water.fetch_max(in_use, Ordering::Relaxed);
        self.inner.acquired.fetch_add(1, Ordering::Relaxed);
        let mut block = WritableBlock {
            pool: Some(Arc::clone(&self.inner)),
            index,
        };
        let mut data = block.write();
        data.data.len = 0;
        data.data.metadata = BlockMetadata::default();
        drop(data);
        Ok(block)
    }

    /// Number of blocks of the pool.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.inner.slots.len()
    }

    /// Samples per block.
    #[must_use]
    pub fn block_len(&self) -> usize {
        self.inner.block_len
    }

    /// Blocks not held by anyone.
    #[must_use]
    pub fn available(&self) -> usize {
        self.inner
            .free
            .iter()
            .map(|word| word.load(Ordering::Relaxed).count_ones() as usize)
            .sum()
    }

    /// Current statistics. Each counter is read atomically; the set is not a single snapshot.
    #[must_use]
    pub fn stats(&self) -> PoolStats {
        PoolStats {
            capacity: self.capacity(),
            block_len: self.inner.block_len,
            in_use: self.inner.in_use.load(Ordering::Relaxed),
            high_water: self.inner.high_water.load(Ordering::Relaxed),
            acquired: self.inner.acquired.load(Ordering::Relaxed),
            exhausted: self.inner.exhausted.load(Ordering::Relaxed),
        }
    }
}

/// A block lent to its producer: the only handle to it, with write access. Dropping it returns the
/// block to the pool; [`freeze`](Self::freeze) shares it with consumers.
pub struct WritableBlock<T: Sample> {
    // `None` only after `freeze` moved the reference into the shared block.
    pool: Option<Arc<Inner<T>>>,
    index: usize,
}

impl<T: Sample> WritableBlock<T> {
    fn inner(&self) -> &Inner<T> {
        match &self.pool {
            Some(inner) => inner,
            None => unreachable!("a writable block holds its pool until it is consumed"),
        }
    }

    /// Write access to the samples and metadata.
    pub fn write(&mut self) -> BlockWriter<'_, T> {
        BlockWriter {
            data: self.inner().write(self.index),
        }
    }

    /// Capacity of the block in samples.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.inner().block_len
    }

    /// Format of the samples.
    #[must_use]
    pub fn format(&self) -> SampleFormat {
        T::FORMAT
    }

    /// Ends the write phase: the block can now be read by any number of consumers and returns to
    /// the pool when the last of them drops it.
    #[must_use]
    pub fn freeze(mut self) -> SharedBlock<T> {
        let Some(pool) = self.pool.take() else {
            unreachable!("a writable block holds its pool until it is consumed")
        };
        pool.slots[self.index].holders.store(1, Ordering::Relaxed);
        SharedBlock {
            pool,
            index: self.index,
        }
    }
}

impl<T: Sample> Drop for WritableBlock<T> {
    fn drop(&mut self) {
        if let Some(pool) = self.pool.take() {
            pool.release(self.index);
        }
    }
}

impl<T: Sample> fmt::Debug for WritableBlock<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WritableBlock")
            .field("format", &T::FORMAT)
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

/// Write access to a block, borrowed from its [`WritableBlock`].
pub struct BlockWriter<'a, T> {
    data: RwLockWriteGuard<'a, BlockData<T>>,
}

impl<T: Sample> BlockWriter<'_, T> {
    /// The whole buffer (capacity samples), to be filled before [`set_len`](Self::set_len).
    pub fn buffer_mut(&mut self) -> &mut [T] {
        &mut self.data.samples
    }

    /// Sets the number of valid samples.
    pub fn set_len(&mut self, len: usize) -> Result<(), BlockError> {
        let capacity = self.data.samples.len();
        if len > capacity {
            return Err(BlockError::LengthExceedsCapacity { len, capacity });
        }
        self.data.len = len;
        Ok(())
    }

    /// Copies `samples` to the start of the buffer and sets the length to their count.
    pub fn copy_from(&mut self, samples: &[T]) -> Result<(), BlockError> {
        let capacity = self.data.samples.len();
        let Some(target) = self.data.samples.get_mut(..samples.len()) else {
            return Err(BlockError::LengthExceedsCapacity {
                len: samples.len(),
                capacity,
            });
        };
        target.copy_from_slice(samples);
        self.data.len = samples.len();
        Ok(())
    }

    /// The valid samples.
    #[must_use]
    pub fn samples(&self) -> &[T] {
        &self.data.samples[..self.data.len]
    }

    /// Metadata of the block.
    #[must_use]
    pub fn metadata(&self) -> &BlockMetadata {
        &self.data.metadata
    }

    /// Mutable metadata of the block.
    pub fn metadata_mut(&mut self) -> &mut BlockMetadata {
        &mut self.data.metadata
    }
}

/// A block shared read-only between consumers. Cloning is cheap and allocates nothing; the block
/// returns to the pool when the last clone is dropped.
pub struct SharedBlock<T: Sample> {
    pool: Arc<Inner<T>>,
    index: usize,
}

impl<T: Sample> SharedBlock<T> {
    /// Read access to the samples and metadata.
    #[must_use]
    pub fn read(&self) -> BlockReader<'_, T> {
        BlockReader {
            data: self.pool.read(self.index),
        }
    }

    /// Copy of the metadata.
    #[must_use]
    pub fn metadata(&self) -> BlockMetadata {
        self.read().data.metadata
    }

    /// Number of valid samples.
    #[must_use]
    pub fn len(&self) -> usize {
        self.read().data.len
    }

    /// The block holds no sample.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Format of the samples.
    #[must_use]
    pub fn format(&self) -> SampleFormat {
        T::FORMAT
    }

    /// Number of handles currently sharing this block.
    #[must_use]
    pub fn holders(&self) -> usize {
        self.pool.slots[self.index].holders.load(Ordering::Relaxed)
    }
}

impl<T: Sample> Clone for SharedBlock<T> {
    fn clone(&self) -> Self {
        self.pool.slots[self.index]
            .holders
            .fetch_add(1, Ordering::Relaxed);
        Self {
            pool: Arc::clone(&self.pool),
            index: self.index,
        }
    }
}

impl<T: Sample> Drop for SharedBlock<T> {
    fn drop(&mut self) {
        if self.pool.slots[self.index]
            .holders
            .fetch_sub(1, Ordering::Release)
            == 1
        {
            // Every other holder's reads happen before the block is lent again.
            fence(Ordering::Acquire);
            self.pool.release(self.index);
        }
    }
}

impl<T: Sample> fmt::Debug for SharedBlock<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedBlock")
            .field("format", &T::FORMAT)
            .field("index", &self.index)
            .field("holders", &self.holders())
            .finish_non_exhaustive()
    }
}

/// Read access to a shared block.
pub struct BlockReader<'a, T> {
    data: RwLockReadGuard<'a, BlockData<T>>,
}

impl<T: Sample> BlockReader<'_, T> {
    /// The valid samples.
    #[must_use]
    pub fn samples(&self) -> &[T] {
        &self.data.samples[..self.data.len]
    }

    /// Metadata of the block.
    #[must_use]
    pub fn metadata(&self) -> &BlockMetadata {
        &self.data.metadata
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::iq::{Cf32, Cu8};

    #[test]
    fn rejects_unusable_sizes() {
        assert!(BlockPool::<Cf32>::new(0, 16).is_err());
        assert!(BlockPool::<Cf32>::new(4, 0).is_err());
        assert_eq!(
            BlockPool::<Cf32>::new(usize::MAX, 2).err(),
            Some(BlockError::InvalidSize {
                block_count: usize::MAX,
                block_len: 2
            })
        );
    }

    #[test]
    fn acquire_and_release_cycles_keep_every_block() {
        let pool = BlockPool::<Cu8>::new(3, 8).unwrap();
        for _ in 0..100 {
            let a = pool.try_acquire().unwrap();
            let b = pool.try_acquire().unwrap();
            assert_ne!(a.index, b.index);
            assert_eq!(pool.available(), 1);
            drop(a);
            drop(b.freeze());
        }
        let stats = pool.stats();
        assert_eq!(stats.in_use, 0);
        assert_eq!(stats.acquired, 200);
        assert_eq!(stats.high_water, 2);
        assert_eq!(pool.available(), 3);
    }

    #[test]
    fn exhaustion_is_an_error_and_is_counted() {
        let pool = BlockPool::<Cf32>::new(2, 4).unwrap();
        let held = [pool.try_acquire().unwrap(), pool.try_acquire().unwrap()];
        assert_eq!(pool.try_acquire().err(), Some(BlockError::Exhausted));
        assert_eq!(pool.try_acquire().err(), Some(BlockError::Exhausted));
        assert_eq!(pool.stats().exhausted, 2);
        assert_eq!(pool.stats().in_use, 2);
        drop(held);
        assert!(pool.try_acquire().is_ok());
    }

    #[test]
    fn pools_larger_than_one_word_use_every_block() {
        let pool = BlockPool::<Cu8>::new(130, 1).unwrap();
        let held: Vec<_> = (0..130).map(|_| pool.try_acquire().unwrap()).collect();
        let mut indexes: Vec<_> = held.iter().map(|b| b.index).collect();
        indexes.sort_unstable();
        indexes.dedup();
        assert_eq!(indexes.len(), 130);
        assert!(pool.try_acquire().is_err());
    }

    #[test]
    fn written_samples_and_metadata_are_read_by_every_consumer() {
        let pool = BlockPool::<Cf32>::new(2, 4).unwrap();
        let mut block = pool.try_acquire().unwrap();
        {
            let mut writer = block.write();
            writer
                .copy_from(&[Cf32::new(1.0, -1.0), Cf32::new(0.5, 0.25)])
                .unwrap();
            writer.metadata_mut().sequence = 7;
            writer.metadata_mut().discontinuity = true;
        }
        let shared = block.freeze();
        let other = shared.clone();
        assert_eq!(shared.holders(), 2);
        assert_eq!(other.len(), 2);
        assert_eq!(other.read().samples()[1], Cf32::new(0.5, 0.25));
        assert_eq!(shared.metadata().sequence, 7);
        assert!(shared.metadata().discontinuity);
    }

    #[test]
    fn a_shared_block_returns_once_when_the_last_holder_drops_it() {
        let pool = BlockPool::<Cu8>::new(1, 4).unwrap();
        let shared = pool.try_acquire().unwrap().freeze();
        let clones: Vec<_> = (0..5).map(|_| shared.clone()).collect();
        drop(shared);
        assert_eq!(pool.available(), 0);
        drop(clones);
        assert_eq!(pool.available(), 1);
        assert_eq!(pool.stats().in_use, 0);
    }

    #[test]
    fn a_reacquired_block_starts_empty() {
        let pool = BlockPool::<Cu8>::new(1, 4).unwrap();
        let mut block = pool.try_acquire().unwrap();
        block.write().copy_from(&[Cu8 { i: 1, q: 2 }]).unwrap();
        block.write().metadata_mut().sequence = 3;
        drop(block.freeze());
        let mut again = pool.try_acquire().unwrap();
        assert_eq!(again.write().samples(), &[]);
        assert_eq!(again.write().metadata().sequence, 0);
    }

    #[test]
    fn lengths_beyond_capacity_are_refused() {
        let pool = BlockPool::<Cu8>::new(1, 2).unwrap();
        let mut block = pool.try_acquire().unwrap();
        let mut writer = block.write();
        assert_eq!(
            writer.set_len(3),
            Err(BlockError::LengthExceedsCapacity {
                len: 3,
                capacity: 2
            })
        );
        assert!(writer.copy_from(&[Cu8::default(); 3]).is_err());
        assert_eq!(writer.buffer_mut().len(), 2);
        assert!(writer.set_len(2).is_ok());
    }

    #[test]
    fn the_profile_sizes_the_pool() {
        let profile = PerformanceProfile::catalog(
            crate::ProfileId::RaspberryPi3,
            crate::SelectionReason::Board,
            Some(4),
        );
        let pool = BlockPool::<Cf32>::from_profile(&profile).unwrap();
        assert_eq!(pool.capacity(), 32);
        assert_eq!(pool.block_len(), 16_384);
    }
}
