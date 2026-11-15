// SPDX-License-Identifier: GPL-3.0-or-later

//! The GOES-R HRIT demodulator stages (task 078) on the reference IQ recordings of task 077
//! (`tests/data/goes-hrit/README.md`), read through the IQ file source of the SDR-HAL, converted
//! like `engine.convert` and run through the six stages of `swr-plugin-goes-hrit`.
//!
//! The soft symbols are compared with those goesrecv produced from the same recording
//! (`goes19-hrit-softbits-nominal`, Goestools `80ece1a`): for every frame goesrecv decoded, the
//! two streams are aligned (offset and the 180° ambiguity searched near the previous frame's
//! alignment) and the share of equal hard decisions over the frame's 16 384 symbols is measured.
//! Two demodulators never give identical symbols on a noisy signal; the tolerance is stated in
//! `docs/modules/swr-plugin-goes-hrit.md#validation-with-the-reference-recordings`.
//!
//! External data only (ignored by default; "Not executed" when a file is absent):
//!
//! ```text
//! cargo test -p satwebreceiver --release --test goes_hrit_demodulation -- --ignored --nocapture
//! ```
//!
//! The constellation view (task 228) on the nominal recording: frames copied on request, two
//! clusters, a MER while locked, and soft symbols bit-exact with those of a chain nobody watches.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;
#[path = "../src/constellation.rs"]
#[allow(dead_code)]
mod constellation;

use common::reference_sets::{self, external_input, metric, root};
use swr_core::{Cf32, PerformanceProfile, ProfileId, SelectionReason};
use swr_plugin::{ParameterValue, StageStatus};
use swr_plugin_goes_hrit::demod::testing::StageChain;
use swr_plugin_goes_hrit::demod::{DemodStage, DemodulatorEstimates};

/// Symbols per CADU (HRIT-FRAME-01: 8192 bits, rate 1/2 coded).
const FRAME_SYMBOLS: usize = 16_384;

struct Demodulated {
    soft: Vec<i8>,
    estimates: DemodulatorEstimates,
    lock_lost: Vec<String>,
    data_errors: u64,
    seconds: f64,
}

fn demodulate(id: &str, overrides: &[(DemodStage, &str, ParameterValue)]) -> Demodulated {
    let m = reference_sets::manifest(&root().join(id));
    let rate = m["signal"]["sample_rate"].as_f64().unwrap();
    let profile =
        PerformanceProfile::catalog(ProfileId::RaspberryPi4, SelectionReason::Board, None);
    let mut chain = StageChain::new(rate, &profile, overrides).unwrap();
    let mut soft = Vec::with_capacity(60_000_000);
    let mut work = vec![Cf32::default(); 1 << 16];
    let mut samples = 0u64;
    let start = std::time::Instant::now();
    reference_sets::stream_recording(id, &mut |block, discontinuity| {
        let work = &mut work[..block.len()];
        swr_dsp::cs16_to_cf32(block, work).unwrap();
        // The file source marks its first block; a stream start is not a gap.
        chain.push(work, discontinuity && samples > 0, &mut |s| {
            soft.extend_from_slice(s);
        });
        samples += block.len() as u64;
    });
    let elapsed = start.elapsed().as_secs_f64();
    let seconds = samples as f64 / rate;
    println!(
        "{id}: {samples} samples ({seconds:.1} s of signal) in {elapsed:.1} s with the file read \
         ({:.1}x real time), {} soft symbols",
        seconds / elapsed,
        soft.len()
    );
    Demodulated {
        estimates: chain.telemetry().snapshot(),
        lock_lost: chain
            .stages()
            .iter()
            .filter(|s| s.status() == StageStatus::LockLost)
            .map(|s| s.info().kind.clone())
            .collect(),
        data_errors: chain.data_errors(),
        soft,
        seconds,
    }
}

fn check_count(id: &str, d: &Demodulated) {
    let m = reference_sets::manifest(&root().join(id));
    let (min, max) = metric(&m, "soft_symbols");
    let n = d.soft.len() as u64;
    assert!(
        min.is_none_or(|v| n >= v) && max.is_none_or(|v| n <= v),
        "{id}: {n} soft symbols outside [{min:?}, {max:?}]"
    );
    assert_eq!(d.data_errors, 0, "{id}: data errors");
}

/// Estimate of `Es/N0` (dB) from soft symbols by the second- and fourth-moment method for real
/// BPSK in real Gaussian noise: `S = √((3·M2² − M4)/2)`, `N = M2 − S`, `Es/N0 = S / (2N)`.
/// Clipping at ±127 is ignored (under 0.01 % of the values).
fn es_n0_db(soft: &[i8]) -> f64 {
    let n = soft.len() as f64;
    let m2 = soft.iter().map(|&s| f64::from(s).powi(2)).sum::<f64>() / n;
    let m4 = soft.iter().map(|&s| f64::from(s).powi(4)).sum::<f64>() / n;
    let s = ((3.0 * m2 * m2 - m4) / 2.0).max(0.0).sqrt();
    let noise = (m2 - s).max(f64::MIN_POSITIVE);
    10.0 * (s / (2.0 * noise)).log10()
}

/// goesrecv's soft bits and the frames it decoded (offset of the frame's first symbol).
fn reference() -> (Vec<i8>, Vec<usize>) {
    let id = "goes19-hrit-softbits-nominal";
    let path = external_input(id, "softbits.s8");
    let soft: Vec<i8> = std::fs::read(path)
        .unwrap()
        .into_iter()
        .map(|b| b as i8)
        .collect();
    let frames = std::fs::read_to_string(root().join(id).join("expected/frames.csv")).unwrap();
    let mut header = None;
    let mut ok_offsets = Vec::new();
    for line in frames.lines() {
        let fields: Vec<&str> = line.split(',').collect();
        let Some(h) = &header else {
            header = Some(fields.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
            continue;
        };
        let at = |name: &str| fields[h.iter().position(|c| c == name).unwrap()];
        if at("ok") == "1" {
            ok_offsets.push(at("offset").parse().unwrap());
        }
    }
    (soft, ok_offsets)
}

/// Agreement of our hard decisions with goesrecv's, frame by frame.
#[derive(Debug, Default)]
struct Agreement {
    /// Frames of the reference inside our stream.
    frames: usize,
    /// Frames aligned (offset found).
    aligned: usize,
    /// Share of equal decisions per aligned frame, sorted.
    shares: Vec<f64>,
    /// Changes of alignment between consecutive frames (symbol slips of either demodulator).
    slips: usize,
}

impl Agreement {
    fn quantile(&self, q: f64) -> f64 {
        if self.shares.is_empty() {
            return 0.0;
        }
        self.shares[((self.shares.len() - 1) as f64 * q).round() as usize]
    }

    fn at_least(&self, share: f64) -> f64 {
        self.shares.iter().filter(|&&s| s >= share).count() as f64 / self.frames.max(1) as f64
    }
}

/// Equal hard decisions between `ours[j..]` and `reference[i..]` over `len` symbols.
fn equal(ours: &[i8], reference: &[i8], i: usize, j: usize, len: usize) -> usize {
    ours[j..j + len]
        .iter()
        .zip(&reference[i..i + len])
        .filter(|(a, b)| (**a >= 0) == (**b >= 0))
        .count()
}

/// Best alignment `j = i + delta` within `range` around `center` on `probe` symbols: the delta,
/// whether inverted, and the share of the better polarity.
fn align(
    ours: &[i8],
    reference: &[i8],
    i: usize,
    center: i64,
    range: i64,
    probe: usize,
) -> Option<(i64, bool, f64)> {
    let mut best: Option<(i64, bool, f64)> = None;
    for delta in center - range..=center + range {
        let j = i as i64 + delta;
        if j < 0 || j as usize + probe > ours.len() {
            continue;
        }
        let e = equal(ours, reference, i, j as usize, probe) as f64 / probe as f64;
        let (inverted, share) = if e >= 0.5 {
            (false, e)
        } else {
            (true, 1.0 - e)
        };
        if best.is_none_or(|b| share > b.2) {
            best = Some((delta, inverted, share));
        }
    }
    best
}

fn compare(ours: &[i8], reference: &[i8], frames: &[usize]) -> Agreement {
    let mut result = Agreement::default();
    let mut previous: Option<i64> = None;
    for &offset in frames {
        if offset + FRAME_SYMBOLS > reference.len() {
            continue;
        }
        // A frame counts when our stream can hold it at the current alignment.
        let center = previous.unwrap_or(0);
        if offset as i64 + center + FRAME_SYMBOLS as i64 > ours.len() as i64 {
            continue;
        }
        result.frames += 1;
        let found = match previous {
            None => align(ours, reference, offset, 0, 60_000, 4096),
            Some(p) => align(ours, reference, offset, p, 48, 2048),
        };
        let Some((delta, inverted, share)) = found else {
            continue;
        };
        if share < 0.8 {
            continue;
        }
        if previous.is_some_and(|p| p != delta) {
            result.slips += 1;
        }
        previous = Some(delta);
        let j = (offset as i64 + delta) as usize;
        if j + FRAME_SYMBOLS > ours.len() {
            continue;
        }
        let e = equal(ours, reference, offset, j, FRAME_SYMBOLS);
        let e = if inverted { FRAME_SYMBOLS - e } else { e };
        result.aligned += 1;
        result.shares.push(e as f64 / FRAME_SYMBOLS as f64);
    }
    result.shares.sort_by(f64::total_cmp);
    result
}

fn report(id: &str, d: &Demodulated, a: &Agreement) {
    println!(
        "{id}: Es/N0 estimate {:.2} dB (steady part); frames {} aligned {} slips {}; agreement \
         min {:.4} p05 {:.4} median {:.4}; frames >= 0.95: {:.4}, >= 0.90: {:.4}",
        es_n0_db(&d.soft[d.soft.len() / 10..]),
        a.frames,
        a.aligned,
        a.slips,
        a.quantile(0.0),
        a.quantile(0.05),
        a.quantile(0.5),
        a.at_least(0.95),
        a.at_least(0.90),
    );
    println!("{id}: estimates at the end: {:?}", d.estimates);
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-nominal, goes19-hrit-softbits-nominal"]
fn ext_goes19_hrit_iq_nominal_gives_the_soft_symbols_of_the_reference() {
    let id = "goes19-hrit-iq-nominal";
    let d = demodulate(id, &[]);
    check_count(id, &d);
    let (reference, frames) = reference();
    let a = compare(&d.soft, &reference, &frames);
    report(id, &d, &a);
    // Tolerance (docs/modules/swr-plugin-goes-hrit.md#validation-with-the-reference-recordings).
    assert_eq!(
        a.frames,
        frames.len(),
        "every decoded frame lies in our stream"
    );
    assert!(a.at_least(0.98) >= 0.999, "{a:?}");
    assert!(a.quantile(0.5) >= 0.985, "{a:?}");
    assert!(a.slips <= 2, "{a:?}");
    let e = d.estimates;
    assert_eq!(e.carrier_locked, Some(true), "{e:?}");
    assert_eq!(e.timing_locked, Some(true), "{e:?}");
    assert!(d.lock_lost.is_empty(), "{:?}", d.lock_lost);
    assert!(e.carrier_offset_hz.unwrap().abs() < 20_000.0, "{e:?}");
    assert!(e.symbol_rate_offset_ppm.unwrap().abs() < 2_000.0, "{e:?}");
    assert!(d.seconds > 59.0);
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-nominal-awgn25, goes19-hrit-softbits-nominal"]
fn ext_goes19_hrit_iq_marginal_gives_the_soft_symbols_of_the_reference() {
    // The marginal set is the first 20 s of the nominal recording with added noise: goesrecv's
    // soft bits of the nominal recording are the reference for the same 20 s.
    let id = "goes19-hrit-iq-nominal-awgn25";
    let d = demodulate(id, &[]);
    check_count(id, &d);
    let (reference, frames) = reference();
    let a = compare(&d.soft, &reference, &frames);
    report(id, &d, &a);
    assert!(a.frames > 1_000, "{a:?}");
    assert!(a.at_least(0.95) >= 0.999, "{a:?}");
    assert!(a.quantile(0.5) >= 0.96, "{a:?}");
    assert!(a.slips <= 2, "{a:?}");
    assert_eq!(d.estimates.carrier_locked, Some(true), "{:?}", d.estimates);
    assert_eq!(d.estimates.timing_locked, Some(true), "{:?}", d.estimates);
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-degraded"]
fn ext_goes19_hrit_iq_degraded_reports_no_lock() {
    // No usable signal (goesrecv decoded no frame): the stages keep running, report the loss of
    // lock, and still deliver one soft symbol per symbol period.
    let id = "goes19-hrit-iq-degraded";
    let d = demodulate(id, &[]);
    check_count(id, &d);
    println!("{id}: estimates at the end: {:?}", d.estimates);
    assert_eq!(d.estimates.carrier_locked, Some(false), "{:?}", d.estimates);
    assert!(
        d.lock_lost.iter().any(|k| k == "goes-hrit.carrier"),
        "{:?}",
        d.lock_lost
    );
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-noise"]
fn ext_goes19_hrit_iq_noise_reports_no_lock() {
    let id = "goes19-hrit-iq-noise";
    let d = demodulate(id, &[]);
    check_count(id, &d);
    println!("{id}: estimates at the end: {:?}", d.estimates);
    assert_eq!(d.estimates.carrier_locked, Some(false), "{:?}", d.estimates);
    assert_eq!(d.estimates.timing_locked, Some(false), "{:?}", d.estimates);
    assert_eq!(d.lock_lost, ["goes-hrit.carrier", "goes-hrit.timing"]);
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-nominal, goes19-hrit-softbits-nominal"]
fn ext_goes19_hrit_roll_off_comparison() {
    // Divergence D1 of docs/protocols/goes-hrit.md: the matched filter with the official roll-off
    // (0.3) and with the implementations' (0.5), on the same recording. Recorded, not decided
    // here: the bit error rate needs the decoder (task 080).
    let id = "goes19-hrit-iq-nominal";
    let (reference, frames) = reference();
    for roll_off in [0.3, 0.5] {
        let d = demodulate(
            id,
            &[(
                DemodStage::MatchedFilter,
                "roll_off",
                ParameterValue::Float(roll_off),
            )],
        );
        let a = compare(&d.soft, &reference, &frames);
        println!("roll-off {roll_off}:");
        report(id, &d, &a);
        assert!(a.at_least(0.98) >= 0.999, "roll-off {roll_off}: {a:?}");
    }
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-nominal"]
fn ext_the_constellation_of_the_nominal_recording_changes_no_symbol_and_gives_a_mer() {
    let id = "goes19-hrit-iq-nominal";
    let m = reference_sets::manifest(&root().join(id));
    let rate = m["signal"]["sample_rate"].as_f64().unwrap();
    let profile =
        PerformanceProfile::catalog(ProfileId::RaspberryPi4, SelectionReason::Board, None);
    let mut plain = StageChain::new(rate, &profile, &[]).unwrap();
    let mut watched = StageChain::new(rate, &profile, &[]).unwrap();
    let telemetry = std::sync::Arc::clone(watched.telemetry());
    let mut work = vec![Cf32::default(); 1 << 16];
    let (mut ours, mut seen) = (Vec::new(), Vec::new());
    let (mut compared, mut samples) = (0usize, 0u64);
    let (mut plain_time, mut watched_time) = (0f64, 0f64);
    let mut raw = Vec::new();
    let mut mers = Vec::new();
    let mut frames = 0usize;
    // Histogram of the normalized in-phase components of the locked frames, 0.1 wide from −2.
    let mut histogram = [0u64; 40];
    // Soft symbols kept for the independent Es/N0 estimate (moments method).
    let mut kept = Vec::new();
    reference_sets::stream_recording(id, &mut |block, discontinuity| {
        let work = &mut work[..block.len()];
        swr_dsp::cs16_to_cf32(block, work).unwrap();
        let gap = discontinuity && samples > 0;
        let started = std::time::Instant::now();
        plain.push(work, gap, &mut |s| ours.extend_from_slice(s));
        plain_time += started.elapsed().as_secs_f64();
        let started = std::time::Instant::now();
        watched.push(work, gap, &mut |s| seen.extend_from_slice(s));
        watched_time += started.elapsed().as_secs_f64();
        samples += block.len() as u64;
        // The reader: as the monitoring and the channel do, take the frame, then ask again.
        if telemetry.constellation().take(&mut raw) {
            frames += 1;
            let view = constellation::frame(
                String::new(),
                std::time::SystemTime::now(),
                constellation::locked(&telemetry.snapshot()),
                &raw,
            );
            if let Some(mer) = view.mer_db {
                mers.push(mer);
                for p in &view.points {
                    let bin = ((p.re + 2.0) * 10.0).floor();
                    if (0.0..40.0).contains(&bin) {
                        histogram[bin as usize] += 1;
                    }
                }
            }
        }
        telemetry.constellation().request();
        // Bit-exact so far; the compared prefix is dropped to bound the memory.
        let n = ours.len().min(seen.len());
        assert_eq!(ours[..n], seen[..n], "soft symbols differ after {compared}");
        if compared >= 10_000_000 && kept.len() < 5_000_000 {
            kept.extend_from_slice(&seen[..n]);
        }
        compared += n;
        ours.drain(..n);
        seen.drain(..n);
    });
    assert_eq!(ours, seen);
    mers.sort_by(f64::total_cmp);
    let median = mers.get(mers.len() / 2).copied().unwrap();
    let es_n0 = es_n0_db(&kept);
    // Two clusters: the in-phase density peaks near ±1 and dips at 0.
    let peak = histogram[29] + histogram[30] + histogram[9] + histogram[10];
    let middle = histogram[19] + histogram[20];
    println!(
        "{id}: {compared} soft symbols bit-exact, {frames} constellation frames, {} with a MER \
         (median {median:.2} dB, min {:?}, max {:?}; Es/N0 from the soft symbols {es_n0:.2} dB); \
         in-phase density near ±1 {}, near 0 {}; processing {plain_time:.1} s without the view, \
         {watched_time:.1} s with it",
        mers.len(),
        mers.first(),
        mers.last(),
        peak / 2,
        middle
    );
    assert!(compared > 50_000_000, "{compared}");
    assert!(frames >= 20, "{frames}");
    assert!(mers.len() * 10 >= frames * 9, "{} of {frames}", mers.len());
    // The MER agrees with the independent estimate of the soft symbols (both ~3 dB: the
    // recording is a low-SNR one, docs/modules/swr-plugin-goes-hrit.md).
    assert!((median - es_n0).abs() < 1.0, "{median} vs {es_n0}");
    assert!(peak / 2 > middle * 3 / 2, "{histogram:?}");
    // Timing: the view adds no measurable cost (within the run-to-run spread).
    assert!(
        watched_time < plain_time * 1.15 + 0.5,
        "{watched_time} vs {plain_time}"
    );
}
