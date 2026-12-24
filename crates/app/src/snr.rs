// SPDX-License-Identifier: GPL-3.0-or-later

//! The signal-to-noise ratio of the running reception as a measurement with history (task 424):
//! every [`PERIOD`] a low-priority thread takes under a second of samples of the receiver of the
//! first running pipeline and measures the band of its satellite in their spectrum
//! (`swr_dsp::spectrum::measure_band`, the method of `docs/modules/swr-dsp.md#signal-quality`).
//!
//! It neither uses nor changes the spectrum tap an operator watches, never starts a stream and
//! holds its subscription only while it measures; when it falls behind it loses its own blocks,
//! never those of the reception. Without a running reception, or with the band outside the span,
//! the measurement is unavailable; no value is invented.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use swr_config::ConfigManager;
use swr_core::{
    Service, ServiceError, ShutdownSignal, StopToken, ThreadHandle, ThreadManager, ThreadRole,
    ThreadSpec,
};
use swr_device::{ConnectionManager, ConsumerClass, DeviceId, SubscriberSpec};
use swr_dsp::fft::FftLimits;
use swr_dsp::spectrum::{QualityBand, measure_band};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};
use swr_pipeline::{InstanceManager, State};
use swr_plugin::PluginRegistry;
use swr_satellite::SatelliteManager;

/// **Estimate**: signal power over noise power in the band of the satellite, dB.
pub const SNR: &str = "pipeline.snr_db";

/// Time between two measurements.
pub const PERIOD: Duration = Duration::from_secs(10);
/// Longest wait for the samples of one measurement.
const TIMEOUT: Duration = Duration::from_secs(4);
/// A value older than this is no longer the SNR of the running reception.
const MAX_AGE: Duration = Duration::from_secs(30);
/// Longest wait between two looks at the stop request.
const SLICE: Duration = Duration::from_millis(250);
/// Blocks waiting for the probe; the oldest is dropped when it falls behind.
const QUEUE_BLOCKS: usize = 4;
/// Prefix of the identifier of a recorded file, which has no live signal.
const FILE_SOURCE: &str = "file:";

/// One measurement: `None` when nothing can be measured now.
pub type Probe = Box<dyn FnMut() -> Option<f64> + Send>;

/// The last value and when it was measured.
#[derive(Debug, Default)]
pub struct Latest(Mutex<Option<(Instant, f64)>>);

impl Latest {
    fn set(&self, value: Option<f64>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) =
            value.map(|value| (Instant::now(), value));
    }

    /// The value while it is recent at `now`.
    fn at(&self, now: Instant) -> Option<f64> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .filter(|(measured, _)| now.saturating_duration_since(*measured) <= MAX_AGE)
            .map(|(_, value)| value)
    }
}

/// The SNR as a monitoring measurement.
pub struct SnrSource {
    latest: Arc<Latest>,
}

impl SnrSource {
    /// The measurement `latest` holds.
    #[must_use]
    pub fn new(latest: Arc<Latest>) -> Self {
        Self { latest }
    }
}

impl MeasurementSource for SnrSource {
    fn id(&self) -> &'static str {
        "snr"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![MeasurementSpec::new(SNR, "dB", true)]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        Ok(vec![self.latest.at(Instant::now()).map_or_else(
            || Reading::unavailable(SNR),
            |snr| Reading::estimate(SNR, Value::Number(snr)),
        )])
    }
}

/// The probe of the application: the receiver, the frequency and the width come from the running
/// instance, its satellite profile (operator overrides included) and what its plugin declares.
pub fn probe(
    connections: ConnectionManager,
    instances: InstanceManager,
    plugins: Arc<PluginRegistry>,
    satellites: Arc<SatelliteManager>,
    configuration: Arc<ConfigManager>,
    limits: FftLimits,
) -> Probe {
    Box::new(move || {
        let spec = instances
            .views()
            .into_iter()
            .find(|view| {
                matches!(view.state, State::Running | State::Warning(_))
                    && !view.spec.source.starts_with(FILE_SOURCE)
            })?
            .spec;
        let plugin = plugins.get(&spec.plugin)?.info()?;
        let id = DeviceId::parse(&spec.source)?;
        let frequency = match spec.satellite.as_deref() {
            Some(satellite) => crate::tuning::transmission_frequency(
                &satellites,
                &configuration,
                satellite,
                &plugin.protocol,
            )
            .ok()?,
            None => connections.status(&id)?.settings?.frequency.0,
        };
        #[allow(clippy::cast_precision_loss)] // hertz below 2^53
        let band = QualityBand {
            center_hz: frequency as f64,
            bandwidth_hz: plugin.hardware_requirements.min_bandwidth_hz,
        };
        let mut receiver = connections
            .subscribe(
                &id,
                &SubscriberSpec::new("snr", ConsumerClass::Spectrum, QUEUE_BLOCKS),
            )
            .ok()?;
        measure_band(&mut receiver, &limits, band, TIMEOUT).map(|q| f64::from(q.snr_db))
    })
}

/// Measures now and then every `period` until stopped.
fn run(probe: &mut Probe, latest: &Latest, period: Duration, stop: &StopToken) {
    while !stop.is_stopped() {
        latest.set(probe());
        let next = Instant::now() + period;
        while !stop.is_stopped() && Instant::now() < next {
            std::thread::sleep(SLICE.min(period));
        }
    }
}

/// The thread that measures; stopped before the devices are released.
pub struct SnrService {
    threads: ThreadManager,
    parts: Option<(Probe, Arc<Latest>)>,
    period: Duration,
    handle: Option<ThreadHandle>,
}

impl SnrService {
    /// A service writing what `probe` measures into `latest`.
    #[must_use]
    pub fn new(probe: Probe, latest: Arc<Latest>, threads: &ThreadManager) -> Self {
        Self {
            threads: threads.clone(),
            parts: Some((probe, latest)),
            period: PERIOD,
            handle: None,
        }
    }
}

impl Service for SnrService {
    fn name(&self) -> &'static str {
        "snr"
    }

    fn start(&mut self, _shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let mut parts = Some(
            self.parts
                .take()
                .ok_or_else(|| ServiceError::new("the SNR probe is already started"))?,
        );
        let period = self.period;
        let handle = self
            .threads
            .spawn(
                ThreadSpec::new("swr-snr", ThreadRole::LowPriority),
                move |stop| {
                    if let Some((mut probe, latest)) = parts.take() {
                        run(&mut probe, &latest, period, stop);
                    }
                    Ok(())
                },
            )
            .map_err(|error| ServiceError::new(format!("the SNR probe: {error}")))?;
        self.handle = Some(handle);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.stop();
            let _ = handle.join_timeout(TIMEOUT + Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
mod tests {
    use swr_monitor::Provenance;

    use super::*;

    fn value(latest: &Arc<Latest>) -> Reading {
        SnrSource::new(Arc::clone(latest))
            .sample()
            .unwrap()
            .remove(0)
    }

    #[test]
    fn the_measurement_is_an_estimate_while_recent_and_unavailable_otherwise() {
        let latest = Arc::new(Latest::default());
        assert_eq!(value(&latest).provenance, Provenance::Unavailable);
        latest.set(Some(5.4));
        let reading = value(&latest);
        assert_eq!(reading.name, SNR);
        assert_eq!(reading.provenance, Provenance::Estimate);
        assert_eq!(reading.value, Some(Value::Number(5.4)));
        assert_eq!(latest.at(Instant::now() + MAX_AGE * 2), None, "an old one");
        latest.set(None);
        assert_eq!(value(&latest).value, None, "the reception stopped");
    }

    #[test]
    fn the_service_measures_until_it_stops() {
        let latest = Arc::new(Latest::default());
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = Arc::clone(&count);
        let mut service = SnrService::new(
            Box::new(move || {
                seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Some(3.0)
            }),
            Arc::clone(&latest),
            &ThreadManager::new(),
        );
        service.period = Duration::from_millis(5);
        service.start(ShutdownSignal::new()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while count.load(std::sync::atomic::Ordering::SeqCst) < 3 {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(2));
        }
        service.stop();
        let after = count.load(std::sync::atomic::Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(count.load(std::sync::atomic::Ordering::SeqCst), after);
        assert_eq!(latest.at(Instant::now()), Some(3.0));
    }
}
