// SPDX-License-Identifier: GPL-3.0-or-later

//! Frame synchronization on a stream of soft symbols (task 079).
//!
//! A frame is `frame_symbols` consecutive symbols; a known pattern of at most 64 symbols sits at a
//! fixed offset from its start (the sync marker as it appears on the channel). Hard decisions are
//! the signs of the soft symbols (`1` = negative); the distance of a position is the number of
//! hard decisions that differ from the pattern. With `resolve_inversion`, the negated symbols are
//! matched too: a frame found inverted is delivered with every symbol negated, so every output
//! frame carries the pattern as given, and the distance reported is that of the delivered frame (a
//! zero symbol counts as positive either way).
//!
//! **States.** `Searching` (never locked since the start or a reset), `Locked`, `Lost` (was
//! locked; searching again). While not locked, every position is tested; a position within
//! `search_threshold` is a candidate, confirmed by the next `confirm − 1` markers exactly one frame
//! apart, each within `search_threshold`; a failed confirmation resumes the search one symbol
//! after the candidate. Once locked, the marker of each next frame is looked for within
//! `±slip_window` symbols of where it is expected, both polarities: within `track_threshold` it is
//! accepted (an offset other than 0 is a slip and re-aligns the frames); otherwise the frame is
//! still delivered where expected, as a miss, and after more than `tolerate` misses in a row the
//! lock is lost. Every frame of a confirmed run, the confirming ones included, is delivered; no
//! frame is delivered while not locked.
//!
//! **Input** is untrusted: any length, any value (−128 included); every index is checked against
//! the buffer and nothing panics. Storage is allocated once, at construction: a buffer of about
//! `(confirm + 1)` frames; processing allocates nothing.

use crate::error::DecoderError;

/// Longest pattern, in symbols.
pub const MAX_PATTERN: usize = 64;
/// Most markers needed to confirm a lock.
pub const MAX_CONFIRM: u32 = 4;
/// Widest slip window, symbols on each side.
pub const MAX_SLIP_WINDOW: usize = 64;
/// Longest frame, symbols.
pub const MAX_FRAME_SYMBOLS: usize = 1 << 20;
/// Most consecutive misses tolerated.
pub const MAX_TOLERATE: u32 = 64;
/// Input is appended in pieces of at most this many symbols.
const CHUNK: usize = 4096;
/// Frames queued for delivery at most: a confirmed run plus the frame being tracked.
const QUEUE: usize = MAX_CONFIRM as usize + 2;

/// The pattern that marks a frame, as hard decisions at a fixed offset from the frame start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SyncPattern {
    bits: u64,
    len: usize,
    offset: usize,
}

impl SyncPattern {
    /// The pattern `expected` (one hard decision per symbol, 1 = negative soft symbol, at most
    /// [`MAX_PATTERN`]) starting `offset` symbols after the frame start.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for an empty or longer pattern or a value other than 0 or 1.
    pub fn new(expected: &[u8], offset: usize) -> Result<Self, DecoderError> {
        if expected.is_empty() || expected.len() > MAX_PATTERN || expected.iter().any(|&b| b > 1) {
            return Err(DecoderError::invalid("frame_sync", "pattern"));
        }
        let bits = expected
            .iter()
            .fold(0u64, |word, &b| (word << 1) | u64::from(b));
        Ok(Self {
            bits,
            len: expected.len(),
            offset,
        })
    }

    /// Symbols of the pattern.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Always false: a pattern has at least one symbol.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        false
    }

    /// Offset of its first symbol from the frame start.
    #[must_use]
    pub fn offset(&self) -> usize {
        self.offset
    }

    fn mask(&self) -> u64 {
        if self.len == 64 {
            u64::MAX
        } else {
            (1u64 << self.len) - 1
        }
    }

    /// Distance of the packed hard decisions `word` (first symbol most significant).
    fn distance(&self, word: u64) -> u32 {
        ((word ^ self.bits) & self.mask()).count_ones()
    }
}

/// The ambiguity a frame was found in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ambiguity {
    /// The pattern as given: the frame is delivered unchanged.
    AsReceived,
    /// The inverted pattern: the frame is delivered negated.
    Inverted,
}

impl Ambiguity {
    /// Index of the case: 0 as received, 1 inverted.
    #[must_use]
    pub fn index(self) -> u8 {
        match self {
            Self::AsReceived => 0,
            Self::Inverted => 1,
        }
    }
}

/// Configuration of a [`FrameSync`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameSyncConfig {
    /// The marker.
    pub pattern: SyncPattern,
    /// Symbols per frame, at least the end of the pattern plus one, at most [`MAX_FRAME_SYMBOLS`].
    pub frame_symbols: usize,
    /// Match the inverted pattern too (the 180° ambiguity of a binary modulation).
    pub resolve_inversion: bool,
    /// Largest distance of a candidate and of a confirming marker.
    pub search_threshold: u32,
    /// Largest distance of an accepted marker while locked (at least `search_threshold`).
    pub track_threshold: u32,
    /// Markers one frame apart that confirm a lock, 1 to [`MAX_CONFIRM`].
    pub confirm: u32,
    /// Consecutive missed markers tolerated while locked, 0 to [`MAX_TOLERATE`].
    pub tolerate: u32,
    /// Symbols searched on each side of the expected marker while locked, 0 to
    /// [`MAX_SLIP_WINDOW`].
    pub slip_window: usize,
}

/// Lock state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SyncState {
    /// Not locked since the start or a reset.
    Searching,
    /// Locked.
    Locked,
    /// Was locked; searching again.
    Lost,
}

/// A change of lock state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transition {
    /// State before.
    pub from: SyncState,
    /// State after.
    pub to: SyncState,
    /// Stream position (symbols since the start or the last reset) where it was decided.
    pub position: u64,
}

/// What is known about a delivered frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameInfo {
    /// Stream position of its first symbol.
    pub start: u64,
    /// Distance of its marker in the ambiguity applied (0 = every symbol as expected).
    pub distance: u32,
    /// Ambiguity applied.
    pub ambiguity: Ambiguity,
    /// Whether the marker was accepted; `false` for a frame delivered on a tolerated miss.
    pub marker_accepted: bool,
    /// Offset from the expected position when the marker was found elsewhere (a slip), else 0.
    pub slip: i64,
}

/// What [`FrameSync::push`] reports, in stream order.
#[derive(Debug)]
pub enum SyncOutput<'a> {
    /// A frame: its information and its symbols as received (the receiver applies the ambiguity,
    /// for example with [`write_frame`]).
    Frame(&'a FrameInfo, &'a [i8]),
    /// A change of lock state.
    Transition(Transition),
}

/// Counters since construction or the last reset.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SyncCounters {
    /// Symbols taken.
    pub symbols: u64,
    /// Frames delivered.
    pub frames: u64,
    /// Markers accepted (confirming ones included).
    pub markers_accepted: u64,
    /// Markers accepted with at least one symbol in error.
    pub markers_with_errors: u64,
    /// Markers missed while locked (frames delivered without an accepted marker).
    pub markers_missed: u64,
    /// Markers accepted away from the expected position.
    pub slips: u64,
    /// Times the lock was reached.
    pub acquisitions: u64,
    /// Times the lock was lost.
    pub losses: u64,
    /// Candidates that the confirmation refused.
    pub candidates_rejected: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Search { position: u64 },
    Verify { first: u64, next: u64, count: u32 },
    Track { next: u64, misses: u32 },
}

const EMPTY: FrameInfo = FrameInfo {
    start: 0,
    distance: 0,
    ambiguity: Ambiguity::AsReceived,
    marker_accepted: false,
    slip: 0,
};

/// Writes the frame `symbols` with `ambiguity` applied into `out` (as bytes holding `i8` values):
/// negated when inverted (−128 becomes 127). Writes `min(len)` symbols.
pub fn write_frame(symbols: &[i8], ambiguity: Ambiguity, out: &mut [u8]) {
    for (o, &s) in out.iter_mut().zip(symbols) {
        let v = match ambiguity {
            Ambiguity::AsReceived => s,
            Ambiguity::Inverted => s.saturating_neg(),
        };
        *o = v.to_ne_bytes()[0];
    }
}

/// Frame synchronizer.
#[derive(Clone, Debug)]
pub struct FrameSync {
    config: FrameSyncConfig,
    buffer: Vec<i8>,
    capacity: usize,
    base: u64,
    mode: Mode,
    state: SyncState,
    queue: [FrameInfo; QUEUE],
    queued: usize,
    run: [FrameInfo; MAX_CONFIRM as usize],
    counters: SyncCounters,
    last_distance: Option<u32>,
}

impl FrameSync {
    /// A synchronizer.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for any value outside the ranges of [`FrameSyncConfig`].
    pub fn new(config: &FrameSyncConfig) -> Result<Self, DecoderError> {
        let c = config;
        let invalid = |p| DecoderError::invalid("frame_sync", p);
        let end = c.pattern.offset + c.pattern.len;
        if c.frame_symbols > MAX_FRAME_SYMBOLS || c.frame_symbols <= end {
            return Err(invalid("frame_symbols"));
        }
        if c.search_threshold as usize >= c.pattern.len {
            return Err(invalid("search_threshold"));
        }
        if c.track_threshold < c.search_threshold || c.track_threshold as usize >= c.pattern.len {
            return Err(invalid("track_threshold"));
        }
        if !(1..=MAX_CONFIRM).contains(&c.confirm) {
            return Err(invalid("confirm"));
        }
        if c.tolerate > MAX_TOLERATE {
            return Err(invalid("tolerate"));
        }
        if c.slip_window > MAX_SLIP_WINDOW || c.slip_window * 2 >= c.frame_symbols {
            return Err(invalid("slip_window"));
        }
        let capacity = (c.confirm as usize + 2) * c.frame_symbols
            + 2 * (MAX_PATTERN + MAX_SLIP_WINDOW)
            + 2 * CHUNK;
        Ok(Self {
            config: *config,
            buffer: Vec::with_capacity(capacity),
            capacity,
            base: 0,
            mode: Mode::Search {
                position: c.pattern.offset as u64,
            },
            state: SyncState::Searching,
            queue: [EMPTY; QUEUE],
            queued: 0,
            run: [EMPTY; MAX_CONFIRM as usize],
            counters: SyncCounters::default(),
            last_distance: None,
        })
    }

    /// The configuration.
    #[must_use]
    pub fn config(&self) -> &FrameSyncConfig {
        &self.config
    }

    /// Current lock state.
    #[must_use]
    pub fn state(&self) -> SyncState {
        self.state
    }

    /// Counters.
    #[must_use]
    pub fn counters(&self) -> SyncCounters {
        self.counters
    }

    /// Distance of the last marker examined while locked or confirming (accepted or not).
    #[must_use]
    pub fn last_distance(&self) -> Option<u32> {
        self.last_distance
    }

    /// Most frames that `symbols` more input can deliver. Consecutive frames start at least
    /// `frame_symbols - slip_window` symbols apart (a marker found early in the window), which the
    /// configuration keeps above `frame_symbols / 2`.
    #[must_use]
    pub fn max_frames(&self, symbols: usize) -> usize {
        symbols / (self.config.frame_symbols - self.config.slip_window) + QUEUE
    }

    /// Back to a new synchronizer (no event).
    pub fn reset(&mut self) {
        self.buffer.clear();
        self.base = 0;
        self.mode = Mode::Search {
            position: self.config.pattern.offset as u64,
        };
        self.state = SyncState::Searching;
        self.queued = 0;
        self.counters = SyncCounters::default();
        self.last_distance = None;
    }

    /// The input does not follow the previous symbols: alignment is forgotten (a lock becomes
    /// `Lost`, reported through `out`), frames not yet complete are dropped, and the search starts
    /// on the next input. Counters are kept.
    pub fn discontinuity(&mut self, out: &mut dyn FnMut(SyncOutput<'_>)) {
        let end = self.end();
        if self.state == SyncState::Locked {
            self.change(SyncState::Lost, end, out);
            self.counters.losses += 1;
        }
        self.buffer.clear();
        self.base = end;
        self.queued = 0;
        self.mode = Mode::Search {
            position: end + self.config.pattern.offset as u64,
        };
    }

    /// Takes `symbols`; frames and state changes are reported through `out` in stream order.
    pub fn push(&mut self, symbols: &[i8], out: &mut dyn FnMut(SyncOutput<'_>)) {
        self.counters.symbols += symbols.len() as u64;
        for piece in symbols.chunks(CHUNK) {
            if self.buffer.len() + piece.len() > self.capacity {
                self.compact();
            }
            if self.buffer.len() + piece.len() > self.capacity {
                // Cannot happen with a valid configuration; keep the bound regardless.
                self.abandon(out);
            }
            self.buffer.extend_from_slice(piece);
            self.run(out);
        }
    }

    /// Stream position after the last symbol taken.
    fn end(&self) -> u64 {
        self.base + self.buffer.len() as u64
    }

    fn change(&mut self, to: SyncState, position: u64, out: &mut dyn FnMut(SyncOutput<'_>)) {
        if self.state != to {
            let from = self.state;
            self.state = to;
            out(SyncOutput::Transition(Transition { from, to, position }));
        }
    }

    /// Drops the symbols nothing refers to any more.
    fn compact(&mut self) {
        let offset = self.config.pattern.offset as u64;
        let window = self.config.slip_window as u64;
        let mut keep = match self.mode {
            Mode::Search { position } => position.saturating_sub(offset),
            Mode::Verify { first, .. } => first,
            Mode::Track { next, .. } => next.saturating_sub(window),
        };
        if self.queued > 0 {
            keep = keep.min(self.queue[0].start);
        }
        let keep = keep.clamp(self.base, self.end());
        let drop = usize::try_from(keep - self.base).unwrap_or(self.buffer.len());
        self.buffer.drain(..drop.min(self.buffer.len()));
        self.base = keep;
    }

    /// Gives up every reference to the buffer (a lock is lost).
    fn abandon(&mut self, out: &mut dyn FnMut(SyncOutput<'_>)) {
        let end = self.end();
        if self.state == SyncState::Locked {
            self.change(SyncState::Lost, end, out);
            self.counters.losses += 1;
        }
        self.buffer.clear();
        self.base = end;
        self.queued = 0;
        self.mode = Mode::Search {
            position: end + self.config.pattern.offset as u64,
        };
    }

    /// Packed hard decisions of the pattern span starting at stream position `at`, as received
    /// (`s < 0`) and negated (`−s < 0`, that is `s > 0`: a zero is positive both ways, as in the
    /// delivered frame); `None` when the span is not in the buffer.
    fn words(&self, at: u64) -> Option<(u64, u64)> {
        let first = usize::try_from(at.checked_sub(self.base)?).ok()?;
        let span = self.buffer.get(first..first + self.config.pattern.len)?;
        Some(span.iter().fold((0u64, 0u64), |(n, p), &s| {
            ((n << 1) | u64::from(s < 0), (p << 1) | u64::from(s > 0))
        }))
    }

    /// The better ambiguity for the decisions `(received, negated)` and its distance: the distance
    /// of the frame as it will be delivered.
    fn best(&self, (received, negated): (u64, u64)) -> (u32, Ambiguity) {
        let pattern = self.config.pattern;
        let direct = pattern.distance(received);
        let inverted = pattern.distance(negated);
        if self.config.resolve_inversion && inverted < direct {
            (inverted, Ambiguity::Inverted)
        } else {
            (direct, Ambiguity::AsReceived)
        }
    }

    /// Best ambiguity and its distance for the marker of a frame starting at `start`.
    fn marker(&self, start: u64) -> Option<(u32, Ambiguity)> {
        let words = self.words(start + self.config.pattern.offset as u64)?;
        Some(self.best(words))
    }

    fn enqueue(&mut self, info: FrameInfo) {
        if self.queued < QUEUE {
            self.queue[self.queued] = info;
            self.queued += 1;
        }
    }

    fn deliver(&mut self, out: &mut dyn FnMut(SyncOutput<'_>)) {
        let frame = self.config.frame_symbols as u64;
        let mut delivered = 0;
        while delivered < self.queued {
            let info = self.queue[delivered];
            if info.start + frame > self.end() {
                break;
            }
            delivered += 1;
            let Some(first) = info
                .start
                .checked_sub(self.base)
                .and_then(|f| usize::try_from(f).ok())
            else {
                continue;
            };
            if let Some(symbols) = self.buffer.get(first..first + self.config.frame_symbols) {
                self.counters.frames += 1;
                out(SyncOutput::Frame(&info, symbols));
            }
        }
        self.queue.copy_within(delivered..self.queued, 0);
        self.queued -= delivered;
    }

    fn run(&mut self, out: &mut dyn FnMut(SyncOutput<'_>)) {
        loop {
            let progressed = match self.mode {
                Mode::Search { position } => self.search(position, out),
                Mode::Verify { first, next, count } => self.verify(first, next, count, out),
                Mode::Track { next, misses } => self.track(next, misses, out),
            };
            self.deliver(out);
            if !progressed {
                break;
            }
        }
    }

    /// Scans for a candidate from pattern position `position`; true when the mode changed.
    fn search(&mut self, position: u64, out: &mut dyn FnMut(SyncOutput<'_>)) -> bool {
        let pattern = self.config.pattern;
        let offset = pattern.offset as u64;
        let len = pattern.len as u64;
        let mask = pattern.mask();
        let mut p = position.max(self.base + offset);
        let mut words: Option<(u64, u64)> = None;
        while p + len <= self.end() {
            let w = match words {
                Some((received, negated)) => {
                    let index = usize::try_from(p + len - 1 - self.base).unwrap_or(usize::MAX);
                    let newest = self.buffer.get(index).copied().unwrap_or(0);
                    (
                        ((received << 1) | u64::from(newest < 0)) & mask,
                        ((negated << 1) | u64::from(newest > 0)) & mask,
                    )
                }
                None => match self.words(p) {
                    Some(w) => w,
                    None => break,
                },
            };
            words = Some(w);
            let (distance, ambiguity) = self.best(w);
            if distance <= self.config.search_threshold {
                let start = p - offset;
                let info = FrameInfo {
                    start,
                    distance,
                    ambiguity,
                    marker_accepted: true,
                    slip: 0,
                };
                self.last_distance = Some(distance);
                self.run[0] = info;
                if self.config.confirm == 1 {
                    self.lock(1, start, out);
                } else {
                    self.mode = Mode::Verify {
                        first: start,
                        next: start + self.config.frame_symbols as u64,
                        count: 1,
                    };
                }
                return true;
            }
            p += 1;
        }
        self.mode = Mode::Search { position: p };
        false
    }

    /// The `count` markers of the run are confirmed: deliver them and track from the last.
    fn lock(&mut self, count: u32, last: u64, out: &mut dyn FnMut(SyncOutput<'_>)) {
        for i in 0..count as usize {
            let info = self.run[i];
            self.counters.markers_accepted += 1;
            self.counters.markers_with_errors += u64::from(info.distance > 0);
            self.enqueue(info);
        }
        self.counters.acquisitions += 1;
        self.mode = Mode::Track {
            next: last + self.config.frame_symbols as u64,
            misses: 0,
        };
        self.change(SyncState::Locked, last, out);
    }

    fn verify(
        &mut self,
        first: u64,
        next: u64,
        count: u32,
        out: &mut dyn FnMut(SyncOutput<'_>),
    ) -> bool {
        let end = next + (self.config.pattern.offset + self.config.pattern.len) as u64;
        if end > self.end() {
            return false;
        }
        let found = self
            .marker(next)
            .filter(|(d, _)| *d <= self.config.search_threshold);
        let Some((distance, ambiguity)) = found else {
            self.last_distance = self.marker(next).map(|(d, _)| d);
            self.counters.candidates_rejected += 1;
            self.mode = Mode::Search {
                position: first + self.config.pattern.offset as u64 + 1,
            };
            return true;
        };
        self.last_distance = Some(distance);
        self.run[count as usize] = FrameInfo {
            start: next,
            distance,
            ambiguity,
            marker_accepted: true,
            slip: 0,
        };
        let count = count + 1;
        if count >= self.config.confirm {
            self.lock(count, next, out);
        } else {
            self.mode = Mode::Verify {
                first,
                next: next + self.config.frame_symbols as u64,
                count,
            };
        }
        true
    }

    fn track(&mut self, next: u64, misses: u32, out: &mut dyn FnMut(SyncOutput<'_>)) -> bool {
        let window = self.config.slip_window as u64;
        let end = next + window + (self.config.pattern.offset + self.config.pattern.len) as u64;
        if end > self.end() {
            return false;
        }
        // Best position in the window: smallest distance, then smallest offset.
        let mut best: Option<(u32, i64, Ambiguity)> = None;
        let low = next.saturating_sub(window).max(self.base);
        for start in low..=next + window {
            let Some((distance, ambiguity)) = self.marker(start) else {
                continue;
            };
            let slip = i64::try_from(start).unwrap_or(i64::MAX) - i64::try_from(next).unwrap_or(0);
            let better = best.is_none_or(|(d, s, _)| {
                distance < d || (distance == d && slip.unsigned_abs() < s.unsigned_abs())
            });
            if better {
                best = Some((distance, slip, ambiguity));
            }
        }
        let frame = self.config.frame_symbols as u64;
        match best {
            Some((distance, slip, ambiguity)) if distance <= self.config.track_threshold => {
                let start = next.saturating_add_signed(slip);
                self.last_distance = Some(distance);
                self.counters.markers_accepted += 1;
                self.counters.markers_with_errors += u64::from(distance > 0);
                self.counters.slips += u64::from(slip != 0);
                self.enqueue(FrameInfo {
                    start,
                    distance,
                    ambiguity,
                    marker_accepted: true,
                    slip,
                });
                self.mode = Mode::Track {
                    next: start + frame,
                    misses: 0,
                };
            }
            _ => {
                let at_expected = self.marker(next);
                self.last_distance = at_expected.map(|(d, _)| d);
                self.counters.markers_missed += 1;
                if misses + 1 > self.config.tolerate {
                    self.counters.losses += 1;
                    self.change(SyncState::Lost, next, out);
                    self.mode = Mode::Search {
                        position: next.saturating_sub(window) + self.config.pattern.offset as u64,
                    };
                } else {
                    let (distance, ambiguity) =
                        at_expected.unwrap_or((u32::MAX, Ambiguity::AsReceived));
                    self.enqueue(FrameInfo {
                        start: next,
                        distance,
                        ambiguity,
                        marker_accepted: false,
                        slip: 0,
                    });
                    self.mode = Mode::Track {
                        next: next + frame,
                        misses: misses + 1,
                    };
                }
            }
        }
        true
    }
}
