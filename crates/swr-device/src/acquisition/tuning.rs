// SPDX-License-Identifier: GPL-3.0-or-later

//! The tuning of a device as the acquisition thread reads it: center frequency and sample rate,
//! written by the device worker after each applied setting, read by the acquisition thread per
//! block with atomic loads only (a sequence lock over atomics: no lock, no `unsafe`).

use std::sync::atomic::{AtomicU64, Ordering, fence};

/// Center frequency and sample rate, with the generation of the change that set them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Tuning {
    /// Incremented on each change of the frequency or of the rate; 0 before the first.
    pub(crate) generation: u64,
    /// Center frequency in hertz; 0 when unknown.
    pub(crate) frequency_hz: u64,
    /// Sample rate in samples per second; 0 when unknown.
    pub(crate) rate: u64,
}

/// One writer (the device worker), any number of readers that never wait for it.
#[derive(Debug, Default)]
pub(crate) struct TuneCell {
    /// Even when stable, odd while the writer changes the values.
    sequence: AtomicU64,
    frequency_hz: AtomicU64,
    rate: AtomicU64,
}

impl TuneCell {
    /// Sets the tuning; a new generation only when a value changed. Single writer.
    pub(crate) fn set(&self, frequency_hz: u64, rate: u64) -> bool {
        if self.frequency_hz.load(Ordering::Relaxed) == frequency_hz
            && self.rate.load(Ordering::Relaxed) == rate
            && self.sequence.load(Ordering::Relaxed) != 0
        {
            return false;
        }
        let sequence = self.sequence.load(Ordering::Relaxed);
        self.sequence.store(sequence + 1, Ordering::Relaxed);
        fence(Ordering::Release);
        self.frequency_hz.store(frequency_hz, Ordering::Relaxed);
        self.rate.store(rate, Ordering::Relaxed);
        self.sequence.store(sequence + 2, Ordering::Release);
        true
    }

    /// The current tuning, consistent (never half of a change). Lock-free; retries only while a
    /// change is being written, which takes a few stores.
    pub(crate) fn read(&self) -> Tuning {
        loop {
            let before = self.sequence.load(Ordering::Acquire);
            if before % 2 == 1 {
                std::hint::spin_loop();
                continue;
            }
            let frequency_hz = self.frequency_hz.load(Ordering::Relaxed);
            let rate = self.rate.load(Ordering::Relaxed);
            fence(Ordering::Acquire);
            if self.sequence.load(Ordering::Relaxed) == before {
                return Tuning {
                    generation: before / 2,
                    frequency_hz,
                    rate,
                };
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::thread;

    use super::*;

    #[test]
    fn a_generation_counts_real_changes_only() {
        let cell = TuneCell::default();
        assert_eq!(cell.read(), Tuning::default());
        assert!(cell.set(1_694_100_000, 3_000_000));
        assert!(!cell.set(1_694_100_000, 3_000_000));
        let first = cell.read();
        assert_eq!(first.generation, 1);
        assert_eq!(first.frequency_hz, 1_694_100_000);
        assert_eq!(first.rate, 3_000_000);
        assert!(cell.set(1_694_200_000, 3_000_000));
        assert_eq!(cell.read().generation, 2);
    }

    #[test]
    fn a_reader_never_sees_half_of_a_change() {
        /// Reads the reader must complete while the writer is still writing.
        const MIN_READS: u64 = 10_000;
        let cell = Arc::new(TuneCell::default());
        let stop = Arc::new(AtomicBool::new(false));
        let reads = Arc::new(AtomicU64::new(0));
        let reader = {
            let cell = Arc::clone(&cell);
            let stop = Arc::clone(&stop);
            let reads = Arc::clone(&reads);
            thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let t = cell.read();
                    // The writer always sets rate = 2 × frequency.
                    assert_eq!(t.rate, t.frequency_hz * 2);
                    reads.fetch_add(1, Ordering::Relaxed);
                }
            })
        };
        // The writer goes on until the reader has really read during the writes, however late the
        // reader thread is scheduled.
        let mut n = 1u64;
        while n < 200_000 || reads.load(Ordering::Relaxed) < MIN_READS {
            cell.set(n, n * 2);
            n += 1;
        }
        stop.store(true, Ordering::Relaxed);
        reader
            .join()
            .unwrap_or_else(|_| panic!("the reader saw half of a change"));
        assert!(reads.load(Ordering::Relaxed) >= MIN_READS);
    }
}
