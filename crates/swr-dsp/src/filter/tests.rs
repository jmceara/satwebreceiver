// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the streaming and decimating FIR: impulse and step response, agreement with a
//! double-precision convolution, block-split independence (bit-identical), decimation equivalence,
//! complex taps and validation.

#![allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]

use std::f64::consts::TAU;

use super::*;

fn noise(len: usize, seed: u64) -> Vec<Cf32> {
    let mut state = seed.max(1);
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        ((state >> 40) as f32 / (1u64 << 24) as f32) - 0.5
    };
    (0..len).map(|_| Cf32::new(next(), next())).collect()
}

fn spec() -> LowpassSpec {
    LowpassSpec {
        sample_rate: 1_000_000.0,
        passband_hz: 100_000.0,
        transition_hz: 50_000.0,
        attenuation_db: 60.0,
    }
}

/// Direct convolution in double precision (the batch reference).
fn reference(taps: &[f32], input: &[Cf32]) -> Vec<(f64, f64)> {
    (0..input.len())
        .map(|n| {
            let mut re = 0.0;
            let mut im = 0.0;
            for (k, &h) in taps.iter().enumerate() {
                if k <= n {
                    re += f64::from(h) * f64::from(input[n - k].re);
                    im += f64::from(h) * f64::from(input[n - k].im);
                }
            }
            (re, im)
        })
        .collect()
}

#[test]
fn the_impulse_response_is_the_taps_and_the_step_settles_at_the_dc_gain() {
    let taps = lowpass(&spec()).unwrap();
    let mut fir = Fir::new(&taps).unwrap();
    let mut impulse = vec![Cf32::default(); taps.len() + 5];
    impulse[0] = Cf32::new(1.0, -1.0);
    let mut out = vec![Cf32::default(); impulse.len()];
    fir.process(&impulse, &mut out).unwrap();
    for (k, &h) in taps.iter().enumerate() {
        assert!((out[k].re - h).abs() <= f32::EPSILON);
        assert!((out[k].im + h).abs() <= f32::EPSILON);
    }
    assert!(out[taps.len()..].iter().all(|x| *x == Cf32::default()));

    fir.reset();
    let mut step = vec![Cf32::new(0.5, 0.25); 3 * taps.len()];
    fir.process_in_place(&mut step);
    let settled = step[step.len() - 1];
    assert!((settled.re - 0.5).abs() < 1e-5 && (settled.im - 0.25).abs() < 1e-5);
    assert_eq!(fir.delay(), (taps.len() - 1) / 2);
}

#[test]
fn streaming_matches_a_double_precision_convolution() {
    let taps = lowpass(&spec()).unwrap();
    let input = noise(5000, 3);
    let mut fir = Fir::new(&taps).unwrap();
    let mut out = vec![Cf32::default(); input.len()];
    fir.process(&input, &mut out).unwrap();
    let exact = reference(&taps, &input);
    let worst = out
        .iter()
        .zip(&exact)
        .map(|(y, &(re, im))| {
            (f64::from(y.re) - re)
                .abs()
                .max((f64::from(y.im) - im).abs())
        })
        .fold(0.0, f64::max);
    assert!(worst < 1e-6, "{worst}");
}

#[test]
fn streaming_in_any_split_is_bit_identical_to_one_shot() {
    for taps_len in [1, 7, 8, 9, 63, 64, 101] {
        let taps: Vec<f32> = (0..taps_len).map(|k| 1.0 / (1.0 + k as f32)).collect();
        let input = noise(3000, 9);
        let mut once = Fir::new(&taps).unwrap();
        let mut reference = vec![Cf32::default(); input.len()];
        once.process(&input, &mut reference).unwrap();
        for block in [1, 2, 31, 64, 999] {
            let mut fir = Fir::new(&taps).unwrap();
            let mut out = vec![Cf32::default(); input.len()];
            for (src, dst) in input.chunks(block).zip(out.chunks_mut(block)) {
                fir.process(src, dst).unwrap();
            }
            assert_eq!(out, reference, "{taps_len} taps, blocks of {block}");
            let mut in_place = input.clone();
            let mut fir = Fir::new(&taps).unwrap();
            for chunk in in_place.chunks_mut(block) {
                fir.process_in_place(chunk);
            }
            assert_eq!(in_place, reference);
        }
    }
}

#[test]
fn the_filter_attenuates_a_stopband_tone_and_passes_a_passband_tone() {
    let taps = lowpass(&spec()).unwrap();
    let level = |frequency: f64| {
        let input: Vec<Cf32> = (0..4000)
            .map(|n| {
                let phase = TAU * frequency * f64::from(n) / 1e6;
                Cf32::new(phase.cos() as f32, phase.sin() as f32)
            })
            .collect();
        let mut fir = Fir::new(&taps).unwrap();
        let mut out = vec![Cf32::default(); input.len()];
        fir.process(&input, &mut out).unwrap();
        let tail = &out[taps.len()..];
        let power = tail
            .iter()
            .map(|x| f64::from(x.re * x.re + x.im * x.im))
            .sum::<f64>()
            / tail.len() as f64;
        10.0 * power.log10()
    };
    assert!(level(50_000.0).abs() < 0.01);
    assert!(level(-90_000.0).abs() < 0.01);
    assert!(level(200_000.0) < -59.5);
    assert!(level(-400_000.0) < -59.5);
}

#[test]
fn complex_taps_select_one_side_of_the_spectrum() {
    let taps = bandpass(&spec(), 250_000.0).unwrap();
    let run = |frequency: f64| {
        let input: Vec<Cf32> = (0..3000)
            .map(|n| {
                let phase = TAU * frequency * f64::from(n) / 1e6;
                Cf32::new(phase.cos() as f32, phase.sin() as f32)
            })
            .collect();
        let mut fir = Fir::new(&taps).unwrap();
        let mut out = vec![Cf32::default(); input.len()];
        fir.process(&input, &mut out).unwrap();
        let y = out[2999];
        f64::from(y.re * y.re + y.im * y.im).sqrt()
    };
    assert!((run(250_000.0) - 1.0).abs() < 1e-3);
    assert!(run(-250_000.0) < 1e-3);
}

#[test]
fn decimation_equals_every_mth_output_of_the_full_filter() {
    let taps = lowpass(&spec()).unwrap();
    let input = noise(10_007, 5);
    let mut full = Fir::new(&taps).unwrap();
    let mut all = vec![Cf32::default(); input.len()];
    full.process(&input, &mut all).unwrap();
    let mut reference_split: Option<Vec<Cf32>> = None;
    for factor in [1, 2, 3, 4, 7, 10] {
        let expected: Vec<Cf32> = all.iter().step_by(factor).copied().collect();
        for block in [1, 5, 128, 10_007] {
            let mut decimator = DecimatingFir::new(&taps, factor).unwrap();
            let mut out = vec![Cf32::default(); expected.len()];
            let mut written = 0;
            for src in input.chunks(block) {
                let n = decimator.outputs_for(src.len());
                let got = decimator
                    .process(src, &mut out[written..written + n])
                    .unwrap();
                assert_eq!(got, n);
                written += got;
            }
            assert_eq!(
                written,
                expected.len(),
                "factor {factor}, blocks of {block}"
            );
            // The full-rate filter computes eight outputs at a time (another order of the
            // additions): equal within rounding, and bit-identical across block splits.
            for (j, (a, b)) in out.iter().zip(&expected).enumerate() {
                assert!(
                    (a.re - b.re).abs() < 1e-6 && (a.im - b.im).abs() < 1e-6,
                    "factor {factor}, blocks of {block}, output {j}: {a:?} vs {b:?}"
                );
            }
            if block == 1 {
                reference_split = Some(out.clone());
            } else if let Some(reference) = &reference_split {
                assert_eq!(&out, reference, "factor {factor}, blocks of {block}");
            }
        }
        reference_split = None;
    }
}

#[test]
fn short_destinations_and_invalid_filters_are_refused() {
    assert!(Fir::<f32>::new(&[]).is_err());
    assert!(Fir::new(&vec![0.0f32; MAX_TAPS + 1]).is_err());
    assert!(DecimatingFir::new(&[1.0f32], 0).is_err());
    let mut fir = Fir::new(&[1.0f32, 2.0]).unwrap();
    assert!(!fir.is_empty());
    let mut short = [Cf32::default(); 1];
    assert!(matches!(
        fir.process(&[Cf32::new(1.0, 0.0); 2], &mut short),
        Err(DspError::DestinationTooSmall {
            needed: 2,
            available: 1
        })
    ));
    // The history did not move: the next output is the first one.
    let mut one = [Cf32::default(); 1];
    fir.process(&[Cf32::new(1.0, 0.0)], &mut one).unwrap();
    assert_eq!(one[0], Cf32::new(1.0, 0.0));
    let mut decimator = DecimatingFir::new(&[1.0f32], 3).unwrap();
    assert_eq!(decimator.factor(), 3);
    assert_eq!(decimator.outputs_for(7), 3);
    assert!(
        decimator
            .process(&[Cf32::default(); 7], &mut short)
            .is_err()
    );
    assert_eq!(
        decimator.process(&[Cf32::default(); 7], &mut [Cf32::default(); 3]),
        Ok(3)
    );
    // 7 inputs from countdown 1: outputs at 0, 3, 6; the next one is at input 9, 3 inputs away.
    assert_eq!(decimator.outputs_for(2), 0);
    assert_eq!(decimator.outputs_for(3), 1);
    decimator.reset();
    assert_eq!(decimator.outputs_for(1), 1);
}

#[test]
fn overlap_save_equals_the_direct_filter_delayed_by_its_latency() {
    for taps_len in [1, 31, 127, 600] {
        let real: Vec<f32> = (0..taps_len)
            .map(|k| ((k as f32) * 0.37).sin() / (1.0 + k as f32))
            .collect();
        let complex: Vec<Cf32> = real.iter().map(|&h| Cf32::new(h, h * 0.5)).collect();
        let input = noise(20_000, 11);
        let mut direct = Fir::new(&complex).unwrap();
        let mut expected = vec![Cf32::default(); input.len()];
        direct.process(&input, &mut expected).unwrap();
        let mut fast = FftFir::new(&complex).unwrap();
        assert_eq!(fast.len(), taps_len);
        assert!(!fast.is_empty());
        assert!(fast.fft_size() >= 4 * taps_len && fast.fft_size().is_power_of_two());
        let latency = fast.latency();
        assert_eq!(latency, fast.fft_size() - taps_len + 1);
        let mut got = vec![Cf32::default(); input.len()];
        fast.process(&input, &mut got).unwrap();
        assert!(got[..latency].iter().all(|x| *x == Cf32::default()));
        let worst = got[latency..]
            .iter()
            .zip(&expected)
            .map(|(a, b)| (a.re - b.re).abs().max((a.im - b.im).abs()))
            .fold(0.0, f32::max);
        assert!(worst < 2e-5, "{taps_len} taps: {worst}");
        // Real taps give the same result as their complex form.
        let mut real_fast = FftFir::new(&real).unwrap();
        let mut real_out = vec![Cf32::default(); input.len()];
        real_fast.process(&input, &mut real_out).unwrap();
        let mut real_direct = Fir::new(&real).unwrap();
        let mut real_expected = vec![Cf32::default(); input.len()];
        real_direct.process(&input, &mut real_expected).unwrap();
        let worst = real_out[latency..]
            .iter()
            .zip(&real_expected)
            .map(|(a, b)| (a.re - b.re).abs().max((a.im - b.im).abs()))
            .fold(0.0, f32::max);
        assert!(worst < 2e-5, "{taps_len} real taps: {worst}");
    }
}

#[test]
fn overlap_save_output_does_not_depend_on_the_split_and_resets() {
    let taps = lowpass(&spec()).unwrap();
    let input = noise(9000, 4);
    let mut once = FftFir::new(&taps).unwrap();
    let mut reference = vec![Cf32::default(); input.len()];
    once.process(&input, &mut reference).unwrap();
    for block in [1, 77, 512, 4096] {
        let mut fir = FftFir::new(&taps).unwrap();
        let mut out = vec![Cf32::default(); input.len()];
        for (src, dst) in input.chunks(block).zip(out.chunks_mut(block)) {
            fir.process(src, dst).unwrap();
        }
        assert_eq!(out, reference, "blocks of {block}");
    }
    once.reset();
    let mut again = vec![Cf32::default(); input.len()];
    once.process(&input, &mut again).unwrap();
    assert_eq!(again, reference);
    assert!(FftFir::new::<f32>(&[]).is_err());
    assert!(once.process(&input, &mut [Cf32::default(); 3]).is_err());
}
