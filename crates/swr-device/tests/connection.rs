// SPDX-License-Identifier: GPL-3.0-or-later

//! Connection management against the simulated driver, its fault injection and stub drivers,
//! timed by a manual clock (docs/modules/swr-device.md#tests). No hardware.

// Test helpers may unwrap and panic.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use swr_config::{ConfigManager, Settings};
use swr_core::{Cu8, EventBus, Service, ShutdownSignal, StandardState, Subscription};
use swr_device::{
    ABSENT_CODE, AMBIGUOUS_CODE, AcquisitionSettings, ConfigDeviceStore, ConnectionError,
    ConnectionEvent, ConnectionManager, ConnectionService, ConnectionSettings, DeviceId,
    DeviceManager, DeviceStore, DiscoverySettings, DriverSource, LeaseError, Lifecycle,
    ManualClock, NOT_RESPONDING_CODE, ReconnectPolicy,
};
use swr_sdr_hal::contract::{
    AgcSetting, Decibels, DeviceSettings, GainLevel, GainMode, Hertz, SampleBuffer,
    SamplesPerSecond, StageGain,
};
use swr_sdr_hal::simulated::{self, InstalledUnit, Pacing, Profile, SimulatedUnit};
use swr_sdr_hal::{DeviceDescriptor, DriverId, SdrHalError};

/// A guard against a hang, not an expectation: a loaded machine may be slow.
const WAIT: Duration = Duration::from_secs(60);

/// Manager, clock and a subscription to its events.
struct Rig {
    manager: ConnectionManager,
    clock: ManualClock,
    events: Subscription<ConnectionEvent>,
}

fn settings(max_connected: usize) -> ConnectionSettings {
    ConnectionSettings {
        max_connected,
        command_timeout: Duration::from_secs(5),
        open_timeout: Duration::from_secs(5),
        poll_interval: Duration::from_millis(2),
        acquisition: AcquisitionSettings {
            block_samples: 4096,
            read_timeout: Duration::from_millis(5),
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

fn rig_with(
    sources: Vec<DriverSource>,
    settings: ConnectionSettings,
    store: Option<Arc<dyn DeviceStore>>,
) -> Rig {
    let devices = DeviceManager::new(
        sources,
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    let clock = ManualClock::new();
    let manager =
        ConnectionManager::with_clock(devices.clone(), settings, store, Arc::new(clock.clone()));
    let events = manager.events().subscribe(4096);
    devices.scan_now();
    Rig {
        manager,
        clock,
        events,
    }
}

fn rig(max_connected: usize) -> Rig {
    rig_with(DriverSource::registry(), settings(max_connected), None)
}

/// A simulated unit on the bench (real-time pacing, minimal profile) and its identifier.
fn unit(name: &str) -> (InstalledUnit, DeviceId) {
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new(name, Profile::Minimal)
    })
    .unwrap();
    let id = DeviceId::parse(&format!("simulated:sn:SIM-{name}")).unwrap();
    (installed, id)
}

fn tuning(frequency: u64) -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(frequency),
        sample_rate: SamplesPerSecond(250_000),
        bandwidth: None,
        gain: GainMode::Stages(vec![StageGain {
            stage: "tuner".to_owned(),
            level: GainLevel::Decibels(Decibels(20.0)),
        }]),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: swr_core::SampleFormat::Cu8,
        device_settings: Vec::new(),
    }
}

impl Rig {
    /// Waits for an event matching `want`, returning it and the events before it.
    fn wait_for(
        &self,
        what: &str,
        want: impl Fn(&ConnectionEvent) -> bool,
    ) -> (ConnectionEvent, Vec<ConnectionEvent>) {
        let deadline = Instant::now() + WAIT;
        let mut before = Vec::new();
        while Instant::now() < deadline {
            match self.events.try_recv() {
                Some(delivery) => {
                    assert_eq!(delivery.dropped, 0, "events were dropped");
                    if want(&delivery.event) {
                        return (delivery.event, before);
                    }
                    before.push(delivery.event);
                }
                None => thread::sleep(Duration::from_millis(1)),
            }
        }
        panic!("timed out waiting for {what}; got {before:?}");
    }

    fn wait_state(&self, id: &DeviceId, lifecycle: Lifecycle) -> ConnectionEvent {
        self.wait_for(&format!("{id} {lifecycle}"), |e| {
            matches!(e, ConnectionEvent::StateChanged { id: i, current, .. }
                if i == id && current.lifecycle == lifecycle)
        })
        .0
    }

    fn wait_attempt(&self, id: &DeviceId) -> (u32, Option<String>, Option<Duration>) {
        match self
            .wait_for(
                "a reconnection attempt",
                |e| matches!(e, ConnectionEvent::ReconnectAttempt { id: i, .. } if i == id),
            )
            .0
        {
            ConnectionEvent::ReconnectAttempt {
                attempt,
                failure,
                next_in,
                ..
            } => (attempt, failure.map(|r| r.code().to_owned()), next_in),
            _ => unreachable!(),
        }
    }

    /// Events already published, without waiting.
    fn drain(&self) -> Vec<ConnectionEvent> {
        let mut events = Vec::new();
        while let Some(delivery) = self.events.try_recv() {
            events.push(delivery.event);
        }
        events
    }
}

fn lifecycle(rig: &Rig, id: &DeviceId) -> Lifecycle {
    rig.manager.state(id).unwrap().lifecycle
}

/// Whether another user could open the unit now (the manager does not hold it).
fn free(installed: &InstalledUnit) -> bool {
    match simulated::entry_point().connect(installed.descriptor()) {
        Ok(device) => {
            drop(device);
            true
        }
        Err(SdrHalError::DeviceBusy) => false,
        Err(other) => panic!("unexpected {other:?}"),
    }
}

fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

// ---- connect, disconnect, ownership ----------------------------------------------------------

#[test]
fn connect_and_disconnect_own_and_release_the_device() {
    let rig = rig(1);
    let (installed, id) = unit("conn-basic");
    rig.manager.devices().scan_now();
    assert_eq!(lifecycle(&rig, &id), Lifecycle::Detected);
    assert_eq!(
        rig.manager.state(&id).unwrap().standard(),
        StandardState::Available
    );

    rig.manager.connect(&id).unwrap();
    assert_eq!(lifecycle(&rig, &id), Lifecycle::Connected);
    assert_eq!(
        rig.manager.state(&id).unwrap().standard(),
        StandardState::Stopped
    );
    assert_eq!(rig.manager.connected(), std::slice::from_ref(&id));
    assert!(!free(&installed), "the manager owns the unit exclusively");

    rig.manager.disconnect(&id).unwrap();
    assert_eq!(lifecycle(&rig, &id), Lifecycle::Detected);
    assert!(free(&installed));
    let states: Vec<(Lifecycle, Lifecycle)> = rig
        .drain()
        .into_iter()
        .filter_map(|e| match e {
            ConnectionEvent::StateChanged {
                previous, current, ..
            } => Some((previous, current.lifecycle)),
            _ => None,
        })
        .collect();
    assert_eq!(
        states,
        [
            (Lifecycle::Detected, Lifecycle::Connecting),
            (Lifecycle::Connecting, Lifecycle::Connected),
            (Lifecycle::Connected, Lifecycle::Detected),
        ]
    );
    // Disconnecting again, or a device never connected, succeeds and does nothing.
    rig.manager.disconnect(&id).unwrap();
    simulated::uninstall(installed.descriptor());
}

/// Task 234: a reception that needs its receiver connects it when it is listed and free, and
/// leaves it alone in any other state.
#[test]
fn connect_if_detected_connects_only_a_listed_device_that_is_not_owned() {
    let rig = rig(2);
    let (installed, id) = unit("conn-if-detected");
    rig.manager.devices().scan_now();
    assert_eq!(rig.manager.connect_if_detected(&id), Ok(true));
    assert_eq!(lifecycle(&rig, &id), Lifecycle::Connected);
    // Already connected: nothing happens and nothing fails.
    assert_eq!(rig.manager.connect_if_detected(&id), Ok(false));
    // A device the manager does not know is not an error either.
    let unknown = DeviceId::parse("simulated:sn:SIM-conn-if-detected-absent").unwrap();
    assert_eq!(rig.manager.connect_if_detected(&unknown), Ok(false));
    rig.manager.disconnect(&id).unwrap();
    assert_eq!(rig.manager.connect_if_detected(&id), Ok(true));
    rig.manager.disconnect(&id).unwrap();
    simulated::uninstall(installed.descriptor());
}

#[test]
fn a_second_connect_and_a_second_lease_are_busy() {
    let rig = rig(1);
    let (installed, id) = unit("conn-second");
    let (other_installed, other) = unit("conn-second-b");
    rig.manager.devices().scan_now();
    rig.manager.connect(&id).unwrap();
    assert_eq!(
        rig.manager.connect(&id),
        Err(ConnectionError::AlreadyConnected)
    );
    assert_eq!(
        rig.manager.connect(&other),
        Err(ConnectionError::LimitReached { limit: 1 })
    );
    assert_eq!(lifecycle(&rig, &other), Lifecycle::Detected);

    rig.manager.configure(&id, &tuning(100_000_000)).unwrap();
    let lease = rig.manager.lease_stream(&id).unwrap();
    assert_eq!(lifecycle(&rig, &id), Lifecycle::Streaming);
    assert!(matches!(
        rig.manager.lease_stream(&id),
        Err(ConnectionError::StreamBusy)
    ));
    assert_eq!(
        rig.manager.start_stream(&id),
        Err(ConnectionError::StreamBusy)
    );
    // Dropping the lease stops the stream.
    rig.drain();
    drop(lease);
    rig.wait_state(&id, Lifecycle::Connected);

    let unknown = DeviceId::parse("simulated:sn:SIM-not-there").unwrap();
    assert_eq!(
        rig.manager.connect(&unknown),
        Err(ConnectionError::NotListed)
    );
    assert_eq!(
        rig.manager.configure(&unknown, &tuning(100_000_000)),
        Err(ConnectionError::NotConnected)
    );
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
    simulated::uninstall(other_installed.descriptor());
}

#[test]
fn concurrent_connects_give_one_owner() {
    let rig = rig(4);
    let (installed, id) = unit("conn-race");
    rig.manager.devices().scan_now();
    let results: Vec<Result<(), ConnectionError>> = thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|_| scope.spawn(|| rig.manager.connect(&id)))
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert!(
        results
            .iter()
            .all(|r| r.is_ok() || *r == Err(ConnectionError::AlreadyConnected))
    );
    assert!(!free(&installed));
    rig.manager.shutdown(WAIT);
    assert!(free(&installed));
    simulated::uninstall(installed.descriptor());
}

// ---- busy and permission denied ---------------------------------------------------------------

#[test]
fn busy_and_permission_denied_opens_fail_with_their_reason_and_are_not_retried() {
    let rig = rig(2);
    let (busy, busy_id) = unit("conn-busy");
    let (denied, denied_id) = unit("conn-denied");
    rig.manager.devices().scan_now();
    busy.faults().set_busy_on_open(true);
    denied.faults().set_permission_denied(true);

    assert_eq!(
        rig.manager.connect(&busy_id),
        Err(ConnectionError::Driver(SdrHalError::DeviceBusy))
    );
    assert_eq!(
        rig.manager.connect(&denied_id),
        Err(ConnectionError::Driver(SdrHalError::PermissionDenied))
    );
    for (id, code) in [
        (&busy_id, "sdr.device_busy"),
        (&denied_id, "sdr.permission_denied"),
    ] {
        let state = rig.manager.state(id).unwrap();
        assert_eq!(state.lifecycle, Lifecycle::Failed);
        assert!(matches!(state.standard(), StandardState::Error(r) if r.code() == code));
    }
    // No retry storm: time passes, nothing is attempted.
    rig.drain();
    rig.clock.advance(Duration::from_secs(120));
    thread::sleep(Duration::from_millis(50));
    assert_eq!(rig.drain(), Vec::new());
    assert_eq!(rig.manager.connected(), Vec::<DeviceId>::new());

    // The operator retries once the cause is gone.
    busy.faults().set_busy_on_open(false);
    rig.manager.connect(&busy_id).unwrap();
    assert_eq!(lifecycle(&rig, &busy_id), Lifecycle::Connected);
    // A failed device is forgotten on Disconnect.
    rig.manager.disconnect(&denied_id).unwrap();
    assert_eq!(lifecycle(&rig, &denied_id), Lifecycle::Detected);
    rig.manager.shutdown(WAIT);
    simulated::uninstall(busy.descriptor());
    simulated::uninstall(denied.descriptor());
}

#[test]
fn a_driver_call_that_does_not_return_is_an_error_and_holds_no_other_device_back() {
    let rig = rig_with(
        DriverSource::registry(),
        ConnectionSettings {
            // Wide margins: the quick unit must open inside the timeout and the slow one must
            // outlast it by far, whatever the load of the machine.
            open_timeout: Duration::from_secs(5),
            ..settings(2)
        },
        None,
    );
    let (slow, slow_id) = unit("conn-slow");
    let (quick, quick_id) = unit("conn-quick");
    rig.manager.devices().scan_now();
    slow.faults().set_open_delay(Duration::from_secs(20));
    assert_eq!(
        rig.manager.connect(&slow_id),
        Err(ConnectionError::NotResponding {
            operation: swr_sdr_hal::contract::Operation::Connect
        })
    );
    let state = rig.manager.state(&slow_id).unwrap();
    assert_eq!(state.lifecycle, Lifecycle::Failed);
    assert_eq!(state.reason.unwrap().code(), NOT_RESPONDING_CODE);
    // Another device works meanwhile.
    rig.manager.connect(&quick_id).unwrap();
    // The slow open is still pending: the quick unit was not held back by it.
    assert_eq!(lifecycle(&rig, &slow_id), Lifecycle::Failed);
    // The late open completes and the device is where its worker really is.
    rig.wait_state(&slow_id, Lifecycle::Connected);
    rig.manager.shutdown(WAIT);
    simulated::uninstall(slow.descriptor());
    simulated::uninstall(quick.descriptor());
}

// ---- commands -------------------------------------------------------------------------------

#[test]
fn commands_from_several_threads_are_applied_one_at_a_time_in_order() {
    let rig = rig(1);
    let (installed, id) = unit("conn-order");
    rig.manager.devices().scan_now();
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &tuning(100_000_000)).unwrap();
    rig.drain();
    thread::scope(|scope| {
        for t in 0..4_u64 {
            let manager = &rig.manager;
            let id = &id;
            scope.spawn(move || {
                for i in 0..10_u64 {
                    let wanted = Hertz(200_000_000 + t * 1_000_000 + i * 1_000);
                    assert_eq!(manager.set_frequency(id, wanted).unwrap(), wanted);
                }
            });
        }
    });
    let applied: Vec<u64> = rig
        .drain()
        .into_iter()
        .filter_map(|e| match e {
            ConnectionEvent::SettingsChanged { settings, .. } => Some(settings.frequency.0),
            _ => None,
        })
        .collect();
    assert_eq!(applied.len(), 40);
    // Each thread's commands were applied in the order it sent them.
    for t in 0..4_u64 {
        let own: Vec<u64> = applied
            .iter()
            .copied()
            .filter(|f| (f - 200_000_000) / 1_000_000 == t)
            .collect();
        let mut sorted = own.clone();
        sorted.sort_unstable();
        assert_eq!(own, sorted);
        assert_eq!(own.len(), 10);
    }
    let status = rig.manager.device_status(&id).unwrap();
    assert_eq!(
        status.applied.unwrap().frequency.0,
        *applied.last().unwrap()
    );
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

// ---- stream: drain and lease ----------------------------------------------------------------

#[test]
fn the_acquisition_stage_keeps_real_counters() {
    let rig = rig(1);
    let (installed, id) = unit("conn-acquisition");
    rig.manager.devices().scan_now();
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &tuning(100_000_000)).unwrap();
    rig.manager.start_stream(&id).unwrap();
    assert_eq!(
        rig.manager.state(&id).unwrap().standard(),
        StandardState::Running
    );
    wait_until("samples acquired", || {
        rig.manager.status(&id).unwrap().stream.samples >= 50_000
    });
    installed.faults().lose_samples(1234);
    wait_until("the loss counted", || {
        rig.manager.status(&id).unwrap().stream.samples_lost >= 1234
    });
    let stats = rig.manager.status(&id).unwrap().stream;
    assert!(stats.blocks > 0 && stats.discontinuities >= 1);
    assert_eq!(stats.interruptions, 0);

    // Snapshots at the configured rate carry the counters and a throughput.
    let snapshots = rig.manager.snapshots().subscribe(16);
    rig.clock.advance(Duration::from_secs(1));
    thread::sleep(Duration::from_millis(100));
    rig.clock.advance(Duration::from_secs(1));
    let deadline = Instant::now() + WAIT;
    let mut with_rate = None;
    while with_rate.is_none() && Instant::now() < deadline {
        match snapshots.try_recv() {
            Some(d) if d.event.stream.throughput.is_some() => with_rate = Some(d.event),
            Some(_) => {}
            None => thread::sleep(Duration::from_millis(2)),
        }
    }
    let snapshot = with_rate.unwrap();
    assert_eq!(snapshot.state.lifecycle, Lifecycle::Streaming);
    assert!(snapshot.device.is_some());
    assert!(snapshot.stream.throughput.unwrap() > 0.0);

    rig.manager.stop_stream(&id).unwrap();
    assert_eq!(lifecycle(&rig, &id), Lifecycle::Connected);
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

// ---- unexpected disconnection and reconnection ----------------------------------------------

#[test]
fn a_lost_streaming_device_is_reconnected_and_its_stream_resumes_on_the_same_lease() {
    let rig = rig(1);
    let (installed, id) = unit("conn-resume");
    rig.manager.devices().scan_now();
    rig.manager.connect(&id).unwrap();
    let applied = rig.manager.configure(&id, &tuning(137_100_000)).unwrap();
    let mut lease = rig.manager.lease_stream(&id).unwrap();
    let mut block = vec![Cu8::default(); 1024];
    let first = lease
        .read(SampleBuffer::from(&mut block[..]), Duration::from_secs(1))
        .unwrap();
    assert!(!first.discontinuity);
    rig.drain();

    installed.faults().disconnect();
    // The holder is told of the interruption; the device goes to Reconnecting with the reason.
    let interrupted = loop {
        match lease.read(
            SampleBuffer::from(&mut block[..]),
            Duration::from_millis(50),
        ) {
            Ok(_) => {}
            Err(error) => break error,
        }
    };
    assert!(matches!(interrupted, LeaseError::Interrupted(_)));
    let reconnecting = rig.wait_state(&id, Lifecycle::Reconnecting);
    let ConnectionEvent::StateChanged { current, .. } = reconnecting else {
        unreachable!()
    };
    assert_eq!(current.reason.unwrap().code(), "sdr.device_disconnected");
    assert!(matches!(
        rig.manager.state(&id).unwrap().standard(),
        StandardState::Warning(_)
    ));
    assert!(free(&installed), "a lost unit is released");
    assert_eq!(
        rig.manager.configure(&id, &tuning(1)),
        Err(ConnectionError::Reconnecting)
    );

    // No operator action: the first attempt is due after the initial interval.
    rig.clock.advance(Duration::from_secs(1));
    assert_eq!(rig.wait_attempt(&id), (1, None, None));
    let (_, before) = rig.wait_for("streaming again", |e| {
        matches!(e, ConnectionEvent::StateChanged { current, .. }
            if current.lifecycle == Lifecycle::Streaming)
    });
    assert!(before.is_empty(), "{before:?}");
    let (resettled, _) = rig.wait_for("settings re-applied", |e| {
        matches!(e, ConnectionEvent::SettingsChanged { .. })
    });
    let ConnectionEvent::SettingsChanged { settings, .. } = resettled else {
        unreachable!()
    };
    assert_eq!(*settings, applied);

    // The same lease continues, marked as a discontinuity.
    let resumed = loop {
        match lease.read(
            SampleBuffer::from(&mut block[..]),
            Duration::from_millis(50),
        ) {
            Ok(info) => break info,
            Err(LeaseError::Timeout | LeaseError::Interrupted(_)) => {}
            Err(other) => panic!("{other:?}"),
        }
    };
    assert!(resumed.discontinuity);
    assert_eq!(lease.resumptions(), 1);
    assert!(!free(&installed));

    // Stopping the stream ends the lease for good.
    rig.manager.stop_stream(&id).unwrap();
    let end = loop {
        match lease.read(
            SampleBuffer::from(&mut block[..]),
            Duration::from_millis(50),
        ) {
            Ok(_) | Err(LeaseError::Timeout) => {}
            Err(error) => break error,
        }
    };
    assert_eq!(end, LeaseError::Ended);
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

#[test]
fn failed_attempts_back_off_up_to_the_maximum_until_the_device_opens() {
    let rig = rig(1);
    let (installed, id) = unit("conn-backoff");
    rig.manager.devices().scan_now();
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &tuning(100_000_000)).unwrap();
    rig.manager.start_stream(&id).unwrap();
    installed.faults().disconnect();
    installed.faults().set_busy_on_open(true);
    rig.wait_state(&id, Lifecycle::Reconnecting);

    let mut waits = Vec::new();
    let mut wait = Duration::from_secs(1);
    for expected in 1..=4 {
        rig.clock.advance(wait);
        let (attempt, failure, next) = rig.wait_attempt(&id);
        assert_eq!(attempt, expected);
        assert_eq!(failure.as_deref(), Some("sdr.device_busy"));
        wait = next.unwrap();
        waits.push(wait.as_secs());
    }
    assert_eq!(waits, [2, 4, 4, 4]);
    assert_eq!(rig.manager.status(&id).unwrap().reconnect_attempts, 4);
    // Not due yet: nothing happens.
    rig.clock
        .advance(wait.saturating_sub(Duration::from_millis(1)));
    thread::sleep(Duration::from_millis(30));
    assert!(
        !rig.drain()
            .iter()
            .any(|e| matches!(e, ConnectionEvent::ReconnectAttempt { .. }))
    );

    installed.faults().set_busy_on_open(false);
    rig.clock.advance(Duration::from_millis(1));
    assert_eq!(rig.wait_attempt(&id), (5, None, None));
    rig.wait_state(&id, Lifecycle::Streaming);
    wait_until("the acquisition reads again", || {
        rig.manager.status(&id).unwrap().stream.interruptions >= 1
    });
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

#[test]
fn a_disconnect_cancels_the_reconnection() {
    let rig = rig(1);
    let (installed, id) = unit("conn-cancel");
    rig.manager.devices().scan_now();
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &tuning(100_000_000)).unwrap();
    rig.manager.start_stream(&id).unwrap();
    installed.faults().disconnect();
    rig.wait_state(&id, Lifecycle::Reconnecting);
    rig.manager.disconnect(&id).unwrap();
    assert_eq!(lifecycle(&rig, &id), Lifecycle::Detected);
    rig.drain();
    rig.clock.advance(Duration::from_secs(60));
    thread::sleep(Duration::from_millis(50));
    assert_eq!(rig.drain(), Vec::new());
    assert!(free(&installed));
    simulated::uninstall(installed.descriptor());
}

#[test]
fn an_open_device_missing_from_discovery_is_lost_and_reconnected_when_it_returns() {
    let rig = rig(1);
    let (installed, id) = unit("conn-absent");
    rig.manager.devices().scan_now();
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &tuning(100_000_000)).unwrap();
    // Unplugged without the driver noticing: only discovery sees it gone.
    simulated::uninstall(installed.descriptor());
    rig.manager.devices().scan_now();
    assert_eq!(lifecycle(&rig, &id), Lifecycle::Connected);
    rig.manager.devices().scan_now();
    let ConnectionEvent::StateChanged { current, .. } =
        rig.wait_state(&id, Lifecycle::Reconnecting)
    else {
        unreachable!()
    };
    assert_eq!(current.reason.unwrap().code(), ABSENT_CODE);
    rig.manager.devices().scan_now();
    rig.clock.advance(Duration::from_secs(1));
    let (_, failure, _) = rig.wait_attempt(&id);
    assert_eq!(failure.as_deref(), Some(ABSENT_CODE));

    // Plugged in again (same serial): reconnected and its settings re-applied.
    let (again, _) = unit("conn-absent");
    rig.manager.devices().scan_now();
    rig.clock.advance(Duration::from_secs(2));
    assert_eq!(rig.wait_attempt(&id).1, None);
    rig.wait_state(&id, Lifecycle::Connected);
    assert_eq!(
        rig.manager
            .device_status(&id)
            .unwrap()
            .applied
            .unwrap()
            .frequency,
        Hertz(100_000_000)
    );
    rig.manager.shutdown(WAIT);
    simulated::uninstall(again.descriptor());
}

#[test]
fn without_reconnection_a_lost_device_is_an_error_and_its_consumer_is_told_the_end() {
    let rig = rig_with(
        DriverSource::registry(),
        ConnectionSettings {
            reconnect: ReconnectPolicy {
                enabled: false,
                ..ReconnectPolicy::default()
            },
            ..settings(1)
        },
        None,
    );
    let (installed, id) = unit("conn-noreconnect");
    rig.manager.devices().scan_now();
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &tuning(100_000_000)).unwrap();
    let mut lease = rig.manager.lease_stream(&id).unwrap();
    installed.faults().disconnect();
    let mut block = vec![Cu8::default(); 512];
    let deadline = Instant::now() + WAIT;
    loop {
        assert!(Instant::now() < deadline);
        match lease.read(
            SampleBuffer::from(&mut block[..]),
            Duration::from_millis(20),
        ) {
            Err(LeaseError::Ended) => break,
            Ok(_) | Err(LeaseError::Timeout | LeaseError::Interrupted(_)) => {}
            Err(other) => panic!("{other:?}"),
        }
    }
    let ConnectionEvent::StateChanged { current, .. } = rig.wait_state(&id, Lifecycle::Lost) else {
        unreachable!()
    };
    assert!(
        matches!(current.standard(), StandardState::Error(r) if r.code() == "sdr.device_disconnected")
    );
    assert_eq!(rig.manager.connected(), Vec::<DeviceId>::new());
    assert!(free(&installed));
    // The operator connects it again.
    rig.manager.connect(&id).unwrap();
    rig.manager.shutdown(WAIT);
    simulated::uninstall(installed.descriptor());
}

/// A stub driver whose units have no serial; each path opens a simulated unit.
fn serial_less(
    units: &Arc<Mutex<Vec<DeviceDescriptor>>>,
    paths: Arc<Mutex<HashMap<String, DeviceDescriptor>>>,
) -> DriverSource {
    let listed = Arc::clone(units);
    DriverSource::stub(DriverId::RtlSdr, true, false, move || {
        Ok(listed.lock().unwrap().clone())
    })
    .with_connect(move |descriptor| {
        let target = paths
            .lock()
            .unwrap()
            .get(&descriptor.path)
            .cloned()
            .ok_or(SdrHalError::DeviceNotFound)?;
        simulated::entry_point().connect(&target)
    })
}

fn serial_less_unit(path: &str) -> DeviceDescriptor {
    DeviceDescriptor {
        driver: DriverId::RtlSdr,
        manufacturer: "Maker".to_owned(),
        model: "Receiver".to_owned(),
        serial: None,
        path: path.to_owned(),
        simulated: false,
    }
}

#[test]
fn an_unstable_identity_is_reconnected_only_when_the_match_is_unambiguous() {
    let (a, _) = unit("conn-amb-a");
    let (b, _) = unit("conn-amb-b");
    let units = Arc::new(Mutex::new(vec![serial_less_unit("usb-1")]));
    let paths = Arc::new(Mutex::new(HashMap::from([
        ("usb-1".to_owned(), a.descriptor().clone()),
        ("usb-2".to_owned(), b.descriptor().clone()),
    ])));
    let rig = rig_with(vec![serial_less(&units, paths)], settings(1), None);
    let id = DeviceId::parse("rtlsdr:path:usb-1").unwrap();
    assert!(
        !rig.manager
            .devices()
            .list()
            .device(&id)
            .unwrap()
            .stable_identifier
    );
    rig.manager.connect(&id).unwrap();
    rig.manager.configure(&id, &tuning(100_000_000)).unwrap();

    // Lost while not streaming: found by the status probe at the next snapshot.
    a.faults().disconnect();
    rig.clock.advance(Duration::from_secs(1));
    rig.wait_state(&id, Lifecycle::Reconnecting);

    // Two identical units without serial: the one at usb-1 may be either.
    units.lock().unwrap().push(serial_less_unit("usb-2"));
    rig.manager.devices().scan_now();
    rig.clock.advance(Duration::from_secs(1));
    let (_, failure, next) = rig.wait_attempt(&id);
    assert_eq!(failure.as_deref(), Some(AMBIGUOUS_CODE));
    assert!(free(&a), "an ambiguous match is not opened");

    // The other unit is gone: the match is certain again.
    units.lock().unwrap().truncate(1);
    rig.manager.devices().scan_now();
    rig.clock.advance(next.unwrap());
    assert_eq!(rig.wait_attempt(&id).1, None);
    rig.wait_state(&id, Lifecycle::Connected);
    assert!(!free(&a));
    rig.manager.shutdown(WAIT);
    simulated::uninstall(a.descriptor());
    simulated::uninstall(b.descriptor());
}

// ---- persistence, startup, shutdown ---------------------------------------------------------

#[test]
fn applied_settings_are_stored_and_a_stored_device_connects_at_startup() {
    let (installed, id) = unit("conn-stored");
    let config = Arc::new(ConfigManager::new(Settings::default(), EventBus::new()));
    let store: Arc<dyn DeviceStore> = Arc::new(ConfigDeviceStore::new(Arc::clone(&config)));
    {
        let rig = rig_with(
            DriverSource::registry(),
            settings(1),
            Some(Arc::clone(&store)),
        );
        rig.manager.connect(&id).unwrap();
        rig.manager.configure(&id, &tuning(162_400_000)).unwrap();
        rig.manager.set_bias_tee(&id, false).unwrap_err();
        let snapshot = config.snapshot();
        let entry = &snapshot.settings().sdr.devices[id.as_str()];
        assert_eq!(entry.settings.as_ref().unwrap().frequency_hz, 162_400_000);
        rig.manager.shutdown(WAIT);
    }

    // Ask for the device at startup, then start a new manager with the stored entry.
    let mut document = config.snapshot().settings().clone();
    document
        .sdr
        .devices
        .get_mut(id.as_str())
        .unwrap()
        .connect_at_startup = true;
    config
        .apply(config.snapshot().revision(), document)
        .unwrap();
    let rig = rig_with(DriverSource::registry(), settings(1), Some(store));
    assert_eq!(rig.manager.startup_devices(), std::slice::from_ref(&id));
    let mut service = ConnectionService::new(rig.manager.clone());
    service.start(ShutdownSignal::new()).unwrap();
    rig.wait_state(&id, Lifecycle::Connected);
    let (applied, _) = rig.wait_for("stored settings applied", |e| {
        matches!(e, ConnectionEvent::SettingsChanged { .. })
    });
    let ConnectionEvent::SettingsChanged { settings, .. } = applied else {
        unreachable!()
    };
    assert_eq!(settings.frequency, Hertz(162_400_000));
    assert!(!settings.bias_tee);
    service.stop();
    assert_eq!(lifecycle(&rig, &id), Lifecycle::Detected);
    assert!(free(&installed));
    simulated::uninstall(installed.descriptor());
}

#[test]
fn shutdown_stops_every_stream_and_releases_every_device() {
    let rig = rig(3);
    let units: Vec<(InstalledUnit, DeviceId)> =
        (0..3).map(|i| unit(&format!("conn-shut-{i}"))).collect();
    rig.manager.devices().scan_now();
    let mut leases = Vec::new();
    for (i, (_, id)) in units.iter().enumerate() {
        rig.manager.connect(id).unwrap();
        rig.manager.configure(id, &tuning(100_000_000)).unwrap();
        if i == 0 {
            leases.push(rig.manager.lease_stream(id).unwrap());
        } else {
            rig.manager.start_stream(id).unwrap();
        }
    }
    rig.manager.shutdown(WAIT);
    for (installed, id) in &units {
        assert_eq!(lifecycle(&rig, id), Lifecycle::Detected);
        assert!(free(installed));
    }
    assert!(leases[0].is_ended());
    assert_eq!(
        rig.manager.connect(&units[0].1),
        Err(ConnectionError::ShuttingDown)
    );
    for (installed, _) in &units {
        simulated::uninstall(installed.descriptor());
    }
}

// ---- life cycle property --------------------------------------------------------------------

/// A small deterministic generator (no dependency): xorshift64*.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Waits until no event arrived for a while, returning what arrived.
fn settle(rig: &Rig) -> Vec<ConnectionEvent> {
    let mut events = Vec::new();
    let mut quiet_since = Instant::now();
    while quiet_since.elapsed() < Duration::from_millis(15) {
        match rig.events.try_recv() {
            Some(delivery) => {
                assert_eq!(delivery.dropped, 0);
                events.push(delivery.event);
                quiet_since = Instant::now();
            }
            None => thread::sleep(Duration::from_millis(1)),
        }
    }
    events
}

#[test]
fn random_operations_never_leave_an_invalid_state_or_two_owners() {
    let rig = rig(2);
    let units: Vec<(InstalledUnit, DeviceId)> =
        (0..2).map(|i| unit(&format!("conn-prop-{i}"))).collect();
    rig.manager.devices().scan_now();
    let mut known: HashMap<DeviceId, Lifecycle> = units
        .iter()
        .map(|(_, id)| (id.clone(), Lifecycle::Detected))
        .collect();
    let mut busy = [false, false];
    for seed in 1..=8_u64 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        for _ in 0..25 {
            let pick = usize::try_from(rng.below(2)).unwrap();
            let (installed, id) = &units[pick];
            match rng.below(9) {
                0 | 1 => {
                    let _ = rig.manager.connect(id);
                }
                2 => {
                    let _ = rig.manager.disconnect(id);
                }
                3 => {
                    let _ = rig
                        .manager
                        .configure(id, &tuning(100_000_000 + rng.below(1000)));
                }
                4 => {
                    let _ = rig.manager.start_stream(id);
                }
                5 => {
                    let _ = rig.manager.stop_stream(id);
                }
                6 => installed.faults().disconnect(),
                7 => {
                    busy[pick] = !busy[pick];
                    installed.faults().set_busy_on_open(busy[pick]);
                }
                _ => rig
                    .clock
                    .advance(Duration::from_millis(250 * (1 + rng.below(8)))),
            }
            // Quiet, and every state the manager reports is the one its events led to (a change
            // may land just after a quiet period).
            for _ in 0..200 {
                for event in settle(&rig) {
                    if let ConnectionEvent::StateChanged {
                        id,
                        previous,
                        current,
                    } = event
                    {
                        let last = known.get_mut(&id).unwrap();
                        assert_eq!(*last, previous, "seed {seed}: sequence of {id}");
                        assert!(
                            previous.can_become(current.lifecycle),
                            "seed {seed}: {previous} -> {}",
                            current.lifecycle
                        );
                        if matches!(
                            current.lifecycle,
                            Lifecycle::Reconnecting | Lifecycle::Lost | Lifecycle::Failed
                        ) {
                            assert!(current.reason.is_some(), "seed {seed}: no reason");
                        }
                        *last = current.lifecycle;
                    }
                }
                if units.iter().all(|(_, id)| lifecycle(&rig, id) == known[id]) {
                    break;
                }
            }
            assert!(rig.manager.connected().len() <= 2);
            for (i, (installed, id)) in units.iter().enumerate() {
                let state = lifecycle(&rig, id);
                assert_eq!(state, known[id], "seed {seed}: state of {id}");
                match state {
                    Lifecycle::Connected | Lifecycle::Streaming => {
                        assert!(!free(installed), "seed {seed}: {id} has two owners");
                    }
                    Lifecycle::Detected | Lifecycle::Lost | Lifecycle::Failed if !busy[i] => {
                        assert!(free(installed), "seed {seed}: {id} not released");
                    }
                    _ => {}
                }
            }
        }
    }
    rig.manager.shutdown(WAIT);
    for (installed, id) in &units {
        installed.faults().clear();
        assert!(free(installed), "{id} released at shutdown");
        simulated::uninstall(installed.descriptor());
    }
}

#[test]
fn a_capability_revision_change_is_published_and_errors_pass_unchanged() {
    let rig = rig(1);
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::Unpaced,
        ..SimulatedUnit::new("conn-capabilities", Profile::Full)
    })
    .unwrap();
    let id = DeviceId::parse("simulated:sn:SIM-conn-capabilities").unwrap();
    rig.manager.devices().scan_now();
    rig.manager.connect(&id).unwrap();
    let full = DeviceSettings {
        sample_rate: SamplesPerSecond(2_000_000),
        gain: GainMode::Overall(Decibels(10.0)),
        format: swr_core::SampleFormat::Cf32,
        ..tuning(137_100_000)
    };
    rig.manager.configure(&id, &full).unwrap();
    let before = rig.manager.capabilities(&id).unwrap().revision;
    rig.drain();

    // A setting that leaves the capabilities as they are publishes no capability event.
    rig.manager.set_frequency(&id, Hertz(137_500_000)).unwrap();
    rig.manager
        .set_sample_rate(&id, SamplesPerSecond(1_000_000))
        .unwrap();
    let (event, earlier) = rig.wait_for("capabilities changed", |e| {
        matches!(e, ConnectionEvent::CapabilitiesChanged { .. })
    });
    assert!(
        !earlier
            .iter()
            .any(|e| matches!(e, ConnectionEvent::CapabilitiesChanged { .. }))
    );
    let ConnectionEvent::CapabilitiesChanged {
        id: event_id,
        capabilities,
    } = event
    else {
        unreachable!();
    };
    assert_eq!(event_id, id);
    assert!(capabilities.revision > before);
    assert_eq!(*capabilities, rig.manager.capabilities(&id).unwrap());
    assert_eq!(event_id.as_str(), id.as_str());

    // The error of the HAL reaches the caller unchanged: the accepted values included.
    match rig.manager.set_bandwidth(&id, Some(Hertz(1_500_000))) {
        Err(ConnectionError::Driver(SdrHalError::OutOfRange {
            setting, accepted, ..
        })) => {
            assert_eq!(setting, "bandwidth");
            assert_eq!(
                accepted,
                swr_sdr_hal::AcceptedValues::Hertz(capabilities.bandwidths.clone().unwrap())
            );
        }
        other => panic!("unexpected {other:?}"),
    }
    rig.manager.disconnect(&id).unwrap();
    simulated::uninstall(installed.descriptor());
}
