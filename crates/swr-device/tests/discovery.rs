// SPDX-License-Identifier: GPL-3.0-or-later

//! Discovery of the Device Manager against stub drivers and the simulated driver
//! (docs/modules/swr-device.md#tests). No hardware.

// Test helpers may unwrap and panic.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use swr_core::{EventBus, Service, ShutdownSignal, StandardState, Subscription};
use swr_device::{
    DISCOVERY_TIMEOUT_CODE, DeviceEvent, DeviceManager, DiscoveryService, DiscoverySettings,
    DriverSource, Usage,
};
use swr_sdr_hal::simulated::{self, Profile, SimulatedUnit};
use swr_sdr_hal::{DeviceDescriptor, DriverId, SdrHalError};

fn unit(driver: DriverId, serial: Option<&str>, path: &str) -> DeviceDescriptor {
    DeviceDescriptor {
        driver,
        manufacturer: "Maker".to_owned(),
        model: "Receiver".to_owned(),
        serial: serial.map(str::to_owned),
        path: path.to_owned(),
        simulated: false,
    }
}

/// A stub driver: the units it reports, an optional failure, a delay and a call counter.
#[derive(Clone, Default)]
struct Bench {
    units: Arc<Mutex<Vec<DeviceDescriptor>>>,
    failure: Arc<Mutex<Option<SdrHalError>>>,
    delay: Arc<Mutex<Duration>>,
    calls: Arc<AtomicUsize>,
}

impl Bench {
    fn with(units: Vec<DeviceDescriptor>) -> Self {
        let bench = Self::default();
        bench.set(units);
        bench
    }

    fn set(&self, units: Vec<DeviceDescriptor>) {
        *self.units.lock().unwrap() = units;
    }

    fn fail(&self, failure: Option<SdrHalError>) {
        *self.failure.lock().unwrap() = failure;
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    fn discover(&self) -> Result<Vec<DeviceDescriptor>, SdrHalError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let delay = *self.delay.lock().unwrap();
        if !delay.is_zero() {
            thread::sleep(delay);
        }
        if let Some(failure) = self.failure.lock().unwrap().clone() {
            return Err(failure);
        }
        Ok(self.units.lock().unwrap().clone())
    }

    fn source(&self, id: DriverId) -> DriverSource {
        self.source_with(id, true, false)
    }

    fn source_with(&self, id: DriverId, while_streaming: bool, alternative: bool) -> DriverSource {
        let bench = self.clone();
        DriverSource::stub(id, while_streaming, alternative, move || bench.discover())
    }
}

fn settings() -> DiscoverySettings {
    DiscoverySettings {
        scan_interval: Duration::from_secs(1),
        simulated_devices_enabled: false,
        scan_timeout: Duration::from_secs(5),
    }
}

fn manager(sources: Vec<DriverSource>) -> (DeviceManager, Subscription<DeviceEvent>) {
    manager_with(sources, settings())
}

fn manager_with(
    sources: Vec<DriverSource>,
    settings: DiscoverySettings,
) -> (DeviceManager, Subscription<DeviceEvent>) {
    let bus = EventBus::new();
    let events = bus.subscribe(64);
    (DeviceManager::new(sources, settings, bus), events)
}

/// Every queued event as (kind, identifier).
fn drain(events: &Subscription<DeviceEvent>) -> Vec<(&'static str, String)> {
    std::iter::from_fn(|| events.try_recv())
        .map(|d| (d.event.kind(), d.event.id().to_string()))
        .collect()
}

fn ids(manager: &DeviceManager) -> Vec<String> {
    manager
        .list()
        .devices
        .iter()
        .map(|d| d.id.to_string())
        .collect()
}

#[test]
fn a_device_appears_and_disappears_with_one_event_each_and_no_duplicates() {
    let bench = Bench::with(vec![unit(DriverId::RtlSdr, Some("A1"), "usb:1")]);
    let (manager, events) = manager(vec![bench.source(DriverId::RtlSdr)]);
    assert_eq!(manager.list().devices.len(), 0);

    let report = manager.scan_now();
    assert_eq!((report.added, report.removed, report.changed), (1, 0, 0));
    assert_eq!(drain(&events), [("added", "rtlsdr:sn:A1".to_owned())]);
    let list = manager.list();
    let entry = &list.devices[0];
    assert_eq!(entry.descriptor.manufacturer, "Maker");
    assert_eq!(entry.descriptor.model, "Receiver");
    assert_eq!(entry.descriptor.serial.as_deref(), Some("A1"));
    assert_eq!(entry.descriptor.driver, DriverId::RtlSdr);
    assert!(entry.stable_identifier);
    let revision = list.revision;

    // Nothing changed: no event, same revision, same entry.
    manager.scan_now();
    assert_eq!(drain(&events), []);
    assert_eq!(manager.list().revision, revision);
    assert!(Arc::ptr_eq(&manager.list().devices[0], entry));

    bench.set(Vec::new());
    manager.scan_now();
    assert_eq!(drain(&events), [("removed", "rtlsdr:sn:A1".to_owned())]);
    assert_eq!(manager.list().devices.len(), 0);
    assert!(manager.list().revision > revision);
}

#[test]
fn missing_and_repeated_serials_are_told_apart_by_path_and_flagged_unstable() {
    let bench = Bench::with(vec![
        unit(DriverId::RtlSdr, Some("00000001"), "usb:1-1"),
        unit(DriverId::RtlSdr, Some("00000001"), "usb:1-2"),
        unit(DriverId::RtlSdr, None, "usb:1-3"),
        unit(DriverId::RtlSdr, Some("UNIQUE"), "usb:1-4"),
    ]);
    let (manager, _events) = manager(vec![bench.source(DriverId::RtlSdr)]);
    manager.scan_now();
    let list = manager.list();
    let flags: Vec<_> = list
        .devices
        .iter()
        .map(|d| {
            (
                d.id.as_str(),
                d.stable_identifier,
                d.descriptor.serial.clone(),
            )
        })
        .collect();
    assert_eq!(
        flags,
        [
            ("rtlsdr:path:usb%3A1-1", false, Some("00000001".to_owned())),
            ("rtlsdr:path:usb%3A1-2", false, Some("00000001".to_owned())),
            ("rtlsdr:path:usb%3A1-3", false, None),
            ("rtlsdr:sn:UNIQUE", true, Some("UNIQUE".to_owned())),
        ]
    );
}

#[test]
fn a_stable_device_moved_to_another_port_keeps_its_identifier() {
    let bench = Bench::with(vec![unit(DriverId::Airspy, Some("SN"), "usb:1")]);
    let (manager, events) = manager(vec![bench.source(DriverId::Airspy)]);
    manager.scan_now();
    drain(&events);
    bench.set(vec![unit(DriverId::Airspy, Some("SN"), "usb:7")]);
    manager.scan_now();
    let changed: Vec<_> = std::iter::from_fn(|| events.try_recv()).collect();
    assert_eq!(changed.len(), 1);
    let DeviceEvent::Changed { previous, current } = &changed[0].event else {
        panic!("expected a change, got {:?}", changed[0].event);
    };
    assert_eq!(previous.id, current.id);
    assert_eq!(previous.descriptor.path, "usb:1");
    assert_eq!(current.descriptor.path, "usb:7");

    // Without a serial the identifier follows the port: removed and added.
    bench.set(vec![unit(DriverId::Airspy, None, "usb:7")]);
    manager.scan_now();
    drain(&events);
    bench.set(vec![unit(DriverId::Airspy, None, "usb:8")]);
    manager.scan_now();
    assert_eq!(
        drain(&events),
        [
            ("removed", "airspy:path:usb%3A7".to_owned()),
            ("added", "airspy:path:usb%3A8".to_owned())
        ]
    );
}

#[test]
fn a_device_reported_by_two_drivers_is_listed_once_by_the_native_driver() {
    let native = Bench::with(vec![unit(DriverId::RtlSdr, Some("77"), "usb:1")]);
    let soapy = Bench::with(vec![
        unit(DriverId::SoapySdr, Some("77"), "driver=rtlsdr,serial=77"),
        unit(DriverId::SoapySdr, Some("HACK"), "driver=other,serial=HACK"),
    ]);
    let (manager, events) = manager(vec![
        native.source(DriverId::RtlSdr),
        soapy.source_with(DriverId::SoapySdr, true, true),
    ]);
    manager.scan_now();
    let list = manager.list();
    assert_eq!(list.devices.len(), 2);
    let rtl = &list.devices[0];
    assert_eq!(rtl.id.as_str(), "rtlsdr:sn:77");
    assert_eq!(rtl.descriptor.driver, DriverId::RtlSdr);
    assert_eq!(rtl.alternative_drivers, [DriverId::SoapySdr]);
    assert_eq!(list.devices[1].id.as_str(), "soapysdr:sn:HACK");
    assert_eq!(drain(&events).len(), 2);
    assert_eq!(list.driver(DriverId::SoapySdr).unwrap().devices, 1);

    // The native driver fails to report it: the alternative entry takes over.
    native.set(Vec::new());
    manager.scan_now();
    assert_eq!(
        drain(&events),
        [
            ("removed", "rtlsdr:sn:77".to_owned()),
            ("added", "soapysdr:sn:77".to_owned())
        ]
    );
}

#[test]
fn a_failing_driver_keeps_its_last_devices_and_never_empties_the_others() {
    let good = Bench::with(vec![unit(DriverId::Airspy, Some("G"), "usb:1")]);
    let bad = Bench::with(vec![unit(DriverId::RtlSdr, Some("B"), "usb:2")]);
    let (manager, events) = manager(vec![
        bad.source(DriverId::RtlSdr),
        good.source(DriverId::Airspy),
    ]);
    manager.scan_now();
    assert_eq!(drain(&events).len(), 2);

    bad.fail(Some(SdrHalError::DriverUnavailable));
    manager.scan_now();
    assert_eq!(drain(&events), []);
    let list = manager.list();
    assert_eq!(list.devices.len(), 2);
    let state = &list.driver(DriverId::RtlSdr).unwrap().state;
    assert_eq!(state.name(), "Error");
    assert_eq!(state.reason().unwrap().code(), "sdr.driver_unavailable");
    assert_eq!(
        list.driver(DriverId::Airspy).unwrap().state,
        StandardState::Available
    );

    // A failure from the first scan lists nothing for that driver, and the others normally.
    let fresh = Bench::default();
    fresh.fail(Some(SdrHalError::DriverUnavailable));
    let (manager, _events) = manager_with(
        vec![
            fresh.source(DriverId::RtlSdr),
            good.source(DriverId::Airspy),
        ],
        settings(),
    );
    manager.scan_now();
    assert_eq!(ids(&manager), ["airspy:sn:G"]);

    bad.fail(None);
}

#[test]
fn a_panicking_driver_is_reported_as_an_error() {
    let source = DriverSource::stub(DriverId::RtlSdr, true, false, || {
        panic!("library crashed");
    });
    let good = Bench::with(vec![unit(DriverId::Airspy, Some("G"), "usb:1")]);
    let (manager, _events) = manager(vec![source, good.source(DriverId::Airspy)]);
    manager.scan_now();
    let list = manager.list();
    assert_eq!(list.devices.len(), 1);
    let state = &list.driver(DriverId::RtlSdr).unwrap().state;
    assert_eq!(state.reason().unwrap().code(), "sdr.library_error");
}

#[test]
fn present_without_permission_is_distinct_from_absent() {
    let denied = Bench::default();
    denied.fail(Some(SdrHalError::PermissionDenied));
    let absent = Bench::default();
    let (manager, _events) = manager(vec![
        denied.source(DriverId::RtlSdr),
        absent.source(DriverId::Airspy),
    ]);
    manager.scan_now();
    let list = manager.list();
    let denied = list.driver(DriverId::RtlSdr).unwrap();
    assert_eq!(denied.state.name(), "Warning");
    assert_eq!(
        denied.state.reason().unwrap().code(),
        "sdr.permission_denied"
    );
    let absent = list.driver(DriverId::Airspy).unwrap();
    assert_eq!(absent.state, StandardState::Available);
    assert_eq!(absent.devices, 0);
}

#[test]
fn a_slow_driver_is_abandoned_at_the_time_limit_and_never_enumerated_twice_at_once() {
    let slow = Bench::with(vec![unit(DriverId::RtlSdr, Some("S"), "usb:1")]);
    // The delay outlasts the limit by far, so that only a scan that really gave up in time can
    // return before it ends, however loaded the machine is. The limit itself is wide enough for
    // the fast driver's worker thread to be scheduled and answer on a saturated machine: a limit
    // of a few hundred milliseconds made that thread late, and the fast unit was abandoned too.
    *slow.delay.lock().unwrap() = Duration::from_secs(12);
    let fast = Bench::with(vec![unit(DriverId::Airspy, Some("F"), "usb:2")]);
    let (manager, _events) = manager_with(
        vec![slow.source(DriverId::RtlSdr), fast.source(DriverId::Airspy)],
        DiscoverySettings {
            scan_timeout: Duration::from_secs(3),
            ..settings()
        },
    );
    let started = Instant::now();
    manager.scan_now();
    assert!(started.elapsed() < Duration::from_secs(10));
    let list = manager.list();
    assert_eq!(ids(&manager), ["airspy:sn:F"]);
    let state = &list.driver(DriverId::RtlSdr).unwrap().state;
    assert_eq!(state.reason().unwrap().code(), DISCOVERY_TIMEOUT_CODE);

    // The abandoned call is still running: the next scan does not start another one.
    manager.scan_now();
    assert_eq!(slow.calls(), 1);
    assert_eq!(fast.calls(), 2);

    // Once it returned, the driver is enumerated again.
    *slow.delay.lock().unwrap() = Duration::ZERO;
    let deadline = Instant::now() + Duration::from_secs(60);
    while slow.calls() < 2 {
        assert!(
            Instant::now() < deadline,
            "the abandoned call never returned"
        );
        thread::sleep(Duration::from_millis(50));
        manager.scan_now();
    }
    // The scan that started the second call has returned with its result.
    assert_eq!(slow.calls(), 2);
    assert_eq!(ids(&manager), ["rtlsdr:sn:S", "airspy:sn:F"]);
    assert_eq!(
        manager.list().driver(DriverId::RtlSdr).unwrap().state,
        StandardState::Available
    );
}

#[test]
fn an_open_device_is_kept_from_the_managers_own_state() {
    let bench = Bench::with(vec![unit(DriverId::RtlSdr, Some("O"), "usb:1")]);
    let (manager, events) = manager(vec![bench.source(DriverId::RtlSdr)]);
    manager.scan_now();
    drain(&events);
    let id = manager.list().devices[0].id.clone();
    let entry = Arc::clone(&manager.list().devices[0]);

    manager.set_usage(&id, Usage::Open);
    // An open unit may be missing from its library's list or reported differently.
    bench.set(Vec::new());
    manager.scan_now();
    bench.set(vec![unit(DriverId::RtlSdr, Some("O"), "usb:9")]);
    manager.scan_now();
    assert_eq!(drain(&events), []);
    assert!(Arc::ptr_eq(&manager.list().devices[0], &entry));

    manager.set_usage(&id, Usage::Closed);
    manager.scan_now();
    assert_eq!(drain(&events), [("changed", id.to_string())]);
}

#[test]
fn a_driver_unsafe_while_streaming_is_postponed_and_a_safe_one_is_not() {
    let unsafe_bench = Bench::with(vec![unit(DriverId::RtlSdr, Some("R"), "usb:1")]);
    let safe_bench = Bench::with(vec![unit(DriverId::Airspy, Some("A"), "usb:2")]);
    let (manager, events) = manager(vec![
        unsafe_bench.source_with(DriverId::RtlSdr, false, false),
        safe_bench.source_with(DriverId::Airspy, true, false),
    ]);
    manager.scan_now();
    drain(&events);
    let rtl = manager.list().devices[0].id.clone();

    manager.set_usage(&rtl, Usage::Streaming);
    unsafe_bench.set(vec![
        unit(DriverId::RtlSdr, Some("R"), "usb:1"),
        unit(DriverId::RtlSdr, Some("NEW"), "usb:3"),
    ]);
    manager.scan_now();
    manager.scan_now();
    assert_eq!(unsafe_bench.calls(), 1);
    assert_eq!(safe_bench.calls(), 3);
    assert_eq!(drain(&events), []);
    let list = manager.list();
    assert!(list.driver(DriverId::RtlSdr).unwrap().scan_postponed);
    assert!(!list.driver(DriverId::Airspy).unwrap().scan_postponed);
    assert_eq!(list.devices.len(), 2);

    // Merely open does not postpone; the postponed scan happens when streaming ends.
    manager.set_usage(&rtl, Usage::Open);
    manager.scan_now();
    assert_eq!(unsafe_bench.calls(), 2);
    assert_eq!(drain(&events), [("added", "rtlsdr:sn:NEW".to_owned())]);
    assert!(
        !manager
            .list()
            .driver(DriverId::RtlSdr)
            .unwrap()
            .scan_postponed
    );
}

#[test]
fn the_list_reports_every_driver_of_the_registry() {
    let (manager, _events) = manager_with(DriverSource::registry(), settings());
    manager.scan_now();
    let list = manager.list();
    let drivers: Vec<_> = list.drivers.iter().map(|d| d.id).collect();
    assert_eq!(drivers, DriverId::ALL);
    for status in &list.drivers {
        let entry = swr_sdr_hal::find(status.id.as_str()).unwrap();
        if !entry.is_compiled() {
            assert_eq!(status.state, StandardState::Unsupported);
        }
    }
}

#[test]
fn simulated_devices_are_hidden_by_default_and_flagged_when_enabled() {
    let (manager, _events) = manager_with(DriverSource::registry(), settings());
    manager.scan_now();
    let list = manager.list();
    assert!(list.devices.iter().all(|d| !d.descriptor.simulated));
    assert_eq!(
        list.driver(DriverId::Simulated).unwrap().state,
        StandardState::Stopped
    );

    // A native driver reporting a simulated unit is filtered too.
    let mut fake = unit(DriverId::RtlSdr, Some("X"), "usb:1");
    fake.simulated = true;
    let bench = Bench::with(vec![fake]);
    let (manager, _events) = manager_with(vec![bench.source(DriverId::RtlSdr)], settings());
    manager.scan_now();
    assert_eq!(manager.list().devices.len(), 0);

    let (manager, _events) = manager_with(
        DriverSource::registry(),
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..settings()
        },
    );
    manager.scan_now();
    let list = manager.list();
    let demo = list
        .devices
        .iter()
        .find(|d| {
            d.descriptor.path == format!("{}{}", simulated::PATH_PREFIX, simulated::DEMO_UNIT)
        })
        .unwrap();
    assert!(demo.descriptor.simulated);
    assert_eq!(demo.descriptor.manufacturer, simulated::MANUFACTURER);
    assert_eq!(
        list.driver(DriverId::Simulated).unwrap().state,
        StandardState::Available
    );
}

/// Waits until `predicate` holds for the events of `id`, collecting them.
fn wait_for(
    events: &Subscription<DeviceEvent>,
    seen: &mut Vec<&'static str>,
    id: &str,
    predicate: impl Fn(&[&'static str]) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !predicate(seen) {
        assert!(Instant::now() < deadline, "events of {id}: {seen:?}");
        match events.try_recv() {
            Some(delivery) if delivery.event.id().as_str() == id => {
                seen.push(delivery.event.kind());
            }
            Some(_) => {}
            None => thread::sleep(Duration::from_millis(20)),
        }
    }
}

#[test]
fn plugging_and_removing_a_simulated_device_is_detected_by_the_discovery_thread() {
    let bus = EventBus::new();
    let events = bus.subscribe(256);
    let manager = DeviceManager::with_registry(
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..settings()
        },
        bus,
    );
    let mut service = DiscoveryService::new(manager.clone());
    service.start(ShutdownSignal::new()).unwrap();

    let installed =
        simulated::install(SimulatedUnit::new("hotplug-037", Profile::Minimal)).unwrap();
    let id = "simulated:sn:SIM-hotplug-037";
    let mut seen = Vec::new();
    wait_for(&events, &mut seen, id, |s| s.contains(&"added"));
    let list = manager.list();
    let entry = list.devices.iter().find(|d| d.id.as_str() == id).unwrap();
    assert!(entry.descriptor.simulated);
    assert!(entry.stable_identifier);

    assert!(simulated::uninstall(installed.descriptor()));
    wait_for(&events, &mut seen, id, |s| s.contains(&"removed"));
    // Let one more interval pass: no further event for the device.
    thread::sleep(Duration::from_millis(1500));
    while let Some(delivery) = events.try_recv() {
        if delivery.event.id().as_str() == id {
            seen.push(delivery.event.kind());
        }
    }
    assert_eq!(seen, ["added", "removed"]);

    service.stop();
    assert!(!manager.request_rescan());
}

#[test]
fn a_manual_rescan_is_served_before_the_interval() {
    let bench = Bench::default();
    let bus = EventBus::new();
    let events = bus.subscribe(16);
    let manager = DeviceManager::new(
        vec![bench.source(DriverId::RtlSdr)],
        DiscoverySettings {
            scan_interval: Duration::from_secs(60),
            ..settings()
        },
        bus,
    );
    assert!(!manager.request_rescan());
    let mut service = DiscoveryService::new(manager.clone());
    service.start(ShutdownSignal::new()).unwrap();
    // The first scan runs at start.
    let deadline = Instant::now() + Duration::from_secs(5);
    while bench.calls() == 0 {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }

    bench.set(vec![unit(DriverId::RtlSdr, Some("M"), "usb:1")]);
    assert!(manager.request_rescan());
    let mut seen = Vec::new();
    wait_for(&events, &mut seen, "rtlsdr:sn:M", |s| s.contains(&"added"));

    let started = Instant::now();
    service.stop();
    // The scan interval is 60 s: a stop that waited for it would take that long.
    assert!(started.elapsed() < Duration::from_secs(30));
}

#[test]
fn the_shutdown_signal_stops_the_discovery_thread() {
    let bench = Bench::default();
    let manager = DeviceManager::new(
        vec![bench.source(DriverId::RtlSdr)],
        settings(),
        EventBus::new(),
    );
    let shutdown = ShutdownSignal::new();
    let mut service = DiscoveryService::new(manager);
    service.start(shutdown.clone()).unwrap();
    shutdown.trigger();
    service.stop();
    let calls = bench.calls();
    thread::sleep(Duration::from_millis(1200));
    assert_eq!(bench.calls(), calls);
}
