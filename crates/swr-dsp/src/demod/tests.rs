// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the demodulation blocks. Every signal is **synthetic**, generated in the test with a
//! fixed seed (`testing`): BPSK with a root-raised-cosine pulse, known carrier, phase and timing
//! offsets and a known `Es/N0`.

#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::float_cmp
)]

use std::f64::consts::PI;

use proptest::prelude::*;
use swr_core::Cf32;

use super::testing::{BpskSpec, Rng, bpsk_ser, bpsk_signal, compare_symbols, erfc};
use super::*;
use crate::filter::{Fir, root_raised_cosine};

/// Sample rate of the synthetic tests (2 samples per symbol of a 927 000 symbols/s signal).
const FS: f64 = 1_854_000.0;

fn costas_config() -> CostasConfig {
    CostasConfig {
        loop_bandwidth: 0.004,
        damping: std::f64::consts::FRAC_1_SQRT_2,
        max_offset_hz: 150_000.0,
        lock_window: 4096,
        lock_on: 0.25,
        lock_off: 0.15,
    }
}

fn sync_config(sps: f64) -> SymbolSyncConfig {
    SymbolSyncConfig {
        samples_per_symbol: sps,
        loop_bandwidth: 0.001,
        damping: std::f64::consts::FRAC_1_SQRT_2,
        max_deviation: 0.002,
        interpolator_taps: 8,
        interpolator_phases: 128,
        interpolator_bandwidth: 0.4,
        lock_window: 8192,
        lock_on: 0.82,
        lock_off: 0.80,
    }
}

fn soft_config() -> SoftConfig {
    SoftConfig {
        target_mean_abs: 44.0,
        time_constant_symbols: 4096.0,
    }
}

/// The demodulator chain at 2 samples per symbol: gain control, carrier, matched filter, timing.
struct Chain {
    agc: Agc,
    costas: CostasLoop,
    rrc: Fir<f32>,
    sync: SymbolSync,
    work: Vec<Cf32>,
    filtered: Vec<Cf32>,
}

impl Chain {
    fn new(roll_off: f64) -> Self {
        let taps = root_raised_cosine(2, roll_off, 16).unwrap();
        Self {
            agc: Agc::new(FS, &AgcConfig::default()).unwrap(),
            costas: CostasLoop::new(FS, &costas_config()).unwrap(),
            rrc: Fir::new(&taps).unwrap(),
            sync: SymbolSync::new(&sync_config(2.0), 16_384).unwrap(),
            work: vec![Cf32::default(); 16_384],
            filtered: vec![Cf32::default(); 16_384],
        }
    }

    fn run(&mut self, input: &[Cf32]) -> Vec<Cf32> {
        let mut symbols = Vec::new();
        let mut out = vec![Cf32::default(); self.sync.max_outputs(16_384)];
        for block in input.chunks(16_384) {
            let work = &mut self.work[..block.len()];
            self.agc.process_into(block, work).unwrap();
            self.costas.process(work);
            let filtered = &mut self.filtered[..block.len()];
            self.rrc.process(work, filtered).unwrap();
            let n = self.sync.process(filtered, &mut out).unwrap();
            symbols.extend_from_slice(&out[..n]);
        }
        symbols
    }
}

fn real_parts(symbols: &[Cf32]) -> Vec<f32> {
    symbols.iter().map(|s| s.re).collect()
}

fn tone(len: usize, frequency: f64, amplitude: f32) -> Vec<Cf32> {
    (0..len)
        .map(|n| {
            let a = 2.0 * PI * frequency * n as f64;
            Cf32::new(amplitude * a.cos() as f32, amplitude * a.sin() as f32)
        })
        .collect()
}

#[test]
fn loop_gains_follow_the_second_order_formula() {
    let g = LoopGains::new(0.01, 0.707).unwrap();
    let d = 1.0 + 2.0 * 0.707 * 0.01 + 0.0001;
    assert!((g.proportional - 4.0 * 0.707 * 0.01 / d).abs() < 1e-15);
    assert!((g.integral - 4.0 * 0.0001 / d).abs() < 1e-15);
    assert!(LoopGains::new(0.0, 0.7).is_err());
    assert!(LoopGains::new(1.0, 0.7).is_err());
    assert!(LoopGains::new(0.1, 0.0).is_err());
    assert!(LoopGains::new(f64::NAN, 0.7).is_err());
}

#[test]
fn lock_detector_has_hysteresis() {
    let mut lock = LockDetector::new(0.5, 0.3).unwrap();
    assert!(!lock.locked() && lock.metric().is_none());
    lock.update(0.4);
    assert!(!lock.locked());
    lock.update(0.5);
    assert!(lock.locked());
    lock.update(0.35);
    assert!(lock.locked(), "between the thresholds the state holds");
    lock.update(0.29);
    assert!(!lock.locked());
    assert_eq!(lock.metric(), Some(0.29));
    lock.reset();
    assert!(!lock.locked() && lock.metric().is_none());
    assert!(LockDetector::new(0.3, 0.5).is_err());
}

#[test]
fn agc_brings_any_level_to_the_target() {
    for amplitude in [1e-3f32, 0.05, 0.9] {
        let mut agc = Agc::new(FS, &AgcConfig::default()).unwrap();
        // 10 time constants of a constant-magnitude signal.
        let mut samples = tone(185_400, 0.01, amplitude);
        agc.process(&mut samples);
        let tail = &samples[samples.len() - 1000..];
        for s in tail {
            let m = s.re.hypot(s.im);
            assert!((m - 1.0).abs() < 1e-3, "amplitude {amplitude}: {m}");
        }
        assert!((agc.level() - amplitude).abs() < amplitude * 1e-3);
        assert!((agc.gain() - 1.0 / amplitude).abs() < 1e-3 / amplitude);
    }
}

#[test]
fn agc_gain_changes_no_faster_than_its_time_constants() {
    let config = AgcConfig {
        attack_s: 0.001,
        decay_s: 0.01,
        ..AgcConfig::default()
    };
    let mut agc = Agc::new(FS, &config).unwrap();
    let mut settle = tone(100_000, 0.01, 0.1);
    agc.process(&mut settle);
    // A step up by 10: the level rises with the attack constant (1 854 samples).
    let mut up = tone(20_000, 0.01, 1.0);
    agc.process(&mut up);
    let at = |s: &[Cf32], n: usize| s[n].re.hypot(s[n].im);
    // After one attack constant the excess is e⁻¹ of the step: level 0.1 + 0.9·(1 − e⁻¹).
    let expected = 1.0 / (0.1 + 0.9 * (1.0 - (-1.0f32).exp()));
    assert!((at(&up, 1854) - expected).abs() < 0.01, "{}", at(&up, 1854));
    assert!((at(&up, 19_999) - 1.0).abs() < 1e-3);
    // A step down by 10: the decay constant is 10 times longer.
    let mut down = tone(200_000, 0.01, 0.1);
    agc.process(&mut down);
    let expected = 0.1 / (0.1 + 0.9 * (-1.0f32).exp());
    assert!(
        (at(&down, 18_540) - expected).abs() < 0.01,
        "{}",
        at(&down, 18_540)
    );
    assert!((at(&down, 199_999) - 1.0).abs() < 1e-3);
}

#[test]
fn agc_bounds_the_gain_and_survives_silence() {
    let mut agc = Agc::new(FS, &AgcConfig::default()).unwrap();
    let mut silence = vec![Cf32::default(); 1000];
    agc.process(&mut silence);
    assert!(silence.iter().all(|s| s.re == 0.0 && s.im == 0.0));
    assert_eq!(agc.gain(), 1e3);
    let mut tiny = tone(200_000, 0.01, 1e-6);
    agc.process(&mut tiny);
    assert_eq!(agc.gain(), 1e3, "bounded at +60 dB");
    let mut short = [Cf32::default(); 2];
    assert!(agc.process_into(&silence, &mut short).is_err());
    for bad in [
        AgcConfig {
            target: 0.0,
            ..AgcConfig::default()
        },
        AgcConfig {
            attack_s: 1e-9,
            ..AgcConfig::default()
        },
        AgcConfig {
            min_gain: 2.0,
            max_gain: 1.0,
            ..AgcConfig::default()
        },
    ] {
        assert!(Agc::new(FS, &bad).is_err());
    }
    assert!(Agc::new(0.0, &AgcConfig::default()).is_err());
}

#[test]
fn interpolator_at_zero_is_the_impulse_and_follows_band_limited_tones() {
    let interp = MmseInterpolator::new(8, 128, 0.4).unwrap();
    assert_eq!(interp.delay(), 3);
    for (k, h) in interp.phase_taps(0.0).iter().enumerate() {
        let expected = if k == 3 { 1.0 } else { 0.0 };
        assert!((h - expected).abs() < 1e-5, "tap {k}: {h}");
    }
    for (k, h) in interp.phase_taps(1.0).iter().enumerate() {
        let expected = if k == 4 { 1.0 } else { 0.0 };
        assert!((h - expected).abs() < 1e-5, "tap {k}: {h}");
    }
    // Worst error over μ (full scale 1) for tones inside the design band. Measured with 8 taps,
    // 128 phases, band 0.4: 0.0038, 0.0116, 0.0205, 0.0346 (the least-squares fit spreads its error
    // over the band; the phase step adds at most 2π·f/256). Tolerance: measured + 20 %.
    for (frequency, tolerance) in [
        (0.05, 4.6e-3),
        (0.15, 1.4e-2),
        (0.25, 2.5e-2),
        (0.325, 4.2e-2),
    ] {
        let signal = tone(8, frequency, 1.0);
        let mut worst = 0.0f64;
        for step in 0..=100 {
            let mu = f64::from(step) / 100.0;
            let y = interp.interpolate(&signal, mu);
            let a = 2.0 * PI * frequency * (3.0 + mu);
            let err = (f64::from(y.re) - a.cos()).hypot(f64::from(y.im) - a.sin());
            worst = worst.max(err);
        }
        assert!(worst < tolerance, "f = {frequency}: error {worst}");
    }
    assert!(MmseInterpolator::new(7, 128, 0.4).is_err());
    assert!(MmseInterpolator::new(8, 1, 0.4).is_err());
    assert!(MmseInterpolator::new(8, 128, 0.5).is_err());
}

/// Samples until the carrier loop frequency stays within `tolerance_hz` of `offset_hz`.
fn costas_settling(
    offset_hz: f64,
    es_n0_db: Option<f64>,
    seed: u64,
    symbols: usize,
) -> (Option<usize>, f64, bool) {
    let mut rng = Rng::new(seed);
    let symbols = rng.bpsk_symbols(symbols);
    let spec = BpskSpec {
        frequency: offset_hz / FS,
        phase: 1.0,
        es_n0_db,
        ..BpskSpec::default()
    };
    let signal = bpsk_signal(&spec, &symbols, &mut rng);
    let mut agc = Agc::new(FS, &AgcConfig::default()).unwrap();
    let mut costas = CostasLoop::new(FS, &costas_config()).unwrap();
    let mut settled = None;
    for (index, block) in signal.chunks(1024).enumerate() {
        let mut work = block.to_vec();
        agc.process(&mut work);
        costas.process(&mut work);
        let close = (costas.frequency_hz() - offset_hz).abs() < 0.01 * offset_hz.abs() + 500.0;
        match (close, settled) {
            (true, None) => settled = Some(index * 1024),
            (false, Some(_)) => settled = None,
            _ => {}
        }
    }
    (settled, costas.frequency_hz(), costas.locked())
}

#[test]
fn costas_acquires_offsets_within_its_range() {
    // Synthetic BPSK, 2 samples per symbol at 1.854 MS/s, Es/N0 10 dB, loop bandwidth 0.004
    // rad/sample. The settling bound per offset (samples) is the acquisition time stated in
    // docs/modules/swr-dsp.md#demodulation; it grows with the square of the offset.
    for (offset, bound, symbols) in [
        (0.0, 10_000, 100_000),
        (2_000.0, 10_000, 100_000),
        (-20_000.0, 40_000, 100_000),
        (50_000.0, 250_000, 200_000),
        (-100_000.0, 1_000_000, 600_000),
    ] {
        let (settled, frequency, locked) = costas_settling(offset, Some(10.0), 7, symbols);
        let settled = settled.unwrap_or_else(|| panic!("{offset} Hz: no lock ({frequency} Hz)"));
        assert!(
            settled <= bound,
            "{offset} Hz: settled after {settled} samples"
        );
        assert!(locked, "{offset} Hz: lock indicator");
    }
}

#[test]
fn costas_bounds_the_frequency_and_does_not_lock_on_noise() {
    let mut rng = Rng::new(3);
    let noise: Vec<Cf32> = (0..400_000)
        .map(|_| Cf32::new(rng.gaussian() as f32 * 0.1, rng.gaussian() as f32 * 0.1))
        .collect();
    let mut agc = Agc::new(FS, &AgcConfig::default()).unwrap();
    let mut costas = CostasLoop::new(FS, &costas_config()).unwrap();
    let mut work = noise.clone();
    agc.process(&mut work);
    costas.process(&mut work);
    assert!(!costas.locked(), "metric {:?}", costas.lock_metric());
    assert!(costas.lock_metric().unwrap().abs() < 0.1);
    assert!(costas.frequency_hz().abs() <= 150_000.0 + 1.0);
    // An offset beyond the range is not followed past the bound.
    let (_, frequency, _) = costas_settling(300_000.0, None, 5, 200_000);
    assert!(frequency <= 150_000.0 + 1.0, "{frequency}");
}

#[test]
fn symbol_sync_recovers_every_symbol_of_a_clean_signal() {
    for timing in [0.0, 0.25, 0.5, 0.77] {
        for rate_error in [0.0, 1e-4, -1e-3] {
            let mut rng = Rng::new(11);
            let symbols = rng.bpsk_symbols(40_000);
            let spec = BpskSpec {
                samples_per_symbol: 2.0 * (1.0 + rate_error),
                timing_offset: timing,
                amplitude: 0.5,
                ..BpskSpec::default()
            };
            let signal = bpsk_signal(&spec, &symbols, &mut rng);
            let taps = root_raised_cosine(2, 0.3, 16).unwrap();
            let mut rrc = Fir::new(&taps).unwrap();
            let mut filtered = vec![Cf32::default(); signal.len()];
            rrc.process(&signal, &mut filtered).unwrap();
            let mut sync = SymbolSync::new(&sync_config(2.0), 4096).unwrap();
            let mut out = vec![Cf32::default(); sync.max_outputs(filtered.len())];
            let n = sync.process(&filtered, &mut out).unwrap();
            let c = compare_symbols(&real_parts(&out[..n]), &symbols, 5_000, 64).unwrap();
            assert_eq!(c.errors, 0, "timing {timing}, rate {rate_error}: {c:?}");
            assert!(c.compared > 30_000);
            assert!(
                (sync.rate_deviation() - rate_error).abs() < 2e-4,
                "rate {rate_error}: {}",
                sync.rate_deviation()
            );
            assert!(sync.locked(), "metric {:?}", sync.lock_metric());
        }
    }
}

#[test]
fn symbol_sync_outputs_one_symbol_per_period() {
    let mut rng = Rng::new(12);
    let symbols = rng.bpsk_symbols(100_000);
    let spec = BpskSpec {
        samples_per_symbol: 2.0 * (1.0 + 5e-4),
        amplitude: 0.5,
        ..BpskSpec::default()
    };
    let signal = bpsk_signal(&spec, &symbols, &mut rng);
    let mut sync = SymbolSync::new(&sync_config(2.0), 4096).unwrap();
    let mut out = vec![Cf32::default(); sync.max_outputs(signal.len())];
    let n = sync.process(&signal, &mut out).unwrap();
    let expected = signal.len() as f64 / spec.samples_per_symbol;
    assert!(
        (n as f64 - expected).abs() < 20.0,
        "{n} symbols for {expected}"
    );
    let mut short = vec![Cf32::default(); 10];
    assert!(sync.process(&signal[..1000], &mut short).is_err());
}

/// Symbol error rate of the chain on a synthetic signal with every impairment, against theory.
fn chain_ser(es_n0_db: f64, roll_off: f64, seed: u64) -> (f64, usize) {
    let mut rng = Rng::new(seed);
    let symbols = rng.bpsk_symbols(300_000);
    let spec = BpskSpec {
        samples_per_symbol: 2.0 * (1.0 + 5e-5),
        roll_off,
        timing_offset: 0.37,
        frequency: 10_000.0 / FS,
        phase: 2.0,
        amplitude: 0.05,
        es_n0_db: Some(es_n0_db),
        ..BpskSpec::default()
    };
    let signal = bpsk_signal(&spec, &symbols, &mut rng);
    let mut chain = Chain::new(roll_off);
    let out = chain.run(&signal);
    let c = compare_symbols(&real_parts(&out), &symbols, 30_000, 64).unwrap();
    (c.rate(), c.compared)
}

#[test]
fn chain_symbol_error_rate_is_within_one_decibel_of_theory() {
    // Synthetic: 300 000 BPSK symbols, carrier offset 10 kHz, phase 2 rad, timing offset 0.37
    // symbol, symbol rate +50 ppm. The tolerance stated in docs/modules/swr-dsp.md#demodulation:
    // the measured rate lies between theory at Es/N0 + 0.3 dB (no better than theory, allowing for
    // the count) and theory at Es/N0 − 1.0 dB (implementation loss of at most 1 dB).
    for es_n0 in [4.0, 6.0] {
        let (ser, compared) = chain_ser(es_n0, 0.3, 21);
        let worst = bpsk_ser(es_n0 - 1.0);
        let best = bpsk_ser(es_n0 + 0.3);
        assert!(compared > 260_000);
        assert!(
            ser <= worst && ser >= best,
            "Es/N0 {es_n0} dB: {ser} outside [{best}, {worst}] (theory {})",
            bpsk_ser(es_n0)
        );
    }
}

#[test]
fn the_theory_helpers_match_reference_values() {
    assert!((erfc(0.0) - 1.0).abs() < 1e-7);
    assert!((erfc(1.0) - 0.157_299_207).abs() < 1e-7);
    assert!((erfc(-1.0) - 1.842_700_793).abs() < 1e-7);
    // BPSK at Eb/N0 = 9.6 dB: 1e-5.
    assert!(
        (bpsk_ser(9.6) / 1e-5 - 1.0).abs() < 0.1,
        "{}",
        bpsk_ser(9.6)
    );
}

#[test]
fn soft_quantizer_scales_clips_and_keeps_the_sign() {
    let mut q = SoftQuantizer::new(&soft_config()).unwrap();
    let mut rng = Rng::new(5);
    let symbols: Vec<Cf32> = rng
        .bpsk_symbols(50_000)
        .iter()
        .map(|&a| Cf32::new(a * 0.3 + rng.gaussian() as f32 * 0.03, 0.1))
        .collect();
    let mut soft = vec![0i8; symbols.len()];
    q.process(&symbols, &mut soft).unwrap();
    let tail = &soft[20_000..];
    let mean = tail.iter().map(|&s| f64::from(s).abs()).sum::<f64>() / tail.len() as f64;
    assert!((mean - 44.0).abs() < 0.5, "mean {mean}");
    assert!((q.level() - 0.3).abs() < 0.01);
    for (y, s) in symbols.iter().zip(&soft).skip(20_000) {
        assert_eq!(y.re >= 0.0, *s >= 0, "{y:?} {s}");
    }
    let big = [Cf32::new(100.0, 0.0), Cf32::new(-100.0, 0.0)];
    let mut out = [0i8; 2];
    q.process(&big, &mut out).unwrap();
    assert_eq!(out, [127, -127], "symmetric clipping, never -128");
    let mut short = [0i8; 1];
    assert!(q.process(&big, &mut short).is_err());
    assert!(
        SoftQuantizer::new(&SoftConfig {
            target_mean_abs: 0.5,
            ..soft_config()
        })
        .is_err()
    );
}

#[test]
fn refusals_name_the_parameter() {
    let check = |r: Result<(), DspError>, parameter: &str| match r {
        Err(DspError::InvalidParameter { parameter: p, .. }) => assert_eq!(p, parameter),
        other => panic!("{other:?}"),
    };
    check(
        CostasLoop::new(
            FS,
            &CostasConfig {
                max_offset_hz: FS,
                ..costas_config()
            },
        )
        .map(|_| ()),
        "max_offset_hz",
    );
    check(
        CostasLoop::new(
            FS,
            &CostasConfig {
                lock_window: 10,
                ..costas_config()
            },
        )
        .map(|_| ()),
        "lock_window",
    );
    check(
        SymbolSync::new(&sync_config(1.5), 1024).map(|_| ()),
        "samples_per_symbol",
    );
    check(
        SymbolSync::new(
            &SymbolSyncConfig {
                max_deviation: 0.1,
                ..sync_config(2.0)
            },
            1024,
        )
        .map(|_| ()),
        "max_deviation",
    );
    check(
        SymbolSync::new(&sync_config(2.0), 0).map(|_| ()),
        "max_block",
    );
}

/// The synthetic signal of the split tests, after a matched filter.
fn split_signal() -> Vec<Cf32> {
    let mut rng = Rng::new(99);
    let symbols = rng.bpsk_symbols(6_000);
    let spec = BpskSpec {
        frequency: 3_000.0 / FS,
        timing_offset: 0.4,
        amplitude: 0.2,
        es_n0_db: Some(8.0),
        ..BpskSpec::default()
    };
    bpsk_signal(&spec, &symbols, &mut rng)
}

/// Runs every block over `signal` cut at `cuts`; returns the symbols and the soft symbols.
fn run_split(signal: &[Cf32], cuts: &[usize]) -> (Vec<Cf32>, Vec<i8>) {
    let mut chain = Chain::new(0.3);
    chain.sync = SymbolSync::new(&sync_config(2.0), 700).unwrap();
    let mut soft = SoftQuantizer::new(&soft_config()).unwrap();
    let mut symbols = Vec::new();
    let mut softs = Vec::new();
    let mut start = 0;
    let mut bounds: Vec<usize> = cuts.iter().map(|c| c % (signal.len() + 1)).collect();
    bounds.sort_unstable();
    bounds.push(signal.len());
    for end in bounds {
        let block = &signal[start..end.max(start)];
        start = end.max(start);
        let out = chain.run(block);
        let mut s = vec![0i8; out.len()];
        soft.process(&out, &mut s).unwrap();
        symbols.extend(out);
        softs.extend(s);
    }
    (symbols, softs)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// Output independent of how the input is partitioned into blocks: bit-identical symbols and
    /// soft symbols for any cut points (including empty blocks).
    #[test]
    fn output_does_not_depend_on_the_block_split(
        cuts in proptest::collection::vec(0usize..16_000, 0..12)
    ) {
        let signal = split_signal();
        let (whole_symbols, whole_soft) = run_split(&signal, &[]);
        let (split_symbols, split_soft) = run_split(&signal, &cuts);
        prop_assert_eq!(whole_symbols, split_symbols);
        prop_assert_eq!(whole_soft, split_soft);
    }
}
