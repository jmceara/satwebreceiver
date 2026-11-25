// SPDX-License-Identifier: GPL-3.0-or-later

//! The LRPT link decoder: soft symbols (in-phase then quadrature value of each channel symbol) to
//! corrected frames, with the quality metrics of the GOES-R HRIT chain
//! (`docs/modules/swr-plugin-meteor-lrpt.md#link-decoder`).
//!
//! **Phase ambiguity** (LRPT-MOD-04). A QPSK carrier loop settles at one of four phases. A
//! rotation by 180° negates every soft symbol: [`FrameSync`] resolves it (`resolve_inversion`).
//! A rotation by 90° turns each pair `(i, q)` into `(−q, i)`: a second synchronizer works on the
//! stream with that rotation undone, so the two synchronizers cover the four phases. In offset
//! QPSK the demodulator re-aligns the components by delaying the in-phase one; at a 90° or 270°
//! phase the components it delays are the wrong ones, so they end a whole symbol apart: the
//! demodulator delivers `(−q[n−1], i[n])` (up to sign), and the second synchronizer works on the
//! pairs `(im[n−1], −re[n])` instead of the rotated ones (task 305; found by task 291, where the
//! loop settled at 90° on a structured synthetic pass with a carrier offset). Frames are
//! taken from one synchronizer, the first to lock. The carrier loop may slip by 90° during a pass
//! (observed on the reference recording): the other synchronizer then locks while the active one
//! misses its markers, and it takes over at its first frame after the active one missed a marker
//! or lost the lock.
//!
//! **Correction** is `swr_decoder::correction::ConcatenatedDecoder` with the parameters of
//! [`crate::protocol::correction_config`]: Viterbi from the state after the marker, NRZ-M in the
//! differential modes, de-randomization, Reed-Solomon (255,223) interleaved 4 times. A frame the
//! outer code cannot correct is reported invalid; its data must never be used as valid.
//!
//! **Frames lost** are counted from the frame counter of the transfer-frame header of the valid
//! frames (`swr_decoder::frame::FrameHeader`, 24 bits per virtual channel): a forward gap of at
//! most the frames the link can carry in the elapsed time counts as lost frames.
//!
//! Input is untrusted: any length and value; nothing panics. Storage is allocated at
//! construction.

use std::fmt;

use swr_decoder::DecoderError;
use swr_decoder::correction::{ConcatenatedDecoder, CorrectionCounters, CorrectionResult};
use swr_decoder::frame::{COUNTER_CYCLE, FrameHeader};
use swr_decoder::sync::{
    Ambiguity, FrameInfo, FrameSync, FrameSyncConfig, SyncCounters, SyncOutput, SyncState,
};
use swr_dsp::DspError;

use crate::protocol::{self, LrptMode, Modulation};

/// Errors of the demodulator and the link decoder.
#[derive(Debug)]
pub enum LinkError {
    /// A configuration value out of range (its name).
    Configuration(&'static str),
    /// Refused by an `swr-dsp` block.
    Dsp(DspError),
    /// Refused by an `swr-decoder` component.
    Decoder(DecoderError),
}

impl LinkError {
    /// The error code of the crate (`meteor_lrpt.invalid_configuration`).
    #[must_use]
    pub fn code(&self) -> &'static str {
        "meteor_lrpt.invalid_configuration"
    }
}

impl fmt::Display for LinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration(name) => write!(f, "invalid configuration value `{name}`"),
            Self::Dsp(e) => write!(f, "{e}"),
            Self::Decoder(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for LinkError {}

impl From<DspError> for LinkError {
    fn from(e: DspError) -> Self {
        Self::Dsp(e)
    }
}

impl From<DecoderError> for LinkError {
    fn from(e: DecoderError) -> Self {
        Self::Decoder(e)
    }
}

/// Synchronization thresholds; [`LinkConfig::default`] gives the documented defaults.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkConfig {
    /// Largest marker distance of a candidate and of a confirming marker, symbols.
    pub search_threshold: u32,
    /// Largest marker distance accepted while locked, symbols.
    pub track_threshold: u32,
    /// Markers one frame apart that confirm a lock.
    pub confirm: u32,
    /// Consecutive missed markers tolerated while locked.
    pub tolerate: u32,
    /// Symbols searched on each side of the expected marker while locked.
    pub slip_window: usize,
}

impl Default for LinkConfig {
    /// The values of the GOES-R HRIT frame synchronization (the same 52-symbol coded marker):
    /// search 8, track 16, confirm 2, tolerate 4, slip window 2.
    fn default() -> Self {
        Self {
            search_threshold: 8,
            track_threshold: 16,
            confirm: 2,
            tolerate: 4,
            slip_window: 2,
        }
    }
}

/// The carrier phase a frame was found at, relative to the phase the coded marker expects. In
/// the differential (NRZ-M) modes an inversion is also the encoder state before the marker, so
/// only the phase modulo 180° is meaningful there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Phase {
    /// As received.
    Deg0,
    /// Rotated by 90°.
    Deg90,
    /// Rotated by 180° (inverted).
    Deg180,
    /// Rotated by 270°.
    Deg270,
}

impl Phase {
    fn of(rotated: bool, ambiguity: Ambiguity) -> Self {
        match (rotated, ambiguity) {
            (false, Ambiguity::AsReceived) => Self::Deg0,
            (true, Ambiguity::AsReceived) => Self::Deg90,
            (false, Ambiguity::Inverted) => Self::Deg180,
            (true, Ambiguity::Inverted) => Self::Deg270,
        }
    }

    /// Degrees.
    #[must_use]
    pub fn degrees(self) -> u16 {
        match self {
            Self::Deg0 => 0,
            Self::Deg90 => 90,
            Self::Deg180 => 180,
            Self::Deg270 => 270,
        }
    }
}

/// A frame after correction.
#[derive(Clone, Copy, Debug)]
pub struct CorrectedFrame<'a> {
    /// The data of the block (Reed-Solomon parity removed): 892 octets, the transfer frame. Valid
    /// only when `result.valid`.
    pub data: &'a [u8],
    /// The decoder's outcome (Viterbi and Reed-Solomon figures).
    pub result: CorrectionResult,
    /// What frame synchronization knows about it (its `start` counts the soft symbols of the
    /// synchronizer's stream).
    pub sync: FrameInfo,
    /// The phase it was found at.
    pub phase: Phase,
}

/// The quality metrics of the link (counts are measured; error rates are **estimates**).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinkMetrics {
    /// Lock state of the synchronizer frames are taken from (`Searching` when none locked yet).
    pub state: SyncState,
    /// Phase of the last frame delivered.
    pub phase: Option<Phase>,
    /// Totals of the concatenated decoder: frames, valid, corrected by Reed-Solomon,
    /// uncorrectable, Viterbi corrections and channel symbols, Reed-Solomon corrections.
    pub correction: CorrectionCounters,
    /// Viterbi error rate of the last frame (corrected channel symbols per channel symbol).
    pub last_error_rate: Option<f64>,
    /// Frames lost: gaps of the frame counter between valid frames.
    pub frames_lost: u64,
    /// Counters of the synchronizer at 0°/180°.
    pub sync_direct: SyncCounters,
    /// Counters of the synchronizer at 90°/270°.
    pub sync_rotated: SyncCounters,
    /// Times frames switched from one synchronizer to the other (90° slips of the carrier).
    pub handovers: u64,
}

impl LinkMetrics {
    /// **Estimate:** mean Viterbi error rate over every frame decoded.
    #[must_use]
    pub fn mean_error_rate(&self) -> Option<f64> {
        #[allow(clippy::cast_precision_loss)]
        (self.correction.channel_symbols > 0).then(|| {
            self.correction.viterbi_corrected as f64 / self.correction.channel_symbols as f64
        })
    }
}

/// Frame-counter bookkeeping of one virtual channel.
#[derive(Clone, Copy, Debug)]
struct Counter {
    channel: u8,
    value: u32,
    position: u64,
}

/// Virtual channels tracked for the lost-frame count.
const CHANNELS: usize = 8;

/// The link decoder.
#[derive(Debug)]
pub struct LinkDecoder {
    syncs: [FrameSync; 2],
    rotated: Vec<i8>,
    /// Index of the synchronizer frames are taken from.
    active: Option<usize>,
    /// Per synchronizer: locked, and whether the marker of its last frame was accepted.
    locked: [bool; 2],
    accepted: [bool; 2],
    /// Times frames switched from one synchronizer to the other.
    handovers: u64,
    decoder: ConcatenatedDecoder,
    frame: Vec<i8>,
    /// Pending in-phase value when a call ended between the two values of a channel symbol.
    carry: Option<i8>,
    /// Soft symbols taken.
    position: u64,
    counters: [Option<Counter>; CHANNELS],
    frames_lost: u64,
    last_error_rate: Option<f64>,
    phase: Option<Phase>,
    /// Offset QPSK: the second synchronizer re-pairs the components instead of rotating them.
    offset: bool,
    /// Offset QPSK: the quadrature value of the last pair, the first of the next re-paired pair.
    previous_q: i8,
}

impl LinkDecoder {
    /// A decoder of `mode` with `config`.
    ///
    /// # Errors
    ///
    /// `LinkError` when a threshold is refused by frame synchronization.
    pub fn new(mode: &LrptMode, config: &LinkConfig) -> Result<Self, LinkError> {
        let sync_config = FrameSyncConfig {
            pattern: protocol::sync_pattern(mode)?,
            frame_symbols: protocol::frame_symbols(),
            resolve_inversion: true,
            search_threshold: config.search_threshold,
            track_threshold: config.track_threshold,
            confirm: config.confirm,
            tolerate: config.tolerate,
            slip_window: config.slip_window,
        };
        let decoder = ConcatenatedDecoder::new(&protocol::correction_config(mode)?)?;
        Ok(Self {
            syncs: [FrameSync::new(&sync_config)?, FrameSync::new(&sync_config)?],
            rotated: vec![0; 4096],
            active: None,
            locked: [false; 2],
            accepted: [false; 2],
            handovers: 0,
            frame: vec![0; decoder.frame_symbols()],
            decoder,
            carry: None,
            position: 0,
            counters: [None; CHANNELS],
            frames_lost: 0,
            last_error_rate: None,
            phase: None,
            offset: mode.modulation == Modulation::Oqpsk,
            previous_q: 0,
        })
    }

    /// Takes soft symbols; every corrected frame is passed to `out`, in stream order.
    pub fn push(&mut self, soft: &[i8], out: &mut dyn FnMut(&CorrectedFrame<'_>)) {
        let mut rest = soft;
        // Complete a pair split across calls.
        if let Some(i) = self.carry.take() {
            if let Some((&q, tail)) = rest.split_first() {
                self.push_pairs(&[i, q], out);
                rest = tail;
            } else {
                self.carry = Some(i);
                return;
            }
        }
        let even = rest.len() & !1;
        for chunk in rest[..even].chunks(self.rotated.len()) {
            self.push_pairs(chunk, out);
        }
        if even < rest.len() {
            self.carry = Some(rest[even]);
        }
    }

    /// Whole pairs: the direct stream to synchronizer 0, and to synchronizer 1 the stream with a
    /// 90° rotation undone (`(i, q) → (q, −i)`), or in offset QPSK the components re-paired
    /// (`(q[n−1], −i[n])`, one soft symbol later).
    fn push_pairs(&mut self, pairs: &[i8], out: &mut dyn FnMut(&CorrectedFrame<'_>)) {
        let n = pairs.len();
        let pairs_in = pairs.as_chunks::<2>().0;
        let rotated_out = self.rotated[..n].as_chunks_mut::<2>().0;
        if self.offset {
            for (r, p) in rotated_out.iter_mut().zip(pairs_in) {
                r[0] = self.previous_q;
                r[1] = p[0].saturating_neg();
                self.previous_q = p[1];
            }
        } else {
            for (r, p) in rotated_out.iter_mut().zip(pairs_in) {
                r[0] = p[1];
                r[1] = p[0].saturating_neg();
            }
        }
        let Self {
            syncs,
            rotated,
            active,
            locked,
            accepted,
            handovers,
            decoder,
            frame,
            position,
            counters,
            frames_lost,
            last_error_rate,
            phase,
            ..
        } = self;
        for (index, sync) in syncs.iter_mut().enumerate() {
            let input: &[i8] = if index == 0 { pairs } else { &rotated[..n] };
            let mut handle = |o: SyncOutput<'_>| match o {
                SyncOutput::Transition(t) => {
                    locked[index] = t.to == SyncState::Locked;
                    accepted[index] = locked[index];
                    if locked[index] && active.is_none() {
                        *active = Some(index);
                    } else if !locked[index] && *active == Some(index) {
                        *active = None;
                    }
                }
                SyncOutput::Frame(info, symbols) => {
                    accepted[index] = info.marker_accepted;
                    match *active {
                        Some(a) if a == index => {}
                        // The active synchronizer missed its last marker or lost the lock while
                        // this one tracks a marker: the carrier slipped by 90°.
                        Some(a) if !accepted[a] && info.marker_accepted => {
                            *active = Some(index);
                            *handovers += 1;
                        }
                        None if info.marker_accepted => {
                            *active = Some(index);
                            *handovers += 1;
                        }
                        _ => return,
                    }
                    for (f, &s) in frame.iter_mut().zip(symbols) {
                        *f = match info.ambiguity {
                            Ambiguity::AsReceived => s,
                            Ambiguity::Inverted => s.saturating_neg(),
                        };
                    }
                    let Ok(result) = decoder.decode(frame) else {
                        return;
                    };
                    *last_error_rate = Some(result.error_rate_estimate());
                    let found = Phase::of(index == 1, info.ambiguity);
                    *phase = Some(found);
                    if result.valid {
                        *frames_lost += count_lost(counters, decoder.data(), info.start);
                    }
                    out(&CorrectedFrame {
                        data: decoder.data(),
                        result,
                        sync: *info,
                        phase: found,
                    });
                }
            };
            sync.push(input, &mut handle);
        }
        *position += n as u64;
    }

    /// The quality metrics.
    #[must_use]
    pub fn metrics(&self) -> LinkMetrics {
        let state = match self.active {
            Some(i) => self.syncs[i].state(),
            None => {
                if self.syncs.iter().any(|s| s.state() == SyncState::Lost) {
                    SyncState::Lost
                } else {
                    SyncState::Searching
                }
            }
        };
        LinkMetrics {
            state,
            phase: self.phase,
            correction: self.decoder.counters(),
            last_error_rate: self.last_error_rate,
            frames_lost: self.frames_lost,
            sync_direct: self.syncs[0].counters(),
            sync_rotated: self.syncs[1].counters(),
            handovers: self.handovers,
        }
    }

    /// Soft symbols taken since construction.
    #[must_use]
    pub fn position(&self) -> u64 {
        self.position
    }
}

/// Lost frames before the valid frame `data` (starting at soft symbol `start`) on its virtual
/// channel: the counter step minus one, when the step is at most one more than the frame slots
/// elapsed since the channel's previous frame (a larger jump is a counter reset or another
/// channel's share of the link, not counted).
fn count_lost(counters: &mut [Option<Counter>; CHANNELS], data: &[u8], start: u64) -> u64 {
    let Some(header) = FrameHeader::parse(data) else {
        return 0;
    };
    let frame = protocol::frame_symbols() as u64;
    let slot = counters
        .iter()
        .position(|c| c.is_some_and(|c| c.channel == header.virtual_channel))
        .or_else(|| counters.iter().position(Option::is_none));
    let Some(slot) = slot else {
        return 0;
    };
    let mut lost = 0;
    if let Some(previous) = counters[slot] {
        let step =
            (u64::from(header.counter) + COUNTER_CYCLE - u64::from(previous.value)) % COUNTER_CYCLE;
        // Frame slots elapsed, rounded: a re-acquisition may shift the frame start by a few
        // symbols.
        let carried = (start.saturating_sub(previous.position) + frame / 2) / frame;
        if step > 1 && step <= carried + 1 {
            lost = step - 1;
        }
    }
    counters[slot] = Some(Counter {
        channel: header.virtual_channel,
        value: header.counter,
        position: start,
    });
    lost
}
