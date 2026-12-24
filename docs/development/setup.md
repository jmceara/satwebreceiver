# Environment setup

Prepare a development machine. Versions: [dependencies.md](dependencies.md). Commands after
setup: [build.md](build.md).

**Verification status.** Only the Windows x86_64 steps were exercised in practice (2026-11-10).
Linux x86_64 and Linux ARM64 steps follow the standard tool documentation and are **not verified**
on those systems yet; native verification happens in tasks 013 and 018.

## Common

1. Install Git.
2. Install `rustup`, then in the repository run `rustup show`: `rust-toolchain.toml` installs
   stable with `rustfmt` and `clippy`.
3. Install Node.js 24 LTS (npm 11 is bundled).
4. Install the Rust tools: `cargo install cargo-deny --locked` (licenses, advisories).
5. Enable the commit template: `git config commit.template .gitmessage`.

Frontend (project in `frontend/`, described in [../modules/frontend.md](../modules/frontend.md)): after
cloning run `npm ci` in `frontend/`. The scripts `npm run dev`, `lint`, `typecheck`, `test` and `build`
need no network after the installation. The development server listens on `127.0.0.1:5173` only.

## Windows x86_64 (verified)

Install Visual Studio 2022 Build Tools 17.14 with the "Desktop development with C++" workload (MSVC
and Windows SDK), required by `rusqlite` bundled SQLite. Use PowerShell or Git Bash.

## Linux x86_64 (not verified)

Debian/Ubuntu: `sudo apt install build-essential pkg-config git curl`. Other distributions: a C
compiler (GCC or Clang), `make`, `pkg-config`.

## Linux ARM64, Raspberry Pi 3/4/5 (native build verified on a Raspberry Pi 4)

64-bit operating system required. The Raspberry Pi 5 is expected to work but is not tested. Same packages as Linux x86_64. Prefer building on a faster
machine or in CI; a native build on a Pi 3 is slow and memory-limited. SDR driver packages are added
in Phase 4.

## Run scripts

`run.sh` (Linux x86_64 and ARM64, Raspberry Pi OS 64-bit, Debian, Ubuntu) and `run.ps1` (Windows
x86_64) are the single entry point to check the dependencies, build and run the station. Run them from
the repository root:

```bash
./run.sh            # check, build if needed, start the application
./run.sh check      # dependencies only; installs nothing
./run.sh build --release
./run.sh test       # the same checks as CI
```

```powershell
.
un.ps1           # same commands on Windows
.
un.ps1 build -Release -Target linux-arm64   # cross build through WSL
```

| Command | Effect |
|---|---|
| `run` (default) | Dependency check, build, print the version, start the application; arguments after `--` (`.
un.ps1 run -AppArgs ...` on Windows) go to the application |
| `build` | Backend through `cargo build --workspace --locked`; the frontend (`npm ci`, `npm run build`) only when `frontend/package.json` exists and its sources changed |
| `test` | `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, and the frontend lint, types and tests when it exists |
| `check` | Report every dependency as present (with version), `[MISSING]` (required) or `[optional]`; exit code 1 when a required item is missing |
| `clean` | `cargo clean` and removal of `frontend/dist` and `dist`; the build counter (per user, outside the checkout) is kept |
| `version` | Print the version of the built binary ([build.md](build.md#version-and-build-number)) |
| `help` | Usage |

**Dependencies checked.** Defined once at the top of each script, from [dependencies.md](dependencies.md):
Rust at least the `rust-version` of `Cargo.toml`; a C compiler and `pkg-config` (Linux) or the Visual
Studio 2022 Build Tools C++ workload (Windows); Node.js 24.15 and npm, required only once the frontend
project exists; Git (optional, for the revision in the version string). The SDR libraries of a driver
feature (`libairspy`, `librtlsdr`, `libiio`, `SoapySDR`) are checked only when that feature is passed
with `--features` (for example `--features driver-airspy`; `-Features driver-airspy` in `run.ps1`). On
Linux the script offers the distribution package (`libairspy-dev`; for `driver-rtlsdr`, the supported
RTL-SDR Blog library built by `scripts/install-rtlsdr-blog.sh`, not the upstream `librtlsdr-dev`,
[../hardware/rtl-sdr.md](../hardware/rtl-sdr.md#operating-system-prerequisites)). On
Windows, for the drivers that have one (`driver-airspy`, `driver-rtlsdr`), `run.ps1` offers to download
the library's official Windows build, checks its SHA-256 and unpacks it into
`%LOCALAPPDATA%\SatWebReceiver\native\<library>` (no administrator rights; `SWR_AIRSPY_LIB_DIR` or
`SWR_RTLSDR_LIB_DIR` overrides the place); it then points the build at that directory and adds it to
the `PATH` of the processes it starts. Sources and checksums:
[../hardware/airspy.md](../hardware/airspy.md#library), [../hardware/rtl-sdr.md](../hardware/rtl-sdr.md#library).

**SDR drivers by default** (task 230). Without `--features` (`-Features`), a native `run`, `build` or
`test` includes each implemented hardware driver whose library is already installed — `driver-airspy` and
`driver-rtlsdr`; on Windows the library files in their directory above, on Linux the `pkg-config` module —
and prints which drivers are included and which are not and why. A driver whose library is missing is
offered for installation, with an explicit yes as for every item: on Windows the official build above; on
Linux the distribution package for `driver-airspy` and, for `driver-rtlsdr`, the RTL-SDR Blog library
(rtl-sdr.com) built from its checked tag by `scripts/install-rtlsdr-blog.sh`
([../hardware/rtl-sdr.md](../hardware/rtl-sdr.md#operating-system-prerequisites)). Declined, or without a
terminal, the build goes on without that driver. Without that, a plugged receiver is never
listed: a build without its driver reports the driver `Unsupported`. A feature list given explicitly, even
empty (`-Features ''`, `--features ""`), is used as it is; cross builds (`--target`) include no driver unless
asked.

**Installation is always confirmed.** For each missing required item the script prints the exact
command (`apt-get install` on Debian-based systems, the official `rustup` installer, `rustup target
add`, `winget install` on Windows) and runs it only after an explicit "y". Commands that need
administrator rights say so. There is no `--yes` option. Without a terminal (CI, pipes) nothing is
installed and the script exits with the list of missing items. Node.js on Linux is installed from the
distribution packages, which may be older than the required version; the script then reports the
version problem and points to Node.js 24 LTS instead of adding a third-party repository.

**Cross build from Windows.** `.\run.ps1 build -Target linux-arm64` (or `linux-x64`) checks that WSL
and a distribution exist, runs `./run.sh build --target linux-arm64` inside the first distribution on
the same checkout, and leaves the artifact in `dist/linux-arm64/`. `run.sh` uses its own target
directory (`target/cross`), so the Windows and Linux outputs do not mix. It needs, inside WSL, the
Rust toolchain, the `aarch64-unknown-linux-gnu` target and `gcc-aarch64-linux-gnu`. When driver
features are requested it also needs the ARM64 sysroot with the SDR libraries (`SWR_ARM64_SYSROOT`,
defined by task 138); until then the command lists what is missing instead of producing a binary
without drivers. The build number is not shared with WSL (its home has its own counter): pass the number
allocated on Windows with `SWR_BUILD_NUMBER` ([build.md](build.md#version-and-build-number)).

**Verification status.**

| Item | Result |
|---|---|
| `run.ps1` check, help, build, version, `check -Target` on Windows 11 x86_64 | Executed, passed |
| `run.sh` help, check, argument errors in Git Bash (Windows) | Executed, passed |
| `run.sh check` in WSL Ubuntu 24.04 x86_64, non-interactive: reports missing Rust, pkg-config, Node.js 18 and installs nothing | Executed, passed |
| `run.sh` installation with confirmation, build and run on Linux | Not executed: no prepared Linux host in this session |
| Raspberry Pi OS 64-bit, clean Windows install, WSL ARM64 cross build | Not executed (manual tests of the task, hardware and clean hosts required) |
| ShellCheck and PSScriptAnalyzer | Not executed locally (not installed); run by the `scripts` CI job |
