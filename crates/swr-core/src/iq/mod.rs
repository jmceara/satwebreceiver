// SPDX-License-Identifier: GPL-3.0-or-later

//! Sample path primitives (task 057): complex sample formats, sample blocks with their metadata
//! and the fixed-size block pool. Design and rules: `docs/modules/swr-core.md#sample-blocks-and-block-pool`.

mod block;
mod metadata;
mod pool;
mod sample;

pub use block::IqBlock;
pub use metadata::{BlockError, BlockMetadata};
pub use pool::{BlockPool, BlockReader, BlockWriter, PoolStats, SharedBlock, WritableBlock};
pub use sample::{Cf32, Cs16, Cu8, Sample, SampleFormat};
