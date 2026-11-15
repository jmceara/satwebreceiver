// SPDX-License-Identifier: GPL-3.0-or-later

//! The demodulator stages (task 078) against the stage contract and on **synthetic** signals
//! generated in the test (`swr_dsp::demod::testing`, fixed seeds): conformance kit per stage, the
//! six stages in chain from 3 MS/s to soft symbols with every impairment, the published estimates,
//! lock loss on noise, block-split independence and the build refusals. No hardware, no external
//! file (the reference recordings are in `crates/app/tests/goes_hrit_demodulation.rs`).

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use std::collections::BTreeMap;
use std::sync::Arc;

use proptest::prelude::*;
use swr_core::{Cf32, ComplexUnit, PerformanceProfile, ProfileId, SelectionReason, Unit};
use swr_dsp::demod::testing::{BpskSpec, Rng, bpsk_ser, bpsk_signal, compare_symbols};
use swr_plugin::testing::check_stage;
use swr_plugin::{BuildContext, ParameterValue, Stage, StageFactory, StageStatus, resolve};
use swr_plugin_goes_hrit::demod::testing::StageChain;
use swr_plugin_goes_hrit::demod::{DemodStage, SOFT_TARGET_MEAN_ABS, Telemetry, factories};
use swr_plugin_goes_hrit::protocol::{HritSignal, SYMBOL_RATE};

const DEVICE_RATE: f64 = 3_000_000.0;
const WORKING_RATE: f64 = 2.0 * SYMBOL_RATE;

fn profile() -> PerformanceProfile {
    PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, Some(4))
}

fn factory(stage: DemodStage) -> Arc<dyn StageFactory> {
    let telemetry = Arc::new(Telemetry::default());
    factories(&HritSignal::GOES_R, &telemetry)
        .into_iter()
        .find(|f| f.kind() == stage.kind())
        .unwrap()
}

fn build(stage: DemodStage, input_rate: f64, given: &[(&str, ParameterValue)]) -> Box<dyn Stage> {
    let factory = factory(stage);
    let given: BTreeMap<String, ParameterValue> = given
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    let parameters = resolve(factory.parameters(), &given).unwrap();
    let profile = profile();
    factory
        .build(
            &parameters,
            &BuildContext {
                profile: &profile,
                input_rate,
            },
        )
        .unwrap()
}

fn try_build(stage: DemodStage, input_rate: f64, given: &[(&str, ParameterValue)]) -> String {
    let factory = factory(stage);
    let given: BTreeMap<String, ParameterValue> = given
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    let Ok(parameters) = resolve(factory.parameters(), &given) else {
        return "parameter refused".to_owned();
    };
    let profile = profile();
    match factory.build(
        &parameters,
        &BuildContext {
            profile: &profile,
            input_rate,
        },
    ) {
        Ok(_) => "built".to_owned(),
        Err(e) => format!("{}: {}", e.code, e.message),
    }
}

/// Synthetic BPSK at `rate` samples per second, cut into complex units of `unit` samples.
fn units(rate: f64, symbols: usize, unit: usize, seed: u64) -> Vec<Unit> {
    let mut rng = Rng::new(seed);
    let data = rng.bpsk_symbols(symbols);
    let spec = BpskSpec {
        samples_per_symbol: rate / SYMBOL_RATE,
        frequency: 4_000.0 / rate,
        timing_offset: 0.2,
        amplitude: 0.1,
        es_n0_db: Some(10.0),
        ..BpskSpec::default()
    };
    let signal = bpsk_signal(&spec, &data, &mut rng);
    signal
        .chunks(unit)
        .enumerate()
        .map(|(n, piece)| {
            let mut u = ComplexUnit::with_bound(unit).unwrap();
            u.extend(piece).unwrap();
            u.header.sequence = n as u64;
            u.rate = rate;
            Unit::Complex(u)
        })
        .collect()
}

#[test]
fn every_stage_passes_the_conformance_kit() {
    // Synthetic inputs at the rate each stage expects in the chain.
    for (stage, rate) in [
        (DemodStage::Rate, DEVICE_RATE),
        (DemodStage::Agc, WORKING_RATE),
        (DemodStage::Carrier, WORKING_RATE),
        (DemodStage::MatchedFilter, WORKING_RATE),
        (DemodStage::Timing, WORKING_RATE),
        (DemodStage::SoftSymbols, SYMBOL_RATE),
    ] {
        let inputs = units(rate, 6_000, 4_096, 3);
        let report = check_stage(&|| build(stage, rate, &[]), &inputs);
        assert!(report.passed(), "{}: {report}", stage.kind());
    }
}

#[test]
fn stages_declare_their_kinds_rates_and_bounds() {
    let block = 16_384 + swr_plugin_goes_hrit::demod::BLOCK_MARGIN;
    for stage in DemodStage::ALL {
        let rate = if stage == DemodStage::Rate {
            DEVICE_RATE
        } else {
            WORKING_RATE
        };
        let built = build(stage, rate, &[]);
        let info = built.info();
        assert_eq!(info.kind, stage.kind());
        assert!(info.kind.starts_with("goes-hrit."));
        assert_eq!(info.input.unwrap().max_unit, block);
        assert_eq!(info.output.unwrap().max_unit, block);
        let out = info.output.unwrap().kind;
        if stage == DemodStage::SoftSymbols {
            assert_eq!(out, swr_plugin::DataKind::SoftSymbols);
        } else {
            assert_eq!(out, swr_plugin::DataKind::Complex);
        }
    }
    let f = factory(DemodStage::Rate);
    let p = resolve(f.parameters(), &BTreeMap::new()).unwrap();
    assert_eq!(f.output_rate(&p, DEVICE_RATE), WORKING_RATE);
    let f = factory(DemodStage::Timing);
    let p = resolve(f.parameters(), &BTreeMap::new()).unwrap();
    assert_eq!(f.output_rate(&p, WORKING_RATE), SYMBOL_RATE);
    // Every default comes from the parameter set or the documented loop configuration.
    let f = factory(DemodStage::MatchedFilter);
    let p = resolve(f.parameters(), &BTreeMap::new()).unwrap();
    assert_eq!(p.float("roll_off"), Some(HritSignal::GOES_R.roll_off));
    let f = factory(DemodStage::Timing);
    let p = resolve(f.parameters(), &BTreeMap::new()).unwrap();
    assert_eq!(
        p.float("max_deviation"),
        Some(HritSignal::GOES_R.symbol_rate_tolerance)
    );
}

/// The six stages on a synthetic signal at the device rate; returns the soft symbols and the
/// symbols sent.
fn run_chain(spec: &BpskSpec, symbols: usize, seed: u64) -> (StageChain, Vec<i8>, Vec<f32>) {
    let mut rng = Rng::new(seed);
    let sent = rng.bpsk_symbols(symbols);
    let signal = bpsk_signal(spec, &sent, &mut rng);
    let mut chain = StageChain::new(DEVICE_RATE, &profile(), &[]).unwrap();
    let mut soft = Vec::new();
    chain.push(&signal, false, &mut |s| soft.extend_from_slice(s));
    (chain, soft, sent)
}

fn impaired(es_n0_db: Option<f64>) -> BpskSpec {
    BpskSpec {
        // +20 ppm symbol rate: fewer samples per symbol.
        samples_per_symbol: DEVICE_RATE / (SYMBOL_RATE * (1.0 + 20e-6)),
        timing_offset: 0.61,
        frequency: 20_000.0 / DEVICE_RATE,
        phase: -0.7,
        amplitude: 0.02,
        es_n0_db,
        ..BpskSpec::default()
    }
}

#[test]
fn the_chain_turns_a_synthetic_signal_into_soft_symbols_within_one_decibel_of_theory() {
    // Synthetic: 3 MS/s, carrier +20 kHz, timing offset 0.61 symbol, symbol rate +20 ppm,
    // Es/N0 6 dB, amplitude 0.02 of full scale (−34 dBFS). Tolerance as for the blocks
    // (docs/modules/swr-dsp.md#demodulation): between theory at Es/N0 + 0.3 dB and at − 1 dB.
    let es_n0 = 6.0;
    let (chain, soft, sent) = run_chain(&impaired(Some(es_n0)), 400_000, 41);
    assert_eq!(chain.data_errors(), 0);
    let received: Vec<f32> = soft.iter().map(|&s| f32::from(s)).collect();
    let c = compare_symbols(&received, &sent, 60_000, 64).unwrap();
    assert!(c.compared > 330_000, "{c:?}");
    let (best, worst) = (bpsk_ser(es_n0 + 0.3), bpsk_ser(es_n0 - 1.0));
    assert!(
        c.rate() >= best && c.rate() <= worst,
        "SER {} outside [{best}, {worst}]",
        c.rate()
    );
    // One soft symbol per symbol: the count follows the duration (±0.01 %).
    let expected = sent.len() as f64 + 16.0;
    assert!(
        (soft.len() as f64 / expected - 1.0).abs() < 1e-4,
        "{} soft symbols for {expected}",
        soft.len()
    );
    // Scale: mean magnitude at the target.
    let tail = &soft[soft.len() / 2..];
    let mean = tail.iter().map(|&s| f64::from(s).abs()).sum::<f64>() / tail.len() as f64;
    assert!((mean - SOFT_TARGET_MEAN_ABS).abs() < 1.0, "mean {mean}");
    assert!(soft.iter().all(|&s| s != i8::MIN), "−128 is never produced");
    // The estimates, each published once per interval (1 s of signal per stage at least once).
    let e = chain.telemetry().snapshot();
    assert!(e.updates >= 4, "{e:?}");
    assert!(
        (e.carrier_offset_hz.unwrap() - 20_000.0).abs() < 1_000.0,
        "{e:?}"
    );
    assert_eq!(e.carrier_locked, Some(true), "{e:?}");
    assert_eq!(e.timing_locked, Some(true), "{e:?}");
    assert!(
        (e.symbol_rate_offset_ppm.unwrap() - 20.0).abs() < 30.0,
        "{e:?}"
    );
    // Mean magnitude of signal plus noise at −34 dBFS amplitude: within 3 dB.
    assert!((e.signal_level_dbfs.unwrap() + 34.0).abs() < 3.0, "{e:?}");
    assert!(
        (e.gain_db.unwrap() + e.signal_level_dbfs.unwrap()).abs() < 0.1,
        "{e:?}"
    );
    assert!(e.soft_symbol_level.unwrap() > 0.0);
    for stage in chain.stages() {
        assert_eq!(
            stage.status(),
            StageStatus::Nominal,
            "{}",
            stage.info().kind
        );
    }
}

#[test]
fn the_constellation_snapshot_changes_no_symbol_and_shows_two_clusters() {
    // Task 228: the same synthetic signal through two chains, the second with a constellation
    // frame requested before every piece; the soft symbols are bit-exact and the frames hold the
    // soft-symbol stage's input, two clusters on the real axis once the loops are locked.
    let mut rng = Rng::new(41);
    let sent = rng.bpsk_symbols(200_000);
    let signal = bpsk_signal(&impaired(Some(12.0)), &sent, &mut rng);
    let mut plain = StageChain::new(DEVICE_RATE, &profile(), &[]).unwrap();
    let mut watched = StageChain::new(DEVICE_RATE, &profile(), &[]).unwrap();
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let mut frames = 0usize;
    let mut frame = Vec::new();
    let snapshot = Arc::clone(watched.telemetry());
    let pieces: Vec<&[Cf32]> = signal.chunks(100_000).collect();
    let mut last = false;
    for (n, piece) in pieces.iter().enumerate() {
        plain.push(piece, false, &mut |s| a.extend_from_slice(s));
        if n + 1 == pieces.len() {
            // The last frame is copied without waiting for the interval: written by locked loops.
            snapshot.constellation().clear();
        }
        snapshot.constellation().request();
        watched.push(piece, false, &mut |s| b.extend_from_slice(s));
        last = snapshot.constellation().take(&mut frame);
        frames += usize::from(last);
    }
    assert_eq!(
        a, b,
        "the soft symbols are bit-exact with and without the view"
    );
    assert!(frames >= 2, "{frames}");
    // Two clusters at ±A on the real axis.
    assert!(last);
    assert!(frame.len() > 500, "{}", frame.len());
    let amplitude = frame.iter().map(|p| p.re.abs()).sum::<f32>() / frame.len() as f32;
    let near = frame
        .iter()
        .filter(|p| (p.re.abs() / amplitude - 1.0).abs() < 0.5 && (p.im / amplitude).abs() < 0.5)
        .count();
    assert!(near * 10 > frame.len() * 9, "{near} of {}", frame.len());
}

#[test]
fn noise_alone_is_reported_as_lock_lost_and_processing_goes_on() {
    let mut rng = Rng::new(8);
    let noise: Vec<Cf32> = (0..3_000_000)
        .map(|_| Cf32::new(rng.gaussian() as f32 * 0.05, rng.gaussian() as f32 * 0.05))
        .collect();
    let mut chain = StageChain::new(DEVICE_RATE, &profile(), &[]).unwrap();
    let mut count = 0usize;
    chain.push(&noise, false, &mut |s| count += s.len());
    assert_eq!(chain.data_errors(), 0);
    assert!(count > 900_000, "the stages keep producing: {count}");
    let e = chain.telemetry().snapshot();
    assert_eq!(e.carrier_locked, Some(false), "{e:?}");
    assert_eq!(e.timing_locked, Some(false), "{e:?}");
    let lost: Vec<&str> = chain
        .stages()
        .iter()
        .filter(|s| s.status() == StageStatus::LockLost)
        .map(|s| s.info().kind.as_str())
        .collect();
    assert_eq!(lost, ["goes-hrit.carrier", "goes-hrit.timing"]);
}

#[test]
fn a_discontinuity_is_bridged_by_reacquiring() {
    let spec = impaired(Some(10.0));
    let mut rng = Rng::new(17);
    let sent = rng.bpsk_symbols(200_000);
    let signal = bpsk_signal(&spec, &sent, &mut rng);
    let mut chain = StageChain::new(DEVICE_RATE, &profile(), &[]).unwrap();
    let mut soft = Vec::new();
    let half = signal.len() / 2;
    chain.push(&signal[..half], false, &mut |s| soft.extend_from_slice(s));
    // 100 000 samples are lost: the next block is marked.
    let resumed = soft.len();
    chain.push(&signal[half + 100_000..], true, &mut |s| {
        soft.extend_from_slice(s);
    });
    assert_eq!(chain.data_errors(), 0);
    let after: Vec<f32> = soft[resumed..].iter().map(|&s| f32::from(s)).collect();
    // The symbols after the gap match the sent ones again once the loops have re-acquired.
    let skip_sent = ((half + 100_000) as f64 / spec.samples_per_symbol) as usize;
    let c = compare_symbols(&after, &sent[skip_sent - 64..], 5_000, 160).unwrap();
    assert!(c.rate() < 1e-3, "{c:?}");
}

#[test]
fn build_refusals_name_the_parameter() {
    // Below 2 samples per symbol (HRIT-MOD-07).
    let r = try_build(DemodStage::Rate, 1_800_000.0, &[]);
    assert!(r.contains("samples_per_symbol"), "{r}");
    // 3 samples per symbol need 2.781 MS/s.
    let r = try_build(
        DemodStage::Rate,
        2_400_000.0,
        &[("samples_per_symbol", ParameterValue::Integer(3))],
    );
    assert!(r.contains("samples_per_symbol"), "{r}");
    assert_eq!(
        try_build(
            DemodStage::Rate,
            DEVICE_RATE,
            &[("samples_per_symbol", ParameterValue::Integer(3))]
        ),
        "built"
    );
    // The matched filter needs a whole number of samples per symbol.
    let r = try_build(DemodStage::MatchedFilter, DEVICE_RATE, &[]);
    assert!(r.contains("roll_off"), "{r}");
    assert_eq!(
        try_build(
            DemodStage::MatchedFilter,
            WORKING_RATE,
            &[("roll_off", ParameterValue::Float(0.5))]
        ),
        "built"
    );
    // Values outside the descriptors never reach a factory.
    assert_eq!(
        try_build(
            DemodStage::Carrier,
            WORKING_RATE,
            &[("max_offset_hz", ParameterValue::Float(1e6))]
        ),
        "parameter refused"
    );
    // Above half the rate is refused by the block.
    let r = try_build(
        DemodStage::Carrier,
        WORKING_RATE / 4.0,
        &[("max_offset_hz", ParameterValue::Float(300_000.0))],
    );
    assert!(r.contains("max_offset_hz"), "{r}");
    let r = try_build(DemodStage::Agc, 0.0, &[]);
    assert!(r.contains("input_rate"), "{r}");
}

#[test]
fn no_parameter_changes_while_running() {
    let mut stage = build(DemodStage::Carrier, WORKING_RATE, &[]);
    assert!(
        stage
            .apply("loop_bandwidth", &ParameterValue::Float(0.01))
            .is_err()
    );
    for stage in DemodStage::ALL {
        assert!(
            stage
                .parameters(&HritSignal::GOES_R)
                .iter()
                .all(|d| !d.live)
        );
        assert!(swr_plugin::check_descriptors(&stage.parameters(&HritSignal::GOES_R)).is_ok());
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(12))]

    /// Soft symbols independent of how the input is partitioned into units: bit-identical for any
    /// cut points (units shorter than a block, empty pieces included).
    #[test]
    fn soft_symbols_do_not_depend_on_the_block_split(
        cuts in proptest::collection::vec(0usize..120_000, 0..10)
    ) {
        let mut rng = Rng::new(23);
        let sent = rng.bpsk_symbols(36_000);
        let signal = bpsk_signal(&impaired(Some(8.0)), &sent, &mut rng);
        let run = |cuts: &[usize]| {
            let mut chain = StageChain::new(DEVICE_RATE, &profile(), &[]).unwrap();
            let mut soft = Vec::new();
            let mut bounds: Vec<usize> = cuts.iter().map(|c| c % signal.len()).collect();
            bounds.sort_unstable();
            bounds.push(signal.len());
            let mut start = 0;
            for end in bounds {
                chain.push(&signal[start..end], false, &mut |s| soft.extend_from_slice(s));
                start = end;
            }
            soft
        };
        prop_assert_eq!(run(&[]), run(&cuts));
    }
}
