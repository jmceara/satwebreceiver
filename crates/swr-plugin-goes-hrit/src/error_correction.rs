// SPDX-License-Identifier: GPL-3.0-or-later

//! Error correction of the GOES-R HRIT frames (task 080): the stage `goes-hrit.error_correction`
//! wraps the concatenated decoder of `swr-decoder` (Viterbi, NRZ-M, marker removal,
//! de-randomization, Reed-Solomon (255,223) interleaved to 4 with dual-basis symbols), configured
//! only from the channel coding of the parameter set ([`crate::protocol::HritCoding`]).
//!
//! Input: the frames of `goes-hrit.frame_sync` (16 384 soft symbols, polarity resolved). Output:
//! the corrected VCDU (`VCDU_OCTETS`, row HRIT-VCDU-07) of every frame that passed Reed-Solomon, flagged
//! `corrected = Some(true)`. A frame Reed-Solomon cannot correct is counted (`decoding_errors`,
//! data error) and **not** forwarded: nothing is repaired by guessing. Statistics: the
//! [`CorrectionReport`] cell, once per reporting interval.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use swr_core::{FrameUnit, Unit, UnitKind};
use swr_decoder::code::ConvolutionalCode;
use swr_decoder::correction::{
    ConcatenatedDecoder, CorrectionConfig, CorrectionCounters, CorrectionResult,
};
use swr_decoder::randomizer::PnSequence;
use swr_decoder::reed_solomon::{GaloisField, InterleavedRs, ReedSolomon, RsParameters};
use swr_plugin::{
    BuildContext, BuildError, DataKind, KnownCounters, Outcome, Output, ParameterDescriptor,
    ParameterError, ParameterSet, ParameterValue, PortAttributes, PortSpec, STAGE_CONTRACT, Stage,
    StageCounters, StageFactory, StageInfo, StageStatus, Version, WellKnown,
};

use crate::protocol::{HritCoding, HritSignal, frame_symbols};

/// Stage kind.
pub const KIND: &str = "goes-hrit.error_correction";

/// The concatenated decoder configuration of `coding`.
///
/// # Errors
///
/// The refusal of `swr-decoder` for a value it does not accept.
pub fn correction_config(
    coding: &HritCoding,
) -> Result<CorrectionConfig, swr_decoder::DecoderError> {
    let code = ConvolutionalCode::new(
        coding.constraint_length,
        &coding.polynomials,
        &[false, false],
    )?;
    let marker = (0..32)
        .map(|i| u8::from((coding.marker >> (31 - i)) & 1 == 1))
        .collect();
    let (field_polynomial, exponent) = coding.rs_field;
    let field = GaloisField::new(field_polynomial)?;
    let basis = (0..i64::from(field.bits()))
        .map(|i| field.power(exponent * i))
        .collect();
    let (n, k) = coding.rs_n_k;
    let rs = ReedSolomon::new(&RsParameters {
        field_polynomial,
        n,
        k,
        first_root: coding.rs_roots.0,
        root_spacing: coding.rs_roots.1,
        dual_basis: Some(basis),
    })?;
    Ok(CorrectionConfig {
        code,
        marker,
        differential: coding.differential,
        block_octets: coding.cvcdu_octets,
        randomizer: Some(PnSequence::new(
            coding.pn.0,
            coding.pn.1,
            coding.cvcdu_octets,
        )?),
        reed_solomon: Some(InterleavedRs::new(rs, coding.rs_depth)?),
    })
}

/// Correction statistics of one reporting interval.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct IntervalStatistics {
    /// Frames decoded in the interval.
    pub frames: u64,
    /// Valid frames in which Reed-Solomon corrected at least one octet.
    pub frames_corrected: u64,
    /// Frames Reed-Solomon could not correct.
    pub frames_uncorrectable: u64,
    /// Octets Reed-Solomon corrected.
    pub rs_symbols_corrected: u64,
    /// Channel symbols the Viterbi decoder corrected.
    pub viterbi_symbols_corrected: u64,
    /// **Estimate** of the channel symbol error rate: Viterbi corrections per channel symbol;
    /// `None` when no frame was decoded in the interval.
    pub channel_error_rate_estimate: Option<f64>,
}

/// A snapshot of the error correction.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CorrectionStatus {
    /// Totals since the stage started (measured; the Viterbi figures are estimates of the channel
    /// errors).
    pub totals: CorrectionCounters,
    /// The last complete reporting interval; `None` before the first.
    pub last_interval: Option<IntervalStatistics>,
    /// Decoder lock (HRIT-LOCK-01): the last frame passed Reed-Solomon; `None` before any frame.
    pub locked: Option<bool>,
}

const ABSENT: u64 = u64::MAX;

/// Shared cell of one error-correction stage: written once per reporting interval (relaxed
/// atomics, no lock on the data path), read at any time.
#[derive(Debug)]
pub struct CorrectionReport {
    interval: Duration,
    totals: [AtomicU64; 8],
    last: [AtomicU64; 6],
    has_interval: AtomicU64,
    locked: AtomicU64,
    /// Origin of `stored_ms`.
    created: Instant,
    /// When the last interval was stored, milliseconds after `created`.
    stored_ms: AtomicU64,
}

impl CorrectionReport {
    /// A cell updated every `interval` of signal (at least 10 ms).
    #[must_use]
    pub fn new(interval: Duration) -> Self {
        Self {
            interval: interval.max(Duration::from_millis(10)),
            totals: std::array::from_fn(|_| AtomicU64::new(0)),
            last: std::array::from_fn(|_| AtomicU64::new(0)),
            has_interval: AtomicU64::new(0),
            locked: AtomicU64::new(ABSENT),
            created: Instant::now(),
            stored_ms: AtomicU64::new(ABSENT),
        }
    }

    /// How long ago the last interval was stored, in wall-clock time; `None` before the first.
    /// An interval is counted in frames of signal, so it is never replaced while no frame arrives
    /// (receiver closed, stream stopped): its age tells a reader it is stale.
    #[must_use]
    pub fn last_interval_age(&self) -> Option<Duration> {
        let stored = self.stored_ms.load(Ordering::Relaxed);
        (stored != ABSENT).then(|| {
            self.created
                .elapsed()
                .saturating_sub(Duration::from_millis(stored))
        })
    }

    /// The reporting interval.
    #[must_use]
    pub fn interval(&self) -> Duration {
        self.interval
    }

    /// The latest status.
    #[must_use]
    pub fn snapshot(&self) -> CorrectionStatus {
        let t = |i: usize| self.totals[i].load(Ordering::Relaxed);
        let l = |i: usize| self.last[i].load(Ordering::Relaxed);
        let rate = l(5);
        CorrectionStatus {
            totals: CorrectionCounters {
                frames: t(0),
                frames_valid: t(1),
                frames_corrected: t(2),
                frames_uncorrectable: t(3),
                viterbi_corrected: t(4),
                channel_symbols: t(5),
                rs_corrected: t(6),
                frames_refused: t(7),
            },
            last_interval: (self.has_interval.load(Ordering::Relaxed) == 1).then(|| {
                IntervalStatistics {
                    frames: l(0),
                    frames_corrected: l(1),
                    frames_uncorrectable: l(2),
                    rs_symbols_corrected: l(3),
                    viterbi_symbols_corrected: l(4),
                    channel_error_rate_estimate: (rate != ABSENT).then(|| f64::from_bits(rate)),
                }
            }),
            locked: match self.locked.load(Ordering::Relaxed) {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            },
        }
    }

    fn store_totals(&self, c: &CorrectionCounters, locked: Option<bool>) {
        for (slot, value) in self.totals.iter().zip([
            c.frames,
            c.frames_valid,
            c.frames_corrected,
            c.frames_uncorrectable,
            c.viterbi_corrected,
            c.channel_symbols,
            c.rs_corrected,
            c.frames_refused,
        ]) {
            slot.store(value, Ordering::Relaxed);
        }
        self.locked
            .store(locked.map_or(ABSENT, u64::from), Ordering::Relaxed);
    }

    fn store_interval(&self, now: &CorrectionCounters, before: &CorrectionCounters) {
        let frames = now.frames - before.frames;
        let symbols = now.channel_symbols - before.channel_symbols;
        let viterbi = now.viterbi_corrected - before.viterbi_corrected;
        #[allow(clippy::cast_precision_loss)]
        let rate = if symbols == 0 {
            ABSENT
        } else {
            (viterbi as f64 / symbols as f64).to_bits()
        };
        for (slot, value) in self.last.iter().zip([
            frames,
            now.frames_corrected - before.frames_corrected,
            now.frames_uncorrectable - before.frames_uncorrectable,
            now.rs_corrected - before.rs_corrected,
            viterbi,
            rate,
        ]) {
            slot.store(value, Ordering::Relaxed);
        }
        self.has_interval.store(1, Ordering::Relaxed);
        let stored = u64::try_from(self.created.elapsed().as_millis()).unwrap_or(ABSENT - 1);
        self.stored_ms.store(stored, Ordering::Relaxed);
    }
}

impl Default for CorrectionReport {
    /// Interval of 1 s.
    fn default() -> Self {
        Self::new(Duration::from_secs(1))
    }
}

/// The factory of `goes-hrit.error_correction`.
pub struct ErrorCorrectionFactory {
    coding: HritCoding,
    frames_per_second: f64,
    report: Arc<CorrectionReport>,
}

impl ErrorCorrectionFactory {
    /// A factory for `signal` and `coding` whose stages publish into `report`.
    #[must_use]
    pub fn new(signal: &HritSignal, coding: &HritCoding, report: Arc<CorrectionReport>) -> Self {
        #[allow(clippy::cast_precision_loss)]
        let frames_per_second = signal.symbol_rate / frame_symbols() as f64;
        Self {
            coding: *coding,
            frames_per_second,
            report,
        }
    }
}

fn refused(reason: &str) -> BuildError {
    BuildError {
        code: "goes_hrit.stage_build_failed",
        message: format!("error correction: {reason}"),
    }
}

impl StageFactory for ErrorCorrectionFactory {
    fn kind(&self) -> &str {
        KIND
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &[]
    }

    fn build(
        &self,
        _parameters: &ParameterSet,
        _context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        let config = correction_config(&self.coding).map_err(|e| refused(&e.to_string()))?;
        let decoder = ConcatenatedDecoder::new(&config).map_err(|e| refused(&e.to_string()))?;
        let frame = decoder.frame_symbols();
        let data = decoder.data_octets();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let interval =
            ((self.report.interval().as_secs_f64() * self.frames_per_second).round() as u64).max(1);
        Ok(Box::new(ErrorCorrectionStage {
            info: StageInfo {
                kind: KIND.to_owned(),
                name: "Error correction".to_owned(),
                version: Version::new(1, 0, 0),
                contract: STAGE_CONTRACT,
                input: Some(PortSpec {
                    kind: DataKind::Frames,
                    attributes: PortAttributes {
                        sample_format: None,
                        unit_size: Some(frame),
                    },
                    max_unit: frame,
                }),
                output: Some(PortSpec {
                    kind: DataKind::Frames,
                    attributes: PortAttributes {
                        sample_format: None,
                        unit_size: Some(data),
                    },
                    max_unit: data,
                }),
                max_outputs_per_input: 1,
            },
            decoder,
            symbols: vec![0; frame],
            counters: StageCounters::default(),
            sequence: 0,
            locked: None,
            report: Arc::clone(&self.report),
            interval,
            since_report: 0,
            reported: CorrectionCounters::default(),
        }))
    }
}

/// The stage.
struct ErrorCorrectionStage {
    info: StageInfo,
    decoder: ConcatenatedDecoder,
    symbols: Vec<i8>,
    counters: StageCounters,
    sequence: u64,
    locked: Option<bool>,
    report: Arc<CorrectionReport>,
    interval: u64,
    since_report: u64,
    reported: CorrectionCounters,
}

impl ErrorCorrectionStage {
    fn publish(&mut self, force: bool) {
        self.since_report += 1;
        if force || self.since_report >= self.interval {
            let now = self.decoder.counters();
            self.report.store_totals(&now, self.locked);
            self.report.store_interval(&now, &self.reported);
            self.reported = now;
            self.since_report = 0;
        }
    }

    fn write(&mut self, input: &FrameUnit, result: &CorrectionResult, output: &mut Output) -> bool {
        let spare = match output.spare(UnitKind::Frame) {
            Some(Unit::Frame(unit)) => Some(unit),
            _ => None,
        };
        let Some(mut unit) =
            spare.or_else(|| FrameUnit::with_bound(self.decoder.data_octets()).ok())
        else {
            return false;
        };
        if unit.set(self.decoder.data()).is_err() {
            return false;
        }
        unit.sync_errors = input.sync_errors;
        unit.ambiguity = input.ambiguity;
        unit.corrected = Some(true);
        unit.header.sequence = self.sequence;
        unit.header.time = input.header.time;
        unit.header.quality.snr_db = input.header.quality.snr_db;
        unit.header.quality.corrected = Some(result.rs_corrected);
        #[allow(clippy::cast_possible_truncation)]
        {
            unit.header.quality.error_rate = Some(result.error_rate_estimate() as f32);
        }
        self.sequence += 1;
        output.push(Unit::Frame(unit)).is_none()
    }
}

impl Stage for ErrorCorrectionStage {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        if output.room() == 0 {
            return Outcome::OutputFull;
        }
        self.counters.units_in += 1;
        let header = input.header();
        if header.discontinuity {
            output.mark_discontinuity();
        }
        let Unit::Frame(frame) = input else {
            self.counters.data_errors += 1;
            return Outcome::DataError { count: 1 };
        };
        let data = frame.data();
        if data.len() != self.symbols.len() {
            self.counters.data_errors += 1;
            return Outcome::DataError { count: 1 };
        }
        for (s, &b) in self.symbols.iter_mut().zip(data) {
            *s = b.cast_signed();
        }
        let Ok(result) = self.decoder.decode(&self.symbols) else {
            self.counters.data_errors += 1;
            return Outcome::DataError { count: 1 };
        };
        // A change of the decoder lock is published at once.
        let changed = self.locked != Some(result.valid);
        self.locked = Some(result.valid);
        if !result.valid {
            self.counters.data_errors += 1;
            self.publish(changed);
            return Outcome::DataError { count: 1 };
        }
        let written = self.write(frame, &result, output);
        self.publish(changed);
        if !written {
            self.counters.data_errors += 1;
            return Outcome::DataError { count: 1 };
        }
        self.counters.units_out += 1;
        Outcome::Processed
    }

    fn flush(&mut self, _output: &mut Output) -> Outcome {
        let now = self.decoder.counters();
        self.report.store_totals(&now, self.locked);
        Outcome::Processed
    }

    fn reset(&mut self) {
        self.decoder.reset();
        self.counters = StageCounters::default();
        self.sequence = 0;
        self.locked = None;
        self.since_report = 0;
        self.reported = CorrectionCounters::default();
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        // The stage has no parameter.
        Err(ParameterError::Unknown)
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }

    fn status(&self) -> StageStatus {
        // HRIT-LOCK-01: locked while Reed-Solomon corrects the frames.
        if self.locked == Some(true) {
            StageStatus::Nominal
        } else {
            StageStatus::LockLost
        }
    }

    fn well_known(&self) -> &'static [WellKnown] {
        &[WellKnown::DecodingErrors]
    }

    fn known_counters(&self, out: &mut KnownCounters) {
        out.set(
            WellKnown::DecodingErrors,
            self.decoder.counters().frames_uncorrectable,
        );
    }
}
