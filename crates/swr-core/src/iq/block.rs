// SPDX-License-Identifier: GPL-3.0-or-later

//! A shared sample block of any native format: what the acquisition stage publishes.

use super::metadata::BlockMetadata;
use super::pool::SharedBlock;
use super::sample::{Cf32, Cs16, Cu8, SampleFormat};

/// A [`SharedBlock`] tagged with its sample format. Acquisition publishes the blocks of a device
/// in the native format of its driver (ADR-013); every consumer receives this type and dispatches
/// on the format once per block. Cloning adds a holder of the block, without copying or
/// allocating.
#[derive(Clone, Debug)]
pub enum IqBlock {
    /// Offset-binary 8-bit samples (RTL-SDR).
    Cu8(SharedBlock<Cu8>),
    /// Signed 16-bit samples (Airspy, `PlutoSDR`).
    Cs16(SharedBlock<Cs16>),
    /// 32-bit float samples.
    Cf32(SharedBlock<Cf32>),
}

impl IqBlock {
    /// Format of the samples.
    #[must_use]
    pub fn format(&self) -> SampleFormat {
        match self {
            Self::Cu8(_) => SampleFormat::Cu8,
            Self::Cs16(_) => SampleFormat::Cs16,
            Self::Cf32(_) => SampleFormat::Cf32,
        }
    }

    /// Metadata of the block (a copy).
    #[must_use]
    pub fn metadata(&self) -> BlockMetadata {
        match self {
            Self::Cu8(b) => b.metadata(),
            Self::Cs16(b) => b.metadata(),
            Self::Cf32(b) => b.metadata(),
        }
    }

    /// Number of samples in the block.
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::Cu8(b) => b.len(),
            Self::Cs16(b) => b.len(),
            Self::Cf32(b) => b.len(),
        }
    }

    /// Whether the block holds no sample.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Current number of holders of the block.
    #[must_use]
    pub fn holders(&self) -> usize {
        match self {
            Self::Cu8(b) => b.holders(),
            Self::Cs16(b) => b.holders(),
            Self::Cf32(b) => b.holders(),
        }
    }
}

impl From<SharedBlock<Cu8>> for IqBlock {
    fn from(block: SharedBlock<Cu8>) -> Self {
        Self::Cu8(block)
    }
}

impl From<SharedBlock<Cs16>> for IqBlock {
    fn from(block: SharedBlock<Cs16>) -> Self {
        Self::Cs16(block)
    }
}

impl From<SharedBlock<Cf32>> for IqBlock {
    fn from(block: SharedBlock<Cf32>) -> Self {
        Self::Cf32(block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::BlockPool;

    #[test]
    fn the_tag_matches_the_block_and_clones_add_holders() {
        let pool = BlockPool::<Cs16>::new(2, 8).unwrap_or_else(|_| unreachable!());
        let mut block = pool.try_acquire().unwrap_or_else(|_| unreachable!());
        {
            let mut writer = block.write();
            writer.set_len(5).unwrap_or_else(|_| unreachable!());
            writer.metadata_mut().sequence = 7;
        }
        let iq = IqBlock::from(block.freeze());
        assert_eq!(iq.format(), SampleFormat::Cs16);
        assert_eq!(iq.len(), 5);
        assert!(!iq.is_empty());
        assert_eq!(iq.metadata().sequence, 7);
        let copy = iq.clone();
        assert_eq!(copy.holders(), 2);
        drop((iq, copy));
        assert_eq!(pool.available(), 2);
    }
}
