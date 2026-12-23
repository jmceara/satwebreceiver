# swr-sdr-hal

SDR Hardware Abstraction Layer (`crates/swr-sdr-hal`), layer 2
([modules.md](../architecture/modules.md)). Requirements:
[../requirements/sdr-hal.md](../requirements/sdr-hal.md). Decision:
[ADR-009](../architecture/decisions/ADR-009-sdr-hal-native-drivers.md). Device overview and driver
table: [../hardware/sdr-overview.md](../hardware/sdr-overview.md).

## Purpose

The single SDR device contract, the registry of every known driver and one module per driver. The
rest of the system knows only the contract; only `swr-device` calls it
([modules.md](../architecture/modules.md#dependency-rules)).

## Layer and allowed dependencies

Layer 2. Depends on `swr-core` only, and on no external crate today. Enforced by
`crates/app/tests/dependency_direction.rs` (workspace crates) and `tests/structure.rs` (whole
`[dependencies]` table). The only dev-dependency is the crate itself with `test-support`, so that its
own integration tests reach the [contract suite](#contract-suite); the dependency direction check
accepts that self-reference and nothing else. A driver task that needs another crate evaluates it per
[../development/standards.md](../development/standards.md#dependencies) and updates both.

## Current state

`Not Implemented` (module descriptor): no device manager operates devices through this crate yet
(tasks 037, 038, 056). Task 035 fixed the structure, the build features, the registry and the rules
below; task 036 defined the [device contract](#device-contract); task 046 added the
[simulated driver](#simulated-driver) and the [contract suite](#contract-suite); task 039 added
[capability detection](#capability-detection) and the validation every device of the registry goes
through; task 041 added the [Airspy driver](#airspy-driver); task 065 added the
[IQ file source](#iq-file-source); task 040 added the [RTL-SDR driver](#rtl-sdr-driver); task 279 added
contract 1.2 (remote sources) and the [network transport](#network-transport) of the rtl_tcp and
SpyServer drivers (tasks 281, 282), with its test server; task 281 added the
[rtl_tcp driver](#rtl_tcp-driver), the first remote driver, and the remote run of the contract suite; task
282 added contract 1.3 (`DeviceStatus::read_only`) and the [SpyServer driver](#spyserver-driver); task 161
added the optional [SoapySDR driver](#soapysdr-driver). Every driver of the registry is `Available` in a
build with its feature and `Unsupported` in a build without it.

## Layout

| Path (`src/`) | Visibility | Content | Owner |
|---|---|---|---|
| `lib.rs` | — | Module descriptor and re-exports | 035 |
| `contract/` | public | [Device contract](#device-contract): `device.rs` (operations, `Device`, `DriverEntryPoint`, `DeviceDescriptor`), `settings.rs`, `capabilities.rs`, `status.rs` (with `TemperatureSampler`), `stream.rs` (`StreamReader`), `units.rs` | 036 |
| `contract/remote.rs` | public | `RemoteEndpoint` (source identifier, driver, host, port, timeouts, options), `descriptor()`, `address()`, `ConnectRemoteFn` (contract 1.2, ADR-034) | 279 |
| `contract/validation.rs` | public | [Capability detection](#capability-detection): `validate`, the `check_*` functions, `check_capabilities`, the private `ValidatedDevice` wrapper; tests in `contract/validation/tests.rs` | 039 |
| `registry.rs` | public | `DriverId`, `DriverInfo`, `DriverEntry`, `known_drivers()`, `find()` | 035 |
| `error.rs` | public | `SdrHalError`, `AcceptedValues`, `ERROR_CODES` | 035; device error kinds 036 |
| `drivers/mod.rs` | private | The only mapping from `DriverId` to a driver module: `compiled(id)`, `entry_point(id)` | 035 |
| `drivers/<name>/mod.rs` | private | Driver logic, written against its library seam; gives the registry `ENTRY_POINT` | driver task |
| `drivers/<name>/library.rs` | private | Library seam: the safe trait that represents the native library | driver task |
| `drivers/<name>/ffi.rs` or `ffi/` | private | `extern` declarations and the real implementation of the seam. The **only** place for `unsafe` | driver task |
| `drivers/<name>/mock.rs` | private, `#[cfg(test)]` | Mock implementation of the seam | driver task |
| `drivers/airspy/` | private | [Airspy driver](#airspy-driver): `mod.rs` (Discovery, Connect, open units, error mapping, entry point), `library.rs` (seam), `ffi.rs` (feature only), `mock.rs` and `tests.rs` (tests only), `model.rs`, `capabilities.rs`, `device.rs`, `stream.rs` | 041 |
| `drivers/rtlsdr/` | private | [RTL-SDR driver](#rtl-sdr-driver): the same files as the Airspy driver | 040 |
| `drivers/soapysdr/` | private | [SoapySDR driver](#soapysdr-driver): `mod.rs` (Discovery, Connect, open units, entry point), `library.rs` (seam), `ffi.rs` (feature only), `mock.rs` and `tests.rs` (tests only), `identity.rs`, `capabilities.rs`, `device.rs`, `stream.rs` | 161 |
| `drivers/rtltcp/` | private | [rtl_tcp driver](#rtl_tcp-driver): `mod.rs` (remote Connect, open-source guard, descriptor, entry point), `protocol.rs` (greeting, commands, tuner codes), `capabilities.rs`, `device.rs`, `tests.rs` (tests only). Feature only | 281 |
| `drivers/spyserver/` | private | [SpyServer driver](#spyserver-driver): `mod.rs` (remote Connect and handshake, open-source guard, descriptor, entry point), `protocol.rs` (commands, header, `DEVICE_INFO`, `CLIENT_SYNC`), `capabilities.rs`, `sink.rs` (reader-thread side: framing, gaps, hand-over, `PING`), `device.rs`, `tests.rs` (tests only). Feature only | 282 |
| `drivers/ring.rs` | private | The bounded single-producer, single-consumer ring of pool blocks between a library callback and its reader, shared by the Airspy, RTL-SDR and SoapySDR drivers and the network transport (`push_with` fills a block in place, 279) | 041, moved here by 040 |
| `drivers/net/` | private; re-exported as `testing::net` (feature `test-support`) | [Network transport](#network-transport): `mod.rs` (`Endpoint`, `NetLoss`), `resolve.rs` (`Resolver`), `link.rs` (`connect`, `Link`, `Connection`, `StreamSink`, reader thread), `stream.rs` (`StreamSlot`, `SampleSink`, `NetReader`, `WireSample`). Compiled with the protocol drivers' features (`driver-rtltcp`, task 281; `driver-spyserver`, task 282) and for tests | 279 |
| `drivers/simulated/` | private; control re-exported as `simulated` | [Simulated driver](#simulated-driver): `mod.rs` (bench, Discovery, Connect), `device.rs`, `stream.rs` (reader, pacing), `generator.rs`, `profiles.rs`, `faults.rs` | 046 |
| `testing/` | public, feature `test-support` | [Contract suite](#contract-suite) shared by every driver: `contract_suite.rs` (046); `campaign/`, the [hardware campaign](#hardware-campaign) runner and its result file (045); `negative_cases.rs`, the [negative cases](#negative-cases) generated from the declared capabilities (039); `net_server.rs`, the [scriptable TCP test server](#test-server) (279); `net`, the transport for the integration tests (279) | 046, 039, 279, 045 |

Driver modules: `rtlsdr`, `airspy`, `soapysdr`, `simulated`, `file`, `rtltcp`. The IQ file source of task
065 is added the same way when that task defines it. `build.rs` (crate root, task 041) passes the
`SWR_<LIB>_LIB_DIR` search directories ([linking policy](#linking-policy)).

## Build features

One feature per driver, declared in `crates/swr-sdr-hal/Cargo.toml` and forwarded unchanged by the
binary crate (`crates/app/Cargo.toml`), so `cargo build --features driver-airspy` works from the
workspace root.

| Feature | Driver | Devices | Native library |
|---|---|---|---|
| `driver-rtlsdr` | `rtlsdr` | RTL-SDR Blog V3 | librtlsdr |
| `driver-airspy` | `airspy` | Airspy, Airspy Mini (one library, one feature) | libairspy |
| `driver-soapysdr` | `soapysdr` | Devices with an installed SoapySDR module | SoapySDR |
| `driver-simulated` | `simulated` | Simulated device (no hardware) | none |
| `driver-file` | `file` | SigMF recordings and raw IQ files (playback) | none |
| `driver-rtltcp` | `rtltcp` | RTL-SDR served by `rtl_tcp` (configured remote sources) | none |
| `driver-spyserver` | `spyserver` | RTL-SDR, Airspy One and Airspy HF+ served by Airspy SpyServer (configured remote sources) | none |

Rules:

- Features are additive and never change the behavior of another driver. A build with no driver
  feature is valid. The default set is `driver-simulated`, `driver-file` and `driver-rtltcp`, in this
  crate and in the binary crate (tasks 046, 065 and 281): a default build has a device to demonstrate and
  test with and needs no native library. `driver-rtltcp` joins it (task 281's reading of ADR-034
  decision 2: pure Rust, no library) because it opens nothing until the administrator writes a source in
  `sdr.remoteSources`, which is empty by default (rule NET-9). The simulated device is always flagged and named as simulated.
- `test-support` (not a driver feature) compiles the `testing` module. Only this crate's
  `[dev-dependencies]` enable it, so it never reaches the binary; a later crate that runs the
  suite (for example `swr-device`) enables it in its own `[dev-dependencies]`.
- A driver with a native library compiles its module also for this crate's own tests
  (`cfg(any(feature = "driver-<name>", test))`), so its logic is tested against the mock without the
  library; its `ffi` module is compiled **only** with the feature. The simulated driver is pure Rust
  and compiled only with its feature.
- `tests/structure.rs` checks that the `driver-*` features of the manifest are exactly those of the
  registry. CI runs the default build (simulated driver included) and an `--all-features` clippy
  of this crate and the binary and test run of this crate (on Windows without `driver-soapysdr`) ([ci.md](../development/ci.md)).

## Driver registry

`registry.rs`. Plain data plus `cfg!(feature = …)` flags: it opens no device, loads no library and
does no I/O. There is no dynamic loading of drivers.

| Item | Meaning |
|---|---|
| `DriverId` | `RtlSdr`, `Airspy`, `SoapySdr`, `Simulated`, `File`, `RtlTcp`; `ALL` in registry order; `as_str()` / `parse()` with the stable identifiers `rtlsdr`, `airspy`, `soapysdr`, `simulated`, `file`, `rtltcp` (the protocol name of `sdr.remoteSources`) |
| `DriverInfo` | Static description: identifier, display name, devices covered, feature, native library (`None` for a pure Rust driver), `discovery_while_streaming` (Discovery may run while one of its units streams; `true` for the simulated driver, the file source and `rtltcp`, which touch no USB device, until each native driver task verifies its library) and `alternative` (an alternative path to units of native drivers; `SoapySDR` only). No numeric device specification |
| `DriverEntry` | A driver as seen by this binary: `is_compiled()`, `state()`, `entry_point()` (always the **validated** entry point, [capability detection](#validation-layer)) |
| `known_drivers()` | Every known driver, compiled or not; never filtered |
| `find(id)` | One driver by identifier, or `sdr.unknown_driver` |

State of a driver (`DriverEntry::state`), which says nothing about connected devices:

| Compiled | Entry point | State | `entry_point()` |
|---|---|---|---|
| no | — | `Unsupported` | `sdr.driver_not_compiled` |
| yes | none | `Not Implemented` | `sdr.driver_not_implemented` |
| yes | provided | `Available` | the entry point |

Each driver module gives the registry exactly one item, `ENTRY_POINT: Option<DriverEntryPoint>`
(Discovery and Connect of its devices), built with `DriverEntryPoint::new(discover, connect)` in
`contract/`. Enumeration across drivers is done by the device manager ([swr-device.md](swr-device.md), task 037), the only caller of Discovery. Today the simulated driver, the file source, the rtl_tcp and SpyServer drivers (remote entry points, `new_remote`) and, with their features, the Airspy and RTL-SDR drivers provide one.

## FFI isolation rules

Normative for every driver. `tests/structure.rs` enforces rule 1 and the `// SAFETY:` comment of
rule 2 on every source file of the crate.

1. **Place.** `extern` blocks, `#[link]`, `#[link_name]`, `#[no_mangle]`, `#[export_name]` and
   `unsafe` (blocks, functions, implementations) appear only in `src/drivers/<name>/ffi.rs` or
   `src/drivers/<name>/ffi/`. The workspace lint denies `unsafe_code`; the `ffi` module alone opts
   out with a module-level `#![allow(unsafe_code)]`.
2. **Justification.** Every `unsafe` block, function or implementation has a `// SAFETY:` comment,
   within the three lines above it, stating the invariant that makes it sound, and a test that
   exercises it ([standards.md](../development/standards.md#unsafe)).
3. **Library seam.** Driver logic is written against a safe internal trait in
   `drivers/<name>/library.rs` that represents the native library (the calls the driver uses, with
   Rust types). `ffi` holds the real implementation, compiled only with the feature; `mock.rs`
   holds a mock, compiled only for tests, that lets the logic (state, ranges, error mapping, stream
   lifecycle, loss accounting) be tested without the library and without hardware.
4. **Nothing native crosses the boundary.** No raw pointer, library handle, library error code or
   C string leaves `ffi`. Handles are wrapped in owning types that are neither `Clone` nor `Copy`;
   library return codes are mapped to the module error type inside the driver; text from the
   library is copied into owned Rust strings, bounded in length.
5. **Release by ownership.** Every resource the library hands out is released by the `Drop` of its
   owner, on every path: success, error, early return, panic and a failed open (a half-opened device
   is closed before the error is returned). No explicit `close` call is required for correctness.
6. **Callbacks.** A native callback (libairspy, librtlsdr asynchronous mode) is the acquisition
   context ([threading.md](../architecture/threading.md#thread-map)). It never unwinds into C (the
   body runs inside `std::panic::catch_unwind`; a panic sets a fault flag and asks the library to
   stop), never blocks, never takes a lock shared with another context, never allocates and never
   logs per block. It copies the samples into a pre-allocated bounded buffer (a pool block of
   `swr-core`) and counts what does not fit as sample loss. State shared with the callback is reached
   through a pointer whose target outlives the stream; the stream is stopped before that target is
   dropped.
7. **Thread safety.** Each device document (`docs/hardware/<device>.md`) records which library calls
   are thread-safe, from the library's documentation or source, with the version read. Where the
   library requires it, calls on one handle are serialized inside the driver; control commands never
   take a lock the acquisition context holds ([threading.md](../architecture/threading.md#communication-between-contexts)).
8. **Synchronous contract.** The contract is synchronous and is called from dedicated threads or the
   Tokio blocking pool; no driver depends on an asynchronous runtime.

## Binding approach

Decided once for every driver: **hand-written minimal declarations**.

- Each `ffi` module declares only the functions, constants and structures its driver calls,
  written from the library's public header and checked against the library version recorded in the
  device document. Header text, comments and code are not copied ([licensing.md](../compliance/licensing.md)).
- Not adopted: a binding generator (`bindgen`), which needs `libclang` on every build host,
  including the Raspberry Pi and cross builds, and generates far more than a driver uses; and
  third-party `*-sys` crates, which would be new dependencies with their own build scripts and
  linking choices. Neither is used unless a driver task evaluates it per
  [standards.md](../development/standards.md#dependencies) and records a measured reason.
- Layout and types of declared structures are checked by a test of the driver (size and alignment
  against the header values recorded in the device document) where the library exposes structures.

## Linking policy

1. **System library, dynamic linking by default.** A driver links the library installed on the
   build machine through `#[link(name = "…")]` in its `ffi` module. Native libraries are not
   compiled from source by the build and not vendored in the repository.
2. **LGPL libraries are always linked dynamically** (libiio), so the library stays replaceable
   ([third-party.md](../compliance/third-party.md#native-libraries-linked-phase-4)). Static linking of
   any other library needs an ADR.
3. **Locating the library.** The linker's default search path is used. Where it is not enough (Windows,
   a library outside the default path, a cross build sysroot) the variable `SWR_<LIB>_LIB_DIR`
   (`SWR_RTLSDR_LIB_DIR`, `SWR_AIRSPY_LIB_DIR`, `SWR_IIO_LIB_DIR`, `SWR_SOAPYSDR_LIB_DIR`) names the
   directory; `crates/swr-sdr-hal/build.rs` (created by task 041; each driver that links a library adds
   its line) passes it as a native search path only when the driver's feature is enabled. The run
   scripts set it to the directory where they installed the library ([../development/setup.md](../development/setup.md)). No `pkg-config`
   dependency is added by default.
4. **Per platform.** Linux x86_64 and ARM64: the distribution's development package of the library.
   Windows x86_64: the import library and DLL of the library's Windows distribution, named by
   `SWR_<LIB>_LIB_DIR`; the DLL is installed next to the executable by the packaging (task 139).
   The exact package names, versions and Windows source are recorded, with date, by each driver task.
5. **Consequence.** A binary built with a driver feature needs that library at run time; without it
   the process does not start. Packages therefore depend on, or ship, the libraries of the features
   they enable. A binary without a driver feature needs no SDR library.
6. **Where it is recorded.** Per driver: the device document (`docs/hardware/<device>.md`: library,
   version, package per platform, linking mode, test record). Licenses and distribution obligations:
   [third-party.md](../compliance/third-party.md#native-libraries-linked-phase-4). Build commands:
   [build.md](../development/build.md#feature-flags).

## Device contract

Task 036. **Contract version 1.3** (`contract::CONTRACT_VERSION`), `src/contract/`. Version 1.3 (task
282, ADR-034 decision 5): `DeviceStatus::read_only`, `true` while another client controls a remote
receiver (every setting command then refused with `sdr.read_only`), `false` for every local unit; a
crate that builds a `DeviceStatus` (test doubles) sets it. Version 1.2
(task 279, compatible addition, [ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md)
decision 2): `contract/remote.rs` with `RemoteEndpoint` and `RemoteEndpoint::descriptor()` (built
without I/O: manufacturer and model empty until connected, no serial, path `<host>:<port>` with an IPv6
literal in brackets, not simulated), `DriverEntryPoint::new_remote(connect_remote)`, `is_remote()` and
`connect_remote(&endpoint)`, validated like `connect`; a remote entry point's Discovery returns nothing
and its `connect(&descriptor)` is `DeviceNotFound`, and `connect_remote` of a local entry point is
`DeviceNotFound`. Consumers surveyed: `swr-device` (unchanged until task 280 calls `connect_remote` for
the configured sources, the only new caller), the existing drivers (unchanged: none builds a remote entry
point), the contract suite and the test stubs (unchanged; `tests/contract_stub.rs` checks the version);
the new error codes reach the API and the interface as any `sdr.*` code (their texts: task 283). Version 1.1
(task 039, compatible addition): `Device::capabilities_for` (provided method),
`DriverEntryPoint::validated` and `is_validated`, `TemperatureSampler`, the items of
`contract/validation.rs`. Consumers surveyed: `swr-device` (takes the registry entry point, now
validated; no change needed), the simulated driver (overrides `capabilities_for`), the contract suite
and the test stubs (default method). A public trait of
this crate is a stable contract ([standards.md](../development/standards.md#contracts)): the major
version changes with any incompatible change of a trait or type of `contract/`, the minor with a
compatible addition; every change updates this section and surveys the consumers (`swr-device`,
the drivers, the [contract suite](#contract-suite)).

### Operations

The 15 operations of [../requirements/sdr-hal.md](../requirements/sdr-hal.md#standardized-interface).
The traits are synchronous and object-safe: every driver is handled through `Box<dyn Device>`, with
one dynamic call per block and none per sample. Reception only: there is no transmit operation.
`contract::Operation` names them in errors and logs.

| Operation | Where | Semantics |
|---|---|---|
| Discovery | `DriverEntryPoint::discover()` | Units the driver sees now, as `DeviceDescriptor` (driver, manufacturer, model, serial when the unit has one, connection path, simulated flag). Opens nothing and leaves nothing open |
| Connect | `DriverEntryPoint::connect(&descriptor)` | Opens the unit exclusively; `Box<dyn Device>`. `DeviceNotFound`, `DeviceBusy`, `PermissionDenied`, `DriverUnavailable` |
| Disconnect | `Device::disconnect` | Stops a running stream and releases the unit. Idempotent, also after the unit was lost |
| Configure | `Device::configure(&DeviceSettings)` | A complete settings set, validated as a whole against the capabilities before anything is applied; returns the settings actually applied |
| SetFrequency, SetSampleRate, SetBandwidth, SetGain, SetAGC, SetBiasTee | `Device::set_*` | Each returns the value actually applied (resolution of the unit). Gain: overall, named stages (listed stages change, the others keep their level; the applied value lists every stage) or a preset. Bandwidth `None` lets the driver choose |
| StartStream | `Device::start_stream` | Starts the stream in the configured format and yields its single `StreamReader`. `InvalidState` when not configured, closed or already streaming |
| StopStream | `Device::stop_stream` | Stops the stream; the reader then returns `StreamError::Stopped`. Nothing to do when no stream runs |
| ReadSamples | `StreamReader::read(SampleBuffer, timeout)` | Blocks up to the timeout, writes up to `buffer.len()` samples at the start of a caller-provided buffer and returns `ReadInfo`: sample count, sequence (from 0, one per read), discontinuity flag, samples lost when known, receive time when known. Never allocates |
| GetCapabilities | `Device::capabilities` | The capabilities at their current revision. `Device::capabilities_for(&settings)` gives the capabilities that apply to a complete set (default: the current ones), against which Configure is validated |
| GetDeviceStatus | `Device::status` | A snapshot of the status |

Common rules of the setters and `configure`: a value outside the capabilities is refused with
`OutOfRange` (carrying the accepted values) and nothing changes; a feature the unit lacks is
`Unsupported` (switching off an absent Bias-T included); a change not listed in
`Capabilities::streaming_changes` is refused with `InvalidState` while a stream runs. The HAL enforces
these rules for every driver before a command reaches it ([capability detection](#capability-detection)).
`streaming_changes.gain`, `.agc` and `.bias_tee` also decide whether the station lets that setting change while a
pipeline reads the device ([ADR-029](../architecture/decisions/ADR-029-live-gain-of-a-pipeline-owned-device.md), task 262): a driver's declaration is therefore a
promise that the change neither stops nor corrupts the stream.

### Types

| Type | Content |
|---|---|
| Units (`units.rs`) | `Hertz(u64)` (frequency, bandwidth), `SamplesPerSecond(u64)`, `Decibels(f32)`, `Celsius(f32)`. An unknown value is `None`, never zero |
| `ValueRange<T>`, `ValueSet<T>` | Closed range, continuous or stepped from `min`; a set is a list of ranges or a discrete list. `contains`, `min`, `max`, `is_empty`. Decibel steps tolerate 1 mdB of `f32` rounding |
| `DeviceSettings` | Frequency, sample rate, bandwidth (optional), `GainMode` (`Overall`, `Stages(Vec<StageGain>)`, `Preset { name, index }`), `AgcSetting` (`Off`, `Mode(name)`), Bias-T, stream `SampleFormat`, device-specific `DeviceSetting`s. Command of `configure` and applied value of the status |
| `Capabilities` | `revision` (starts at 1, incremented when capabilities change after a setting), frequencies, sample rates, bandwidths (`None`: not settable), `GainModel` (named stages with a `GainScale` in decibels or as an index 0..max, overall range, presets), AGC modes (empty: no AGC), `BiasTeeSupport` (`Unsupported`, or `Supported` with readback, voltage, maximum current and limitations), temperature sensor, `StreamFormat`s (format and resolution bits; the first is preferred), `StreamingChanges`, `SettingDescriptor`s |
| `SettingDescriptor` | Device-specific setting: key, label, `SettingKind` (`Bool`, `Integer { min, max, step }`, `Float { min, max }`, `Choice(list)`), default; `accepts(value)`. Everything particular to a model goes here, never into the contract |
| `TemperatureSampler` | Rate limit of a temperature sensor in `GetDeviceStatus`: read at most once per `TEMPERATURE_INTERVAL` (2 s), the reading keeps its time; a failed read gives `None` |
| `DeviceStatus` | `ConnectionState` (`Connected`, `Closed`, `Lost`), `StreamState`, applied settings (`None` before the first `configure`), capabilities revision, sample loss counters (`LossCounter`: origin `ReportedByLibrary`, `DetectedByDriver` or `NotObservable`, events and samples when known), temperature reading when available, Bias-T state with origin (`ReadBack`, `LastCommanded`; `None` without Bias-T), last error, `read_only` (1.3) |
| `SampleBuffer` | `Cu8`, `Cs16` or `Cf32` mutable slice; `From` each slice type. A buffer of another format than the stream is `StreamError::FormatMismatch` |
| `StreamError` | `Timeout` (retry), `FormatMismatch`, `EmptyBuffer` (caller errors, nothing read), `Stopped`, `Disconnected`, `Fault` (the reader is finished). `Copy`, allocation-free; converts into `SdrHalError` outside the acquisition context |

Contract types carry no HTTP or JSON concern; the API maps them to its own messages (task 159, [swr-api.md](swr-api.md#sdr-device-control)).

### Sample formats

Each stream declares exactly one `swr_core::SampleFormat`; the sample types (`Cu8`, `Cs16`, `Cf32`)
are those of [swr-core](swr-core.md#sample-blocks-and-block-pool), and the allocation-free
conversion into the canonical processing format `cf32` is in [swr-dsp](swr-dsp.md#format-conversion)
(task 057), so `swr-dsp` uses them without `swr-sdr-hal`. Native formats of the supported
libraries, read on 2026-11-11:

| Library | Native formats | Source |
|---|---|---|
| libairspy 1.0.12 | `AIRSPY_SAMPLE_FLOAT32_IQ` (`cf32`), `AIRSPY_SAMPLE_INT16_IQ` (`cs16`), real variants and `AIRSPY_SAMPLE_RAW`; 12-bit packing by `airspy_set_packing` | `libairspy/src/airspy.h`, airspyone_host repository |
| SoapySDR | `CF32`, `CS16`, `CU8`, `CS8`, `CS12`, `CU12` and others; the driver requests only formats the module lists: `CF32`, `CS16`, `CU8`, or `CS8` when it lists none of these | `include/SoapySDR/Formats.h`, SoapySDR repository |
| librtlsdr | Byte buffers (`unsigned char *` in the asynchronous callback): interleaved 8-bit I/Q, offset binary (`cu8`) | `include/rtl-sdr.h`, osmocom rtl-sdr repository. The header gives the element type only; the I/Q layout and offset are confirmed by task 040 against the library source and a real unit |
| libiio (PlutoSDR, AD9361) | 12-bit converter delivered in 16-bit signed words (`cs16`) | Analog Devices AD9361 driver page (12-bit ADC). The `scan_elements` type (`le:S12/16`) is confirmed by task 042 on a real unit |

Not enumerated: real-only formats (no supported receiver needs them), 8-bit signed `cs8` (no
priority device delivers it; the SoapySDR driver widens it to `cs16` for a module that offers nothing else) and 12-bit packed: libairspy unpacks before its
callback for the IQ types, so packing is only a transport setting of the Airspy driver (device setting
`packing`, task 041) and no packed format reaches the contract.

### Concurrency rules

- Control operations take `&mut self`: one caller at a time, serialized per device by
  `swr-device`. `Device` is `Send`, so it may be driven from any control thread (dedicated thread or
  the Tokio blocking pool; [threading.md](../architecture/threading.md#communication-between-contexts)).
- The `StreamReader` is `Send` and owned by the acquisition context, used at the same time as the
  control operations. The driver makes this safe without a lock the reader waits on (atomics or the
  thread safety of the library, recorded per device).
- `read` never allocates and never creates an allocating error: `StreamError` is `Copy`.
- Drop releases the resource: dropping the reader stops the stream (as `stop_stream`); dropping the
  device stops the stream and releases the unit (as `disconnect`), after which a remaining reader
  returns `Stopped`.

## Capability detection

Task 039. Requirement: each device reports its actual capabilities, and support for a nonexistent
feature is not simulated ([../requirements/sdr-hal.md](../requirements/sdr-hal.md)). The rule is
implemented once, in the HAL, so that no driver, API or screen repeats or guesses it.

### Detection flow

1. At Connect the driver reads the capabilities from the unit or its library
   ([how a driver reports capabilities](#how-a-driver-reports-capabilities)). They belong to the
   connected unit (variant, tuner, firmware), never to the driver or the model name.
2. The driver keeps them: `Device::capabilities` returns a reference and makes no library call. When
   a setting changes them (bandwidths after the sample rate), the driver replaces them and increments
   `revision`; the status carries the same revision.
3. The validated entry point runs the [sanity check](#sanity-check) on the set before handing the
   device out.
4. `swr-device` forwards them (`ConnectionManager::capabilities`) and publishes
   `ConnectionEvent::CapabilitiesChanged` when they change ([swr-device.md](swr-device.md#events-1)).

Items: frequency ranges, sample rates, bandwidths, gain stages (names, scales, steps), overall gain,
presets, AGC modes, Bias-T, temperature sensor, stream formats, settings changeable while streaming,
device-specific settings. An absent item is represented as absent (empty, `None`, `Unsupported`,
`false`); nothing has a default value.

### Validation layer

`DriverEntryPoint::validated()` makes Connect wrap the device of the driver in `ValidatedDevice`
(`contract/validation.rs`). `DriverEntry::entry_point()` returns only validated entry points, and so
does `simulated::entry_point()`; `DriverEntryPoint::new` gives the driver's own entry point, which a
driver module hands to the registry. Every command that changes a setting is checked by
`validate(command, capabilities, stream state)`, a pure function, before it reaches the driver:

| Situation | Error | Carries |
|---|---|---|
| Feature absent: an AGC mode without AGC, SetBiasTee (on or off) without Bias-T, SetBandwidth (also `None`) without bandwidth setting, a gain mode the model lacks, a device setting on a unit without any, Configure asking for any of these | `sdr.unsupported` | operation, feature |
| Value outside the declared ranges or lists; unknown stage, preset, AGC mode or setting key; a value of the wrong kind | `sdr.out_of_range` | operation, setting, the accepted values (`AcceptedValues`: the set, the scale, the names, the formats or the descriptor) |
| A change not listed in `streaming_changes` while a stream runs; Configure while streaming | `sdr.invalid_state` | operation, reason |

- Order: absent feature, then value, then stream state. The stream state is asked of the driver
  (`status().stream`) only for a command that is not allowed while streaming.
- Discrete settings (lists, stepped ranges, indexes, choices) are accepted only exactly; nothing is
  rounded silently. A continuous range accepts every value inside it; the driver returns the value
  the hardware applied (quantized) and the status shows it. A `NaN` gain is outside every range.
- Configure is validated as a whole against `capabilities_for(&settings)` before anything is applied;
  a single refused value leaves the device unchanged.
- StartStream, StopStream, Disconnect and the read-only operations are delegated. The reader is the
  driver's own: no check, no allocation and no lock on the sample path.
- The status is cleaned of values the unit cannot have: no temperature without a sensor, no Bias-T
  state without a Bias-T.
- `swr-device` passes the errors on unchanged and duplicates no validation. A driver may still check
  (the simulated driver uses the same `check_*` functions); the check of the HAL runs first.

### No defaults for missing information

An absent capability is `Unsupported`; an unavailable status value is `None`; the temperature is never
estimated. A driver that cannot read a value reports it absent, never zero or a typical figure.

### Temperature

Reported only when `temperature_sensor` is true. The driver reads the sensor in `status()`, on the
control side and never on the acquisition context, through a `TemperatureSampler` (at most once per
2 s; the reading keeps the time it was taken). Without a sensor the status has no temperature and the
interface shows `Unsupported` ([../frontend/navigation.md](../frontend/navigation.md#standard-states)).
The temperature of the host is task 032.

### Sanity check

`check_capabilities` lists the problems of a set: revision below 1; an empty frequency, rate,
bandwidth or gain set; an inverted (`min > max`) or unordered (`NaN`) range; no stream format or a
format listed twice; empty or repeated stage, preset, AGC mode or setting names; a device setting with
malformed accepted values (`min > max`, step below 1, non-finite bounds, no choice) or refusing its own
default. A malformed set fails Connect of the validated entry point with `sdr.library_error`, code
`malformed_capabilities` (`MALFORMED_CAPABILITIES_CODE`), the problems in the detail; the unit is
disconnected first. The contract suite runs the same check (`capabilities`).

### How a driver reports capabilities

Normative for tasks 040–043 and 161.

1. **Query first.** Everything the library can report is read from the unit at Connect: the tuner
   type and its gain table (librtlsdr), the sample rates the unit lists (libairspy), the ranges in
   the `*_available` attributes (libiio), the ranges, gains and sensors (SoapySDR), and the firmware
   or board identifiers that select a variant. The driver task records the calls used in the device
   document.
2. **Tabulate only the rest.** A value the library cannot report (the tunable range of a tuner, the
   presence of a Bias-T on a board, a sensor without a query) may come from a static table in the
   driver, keyed by what was read from the unit (tuner type, board identifier, firmware), never by
   the model name alone. Each tabulated value is listed in the device document
   (`docs/hardware/<device>.md`) with its source (datasheet, library source file, measurement) and
   the date it was read.
3. **Unit, not driver.** Two units of one driver may have different capabilities; the driver builds
   the set for each connected unit.
4. **Absent when unknown.** A capability that is neither reported nor documented is declared absent.
   For the Bias-T this means `Unsupported`, and `readback` is true only when the library reads the unit.
   The limits (`voltage_mv`, `max_current_ma`, `limitations`) come from the hardware document with their
   source; a limit that is not documented stays empty. The unit is opened with its Bias-T **off**, and the
   driver records in its device document how it verified that. The policy that decides when the Bias-T may be
   switched is not the driver's: [swr-device.md](swr-device.md#bias-t-policy).
5. **Revision.** A setting that changes the capabilities replaces them and increments `revision`;
   `capabilities_for` returns the set that a complete settings set produces, so that Configure is
   validated against it.
6. **Ranges as the hardware applies them.** A setting the hardware quantizes is declared as a
   continuous range and the applied value is returned; a setting with a fixed list is declared as a
   list or a stepped range, so that a value between steps is refused.
7. **Temperature** through `TemperatureSampler`, only with a real sensor.
8. **Test.** The driver's contract suite entry passes, negative cases included; its hardware test
   (`hw_`) compares the reported capabilities with the unit.

## Simulated driver

Task 046. `src/drivers/simulated/`, feature `driver-simulated` (default set), pure Rust, no `ffi`
module. A test and demonstration device: every value it produces is simulated data.

### Units and identity

A process-wide **bench** holds the simulated units; Discovery lists them, Connect opens one
exclusively (a second Connect while it is open is `sdr.device_busy`; dropping or disconnecting the
device frees it). The bench starts with one unit, `demo` (full profile, real time, two tones near
137 MHz over a -60 dBFS noise floor). The test control, re-exported as `swr_sdr_hal::simulated`,
places more: `install(SimulatedUnit { id, profile, signal, pacing })` returns the unit's descriptor
and fault control (`None` for an invalid or repeated identifier); `uninstall`, `faults` and
`entry_point` complete it. This control is not part of the device contract. The device manager lists
simulated units only when `sdr.simulatedDevicesEnabled` is on ([swr-device.md](swr-device.md)).

The Bias-T output of a unit is readable with `FaultControl::bias_tee_output()` (task 044): it follows the
Bias-T of the last settings the unit applied, starts off, and stays as it was when the device is released or
lost, as the output of a real unit does, so that tests can check what the manager commanded. It is a bench
reading, not part of the contract.

Every descriptor has `simulated: true`, manufacturer `SatWebReceiver (simulated)`, model
`Simulated SDR, <profile> profile`, serial `SIM-<id>` and path `simulated:<id>`. It imitates no real
model; the flag reaches the API (tasks 204 and 159) and the interface through task 160.

### Profiles

| | `Full` | `Minimal` |
|---|---|---|
| Frequencies | 1 MHz – 6 GHz, continuous; tuned to the nearest 10 Hz (a quantized setting: the applied value is returned) | 24 MHz – 1.7 GHz, continuous, tuned exactly |
| Sample rates | 250 kS/s – 10 MS/s, continuous | 250 k, 1 M, 2 MS/s (list) |
| Bandwidth | 200 kHz up to the sample rate; the range follows the rate, so a rate change raises the capability revision. `None` chooses 80 % of the rate | not settable |
| Gain | overall 0–45 dB (0.5 dB steps); stages `lna` 0–30 dB (1 dB) and `vga` index 0–15 (1 dB per step); preset `linearity` 0–21 (2 dB per index) | stage `tuner`: 0, 10, 20, 30, 40 dB |
| AGC | `auto` (generator gain 0 dB) | none |
| Bias-T | supported, read-back, limitation "Simulated: no power is delivered." | unsupported |
| Temperature | simulated reading (38 °C idle, 43 °C streaming), read at most once per 2 s | none |
| Formats | `cf32` (preferred), `cs16`, `cu8` | `cu8` |
| Changes while streaming | frequency, bandwidth, gain, AGC, Bias-T (not the sample rate) | frequency only |
| Device settings | `ppm` integer -100..100 (shifts the tuned frequency), `noise` bool (noise floor on/off) | none |

Every setter returns the value applied and validates against the declared capabilities first, with the
`check_*` functions of [capability detection](#validation-layer) (`OutOfRange`, `Unsupported`,
`InvalidState` as in the [contract rules](#operations)); `configure` validates the whole set against
`capabilities_for` (bandwidths at the requested rate) before applying anything.

### Signal generator

`generator.rs`, written in the project (no dependency). Complex tones at absolute radio frequencies
from phase-accumulator oscillators, a Gaussian noise floor from a seeded `SplitMix64` source
(Box–Muller) and an optional sawtooth sweep of every tone (`Sweep { span, period }`). Levels are
dBFS at a gain of 0 dB; the gain of the device (overall, sum of stages, or preset) adds to every
level, and each component is clipped at full scale, so an excessive gain clips. A tone is present
only inside the passband `(-rate/2, +rate/2)` around the tuned frequency, so tuning moves it or
removes it. The same seed and settings give the same samples whatever the block sizes. Output is
converted into the stream format (`cu8` offset binary `x·127.5 + 127.5`, `cs16` `x·32768`, both
rounded and saturated). Blocks are written into the caller's buffer: no allocation and no logging
per block.

### Pacing

- `RealTime`: samples become available at the configured rate by the monotonic clock; a read waits
  until it can fill its buffer or its timeout elapses, then returns what is available (`Timeout`
  if nothing). Nothing is buffered: samples not taken beyond a window of half a second (at least
  65 536 samples) are counted as lost on the next read (`discontinuity`, `samples_lost`, status
  counter `DetectedByDriver`), so memory never grows when the reader stops reading.
- `Unpaced`: every read fills its whole buffer at once (tests).

Settings changed while streaming reach the reader through atomics, read once per block; the reader
takes no lock the control side holds.

### Fault injection

`FaultControl` of a unit (`InstalledUnit::faults()`), outside the contract:

| Fault | Effect |
|---|---|
| `set_busy_on_open(true)` | Connect fails with `sdr.device_busy` |
| `set_permission_denied(true)` | Connect fails with `sdr.permission_denied` |
| `set_open_delay(d)` | Connect takes at least `d` (slow open) |
| `disconnect()` | The reader returns `StreamError::Disconnected`; the status is `Lost`, stream stopped, last error `sdr.device_disconnected`; operations fail with it; `disconnect()` of the device still succeeds. The next Connect finds the unit plugged in again |
| `set_read_timeout(true)` | Every read waits its whole timeout and returns `Timeout` (recoverable) |
| `lose_samples(n)` | The next read reports `n` samples lost (discontinuity, status counter) |
| `clear()` | Removes every fault |

## IQ file source

Task 065. `src/drivers/file/` (`mod.rs` entry point and configuration, `catalog.rs` what can be played,
`device.rs`, `stream.rs`), feature `driver-file` (default set), pure Rust, no native library. It plays
IQ recordings through the [device contract](#device-contract), so a recording enters the reception path
exactly where a receiver does ([data-flow.md](../architecture/data-flow.md#reproducibility)): acquisition,
backpressure, pipelines and recording see a device.

| Item | Meaning |
|---|---|
| `file::configure(FileSources)` | Process-wide, by the composition root at startup (tests: their own directories): `directories` (allowed directories, whose SigMF recordings are listed), `raw` (`RawFile { name, path, format, sample_rate, frequency_hz }`), `metadata` (a `MetadataReader` that turns a `.sigmf-meta` into a `SigmfSummary`: the HAL depends on `swr-core` only, so the JSON is read by `swr_dsp::recording::read_metadata`, injected) |
| `file::entry_point()` | The validated entry point (tests, contract suite) |
| `PACING_KEY` (`pacing`: `real_time` default, or `fast`) and `LOOP_KEY` (`loop`, default `false`) | The two device settings of a file |
| `StreamReader::paced_by_consumers()` | `true` for a file in `fast` pacing ([contract](#device-contract): provided method, `false` for every receiver) |
| `StreamError::EndOfStream` | The file delivered its last sample (without `loop`): final, not a loss of the device |

- **Identity.** One device per playable file: driver `file`, manufacturer `SatWebReceiver (IQ file)`,
  model `SigMF recording, <format>` or `Raw IQ file, <format>`, serial and path `file:<name>` (the
  recording's base name, or the raw file's name), `simulated: false`. Device identifier
  `file:sn:<name>`. A file is open once at a time (`DeviceBusy`).
- **What is listed.** The `.sigmf-meta` files of each allowed directory (sorted, at most 256 per
  directory) whose `.sigmf-data` exists and whose metadata gives a known datatype (`cu8`, `ci16_le`,
  `cf32_le`) and a sample rate; then the raw files. A repeated name keeps the first.
- **Confinement.** Every data file is canonicalized and must lie strictly inside an allowed directory
  (canonical too), so `..` components and links cannot lead out; a raw file outside is not listed, and a
  descriptor naming an unlisted file cannot be connected (the raw files come from `sdr.playbackFiles`, task 198, [configuration](../operations/configuration.md#raw-playback-files)) ([security baseline](../security/baseline.md)).
  Names are letters, digits, `.`, `_`, `-` only.
- **Capabilities.** One frequency (the first capture's, or the configured one), one sample rate, one
  format: the file's; no bandwidth, no gain stage, no AGC, no Bias-T (`Unsupported`), no temperature;
  nothing changes while streaming. `Configure` accepts exactly these values (`GainMode::Stages([])`,
  AGC off).
- **Pacing.** `real_time`: the samples are released at the recorded rate by the monotonic clock, each
  read stamped with the time of its first sample. `fast`: every read is served at once; the reader
  reports `paced_by_consumers`, so the acquisition stage waits for room in the processing and recording
  queues instead of dropping ([swr-device](swr-device.md#acquisition)) — the only producer that waits.
- **Losses of the recording.** Each `swr:sample-loss` annotation becomes a discontinuity on the read
  that starts at its sample (reads are cut there); at most 10 000 markers.
- **End and loop.** At the end the reader returns `EndOfStream` (the device manager stops the stream,
  keeps the device connected and publishes `StreamEnded`); with `loop` it starts again at the first
  sample with a discontinuity.
- **Reads.** The file is read through a 256 KiB chunk allocated when the stream starts; reads allocate
  nothing; samples are little-endian; a trailing partial sample is ignored.

## Airspy driver

Tasks 041 (shared driver, Airspy R0/R2) and 042 (Airspy Mini). `src/drivers/airspy/`, feature
`driver-airspy`, over libairspy. Device facts, sources,
thread safety of the library, error table and real-hardware record:
[../hardware/airspy.md](../hardware/airspy.md).

- **Seam.** `library.rs`: `AirspyLibrary` (list, open) and `AirspyUnit` (the calls on an open unit,
  `start_rx` with a `TransferSink`, `stop_rx`, `is_streaming`, a `StreamProbe`); library codes as
  `LibCode`, failures as `LibError { call, code }`. `ffi.rs` implements it over the library (the only
  `unsafe` of the driver); `mock.rs` scripts unit replies, failures, unplugging and a stream thread.
- **Driver.** `Driver<L>` keeps the units open in this process (a second Connect is `DeviceBusy`;
  Discovery reports them without reopening). Connect opens by serial, reads the identification and the
  rates, switches the RF bias and both AGC switches off and every stage to 0, then builds the
  capabilities; any failure closes the unit first.
- **Model.** Recognized from the board identifier and the firmware string (`model.rs`): Airspy R0/R2
  (`AirSpy NOS…`, task 041) and Airspy Mini (`AirSpy MINI…`, task 042); any other unit of the library
  is listed as reported, without a compatibility claim, and with no Bias-T declared. The model name
  selects only documented facts (frequency range, Bias-T); rates always come from the unit.
- **Firmware limitations.** `Identity::firmware_limitations` lists the library functions the unit's
  firmware lacks, with the reason (today: `packing` below v1.0.0-rc6). Such a function is left out of
  the capabilities, is never called, and a command that uses it is `Unsupported` with its key.
- **Stream.** `stream.rs`: callback, `BlockPool` blocks in the shared ring (`drivers/ring.rs`),
  `AirspyReader`; two loss counters (`ReportedByLibrary`, `DetectedByDriver`); a library that stops on
  its own ends the reader with `Disconnected` (probe of `airspy_is_streaming`, revoked before stop and
  close).

## RTL-SDR driver

Task 040. `src/drivers/rtlsdr/`, feature `driver-rtlsdr`, over librtlsdr in its RTL-SDR Blog variant
(release V1.4.0). Library facts and variant, thread safety, error table and real-hardware record:
[../hardware/rtl-sdr.md](../hardware/rtl-sdr.md).

- **Seam.** `library.rs`: `RtlLibrary` (count, strings by index, open) and `RtlUnit` (the calls on an
  open unit, `start_rx` with a `TransferSink`, `stop_rx`, `is_streaming`, a `StreamProbe`); library
  values as `LibCode`, failures as `LibError { call, code }`. `ffi.rs` implements it over the library
  (the only `unsafe` of the driver) and owns the stream thread `swr-rtlsdr-rx`, which runs the blocking
  `rtlsdr_read_async`; `mock.rs` scripts unit replies, failures, unplugging with index shifts, units
  held elsewhere (Linux and Windows forms) and a stream thread.
- **Driver.** `Driver<L>` lists units by index with their USB strings (Discovery opens no unit for
  streaming), keeps the units open in this process with their index and serial, and resolves a
  descriptor to an index by serial (the index breaks ties; the path `rtlsdr:<index>` is not stable).
  Connect opens, checks the serial again, reads the tuner, gain table and EEPROM Bias-T flag, switches
  the Bias-T, the RTL2832 AGC and the test mode off and the gain to the lowest of the table; any failure
  closes the unit first.
- **Model.** `model.rs`: the descriptor shows what the unit reports (manufacturer, product, tuner); no
  unit is named an RTL-SDR Blog V3, which reports the same as other R820T boards.
- **Capabilities.** `capabilities.rs`: built from the tuner, the gain table and the EEPROM flag, and
  from the sampling input (`direct_sampling` setting): `Device::capabilities_for` gives the
  capabilities of the input a Configure asks for, and a change of input raises the revision. Sample
  rates as the library's two resampler ranges; the applied rate is the library's.
- **Stream.** `stream.rs`: callback, `BlockPool` blocks in the shared ring, `RtlReader`; the driver's
  loss counter (`DetectedByDriver`) and the library side as `NotObservable`; a read loop that ends on
  its own ends the reader with `Disconnected`.

## SoapySDR driver

Task 161. `src/drivers/soapysdr/`, feature `driver-soapysdr` (off by default), over the C API of
SoapySDR 0.8, for devices without a native driver. Library facts, mapping of every capability, error
table and test record: [../hardware/soapysdr.md](../hardware/soapysdr.md).

- **Seam.** `library.rs`: `SoapyLibrary` (enumerate, open), `SoapyUnit` (the queries and setters of receive
  channel 0, `setup_stream`) and `SoapyStream` (`activate`, `read`, `deactivate`); library codes as
  `LibCode`, failures as `LibError { call, code, message }` with the text of the module's exception.
  `ffi.rs` implements it (the only `unsafe` of the driver) and refuses a library of another ABI;
  `mock.rs` scripts module replies, failures, unplugging and the results of `readStream`.
- **Driver.** `Driver<L>` lists what the modules enumerate (`identity.rs`) and keeps the units open in this
  process: SoapySDR would hand the same device out twice, so the second Connect is refused here. Connect
  enumerates again and opens with the complete arguments of the unit, reads the capabilities, switches every
  Bias-T setting off (also the transmit ones it does not offer) and the AGC off, and sets every gain
  element to its lowest value; any failure closes the unit.
- **Precedence.** The registry declares the driver `alternative`; `swr-device` keeps the native entry of a
  unit both report ([swr-device.md](swr-device.md#duplicates-across-drivers)).
- **Capabilities.** `capabilities.rs`: built from the replies of the module only; malformed ranges are
  dropped and what is not reported is absent.
- **Applied values.** Read back after each write. A value that differs by more than rounding and is outside
  the declared set is a failure (`invalid_reply`): the library's defaults ignore a call without an error.
- **Stream.** `stream.rs`: the thread `swr-soapysdr-rx` owned by the driver calls `readStream`, fills the
  shared ring and closes the stream when it ends. Loss reported by the library has no sample count
  (`ReportedByLibrary`, `samples` unknown); loss in the ring is counted (`DetectedByDriver`). A stream
  error, or 5 s without samples, ends the reader with `Disconnected`; any other failure with `Fault`, its
  cause in `last_error`.

## rtl_tcp driver

Task 281. `src/drivers/rtltcp/`, feature `driver-rtltcp` (default set), pure Rust over the
[network transport](#network-transport). Protocol (read from the osmocom and RTL-SDR Blog sources),
command codes, server variants, capability facts, errors and real-server record:
[../hardware/rtl-tcp.md](../hardware/rtl-tcp.md).

- **Entry point.** `DriverEntryPoint::new_remote(connect_remote)`: Discovery returns nothing, Connect by
  descriptor is `DeviceNotFound`. `connect_remote(&RemoteEndpoint)` takes the source in a process-wide
  set of open source identifiers (`sdr.device_busy` at once when already open), connects through the
  transport, reads the 12-byte greeting within the connect timeout (silence: `sdr.device_busy`; no
  `RTL0`: `sdr.protocol_error`; closure: `sdr.device_disconnected`), then starts the reader thread with a
  `StreamSlot<Cu8>` sink (64 blocks of 32 768 samples, 64 KiB reads).
- **Protocol.** `protocol.rs`: `Greeting::parse`, `Tuner` (codes 0 – 6 of `rtl-sdr.h`, any other value
  kept as `Other`), `Command::encode` (code and big-endian parameter, two's complement for the gain and
  the correction). Commands go only through `Connection::send`; nothing is read back.
- **Capabilities.** `capabilities.rs`: built from the greeting (tuner, gain count), the option
  `rtltcp.biasTeeFork` and the librtlsdr facts: the tuner's gain table when its length matches the gain
  count, otherwise a stage `tuner` with indices (command `0x0d`), or no gain; no bandwidth; Bias-T
  `Supported` with no read-back only when declared; the sampling input changes the frequency range and the
  revision, as in the RTL-SDR driver (same device-setting keys).
- **Device.** `device.rs`: Connect puts the server in a known state (test mode and RTL AGC off, manual gain
  at the lowest value or index 0, Bias-T off when declared); each operation sends its commands and keeps
  the values as applied (`LastCommanded`). A loss of the connection makes the status `Lost` with the
  loss's code as last error, and every later operation returns that code.
- **Identity.** Descriptor: manufacturer `rtl_tcp`, model `<tuner>, <count> gain values`, no serial, path
  `<host>:<port>`: the server identity of ADR-034 decision 3, as `swr-device` reads it from the descriptor.
- **Stream.** The slot's reader; two loss counters, the server side `NotObservable` and the station's ring
  `DetectedByDriver`.

## SpyServer driver

Task 282. `src/drivers/spyserver/`, feature `driver-spyserver` (default set), pure Rust over the
[network transport](#network-transport). Protocol 2.0.1700 as read from public clients, sources,
capabilities, limits, bandwidth by decimation and real-server record:
[../hardware/spyserver.md](../hardware/spyserver.md).

- **Entry point and handshake.** `DriverEntryPoint::new_remote(connect_remote)`. Connect takes the source
  in a process-wide set of open source identifiers (`sdr.device_busy` at once when already open), connects,
  sends `HELLO` (version 2.0.1700, client name `SatWebReceiver`) and reads at most 16 messages until it
  has `DEVICE_INFO` and `CLIENT_SYNC`, within the connect timeout; bodies are read through fixed buffers
  (the server's size never drives an allocation). Silence, closure or a receiver type 0 is
  `sdr.device_busy` (retried); a major version other than 2 (at most 15) on a known message type
  `sdr.protocol_version`; another protocol on the port or a malformed field `sdr.protocol_error`; a
  forced `int24` format `sdr.unsupported`. Then it sends `STREAMING_MODE` IQ only, `IQ_FORMAT` and
  `IQ_DECIMATION` (the smallest the server allows) and starts the reader thread.
- **Format.** `cs16` by default, `cu8` with the source option `spyserver.format` = `cu8`; a format the
  server forces wins (`float` read as `cf32`). One format per connection: the device is `SpyDevice<T>`
  for `Cu8`, `Cs16` or `Cf32`.
- **Capabilities.** `capabilities.rs`: frequency range of `DEVICE_INFO`; sample rates the maximum rate
  divided by 2 per stage from the minimum IQ decimation to the stage count (the pipeline picks the
  least that suits it, the driver maps it to its decimation); one gain stage `gain` with indices
  `0..=MaximumGainIndex` (none when the index is 0); no bandwidth, AGC or Bias-T (`Unsupported`: the
  protocol carries none); resolution the lesser of the server's and the format's bits; frequency and
  gain changeable while streaming, the rate not.
- **Control.** In control, `Configure` sends `IQ_DECIMATION`, `IQ_FREQUENCY` and `GAIN`, each setter its
  one setting; applied values are the last commanded. When `CLIENT_SYNC` says control is not allowed the
  device is **read-only** (ADR-034 decision 5): `status().read_only` is `true`, the applied settings are
  the server's (IQ centre and gain of the latest `CLIENT_SYNC`, the rate of this client's decimation),
  every setting command is refused with `sdr.read_only` after validation (a feature the protocol lacks
  stays `sdr.unsupported`), and the stream can start and follows the controller. A valid `Configure`
  refused in read-only mode is remembered; when a later `CLIENT_SYNC` allows control the reader thread
  writes its decimation, frequency and gain (through the transport's keep-alive slot), marks the next
  block a discontinuity, and the device leaves read-only with those settings applied (without
  remembered settings it reports the server's). `swr-device` publishes the change
  ([swr-device.md](swr-device.md)).
- **Reader side.** `sink.rs`, on the reader thread, with no allocation, lock wait or log: frames headers
  and bodies (body bounded to 1 MiB; IQ bodies only of the connection's message type and whole samples,
  otherwise `sdr.protocol_error`), hands IQ bodies to the `SampleSink`, counts a sequence-number gap as
  the lost messages times the samples of the last IQ message (`DetectedByDriver`,
  `SampleSink::note_loss`), marks a change of IQ centre a discontinuity (`note_discontinuity`), skips
  other messages, and hands `CLIENT_SYNC` to the device through a sequence-counted set of atomics.
  `PING` every 2 s; while the stream is off the silence limit is the inactivity timeout plus that
  interval; `STREAMING_ENABLED` is sent at each start and stop of the stream.
- **Identity.** Descriptor: manufacturer `SpyServer`, model the receiver type (`RTL-SDR`, `Airspy One`,
  `Airspy HF+`), serial the `DEVICE_INFO` serial in hexadecimal, path `<host>:<port>`.
- **Loss counters.** The server's sequence gaps, then the station's ring, both `DetectedByDriver`.

## Network transport

Task 279, `src/drivers/net/`, [ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md)
decisions 2 and 6. One transport for every receiver served over TCP; a network driver implements only
its protocol over it. `std::net` only, no `unsafe`, no new crate.

| Piece | Behaviour |
|---|---|
| `Endpoint` | Source key, host, port and the time limits, each a field: connect 5 s, inactivity 5 s (`RemoteEndpoint` defaults, ADR-034 decision 1), write 2 s (this task). `Endpoint::from_remote(&RemoteEndpoint)` |
| `Resolver` | An IPv4 or IPv6 literal (brackets allowed) is parsed without a thread. A name is looked up on a short-lived thread `swr-resolve`, waited for at most the connect timeout; past it the lookup is abandoned and finishes alone. At most one lookup in flight per source key: while an abandoned one runs, the next attempt fails at once with `sdr.name_unresolved`, without a thread. The lookup function is injectable (`Resolver::with_lookup`) for tests |
| `connect` | Resolution and `TcpStream::connect_timeout` over every resolved address (IPv4, IPv6, `localhost` resolving to both) within the connect timeout overall; `TCP_NODELAY`, write timeout. `ConnectionRefused` when an address refused, otherwise the last failure: `ConnectionTimeout` (also when the time ran out) or `HostUnreachable` |
| `Link` | The handshake before the stream: `read_exact(buffer, timeout)` (`NetLoss::Silent` on timeout, `Closed`, `Reset`) and `send` |
| `Link::start(sink, chunk_bytes)` | Starts the reader thread `swr-net-<n>` and returns the `Connection` |
| Reader thread | Reads into one byte buffer allocated at its start (at least 512 bytes), polling every 20 ms; after each poll, when no command is being written (it tries the write lock), it writes what `StreamSink::keepalive` returns (a keep-alive or a protocol's own commands, task 282); hands a chunk to the protocol's `StreamSink` when the buffer is full or its oldest byte waited 20 ms. Ends on end of stream (`NetLoss::Closed`), a failed read (`Reset`), no byte for the inactivity timeout (`Silent`; `Connection::set_inactivity_timeout` changes it while connected), a sink fault (`Protocol`, `ProtocolVersion`) or `Connection::close`. On its way out it shuts the socket down (the server sees the closure) and calls `StreamSink::on_end` once. No allocation, lock or log per chunk |
| `Connection` | `send` writes one command within the write timeout; a failed write records `NetLoss::WriteFailed`, shuts the socket down (the reader ends) and returns `sdr.device_disconnected`, never a panic; after a loss `send` returns the loss's error. `loss()`, `is_reading()`, `reader_name()`. `close()` (also on drop) stops and joins the reader within one poll |
| `StreamSlot<T>`, `SampleSink<T>`, `NetReader<T>` | The sample path for `T` = `Cu8`, `Cs16` or `Cf32` (`WireSample`: little-endian on the wire). Each `start()` allocates the bounded ring (`drivers/ring.rs`) of a new stream and returns its `NetReader` (the device's `StreamReader`); `stop()` ends it (`Stopped`). The sink, on the reader thread, decodes bytes straight into pool blocks (`Ring::push_with`), keeps a sample split across reads, and discards bytes while no stream runs, keeping the alignment; a framing protocol marks the next block with a loss it detected upstream (`note_loss`) or a discontinuity without loss (`note_discontinuity`, task 282); it notices a start or stop by an atomic generation and only then takes the slot's lock. A full ring drops the whole samples left and counts them (`loss_counter()`, `DetectedByDriver`); the next block carries the discontinuity and the count. When the connection ends the reader returns the queued blocks, then `Disconnected`; a later `start()` returns the loss's error. A framing protocol calls `SampleSink::push_bytes` with each payload from its own sink |

`NetLoss::error()` maps a loss to its code: closure, reset and failed write to `sdr.device_disconnected`,
silence to `sdr.stream_silent`, protocol faults to `sdr.protocol_error` and `sdr.protocol_version`. The
reader returns `StreamError::Disconnected` for every loss (the device manager already treats it as a
loss); the driver puts `Connection::loss()` in the device status for the reason.

### Test server

`testing::net_server::TestServer` (feature `test-support`): a TCP server on `127.0.0.1:0` (or any address,
`[::1]:0` for IPv6) serving one client at a time by a `ServerScript`: a greeting, a generated stream (byte
`n` is `n mod 256`, `stream_byte`) at a rate in bytes per second or unpaced, and `close_on_accept` (a busy
server). Every byte received is recorded (`received()`). A test can `stall()` and `resume()` (silence
without closing), `set_streaming`, `send` bytes between two stream writes, `close_client()`, `stop()` (the
port then refuses) and `restart()` on the same port (a host switched off and on). `wait_until(limit,
condition)` waits for a condition; `stop` (also on drop) joins every thread of the server (`swr-test-net`).

`testing::spyserver_server::SpyServerHost` (task 282): a loopback stand-in for a SpyServer host with its
own encoding of protocol 2.0.1700 and a `SpyServerScript` (`rtlsdr()`, `airspy()`: the 12 `DEVICE_INFO`
words, protocol identifier, control allowed, initial gain and centre, samples per message, `refuse`). It
answers `HELLO` with `DEVICE_INFO` and `CLIENT_SYNC`, follows `SET_SETTING`, answers `PING` with `PONG` and
streams numbered IQ messages at the decimated rate. A test plays the controlling client (`set_sync`),
drops messages (`skip_messages`) and reads the commands, `HELLO` bodies, pings and IQ messages counted.
`start_at(address, script)` (task 284) starts it on the port of a stopped one: the host switched off and on.

## Contract suite

Task 046. `src/testing/contract_suite.rs`, feature `test-support`. Policy:
[testing.md](../development/testing.md#sdr-hal-contract-suite).

`run_contract_suite(&ContractTarget) -> ContractReport` checks one unit. The target is the device
factory and a small declaration: the driver's `entry_point`, the `unit` descriptor to open,
`exclusive_open_testable` (whether a second Connect may be attempted), `read_timeout`,
`reads_per_stream` and `block_samples` (`ContractTarget::new` gives 2 s, 8 and 4096). A remote source
(contract 1.2, task 281) is a target built with `ContractTarget::remote(name, entry_point, &endpoint)`:
its `remote` endpoint is opened with `connect_remote`, its unit is the endpoint's descriptor, and the
`discovery` check expects Discovery to report nothing and Connect by descriptor to be `DeviceNotFound`. The suite holds
no knowledge of any driver: everything else comes from `GetCapabilities`. It collects violations
(`Violation { check, detail }`) instead of panicking; `passed()` and `violated(check)` read the
report, and its `Display` lists every violation.

| Check | What |
|---|---|
| `discovery`, `descriptor` | Discovery succeeds and reports the unit; every descriptor of the driver is complete, paths unique, a simulated one says "simulated" in its manufacturer or model |
| `capabilities`, `status` | Revision ≥ 1; non-empty frequencies, rates, formats (unique), gain scales; unique non-empty stage, preset, AGC and setting names; defaults accepted. A fresh device is connected, stopped, without applied settings, with consistent loss counters |
| `connect`, `disconnect`, `drop` | Descriptor of the opened device; disconnect twice succeeds and closes; configure and start after disconnect fail; dropping (open or closed) allows reopening |
| `exclusive_open` | A second Connect of an open unit is `sdr.device_busy`; free again after drop |
| `unconfigured` | `start_stream` before `configure` is `InvalidState` |
| `configure`, `device_settings` | The lowest settings, every declared format and every device-setting default are accepted; applied values inside the limits and equal to the status |
| `configure_atomic` | A set with one invalid value among valid changes is refused and the applied settings do not change |
| `set_frequency` … `set_bias_tee` | Each setter at the extremes of each declared range (every listed rate, every stage, preset, AGC mode, Bias-T on and off) returns the applied value, inside the limits and visible in the status; a stage command reports every stage |
| `capability_revision` | Status revision equals the capabilities revision, never decreases, does not change on reads |
| `unsupported_feature` | A feature declared absent (bandwidth, overall gain, stages, presets, AGC, Bias-T, a format) never reports success and changes nothing; no Bias-T state or temperature without the feature |
| `stream_lifecycle`, `read_samples`, `read_timeout`, `sequence` | In every declared format: start, reader format, status streaming, second start refused, wrong-format and empty buffers refused, reads within capacity and within the timeout (+2 s), sequence 0, 1, 2… |
| `streaming_changes` | Settings declared changeable while streaming succeed, the others and `configure` are refused, the stream keeps running |
| `rejection` | Every [negative case](#negative-cases) generated from the declared capabilities is refused with the expected kind (`OutOfRange` naming its setting, or `Unsupported`) and the applied settings do not change |
| `stop_stream` | Stop succeeds and is idempotent, the status is stopped, the reader returns `Stopped`; a restart starts its sequence at 0; dropping the reader stops the stream; disconnect or drop of the device ends a running reader with `Stopped` |

### Negative cases

`testing::negative_cases(&capabilities, &baseline)` (task 039) generates, with no driver-specific code:
a value just below and just above each frequency, rate, bandwidth and gain set; a value between two
steps or two listed values of each discrete set; a `NaN` gain; an index above each index stage and
preset; a level of the wrong kind for each stage; an unknown stage, preset, AGC mode and setting key;
values outside, between steps or of the wrong type for each device-specific setting; each feature
declared absent (bandwidth, overall gain, stages, presets, AGC, Bias-T on and off, device settings,
each undeclared format), as setters and as Configure. Each case states the error kind it must give.

**Joining the suite.** A driver adds one test that builds a `ContractTarget` for a unit it can open
and asserts `report.passed()`; the suite does not change. Entries today
(`tests/contract_simulated.rs`): the simulated driver in both profiles, unpaced and real time; the
Airspy driver against its mock library, a recognized and an unrecognized unit (unit tests of
`drivers/airspy/tests.rs`), and on real hardware (`tests/hw_airspy.rs`); the RTL-SDR driver against
its mock library with an R820T, an E4000 and a tunerless unit (`drivers/rtlsdr/tests.rs`), and on real
hardware (`tests/hw_rtlsdr.rs`). Each
native driver task adds its entry as a real-hardware test (`hw_` prefix, `#[ignore]`,
[testing.md](../development/testing.md#hardware-two-levels)); task 065 adds the IQ file source.
`tests/contract_broken_stub.rs` runs the suite against a deliberately broken driver and asserts
that each planted defect is reported.

## Hardware campaign

Task 045. `src/testing/campaign/`, feature `test-support`. Policy, steps, environment and how to read a result:
[testing.md](../development/testing.md#hardware-campaign).

`run_campaign(entry_point, &descriptor, &CampaignConfig) -> CampaignReport` runs the contract suite and the
measurements against one unit and never panics on a device failure: it records it. It knows no driver (rates,
formats, gains and the Bias-T come from the capabilities the unit declares; the RTL2832U test counter is used when
the unit has a `test_mode` setting). `CampaignReport` renders the JSON result file (`to_json`, `write_json`, schema
`swr-hardware-campaign/1`, hand-written writer in `json.rs` because the crate depends on `swr-core` only) and the
Markdown record (`to_markdown`). `host.rs` reads the machine (no host name or address) and the CPU clocks without
`unsafe`: `/proc` on Linux, PowerShell on Windows. The marked tests that run it on real units are
`tests/hardware_campaign.rs` (`hw_campaign_airspy`, `hw_campaign_rtlsdr`).

## Errors

Error type `SdrHalError` (`src/error.rs`), convertible into `swr_core::Error`. The operator message
is fixed; the operation, setting, accepted values (`AcceptedValues`) and library context go to the
detail, which only the log reads. Library errors are mapped by the driver to a stable `snake_case`
code; no raw library code or unbounded library text crosses the boundary (FFI rule 4).

The IQ file source uses the existing codes: `sdr.device_not_found` (a file not listed), `sdr.device_busy`
(open already), `sdr.unsupported` and `sdr.out_of_range` for settings a file does not have.

| Code | Class | Meaning |
|---|---|---|
| `sdr.unknown_driver` | `not_found` | No known driver has the identifier |
| `sdr.driver_not_compiled` | `unsupported` | The driver's feature was not enabled for this binary |
| `sdr.driver_not_implemented` | `not_implemented` | The driver is compiled in but provides no entry point yet |
| `sdr.device_not_found` | `not_found` | No unit matches the descriptor |
| `sdr.device_busy` | `conflict` | The unit is open elsewhere |
| `sdr.permission_denied` | `not_permitted` | The operating system refuses access to the unit |
| `sdr.device_disconnected` | `temporarily_unavailable` | The unit was lost; drop the handle and reopen |
| `sdr.unsupported` | `unsupported` | The unit does not have the feature (operation, feature) |
| `sdr.out_of_range` | `invalid_input` | A value outside what the unit accepts (operation, setting, accepted values); nothing changed |
| `sdr.invalid_state` | `conflict` | Not valid in the current state (closed, not configured, streaming) |
| `sdr.timeout` | `temporarily_unavailable` | The operation did not finish in time |
| `sdr.driver_unavailable` | `temporarily_unavailable` | The library of the driver cannot operate |
| `sdr.library_error` | `internal` | The library reported an error (operation, mapped code, context). Also a Connect refused by the HAL for a malformed capability set (code `malformed_capabilities`) |
| `sdr.name_unresolved` | `temporarily_unavailable` | Remote source: the host name did not resolve within the connect timeout, or a lookup of the source is still in flight |
| `sdr.host_unreachable` | `temporarily_unavailable` | Remote source: no route to the host or network |
| `sdr.connection_refused` | `temporarily_unavailable` | Remote source: the host refused the connection (no server on the port) |
| `sdr.connection_timeout` | `temporarily_unavailable` | Remote source: no connection within the connect timeout |
| `sdr.stream_silent` | `temporarily_unavailable` | Remote source: no byte for the inactivity timeout |
| `sdr.protocol_error` | `unsupported` | Remote source: wrong greeting or magic (another protocol on the port) or a malformed message; final, not retried (ADR-034 decision 4) |
| `sdr.protocol_version` | `unsupported` | Remote source: a protocol version the driver does not support; final |
| `sdr.read_only` | `conflict` | Remote source: another client controls the receiver; setting commands are refused (SpyServer, task 282) |

## Tests

IQ file source (task 065): `src/drivers/file/catalog.rs` unit tests (names, datatypes, recordings and raw
files listed only inside the allowed directories, a `..` path refused, loss markers sorted);
`tests/file_source.rs`: files listed as `file` devices and a forged descriptor refused; a recording played
bit-exact with its fixed capabilities and `EndOfStream`; recorded losses as discontinuities on their
sample; loop with a discontinuity per pass and stop; `cu8`, `cs16`, `cf32` raw decoding and a wrong
buffer refused; real-time pacing within tolerance with timestamps; exclusive open released on disconnect;
the contract suite passes with the file source.

SoapySDR driver (task 161), `src/drivers/soapysdr/`: unit tests of the identity (descriptor, serial of an
Airspy in the native form, stable path, entries never listed) and of the capabilities from module replies
(ranges, discrete and fractional rates, steps, malformed values, stage names, Bias-T keys); against the mock
library, Discovery and Connect, read-back, gain around the AGC, order of the samples, loss with and
without a count, `CS8` conversion, stop, dropped reader, lost, silent and failed streams, and the contract
suite with two modules; with the feature, `ffi.rs` tests the structure layout and the calls on the null device of
the installed library. `tests/hw_soapysdr.rs` is the real-hardware part (`#[ignore]`); it also runs over
the synthetic module of `tests/soapysdr_module/` ([soapysdr.md](../hardware/soapysdr.md#tests)).

Hardware campaign (task 045): unit tests of the JSON writer, the civil date, the lossless criterion and the host reader; `tests/campaign_simulated.rs` runs the campaign on a full and a minimal simulated unit (every step, a valid result file with a masked serial, no Bias-T unless allowed, a unit that cannot be opened recorded as a failure); `tests/hardware_campaign.rs` is the real-hardware part (`#[ignore]`).

`cargo test -p swr-sdr-hal` (default: simulated driver), `cargo test -p swr-sdr-hal --all-features`
and `cargo test -p swr-sdr-hal --no-default-features` (no driver; the simulated and file source tests
are compiled out, each integration test file that needs a driver module being gated on its feature;
the broken-stub test still runs):

- registry: every known driver listed once, in order; identifiers round-trip and name their feature;
  Airspy and Airspy Mini share one driver; only the simulated driver has no native library; a
  driver without its feature is `Unsupported` and still listed; every compiled driver is `Available`
  with an entry point; the state table;
  unknown identifiers;
- errors: codes listed, valid and namespaced; class of every kind; conversion keeps code, class and
  message, and puts context only in the detail; stream errors map to device kinds;
- contract types: ranges (closed, stepped, decibel tolerance), discrete lists and unions, setting
  descriptors of every kind, gain scales, a unit with no optional feature, buffers, the 15
  operations;
- `tests/contract_stub.rs`: a stub outside the crate implements the whole contract through
  `Box<dyn Device>` (implementable and object-safe): whole-set validation, applied values,
  `Unsupported` features, the single reader read on another thread while control continues, stop,
  drop of reader and device, idempotent disconnect, status origins;
- simulated driver, unit tests: tone at its offset and level by a direct transform, gain adds to
  the level, tuning moves the tone, a tone outside the passband is absent, noise power within
  0.2 dB, same seed gives the same samples whatever the block size, clipping in the three formats,
  sweep instantaneous frequency, phase kept across skipped samples; profile contents; descriptor
  texts and identifiers;
- `tests/contract_simulated.rs`: the [contract suite](#contract-suite) against the full and minimal
  profiles, unpaced and real time; the registry gives the simulated entry point; every unit is
  identifiable as simulated; the stream follows frequency and gain while streaming (tone moves,
  leaves the passband, 10 dB more gain, clipping); same seed gives the same stream; every format is
  delivered; real-time pacing within tolerance (100 000 samples at 250 kS/s take 0.38–3 s); a late
  reader loses counted samples and receives at most the window; each injected fault gives its
  documented error and status; capability revision follows the sample rate;
- `tests/contract_broken_stub.rs`: the suite rejects a deliberately broken driver (no exclusive
  open, partial configure, success for an absent Bias-T, frozen sequence, reader ignoring stop); the
  same driver behind the validated entry point no longer violates `configure_atomic`,
  `unsupported_feature` and `rejection`, while its other defects are still reported;
- capability detection, unit tests (`contract/validation/tests.rs`): seeded property tests of the
  validator, 2 000 random capability sets and commands each (accepted if and only if inside the
  declared limits, against an independent oracle; Configure accepted if and only if every value is;
  while streaming only the declared changes); errors carry the accepted values; discrete values never
  rounded; unknown names; each kind of malformed set reported; the wrapper keeps a refused command
  from the driver, cleans the status, refuses undeclared changes while the driver streams and fails
  Connect (closing the unit) on a malformed set; the temperature sampler's rate limit; a `NaN` gain
  outside every range; the full profile's frequency quantization;
- `tests/capability_detection.rs` (through the registry): the minimal profile reports SetAGC,
  SetBiasTee (on and off), SetBandwidth and temperature as unsupported, never as success or a value;
  an out-of-range rate lists the accepted rates; a gain between listed values is refused; Configure
  all-or-nothing, with the bandwidth validated at the requested rate; a quantized frequency returned
  and shown; a rate change raises the revision and the new limits apply; the temperature reading is
  reused within its interval; every generated negative case refused by the validator for both
  profiles; the generator's cases for limits, steps, lists and absent features; a malformed stub
  refused at Connect only through the validated entry point;
- the documentation examples of `contract/` and `testing/` are compiled and run;
- Airspy driver (`drivers/airspy/`, task 041), against the mock library: Discovery (identification,
  open and busy units, failure mapping); Connect call sequence (RF bias, AGC and stages switched off),
  error mapping (busy here and elsewhere, not found, failures closing a half-open unit); capabilities
  from unit replies (rate lists, models, Bias-T only when documented); Configure order and failure;
  stage, preset and AGC commands; streaming changes; the stream path (order across partial reads,
  `cs16` and `cf32`, wake-up of a waiting reader, library-reported loss, full ring, transfers longer
  than a block); stop, reader drop and device drop releasing everything; unplugging while streaming;
  a callback fault; the contract suite for the Airspy, the Airspy Mini and an unrecognized unit.
  Airspy Mini (task 042): identification and name, capabilities from its replies and different from
  the Airspy profile, a rate of the other model refused as `OutOfRange`, packing on a firmware without
  it `Unsupported` and never called, loss counters at each rate the unit lists. With the feature
  (`ffi.rs`): structure layout, the callback path (typed slices, refusal, panic and bad transfers
  without unwinding), code mapping and a call to the installed library; level 2 in `tests/hw_airspy.rs`;
- RTL-SDR driver (task 040, `drivers/rtlsdr/tests.rs` against the mock; built without the feature
  too): Discovery by strings without opening units, open and held units reported, an empty list;
  Connect call sequence (Bias-T, RTL2832 AGC and test mode off, lowest gain), resolution by serial after
  the indices moved and by index between equal serials, error mapping (busy here, held elsewhere on
  Linux and Windows, an open unit whose strings cannot be read, not found, failures closing a half-open
  unit); Configure order, refusals reaching no library call, failure forgetting the applied set; the
  sampling input changing the range and the revision; gain and AGC call sequences; the one bandwidth
  setting; offset tuning only off the R82xx tuners; a Bias-T forced by the EEPROM; a tunerless unit;
  the applied sample rate; the stream path (order across partial reads, wake-up, full ring with the
  driver counter and the not-observable library side, buffers longer than a block); stop, reader drop
  and device drop; unplugging while streaming and a control call reporting the unit gone; a callback
  fault; a failed start; well-formed capabilities for each tuner; the contract suite for the three
  units. `capabilities.rs`, `model.rs` unit tests. With the feature (`ffi.rs`): sample layout, the
  callback path (pairs to the sink, refusal, panic, odd and null buffers, stop, all without unwinding),
  value mapping, string bounding and a call to the installed library; level 2 in `tests/hw_rtlsdr.rs`;
- `drivers/ring.rs`: blocks in order, a full ring refusing, blocks returned to the pool, a buffer longer
  than a block refused, a block filled in place;
- contract 1.2 (task 279): a remote entry point discovers nothing, refuses Connect by descriptor and
  connects by endpoint, validated; a local one refuses `connect_remote`; the descriptor built without
  I/O; IPv6 literals bracketed once;
- network transport (task 279), unit tests: losses and their codes; literal addresses without a lookup;
  a name without addresses, an empty name, a failing lookup; a slow lookup bounded and never doubled for
  one source, another source not held, the source free again once the lookup ends; samples split across
  reads; bytes without a stream discarded aligned; a full ring dropping, counting and marking the next
  block; stop, reader drop, loss and a closed connection ending the reader; little-endian decoding; the
  first loss kept. `tests/net_transport.rs` against the test server: greeting, a continuous stream and
  commands recorded, a close by the station leaving nothing open; a refused port; an unresolvable and a
  hanging name within the connect timeout; `localhost` and the IPv6 loopback; a server closing; a server
  stalling (silence detected within the inactivity timeout + 1.5 s, thread ended, socket closed); a
  server stopped (refused) and restarted on its port and connected again; a full ring dropping and
  counting while the socket is still drained; a failed write as a loss; a protocol fault with its code
  and a framing sink composed with the sample sink. `tests/net_allocation.rs`: the reader thread makes
  no allocation between its 100th and 2100th chunk with a slow consumer and a full ring (counting
  allocator, `testing::net::set_chunk_hook`). `testing/net_server.rs` unit test: greeting, stream,
  records, closure seen, refused when stopped, restarted on its port;
- rtl_tcp driver (task 281), unit tests (`drivers/rtltcp/`): the greeting (valid, wrong magic, tuner
  codes), the bytes of every command; capabilities per tuner (each table with a matching gain count),
  indices only for an unknown table or a count that differs, no gain for placeholder tables, frequencies
  per tuner and input, Bias-T only when declared; against the test server: Connect reads the greeting
  and sends the known state, Configure and the setters send their commands in order, a server without a
  known table takes indices, the stream carries the server bytes as `cu8`, a silent server is busy, a
  wrong greeting a protocol error, a closing server disconnected, a stopped one refused, a source open
  twice busy until closed, a stalled server reported `Lost` with `sdr.stream_silent`.
  `tests/contract_rtltcp.rs`: the contract suite (remote run) against the test server speaking rtl_tcp
  for an R820T (with and without a declared Bias-T), an E4000, a tuner without a known table and a
  server without a tuner. Level 2: `tests/hw_rtltcp.rs`;
- SpyServer driver (task 282), unit tests (`drivers/spyserver/`): `HELLO`, `SET_SETTING` and `PING` bytes;
  the header (oversized, major version, another protocol); `DEVICE_INFO` and `CLIENT_SYNC` parsing and every
  range check; capabilities for an RTL-SDR and an Airspy; the reader side with messages split anywhere,
  a sequence gap counted, malformed and unexpected messages ending the connection with their loss, a
  large unknown message skipped, the hand-over writing the wanted settings once and the `PING` when due;
  against the stand-in: `HELLO` and the stream selection, Configure and the setters, `cs16` and `cu8`
  streams, read-only mode following the controller then taking control, gaps counted in the status,
  `PING` keeping an idle connection, refusal, no receiver, version 3 and an rtl_tcp server, a source open
  twice. `tests/contract_spyserver.rs`: the contract suite (remote run) for an RTL-SDR in `cs16` and `cu8`
  and an Airspy. Level 2: `tests/hw_spyserver.rs` (contract, throughput per decimation, second client);
- `tests/structure.rs`: FFI-only items outside `drivers/<name>/ffi`, `unsafe` without `// SAFETY:`
  (with a test of the checker itself), dependencies limited to `swr-core`, features matching the
  registry, every thread of the network transport and of the rtl_tcp and SpyServer drivers named.

Timing checks use generous tolerances and the unpaced mode wherever possible, for slow ARM64
runners. Level 2 tests come with each driver: `tests/hw_airspy.rs` (tasks 041 and 042, both models),
`tests/hw_rtlsdr.rs` (task 040), `tests/hw_rtltcp.rs` (task 281, a real `rtl_tcp` server),
`tests/hw_spyserver.rs` (task 282, a real SpyServer).
