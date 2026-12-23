// SPDX-License-Identifier: GPL-3.0-or-later

//! Physical layer receiver of DVB-S2 (task 372): samples of a carrier to the soft bits of its
//! frames, after ETSI EN 302 307-1 V1.4.1 clauses 5.4 to 5.6.
//!
//! The codes of this standard work at noise levels at which a loop that follows the decided
//! symbols slips, so nothing here decides a symbol: the coarse frequency comes from the spectrum
//! ([`coarse`]), the timing from a detector that ignores the carrier ([`timing`]), and the frames,
//! the frequency and the phase from the symbols the standard makes known, the header and the
//! pilots ([`sync`]).
//!
//! Soft bits are given for QPSK frames of 64 800 bits with pilots; every other mode is recognized
//! from its header, followed and reported by name. A coded 0 is positive.

mod coarse;
mod physical;
mod sync;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
mod tests;
mod timing;

pub use physical::Header;
pub use sync::SOFT_BITS;

use rustfft::num_complex::Complex32;
use swr_core::Cf32;

use crate::DspError;
use crate::freq::Mixer;
use coarse::CoarseFrequency;
use sync::{FrameSync, SyncEvent};
use timing::SymbolTiming;

/// Samples processed at once, whatever the caller gives: the result does not depend on how the
/// samples are divided between calls.
const BLOCK: usize = 1024;
/// Symbols without a header after which the coarse frequency is measured again: more than three
/// of the longest frames.
const SEARCH_SYMBOLS: u64 = 110_000;
/// Residual offset, as a fraction of the symbol rate, at which the coarse frequency is measured
/// again: the matched filter would start to cut the signal.
const MAX_RESIDUAL: f64 = 0.04;

/// Parameters of a [`Receiver`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReceiverConfig {
    /// Samples per second.
    pub sample_rate: f64,
    /// Symbols per second.
    pub symbol_rate: f64,
    /// Roll-off of the pulse: 0.20, 0.25 or 0.35 in the standard.
    pub roll_off: f64,
    /// Largest carrier offset looked for, hertz to each side.
    pub max_offset_hz: f64,
}

/// The soft bits of a frame and what was measured with them.
#[derive(Clone, Copy, Debug)]
pub struct SoftFrame<'a> {
    /// What the header says.
    pub header: Header,
    /// Its [`SOFT_BITS`] bits.
    pub soft: &'a [i8],
    /// Whether it does not follow the frame given before: frames were lost, or it is the first.
    pub after_gap: bool,
    /// Signal to noise ratio per symbol measured on the header and the pilots, dB.
    pub es_n0_db: f32,
}

/// State of the reception.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiverState {
    /// Looking for frame headers.
    Searching,
    /// Following the frames; the carrier frequency is not known well enough yet.
    Settling,
    /// Following the frames and giving their soft bits.
    Locked,
    /// Following the frames of a mode for which no soft bits are given.
    Unsupported,
}

/// What the receiver knows about the signal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReceiverStatus {
    /// State of the reception.
    pub state: ReceiverState,
    /// Header of the last frame; `None` while searching.
    pub header: Option<Header>,
    /// The spectrum arrives inverted (a converter with its oscillator above the signal).
    pub inverted: bool,
    /// Offset of the carrier in the samples given, hertz (an estimate); `None` while searching.
    pub carrier_offset_hz: Option<f64>,
    /// Symbol rate error against the nominal one, a fraction (an estimate).
    pub rate_deviation: f64,
    /// Signal to noise ratio per symbol of the last frame, dB (an estimate).
    pub es_n0_db: Option<f32>,
    /// Frames followed since the start.
    pub frames: u64,
    /// Expected headers not found.
    pub missed_headers: u64,
    /// Times the frames were lost.
    pub losses: u64,
}

/// Receives one carrier. Nothing is allocated after construction.
#[derive(Clone, Debug)]
pub struct Receiver {
    config: ReceiverConfig,
    pending: Vec<Cf32>,
    mixer: Mixer,
    coarse: CoarseFrequency,
    /// The coarse frequency is being measured.
    measuring: bool,
    timing: SymbolTiming,
    sync: FrameSync,
    symbols: Vec<Complex32>,
}

impl Receiver {
    /// A receiver that starts by measuring the carrier offset.
    ///
    /// # Errors
    ///
    /// [`DspError::InvalidParameter`] for a symbol rate that is not positive, a sample rate outside
    /// 2 to 8 samples per symbol, a roll-off outside 0.05 to 0.5, or an offset at which the carrier
    /// leaves the sampled band.
    pub fn new(config: ReceiverConfig) -> Result<Self, DspError> {
        let refuse = |parameter| {
            Err(DspError::InvalidParameter {
                block: "dvbs2_receiver",
                parameter,
            })
        };
        let ReceiverConfig {
            sample_rate,
            symbol_rate,
            roll_off,
            max_offset_hz,
        } = config;
        if !(symbol_rate.is_finite() && symbol_rate > 0.0) {
            return refuse("symbol_rate");
        }
        let samples_per_symbol = sample_rate / symbol_rate;
        if !(2.0..=8.0).contains(&samples_per_symbol) {
            return refuse("sample_rate");
        }
        if !(0.05..=0.5).contains(&roll_off) {
            return refuse("roll_off");
        }
        let room = sample_rate / 2.0 - symbol_rate * (1.0 + roll_off) / 2.0;
        if !(0.0..=room).contains(&max_offset_hz) {
            return refuse("max_offset_hz");
        }
        Ok(Self {
            config,
            pending: Vec::with_capacity(BLOCK),
            mixer: Mixer::new(sample_rate, 0.0)?,
            coarse: CoarseFrequency::new(sample_rate, symbol_rate, max_offset_hz),
            measuring: true,
            timing: SymbolTiming::new(samples_per_symbol, roll_off, BLOCK),
            sync: FrameSync::new(),
            symbols: Vec::with_capacity(BLOCK),
        })
    }

    /// Takes samples and gives `sink` the frames they complete.
    pub fn process(&mut self, mut samples: &[Cf32], mut sink: impl FnMut(SoftFrame<'_>)) {
        while !samples.is_empty() {
            let take = samples.len().min(BLOCK - self.pending.len());
            self.pending.extend_from_slice(&samples[..take]);
            samples = &samples[take..];
            if self.pending.len() == BLOCK {
                self.block(&mut sink);
                self.pending.clear();
            }
        }
    }

    fn block(&mut self, sink: &mut impl FnMut(SoftFrame<'_>)) {
        if self.measuring {
            if let Some(offset) = self.coarse.process(&self.pending)
                && self.mixer.set_shift(-offset).is_ok()
            {
                self.measuring = false;
                self.timing.reset();
                self.sync.restart();
            }
            return;
        }
        self.mixer.process(&mut self.pending);
        let symbols = &mut self.symbols;
        symbols.clear();
        self.timing.process(&self.pending, |s| symbols.push(s));
        let power = self.timing.power();
        for &symbol in &self.symbols {
            match self.sync.push(symbol, power) {
                SyncEvent::None => {}
                SyncEvent::Frame => {
                    if let Some(frame) = self.sync.frame() {
                        sink(frame);
                    }
                }
            }
        }
        if self.sync.searched() > SEARCH_SYMBOLS || self.sync.residual().abs() > MAX_RESIDUAL {
            self.sync.lose();
            self.measuring = true;
        }
    }

    /// What is known now.
    #[must_use]
    pub fn status(&self) -> ReceiverStatus {
        let sync = &self.sync;
        let state = sync.state();
        let searching = state == ReceiverState::Searching;
        let residual = sync.residual() * self.config.symbol_rate;
        let residual = if sync.inverted() { -residual } else { residual };
        ReceiverStatus {
            state,
            header: sync.header().filter(|_| !searching),
            inverted: sync.inverted(),
            carrier_offset_hz: (!searching).then(|| residual - self.mixer.shift_hz()),
            rate_deviation: self.timing.rate_deviation(),
            es_n0_db: sync.es_n0_db().filter(|_| !searching),
            frames: sync.frames(),
            missed_headers: sync.missed_headers(),
            losses: sync.losses(),
        }
    }

    /// The samples stop here: what follows is received as a new signal. The counters stay.
    pub fn discontinuity(&mut self) {
        self.pending.clear();
        self.coarse.reset();
        self.sync.lose();
        self.measuring = true;
    }
}
