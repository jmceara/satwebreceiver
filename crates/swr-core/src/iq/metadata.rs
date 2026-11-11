// SPDX-License-Identifier: GPL-3.0-or-later

//! Metadata of a sample block and the errors of the block pool.

use std::fmt;
use std::time::{Instant, SystemTime};

/// Description of the samples of one block. Plain data, copied without allocation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BlockMetadata {
    /// Sequence number of the block in its stream, incremented by the producer per block,
    /// including the blocks it had to drop.
    pub sequence: u64,
    /// Sample rate in samples per second.
    pub sample_rate_hz: f64,
    /// Center frequency in hertz.
    pub center_frequency_hz: u64,
    /// Monotonic time of the first sample, when the producer knows it.
    pub monotonic_time: Option<Instant>,
    /// Wall-clock time of the first sample, when the producer knows it.
    pub wall_time: Option<SystemTime>,
    /// Samples were lost between the previous delivered block and this one.
    pub discontinuity: bool,
}

/// Errors of the block pool and its blocks. None of them allocates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockError {
    /// The pool size is not usable: zero blocks, zero samples per block or more memory than the
    /// address space allows.
    InvalidSize {
        /// Requested block count.
        block_count: usize,
        /// Requested samples per block.
        block_len: usize,
    },
    /// Every block is in use. Counted in the pool statistics; nothing is allocated instead.
    Exhausted,
    /// A sample count larger than the capacity of the block.
    LengthExceedsCapacity {
        /// Requested sample count.
        len: usize,
        /// Capacity of the block.
        capacity: usize,
    },
}

impl fmt::Display for BlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSize {
                block_count,
                block_len,
            } => write!(
                f,
                "invalid block pool size: {block_count} blocks of {block_len} samples"
            ),
            Self::Exhausted => f.write_str("the block pool is exhausted"),
            Self::LengthExceedsCapacity { len, capacity } => {
                write!(f, "{len} samples exceed the block capacity of {capacity}")
            }
        }
    }
}

impl std::error::Error for BlockError {}
