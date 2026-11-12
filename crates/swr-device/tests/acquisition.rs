// SPDX-License-Identifier: GPL-3.0-or-later

//! The acquisition stage against the simulated driver and a wrapper that falsifies the driver's
//! timestamps (docs/modules/swr-device.md#acquisition). No hardware.

// Test helpers may unwrap and panic.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use swr_core::{
    EventBus, IqBlock, OverflowPolicy, PopTimeoutError, Received, Receiver, SampleFormat,
    StandardState,
};
use swr_device::{
    AcquisitionSettings, AcquisitionState, ConnectionError, ConnectionManager, ConnectionSettings,
    ConsumerClass, DeviceId, DeviceManager, DiscoverySettings, DriverSource, Lifecycle,
    ManualClock, ReconnectPolicy, SubscriberSpec,
};
use swr_sdr_hal::contract::{
    AgcSetting, Capabilities, Decibels, Device, DeviceSettings, DeviceStatus, GainLevel, GainMode,
    Hertz, ReadInfo, SampleBuffer, SamplesPerSecond, StageGain, StreamError, StreamReader,
};
use swr_sdr_hal::simulated::{self, InstalledUnit, Pacing, Profile, SimulatedUnit};
use swr_sdr_hal::{DeviceDescriptor, DriverId, SdrHalError};

/// A guard against a hang, not an expectation: a loaded machine may be slow.
const WAIT: Duration = Duration::from_secs(60);
const RATE: u64 = 250_000;
const BLOCK: usize = 4096;

struct Rig {
    manager: ConnectionManager,
    clock: ManualClock,
}

fn settings(pool_blocks: usize) -> ConnectionSettings {
    ConnectionSettings {
        poll_interval: Duration::from_millis(2),
        acquisition: AcquisitionSettings {
            block_samples: BLOCK,
            pool_blocks,
            read_timeout: Duration::from_millis(20),
            max_subscribers: 4,
            ..AcquisitionSettings::default()
        },
        reconnect: ReconnectPolicy {
            enabled: true,
            initial_interval: Duration::from_secs(1),
            max_interval: Duration::from_secs(4),
        },
        ..ConnectionSettings::default()
    }
}

fn rig_with(sources: Vec<DriverSource>, pool_blocks: usize) -> Rig {
    let devices = DeviceManager::new(
        sources,
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    let clock = ManualClock::new();
    let manager = ConnectionManager::with_clock(
        devices.clone(),
        settings(pool_blocks),
        None,
        Arc::new(clock.clone()),
    );
    devices.scan_now();
    Rig { manager, clock }
}

fn unit(name: &str) -> (InstalledUnit, DeviceId) {
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::Unpaced,
        ..SimulatedUnit::new(name, Profile::Minimal)
    })
    .unwrap();
    let id = DeviceId::parse(&format!("simulated:sn:SIM-{name}")).unwrap();
    (installed, id)
}

fn tuning(frequency: u64) -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(frequency),
        sample_rate: SamplesPerSecond(RATE),
        bandwidth: None,
        gain: GainMode::Stages(vec![StageGain {
            stage: "tuner".to_owned(),
            level: GainLevel::Decibels(Decibels(20.0)),
        }]),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cu8,
        device_settings: Vec::new(),
    }
}

/// A streaming device on a fresh rig.
fn streaming(name: &str, pool_blocks: usize) -> (Rig, InstalledUnit, DeviceId) {
    let rig = rig_with(DriverSource::registry(), pool_blocks);
    let (installed, id) = unit(name);
    rig.manager.devices().scan_now();
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &tuning(1_694_100_000)).unwrap();
    (rig, installed, id)
}

/// A processing subscriber, or a spectrum tap for `DropOldest`, with `policy`.
fn spec(name: &str, capacity: usize, policy: OverflowPolicy) -> SubscriberSpec {
    let class = if policy == OverflowPolicy::DropOldest {
        ConsumerClass::Spectrum
    } else {
        ConsumerClass::Processing
    };
    SubscriberSpec::new(name, class, capacity).with_policy(policy)
}

fn next(rx: &mut Receiver<IqBlock>) -> Received<IqBlock> {
    rx.pop_timeout(WAIT).unwrap()
}

fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

fn finish(rig: &Rig, installed: &InstalledUnit) {
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

// ---- metadata and sustained acquisition ---------------------------------------------------------

#[test]
fn blocks_carry_native_samples_and_their_metadata() {
    let (rig, installed, id) = streaming("acq-metadata", 32);
    let mut rx = rig
        .manager
        .subscribe(&id, &spec("test", 64, OverflowPolicy::DropNewest))
        .unwrap();
    assert_eq!(
        rig.manager.acquisition(&id).unwrap().state,
        AcquisitionState::Idle
    );
    let before = std::time::SystemTime::now();
    rig.manager.start_stream(&id).unwrap();
    let first = next(&mut rx);
    let mut previous = first.item.metadata();
    assert_eq!(first.item.format(), SampleFormat::Cu8);
    assert!(!first.item.is_empty() && first.item.len() <= BLOCK);
    assert_eq!(previous.center_frequency_hz, 1_694_100_000);
    #[allow(clippy::float_cmp)] // an exact integer value
    {
        assert_eq!(previous.sample_rate_hz, 250_000.0);
    }
    assert!(previous.monotonic_time.is_some());
    let wall = previous.wall_time.unwrap();
    assert!(wall + Duration::from_secs(1) >= before);
    for _ in 0..20 {
        let received = next(&mut rx);
        let metadata = received.item.metadata();
        assert_eq!(received.lost, 0);
        assert_eq!(metadata.sequence, previous.sequence + 1);
        assert!(!metadata.discontinuity);
        assert!(metadata.monotonic_time >= previous.monotonic_time);
        previous = metadata;
    }
    let status = rig.manager.acquisition(&id).unwrap();
    assert_eq!(status.state, AcquisitionState::Running);
    assert_eq!(status.state.standard(), StandardState::Running);
    assert_eq!(status.format, Some(SampleFormat::Cu8));
    assert_eq!(status.pool.unwrap().capacity, 32);
    assert_eq!(status.subscribers.len(), 1);
    assert_eq!(status.subscribers[0].name, "test");
    finish(&rig, &installed);
}

#[test]
fn a_stalled_consumer_never_stalls_acquisition_or_the_other_consumers() {
    // Real-time pacing: the rate is the point. A loaded machine may starve a thread, so the
    // assertions are the ones that hold whatever the load: every block is either contiguous or
    // flagged, and every sample is either received or counted as lost.
    let rig = rig_with(DriverSource::registry(), 32);
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new("acq-stalled", Profile::Minimal)
    })
    .unwrap();
    let id = DeviceId::parse("simulated:sn:SIM-acq-stalled").unwrap();
    rig.manager.devices().scan_now();
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &tuning(1_694_100_000)).unwrap();
    // A stalled consumer that never reads, a slow tap and a fast consumer (room for seconds of
    // blocks, so that only a real stall of the consumer thread could overflow it).
    let stalled = rig
        .manager
        .subscribe(&id, &spec("stalled", 2, OverflowPolicy::DropNewest))
        .unwrap();
    let mut slow = rig
        .manager
        .subscribe(&id, &spec("slow", 4, OverflowPolicy::DropOldest))
        .unwrap();
    let mut fast = rig
        .manager
        .subscribe(&id, &spec("fast", 1024, OverflowPolicy::DropNewest))
        .unwrap();
    rig.manager.start_stream(&id).unwrap();
    let slow_reader = thread::spawn(move || {
        let mut received = 0u64;
        let mut lost = 0u64;
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            if let Ok(r) = slow.pop_timeout(Duration::from_millis(50)) {
                received += 1;
                lost += r.lost;
                thread::sleep(Duration::from_millis(40));
            }
        }
        (received, lost)
    });
    let start = Instant::now();
    let mut samples = 0u64;
    let mut fast_lost = 0u64;
    let mut last_sequence = None;
    while start.elapsed() < Duration::from_millis(1500) {
        let received = next(&mut fast);
        fast_lost += received.lost;
        let metadata = received.item.metadata();
        if let Some(last) = last_sequence
            && received.lost == 0
            && !metadata.discontinuity
        {
            assert_eq!(
                metadata.sequence,
                last + 1,
                "the fast consumer sees every block or is told of the gap"
            );
        }
        last_sequence = Some(metadata.sequence);
        samples += u64::try_from(received.item.len()).unwrap();
    }
    let elapsed = start.elapsed().as_secs_f64();
    let (slow_received, slow_lost) = slow_reader.join().unwrap();
    assert!(
        slow_received > 0 && slow_lost > 0,
        "the slow tap lost its own blocks"
    );
    let status = rig.manager.acquisition(&id).unwrap();
    // Full rate: what the fast consumer received and what the stage counted as lost together
    // cover the sample rate, so the stalled consumer did not slow the acquisition down.
    #[allow(clippy::cast_precision_loss)] // counts far below 2^52
    let (accounted, nominal) = (
        (samples + status.stream.total_lost()) as f64 / elapsed,
        RATE as f64,
    );
    assert!(accounted > 0.8 * nominal, "accounted {accounted} samples/s");
    let _ = fast_lost;
    let stalled_status = status
        .subscribers
        .iter()
        .find(|s| s.name == "stalled")
        .unwrap();
    assert!(stalled_status.queue.dropped_newest > 0);
    assert_eq!(stalled_status.queue.len, 2);
    drop(stalled);
    finish(&rig, &installed);
}

// ---- losses ------------------------------------------------------------------------------------

#[test]
fn an_exhausted_pool_is_counted_as_loss_and_the_device_is_drained() {
    // Four blocks only, all held by a consumer that does not read.
    let (rig, installed, id) = streaming("acq-exhausted", 4);
    let holder = rig
        .manager
        .subscribe(&id, &spec("holder", 4, OverflowPolicy::DropNewest))
        .unwrap();
    rig.manager.start_stream(&id).unwrap();
    wait_until("the pool exhausted", || {
        rig.manager
            .acquisition(&id)
            .unwrap()
            .stream
            .exhausted_blocks
            >= 10
    });
    let status = rig.manager.acquisition(&id).unwrap();
    assert!(status.pool.unwrap().exhausted >= 10);
    assert!(status.stream.exhausted_samples >= 10);
    // The device was drained all the same: the driver itself lost nothing.
    assert_eq!(status.stream.samples_lost, 0);
    // Once the blocks are released, publication resumes with the gap flagged.
    let mut reader = rig
        .manager
        .subscribe(&id, &spec("reader", 8, OverflowPolicy::DropNewest))
        .unwrap();
    drop(holder);
    let resumed = next(&mut reader);
    let mut flagged = resumed.item.metadata().discontinuity;
    let mut previous = resumed.item.metadata().sequence;
    for _ in 0..3 {
        let block = next(&mut reader).item.metadata();
        flagged |= block.discontinuity;
        previous = block.sequence;
    }
    assert!(
        flagged,
        "the first blocks after the exhaustion carry the gap"
    );
    assert!(previous > 4, "sequence numbers count the discarded blocks");
    finish(&rig, &installed);
}

#[test]
fn a_loss_reported_by_the_driver_is_flagged_and_counted() {
    let (rig, installed, id) = streaming("acq-driver-loss", 32);
    let mut rx = rig
        .manager
        .subscribe(&id, &spec("test", 64, OverflowPolicy::DropNewest))
        .unwrap();
    rig.manager.start_stream(&id).unwrap();
    for _ in 0..3 {
        assert!(!next(&mut rx).item.metadata().discontinuity);
    }
    installed.faults().lose_samples(5_000);
    let deadline = Instant::now() + WAIT;
    while rig.manager.acquisition(&id).unwrap().stream.samples_lost < 5_000 {
        let _ = next(&mut rx);
        assert!(Instant::now() < deadline, "the loss was not counted");
    }
    let stream = rig.manager.acquisition(&id).unwrap().stream;
    assert!(stream.samples_lost >= 5_000);
    assert!(stream.discontinuities >= 1);
    assert_eq!(
        stream.timing_gaps, 0,
        "a reported loss is not counted twice"
    );
    finish(&rig, &installed);
}

// ---- retune and reconnection -------------------------------------------------------------------

#[test]
fn a_retune_marks_a_discontinuity_and_carries_the_new_frequency() {
    let (rig, installed, id) = streaming("acq-retune", 32);
    let mut rx = rig
        .manager
        .subscribe(&id, &spec("test", 64, OverflowPolicy::DropNewest))
        .unwrap();
    rig.manager.start_stream(&id).unwrap();
    next(&mut rx);
    rig.manager
        .set_frequency(&id, Hertz(1_694_200_000))
        .unwrap();
    let deadline = Instant::now() + WAIT;
    let retuned = loop {
        let block = next(&mut rx).item.metadata();
        if block.center_frequency_hz == 1_694_200_000 {
            break block;
        }
        assert!(!block.discontinuity);
        assert!(Instant::now() < deadline, "the new frequency never arrived");
    };
    assert!(retuned.discontinuity);
    assert!(!next(&mut rx).item.metadata().discontinuity);
    assert_eq!(rig.manager.acquisition(&id).unwrap().stream.retunes, 1);
    finish(&rig, &installed);
}

#[test]
fn acquisition_resumes_after_a_reconnection_with_its_subscribers() {
    let (rig, installed, id) = streaming("acq-reconnect", 32);
    let mut rx = rig
        .manager
        .subscribe(&id, &spec("pipeline", 64, OverflowPolicy::DropNewest))
        .unwrap();
    rig.manager.start_stream(&id).unwrap();
    let before = next(&mut rx).item.metadata().sequence;
    installed.faults().disconnect();
    wait_until("reconnecting", || {
        rig.manager.state(&id).unwrap().lifecycle == Lifecycle::Reconnecting
    });
    wait_until("interrupted", || {
        rig.manager.acquisition(&id).unwrap().state == AcquisitionState::Interrupted
    });
    assert!(matches!(
        rig.manager.acquisition(&id).unwrap().state.standard(),
        StandardState::Warning(_)
    ));
    rig.clock.advance(Duration::from_secs(1));
    wait_until("streaming again", || {
        rig.manager.state(&id).unwrap().lifecycle == Lifecycle::Streaming
    });
    // Blocks queued before the loss may still be there; the first one after it is flagged.
    let deadline = Instant::now() + WAIT;
    let resumed = loop {
        let block = next(&mut rx).item.metadata();
        if block.discontinuity {
            break block;
        }
        assert!(Instant::now() < deadline, "no resumption seen");
    };
    assert!(resumed.sequence > before);
    assert_eq!(resumed.center_frequency_hz, 1_694_100_000);
    let status = rig.manager.acquisition(&id).unwrap();
    assert!(status.stream.interruptions >= 1);
    assert_eq!(status.state, AcquisitionState::Running);
    finish(&rig, &installed);
}

// ---- subscribers ------------------------------------------------------------------------------

#[test]
fn subscribers_attach_and_detach_while_acquisition_runs() {
    let (rig, installed, id) = streaming("acq-attach", 32);
    rig.manager.start_stream(&id).unwrap();
    wait_until("running", || {
        rig.manager.acquisition(&id).unwrap().state == AcquisitionState::Running
    });
    let mut late = rig
        .manager
        .subscribe(&id, &spec("late", 16, OverflowPolicy::DropOldest))
        .unwrap();
    next(&mut late);
    let others: Vec<_> = (0..3)
        .map(|n| {
            rig.manager
                .subscribe(&id, &spec(&format!("s{n}"), 1, OverflowPolicy::DropNewest))
                .unwrap()
        })
        .collect();
    assert_eq!(
        rig.manager
            .subscribe(&id, &spec("one-too-many", 1, OverflowPolicy::DropNewest))
            .err(),
        Some(ConnectionError::SubscriberLimit { limit: 4 })
    );
    assert_eq!(
        rig.manager
            .subscribe(&id, &spec("empty", 0, OverflowPolicy::DropNewest))
            .err(),
        Some(ConnectionError::InvalidSubscription)
    );
    drop(others);
    assert_eq!(rig.manager.acquisition(&id).unwrap().subscribers.len(), 1);
    let blocks = rig.manager.acquisition(&id).unwrap().stream.blocks;
    wait_until("acquisition continues", || {
        rig.manager.acquisition(&id).unwrap().stream.blocks > blocks + 5
    });
    // Released: the subscriber drains, then sees the end.
    rig.manager.disconnect(&id).unwrap();
    let mut closed = false;
    for _ in 0..64 {
        if let Err(PopTimeoutError::Closed) = late.pop_timeout(Duration::from_secs(1)) {
            closed = true;
            break;
        }
    }
    assert!(closed);
    assert_eq!(
        rig.manager
            .subscribe(&id, &spec("after", 1, OverflowPolicy::DropNewest))
            .err(),
        Some(ConnectionError::NotConnected)
    );
    finish(&rig, &installed);
}

#[test]
fn a_subscription_survives_a_stream_restart() {
    let (rig, installed, id) = streaming("acq-restart", 32);
    let mut rx = rig
        .manager
        .subscribe(&id, &spec("test", 64, OverflowPolicy::DropNewest))
        .unwrap();
    rig.manager.start_stream(&id).unwrap();
    next(&mut rx);
    rig.manager.stop_stream(&id).unwrap();
    assert_eq!(
        rig.manager.acquisition(&id).unwrap().state,
        AcquisitionState::Idle
    );
    while rx.try_pop().is_ok() {}
    rig.manager.start_stream(&id).unwrap();
    let block = next(&mut rx).item.metadata();
    assert_eq!(block.sequence, 0, "a new stream numbers from 0");
    finish(&rig, &installed);
}

// ---- timing check ------------------------------------------------------------------------------

/// A device over a simulated unit whose reader shifts the driver timestamps by `JUMP` from the
/// `AFTER`th read on, as if samples had gone missing without the driver counting them.
struct Jumping {
    inner: Box<dyn Device>,
}

const JUMP: Duration = Duration::from_millis(400);
const AFTER: u64 = 20;

struct JumpingReader {
    inner: Box<dyn StreamReader>,
    reads: Arc<AtomicU64>,
}

impl StreamReader for JumpingReader {
    fn format(&self) -> SampleFormat {
        self.inner.format()
    }

    fn read(
        &mut self,
        buffer: SampleBuffer<'_>,
        timeout: Duration,
    ) -> Result<ReadInfo, StreamError> {
        let mut info = self.inner.read(buffer, timeout)?;
        if self.reads.fetch_add(1, Ordering::Relaxed) >= AFTER {
            info.received_at = info.received_at.map(|t| t + JUMP);
        }
        Ok(info)
    }
}

impl Device for Jumping {
    fn descriptor(&self) -> &DeviceDescriptor {
        self.inner.descriptor()
    }
    fn disconnect(&mut self) -> Result<(), SdrHalError> {
        self.inner.disconnect()
    }
    fn configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, SdrHalError> {
        self.inner.configure(settings)
    }
    fn set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError> {
        self.inner.set_frequency(frequency)
    }
    fn set_sample_rate(&mut self, rate: SamplesPerSecond) -> Result<SamplesPerSecond, SdrHalError> {
        self.inner.set_sample_rate(rate)
    }
    fn set_bandwidth(&mut self, bandwidth: Option<Hertz>) -> Result<Option<Hertz>, SdrHalError> {
        self.inner.set_bandwidth(bandwidth)
    }
    fn set_gain(&mut self, gain: &GainMode) -> Result<GainMode, SdrHalError> {
        self.inner.set_gain(gain)
    }
    fn set_agc(&mut self, agc: &AgcSetting) -> Result<AgcSetting, SdrHalError> {
        self.inner.set_agc(agc)
    }
    fn set_bias_tee(&mut self, enabled: bool) -> Result<bool, SdrHalError> {
        self.inner.set_bias_tee(enabled)
    }
    fn start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        Ok(Box::new(JumpingReader {
            inner: self.inner.start_stream()?,
            reads: Arc::new(AtomicU64::new(0)),
        }))
    }
    fn stop_stream(&mut self) -> Result<(), SdrHalError> {
        self.inner.stop_stream()
    }
    fn capabilities(&self) -> &Capabilities {
        self.inner.capabilities()
    }
    fn status(&self) -> DeviceStatus {
        self.inner.status()
    }
}

#[test]
fn a_gap_in_the_driver_timestamps_is_found_by_the_timing_check() {
    // Real-time pacing: the timing check compares the timestamps with the sample clock.
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new("acq-timing-unit", Profile::Minimal)
    })
    .unwrap();
    let target = installed.descriptor().clone();
    let descriptor = DeviceDescriptor {
        driver: DriverId::RtlSdr,
        manufacturer: "Maker".to_owned(),
        model: "Jumping clock".to_owned(),
        serial: Some("JC1".to_owned()),
        path: "rtlsdr:jc1".to_owned(),
        simulated: false,
    };
    let listed = descriptor.clone();
    let source = DriverSource::stub(DriverId::RtlSdr, true, false, move || {
        Ok(vec![listed.clone()])
    })
    .with_connect(move |_| {
        let device: Box<dyn Device> = Box::new(Jumping {
            inner: simulated::entry_point().connect(&target)?,
        });
        Ok(device)
    });
    let rig = rig_with(vec![source], 32);
    let id = DeviceId::parse("rtlsdr:sn:JC1").unwrap();
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &tuning(1_694_100_000)).unwrap();
    let mut rx = rig
        .manager
        .subscribe(&id, &spec("test", 64, OverflowPolicy::DropNewest))
        .unwrap();
    rig.manager.start_stream(&id).unwrap();
    // Keep reading until the check has found the jump: other discontinuities (a full pool) may
    // come first and say nothing about the timestamps.
    let deadline = Instant::now() + WAIT;
    while rig.manager.acquisition(&id).unwrap().stream.timing_gaps == 0 {
        let _ = next(&mut rx);
        assert!(Instant::now() < deadline, "no gap found");
    }
    let stream = rig.manager.acquisition(&id).unwrap().stream;
    // The injected jump is found; a machine under load can add late reads of its own, so the
    // counts are lower bounds. 400 ms at 250 kS/s, within one block of jitter.
    assert!(stream.timing_gaps >= 1);
    let expected = 100_000u64;
    assert!(
        stream.timing_lost_samples + 2 * BLOCK as u64 >= expected,
        "{}",
        stream.timing_lost_samples
    );
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}
