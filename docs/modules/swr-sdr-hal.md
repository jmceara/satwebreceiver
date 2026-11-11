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
registry and the rules below. No device operation exists: the contract is task 036, the drivers are
tasks 040–043, 046 and 161. Every driver reports `Unsupported` in a build without its feature and
`Not Implemented` in a build with it.

## Layout

| Path (`src/`) | Visibility | Content | Owner |
|---|---|---|---|
| `lib.rs` | — | Module descriptor and re-exports | 035 |
| `contract/` | public | Device contract: operations, capabilities, status, error kinds, sample formats. Today only `DriverEntryPoint` | 036 |
| `registry.rs` | public | `DriverId`, `DriverInfo`, `DriverEntry`, `known_drivers()`, `find()` | 035 |
| `error.rs` | public | `SdrHalError`, `ERROR_CODES` | 035; device error kinds 036 |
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
(enumeration and opening of its devices). `DriverEntryPoint` lives in `contract/`; its functions,
signatures and error kinds are defined by task 036. Enumeration across drivers is task 037.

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

## Errors

Error type `SdrHalError` (`src/error.rs`), convertible into `swr_core::Error`. Device error kinds
are added by task 036.

| Code | Class | Meaning |
|---|---|---|
| `sdr.unknown_driver` | `not_found` | No known driver has the identifier |
| `sdr.driver_not_compiled` | `unsupported` | The driver's feature was not enabled for this binary |
| `sdr.driver_not_implemented` | `not_implemented` | The driver is compiled in but provides no entry point yet |

## Tests

`cargo test -p swr-sdr-hal` (no driver feature) and `cargo test -p swr-sdr-hal --all-features`:

- registry: every known driver listed once, in order; identifiers round-trip and name their feature;
  Airspy and Airspy Mini share one driver; only the simulated driver has no native library; a
  driver without its feature is `Unsupported` and still listed; a compiled driver without an entry
  point is `Not Implemented`; the state table; unknown identifiers;
- errors: codes listed, valid and namespaced; conversion keeps code, class and message;
- `tests/structure.rs`: FFI-only items outside `drivers/<name>/ffi`, `unsafe` without `// SAFETY:`
  (with a test of the checker itself), dependencies limited to `swr-core`, features matching the
  registry.

No hardware test exists for this crate; level 2 tests come with each driver.
