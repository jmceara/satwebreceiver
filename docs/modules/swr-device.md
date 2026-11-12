# swr-device

Device Manager (`crates/swr-device`), layer 2 ([modules.md](../architecture/modules.md)). Requirements:
[sdr-hal.md](../requirements/sdr-hal.md) (automatic detection, identification of manufacturer and
model, centralized device management).

## Purpose and state

The only crate that calls the Discovery of the SDR drivers ([swr-sdr-hal.md](swr-sdr-hal.md)). It keeps one
device list for every driver of the registry, identifies each device, detects plugged and removed devices
by itself on a dedicated thread and publishes each change on the event bus.

State `Not Implemented`: discovery works (task 037), but devices cannot be opened or acquired from yet
(connection management, task 038; acquisition, task 056). The list is not exposed by the Web API until
task 159; today its changes reach the log only.

## Layer and allowed dependencies

Layer 2. `swr-core`, `swr-sdr-hal` and `swr-config` only; enforced by the manifest and
`crates/app/tests/dependency_direction.rs`. Third-party: `tracing` (already pinned for the workspace),
used directly with `category = "SDR"` because `swr-logging` is not an allowed dependency. Feature
`test-support` exposes `DriverSource::stub` for tests; the binary never enables it.

## Exclusive resource

Discovery of every driver. No other crate enumerates devices.

## Contract

| Item | Meaning |
|---|---|
| `DeviceManager::new(sources, settings, bus)` / `with_registry(settings, bus)` | The manager over the given driver sources (normally `DriverSource::registry()`, every known driver). Cloning shares it |
| `list()` | The current `DeviceList`, an `Arc` snapshot. Never waits for a scan |
| `scan_now()` | One scan on the calling thread, after any scan in progress; returns a `ScanReport` (revision, added, removed, changed) |
| `request_rescan()` | Asks the discovery thread for a scan now; requests made while one is pending are merged. `false` when the thread is not running |
| `set_usage(id, Usage)` | `Closed`, `Open` or `Streaming`, set by connection management (task 038). See [no disturbance of reception](#no-disturbance-of-reception) |
| `events()` | The `EventBus<DeviceEvent>` the manager publishes on |
| `DiscoveryService::new(manager)` | The discovery thread, a `swr_core::Service` |
| `DiscoverySettings::from_config(&Sdr)` | Interval and simulated flag from the `sdr` section, scan time limit `DEFAULT_SCAN_TIMEOUT` (10 s) |

`DeviceList`: `revision` (incremented when a device or a driver state changes), `last_scan`, `devices`
(ordered by driver in registry order, then identifier) and `drivers` (every known driver, in registry
order). `DeviceEntry`: `id`, `descriptor` (manufacturer, model, serial or its absence, driver, connection
path, simulated flag, as reported by the driver), `stable_identifier`, `alternative_drivers`.

## Discovery

### Identity

| Case | Identifier | Stable |
|---|---|---|
| Serial present and reported by no other unit of the same driver | `<driver>:sn:<serial>` | yes: the device keeps it on any port |
| Serial missing, blank or repeated within the driver | `<driver>:path:<connection path>` | no: it changes when the unit moves to another port |

The serial is trimmed. Bytes outside `[A-Za-z0-9._-]` are percent-encoded, so an identifier is safe in a URL
path segment. When a second unit with the same serial is plugged, both take path identifiers: the first
is reported as removed and added again under its new identifier. The same path reported twice by a
driver is listed once.

### Duplicates across drivers

A driver declared `alternative` in the registry (`SoapySDR`) may report a unit that a native driver
reports too. Two entries are the same unit when both identifiers are stable, neither is simulated and the
serials are equal ignoring ASCII case. The list then holds the native entry only, with the alternative
driver in `alternative_drivers`. If the native driver stops reporting it, the alternative entry takes its
place (one removal, one addition).

### Driver states

| State | When |
|---|---|
| `Unsupported` | Driver not compiled into this binary; never enumerated |
| `Not Implemented` | Compiled without an entry point; never enumerated |
| `Stopped` | The simulated driver while `sdr.simulatedDevicesEnabled` is off; not enumerated |
| `Available` | Last enumeration succeeded (zero devices means absent) |
| `Warning` `sdr.permission_denied` | Devices are present but the operating system refuses access |
| `Warning` `device.discovery_timeout` | The enumeration did not finish within the scan time limit |
| `Error` (`sdr.<code>`) | The enumeration failed (`sdr.driver_unavailable`, `sdr.library_error`, a panic of the driver as `sdr.library_error`) |

A failed or abandoned enumeration keeps the driver's devices as last seen: only a successful enumeration
changes them, and a failing driver never touches the devices of the others. A state change is logged once
in the SDR category (`Warning` for a reason, `Information` otherwise), not at every scan.

### Scans

- Each driver is enumerated on its own worker thread (`swr-disc-<driver>`), started at its first scan. The
  scan waits for every requested driver until the time limit; a driver that has not answered is abandoned
  for this scan. A driver's next enumeration starts only once the previous one returned, so the
  enumerations of a driver never overlap, and the reply of an abandoned call is discarded.
- Scans never overlap (one scan lock). The list is replaced as a whole after the scan; readers take the
  current snapshot without waiting.
- Simulated units enter the list only when `sdr.simulatedDevicesEnabled` is on (default off), whatever
  driver reports them, and a unit of the simulated driver is always flagged simulated.
- At most `MAX_DEVICES_PER_DRIVER` (64) units are kept from one driver; the excess is logged.

### No disturbance of reception

- A device marked `Open` or `Streaming` keeps the entry the manager has, whether its driver still reports
  it or reports it differently; no event is published for it until it is `Closed` again.
- Each driver declares in the registry (`DriverInfo::discovery_while_streaming`) whether its Discovery may
  run while one of its units streams. While one streams, the scans of a driver that does not declare it,
  and of the alternative drivers that reach that unit, are postponed (`scan_postponed`), its devices kept as
  last seen. Only the simulated driver declares it today; each native driver task verifies its library
  and records the result (documented limitation: a device plugged into such a driver while one of its
  units streams appears only after the stream ends).
- Discovery opens no device: it calls the driver's enumeration only.

## Events

`DeviceEvent::Added(entry)`, `Removed(last entry)`, `Changed { previous, current }` (path, reported text or
alternative drivers changed); `id()`, `entry()`, `kind()` (`added`, `removed`, `changed`). The entries are
`Arc`s shared with the list. Exactly one event per change; a scan that changes nothing publishes nothing.
Each subscription has its own bounded queue on the `swr-core` event bus. Every event is logged in the SDR
category with the identity of the device.

## Threads

`swr-discovery`: scans at start, then every `sdr.scanIntervalSeconds` and on `request_rescan`; ends on
`stop` or at the first wake after the shutdown signal. `swr-disc-<driver>`: one enumeration worker per
enumerable driver. None is the acquisition thread or a runtime worker
([threading.md](../architecture/threading.md)). A worker blocked in a library call is not joined at
shutdown.

## Configuration

`sdr.scanIntervalSeconds` (1–60, default 3) and `sdr.simulatedDevicesEnabled` (default `false`), read at
startup ([configuration.md](../operations/configuration.md#options)). The composition root creates the
manager from the startup settings and starts `DiscoveryService` after the monitoring.

## Tests

`cargo test -p swr-device`. Unit tests: identifier encoding, serial uniqueness, alternative merge, simulated
filter and device limit, interval limits. `tests/discovery.rs` (stub drivers and the simulated driver, no
hardware): appear and disappear with one event each and no duplicates; repeated and missing serials;
identifier stability across ports; one unit reported by two drivers; a failing and a panicking driver;
permission denied versus absent; a slow driver abandoned at the time limit and never enumerated twice at
once; an open device kept from the manager's state; scan postponed while streaming; every registry driver
listed; simulated devices hidden by default; plug and unplug of a simulated unit detected by the discovery
thread; manual rescan; shutdown. Plug and unplug of each real device: driver tasks and task 045.
