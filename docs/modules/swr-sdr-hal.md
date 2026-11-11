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
`[dependencies]` table). A driver task that needs another crate evaluates it per
[../development/standards.md](../development/standards.md#dependencies) and updates both.

## Current state

`Not Implemented` (module descriptor). Task 035 fixed the structure, the build features, the
registry and the rules below; task 036 defined the [device contract](#device-contract). No driver
implements it yet: the drivers are tasks 040–043, 046 and 161. Every driver reports `Unsupported` in a build without its feature and
`Not Implemented` in a build with it.

## Layout

| Path (`src/`) | Visibility | Content | Owner |
|---|---|---|---|
| `lib.rs` | — | Module descriptor and re-exports | 035 |
| `contract/` | public | [Device contract](#device-contract): `device.rs` (operations, `Device`, `DriverEntryPoint`, `DeviceDescriptor`), `settings.rs`, `capabilities.rs`, `status.rs`, `stream.rs` (`StreamReader`), `units.rs` | 036 |
| `registry.rs` | public | `DriverId`, `DriverInfo`, `DriverEntry`, `known_drivers()`, `find()` | 035 |
| `error.rs` | public | `SdrHalError`, `AcceptedValues`, `ERROR_CODES` | 035; device error kinds 036 |
| `drivers/mod.rs` | private | The only mapping from `DriverId` to a driver module: `compiled(id)`, `entry_point(id)` | 035 |
| `drivers/<name>/mod.rs` | private | Driver logic, written against its library seam; gives the registry `ENTRY_POINT` | driver task |
| `drivers/<name>/library.rs` | private | Library seam: the safe trait that represents the native library | driver task |
| `drivers/<name>/ffi.rs` or `ffi/` | private | `extern` declarations and the real implementation of the seam. The **only** place for `unsafe` | driver task |
| `drivers/<name>/mock.rs` | private, `#[cfg(test)]` | Mock implementation of the seam | driver task |
| `testing/` | public | Contract suite and helpers shared by every driver ([testing.md](../development/testing.md#sdr-hal-contract-suite)) | 046 |

Driver modules: `rtlsdr`, `airspy`, `plutosdr`, `soapysdr`, `simulated`. The IQ file source of task
065 is added the same way when that task defines it.

## Build features

One feature per driver, declared in `crates/swr-sdr-hal/Cargo.toml` and forwarded unchanged by the
binary crate (`crates/app/Cargo.toml`), so `cargo build --features driver-airspy` works from the
workspace root.

| Feature | Driver | Devices | Native library |
|---|---|---|---|
| `driver-rtlsdr` | `rtlsdr` | RTL-SDR Blog V3 | librtlsdr |
| `driver-airspy` | `airspy` | Airspy, Airspy Mini (one library, one feature) | libairspy |
| `driver-plutosdr` | `plutosdr` | PlutoSDR | libiio |
| `driver-soapysdr` | `soapysdr` | Devices with an installed SoapySDR module | SoapySDR |
| `driver-simulated` | `simulated` | Simulated device (no hardware) | none |

Rules:

- Features are additive and never change the behavior of another driver. A build with no driver
  feature is valid; today the default set is empty. Task 046 decides whether `driver-simulated`
  joins the default set.
- A driver with a native library compiles its module also for this crate's own tests
  (`cfg(any(feature = "driver-<name>", test))`), so its logic is tested against the mock without the
  library; its `ffi` module is compiled **only** with the feature. The simulated driver is pure Rust
  and compiled only with its feature.
- `tests/structure.rs` checks that the `driver-*` features of the manifest are exactly those of the
  registry. CI runs the default build and an `--all-features` clippy and test run of this crate and
  the binary ([ci.md](../development/ci.md)).

## Driver registry

`registry.rs`. Plain data plus `cfg!(feature = …)` flags: it opens no device, loads no library and
does no I/O. There is no dynamic loading of drivers.

| Item | Meaning |
|---|---|
| `DriverId` | `RtlSdr`, `Airspy`, `PlutoSdr`, `SoapySdr`, `Simulated`; `ALL` in registry order; `as_str()` / `parse()` with the stable identifiers `rtlsdr`, `airspy`, `plutosdr`, `soapysdr`, `simulated` |
| `DriverInfo` | Static description: identifier, display name, devices covered, feature, native library (`None` for a pure Rust driver). No numeric device specification |
| `DriverEntry` | A driver as seen by this binary: `is_compiled()`, `state()`, `entry_point()` |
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
`contract/`. Enumeration across drivers is task 037.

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
   directory; `crates/swr-sdr-hal/build.rs`, created by the first driver task that links a library,
   passes it as a native search path only when the driver's feature is enabled. No `pkg-config`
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

Task 036. **Contract version 1.0** (`contract::CONTRACT_VERSION`), `src/contract/`. A public trait of
this crate is a stable contract ([standards.md](../development/standards.md#contracts)): the major
version changes with any incompatible change of a trait or type of `contract/`, the minor with a
compatible addition; every change updates this section and surveys the consumers (`swr-device`,
the drivers, the contract suite of task 046).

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
| GetCapabilities | `Device::capabilities` | The capabilities at their current revision |
| GetDeviceStatus | `Device::status` | A snapshot of the status |

Common rules of the setters and `configure`: a value outside the capabilities is refused with
`OutOfRange` (carrying the accepted values) and nothing changes; a feature the unit lacks is
`Unsupported` (switching off an absent Bias-T included); a change not listed in
`Capabilities::streaming_changes` is refused with `InvalidState` while a stream runs. Task 039
builds the detection flow and the rejection of incompatible commands on these rules.

### Types

| Type | Content |
|---|---|
| Units (`units.rs`) | `Hertz(u64)` (frequency, bandwidth), `SamplesPerSecond(u64)`, `Decibels(f32)`, `Celsius(f32)`. An unknown value is `None`, never zero |
| `ValueRange<T>`, `ValueSet<T>` | Closed range, continuous or stepped from `min`; a set is a list of ranges or a discrete list. `contains`, `min`, `max`, `is_empty`. Decibel steps tolerate 1 mdB of `f32` rounding |
| `DeviceSettings` | Frequency, sample rate, bandwidth (optional), `GainMode` (`Overall`, `Stages(Vec<StageGain>)`, `Preset { name, index }`), `AgcSetting` (`Off`, `Mode(name)`), Bias-T, stream `SampleFormat`, device-specific `DeviceSetting`s. Command of `configure` and applied value of the status |
| `Capabilities` | `revision` (starts at 1, incremented when capabilities change after a setting), frequencies, sample rates, bandwidths (`None`: not settable), `GainModel` (named stages with a `GainScale` in decibels or as an index 0..max, overall range, presets), AGC modes (empty: no AGC), `BiasTeeSupport` (`Unsupported`, or `Supported` with readback, voltage, maximum current and limitations), temperature sensor, `StreamFormat`s (format and resolution bits; the first is preferred), `StreamingChanges`, `SettingDescriptor`s |
| `SettingDescriptor` | Device-specific setting: key, label, `SettingKind` (`Bool`, `Integer { min, max, step }`, `Float { min, max }`, `Choice(list)`), default; `accepts(value)`. Everything particular to a model goes here, never into the contract |
| `DeviceStatus` | `ConnectionState` (`Connected`, `Closed`, `Lost`), `StreamState`, applied settings (`None` before the first `configure`), capabilities revision, sample loss counters (`LossCounter`: origin `ReportedByLibrary`, `DetectedByDriver` or `NotObservable`, events and samples when known), temperature reading when available, Bias-T state with origin (`ReadBack`, `LastCommanded`; `None` without Bias-T), last error |
| `SampleBuffer` | `Cu8`, `Cs16` or `Cf32` mutable slice; `From` each slice type. A buffer of another format than the stream is `StreamError::FormatMismatch` |
| `StreamError` | `Timeout` (retry), `FormatMismatch`, `EmptyBuffer` (caller errors, nothing read), `Stopped`, `Disconnected`, `Fault` (the reader is finished). `Copy`, allocation-free; converts into `SdrHalError` outside the acquisition context |

Contract types carry no HTTP or JSON concern; the API maps them to its own messages (task 159).

### Sample formats

Each stream declares exactly one `swr_core::SampleFormat`; the sample types (`Cu8`, `Cs16`, `Cf32`)
are those of [swr-core](swr-core.md#sample-blocks-and-block-pool), and the allocation-free
conversion into the canonical processing format `cf32` is in [swr-dsp](swr-dsp.md#format-conversion)
(task 057), so `swr-dsp` uses them without `swr-sdr-hal`. Native formats of the supported
libraries, read on 2026-11-11:

| Library | Native formats | Source |
|---|---|---|
| libairspy 1.0.12 | `AIRSPY_SAMPLE_FLOAT32_IQ` (`cf32`), `AIRSPY_SAMPLE_INT16_IQ` (`cs16`), real variants and `AIRSPY_SAMPLE_RAW`; 12-bit packing by `airspy_set_packing` | `libairspy/src/airspy.h`, airspyone_host repository |
| SoapySDR | `CF32`, `CS16`, `CU8`, `CS8`, `CS12`, `CU12` and others; the driver requests `CF32` or `CS16` and SoapySDR converts | `include/SoapySDR/Formats.h`, SoapySDR repository |
| librtlsdr | Byte buffers (`unsigned char *` in the asynchronous callback): interleaved 8-bit I/Q, offset binary (`cu8`) | `include/rtl-sdr.h`, osmocom rtl-sdr repository. The header gives the element type only; the I/Q layout and offset are confirmed by task 040 against the library source and a real unit |
| libiio (PlutoSDR, AD9361) | 12-bit converter delivered in 16-bit signed words (`cs16`) | Analog Devices AD9361 driver page (12-bit ADC). The `scan_elements` type (`le:S12/16`) is confirmed by task 042 on a real unit |

Not enumerated: real-only formats (no supported receiver needs them), 8-bit signed `cs8` (no
priority device delivers it; SoapySDR converts) and 12-bit packed (added with its layout by the
driver that enables packing, task 041).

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

## Errors

Error type `SdrHalError` (`src/error.rs`), convertible into `swr_core::Error`. The operator message
is fixed; the operation, setting, accepted values (`AcceptedValues`) and library context go to the
detail, which only the log reads. Library errors are mapped by the driver to a stable `snake_case`
code; no raw library code or unbounded library text crosses the boundary (FFI rule 4).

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
| `sdr.library_error` | `internal` | The library reported an error (operation, mapped code, context) |

## Tests

`cargo test -p swr-sdr-hal` (no driver feature) and `cargo test -p swr-sdr-hal --all-features`:

- registry: every known driver listed once, in order; identifiers round-trip and name their feature;
  Airspy and Airspy Mini share one driver; only the simulated driver has no native library; a
  driver without its feature is `Unsupported` and still listed; a compiled driver without an entry
  point is `Not Implemented`; the state table; unknown identifiers;
- errors: codes listed, valid and namespaced; class of every kind; conversion keeps code, class and
  message, and puts context only in the detail; stream errors map to device kinds;
- contract types: ranges (closed, stepped, decibel tolerance), discrete lists and unions, setting
  descriptors of every kind, gain scales, a unit with no optional feature, buffers, the 15
  operations;
- `tests/contract_stub.rs`: a stub outside the crate implements the whole contract through
  `Box<dyn Device>` (implementable and object-safe): whole-set validation, applied values,
  `Unsupported` features, the single reader read on another thread while control continues, stop,
  drop of reader and device, idempotent disconnect, status origins;
- the documentation example of `contract/` is compiled;
- `tests/structure.rs`: FFI-only items outside `drivers/<name>/ffi`, `unsafe` without `// SAFETY:`
  (with a test of the checker itself), dependencies limited to `swr-core`, features matching the
  registry.

No hardware test exists for this crate; level 2 tests come with each driver.
