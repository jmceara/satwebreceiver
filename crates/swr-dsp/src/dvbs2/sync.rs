// SPDX-License-Identifier: GPL-3.0-or-later

//! Frames, carrier frequency and phase from the known symbols.
//!
//! **Finding a header.** The products of successive symbols do not depend on the phase and barely
//! on the frequency. Those of the start-of-frame word are known, and so are those of each pair of
//! header code symbols but for one sign common to all (the pilots bit). The sum of both
//! correlations, against the power of the signal, marks a candidate; an inverted spectrum changes
//! the sign of the first. The candidate is accepted when its 90 symbols fit one of the 128 headers
//! at some frequency.
//!
//! **Following.** The header gives the length of the frame, and so the place of the next. A header
//! may be one symbol off (a timing slip) or missing a few times in a row.
//!
//! **Frequency.** The phase between two pilot blocks is only known up to a turn, so the frequency
//! must first be known to better than a third of a turn per block distance. That takes the mean of
//! several frames of an estimate made inside the blocks (settling); from then on the phases
//! themselves keep it.

use std::f64::consts::PI;

use rustfft::num_complex::{Complex32, Complex64};

use super::physical::{
    Header, PILOT, PILOT_SYMBOL, SLOT, SOF_SYMBOLS, header_symbols, pilot_starts, quarter_turns,
    scrambling,
};
use super::{ReceiverState, SoftFrame};

/// Soft bits of a frame.
pub const SOFT_BITS: usize = 64_800;
/// Slots of the frames that are demodulated.
const SLOTS: usize = 360;
/// Their symbols, and those of the longest frame of any mode.
const FRAME_SYMBOLS: usize = 33_282;
const PILOT_BLOCKS: usize = 22;
/// Blocks of known symbols a frame is demodulated with: its header, its pilots, the next header.
const REFERENCES: usize = PILOT_BLOCKS + 2;

/// Products of successive symbols known in a header.
const KNOWN_PRODUCTS: f32 = 57.0;
/// Correlation of a candidate, as a fraction of the power times the known products. A header at
/// 1 dB gives 0.55; noise passes this about once in 10^5 symbols.
const CANDIDATE: f32 = 0.48;
/// Coherent energy of a header against the energy of its symbols: 0.6 at 2 dB, and for noise
/// alone below 0.25 over all the headers and frequencies tried.
const ACCEPT: f32 = 0.32;
/// The same for a header where one is expected.
const EXPECTED: f32 = 0.22;
/// Headers missing in a row after which the frames are lost.
const MAX_MISSES: u32 = 5;
/// Largest frequency of a candidate, radians per symbol (5 % of the symbol rate).
const SEARCH_WIDTH: f64 = 0.3;
/// The same around the known frequency.
const TRACK_WIDTH: f64 = 0.03;
/// Step of the frequencies tried on a header: a sixth of a turn over it.
const STEP: f64 = 2.0 * PI / (6.0 * 90.0);
/// Frames averaged before the frequency is trusted, and the longest average.
const SETTLE_FRAMES: u32 = 14;
const LONGEST_MEAN: u32 = 32;
/// Half of the frequency step between two solutions of the phases of successive pilots.
const AMBIGUITY: f64 = PI / 1476.0;
/// Steps of the soft bits per unit of the likelihood ratio.
const SOFT_STEPS: f64 = 8.0;

/// What a symbol completed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SyncEvent {
    None,
    /// Soft bits are ready.
    Frame,
}

/// A header recognized in 90 symbols.
#[derive(Clone, Copy, Debug)]
struct Match {
    header: Header,
    /// Radians per symbol.
    frequency: f64,
    /// Coherent energy against the energy of the symbols, 0 to 1.
    quality: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Search,
    Follow,
}

#[allow(clippy::struct_excessive_bools)] // Independent facts about the signal.
#[derive(Clone, Debug)]
pub(super) struct FrameSync {
    mode: Mode,
    /// Symbols from the start of the current frame (following), or the last ones (searching),
    /// conjugated when the spectrum is inverted.
    symbols: Vec<Complex32>,
    inverted: bool,
    /// Symbols pushed since the search began.
    searched: u64,
    header: Option<Header>,
    misses: u32,
    /// Radians per symbol.
    frequency: f64,
    /// Mean of the frequencies measured inside the known blocks, and the frames in it.
    mean: f64,
    averaged: u32,
    settled: bool,
    /// Frames were lost since the last one given; and the same when that one was given.
    gap: bool,
    after_gap: bool,
    es_n0_db: Option<f32>,
    frames: u64,
    missed_headers: u64,
    losses: u64,
    soft: Vec<i8>,
    /// Products of successive symbols expected in a header.
    products: [Complex32; SLOT],
    known: Vec<Known>,
    turns: Vec<u8>,
    pilots: [usize; PILOT_BLOCKS],
}

/// A block of symbols whose values are known, with those values taken out: what is left is the
/// carrier and the noise.
#[derive(Clone, Copy, Debug)]
struct Known {
    /// Its first symbol in the frame, and their number.
    start: usize,
    length: usize,
    values: [Complex32; SLOT],
    /// Their sum with the carrier frequency removed: the angle is the phase at the frame start.
    sum: Complex64,
    /// That phase, continuous from block to block.
    phase: f64,
}

impl Known {
    fn values(&self) -> &[Complex32] {
        &self.values[..self.length]
    }

    #[allow(clippy::cast_precision_loss)]
    fn centre(&self) -> f64 {
        self.start as f64 + (self.length - 1) as f64 / 2.0
    }
}

/// `e^(j angle)`.
fn unit(angle: f64) -> Complex64 {
    Complex64::from_polar(1.0, angle)
}

fn wide(symbol: Complex32) -> Complex64 {
    Complex64::new(f64::from(symbol.re), f64::from(symbol.im))
}

/// Finds the header and the frequency that fit 90 symbols best, looking `width` to each side of
/// `centre`.
fn match_header(symbols: &[Complex32], centre: f64, width: f64) -> Match {
    let energy: f32 = symbols.iter().map(Complex32::norm_sqr).sum();
    let sof = header_symbols(Header::from_code(0));
    let mut best = (0.0, 0, centre);
    #[allow(clippy::cast_possible_truncation)]
    let steps = (width / STEP).ceil() as i32;
    for step in -steps..=steps {
        let frequency = centre + f64::from(step) * STEP;
        // Header symbols without their rotation: the code 0 gives the reference.
        let turn = unit(-frequency);
        let mut phasor = Complex64::new(1.0, 0.0);
        let mut plain = [Complex64::new(0.0, 0.0); SLOT];
        for ((plain, symbol), reference) in plain.iter_mut().zip(symbols).zip(&sof) {
            *plain = wide(*symbol) * wide(*reference).conj() * phasor;
            phasor *= turn;
        }
        let start: Complex64 = plain[..SOF_SYMBOLS].iter().sum();
        for (code, value) in correlate_codes(&plain[SOF_SYMBOLS..])
            .into_iter()
            .enumerate()
        {
            let total = (start + value).norm_sqr();
            if total > best.0 {
                best = (total, code, frequency);
            }
        }
    }
    #[allow(clippy::cast_possible_truncation)]
    let quality = (best.0 / 90.0) as f32 / energy.max(f32::MIN_POSITIVE);
    Match {
        header: Header::from_code(u8::try_from(best.1).unwrap_or(0)),
        frequency: best.2,
        quality,
    }
}

/// The sum of 64 symbols against each of the 128 header codes, relative to code 0: a fast Hadamard
/// transform for the five rows that alternate, then the sign of the sixth and the pilots bit.
fn correlate_codes(symbols: &[Complex64]) -> [Complex64; 128] {
    let zero = Complex64::new(0.0, 0.0);
    let mut output = [zero; 128];
    for pilots in 0..2 {
        // Each code bit is sent twice, the second inverted when there are pilots.
        let mut sums = [zero; 32];
        for (sum, pair) in sums.iter_mut().zip(symbols.as_chunks::<2>().0) {
            *sum = if pilots == 0 {
                pair[0] + pair[1]
            } else {
                pair[0] - pair[1]
            };
        }
        let mut half = 16;
        while half > 0 {
            for start in (0..32).step_by(2 * half) {
                for i in start..start + half {
                    let (a, b) = (sums[i], sums[i + half]);
                    (sums[i], sums[i + half]) = (a + b, a - b);
                }
            }
            half /= 2;
        }
        // Index bit 0 of the transform is the row that changes at every bit, the first of the
        // generator, which carries the most significant bit of the code.
        for (index, &sum) in sums.iter().enumerate() {
            let modcod = (0..5).fold(0, |m, bit| m << 1 | (index >> bit & 1));
            output[modcod << 2 | pilots] = sum;
            output[modcod << 2 | 0b10 | pilots] = -sum;
        }
    }
    output
}

impl FrameSync {
    pub(super) fn new() -> Self {
        let any = header_symbols(Header::from_code(0));
        let mut products = [Complex32::new(0.0, 0.0); SLOT];
        for (i, pair) in any.windows(2).enumerate() {
            products[i + 1] = pair[1] * pair[0].conj();
        }
        let mut pilots = [0; PILOT_BLOCKS];
        for (slot, start) in pilots.iter_mut().zip(pilot_starts(SLOTS)) {
            *slot = start;
        }
        Self {
            mode: Mode::Search,
            symbols: Vec::with_capacity(FRAME_SYMBOLS + 2 * SLOT),
            inverted: false,
            searched: 0,
            header: None,
            misses: 0,
            frequency: 0.0,
            mean: 0.0,
            averaged: 0,
            settled: false,
            gap: true,
            after_gap: true,
            es_n0_db: None,
            frames: 0,
            missed_headers: 0,
            losses: 0,
            soft: vec![0; SOFT_BITS],
            products,
            known: Vec::with_capacity(REFERENCES),
            turns: scrambling(FRAME_SYMBOLS - SLOT),
            pilots,
        }
    }

    /// Begins a search, for a carrier at another frequency.
    pub(super) fn restart(&mut self) {
        self.mode = Mode::Search;
        self.symbols.clear();
        self.searched = 0;
        self.inverted = false;
        self.forget_carrier();
    }

    /// Stops following; counted when frames were being followed.
    pub(super) fn lose(&mut self) {
        if self.mode == Mode::Follow {
            self.losses += 1;
        }
        self.restart();
    }

    fn forget_carrier(&mut self) {
        self.frequency = 0.0;
        self.mean = 0.0;
        self.averaged = 0;
        self.settled = false;
        self.gap = true;
        self.misses = 0;
    }

    pub(super) fn state(&self) -> ReceiverState {
        match (self.mode, self.header) {
            (Mode::Follow, Some(h)) if !h.is_supported() => ReceiverState::Unsupported,
            (Mode::Follow, _) if self.settled => ReceiverState::Locked,
            (Mode::Follow, _) => ReceiverState::Settling,
            (Mode::Search, _) => ReceiverState::Searching,
        }
    }

    pub(super) fn header(&self) -> Option<Header> {
        self.header
    }

    pub(super) fn inverted(&self) -> bool {
        self.inverted
    }

    /// Frequency of the symbols, cycles per symbol, as they are processed (conjugated or not).
    pub(super) fn residual(&self) -> f64 {
        self.frequency / (2.0 * PI)
    }

    pub(super) fn es_n0_db(&self) -> Option<f32> {
        self.es_n0_db
    }

    pub(super) fn frames(&self) -> u64 {
        self.frames
    }

    pub(super) fn missed_headers(&self) -> u64 {
        self.missed_headers
    }

    pub(super) fn losses(&self) -> u64 {
        self.losses
    }

    /// Symbols since the search began; 0 while following.
    pub(super) fn searched(&self) -> u64 {
        match self.mode {
            Mode::Search => self.searched,
            Mode::Follow => 0,
        }
    }

    /// The frame the last [`SyncEvent::Frame`] announced.
    pub(super) fn frame(&self) -> Option<SoftFrame<'_>> {
        Some(SoftFrame {
            header: self.header?,
            soft: &self.soft,
            after_gap: self.after_gap,
            es_n0_db: self.es_n0_db?,
        })
    }

    /// Takes one symbol; `power` is the mean power of the symbols.
    pub(super) fn push(&mut self, symbol: Complex32, power: f32) -> SyncEvent {
        match self.mode {
            Mode::Search => {
                self.search(symbol, power);
                SyncEvent::None
            }
            Mode::Follow => {
                self.symbols
                    .push(if self.inverted { symbol.conj() } else { symbol });
                let length = self.header.and_then(Header::symbols);
                // The next header, and one symbol more for a slip.
                if length.is_some_and(|l| self.symbols.len() > l + SLOT) {
                    self.end_of_frame(length.unwrap_or(0))
                } else {
                    SyncEvent::None
                }
            }
        }
    }

    fn search(&mut self, symbol: Complex32, power: f32) {
        self.searched += 1;
        if self.symbols.len() == self.symbols.capacity() {
            let keep = self.symbols.len() - (SLOT - 1);
            self.symbols.copy_within(keep.., 0);
            self.symbols.truncate(SLOT - 1);
        }
        self.symbols.push(symbol);
        let Some(first) = self.symbols.len().checked_sub(SLOT) else {
            return;
        };
        let window = &self.symbols[first..];
        let product = |i: usize| window[i] * window[i - 1].conj() * self.products[i].conj();
        let start: Complex32 = (1..SOF_SYMBOLS).map(product).sum();
        // A frequency below an eighth of the symbol rate leaves the sum near the real axis.
        if start.re.abs() < start.im.abs() {
            return;
        }
        let code: Complex32 = (SOF_SYMBOLS + 1..SLOT).step_by(2).map(product).sum();
        if start.norm() + code.norm() < CANDIDATE * KNOWN_PRODUCTS * power {
            return;
        }
        let inverted = start.re < 0.0;
        let mut header: [Complex32; SLOT] = std::array::from_fn(|i| window[i]);
        if inverted {
            for symbol in &mut header {
                *symbol = symbol.conj();
            }
        }
        let found = match_header(&header, 0.0, SEARCH_WIDTH);
        if found.quality < ACCEPT || found.header.symbols().is_none() {
            return;
        }
        self.mode = Mode::Follow;
        self.inverted = inverted;
        self.symbols.clear();
        self.symbols.extend_from_slice(&header);
        self.forget_carrier();
        self.header = Some(found.header);
        self.frequency = found.frequency;
        self.frames += 1;
    }

    /// The symbols of the current frame of `length` symbols and of the next header are here.
    fn end_of_frame(&mut self, length: usize) -> SyncEvent {
        let width = if self.averaged < 2 {
            // Only one header behind the frequency.
            2.0 * TRACK_WIDTH
        } else {
            TRACK_WIDTH
        };
        let expected = self.header;
        let (mut start, mut best) = (
            length,
            match_header(&self.symbols[length..length + SLOT], self.frequency, width),
        );
        for other in [length - 1, length + 1] {
            let found = match_header(&self.symbols[other..other + SLOT], self.frequency, width);
            // Clearly better: the correlation of a shifted header is low.
            if found.quality > best.quality * 1.2 && found.quality > ACCEPT {
                (start, best) = (other, found);
            }
        }
        if best.quality < ACCEPT
            && let Some(header) = expected
        {
            // Too weak to believe a change of mode.
            best.header = header;
        }
        let found = best.quality >= EXPECTED && best.header.symbols().is_some();
        // The first frames of a search are confirmed by the second header, strictly.
        if !found && (self.averaged == 0 || self.misses + 1 >= MAX_MISSES) {
            let unconfirmed = self.averaged == 0 && self.misses == 0;
            if unconfirmed {
                let searched = self.searched + length as u64;
                self.restart();
                self.searched = searched;
            } else {
                self.lose();
            }
            return SyncEvent::None;
        }
        let event = if found && start == length {
            self.demodulate(best.header)
        } else {
            // A slip or a missing header: the frame is not trusted.
            self.gap = true;
            SyncEvent::None
        };
        if found {
            self.misses = 0;
            self.header = Some(best.header);
            if self.averaged == 0 {
                // Not a frame with pilots: the header alone gives the frequency.
                self.frequency = best.frequency;
            }
        } else {
            self.misses += 1;
            self.missed_headers += 1;
            self.header = expected;
        }
        self.frames += 1;
        self.symbols.copy_within(start.., 0);
        self.symbols.truncate(self.symbols.len() - start);
        event
    }

    /// Frequency and phase of the current frame, and its soft bits when the frequency is settled.
    fn demodulate(&mut self, next: Header) -> SyncEvent {
        let Some(header) = self.header.filter(|h| h.is_supported()) else {
            return SyncEvent::None;
        };
        self.read_known_symbols(header, next);
        self.measure_frequency();
        if !self.settled {
            return SyncEvent::None;
        }
        let change = self.measure_phases();
        let scale = self.measure_noise();
        self.write_soft_bits(scale);
        // Half of what the phases of this frame say: the next one starts closer.
        self.frequency += change / 2.0;
        self.after_gap = std::mem::replace(&mut self.gap, false);
        SyncEvent::Frame
    }

    fn read_known_symbols(&mut self, header: Header, next: Header) {
        self.known.clear();
        let mut add = |start: usize, length: usize, reference: &dyn Fn(usize) -> Complex32| {
            let symbols = &self.symbols[start..start + length];
            let mut values = [Complex32::new(0.0, 0.0); SLOT];
            for (i, (value, symbol)) in values.iter_mut().zip(symbols).enumerate() {
                *value = symbol * reference(i).conj();
            }
            self.known.push(Known {
                start,
                length,
                values,
                sum: Complex64::new(0.0, 0.0),
                phase: 0.0,
            });
        };
        let symbols = header_symbols(header);
        add(0, SLOT, &|i| symbols[i]);
        for start in self.pilots {
            let turns = &self.turns[start - SLOT..start - SLOT + PILOT];
            add(start, PILOT, &|i| quarter_turns(PILOT_SYMBOL, turns[i]));
        }
        let symbols = header_symbols(next);
        add(FRAME_SYMBOLS, SLOT, &|i| symbols[i]);
    }

    /// The frequency inside the known blocks of this frame, averaged over the frames; settles it.
    fn measure_frequency(&mut self) {
        // The angle between symbols half a block apart. The noise of the sum of `n` products at a
        // distance `d` weighs `1 / (n d^2)` in the frequency.
        let (mut sum, mut weights) = (0.0, 0.0);
        let (header, pilots) = self.known[..=PILOT_BLOCKS].split_at(1);
        for blocks in [header, pilots] {
            let distance = blocks[0].length / 2;
            let total: Complex64 = blocks
                .iter()
                .flat_map(|b| b.values()[distance..].iter().zip(b.values()))
                .map(|(late, early)| wide(*late) * wide(*early).conj())
                .sum();
            #[allow(clippy::cast_precision_loss)]
            let (products, distance) = ((blocks.len() * distance) as f64, distance as f64);
            let angle = (total * unit(-self.frequency * distance)).arg();
            let weight = products * distance * distance;
            sum += weight * angle / distance;
            weights += weight;
        }
        let measured = self.frequency + sum / weights;
        self.averaged = (self.averaged + 1).min(LONGEST_MEAN);
        self.mean += (measured - self.mean) / f64::from(self.averaged);
        if self.settled {
            if (self.mean - self.frequency).abs() > AMBIGUITY {
                // The phases were followed on the wrong solution, or the carrier jumped.
                self.settled = false;
                self.averaged = 0;
                self.gap = true;
            }
        } else {
            self.frequency = self.mean;
            self.settled = self.averaged >= SETTLE_FRAMES;
        }
    }

    /// The phase of each known block; returns the frequency they say, less the one in use.
    fn measure_phases(&mut self) -> f64 {
        let mut previous = None;
        for block in &mut self.known {
            #[allow(clippy::cast_precision_loss)]
            let mut phasor = unit(-self.frequency * block.start as f64);
            let turn = unit(-self.frequency);
            block.sum = Complex64::new(0.0, 0.0);
            for value in &block.values[..block.length] {
                block.sum += wide(*value) * phasor;
                phasor *= turn;
            }
            let phase = block.sum.arg();
            block.phase = previous.map_or(phase, |p: f64| {
                p + (phase - p + PI).rem_euclid(2.0 * PI) - PI
            });
            previous = Some(block.phase);
        }
        // Slope of the line through the phases, each weighing its number of symbols.
        #[allow(clippy::cast_precision_loss)]
        let weighted = || self.known.iter().map(|b| (b.length as f64, b));
        let total: f64 = weighted().map(|(w, _)| w).sum();
        let centre = weighted().map(|(w, b)| w * b.centre()).sum::<f64>() / total;
        let covariance: f64 = weighted()
            .map(|(w, b)| w * (b.centre() - centre) * b.phase)
            .sum();
        let variance: f64 = weighted()
            .map(|(w, b)| w * (b.centre() - centre).powi(2))
            .sum();
        covariance / variance
    }

    /// Signal and noise in the known blocks; returns the factor from a component of a symbol to a
    /// soft bit.
    fn measure_noise(&mut self) -> f64 {
        let (mut coherent, mut energy, mut symbols) = (0.0, 0.0, 0.0);
        for block in &self.known {
            #[allow(clippy::cast_precision_loss)]
            let length = block.length as f64;
            coherent += block.sum.norm_sqr() / length;
            energy += f64::from(block.values().iter().map(Complex32::norm_sqr).sum::<f32>());
            symbols += length;
        }
        #[allow(clippy::cast_precision_loss)]
        let blocks = self.known.len() as f64;
        let noise = ((energy - coherent) / (symbols - blocks)).max(1e-12 * energy.max(1e-30));
        let signal = ((coherent - blocks * noise) / symbols).max(1e-3 * noise);
        #[allow(clippy::cast_possible_truncation)]
        {
            self.es_n0_db = Some((10.0 * (signal / noise).log10()) as f32);
        }
        // Likelihood ratio of a component y: 4 (A / sqrt 2) y / N0.
        SOFT_STEPS * 4.0 * (signal / 2.0).sqrt() / noise
    }

    /// Turns the data symbols back, with the phase on a line from each known block to the next.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn write_soft_bits(&mut self, scale: f64) {
        let mut bits = self.soft.as_chunks_mut::<2>().0.iter_mut();
        for pair in self.known.windows(2) {
            let (before, after) = (&pair[0], &pair[1]);
            let start = before.start + before.length;
            let slope = (after.phase - before.phase) / (after.centre() - before.centre());
            let phase = self.frequency * start as f64
                + before.phase
                + slope * (start as f64 - before.centre());
            let mut phasor = unit(-phase) * scale;
            let turn = unit(-self.frequency - slope);
            let turns = &self.turns[start - SLOT..after.start - SLOT];
            for ((symbol, turns), bits) in self.symbols[start..after.start]
                .iter()
                .zip(turns)
                .zip(&mut bits)
            {
                let value = phasor * wide(*symbol);
                phasor *= turn;
                let value = Complex32::new(value.re as f32, value.im as f32);
                let value = quarter_turns(value, 4 - turns);
                *bits = [value.re, value.im].map(|v| v.round().clamp(-127.0, 127.0) as i8);
            }
        }
    }
}
