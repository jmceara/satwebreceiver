# Build, verification and tests

Commands run from the repository root. Configuration:
[tooling.md](tooling.md). Test policy: [testing.md](testing.md).

| Goal | Command |
|---|---|
| Format check | `cargo fmt --all --check` |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| Build | `cargo build --workspace --locked` (add `--release` for the release profile) |
| Tests | `cargo test --workspace` |
| Everything above through the run scripts | `./run.sh test`, `.
un.ps1 test` ([setup.md](setup.md#run-scripts)) |
| Preference schema of the interface (ADR-044) | `python3 scripts/check-ui-schemas.py` (`python` on Windows); the server and the interface use the same files in their tests |
| Licenses, advisories, bans, sources | `cargo deny check` |
| Documentation links, anchors and indexes | `python3 scripts/check-docs.py` (`python` on Windows); works today |
| Frontend (in `frontend/`) | `npm ci`, `npm run lint`, `npm run typecheck`, `npm test`, `npm run build`; development server `npm run dev` ([frontend.md](../modules/frontend.md#scripts-run-in-frontend)) |

Hardware tests are separate and marked; they are not part of the default commands
([testing.md](testing.md#rust-test-conventions)). Before committing run, at least, format check,
lint, tests and the documentation check. CI runs the same commands ([ci.md](ci.md)).

## Frontend embedded in the binary

The web interface is served by the binary: `crates/swr-api/build.rs` finds `frontend/dist/` and
`rust-embed` embeds its files at compile time (in `dev` too, so both profiles behave alike). Order:

```bash
cd frontend && npm ci && npm run build   # produces frontend/dist/
cd .. && cargo build --release --locked  # embeds it
```

- A **release build fails** with a message that names the missing `frontend/dist/index.html` and the
  commands above. `./run.sh build --release` and `.\run.ps1 build -Release` build the frontend first.
- A **development build without the frontend** compiles with a warning and serves the API only; the
  root answers `503` with a plain-text explanation. Build the frontend once to get the interface, or
  use the Vite server (`npm run dev` in `frontend/`), which proxies `/api` (REST and the
  WebSocket) to the backend on `127.0.0.1:8790` (set `SWR_BACKEND_URL` for another port).
- The crate is compiled again when the frontend build changes: `build.rs` reports a stamp of the
  names, sizes and times of the files. After `npm run build`, run `cargo build` again to embed it.
- CI builds the frontend in the `rust` job before the release build ([ci.md](ci.md)).
- The binary and the interface report the same version: the workspace version is the single source,
  `frontend/package.json` mirrors it, and a test fails when they differ.

## Release artifacts

The downloadable archives are built by `scripts/build-linux.sh` and `scripts/build-windows.ps1`; see
[release-artifacts.md](release-artifacts.md).

## Profiles

Defined in the root `Cargo.toml`. Panic strategy is `unwind` in both: a failure in a later stage must
be isolated without stopping acquisition ([data-flow](../architecture/data-flow.md), rule 8); changing
it requires an ADR.

| Profile | Settings | Reason |
|---|---|---|
| `dev` | `opt-level 0`, `debug = "line-tables-only"`, debug assertions and overflow checks on | Fast compilation; backtraces with line numbers |
| `release` | `opt-level 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, no debug info, `incremental = false` | Speed of the DSP paths; smaller binary; deterministic output. Thin LTO keeps link time acceptable on a Raspberry Pi |

**Live reception needs the `release` profile.** On a Raspberry Pi 4 (task 238, 2026-11-15) the GOES
HRIT demodulator runs at 1.6× real time at 3 MS/s in `release` (212 ns per input sample, 64 % of one
core, `cargo bench -p swr-plugin-goes-hrit --features test-support --bench demodulator`); a `dev`
build of the application lost samples one second after the reception started (processing queues at
100 %). A `dev` build logs a `Warning` at startup (*development build without optimizations*), and
`./run.sh run` / `.\run.ps1 run` without `--release` / `-Release` print the same note.

Measured on Windows x86_64, Rust 1.99.1, 2026-11-11 (skeleton of 8 crates, no dependencies; these
numbers say nothing about the final application and must be re-measured when real code exists):
clean release build about 4 s, binary 126,976 bytes; dev binary 141,824 bytes. Alternatives
(`lto = "fat"`, other codegen units) were not compared yet: there is no workload to justify them
(task 132 owns optimization).

## Feature flags

- One Cargo feature per SDR driver, declared in `swr-sdr-hal` and forwarded under the same name by
  `crates/app` (task 035): `driver-rtlsdr`, `driver-airspy` (Airspy and Airspy Mini share one
  library), `driver-soapysdr`, `driver-simulated`. Table and rules:
  [../modules/swr-sdr-hal.md](../modules/swr-sdr-hal.md#build-features).
- Names are lowercase, hyphen-separated and prefixed by the kind: `driver-<name>`.
- Features are additive and never change the behavior of another feature. A build with no driver
  feature is valid (`--no-default-features`); the drivers are then reported as `Unsupported`. The
  default set is `driver-simulated` (task 046), which needs no native library.
- Examples: `cargo build --features driver-airspy`; `cargo test -p swr-sdr-hal --all-features` (needs
  the three native libraries).
  A driver feature that links a native library needs that library on the build machine
  ([linking policy](../modules/swr-sdr-hal.md#linking-policy)): `driver-airspy` links libairspy
  (`libairspy-dev` on Linux; on Windows the official build named by `SWR_AIRSPY_LIB_DIR`, with its
  directory on `PATH` to run the binary or the tests); `driver-rtlsdr` links librtlsdr, the RTL-SDR
  Blog library (on Linux built from its release tag, see the device document; on Windows the release's
  build named by `SWR_RTLSDR_LIB_DIR`, with its directory on `PATH`); `driver-soapysdr` links SoapySDR
  0.8 (`libsoapysdr-dev` on Linux; on Windows a build of the operator's own named by
  `SWR_SOAPYSDR_LIB_DIR`, not tested, [soapysdr.md](../hardware/soapysdr.md#library)). The run scripts install them on
  request where they can ([setup.md](setup.md)); versions and sources:
  [../hardware/airspy.md](../hardware/airspy.md#library), [../hardware/rtl-sdr.md](../hardware/rtl-sdr.md#library).

## Targets

Tier information from the Rust platform support page (https://doc.rust-lang.org/rustc/platform-support.html,
read 2026-11-11): all three targets are Tier 1 with host tools.

| Platform | Target triple | Notes |
|---|---|---|
| Linux x86_64 | `x86_64-unknown-linux-gnu` | Build tools per [setup.md](setup.md) |
| Linux ARM64 (Raspberry Pi 3/4/5 with a 64-bit OS) | `aarch64-unknown-linux-gnu` | Native build on ARM64, or cross build |
| Windows x86_64 | `x86_64-pc-windows-msvc` | Visual Studio Build Tools; native build |

Commands (identical on every host; `--locked` makes a stale `Cargo.lock` an error):

```bash
cargo build --workspace --locked                      # dev profile, host platform
cargo build --workspace --release --locked            # release profile, host platform
rustup target add aarch64-unknown-linux-gnu
cargo build --release --locked --target aarch64-unknown-linux-gnu   # needs an ARM64 linker
```

For the ARM64 cross build from an x86_64 Linux host install a cross linker (Debian/Ubuntu:
`gcc-aarch64-linux-gnu`) and set `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc`.
Both ARM64 routes were executed in task 126 and are recorded in
[../hardware/platform-linux-arm64.md](../hardware/platform-linux-arm64.md): the native build on a
Raspberry Pi 4 (Debian 13, Rust 1.100) and the cross build from x86_64 Linux (WSL Ubuntu) with
`gcc-aarch64-linux-gnu` as the linker and the web interface built beforehand. The cross build needs no
sysroot without driver features; with `driver-airspy` or `driver-rtlsdr` it needs the ARM64 libraries
(`SWR_<LIB>_LIB_DIR`) and was not executed by hand; the release build does it in its container
([release-artifacts.md](release-artifacts.md#linux-arm64)). Compiling for a target is not a support declaration;
reception on a board is declared only by tasks 127 and 128.
The Raspberry Pi 5 is expected to run the same build but is not tested.

## Version and build number

Format `MAJOR.MINOR.PATCH.BUILD` ([ADR-012](../architecture/decisions/ADR-012-version-and-build-number.md)).
`MAJOR.MINOR.PATCH` is the tracked workspace version. `BUILD` is never tracked; `crates/app/build.rs`
produces it on every compilation of the application crate:

1. `SWR_BUILD_NUMBER`, when set, is used unchanged and the counter is left alone. CI sets it to the
   workflow run number (the runner also sets `CI`, so the build kind is `ci`); a number allocated on
   the developer PC and passed to an archive or cross build keeps the kind `local`.
2. Otherwise the persistent per-user counter is incremented under an exclusive file lock
   (`std::fs::File::lock`, so parallel builds never share a number). It lives outside every working
   tree, so a fresh `git archive` folder or a new WSL folder no longer restarts the number at 1:
   `SWR_BUILD_COUNTER_FILE`, else `%LOCALAPPDATA%\SatWebReceiver\build-number` on Windows, else
   `$XDG_DATA_HOME/SatWebReceiver/build-number` or `~/.local/share/SatWebReceiver/build-number`. A new
   counter starts above `max(1000, the old .build/build-number)` (the first number is at least 1001)
   and never goes backwards; the build prints a warning the first time it seeds a counter. The build
   kind is `local`.
3. With `SWR_BUILD_NUMBER_FREEZE=1` the counter is read but not incremented.
4. A counter failure (unreadable file, invalid content) never fails the build: a warning is printed and
   the number is `0`, kind `local`.

The binary also carries the short commit hash (`-dirty` when the tree has changes, `unknown` outside a
Git checkout without `SWR_BUILD_COMMIT`) and, for local builds, a host tag: `h` plus five hex digits of a hash of the machine
identifier (Windows `MachineGuid`, Linux `/etc/machine-id`). Host name and user name are never used, and
no timestamp is embedded. `--version` prints, for example,
`SatWebReceiver 0.1.0.137 (a1b2c3d-dirty, local h3f9a2)`; the startup log line carries the same data.

`SWR_BUILD_COMMIT` (7 to 40 hexadecimal digits, shortened to 7) supplies the commit id when there is no `.git`, as in a
build from `git archive` or a cross build on another host, and wins over Git when both exist; an invalid value
is ignored with a build warning. Pass it as `SWR_BUILD_COMMIT=$(git rev-parse HEAD)` taken before exporting
the archive. It is not a secret and appears in `--version`.

Every `cargo build`, `cargo test`, `cargo clippy` or `cargo run` that recompiles the application crate
advances the number; that is intended. To avoid advancing it from an editor, set
`SWR_BUILD_NUMBER_FREEZE=1` for rust-analyzer. `.vscode/` is not tracked, so this is a per-developer
setting:

```json
{ "rust-analyzer.cargo.extraEnv": { "SWR_BUILD_NUMBER_FREEZE": "1" } }
```

**One number everywhere.** The number is generated once into the binary (`BuildInfo`); `--version`, the
startup log line, the API (`/api/system/info`, `build.number`), the About/dashboard general information and
the menu footer all read that value. The web interface has no second copy: it shows `MAJOR.MINOR.PATCH`
from `package.json` plus `build.number` from the API.

**Rule of increment.** The number advances whenever Cargo runs the build script of the application crate,
which it does on every compilation of that crate (`cargo build`, `run`, `test`, `check`, `clippy`): the
script has no way to tell a binary build from a check, so every such invocation counts, as the owner asked
(every build, test or final). `SWR_BUILD_NUMBER_FREEZE=1` reads without advancing.

**Allocating a number for a deploy.** A build made where the counter is not (an archive folder, WSL,
another host) must receive the number from the PC:

```sh
export SWR_BUILD_NUMBER=$(python scripts/next-build-number.py)   # allocates the next number and prints it
export SWR_BUILD_COMMIT=$(git rev-parse HEAD)
```

`python scripts/next-build-number.py --peek` prints the last number without allocating. The script uses
the same file and the same lock as `build.rs`, so the two never collide. For a WSL cross build run the
script on Windows and pass the value into the WSL command (`wsl -e env SWR_BUILD_NUMBER=1431 cargo ...`).
A Linux host without that variable has its own counter, seeded at 1001, and prints the seed warning:
never deploy such a number.

To reset the counter delete the file (the next build starts again above `max(1000, old .build/build-number)`);
the number must not be reset in normal work.

## Reproducible builds

`Cargo.lock` is committed and CI builds with `--locked`; the toolchain is pinned by
`rust-toolchain.toml`; the version string comes from the package version. Official builds are reproducible for a given commit and
`SWR_BUILD_NUMBER`; local builds are not, by design (see below). On Windows MSVC the linker
embeds a build-dependent timestamp and debug GUID; `.cargo/config.toml` passes `/Brepro` for
`x86_64-pc-windows-msvc` to remove it. Without it two clean release builds differed in 19 bytes.
Checked on Windows x86_64: two clean release builds are byte-identical (SHA-256 `2313123e...`).
Linux reproducibility was not checked. Note that `RUSTFLAGS` in the environment replaces the
`rustflags` of `.cargo/config.toml`.

## Verification status of this document

| Item | Result |
|---|---|
| `dev` and `release` builds with `--locked`, Windows x86_64 | Executed, passed |
| `release` build with the frontend embedded (task 024), Windows x86_64 | Executed, passed |
| `release` build without `frontend/dist` | Executed: fails with the documented message |
| Build number: increment, freeze and `--version` on Windows x86_64 | Executed, passed |
| Build number on Linux and in CI | Not executed: no machine or remote in this session |
| `--locked` with an out-of-date `Cargo.lock` | Executed: build fails as expected |
| `cargo check --target aarch64-unknown-linux-gnu` from Windows | Executed, passed (type check only) |
| ARM64 release link, cross from x86_64 Linux (WSL) | Executed, passed: ELF aarch64 binary (task 126) |
| ARM64 release archive with the driver features, cross in the builder image (task 138) | Executed, passed ([release-artifacts.md](release-artifacts.md#linux-arm64)) |
| ARM64 debug and release builds, native on a Raspberry Pi 4 | Executed, passed (task 126) |
| Linux x86_64 builds and level 1 tests (WSL Ubuntu) | Executed, passed (task 126) |
| CI run | Not executed: the repository has no remote yet |
