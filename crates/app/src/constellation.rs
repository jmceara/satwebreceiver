// SPDX-License-Identifier: GPL-3.0-or-later

//! The constellation of the GOES HRIT demodulator (task 228), reader side: frames of the symbols
//! entering the soft-symbol stage are asked of the stage's [`swr_core::SymbolSnapshot`] (reached
//! through the plugin's telemetry cell), normalized, and turned into the modulation error ratio
//! (measurement `pipeline.mer_db`, calculated) and into the `pipelines.constellation` channel of
//! the API. Everything here runs on monitoring threads; the stage only copies a frame when asked
//! (`docs/modules/swr-plugin-goes-hrit.md#estimates`).

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use swr_api::{ConstellationFrame, ConstellationSource};
use swr_core::Cf32;
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};
use swr_pipeline::{InstanceManager, Pipelines};
use swr_plugin_goes_hrit::PIPELINE_ID;
use swr_plugin_goes_hrit::demod::{DemodulatorEstimates, Telemetry};

/// **Calculated**: modulation error ratio of the last constellation frame, dB.
pub const MER: &str = "pipeline.mer_db";

/// Carrier and timing loops both locked: 1, otherwise 0; unavailable until the demodulator
/// reported both loops or while no GOES HRIT pipeline runs.
pub const LOCKED: &str = "pipeline.locked";

/// Fewest points for a frame to give a MER.
const MIN_POINTS: usize = 64;
/// A frame older than this is no longer the constellation of the running pipeline.
const MAX_AGE: Duration = Duration::from_secs(3);

/// Carrier and timing loops both locked; `None` until the demodulator reported both.
#[must_use]
pub fn locked(estimates: &DemodulatorEstimates) -> Option<bool> {
    match (estimates.carrier_locked, estimates.timing_locked) {
        (Some(true), Some(true)) => Some(true),
        (Some(false), _) | (_, Some(false)) => Some(false),
        _ => None,
    }
}

/// The symbol amplitude `A` of a BPSK frame: the mean magnitude of the in-phase components.
#[must_use]
pub fn amplitude(points: &[Cf32]) -> Option<f64> {
    if points.is_empty() {
        return None;
    }
    #[allow(clippy::cast_precision_loss)]
    let a = points.iter().map(|p| f64::from(p.re.abs())).sum::<f64>() / points.len() as f64;
    (a.is_finite() && a > 0.0).then_some(a)
}

/// Modulation error ratio of a BPSK frame, dB: each point is decided to `±A` on the real axis
/// (`A` from [`amplitude`]) and `MER = 10·log10(Σ|ideal|² / Σ|point − ideal|²)`. `None` with fewer
/// than 64 points or a zero amplitude.
#[must_use]
pub fn mer_db(points: &[Cf32]) -> Option<f64> {
    if points.len() < MIN_POINTS {
        return None;
    }
    let a = amplitude(points)?;
    let error: f64 = points
        .iter()
        .map(|p| {
            let ideal = a.copysign(f64::from(p.re));
            (f64::from(p.re) - ideal).powi(2) + f64::from(p.im).powi(2)
        })
        .sum();
    #[allow(clippy::cast_precision_loss)]
    let signal = a * a * points.len() as f64;
    let mer = 10.0 * (signal / error.max(f64::MIN_POSITIVE)).log10();
    mer.is_finite().then_some(mer)
}

/// A frame of raw symbols turned into a frame of the channel: normalized by `A`, with the lock
/// state and the MER (only while locked).
#[must_use]
pub fn frame(
    instance: String,
    time: SystemTime,
    locked: Option<bool>,
    raw: &[Cf32],
) -> ConstellationFrame {
    let a = amplitude(raw);
    #[allow(clippy::cast_possible_truncation)]
    let scale = a.map_or(0.0, |a| (1.0 / a) as f32);
    ConstellationFrame {
        instance,
        time,
        locked,
        mer_db: if locked == Some(true) {
            mer_db(raw)
        } else {
            None
        },
        points: raw
            .iter()
            .map(|p| Cf32::new(p.re * scale, p.im * scale))
            .collect(),
    }
}

struct Latest {
    buffer: Vec<Cf32>,
    frame: Option<(Instant, Arc<ConstellationFrame>)>,
}

/// The constellation of the running GOES HRIT pipeline, shared by the MER measurement and the
/// API channel. Each poll asks the stage for the next frame and keeps the newest one.
pub struct Constellation {
    telemetry: Arc<Telemetry>,
    pipelines: Pipelines,
    instances: InstanceManager,
    latest: Mutex<Latest>,
}

impl Constellation {
    /// The constellation of the stages publishing into `telemetry`, active while `pipelines`
    /// holds a GOES HRIT pipeline; its instance name is read from `instances`.
    #[must_use]
    pub fn new(
        telemetry: Arc<Telemetry>,
        pipelines: Pipelines,
        instances: InstanceManager,
    ) -> Self {
        Self {
            telemetry,
            pipelines,
            instances,
            latest: Mutex::new(Latest {
                buffer: Vec::with_capacity(swr_core::SNAPSHOT_CAPACITY),
                frame: None,
            }),
        }
    }

    /// The source device of the GOES HRIT pipeline, if one exists.
    fn active_device(&self) -> Option<String> {
        self.pipelines
            .snapshots()
            .into_iter()
            .find(|(_, metrics)| metrics.pipeline == PIPELINE_ID)
            .map(|(device, _)| device)
    }

    /// The newest frame (asking the stage for the next one); `None` without a GOES HRIT pipeline
    /// or without a recent frame.
    #[must_use]
    pub fn poll(&self) -> Option<Arc<ConstellationFrame>> {
        let snapshot = self.telemetry.constellation();
        let mut latest = self.latest.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(device) = self.active_device() else {
            latest.frame = None;
            return None;
        };
        let Latest {
            buffer,
            frame: kept,
        } = &mut *latest;
        if snapshot.take(buffer) {
            let instance = self
                .instances
                .views()
                .into_iter()
                .find(|v| v.spec.source == device && v.spec.pipeline == PIPELINE_ID)
                .map_or(device, |v| v.spec.name);
            let locked = locked(&self.telemetry.snapshot());
            *kept = Some((
                Instant::now(),
                Arc::new(frame(instance, SystemTime::now(), locked, buffer)),
            ));
        }
        snapshot.request();
        match kept {
            Some((taken, frame)) if taken.elapsed() <= MAX_AGE => Some(Arc::clone(frame)),
            _ => None,
        }
    }
}

impl ConstellationSource for Constellation {
    fn latest(&self) -> Option<Arc<ConstellationFrame>> {
        self.poll()
    }
}

/// The MER as a monitoring measurement, with history (task 226 records it).
pub struct MerSource {
    constellation: Arc<Constellation>,
}

impl MerSource {
    /// The measurement of `constellation`.
    #[must_use]
    pub fn new(constellation: Arc<Constellation>) -> Self {
        Self { constellation }
    }
}

/// The lock reading of `frame`: 1 locked, 0 not locked, unavailable when the state is not known.
#[must_use]
pub fn lock_reading(frame: Option<&ConstellationFrame>) -> Reading {
    frame.and_then(|f| f.locked).map_or_else(
        || Reading::unavailable(LOCKED),
        |locked| Reading::measured(LOCKED, Value::Number(if locked { 1.0 } else { 0.0 })),
    )
}

/// The reading of `frame`: calculated while locked with a frame, unavailable otherwise.
#[must_use]
pub fn reading(frame: Option<&ConstellationFrame>) -> Reading {
    frame.and_then(|f| f.mer_db).map_or_else(
        || Reading::unavailable(MER),
        |mer| Reading::calculated(MER, Value::Number(mer)),
    )
}

impl MeasurementSource for MerSource {
    fn id(&self) -> &'static str {
        "constellation"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![
            MeasurementSpec::new(MER, "dB", true),
            MeasurementSpec::new(LOCKED, "", true),
        ]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let frame = self.constellation.poll();
        Ok(vec![
            reading(frame.as_deref()),
            lock_reading(frame.as_deref()),
        ])
    }
}

#[cfg(test)]
mod tests {
    use swr_monitor::Provenance;

    use super::*;

    /// Gaussian pairs from a fixed-seed generator (xorshift and Box-Muller).
    struct Noise(u64);

    impl Noise {
        fn uniform(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            #[allow(clippy::cast_precision_loss)]
            let u = (self.0 >> 11) as f64 / (1u64 << 53) as f64;
            u.max(1e-300)
        }

        fn gaussian(&mut self, sigma: f64) -> (f64, f64) {
            let (u, v) = (self.uniform(), self.uniform());
            let r = sigma * (-2.0 * u.ln()).sqrt();
            let t = std::f64::consts::TAU * v;
            (r * t.cos(), r * t.sin())
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    fn bpsk(n: usize, amplitude: f64, sigma: f64, seed: u64) -> Vec<Cf32> {
        let mut noise = Noise(seed);
        (0..n)
            .map(|_| {
                let bit = if noise.uniform() < 0.5 { -1.0 } else { 1.0 };
                let (i, q) = noise.gaussian(sigma);
                Cf32::new((bit * amplitude + i) as f32, q as f32)
            })
            .collect()
    }

    #[test]
    fn the_mer_of_synthetic_bpsk_is_within_half_a_decibel_of_theory() {
        // MER = A² / (2σ²) with σ per axis; the decision errors are negligible from ~10 dB.
        for (expected, amplitude) in [(12.0, 0.3), (18.0, 1.0), (25.0, 40.0)] {
            let sigma = amplitude / (2.0 * 10f64.powf(expected / 10.0)).sqrt();
            for seed in 1..=5 {
                let points = bpsk(1024, amplitude, sigma, seed * 7 + 1);
                let mer = mer_db(&points).unwrap();
                assert!((mer - expected).abs() < 0.5, "{mer} for {expected}");
                let f = frame("i".to_owned(), SystemTime::UNIX_EPOCH, Some(true), &points);
                assert_eq!(f.mer_db, Some(mer));
                let mean = f.points.iter().map(|p| f64::from(p.re.abs())).sum::<f64>() / 1024.0;
                assert!((mean - 1.0).abs() < 1e-3, "normalized by A: {mean}");
            }
        }
    }

    #[test]
    fn an_unlocked_frame_or_none_gives_no_mer() {
        // A ring: carrier unlocked, uniform phase.
        let mut noise = Noise(3);
        #[allow(clippy::cast_possible_truncation)]
        let ring: Vec<Cf32> = (0..1024)
            .map(|_| {
                let t = std::f64::consts::TAU * noise.uniform();
                Cf32::new(t.cos() as f32, t.sin() as f32)
            })
            .collect();
        for locked in [Some(false), None] {
            let f = frame("i".to_owned(), SystemTime::UNIX_EPOCH, locked, &ring);
            assert_eq!(f.mer_db, None);
            assert_eq!(reading(Some(&f)).provenance, Provenance::Unavailable);
        }
        assert_eq!(reading(None).provenance, Provenance::Unavailable);
        assert_eq!(mer_db(&ring[..10]), None, "too few points");
        assert_eq!(mer_db(&[Cf32::new(0.0, 1.0); 100]), None, "zero amplitude");
        let good = frame(
            "i".to_owned(),
            SystemTime::UNIX_EPOCH,
            Some(true),
            &bpsk(1024, 1.0, 0.05, 9),
        );
        let r = reading(Some(&good));
        assert_eq!(r.provenance, Provenance::Calculated);
        assert!(swr_monitor::is_valid_name(MER));
        assert!(swr_monitor::is_valid_name(LOCKED));
    }

    #[test]
    fn the_lock_is_published_as_one_or_zero() {
        let ring = bpsk(128, 1.0, 0.05, 4);
        for (locked, expected) in [
            (Some(true), Some(1.0)),
            (Some(false), Some(0.0)),
            (None, None),
        ] {
            let f = frame("i".to_owned(), SystemTime::UNIX_EPOCH, locked, &ring);
            let r = lock_reading(Some(&f));
            match expected {
                Some(v) => {
                    assert_eq!(r.provenance, Provenance::Measured);
                    assert_eq!(r.value, Some(Value::Number(v)));
                }
                None => assert_eq!(r.provenance, Provenance::Unavailable),
            }
        }
        assert_eq!(lock_reading(None).provenance, Provenance::Unavailable);
    }

    #[test]
    fn the_lock_needs_both_loops() {
        let e = |c, t| DemodulatorEstimates {
            carrier_locked: c,
            timing_locked: t,
            ..DemodulatorEstimates::default()
        };
        assert_eq!(locked(&e(Some(true), Some(true))), Some(true));
        assert_eq!(locked(&e(Some(true), Some(false))), Some(false));
        assert_eq!(locked(&e(Some(false), None)), Some(false));
        assert_eq!(locked(&e(Some(true), None)), None);
        assert_eq!(locked(&e(None, None)), None);
    }
}
