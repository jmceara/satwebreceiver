# Linux ARM64 validation

Task 126. Record of the build and of the level 1 automated suite on Linux ARM64 (`aarch64`, 64-bit
only), the architecture of the three Raspberry Pi targets. It validates the **software on the
architecture**; reception on a given board is declared only by tasks 127 and 128, and sample-rate limits,
degradation under load and benchmarks belong to tasks 127, 128 and 134. Raspberry Pi 5: not tested.

Status: **validated natively** on a Raspberry Pi 4 Model B (not under emulation). Timing figures of
this record are those of that board and are not a performance claim.

## Environment

| Item | Value |
|---|---|
| Machine | Raspberry Pi 4 Model B Rev 1.5, 4 cores, 7.8 GB RAM, root on a USB disk (the development board `pi-station`, an Airspy Mini attached, no antenna) |
| Operating system | Debian GNU/Linux 13 (trixie), Raspberry Pi kernel 6.18.65 `aarch64`, glibc 2.41 |
| Kernel page size | 4 096 bytes |
| Toolchain | Rust 1.100.0 (`aarch64-unknown-linux-gnu`, LLVM 23.1.5), linker: the distribution's `cc` |
| Libraries | `libairspy-dev`, `librtlsdr-dev`, `libsoapysdr-dev`, `libusb-1.0-0-dev` from the distribution (arm64) |
| Date | 2026-12-23 |
| Commit | `fb19b9d7` (native suite); later commits are documentation and the fix of issue 6 |
| Checkout | A clean clone (`git bundle` from the development PC): never the working tree of the service |
| Cross build host | Ubuntu on WSL 2 (x86_64), `gcc-aarch64-linux-gnu`, Rust 1.100.0 with the `aarch64-unknown-linux-gnu` target |

## Builds

| Build | Route | Result |
|---|---|---|
| `cargo build --workspace --locked` (debug) | Native, Pi 4 | Executed, passed (about 7 min cold) |
| Web interface (`npm ci && npm run build`, Node 24) | Native, Pi 4 | Executed, passed (about 3 min) |
| `cargo build --workspace --release --locked` | Native, Pi 4 | Executed, passed (about 11 min with a warm dependency cache, about 20 min cold) |
| `cargo build --workspace --locked --target aarch64-unknown-linux-gnu` | Cross, x86_64 Linux | Executed, passed |
| `cargo build --release --locked --target aarch64-unknown-linux-gnu` | Cross, x86_64 Linux, interface built beforehand | Executed, passed: `ELF 64-bit LSB pie executable, ARM aarch64` |

Cross build recipe: `rustup target add aarch64-unknown-linux-gnu`, a Debian/Ubuntu
`gcc-aarch64-linux-gnu`, `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc`
([../development/build.md](../development/build.md)). Without driver features nothing links a native
library, so no sysroot is needed. With `driver-airspy` or `driver-rtlsdr` the cross build needs the ARM64
libraries (`SWR_<LIB>_LIB_DIR`, [../modules/swr-sdr-hal.md](../modules/swr-sdr-hal.md#linking-policy))
and was **not executed**: the driver features were built and tested natively. A cross build from a `git archive` has no `.git`: export `SWR_BUILD_COMMIT=<commit id>` so `--version` shows the deployed commit, and `SWR_BUILD_NUMBER=$(python scripts/next-build-number.py)` taken on the PC (not in WSL) so the build number keeps increasing: a fresh folder has no counter and would restart it ([build.md](../development/build.md#version-and-build-number)).

Deploy rollback (task 404): keep the previous binary beside the new one. The new binary backs up each database that migrates into `backups/` before the first start on a new schema; to return, stop the service, delete the `-wal` and `-shm` files of the database, copy the matching `before-vN` backup over it and start the previous binary ([../operations/backup.md](../operations/backup.md#rollback-after-an-update-schema-backups)).

Task 399 (2026-12-24) did execute it for the release binary of the Pi 4: `SWR_AIRSPY_LIB_DIR` and `SWR_RTLSDR_LIB_DIR` named a directory holding the board's own `libairspy.so.0` and `librtlsdr.so.0` (copied with `scp`, plus `libairspy.so`/`librtlsdr.so` links), and `-Wl,--allow-shlib-undefined` covered libusb. A build host with a newer glibc than the board (WSL Ubuntu 2.43 against Debian 13 2.41) produces a binary that needs `log10f@GLIBC_2.43`; a linker wrapper named `*-gcc` that appends an object defining `log10f` (`(float)log10((double)x)`) removes the requirement. Check with `readelf --dyn-syms` that no symbol needs a glibc newer than the board's before copying.

### SDR driver features

| Feature | Library | Native build and tests |
|---|---|---|
| `driver-airspy` | libairspy (distribution) | Executed, linked, passed |
| `driver-rtlsdr` | librtlsdr (distribution build, not the RTL-SDR Blog V1.4.0 that CI installs) | Executed, linked, passed |
| `driver-soapysdr` | SoapySDR (distribution) | Library installed; at this run the feature had no driver behind it. Linked and tested natively since task 161 ([soapysdr.md](soapysdr.md#tests)) |
| `driver-libiio` | libiio | Not executed: not installed, and no such feature exists in this version |
| none (`--no-default-features`) | none | Executed, passed: the build stays valid and no driver is registered |

`swr-sdr-hal --all-features`: 312 passed, 19 ignored. `--no-default-features`: 200 passed. A library that
is missing at build time keeps the driver out of the build (its feature is off), and the driver is reported
`Unsupported` by the HAL; this is the behaviour tested by the no-driver run and by the default build. A
library missing at **run** time on a build that linked it fails to start the process, which is how the
dynamic linking policy works; no case of it was found.

## Test report (level 1, no hardware)

Command set of the CI `rust` job ([../development/ci.md](../development/ci.md)), native on the Pi 4:

| Step | Result |
|---|---|
| `cargo fmt --all --check` | Executed, passed |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | Executed, passed |
| `cargo test --workspace --locked` (debug) | Executed: 3 871 passed, 0 failed, 74 ignored |
| `cargo clippy -p swr-sdr-hal -p satwebreceiver --all-targets --all-features --locked -- -D warnings` | Executed, passed |
| `cargo test -p swr-sdr-hal --all-features --locked` | Executed: 312 passed, 0 failed, 19 ignored |
| `cargo clippy -p swr-sdr-hal --no-default-features …` and its tests | Executed, passed (200 tests) |

The workspace suite includes the SDR-HAL contract suite against the simulated and IQ file drivers, the
property tests, the GOES HRIT tests on the committed reference data, the configuration, storage and API
contract tests, the process-level tests of the binary and, because the platform is Linux, the tests
compiled only for Unix (permission modes of task 122, the backup symlink check, the permission audit,
the thread priority calls).

The same suite on Linux x86_64 (WSL Ubuntu, Rust 1.100.0), including the Unix-only tests: first run 3 870
passed and one failed (issue 6); after the fix, at commit `cedea1eb`: 3 871 passed, 0 failed, 74 ignored.
The native ARM64 run was made before the fix of issue 6 (a change of one statement order in
`swr-device`, covered by the x86_64 run and by `swr-device` on the PC); `swr-device` was rerun natively on the board at the later commit (all its 141 tests passed). A full native
rerun is pending with the next ARM64 run.

| Category | Tests |
|---|---|
| Executed | The table above; the Unix-only tests (natively on ARM64 and on x86_64 Linux) |
| Not executed | The 74 ignored tests that need external reference data (`goes16/18/19-hrit-*` long runs, full-disk and incomplete LRIT sets, a real image for the enhancement samples): the large IQ and LRIT reference sets are not present on the board and are **never replaced** by other data. A test with a 16 KiB page kernel (Raspberry Pi 5 default kernel). Hosted CI runner `ubuntu-24.04-arm` (the repository has no remote). Playwright end-to-end on ARM64 |
| Blocked | none |
| Requires real hardware | The 14 `hardware:` tests (RTL-SDR, Airspy, `rtl_tcp`, SpyServer, a receiver on the GOES band): level 2, tasks 045, 127 and 128. The board has an Airspy but no antenna; no hardware test was run, and the Airspy was not opened |

### Fuzz targets

A short smoke run of each of the 12 targets in `fuzz/fuzz_targets`: see [Fuzz smoke run](#fuzz-smoke-run).

## Review of the differences from x86_64

| Point | Finding |
|---|---|
| C `char` signedness | `char` is unsigned on aarch64 Linux and signed on x86_64. The FFI of the drivers uses `std::ffi::c_char` everywhere, never `i8` or `u8` directly, reads strings through `CStr` and passes a `u8` buffer cast to `*mut c_char`; nothing compares or sign-extends a `char`. No defect |
| Struct layout in FFI | The structs crossing FFI (`repr(C)`: `Cu8`, `Cs16`, `Cf32`, the Airspy and RTL-SDR transfer records) use fixed-width fields; the layout of LP64 is the same on both architectures. No defect |
| Alignment of sample buffers | Sample blocks are plain Rust allocations of `Cf32`/`Cs16`/`Cu8` aligned for their type; the drivers cast a library buffer only after the library contract (aligned, at least the element size); the aarch64 NEON kernels (`swr-dsp` `simd`) work on typed slices. The suite, which includes the SIMD tests against the scalar versions, passed |
| Floating-point contraction | Rust does not fuse multiply-add unless asked (`mul_add`), on both architectures. The DSP and decoder tests passed with the **same tolerances** as on x86_64; none was widened. The SIMD kernels differ from the scalar ones only in the order of float additions, within the tolerance the `swr-dsp` tests state |
| Atomics and memory ordering | The bounded queue publishes with a mutex-protected buffer and uses `SeqCst` fences in the wake-up protocol (`waiting` / `producer_waiting` flags); `Relaxed` is used only for counters read for statistics. aarch64 weak ordering is therefore not relied on to be absent. The queue, pipeline and shutdown tests passed natively. No defect |
| Kernel page size | The code has no page-size assumption (no `mmap`, no page alignment); the only `4096` in a test is the SQLite page size of the database, which is an application constant. Run on a 4 KiB kernel only; the 16 KiB kernel of the Raspberry Pi 5 was not available (see "Not executed") |
| Test timing | The Pi 4 is several times slower than the development PC. Five tests assumed the machine of the author; they are issues 1 to 5 below |

## Platform identification

An ARM64 Linux machine that is not a known Raspberry Pi receives the documented fallback profile
(`raspberry_pi_3` values, flagged as fallback, reason `unknown_arm64_board`), never the Raspberry Pi 5
profile ([../requirements/platforms.md](../requirements/platforms.md)).
`crates/swr-core/tests/platform_detection.rs` selects it from recorded samples of a board that is not one of the
three Raspberry Pi models and from garbled sources (detection mocked by the recorded text, no hardware).
On the board itself the detection returns Raspberry Pi 4 and its profile.

## Issues found and fixed

Every failure of the first native run was a wrong assumption of a test or a missing file or lint, not a
defect of the reception path. Each has a commit; none is open.

| # | Finding | Fix |
|---|---|---|
| 1 | `rustfmt` on Linux could not resolve a `#[path]` inside an inline module of `crates/app/tests/meteor_lrpt_pass_products.rs` (the intermediate directory does not exist; Windows resolves `..` lexically), and the same file could not **compile** on Linux | The helper modules are declared at the root of the test file |
| 2 | `crates/app/tests/pipeline.rs` hard-coded 65 536-sample blocks while the stages follow the block size of the detected profile; on the Pi 4 profile every block was oversized and dropped, so every counter was 0 | The test sets the profile block size to its own |
| 3 | `crates/app/tests/remote_sources.rs` took the default acquisition block size and checked a health state that needs about 1 s to clear after a host returns | The acquisition follows the profile as the application does; the final check polls |
| 4 | `swr-pipeline` `placement_follows_the_profile_and_the_unit_limit` assumed a computer profile; the Pi 4 profile merges segments | The test states the placement parameters it needs |
| 5 | `swr-satellite` `no_other_crate_names_a_satellite` scanned a file that only holds tests (`pass_gate_tests.rs`) | The scan skips files named `*_tests.rs` |
| 6 | `swr-device` announced a successful reconnection **before** reading the Bias-T back, so a receiver of the announcement could read `Unknown` (real ordering defect; it failed once on a loaded x86_64 machine) | The state is read back before the announcement |
| 7 | `swr-storage` `an_unreachable_server_…` judged the slowest of 50 requests under 20 ms and read a retry counter right away | It judges the median and polls for the retries |
| 8 | Clippy 1.100 lints (`format_push_string`, `too_many_lines` after formatting, `type_complexity`, redundant closures, `large_types_passed_by_value`) and 1 521 formatting differences accumulated since the last format check | Fixed; the workspace is `rustfmt`-clean and clippy-clean |

## Pending, with owner

| Item | Owner |
|---|---|
| Run of the hosted `ubuntu-24.04-arm` CI job | Task 135 (compatibility matrix), when the repository has a remote |
| 16 KiB page kernel run (Raspberry Pi 5) | Not tested: no board (owner, 2026-12-24) |
| RTL-SDR Blog V1.4.0 library on ARM64 (CI uses it; this run used the distribution's) | Task 127 and CI |
| Large IQ and LRIT reference sets on ARM64 | Task 134 / the owner (data not in the repository) |
| Timing, sample-rate limits and load behaviour on the boards | Tasks 127 and 128 (Raspberry Pi 5: not tested) |

## Release artifact (task 138)

`scripts/build-linux.sh --arch arm64` cross builds the archive with `driver-airspy` and `driver-rtlsdr`
and the bundled libraries ([release-artifacts.md](../development/release-artifacts.md#linux-arm64)).
2026-12-24, build 1467 of commit `e97d4cf`, SHA-256
`e91070eec69635f21471bdbc0c89e98fe117e0a7ca111670f27cb0aff47560ab`:

| Where | Result |
|---|---|
| Emulation (`qemu-user`): Debian 11 and Debian 13 containers | Smoke test passed |
| Raspberry Pi 3 Model B Plus Rev 1.3, Debian 13 (64-bit), two RTL-SDR units attached | Smoke test passed: bundled libraries, both units listed by the scan, simulated receiver streaming. No reception with a real receiver |
| Raspberry Pi 4 | **Not run** with this artifact (the software was validated natively by task 126) |
| Raspberry Pi 5 | Not tested: no board |

## Fuzz smoke run

Native on the Pi 4 with `cargo +nightly fuzz run -s none <target> -- -max_total_time=20` (nightly Rust,
`cargo-fuzz` installed with `cargo install --locked`). The default AddressSanitizer build **cannot start**
on this board: the Raspberry Pi OS kernel has a 39-bit user address space and the sanitizer reserves a
larger heap (`heap size … exceeds max user virtual address 7fffffffff`), so the targets ran **without a
sanitizer**: panics, assertion failures, hangs and out-of-memory stops are detected, memory errors in
`unsafe` code are not. A run with the sanitizer needs a 48-bit kernel or an x86_64 machine.

| Result | Targets |
|---|---|
| 20 s, no finding | `backup_archive`, `config_document`, `emwin`, `error_correction`, `frame_decoding`, `frame_sync`, `image`, `lrit_file`, `packet_extraction`, `rice`, `ws_client_message` (6 000 to 1 900 000 executions each) |
| Finding, fixed | `text`: the input `C2 9C 63 DC` failed the length property of the rendition. The code is right (a valid multi-octet sequence is one character, as `render` documents); the target asserted one character per octet for any input. The target now uses the rule of the property test of the plugin; the rerun did 286 000 executions in 60 s with no finding |

Fuzzing here is a smoke test of the targets on the architecture; it is not a campaign.
