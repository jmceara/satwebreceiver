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
device lost unexpectedly is reconnected automatically (task 038). The last capabilities read from each unit are kept and a free unit's can be read by a probe (task 204). The acquisition stage (task 056) reads
the stream of each device on a dedicated thread into pool blocks and publishes them to the consumers that
subscribe ([below](#acquisition)).

State `Not Implemented`: devices are discovered, connected, configured and streamed, and their samples
reach every subscriber, but no consumer subscribes yet (the pipeline, task 067 onward). The Web API exposes
the list, the availability, the capabilities, the probe and the rescan read-only (task 204,
[swr-api.md](swr-api.md#sdr-devices)); the detail, the status and the commands (connect, disconnect, settings) go through
[the same facade](swr-api.md#sdr-device-control) (task 159, which added nothing to this crate: the API calls
`ConnectionManager` and its status snapshots), and the sample losses are in that status as well as in the log.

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
| `ConnectionManager::new(devices, settings, store)` / `with_clock(…, clock)` / `with_threads(…, clock, threads)` | Connection management over a `DeviceManager`, with an optional `DeviceStore`, a `Clock` (`SystemClock`, or `ManualClock` in tests) and the `swr_core::ThreadManager` that creates the acquisition threads (a private one unless given; the composition root gives the application's). Cloning shares it |
| `connect(id)` / `disconnect(id)` | Connect and Disconnect by device identifier |
| `connect_if_detected(id)` | Connect when the device is listed and not owned (`Detected`); nothing for any other state, no retry of a failed open (task 234: a reception that needs its receiver) |
| `configure(id, &DeviceSettings)`, `set_frequency`, `set_sample_rate`, `set_bandwidth`, `set_gain`, `set_agc`, `set_bias_tee` | The contract's settings, each returning the value applied. `set_bias_tee` and a `configure` that carries the Bias-T are under the [Bias-T policy](#bias-t-policy) |
| `bias_tee(id)` | The `BiasTeeStatus` of a device: capability and limits, state with its provenance, the operator's stored choice. Never waits for the device |
| `start_stream(id)` / `lease_stream(id)` / `stop_stream(id)` | StartStream with the [acquisition stage](#acquisition), or handing the `StreamLease` to the caller instead; StopStream |
| `subscribe(id, &SubscriberSpec)` / `acquisition(id)` | Attaches a consumer of the samples (a `swr_core::Receiver<IqBlock>`); the `AcquisitionStatus` (state, format, counters, pool, subscribers). See [Acquisition](#acquisition) |
| `capabilities(id)` / `device_status(id)` | GetCapabilities and GetDeviceStatus, through the worker. The capabilities are those of the connected unit at their current revision, forwarded as the driver reports them |
| `cached_capabilities(id)` / `probe_capabilities(id)` | The capabilities last read from a unit, and the read of a free unit by opening it briefly. See [Capability cache and probe](#capability-cache-and-probe) |
| `state(id)` / `status(id)` / `connected()` | Life-cycle state with reason; the last `StatusSnapshot` with current state and counters; the owned devices. Never wait for a device |
| `events()` / `snapshots()` | `EventBus<ConnectionEvent>` and `EventBus<Arc<StatusSnapshot>>` |
| `startup_devices()` / `shutdown(timeout)` | Devices stored with `connectAtStartup`; release of every device |
| `ConnectionService::new(manager)` | A `swr_core::Service`: connects at startup, releases at shutdown |
| `ConnectionSettings::from_config(&Sdr)` / `with_profile(&profile)` | `sdr.maxConnectedDevices`; queue 16, command timeout 5 s, open timeout 10 s, snapshots every 1 s, reconnection 1 s to 30 s; `acquisition` (`AcquisitionSettings`), whose block size and pool come from the profile with `with_profile` |
| `ConfigDeviceStore::new(Arc<ConfigManager>)` | The `DeviceStore` over the `sdr.devices` entries |

Errors are `ConnectionError` (`ERROR_CODES`, `device.*`): `NotListed`, `AlreadyConnected`,
`LimitReached`, `NotConnected`, `StreamBusy`, `QueueFull`, `NotResponding`, `Reconnecting`, `ShuttingDown`,
`SubscriberLimit` (`device.subscriber_limit`, resource limit), `InvalidSubscription`
(`device.invalid_subscription`, invalid input), `BiasTee(BiasTeeRefusal)` (`device.bias_tee_unsupported`, `device.bias_tee_unknown`,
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
| A configured remote source (task 280) | `<driver>:net:<source id>` | yes: kept when its host or port change ([remote sources](#remote-sources)) |

The serial is trimmed. Bytes outside `[A-Za-z0-9._-]` are percent-encoded, so an identifier is safe in a URL
path segment. When a second unit with the same serial is plugged, both take path identifiers: the first
is reported as removed and added again under its new identifier. The same path reported twice by a
driver is listed once.

### Duplicates across drivers

A driver declared `alternative` in the registry (`SoapySDR`) may report a unit that a native driver
reports too. Two entries are the same unit when both identifiers are stable, neither is simulated and the
serials are equal ignoring ASCII case; the SoapySDR driver gives a serial in the form of the native driver of
the unit ([soapysdr.md](../hardware/soapysdr.md#identity-and-precedence)). The list then holds the native entry only, with the alternative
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
- A device a pipeline reads takes the commands the API lets through ([ADR-029](../architecture/decisions/ADR-029-live-gain-of-a-pipeline-owned-device.md), task 262:
  gain, AGC and Bias-T) on the same worker, with the same timeout and the same events; this crate has no rule of its own
  about pipelines, and every applied setting publishes `SettingsChanged`, which the reception history follows.
- The Bias-T has one policy, owned by this crate ([below](#bias-t-policy)): nothing switches it on except an
  operator command or the choice an operator command stored.

### Life cycle

| Life cycle | Standard state | Meaning |
|---|---|---|
| `Detected` | `Available` | Listed, not owned: never connected, disconnected by the operator, or a reconnection cancelled |
| `Connecting` | `Initializing` | Being opened by its worker |
| `Connected` | `Stopped`, or `Warning` (reason) with a warning | Open; its stream is not running |
| `Streaming` | `Running`, or `Warning` (reason) with a warning | Open, the stream lease is held |
| `Reconnecting` | `Warning` (reason) | Lost; waiting for the same device to come back |
| `Lost` | `Error` (reason) | Lost with automatic reconnection off; the operator connects it again |
| `Failed` | `Error` (reason) | The open failed, or a driver call did not return in time |

`DeviceState { lifecycle, reason }`; `standard()` gives the standard state, and `Warning` and `Error` always
carry a reason (the driver's code such as `sdr.device_busy`, `sdr.permission_denied`,
`sdr.device_disconnected`, or `device.absent`, `device.not_responding`, `device.stream_failed`).
`Lifecycle::can_become` lists the transitions; a test checks every published change against it. A connected
device carries a reason only for a warning it keeps until the operator disconnects it
(`device.identity_changed`, [remote sources](#remote-sources)); `Connecting` may become `Reconnecting` only for a
remote source whose first open met a network failure.

### Busy devices

A device open in another program (`sdr.device_busy`) or without permission (`sdr.permission_denied`) fails
to connect with that error; the device becomes `Failed` with the reason and no worker remains. Nothing
retries it: the operator connects again once the cause is gone. Disconnect forgets a failed device
(`Detected`). Other devices are not affected. A remote source is different: a server that is off, busy or
unreachable is retried ([remote sources](#remote-sources)).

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
or the default (on, 1 s, 30 s); intervals are kept within 100 ms and 600 s (`bounded`), 3600 s for a remote
source (`bounded_to(MAX_REMOTE_INTERVAL)`), whose policy comes from its source entry. The first attempt is due after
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

### Remote sources

Task 280, [ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md) decisions 1, 3, 4 and 5;
`src/remote.rs`. A remote source is a receiver served over the network (`rtl_tcp`, `SpyServer`), configured in
[`sdr.remoteSources`](../operations/configuration.md#remote-sdr-sources). Everything else (settings, Bias-T,
stream, lease, acquisition, events) is the path of every device.

| Item | Rule |
|---|---|
| Configuration | `RemoteSourceProvider`, given to `DeviceManager::set_remote_sources`, is read at each scan and at each connection: the composition root gives `ConfigDeviceStore` (the current configuration document), tests `StaticRemoteSources`. `RemoteSource { source_id, name, driver, endpoint, policy }`; the protocol name is the driver's identifier, and a protocol without a driver in the registry is not listed (the composition root logs it once) |
| Listing | Every configured source is listed at each scan, whether its host answers or not, without a connection: `DeviceEntry.remote` (`RemoteListing { source_id, name, driver_state, unreachable }`). `unreachable` is `None` before any attempt and after one that answered, the reason of the last failed attempt otherwise. A source whose driver is not compiled or has no remote entry point is listed with that driver state and its Connect is `Failed` with the driver's code. The loss rule "absent from two scans" and the postponed scan while streaming do not apply |
| Endpoint hand-over | At each open the worker reads the source as configured now and calls the driver's `connect_remote` (contract 1.2) with its `RemoteEndpoint`. The open wait of `connect` is the source's connect timeout plus 5 s (`REMOTE_OPEN_MARGIN`) |
| Retry rule | `retry_of(code)`, the only place that decides it: `sdr.name_unresolved`, `sdr.host_unreachable`, `sdr.connection_refused`, `sdr.connection_timeout`, `sdr.device_busy`, `sdr.stream_silent`, `sdr.device_disconnected` and `device.identity_incompatible` are retried; every other failure (`sdr.protocol_error`, `sdr.protocol_version`, a driver not compiled or not implemented, …) is final (`Failed`) |
| Network failure at Connect | With reconnection on, the worker and its slot stay, the device becomes `Reconnecting` with the reason and `connect` returns `ConnectionError::ReconnectingAfter(reason)` (code `device.reconnecting`, class temporarily unavailable). The same at start-up (`ConnectionService` calls `connect_automatic`) and from an instance's source connector (`connect_if_detected`). A first open retried later applies the stored settings as a first open does |
| Loss | A loss whose reason is final makes the device `Failed`; otherwise as for every device (`Reconnecting`, or `Lost` with reconnection off). Each attempt is a `ReconnectAttempt` with its failure and next wait; the reason of the `Reconnecting` state follows the last failure. Disconnect cancels |
| Policy | From the source entry, bounded to 3600 s; the name and the policy of an owned source apply at once (read again at each loss and attempt) |
| Identity | At every connection the identity the connected driver reports (`RemoteIdentity`: manufacturer, model, serial of its descriptor) is compared with `sdr.devices.<id>.remoteIdentity`. First connection: recorded. Changed and the stored settings validate against the new receiver (`validate_settings` on `capabilities_for`): accepted, stored, `ConnectionEvent::IdentityChanged { id, previous, current }`, logged once at `Warning`, and the state carries `device.identity_changed` (standard `Warning`) until the operator disconnects. Changed and refused by the settings, met by an automatic connection (reconnection, start-up, source connector): closed, nothing applied, identity kept, `Reconnecting` with `device.identity_incompatible`, retried. Met by the operator's own `connect`: accepted with the unit's defaults (the refused setting logged) and the warning |
| Settings changed by the server | A remote driver may report applied settings the station did not command: a `SpyServer` controlled by another client (read-only, `DeviceStatus::read_only`, `sdr.read_only` for every setting command) and the hand-over of its control, where the driver re-applies the settings last asked for (ADR-034 decision 5, task 282). At each status snapshot the worker of a remote device compares the driver's applied settings with its own and, when they differ, records and publishes them (`SettingsChanged`) without storing them as the operator's (`follow_remote_settings`) |
| Next attempt | `ConnectionManager::next_attempt_in(id)` (task 283): the time left to the next reconnection attempt of a device that waits for one, from the manager's clock; `None` when it is not reconnecting. The worker publishes the due time in its shared state each time its backoff changes, so the status never waits for the worker |
| Probe | The capability probe works on a remote source (`connect_with(probe)`): one attempt, no reconnection, no identity check, nothing stored; a failure is the driver's error and the device is left `Failed` with it. The probe records what the server reported in `CachedCapabilities::identity` (`RemoteIdentity`), which the API's connection test returns |
| Limit | A remote source counts in `sdr.maxConnectedDevices` with the USB devices; a reconnecting source keeps its slot; a source nobody connected takes none |
| Configuration changes | `ConnectionManager::check_remote_sources(current, candidate)`, run by the configuration facade before each save (`swr_api::SaveCheck`, given by the composition root): removing an owned source or changing its host, port, protocol, timeouts or options is refused with `ConnectionError::RemoteSourceInUse` (`device.remote_source_in_use`, conflict); the name and the policy pass. After a save a rescan is requested, so an added source is listed at once |

The device of a remote source is never merged with a unit found by Discovery. An instance on a remote source
keeps its acquisition subscription across a reconnection (the subscription lasts while the device is owned):
it waits while the source is `Reconnecting` and receives again, after a discontinuity, when samples flow.

### Stream lease

`src/stream.rs`. One lease per device: a second StartStream is `StreamBusy`. `lease_stream` hands the
`StreamLease` to the caller, who reads it on its own dedicated thread: `read(buffer, timeout)` returns
`ReadInfo`, or `Timeout`, `Interrupted` (read again: the stream resumes after a reconnection),
`Buffer` (caller error) or `Ended` (final); `wait_format(timeout)` gives the stream's native format once
the reader is in hand. Dropping the lease stops the stream. `start_stream` gives the lease to the
[acquisition stage](#acquisition); `lease_stream` gives it to the caller instead (tests, tools). The read
path does not log, allocate or take a lock while a reader is in hand; the worker never touches the
reader.

### Events

`ConnectionEvent::StateChanged { id, previous, current }` (with the reason), `SettingsChanged { id,
settings }` (the complete settings applied, after a command or a reconnection), `CapabilitiesChanged { id,
capabilities }`, `ReconnectAttempt`, `IdentityChanged { id, previous, current }` (task 280, a remote
source serving another compatible receiver) and `StreamEnded { id }` (task 065: a finite source such as an IQ file delivered its
last sample; the stream is stopped, the device stays `Connected`, nothing is reconnected), on `events()`. `CapabilitiesChanged` (task 039) is published when the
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

### Capability cache and probe

Task 204. The capabilities of a unit are read from the unit, so they exist only while it is open. The manager keeps
the last ones it read for each device, since the application started, so that the interface can show them for a device
that is not open (labeled as the last known) and does not have to open one to draw a form.

| Item | Meaning |
|---|---|
| `cached_capabilities(id)` | The `CachedCapabilities` (`capabilities`, `observed_at`) last read from this unit by a connection or a probe, or `None`. Never waits for a device and never opens one. Updated at each connection and at each change of the capabilities of an open device |
| `probe_capabilities(id)` | Opens a listed device that nobody owns, reads its capabilities, releases it at once and returns what was read |

A probe is a connection that carries nothing stored: no stored settings are applied, the stored Bias-T choice is not
applied (the unit is left with its Bias-T off, and switched off if it was left powered), nothing is written to the
configuration and no capabilities event is published. A device that is owned is refused (`AlreadyConnected`): its
capabilities come from `capabilities(id)` and from the cache the connection keeps up to date, so a probe never touches
a device in use, a running reception included. While it lasts the probe holds one of the `sdr.maxConnectedDevices`
places, so with the limit reached it is refused (`LimitReached`) and the capabilities stay unknown. The cache is not
persisted: after a restart a device that is not open has unknown capabilities until it is connected or probed.

### Persistence

`src/persist.rs`, only through `swr-config` ([configuration.md](../operations/configuration.md#sdr-device-entries)).
`ConfigDeviceStore` reads the entry of a device (connect at startup, reconnection policy, last settings) and,
after each applied setting, writes the settings without the Bias-T into `sdr.devices.<id>.settings` with
`ConfigManager::apply` (retried on a stale revision, nothing written when unchanged, a failure logged). The
write runs on the device worker after the reply. The operator's Bias-T choice is written to
`sdr.devices.<id>.biasTee` the same way, only when an operator command changed it
(`DeviceStore::save_bias_tee`). Gains are written as the shortest decimal text of their
`f32` value. For a remote source the server identity is read and written in
`sdr.devices.<id>.remoteIdentity` (`DeviceStore::remote_identity`, `save_remote_identity`, only when it
changed), and the entry is written without `reconnect` (the policy is the source's).

### Startup and shutdown

`ConnectionService` (started after `DiscoveryService`, so stopped before it) connects each device stored
with `connectAtStartup` once discovery lists it (`swr-dev-startup`), once: a failure is reported in its
state. At shutdown every lease ends, every stream stops and every device is released (the Bias-T of a unit that reports it on is switched off first,
[policy](#bias-t-policy)); the wait is bounded by
`RELEASE_TIMEOUT` (5 s) and a worker blocked in a driver call is logged and not waited for. Connect is
refused afterwards (`ShuttingDown`).

## Acquisition

`src/acquisition/` (task 056). Rules: [data-flow.md](../architecture/data-flow.md#rules),
[threading.md](../architecture/threading.md) and
[ADR-003](../architecture/decisions/ADR-003-acquisition-processing-separation.md). One dedicated thread per
streaming device (`swr-acq-<n>`, role `acquisition`) holds the stream lease and does only this, per block:

1. Takes a block from the pool (`try_acquire`) and reads the driver straight into it, in the **native
   format** of the driver (`cu8`, `cs16` or `cf32`): blocks carry the native format and the signal segment
   converts them ([ADR-013](../architecture/decisions/ADR-013-runtime-agnostic-core.md), which prevails over
   the "convert" wording of the task). No intermediate copy.
2. Stamps the metadata ([below](#block-metadata)) and checks for loss ([below](#sample-loss)).
3. Freezes the block and offers it to every subscriber through the subscriber's own bounded queue; a full
   queue applies that queue's policy and loses for that subscriber only. The thread never waits for a
   subscriber.

The pool (`poolBlockCount` blocks of `blockSizeSamples` samples, from the profile) and a scratch buffer of
one block are allocated when the stream starts, in the stream's format, and again only when a reconnected
unit resumes with another format. Steady state: no allocation, no log, no lock shared with another context,
only atomic counters (verified by `tests/acquisition_allocation.rs`).

| Item | Meaning |
|---|---|
| `AcquisitionSettings` | `block_samples`, `pool_blocks` (from the profile with `from_profile`; defaults 65 536 and 32), `read_timeout` (100 ms: the longest a stop waits), `max_subscribers` (8), `timing_tolerance` (100 ms), `timing_window` (10 s), `loss_log_interval` (10 s), `overload_window` (5 s) |
| `SubscriberSpec { name, class, capacity, policy }` | A consumer: its name in the status, its `ConsumerClass` ([backpressure](#backpressure)), its queue capacity in blocks (the profile's `processingQueueCapacity`, `tapQueueCapacity`, …) and its overflow policy (the class's default from `SubscriberSpec::new(name, class, capacity)`, changed with `with_policy`; `Reject` acts as `DropNewest`: acquisition never retries) |
| `ConnectionManager::subscribe(id, &spec)` | A `swr_core::Receiver<IqBlock>` (`IqBlock`: a `SharedBlock` of the native format). `Received::lost` reports the blocks this consumer missed. Errors: `NotConnected`, `SubscriberLimit`, `InvalidSubscription` |
| `ConnectionManager::acquisition(id)` | `AcquisitionStatus`: `state` (`AcquisitionState`: `idle`, `starting`, `running`, `interrupted`, with `standard()`), `format`, `stream` (`StreamStats`), `pool` (`PoolStats`, while a stream runs), `subscribers` (`SubscriberStatus { name, class, queue: QueueStats, skipped, stride, load_percent, state }`), `processing_load` (percent) |
| `StreamStats` | `blocks` (published), `samples` (read, published or discarded), `discontinuities` (reads the lease flagged), `samples_lost` (driver), `interruptions`, `retunes`, `exhausted_blocks` and `exhausted_samples` (empty pool), `timing_gaps` and `timing_lost_samples` (timing check), `throughput` (per snapshot); `total_lost()` sums the three losses. Also in `StatusSnapshot::stream` |

### Subscribers

Attach and detach at run time, without stopping or stalling the acquisition (`src/acquisition/hub.rs`):

- `subscribe` creates the subscriber's queue on the caller's thread and hands the producer end to the
  acquisition thread through a bounded hand-over queue it polls once per block (one atomic load when
  empty); with no stream running the end is added directly.
- Dropping the receiver detaches: the queue closes and the blocks it held return to the pool at once (the
  receiver drains on drop, `swr-core`). The acquisition thread removes the output at its next push and
  passes it to a retire queue; the worker frees it at its next snapshot, so no memory is freed on the
  acquisition thread.
- A subscription lasts while the device is owned: across stream stop and start (the sequence restarts at 0)
  and across reconnections. When the device is released (Disconnect, shutdown, loss without reconnection)
  every receiver drains what it holds and then sees `Closed`.
- At most `max_subscribers` per device; the outputs vector has that capacity, so attaching never grows it.

### Block metadata

| Field | Value |
|---|---|
| `sequence` | Per stream from 0, incremented per read, **including** the blocks discarded on an empty pool |
| `center_frequency_hz`, `sample_rate_hz` | The settings applied, as the device worker publishes them after each command (a sequence lock of atomics read per block) |
| `monotonic_time` | The driver's arrival time of the first sample (`ReadInfo::received_at`) when it gives one; otherwise the read's return time minus the block's duration |
| `wall_time` | `monotonic_time` mapped through a wall-clock reference taken at stream start and renewed every 60 s (a correction of the system clock reaches the stamps within a minute; consecutive stamps never come from two clocks) |
| `discontinuity` | Samples are missing before this block, or it is not contiguous with the previous one: driver loss, resumption after a reconnection, retune (frequency or rate change), timing gap, or blocks discarded on an empty pool since the last published block |

A retune is seen at the first block read after the worker applied the change; the samples the driver
had already buffered at the old frequency may sit in the blocks around it (the contract gives no exact
boundary). Consumers restart their state on the flag.

### Sample loss

Counted, never hidden, from three sources:

| Source | How | Counters |
|---|---|---|
| Driver | `ReadInfo::samples_lost` and `discontinuity` (Airspy: `dropped_samples` and transfer gaps; simulated: injected) | `samples_lost`, `discontinuities` |
| Empty pool | Every block is held by consumers: the read goes to the scratch buffer and is discarded, so the device is drained and never delayed; the next published block carries the gap | `exhausted_blocks`, `exhausted_samples`, `PoolStats::exhausted` (`Buffer Overrun`) |
| Timing | From the driver's timestamps (never the reader's): samples due since a reference at the sample rate minus samples delivered or reported lost; a deficit beyond `timing_tolerance` is a gap. The reference is renewed every `timing_window` so that the drift between the device and system clocks never accumulates; reset on resumption and retune. Only for drivers that stamp their blocks; a gap shorter than the tolerance is left to the driver counters | `timing_gaps`, `timing_lost_samples` (an estimate) |

What one subscriber misses because its queue is full is not a loss of acquisition: it is in that
subscriber's `QueueStats` and in its `Received::lost`.

The acquisition thread does not log. The device worker, at each snapshot, logs a `Warning` in the
`Acquisition` category when the loss counters grew, at most once per `loss_log_interval`, with the increase of each
source and the total.

### Sources paced by their consumers

An IQ file played as fast as possible (task 065) reports `paced_by_consumers` through its reader
(`StreamLease::paced_by_consumers`). Before each block the acquisition thread then waits, 1 ms at a time
and checking its stop request, until the pool has a free block and every processing and recording
subscriber has room in its queue; taps keep their own policy. Nothing is dropped and a replay is
deterministic. A receiver never reports it: acquisition of live samples never waits. The end of such a
file (`StreamError::EndOfStream`) ends the lease for the holder (`Ended`) and the worker stops the stream
and publishes `StreamEnded` instead of treating it as a loss.

### Backpressure

Task 059 (`src/acquisition/overload.rs`, `hub.rs`, the worker's `assess`); policy and classes in
[data-flow.md](../architecture/data-flow.md#consumer-classes).

| Item | Meaning |
|---|---|
| `ConsumerClass` | `processing`, `recording`, `diagnostics`, `spectrum`: `priority()` (processing, storage, operational information, secondary visuals), `policy()` (`DropNewest` for the first two, `DropOldest` for the taps), `is_lossless()` (a drop is lost reception data: processing and recording), `counts_toward_load()` (processing), `stride(treatment)` (1 for reception data at any treatment; 1, 2, 4 for a tap at `full`, `reduced`, `minimal`) |
| `ConnectionManager::bind_load(input, degradation)` | The composition root binds the monitor's `LoadInput` (processing load out) and `DegradationState` (level in). Unbound, the load is only in the status and every stride is 1 |
| `SubscriberStatus` | `class`, `skipped` (blocks not offered at a degraded rate), `stride`, `load_percent` (over the window), `state` (`Running`, or `Warning` `device.consumer_overloaded` while a processing or recording consumer drops) |
| `AcquisitionStatus::processing_load` | The highest load of the device's processing subscribers |

- **Assessment** (device worker, at each snapshot, never on the acquisition thread): each subscriber's
  window takes its queue's counters; the load is the mean occupancy over the window or 100 % after a drop
  within it. The highest processing load of each device, then of all devices, is written to the bound
  `LoadInput`. Each gate's stride is set from the bound level and the class.
- **Gate** (acquisition thread): one atomic load per output and block; a block not offered increments the
  output's `skipped` counter. A thinned tap sees sequence numbers step by the stride; `Received::lost`
  counts only its queue's own drops.
- **Logs**: a processing or recording consumer that starts dropping is logged once as a `Warning`
  (`Acquisition`, code `device.consumer_overloaded`), and once as `Information` when every consumer keeps
  up again.

### Life cycle

`Idle` → `Starting` (stream started, thread created) → `Running` (first block) → `Interrupted` while the
device is lost (the lease reports the interruption; the thread waits on the same lease) → `Running` again
after the reconnection, with the first block flagged. StopStream ends the lease; the thread ends at its
next read and the worker waits for it (read timeout plus 2 s; a thread blocked in the driver is logged and
left). A panic of the thread is caught by the `ThreadManager` (event logged by the composition root); its
lease is dropped, which stops the stream.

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
enumerable driver. `swr-dev-<n>`: one worker per owned device; `swr-acq-<n>`: the acquisition thread of its
stream, created through the `ThreadManager` with the role `acquisition` (elevated priority, best effort);
`swr-dev-startup`: connect at startup. None is a runtime worker
([threading.md](../architecture/threading.md)). A thread blocked in a library call is not joined at
shutdown.

## Configuration

`sdr.scanIntervalSeconds` (1–60, default 3), `sdr.simulatedDevicesEnabled` (default `false`) and
`sdr.maxConnectedDevices` (1–8, default 1), read at startup; `sdr.devices`, read when a device connects
and written as settings are applied; `sdr.remoteSources`, read at each scan and connection
([remote sources](#remote-sources)) ([configuration.md](../operations/configuration.md#options)). The
composition root creates both managers from the startup settings, with the acquisition sized by the
performance profile (`blockSizeSamples`, `poolBlockCount`) and the application's `ThreadManager` (whose
events it logs: a refused priority once, a panic or failure as an error), and starts `DiscoveryService`,
then `ConnectionService`, after the monitoring.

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
match, lease interruption and resumption and its format, error codes, stored-settings round trip.
`tests/connection.rs` (simulated driver with fault injection, stub drivers, `ManualClock`, no hardware):
connect and disconnect; a second connect, the limit and a second lease are busy; concurrent connects give
one owner; busy and permission-denied opens with their reason and no retry; a driver call that does not
return is an error and holds no other device back; commands from several threads applied in order; acquisition
counters and snapshots; disconnection while streaming (state sequence, consumer notified, device reopens,
settings re-applied, stream resumed with a discontinuity); reconnection failing repeatedly with backoff,
then succeeding; reconnection cancelled; loss detected by discovery; reconnection off (`Lost`, lease
ended); ambiguous unstable identity not reconnected; settings stored and a stored device connected at
startup; shutdown releases every device; a capability revision change published once with the new
capabilities and an out-of-range error passed unchanged with its accepted values; a generated property test of random operations (valid
transitions, reasons, never two owners, released when not owned). Unplug and replug while streaming on real
devices: driver tasks and task 045.

Remote sources (task 280), unit tests: `retry_of` case by case, the 3600 s bound and a policy changed while
reconnecting, the endpoint from a configuration entry. `tests/remote.rs`: a minimal stub protocol (a 5-byte
greeting, then the samples of a simulated unit while the connection lives) over the transport of task 279 and
its loopback test server, every wait on a `ManualClock`: listing without a connection, driver not compiled,
reachability, removal; a host off at start-up connected without a command when it answers; `connect` to a host
that is off returns `ReconnectingAfter`; a server stopped while streaming reconnected with the same
subscription and a discontinuity; silence lost within the inactivity timeout and the lease resumed; a busy
server retried and a policy applied at once; Disconnect cancels; reconnection off gives `Lost`; another
protocol on the port is final; a changed compatible receiver accepted with the warning, an incompatible one
refused and retried, then accepted with its defaults by the operator; the connection limit shared with a
USB device; the configuration change check. The real protocols: tasks 281, 282 and 284.

Capability probe (`tests/capability_probe.rs`, simulated driver, no hardware): nothing cached before a read; a probe of the `Full` and `Minimal` profiles gives different capabilities, equal to those a connection reads, and releases the device; the cache stays after the release; a probe never touches an owned device; a probe waits for a free place like a connection; a probe applies and stores nothing and never powers the Bias-T although the store holds it on; an unlisted device is refused.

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

Acquisition, unit tests: settings limits and states; the tuning sequence lock (a reader never sees half of a
change); the timing check (steady stream, jitter within the tolerance, a gap found once, losses reported by
the driver not counted twice, untimed reads, clock drift of 100 ppm over 10 minutes without a false gap, reset
and a clock going back); the hub (attach while idle and while running, detach returns the blocks and frees the
slot, limit and capacity, close ends every subscriber); wall-time mapping. `tests/acquisition.rs` (simulated
driver, a wrapper that shifts the driver timestamps, no hardware): native blocks and their metadata (sequence,
frequency, rate, times); a stalled consumer, a slow tap and a fast consumer at once, the fast one seeing every
block at full rate and acquisition losing nothing; an exhausted pool counted as loss while the device is drained,
the gap flagged after it; a loss injected in the driver flagged and counted once; a retune flagged with the new
frequency; resumption after a reconnection with the same subscribers; attach and detach while running, the
limit, the capacity check and `Closed` after release; a subscription across a stream restart; a gap in the
driver timestamps found by the timing check with its size. `tests/backpressure.rs` (simulated
driver, `ManualClock`): a stalled pipeline raises the load to 100 % with a `Warning` while acquisition keeps
its rate and loses nothing, then recovers once the drops leave the window; each level thins out the taps in
priority order (strides 2 and 4, sequences stepping by the stride, skipped not counted as lost) and never the
pipeline or the recorder, hysteresis holding the level, recovery to stride 1; an overloaded tap loses only its
own blocks and is not a warning or a load input; without a binding the load is in the status only, and a later
binding publishes it. Unit tests of the overload window (mean, drop held for the window, ageing, bound) and of
the class table. `tests/acquisition_allocation.rs`: no allocation on
the acquisition thread over 1 000 blocks while subscribers read, stall, lose, attach and detach (counting
allocator enabled on that thread through the `test-support` hook). `tests/hw_acquisition.rs` is the
real-hardware test (`#[ignore = "hardware: …"]`): an Airspy Mini at 3 MS/s `cs16` for `SWR_HW_SECONDS`
(default 600) with the profile's sizes and a consumer reading every block; it prints the counters every 10 s
and fails below 99 % of the nominal samples or on any loss. Not executed yet (no unit available); its result
is recorded in [../hardware/airspy.md](../hardware/airspy.md#real-hardware-tests).
