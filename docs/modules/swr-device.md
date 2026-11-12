# swr-device

Device Manager (`crates/swr-device`), layer 2 ([modules.md](../architecture/modules.md)). Requirements:
[sdr-hal.md](../requirements/sdr-hal.md) (automatic detection, identification of manufacturer and
model, centralized device management).

## Purpose and state

The only crate that calls the Discovery and the Connect of the SDR drivers ([swr-sdr-hal.md](swr-sdr-hal.md)).
It keeps one device list for every driver of the registry, identifies each device, detects plugged and
removed devices by itself on a dedicated thread and publishes each change on the event bus (task 037). It
owns every open device exclusively: one worker thread per device serializes its commands, one stream
lease per device hands the stream to a single consumer, a busy device is reported with its reason, and a
device lost unexpectedly is reconnected automatically (task 038).

State `Not Implemented`: devices are discovered, connected, configured and streamed, but the samples go to
a built-in drain consumer that only counts them; the rest of the system receives no samples until the
acquisition stage (task 056). The list and the connection state are not exposed by the Web API until
task 159; today their changes reach the log only.

## Layer and allowed dependencies

Layer 2. `swr-core`, `swr-sdr-hal` and `swr-config` only; enforced by the manifest and
`crates/app/tests/dependency_direction.rs`. Third-party: `tracing` (already pinned for the workspace),
used directly with `category = "SDR"` because `swr-logging` is not an allowed dependency. Feature
`test-support` exposes `DriverSource::stub` and `DriverSource::with_connect` for tests; the binary never
enables it.

## Exclusive resource

Discovery and Connect of every driver, and every open device. No other crate enumerates or opens devices:
`crates/app/tests/device_ownership.rs` fails when a source file outside `swr-sdr-hal` and `swr-device`
takes a driver entry point or calls Connect ([data-flow.md](../architecture/data-flow.md), rule 9).

## Contract

| Item | Meaning |
|---|---|
| `DeviceManager::new(sources, settings, bus)` / `with_registry(settings, bus)` | The manager over the given driver sources (normally `DriverSource::registry()`, every known driver). Cloning shares it |
| `list()` | The current `DeviceList`, an `Arc` snapshot. Never waits for a scan |
| `scan_now()` | One scan on the calling thread, after any scan in progress; returns a `ScanReport` (revision, added, removed, changed) |
| `request_rescan()` | Asks the discovery thread for a scan now; requests made while one is pending are merged. `false` when the thread is not running |
| `set_usage(id, Usage)` / `usage(id)` | `Closed`, `Open` or `Streaming`, set by connection management. See [no disturbance of reception](#no-disturbance-of-reception) |
| `missing_scans(id)` | For an open device: successful enumerations of its driver in a row that did not report it |
| `events()` | The `EventBus<DeviceEvent>` the manager publishes on |
| `DiscoveryService::new(manager)` | The discovery thread, a `swr_core::Service` |
| `DiscoverySettings::from_config(&Sdr)` | Interval and simulated flag from the `sdr` section, scan time limit `DEFAULT_SCAN_TIMEOUT` (10 s) |

Connection management ([below](#connection-management)):

| Item | Meaning |
|---|---|
| `ConnectionManager::new(devices, settings, store)` / `with_clock(…, clock)` | Connection management over a `DeviceManager`, with an optional `DeviceStore` and a `Clock` (`SystemClock`, or `ManualClock` in tests). Cloning shares it |
| `connect(id)` / `disconnect(id)` | Connect and Disconnect by device identifier |
| `configure(id, &DeviceSettings)`, `set_frequency`, `set_sample_rate`, `set_bandwidth`, `set_gain`, `set_agc`, `set_bias_tee` | The contract's settings, each returning the value applied. `set_bias_tee` and a `configure` that carries the Bias-T are under the [Bias-T policy](#bias-t-policy) |
| `bias_tee(id)` | The `BiasTeeStatus` of a device: capability and limits, state with its provenance, the operator's stored choice. Never waits for the device |
| `start_stream(id)` / `lease_stream(id)` / `stop_stream(id)` | StartStream with the built-in drain consumer, or handing the `StreamLease` to the caller; StopStream |
| `capabilities(id)` / `device_status(id)` | GetCapabilities and GetDeviceStatus, through the worker. The capabilities are those of the connected unit at their current revision, forwarded as the driver reports them |
| `state(id)` / `status(id)` / `connected()` | Life-cycle state with reason; the last `StatusSnapshot` with current state and counters; the owned devices. Never wait for a device |
| `events()` / `snapshots()` | `EventBus<ConnectionEvent>` and `EventBus<Arc<StatusSnapshot>>` |
| `startup_devices()` / `shutdown(timeout)` | Devices stored with `connectAtStartup`; release of every device |
| `ConnectionService::new(manager)` | A `swr_core::Service`: connects at startup, releases at shutdown |
| `ConnectionSettings::from_config(&Sdr)` | `sdr.maxConnectedDevices`; queue 16, command timeout 5 s, open timeout 10 s, snapshots every 1 s, drain blocks of 65 536 samples, reconnection 1 s to 30 s |
| `ConfigDeviceStore::new(Arc<ConfigManager>)` | The `DeviceStore` over the `sdr.devices` entries |

Errors are `ConnectionError` (`ERROR_CODES`, `device.*`): `NotListed`, `AlreadyConnected`,
`LimitReached`, `NotConnected`, `StreamBusy`, `QueueFull`, `NotResponding`, `Reconnecting`, `ShuttingDown`,
`BiasTee(BiasTeeRefusal)` (`device.bias_tee_unsupported`, `device.bias_tee_unknown`,
`device.bias_tee_not_connected`) and `Driver(SdrHalError)` (the driver's own code: `sdr.device_busy`, `sdr.permission_denied`, …), each with
an `ErrorClass` and a conversion into `swr_core::Error`.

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

## Connection management

`src/manager.rs` (task 038). Requirements: Connect, Disconnect, busy devices, automatic reconnection,
unexpected disconnection, centralized management without concurrent access
([sdr-hal.md](../requirements/sdr-hal.md)).

### Ownership and commands

- `connect(id)` refuses a device that is not listed, one already owned (`AlreadyConnected`) and one beyond
  `sdr.maxConnectedDevices` (`LimitReached`); an owned device is one with a worker (connecting, connected,
  streaming or reconnecting). The check and the reservation are made under one lock, so two concurrent
  users never hold the same device.
- Each owned device has one worker thread (`swr-dev-<n>`) that opens it and makes every control call of
  the contract, in the order the commands arrive on its bounded queue (`DEFAULT_COMMAND_QUEUE`, 16). A
  full queue is `QueueFull`. Callers, on any thread (the API through the blocking pool), wait for the reply
  with `command_timeout` (`open_timeout` for Connect).
- A driver call that does not return in time makes the caller's wait end with `NotResponding` and the
  device `Failed` with reason `device.not_responding`; when the call returns, the device goes back to where
  its worker really is. A late device never holds back another device or the caller.
- Stored settings of the device (`sdr.devices.<id>.settings`) are applied when it opens, Bias-T off, and
  then the operator's Bias-T choice (`sdr.devices.<id>.biasTee`, off unless the operator set it). A refused
  value is logged and the device opens with its defaults.
- The Bias-T has one policy, owned by this crate ([below](#bias-t-policy)): nothing switches it on except an
  operator command or the choice an operator command stored.

### Life cycle

| Life cycle | Standard state | Meaning |
|---|---|---|
| `Detected` | `Available` | Listed, not owned: never connected, disconnected by the operator, or a reconnection cancelled |
| `Connecting` | `Initializing` | Being opened by its worker |
| `Connected` | `Stopped` | Open; its stream is not running |
| `Streaming` | `Running` | Open, the stream lease is held |
| `Reconnecting` | `Warning` (reason) | Lost; waiting for the same device to come back |
| `Lost` | `Error` (reason) | Lost with automatic reconnection off; the operator connects it again |
| `Failed` | `Error` (reason) | The open failed, or a driver call did not return in time |

`DeviceState { lifecycle, reason }`; `standard()` gives the standard state, and `Warning` and `Error` always
carry a reason (the driver's code such as `sdr.device_busy`, `sdr.permission_denied`,
`sdr.device_disconnected`, or `device.absent`, `device.not_responding`, `device.stream_failed`).
`Lifecycle::can_become` lists the transitions; a test checks every published change against it.

### Busy devices

A device open in another program (`sdr.device_busy`) or without permission (`sdr.permission_denied`) fails
to connect with that error; the device becomes `Failed` with the reason and no worker remains. Nothing
retries it: the operator connects again once the cause is gone. Disconnect forgets a failed device
(`Detected`). Other devices are not affected.

### Unexpected disconnection

Detected from the driver: the stream reader ends (`Disconnected`, `Fault`, or `Stopped` that nobody
asked for), a control call returns `sdr.device_disconnected`, or the status probe at each snapshot reports
`ConnectionState::Lost`. Detected from discovery: an open device that two successful enumerations of its
driver in a row did not report (`MISSING_SCANS_FOR_LOSS`, reason `device.absent`). Every native driver task
therefore verifies that its Discovery still lists an open unit (the simulated driver does). On a loss the
worker releases the unit (nothing panics, the device is free for the next open), marks it `Closed` in the
list, keeps the stream lease (its holder has read `Interrupted`) and reconnects, or ends the lease
(`Ended`) and becomes `Lost` when reconnection is off.

### Automatic reconnection

`src/reconnect.rs`. `ReconnectPolicy { enabled, initial_interval, max_interval }` from the device's entry,
or the default (on, 1 s, 30 s); intervals are kept within 100 ms and 600 s. The first attempt is due after
the initial interval; each failure doubles the wait up to the maximum. Each attempt is counted and published
(`ReconnectAttempt { attempt, failure, next_in }`); the clock is the injectable `Clock`, so tests advance a
`ManualClock` instead of waiting. An attempt reconnects only the same identity:

- stable identifier (unique serial): the listed entry with the same identifier, on any port;
- unstable identifier (connection path): the entry at the same path, only when it reports the same
  manufacturer, model and serial and no other listed unit of the driver does. Otherwise the attempt fails
  with `device.ambiguous_identity` and nothing is opened.

On success the last applied settings are re-applied (Bias-T off), then the operator's Bias-T choice
([policy](#bias-t-policy)), the stream resumes on the same lease if it was running, and the holder's first read is marked as a discontinuity. Disconnect cancels a
reconnection; StopStream while reconnecting means the stream does not resume.

### Stream lease

`src/stream.rs`. One lease per device: a second StartStream is `StreamBusy`. `lease_stream` hands the
`StreamLease` to the caller, who reads it on its own dedicated thread: `read(buffer, timeout)` returns
`ReadInfo`, or `Timeout`, `Interrupted` (read again: the stream resumes after a reconnection),
`Buffer` (caller error) or `Ended` (final). Dropping the lease stops the stream. Until the acquisition stage
exists, `start_stream` gives the lease to the built-in drain consumer (`swr-drain-<n>`), which reads into one
buffer allocated per stream and discards the blocks while keeping real counters (`StreamStats`: blocks,
samples, discontinuities, samples lost as reported by the driver, interruptions, and the throughput
computed at each snapshot). Task 056 replaces it. The read path does not log, allocate or take a lock while
a reader is in hand; the worker never touches the reader.

### Events

`ConnectionEvent::StateChanged { id, previous, current }` (with the reason), `SettingsChanged { id,
settings }` (the complete settings applied, after a command or a reconnection), `CapabilitiesChanged { id,
capabilities }` and `ReconnectAttempt`, on `events()`. `CapabilitiesChanged` (task 039) is published when the
capabilities of an owned device differ from the ones last seen: a new revision after a setting (for example
the bandwidths after the sample rate), or other capabilities reported by the unit opened again after a loss.
The first capabilities of a connection are recorded, not published; `capabilities(id)` reads them.

Validation of commands against the capabilities is not done here: every device comes from the validated
entry point of the registry ([swr-sdr-hal.md](swr-sdr-hal.md#capability-detection)), and its errors
(`Unsupported`, `OutOfRange` with the accepted values, `InvalidState`) reach the caller unchanged inside
`ConnectionError::Driver`. `StatusSnapshot` (state, settings, stream counters, driver status, Bias-T status, attempts, time) on
`snapshots()`, at most once per `status_interval` (default 1 s, at least 100 ms) per owned device; the snapshot
also carries the `BiasTeeStatus`. The two
buses are separate, so a full subscriber queue drops its oldest snapshot and never pushes a state change
out. Every state change is logged once in the SDR category (`Warning` with its reason).

### Persistence

`src/persist.rs`, only through `swr-config` ([configuration.md](../operations/configuration.md#sdr-device-entries)).
`ConfigDeviceStore` reads the entry of a device (connect at startup, reconnection policy, last settings) and,
after each applied setting, writes the settings without the Bias-T into `sdr.devices.<id>.settings` with
`ConfigManager::apply` (retried on a stale revision, nothing written when unchanged, a failure logged). The
write runs on the device worker after the reply. The operator's Bias-T choice is written to
`sdr.devices.<id>.biasTee` the same way, only when an operator command changed it
(`DeviceStore::save_bias_tee`). Gains are written as the shortest decimal text of their
`f32` value.

### Startup and shutdown

`ConnectionService` (started after `DiscoveryService`, so stopped before it) connects each device stored
with `connectAtStartup` once discovery lists it (`swr-dev-startup`), once: a failure is reported in its
state. At shutdown every lease ends, every stream stops and every device is released (the Bias-T of a unit that reports it on is switched off first,
[policy](#bias-t-policy)); the wait is bounded by
`RELEASE_TIMEOUT` (5 s) and a worker blocked in a driver call is logged and not waited for. Connect is
refused afterwards (`ShuttingDown`).

## Bias-T policy

`src/bias_tee.rs` and the device worker (task 044). Requirement: [sdr-hal.md](../requirements/sdr-hal.md#bias-t);
control HW-1 of the [security baseline](../security/baseline.md#hardware). One policy for every driver: the drivers
implement the switch only, and the device worker, the only code that calls their `set_bias_tee`, decides when it
may be used. Powering a short-circuited or unsuited antenna input can damage equipment, so the behavior is
explicit and the same for every device.

| Rule | Behavior |
|---|---|
| Capability | `BiasTeeCapability`: `Supported(BiasTeeLimits)` (read-back or not, voltage in mV, maximum current in mA, other limitations such as the port or a shared supply, as the driver declares them from the hardware documents), `Unsupported`, or `Unknown` while the device is not open. A driver that does not declare a limit leaves it empty: nothing is invented |
| Default | Off. Every connect applies the stored settings with the Bias-T off and then the operator's choice, which is off unless an operator command switched it on. A new device never has it on |
| Operator decision | `set_bias_tee` and a `configure` whose settings carry the Bias-T are the operator's decision. The choice is stored in `sdr.devices.<id>.biasTee` after it changes (switching off stores `false`), so the next connect and every reconnection apply it. Nothing else writes it on |
| Refusals | `device.bias_tee_unsupported`: the unit has no controllable Bias-T (switching off is refused too; a `configure` that keeps it off is not); `device.bias_tee_unknown`: the device is being reconnected, its Bias-T is not known and nothing is commanded blindly; `device.bias_tee_not_connected`: the device is not owned. Nothing changes and nothing is stored; the refusal is logged. A refusal of the driver itself (`sdr.invalid_state` while streaming on a unit that cannot change it then, a library error) reaches the caller unchanged |
| State | `BiasTeeReading`: `Absent` (no Bias-T), `Unknown` (device not open: before the first connect, while reconnecting, lost, released) or `Known { enabled, provenance }`. The provenance is `ReadBack` only when the capability says the driver reads the unit **and** the driver's status says it did; every other state is `Commanded`, the last commanded state, never a measurement |
| Reconnection | A device lost unexpectedly reports `Unknown`: it cannot be reached, so it cannot be switched off either. When it opens again the settings are re-applied with the Bias-T off, then the choice (origin `reconnect`), before the stream resumes. A failure to apply is logged and does not fail the reconnection; the status then says what the driver reports |
| Release | An orderly Disconnect and the shutdown stop the stream and then switch the Bias-T off when the unit reports it on (origin `shutdown`). The stored choice is kept: it is the operator's, and the next connect applies it. A failure is logged as an error |
| Audit | Every Bias-T change that was applied is logged once in the `SDR` category (`info`) with `device`, `origin` (`operator`, `configuration`, `reconnect`, `shutdown`), `enabled` and `provenance`; a refusal is logged (`warn`) with its code. A `configure` that leaves the Bias-T as it was is not a change |

The state is read from `ConnectionManager::bias_tee(id)` and `StatusSnapshot::bias_tee`, which are the only
sources an interface may present as the Bias-T state: `StatusSnapshot::device` still carries the driver's own
status and is not corrected. Both are updated before the reply of the command that changed them.

Obligations of a driver (tasks 040–043, 161), recorded in its device document: declare the capability with its
limits, `readback` true only when the unit is read; open the unit with the Bias-T **off**; take `set_bias_tee`
on a configured unit. A unit that is not configured yet cannot take the command (`sdr.invalid_state`): the
manager then leaves it as the driver opened it, and the first `configure` carries the flag. A process that dies
while the Bias-T is on leaves the unit powered until the unit is reset or the next connect switches it off; the
[user guide](../user-guide/sdr-configuration.md#bias-t-safety) says so.

The simulated driver models both cases: the `Full` profile has a Bias-T with read-back and the `Minimal` profile
none ([swr-sdr-hal.md](swr-sdr-hal.md#profiles)); the tests model a driver without read-back with a wrapper. The
simulated output is readable through `FaultControl::bias_tee_output`.

## Threads

`swr-discovery`: scans at start, then every `sdr.scanIntervalSeconds` and on `request_rescan`; ends on
`stop` or at the first wake after the shutdown signal. `swr-disc-<driver>`: one enumeration worker per
enumerable driver. `swr-dev-<n>`: one worker per owned device; `swr-drain-<n>`: the drain consumer of its
stream; `swr-dev-startup`: connect at startup. None is a runtime worker
([threading.md](../architecture/threading.md)). A thread blocked in a library call is not joined at
shutdown.

## Configuration

`sdr.scanIntervalSeconds` (1–60, default 3), `sdr.simulatedDevicesEnabled` (default `false`) and
`sdr.maxConnectedDevices` (1–8, default 1), read at startup; `sdr.devices`, read when a device connects
and written as settings are applied ([configuration.md](../operations/configuration.md#options)). The
composition root creates both managers from the startup settings and starts `DiscoveryService`, then
`ConnectionService`, after the monitoring.

## Tests

`cargo test -p swr-device`. Unit tests: identifier encoding, serial uniqueness, alternative merge, simulated
filter and device limit, interval limits. `tests/discovery.rs` (stub drivers and the simulated driver, no
hardware): appear and disappear with one event each and no duplicates; repeated and missing serials;
identifier stability across ports; one unit reported by two drivers; a failing and a panicking driver;
permission denied versus absent; a slow driver abandoned at the time limit and never enumerated twice at
once; an open device kept from the manager's state; scan postponed while streaming; every registry driver
listed; simulated devices hidden by default; plug and unplug of a simulated unit detected by the discovery
thread; manual rescan; shutdown. Plug and unplug of each real device: driver tasks and task 045.

Connection management, unit tests: life-cycle mapping and transitions, backoff and its limits, identity
match, lease interruption and resumption, drain counters, error codes, stored-settings round trip.
`tests/connection.rs` (simulated driver with fault injection, stub drivers, `ManualClock`, no hardware):
connect and disconnect; a second connect, the limit and a second lease are busy; concurrent connects give
one owner; busy and permission-denied opens with their reason and no retry; a driver call that does not
return is an error and holds no other device back; commands from several threads applied in order; drain
counters and snapshots; disconnection while streaming (state sequence, consumer notified, device reopens,
settings re-applied, stream resumed with a discontinuity); reconnection failing repeatedly with backoff,
then succeeding; reconnection cancelled; loss detected by discovery; reconnection off (`Lost`, lease
ended); ambiguous unstable identity not reconnected; settings stored and a stored device connected at
startup; shutdown releases every device; a capability revision change published once with the new
capabilities and an out-of-range error passed unchanged with its accepted values; a generated property test of random operations (valid
transitions, reasons, never two owners, released when not owned). Unplug and replug while streaming on real
devices: driver tasks and task 045.

Bias-T policy, unit tests: capability from the driver's declaration, provenance (read back only when both the
capability and the driver say so), states of a unit without Bias-T and of a closed device, command checks,
refusal codes and classes, the choice and its origins, the stored choice apart from the settings.
`tests/bias_tee.rs` (simulated driver, a wrapper without read-back, `ManualClock`, log capture, no hardware): off
after connecting and `Unknown` before; a unit left powered switched off at connect, a configuration value set
to on applied at connect (origin `configuration`); explicit on and off, through `set_bias_tee` and through
`configure`, stored in the configuration, visible in the manager's status and in the snapshots, also while
streaming; refusals for a unit without Bias-T, a device being reconnected and a device not connected, each
logged and changing nothing; `Commanded` provenance for a driver without read-back; `Unknown` after an
unexpected loss and the stored choice applied again before the stream resumes (origin `reconnect`); `Unknown`
when reconnection is off; off on release and on shutdown with the choice kept; every change in the `SDR` log
with origin and provenance. `tests/hw_bias_tee.rs` is the real-hardware test (`#[ignore = "hardware: …"]`,
run with `--ignored hw_`): off by default, on, off and released off with a voltmeter or a powered LNA; its result
is recorded in the device document under `docs/hardware/` when a driver exists.
