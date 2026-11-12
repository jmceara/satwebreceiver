// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the DC blocker and the imbalance estimate: DC removal within the documented settling
//! time, the notch response, reset on discontinuity, block independence, long-run stability and
//! the imbalance estimate on synthetic signals.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::unwrap_used
)]

use std::f64::consts::TAU;

use super::*;

const FS: f64 = 48_000.0;

fn tone(amplitude: f64, frequency: f64, len: usize) -> Vec<Cf32> {
    (0..len)
        .map(|n| {
            let p = TAU * frequency * n as f64 / FS;
            Cf32::new((amplitude * p.cos()) as f32, (amplitude * p.sin()) as f32)
        })
        .collect()
}

fn rms(x: &[Cf32]) -> f64 {
    (x.iter()
        .map(|s| f64::from(s.re).powi(2) + f64::from(s.im).powi(2))
        .sum::<f64>()
        / x.len() as f64)
        .sqrt()
}

/// Deterministic uniform noise in [-1, 1).
fn noise(len: usize, seed: u64) -> Vec<f64> {
    let mut state = seed;
    (0..len)
        .map(|_| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((state >> 11) as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
        })
        .collect()
}

#[test]
fn rejects_invalid_parameters() {
    assert!(DcBlocker::new(0.0, 0.01).is_err());
    assert!(DcBlocker::new(f64::NAN, 0.01).is_err());
    assert!(DcBlocker::new(FS, f64::INFINITY).is_err());
    assert!(
        DcBlocker::new(FS, 0.5 / FS).is_err(),
        "shorter than a sample"
    );
    let mut b = DcBlocker::new(FS, 0.01).unwrap();
    assert!(b.set_time_constant(-1.0).is_err());
    assert!(
        (b.time_constant_s() - 0.01).abs() < 1e-15,
        "unchanged on error"
    );
    assert!(b.settling_time_s(1.5).is_none());
}

#[test]
fn dc_step_is_removed_within_the_documented_settling_time() {
    let tau = 0.01;
    let mut b = DcBlocker::new(FS, tau).unwrap();
    // Zero signal first so the mean is primed at 0, then a DC step.
    let mut warm = vec![Cf32::default(); 100];
    b.process(&mut warm);
    let mut x = vec![Cf32::new(0.3, -0.2); (FS * 10.0 * tau) as usize];
    b.process(&mut x);
    let settle = (b.settling_time_s(0.01).unwrap() * FS).ceil() as usize;
    assert!(f64::from(x[0].re) > 0.25, "the step shows at first");
    // After 4.6 tau the residue is at most 1 % of the step.
    assert!(f64::from(x[settle].re).abs() <= 0.3 * 0.011);
    assert!(f64::from(x[settle].im).abs() <= 0.2 * 0.011);
    let last = x[x.len() - 1];
    assert!(f64::from(last.re).abs() < 1e-3 && f64::from(last.im).abs() < 1e-3);
    assert!((b.dc().i - 0.3).abs() < 1e-3 && (b.dc().q + 0.2).abs() < 1e-3);
    assert!(b.dc().magnitude() > 0.35);
}

#[test]
fn first_sample_after_start_shows_no_step() {
    let mut b = DcBlocker::new(FS, 0.05).unwrap();
    let mut x = vec![Cf32::new(0.4, 0.4); 1000];
    b.process(&mut x);
    assert!(x.iter().all(|s| s.re.abs() < 1e-5 && s.im.abs() < 1e-5));
}

#[test]
fn signal_outside_the_notch_is_preserved() {
    let mut b = DcBlocker::new(FS, 0.01).unwrap(); // cutoff ~ 16 Hz
    let mut x = tone(0.5, 1000.0, 20_000);
    let reference = x.clone();
    b.process(&mut x);
    let gain = rms(&x[10_000..]) / rms(&reference[10_000..]);
    assert!((gain - 1.0).abs() < 0.01, "gain {gain}");
    assert!((b.response_magnitude(1000.0) - 1.0).abs() < 0.01);
}

#[test]
fn tone_near_dc_is_attenuated_per_the_response() {
    let tau = 0.01;
    for f in [2.0, 8.0, 16.0, 50.0] {
        let mut b = DcBlocker::new(FS, tau).unwrap();
        let n = (FS * 0.5) as usize;
        let mut x = tone(0.5, f, n);
        b.process(&mut x);
        let measured = rms(&x[n / 2..]) / 0.5;
        let expected = b.response_magnitude(f);
        assert!(
            (measured - expected).abs() < 0.05 * expected.max(0.1),
            "{f} Hz: measured {measured}, expected {expected}"
        );
    }
    let b = DcBlocker::new(FS, tau).unwrap();
    let at_cutoff = b.response_magnitude(b.cutoff_hz());
    assert!(
        (at_cutoff - std::f64::consts::FRAC_1_SQRT_2).abs() < 0.02,
        "{at_cutoff}"
    );
    assert!(b.response_magnitude(0.0) < 1e-12, "exact zero at DC");
}

#[test]
fn reset_on_discontinuity_forgets_the_mean() {
    let mut b = DcBlocker::new(FS, 0.1).unwrap();
    let mut a = vec![Cf32::new(0.5, 0.5); 20_000];
    b.process(&mut a);
    assert!((b.dc().i - 0.5).abs() < 1e-3);
    // Without a reset a new level shows a long transient.
    let mut kept = b.clone();
    let mut x1 = vec![Cf32::new(-0.5, -0.5); 10];
    kept.process_flagged(&mut x1, false);
    assert!(x1[0].re < -0.9);
    // With the discontinuity flag it starts clean.
    let mut x2 = vec![Cf32::new(-0.5, -0.5); 10];
    b.process_flagged(&mut x2, true);
    assert!(x2[0].re.abs() < 1e-6 && x2[0].im.abs() < 1e-6);
    b.reset();
    assert_eq!(b.dc(), DcLevel::default());
}

#[test]
fn block_splits_give_identical_output() {
    let signal: Vec<Cf32> = noise(5000, 1)
        .chunks(2)
        .map(|c| Cf32::new(c[0] as f32 * 0.3 + 0.2, c[1] as f32 * 0.3 - 0.1))
        .collect();
    let mut whole = signal.clone();
    DcBlocker::new(FS, 0.02).unwrap().process(&mut whole);
    let mut split = signal;
    let mut b = DcBlocker::new(FS, 0.02).unwrap();
    for part in split.chunks_mut(173) {
        b.process(part);
    }
    assert_eq!(whole, split);
}

#[test]
fn process_into_matches_in_place_and_checks_the_destination() {
    let input = tone(0.5, 300.0, 1000);
    let mut in_place = input.clone();
    DcBlocker::new(FS, 0.02).unwrap().process(&mut in_place);
    let mut out = vec![Cf32::default(); 1000];
    let mut b = DcBlocker::new(FS, 0.02).unwrap();
    b.process_into(&input, &mut out).unwrap();
    assert_eq!(in_place, out);
    let mut small = vec![Cf32::default(); 10];
    let before = b.dc();
    assert_eq!(
        b.process_into(&input, &mut small),
        Err(DspError::DestinationTooSmall {
            needed: 1000,
            available: 10
        })
    );
    assert_eq!(b.dc(), before, "state unchanged on error");
}

#[test]
fn long_run_is_stable() {
    // 10 million samples of a tone plus DC: the output stays centered, no drift.
    let mut b = DcBlocker::new(FS, 0.05).unwrap();
    let block: Vec<Cf32> = tone(0.25, 1234.0, 100_000)
        .iter()
        .map(|s| Cf32::new(s.re + 0.1, s.im - 0.1))
        .collect();
    let (mut sum, mut count) = (0.0f64, 0usize);
    for round in 0..100 {
        let mut x = block.clone();
        b.process(&mut x);
        if round >= 2 {
            sum += x.iter().map(|s| f64::from(s.re)).sum::<f64>();
            count += x.len();
        }
    }
    // The tone averages out over many blocks; the output mean shows no drift.
    let mean = sum / count as f64;
    assert!(mean.abs() < 1e-3, "{mean}");
    assert!((b.dc().i - 0.1).abs() < 1e-3);
}

#[test]
fn estimator_reads_balanced_signals_as_zero() {
    let x = tone(0.5, 1000.0, 48_000);
    let mut e = ImbalanceEstimator::new();
    assert!(e.estimate().is_none(), "no estimate before samples");
    e.update(&x);
    let est = e.estimate().unwrap();
    assert!(
        est.gain_db.abs() < 0.01 && est.phase_deg.abs() < 0.1,
        "{est:?}"
    );
    assert_eq!(e.count(), 48_000);
    e.reset();
    assert_eq!(e.count(), 0);
}

#[test]
fn estimator_recovers_gain_and_phase_imbalance_on_a_tone() {
    for (gain_db, phase_deg) in [(1.0, 5.0), (-2.0, -8.0), (0.5, 0.0), (0.0, 12.0)] {
        let g = 10f64.powf(gain_db / 20.0);
        let phi = f64::to_radians(phase_deg);
        let x: Vec<Cf32> = (0..48_000_u32)
            .map(|n| {
                let theta = TAU * 1000.0 * f64::from(n) / FS;
                Cf32::new(
                    theta.cos() as f32 * 0.5,
                    (g * (theta + phi).sin()) as f32 * 0.5,
                )
            })
            .collect();
        let mut e = ImbalanceEstimator::new();
        e.update(&x);
        let est = e.estimate().unwrap();
        assert!((est.gain_db - gain_db).abs() < 0.02, "{est:?} vs {gain_db}");
        assert!(
            (est.phase_deg - phase_deg).abs() < 0.2,
            "{est:?} vs {phase_deg}"
        );
    }
}

#[test]
fn estimator_recovers_imbalance_on_noise_after_dc_removal() {
    let g = 10f64.powf(1.5 / 20.0);
    let phi = f64::to_radians(6.0);
    let n = noise(400_000, 7);
    let mut y: Vec<Cf32> = n
        .chunks(2)
        .map(|c| {
            let (i, q) = (c[0], c[1]);
            // q' = g (q cos phi + i sin phi); a DC offset on both channels.
            Cf32::new(
                (i + 0.2) as f32,
                (g * (q * phi.cos() + i * phi.sin()) - 0.15) as f32,
            )
        })
        .collect();
    DcBlocker::new(FS, 0.01).unwrap().process(&mut y);
    let mut e = ImbalanceEstimator::new();
    e.update(&y[2000..]);
    let est = e.estimate().unwrap();
    assert!((est.gain_db - 1.5).abs() < 0.1, "{est:?}");
    assert!((est.phase_deg - 6.0).abs() < 0.7, "{est:?}");
}

#[test]
fn estimator_without_power_returns_none() {
    let mut e = ImbalanceEstimator::new();
    e.update(&vec![Cf32::new(1.0, 0.0); 2000]);
    assert!(e.estimate().is_none());
}
