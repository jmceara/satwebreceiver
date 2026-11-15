// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the resamplers, the planner and the chain: tone frequency and level preserved, image
//! and alias rejection, streaming equals one-shot, exact output counts, arbitrary-ratio drift,
//! planner choices for the priority devices, metadata.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use std::f64::consts::TAU;
use std::time::{Duration, Instant};

use swr_core::BlockPool;

use super::*;
use crate::fft::{FftConfig, FftEngine, FftLimits, Window};

fn tone(frequency: f64, rate: f64, len: usize) -> Vec<Cf32> {
    (0..len)
        .map(|n| {
            let phase = TAU * frequency * n as f64 / rate;
            Cf32::new(phase.cos() as f32 * 0.5, phase.sin() as f32 * 0.5)
        })
        .collect()
}

/// Level in dBFS at `frequency` and the strongest other level, from an 8192-bin Blackman-Harris
/// spectrum of the samples after the first `skip`.
fn levels(signal: &[Cf32], rate: f64, frequency: f64, skip: usize) -> (f32, f32) {
    let size = 8192;
    let mut fft = FftEngine::new(
        FftConfig {
            size,
            window: Window::BlackmanHarris,
            overlap: 0.0,
            sample_rate: rate as u64,
            frames_per_second: 1,
        },
        &FftLimits {
            max_size: 65_536,
            max_frames_per_second: 60,
        },
    )
    .unwrap();
    let bin = (frequency / rate * size as f64).round() as i64 + (size / 2) as i64;
    let mut result = (f32::MIN, f32::MIN);
    fft.process(&signal[skip..skip + size], |s| {
        let target = s.dbfs[bin as usize];
        // Strongest bin farther than 8 bins from the tone (the Blackman-Harris main lobe).
        let other = s
            .dbfs
            .iter()
            .enumerate()
            .filter(|(i, _)| (*i as i64 - bin).abs() > 8)
            .map(|(_, &db)| db)
            .fold(f32::MIN, f32::max);
        result = (target, other);
    });
    result
}

/// The frequency nearest to `frequency` that falls on a bin center of the 8192-bin analysis at
/// `rate` (no scalloping loss in the level check).
fn centered(frequency: f64, rate: f64) -> f64 {
    (frequency / rate * 8192.0).round() * rate / 8192.0
}

fn run(
    resample: &mut dyn FnMut(&[Cf32], &mut [Cf32]) -> usize,
    input: &[Cf32],
    max_out: usize,
) -> Vec<Cf32> {
    let mut out = vec![Cf32::default(); max_out];
    let n = resample(input, &mut out);
    out.truncate(n);
    out
}

#[test]
fn a_rational_resampler_keeps_the_tone_and_rejects_aliases() {
    let spec = ResamplerSpec::default();
    // 3 MS/s → 2.5 MS/s (5/6): a tone at 300 kHz stays at 300 kHz, a tone at 1.4 MHz (above the
    // output Nyquist) is removed.
    let mut r = RationalResampler::new(5, 6, &spec).unwrap();
    let input = tone(300_000.0, 3e6, 40_000);
    let out = run(&mut |i, o| r.process(i, o).unwrap(), &input, 40_000);
    let (level, other) = levels(&out, 2.5e6, 300_000.0, 500);
    assert!((level + 6.02).abs() < 0.1, "tone at {level} dBFS");
    assert!(other < level - 59.0, "spurious {other} dBFS");
    let mut r = RationalResampler::new(5, 6, &spec).unwrap();
    let alias = tone(1_400_000.0, 3e6, 40_000);
    let out = run(&mut |i, o| r.process(i, o).unwrap(), &alias, 40_000);
    let (_, strongest) = levels(&out, 2.5e6, 0.0, 500);
    assert!(strongest < -6.02 - 59.0, "alias at {strongest} dBFS");
}

#[test]
fn a_rational_upsampler_rejects_images() {
    // 1 MS/s → 3 MS/s: images of a 200 kHz tone at 800 kHz and 1.2 MHz are suppressed.
    let mut r = RationalResampler::new(3, 1, &ResamplerSpec::default()).unwrap();
    let input = tone(200_000.0, 1e6, 20_000);
    let out = run(&mut |i, o| r.process(i, o).unwrap(), &input, 60_001);
    let (level, other) = levels(&out, 3e6, 200_000.0, 1000);
    assert!((level + 6.02).abs() < 0.1, "tone at {level}");
    assert!(other < level - 59.0, "image at {other}");
}

#[test]
fn an_arbitrary_resampler_keeps_the_tone_and_rejects_images() {
    let spec = ResamplerSpec::default();
    // 3 MS/s → 1.854 MS/s (two samples per symbol of a 927 kbaud signal).
    let ratio = 1_854_000.0 / 3e6;
    let mut r = ArbitraryResampler::new(ratio, &spec).unwrap();
    let f = centered(250_000.0, 1.854e6);
    let input = tone(f, 3e6, 40_000);
    let out = run(&mut |i, o| r.process(i, o).unwrap(), &input, 30_000);
    let (level, other) = levels(&out, 1.854e6, f, 500);
    assert!((level + 6.02).abs() < 0.1, "tone at {level}");
    assert!(other < level - 55.0, "spurious {other}");
    // Upsampling by a ratio with no small rational form.
    let mut r = ArbitraryResampler::new(1.53, &spec).unwrap();
    let f = centered(-123_000.0, 1.53e6);
    let input = tone(f, 1e6, 20_000);
    let out = run(&mut |i, o| r.process(i, o).unwrap(), &input, 40_000);
    let (level, other) = levels(&out, 1.53e6, f, 500);
    assert!((level + 6.02).abs() < 0.1, "tone at {level}");
    assert!(other < level - 55.0, "image at {other}");
}

#[test]
fn streaming_equals_one_shot_for_both_resamplers() {
    let input = tone(77_000.0, 1e6, 12_345);
    let spec = ResamplerSpec::default();
    let mut once = RationalResampler::new(4, 5, &spec).unwrap();
    let reference = run(&mut |i, o| once.process(i, o).unwrap(), &input, 12_345);
    let mut arbitrary_once = ArbitraryResampler::new(0.73, &spec).unwrap();
    let arbitrary_reference = run(
        &mut |i, o| arbitrary_once.process(i, o).unwrap(),
        &input,
        12_345,
    );
    for block in [1, 7, 100, 4096] {
        let mut r = RationalResampler::new(4, 5, &spec).unwrap();
        let mut a = ArbitraryResampler::new(0.73, &spec).unwrap();
        let mut rational = Vec::new();
        let mut arbitrary = Vec::new();
        for piece in input.chunks(block) {
            let mut out = vec![Cf32::default(); r.outputs_for(piece.len())];
            assert_eq!(r.process(piece, &mut out).unwrap(), out.len());
            rational.extend(out);
            let mut out = vec![Cf32::default(); a.outputs_for(piece.len())];
            assert_eq!(a.process(piece, &mut out).unwrap(), out.len());
            arbitrary.extend(out);
        }
        assert_eq!(rational, reference, "rational, blocks of {block}");
        assert_eq!(
            arbitrary, arbitrary_reference,
            "arbitrary, blocks of {block}"
        );
    }
}

#[test]
fn rational_output_counts_are_exact_over_long_runs() {
    let spec = ResamplerSpec::default();
    for (l, m) in [(4u32, 5u32), (5, 6), (3, 1), (1, 4), (125, 128)] {
        let mut r = RationalResampler::new(l, m, &spec).unwrap();
        let block = vec![Cf32::default(); 65_536];
        let mut out = vec![Cf32::default(); 65_536 * 4];
        let mut total = 0u64;
        let blocks = 12u64;
        for _ in 0..blocks {
            total += r.process(&block, &mut out).unwrap() as u64;
        }
        let inputs = blocks * 65_536;
        let expected = (inputs * u64::from(l)).div_ceil(u64::from(m));
        assert_eq!(total, expected, "{l}/{m}");
    }
}

#[test]
fn arbitrary_ratio_drift_is_bounded() {
    let ratio = 0.999_876_5;
    let mut r = ArbitraryResampler::new(ratio, &ResamplerSpec::default()).unwrap();
    let relative = (r.applied_ratio() - ratio).abs() / ratio;
    // Step quantized to 2^-40 input samples: relative error below 2^-40.
    assert!(relative < 1e-12, "{relative}");
    let block = vec![Cf32::default(); 65_536];
    let mut out = vec![Cf32::default(); 70_000];
    let mut total = 0u64;
    let blocks = 32u64;
    for _ in 0..blocks {
        total += r.process(&block, &mut out).unwrap() as u64;
    }
    let ideal = (blocks * 65_536) as f64 * ratio;
    // Count within one sample of the ideal after 2.1 M inputs.
    assert!((total as f64 - ideal).abs() <= 1.0, "{total} vs {ideal}");
}

#[test]
fn the_planner_handles_the_priority_device_rates() {
    let spec = ResamplerSpec::default();
    // Airspy Mini 10 MS/s → 1 MS/s: integer stages only.
    let p = plan(10_000_000, 1_000_000, &spec).unwrap();
    let factors: Vec<u32> = p
        .stages
        .iter()
        .map(|s| match s {
            Stage::Decimate { factor, .. } => *factor,
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(factors, [5, 2]);
    // Airspy Mini 6 MS/s → 3 MS/s.
    let p = plan(6_000_000, 3_000_000, &spec).unwrap();
    assert!(matches!(p.stages[..], [Stage::Decimate { factor: 2, .. }]));
    // Airspy Mini 3 MS/s → 2.4 MS/s: rational 4/5.
    let p = plan(3_000_000, 2_400_000, &spec).unwrap();
    assert!(matches!(
        p.stages[..],
        [Stage::Rational {
            interpolation: 4,
            decimation: 5,
            ..
        }]
    ));
    // RTL-SDR 2.4 MS/s → 1 MS/s: decimate by 2, then 5/6.
    let p = plan(2_400_000, 1_000_000, &spec).unwrap();
    assert!(matches!(
        p.stages[..],
        [
            Stage::Decimate { factor: 2, .. },
            Stage::Rational {
                interpolation: 5,
                decimation: 6,
                ..
            }
        ]
    ));
    // Airspy Mini 10 MS/s → 1.854 MS/s: decimate by 5, then 927/1000 (rational: both factors
    // within the limit).
    let p = plan(10_000_000, 1_854_000, &spec).unwrap();
    assert!(matches!(
        p.stages[..],
        [
            Stage::Decimate { factor: 5, .. },
            Stage::Rational {
                interpolation: 927,
                decimation: 1000,
                ..
            }
        ]
    ));
    // A ratio with no rational form within the limit: an arbitrary stage.
    let p = plan(10_000_000, 1_853_999, &spec).unwrap();
    assert!(matches!(
        p.stages[..],
        [Stage::Decimate { factor: 5, .. }, Stage::Arbitrary { .. }]
    ));
    // PlutoSDR at the target rate: nothing to do; upsampling: one stage.
    assert_eq!(
        plan(2_000_000, 2_000_000, &spec).unwrap().stages,
        Vec::new()
    );
    let up = plan(1_000_000, 2_048_000, &spec).unwrap();
    assert_eq!(up.stages.len(), 1);
    // Costs are positive and ordered: 10 MS/s costs more per second than 3 MS/s.
    let a = plan(10_000_000, 1_854_000, &spec).unwrap();
    let b = plan(3_000_000, 1_854_000, &spec).unwrap();
    assert!(a.macs_per_second() > 0.0 && b.macs_per_second() > 0.0);
    assert!(a.macs_per_input_sample > 0.0);
    // Refusals.
    assert!(plan(0, 1, &spec).is_err());
    assert!(plan(1_000_000, 100_000_000, &spec).is_err());
}

#[test]
fn every_planned_chain_converts_a_tone_at_each_device_rate() {
    let spec = ResamplerSpec::default();
    let target = 1_854_000u64;
    for input_rate in [10_000_000u64, 6_000_000, 3_000_000, 2_400_000, 2_048_000] {
        let p = plan(input_rate, target, &spec).unwrap();
        let mut chain = ResamplerChain::new(&p, 16_384).unwrap();
        let f = centered(200_000.0, target as f64);
        let input = tone(f, input_rate as f64, 160_000);
        let mut out = vec![Cf32::default(); chain.outputs_for(input.len())];
        let n = chain.process(&input, &mut out).unwrap();
        assert_eq!(n, out.len());
        let expected = input.len() as f64 * target as f64 / input_rate as f64;
        assert!(
            (n as f64 - expected).abs() <= p.stages.len() as f64 + 1.0,
            "{input_rate}: {n}"
        );
        let (level, other) = levels(&out, target as f64, f, 2000);
        assert!((level + 6.02).abs() < 0.15, "{input_rate}: tone at {level}");
        assert!(other < level - 55.0, "{input_rate}: spurious {other}");
    }
}

#[test]
fn the_chain_updates_block_metadata() {
    let p = plan(3_000_000, 2_400_000, &ResamplerSpec::default()).unwrap();
    let mut chain = ResamplerChain::new(&p, 4096).unwrap();
    let pool_in = BlockPool::<Cf32>::new(2, 4096).unwrap();
    let pool_out = BlockPool::<Cf32>::new(2, 4096).unwrap();
    let start = Instant::now();
    let delay = chain.delay_input_samples();
    assert!(delay > 0.0);
    for k in 0..3u64 {
        let mut block = pool_in.try_acquire().unwrap();
        {
            let mut writer = block.write();
            writer.copy_from(&vec![Cf32::new(0.1, 0.0); 4096]).unwrap();
            let metadata = writer.metadata_mut();
            metadata.sequence = k;
            metadata.sample_rate_hz = 3e6;
            metadata.center_frequency_hz = 1_694_100_000;
            metadata.monotonic_time =
                Some(start + Duration::from_secs_f64(k as f64 * 4096.0 / 3e6));
        }
        let shared = block.freeze();
        let mut out = pool_out.try_acquire().unwrap();
        let n = chain.process_block(&shared, &mut out).unwrap();
        let frozen = out.freeze();
        let metadata = frozen.metadata();
        assert_eq!(frozen.len(), n);
        assert!((metadata.sample_rate_hz - 2.4e6).abs() < f64::EPSILON);
        assert_eq!(metadata.sequence, k);
        assert_eq!(metadata.center_frequency_hz, 1_694_100_000);
        // First output of block k is output m = ceil(4096·k·4/5); its instant is m/2.4e6 seconds
        // from the stream start, minus the group delay.
        let m = (4096 * k * 4).div_ceil(5);
        let expected = m as f64 / 2.4e6 - delay / 3e6;
        let got = metadata.monotonic_time.unwrap();
        let actual = if got >= start {
            got.duration_since(start).as_secs_f64()
        } else {
            -start.duration_since(got).as_secs_f64()
        };
        assert!(
            (actual - expected).abs() < 1e-8,
            "block {k}: {actual} vs {expected}"
        );
    }
}

#[test]
fn invalid_parameters_are_refused() {
    let spec = ResamplerSpec::default();
    assert!(RationalResampler::new(0, 1, &spec).is_err());
    assert!(RationalResampler::new(1025, 1, &spec).is_err());
    assert_eq!(
        RationalResampler::new(10, 20, &spec).unwrap().factors(),
        (1, 2)
    );
    assert!(ArbitraryResampler::new(0.0, &spec).is_err());
    assert!(ArbitraryResampler::new(100.0, &spec).is_err());
    let bad = ResamplerSpec {
        passband_fraction: 1.0,
        ..spec
    };
    assert!(ArbitraryResampler::new(0.5, &bad).is_err());
    assert!(ResamplerChain::new(&plan(2, 1, &spec).unwrap(), 0).is_err());
    let mut r = RationalResampler::new(1, 2, &spec).unwrap();
    assert!(
        r.process(&[Cf32::default(); 10], &mut [Cf32::default(); 4])
            .is_err()
    );
    assert_eq!(
        r.process(&[Cf32::default(); 10], &mut [Cf32::default(); 5]),
        Ok(5)
    );
    r.reset();
    assert_eq!(r.outputs_for(1), 1);
}
