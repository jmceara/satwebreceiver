// SPDX-License-Identifier: GPL-3.0-or-later

//! Backpressure of the reception path (docs/modules/swr-device.md#backpressure): synthetic
//! overload of each consumer class against the simulated driver, the load signal it produces, the
//! degradation actions in priority order, recovery, and acquisition never slowed down. Timed by a
//! manual clock (the worker assesses at each snapshot). No hardware.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use swr_core::{
    DegradationController, DegradationLevel, DegradationThresholds, EventBus, IqBlock, LoadInput,
    LoadSignal, Receiver, SampleFormat, StandardState,
};
use swr_device::{
    AcquisitionSettings, AcquisitionStatus, CONSUMER_OVERLOADED_CODE, ConnectionManager,
    ConnectionSettings, ConsumerClass, DeviceId, DeviceManager, DiscoverySettings, DriverSource,
    ManualClock, SubscriberSpec, SubscriberStatus,
};
use swr_sdr_hal::contract::{
    AgcSetting, Decibels, DeviceSettings, GainLevel, GainMode, Hertz, SamplesPerSecond, StageGain,
};
use swr_sdr_hal::simulated::{self, InstalledUnit, Pacing, Profile, SimulatedUnit};

/// A guard against a hang, not an expectation: a loaded machine may be slow.
const WAIT: Duration = Duration::from_secs(60);
const RATE: u64 = 250_000;
const THRESHOLDS: DegradationThresholds = DegradationThresholds {
    elevated: 60,
    high: 75,
    critical: 90,
};

struct Rig {
    manager: ConnectionManager,
    clock: ManualClock,
    installed: InstalledUnit,
    id: DeviceId,
    /// Total time the manual clock was advanced by `tick`.
    advanced: std::cell::Cell<Duration>,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.manager.shutdown(WAIT);
        simulated::uninstall(self.installed.descriptor());
    }
}

fn streaming(name: &str) -> Rig {
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new(name, Profile::Minimal)
    })
    .unwrap();
    let id = DeviceId::parse(&format!("simulated:sn:SIM-{name}")).unwrap();
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    devices.scan_now();
    let clock = ManualClock::new();
    let manager = ConnectionManager::with_clock(
        devices,
        ConnectionSettings {
            poll_interval: Duration::from_millis(2),
            acquisition: AcquisitionSettings {
                block_samples: 4096,
                pool_blocks: 512,
                read_timeout: Duration::from_millis(20),
                overload_window: Duration::from_secs(3),
                ..AcquisitionSettings::default()
            },
            ..ConnectionSettings::default()
        },
        None,
        Arc::new(clock.clone()),
    );
    manager.connect(&id).unwrap();
    manager
        .configure(
            &id,
            &DeviceSettings {
                frequency: Hertz(1_694_100_000),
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
            },
        )
        .unwrap();
    Rig {
        advanced: std::cell::Cell::new(Duration::ZERO),
        manager,
        clock,
        installed,
        id,
    }
}

impl Rig {
    fn subscribe(&self, name: &str, class: ConsumerClass, capacity: usize) -> Receiver<IqBlock> {
        self.manager
            .subscribe(&self.id, &SubscriberSpec::new(name, class, capacity))
            .unwrap()
    }

    fn status(&self) -> AcquisitionStatus {
        self.manager.acquisition(&self.id).unwrap()
    }

    fn subscriber(&self, name: &str) -> SubscriberStatus {
        self.status()
            .subscribers
            .into_iter()
            .find(|s| s.name == name)
            .unwrap()
    }

    /// One snapshot interval of the manual clock, then a moment for the worker to assess.
    fn tick(&self) {
        let at = self.advanced.get() + Duration::from_secs(1);
        self.advanced.set(at);
        self.clock.advance(Duration::from_secs(1));
        // The worker has assessed once it publishes a snapshot taken at the new time.
        wait_until("the worker to assess", || {
            self.manager.status(&self.id).is_some_and(|s| s.at >= at)
        });
    }

    fn samples(&self) -> u64 {
        self.status().stream.samples
    }
}

fn wait_until(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Reads everything queued for `rx`: the sequence of each block and whether it is flagged as
/// following a gap.
fn drain(rx: &mut Receiver<IqBlock>) -> Vec<(u64, bool)> {
    let mut blocks = Vec::new();
    while let Ok(received) = rx.try_pop() {
        let metadata = received.item.metadata();
        blocks.push((metadata.sequence, metadata.discontinuity));
    }
    blocks
}

/// Whether every block that is not flagged as following a gap follows the previous one by `step`.
/// A loaded machine can starve the acquisition thread for long enough for the driver to lose
/// samples: the loss is flagged, so what must hold is that nothing is skipped without a flag.
fn steps_are(blocks: &[(u64, bool)], step: u64) -> bool {
    blocks.windows(2).all(|w| w[1].1 || w[1].0 == w[0].0 + step)
}

#[test]
fn a_stalled_pipeline_raises_the_load_signal_and_recovers_when_it_catches_up() {
    let rig = streaming("bp-processing");
    let input = LoadInput::new();
    let controller = DegradationController::new(THRESHOLDS);
    rig.manager.bind_load(input.clone(), controller.state());
    // Room for seconds of blocks: only a real stall of this thread can fill it while it keeps up.
    let mut pipeline = rig.subscribe("pipeline", ConsumerClass::Processing, 256);
    rig.manager.start_stream(&rig.id).unwrap();

    // Keeping up: the load stays low.
    for _ in 0..3 {
        thread::sleep(Duration::from_millis(100));
        drain(&mut pipeline);
        rig.tick();
    }
    assert!(
        input.get().is_some_and(|load| load < THRESHOLDS.elevated),
        "{:?}",
        input.get()
    );
    assert_eq!(rig.subscriber("pipeline").state, StandardState::Running);

    // Stalled: the queue fills and drops. Acquisition does not slow down.
    let before = (Instant::now(), rig.samples());
    wait_until("drops", || rig.subscriber("pipeline").queue.lost() > 0);
    rig.tick();
    assert_eq!(input.get(), Some(100));
    assert_eq!(rig.status().processing_load, Some(100));
    let pipeline_status = rig.subscriber("pipeline");
    assert!(matches!(
        &pipeline_status.state,
        StandardState::Warning(reason) if reason.code() == CONSUMER_OVERLOADED_CODE
    ));
    thread::sleep(Duration::from_millis(400));
    // Every sample is received or counted as lost, at the sample rate: the stalled consumer did
    // not slow the acquisition down (a starved machine shows up as flagged loss, not as a
    // slower stream).
    let accounted = rig.samples() - before.1 + rig.status().stream.total_lost();
    #[allow(clippy::cast_precision_loss)] // counts far below 2^52
    let rate = accounted as f64 / before.0.elapsed().as_secs_f64();
    #[allow(clippy::cast_precision_loss)]
    let nominal = RATE as f64;
    assert!(
        rate > 0.8 * nominal,
        "acquisition slowed to {rate} samples/s"
    );
    assert_eq!(
        rig.status().stream.exhausted_samples,
        0,
        "the stalled pipeline did not make the pool run dry"
    );

    // The pipeline catches up: once the drops leave the window the load falls back.
    let mut ticks = 0;
    while input.get().is_none_or(|load| load >= THRESHOLDS.elevated) {
        assert!(ticks < 10, "the load did not fall: {:?}", input.get());
        thread::sleep(Duration::from_millis(50));
        drain(&mut pipeline);
        rig.tick();
        ticks += 1;
    }
    assert!(ticks >= 3, "the drops stay in the window for its length");
    assert_eq!(rig.subscriber("pipeline").state, StandardState::Running);
}

#[test]
fn the_degradation_level_thins_out_the_taps_in_priority_order_never_reception_data() {
    let rig = streaming("bp-taps");
    let input = LoadInput::new();
    let mut controller = DegradationController::new(THRESHOLDS);
    rig.manager.bind_load(input.clone(), controller.state());
    let mut pipeline = rig.subscribe("pipeline", ConsumerClass::Processing, 256);
    let mut recorder = rig.subscribe("recorder", ConsumerClass::Recording, 256);
    let mut spectrum = rig.subscribe("spectrum", ConsumerClass::Spectrum, 256);
    let mut diagnostics = rig.subscribe("diagnostics", ConsumerClass::Diagnostics, 256);
    rig.manager.start_stream(&rig.id).unwrap();

    let strides = |rig: &Rig| -> Vec<(String, u32)> {
        rig.status()
            .subscribers
            .into_iter()
            .map(|s| (s.name, s.stride))
            .collect()
    };
    rig.tick();
    assert!(strides(&rig).iter().all(|(_, stride)| *stride == 1));

    // Each level applies the treatment of each class's priority.
    let expected = [
        (DegradationLevel::Elevated, [1, 1, 2, 1]),
        (DegradationLevel::High, [1, 1, 4, 2]),
        (DegradationLevel::Critical, [1, 1, 4, 4]),
    ];
    for (level, wanted) in expected {
        let load = match level {
            DegradationLevel::Elevated => THRESHOLDS.elevated,
            DegradationLevel::High => THRESHOLDS.high,
            _ => THRESHOLDS.critical,
        };
        assert_eq!(
            controller.update(LoadSignal {
                cpu_percent: Some(load),
                ..LoadSignal::default()
            }),
            level
        );
        rig.tick();
        let got: Vec<u32> = strides(&rig).into_iter().map(|(_, s)| s).collect();
        assert_eq!(got, wanted, "at {level:?}");
    }

    // At critical: every block reaches the pipeline and the recorder; the spectrum and the
    // diagnostics get one block in four, the others counted as skipped, not as lost.
    for rx in [
        &mut pipeline,
        &mut recorder,
        &mut spectrum,
        &mut diagnostics,
    ] {
        drain(rx);
    }
    thread::sleep(Duration::from_millis(600));
    let full = drain(&mut pipeline);
    let from_recorder = drain(&mut recorder);
    let thinned = drain(&mut spectrum);
    assert!(full.len() >= 20, "{}", full.len());
    assert!(steps_are(&full, 1));
    assert!(steps_are(&from_recorder, 1));
    assert!(steps_are(&thinned, 4), "{thinned:?}");
    let spectrum_status = rig.subscriber("spectrum");
    assert!(spectrum_status.skipped > 0);
    assert_eq!(spectrum_status.queue.lost(), 0);
    assert_eq!(rig.subscriber("pipeline").skipped, 0);
    assert_eq!(rig.subscriber("recorder").skipped, 0);

    // Recovery: the level falls (with the controller's hysteresis) and the taps get every block.
    controller.update(LoadSignal {
        cpu_percent: Some(THRESHOLDS.critical - 1),
        ..LoadSignal::default()
    });
    rig.tick();
    assert_eq!(
        rig.subscriber("spectrum").stride,
        4,
        "hysteresis holds the level"
    );
    controller.update(LoadSignal {
        cpu_percent: Some(0),
        ..LoadSignal::default()
    });
    rig.tick();
    assert!(strides(&rig).iter().all(|(_, stride)| *stride == 1));
    drain(&mut spectrum);
    thread::sleep(Duration::from_millis(300));
    let restored = drain(&mut spectrum);
    assert!(steps_are(&restored, 1), "{restored:?}");
    assert_eq!(rig.status().stream.exhausted_samples, 0);
    // Taps are not inputs of the load signal.
    assert!(input.get().is_some_and(|load| load < THRESHOLDS.elevated));
}

#[test]
fn an_overloaded_tap_loses_only_its_own_blocks_and_is_not_a_warning() {
    let rig = streaming("bp-tap-overload");
    let input = LoadInput::new();
    rig.manager.bind_load(
        input.clone(),
        DegradationController::new(THRESHOLDS).state(),
    );
    let mut pipeline = rig.subscribe("pipeline", ConsumerClass::Processing, 256);
    let _stalled = rig.subscribe("spectrum", ConsumerClass::Spectrum, 2);
    rig.manager.start_stream(&rig.id).unwrap();
    wait_until("the tap drops", || {
        rig.subscriber("spectrum").queue.lost() > 2
    });
    drain(&mut pipeline);
    rig.tick();
    let tap = rig.subscriber("spectrum");
    assert_eq!(tap.state, StandardState::Running);
    assert_eq!(tap.load_percent, Some(100));
    assert!(input.get().is_some_and(|load| load < THRESHOLDS.elevated));
    assert_eq!(rig.subscriber("pipeline").queue.lost(), 0);
}

#[test]
fn without_a_binding_the_load_is_in_the_status_only_and_no_tap_is_thinned() {
    let rig = streaming("bp-unbound");
    let _stalled = rig.subscribe("pipeline", ConsumerClass::Processing, 2);
    let _spectrum = rig.subscribe("spectrum", ConsumerClass::Spectrum, 2);
    rig.manager.start_stream(&rig.id).unwrap();
    wait_until("drops", || rig.subscriber("pipeline").queue.lost() > 0);
    rig.tick();
    assert_eq!(rig.status().processing_load, Some(100));
    assert_eq!(rig.subscriber("spectrum").stride, 1);
    // Binding later publishes the load at once.
    let input = LoadInput::new();
    rig.manager.bind_load(
        input.clone(),
        DegradationController::new(THRESHOLDS).state(),
    );
    assert_eq!(input.get(), Some(100));
}
