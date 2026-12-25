# Release artifacts

The files an end user downloads: one archive per platform, with a SHA-256 checksum, built by one
command from a committed revision. Development builds are in [build.md](build.md). The same commands
end by making the Debian package or the Windows installer from the archive
([packaging.md](../operations/packaging.md)); publishing is task 174.

## Linux x86_64

```bash
scripts/build-linux.sh          # on a Linux x86_64 host with Docker, git, curl, tar, sha256sum
scripts/smoke-test-linux.sh <artifact.tar.gz> --image debian:bullseye-slim
```

No Rust or Node on the host: the interface is built in a `node:24` container and the program in the
builder image `packaging/linux/builder.Dockerfile` (Debian 11 pinned by digest, packages from a
`snapshot.debian.org` date, Rust toolchain by version). The script builds `git archive` of
`SWR_BUILD_COMMIT` (default `HEAD`), never the working tree. Variables: `SWR_BUILD_NUMBER`
(ADR-012; under WSL it must be given, from `python scripts/next-build-number.py` on Windows),
`SWR_BUILD_COMMIT`, `SWR_BUILD_WORK` (caches), `SWR_OUT_DIR`, `CARGO_BUILD_JOBS`.

The host script and the files of `packaging/linux/` come from the working tree; the sources of the
program come from the commit.

### Contents

| Path | Content |
|---|---|
| `satwebreceiver` | The program, with the web interface embedded |
| `lib/` | `libusb-1.0.so.0`, `libairspy.so.0`, `librtlsdr.so.0`, built from pinned sources |
| `udev/` | Device rules of Airspy and RTL-SDR |
| `licenses/` | The project licence, `THIRD-PARTY-NOTICES.md`, `native/`, `rust/` (with `INDEX.txt`), `web/` |
| `BUILD-INFO` | Name, commit, commit date, build number, toolchain, features, glibc, source checksums |
| `README.txt` | How to run it and give a user access to the receiver |

Beside the archive: `<name>-library-sources.tar.gz`, the unmodified sources of the three bundled
libraries (libusb is LGPL-2.1-or-later and librtlsdr GPL-2.0-or-later), and a `.sha256` for each.

### Decisions

- **Features:** default plus `driver-airspy` and `driver-rtlsdr`; SoapySDR is left out (its device
  modules are chosen and installed by the operator). `rtl_tcp` and SpyServer need no library.
- **Baseline:** glibc 2.31 or newer (Debian 11, Raspberry Pi OS Bullseye 64-bit, Ubuntu 22.04); the
  build fails when a symbol needs a newer one. CPU: x86-64-v1, the default of the target, with no
  `-C target-cpu`: the `swr-dsp` kernels use only SSE2 and have no run-time dispatch to add.
- **Linkage:** the three USB libraries are linked dynamically and bundled, found through `$ORIGIN`
  run paths, so a user can replace them (the LGPL condition). `libudev` is the only system library
  libusb needs; `libc`, `libm`, `libgcc_s` come from the system.
- **Date and version:** `--version` and the interface show the version, the build number and the
  commit ([ADR-012](../architecture/decisions/ADR-012-version-and-build-number.md) forbids a
  timestamp in the binary); the commit date is in `BUILD-INFO`.
- **Reproducible:** two builds of one commit with one build number give identical archives: sorted
  entries, owner 0, modification time of the commit, `gzip -n`, and `SOURCE_DATE_EPOCH` set to the
  commit time, which the embedded web files carry instead of their build time.

### Smoke test

`scripts/smoke-test-linux.sh` runs in a new container with nothing installed (`--image`) or on the
machine itself. It verifies the checksum, that the three libraries are loaded from `lib/`,
`--version` against `BUILD-INFO`, that the interface and its script are served, the build number in
the API, and, with a temporary data directory, connects the simulated receiver, records a few seconds
from it (samples must flow) and stops the program cleanly.

## Linux ARM64

```bash
scripts/build-linux.sh --arch arm64     # on the same x86_64 host: cross compiled
scripts/smoke-test-linux.sh <artifact.tar.gz> --image debian:bullseye-slim --platform linux/arm64
```

One artifact for the Raspberry Pi 3 and 4 with a 64-bit system (the Raspberry Pi 5 is expected to run
it; not tested). Same builder image (with the `arm64` packages and cross compiler of Debian 11), same
features, contents and glibc baseline as x86_64. CPU baseline: plain ARMv8-A, the default of the
target and of the cross compiler, which the Cortex-A53 runs; no `-C target-cpu`, and the NEON kernels
of `swr-dsp` are part of the baseline, so there is no run-time dispatch to add. Emulated smoke test:
`qemu-user` through Docker (`--platform linux/arm64`).

## Windows x86_64

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build-windows.ps1
powershell -ExecutionPolicy Bypass -File scripts/smoke-test-windows.ps1 <artifact.zip>
```

Needs git, Node.js 24, rustup and the Visual Studio Build Tools (C++ workload) on Windows 64-bit. It
builds `git archive` of a commit, like the Linux script, with the same variables. The archive holds
`satwebreceiver.exe` and, beside it, `libusb-1.0.dll`, `pthreadVC3.dll`, `airspy.dll`, `rtlsdr.dll`,
`licenses\`, `BUILD-INFO` and `README.txt`; `<name>-library-sources.zip` holds the sources of the four
libraries.

- **Libraries built from source** (libusb, pthreads4w, libairspy, rtl-sdr-blog, pinned by SHA-256):
  the official Windows builds need `msvcr100.dll` or `vcruntime140.dll`, which a clean Windows does not
  have and whose redistribution terms are not among the accepted licences.
- **C runtime:** static (`/MT`, `+crt-static`); the build fails when a file needs a redistributable
  runtime or a library that is neither bundled nor part of Windows.
- **DLL search order:** the program is linked with `/DEPENDENTLOADFLAG:0xA00`, so the libraries it
  loads at start come only from its own directory and System32.
- **Version resource:** file and product version `MAJOR.MINOR.PATCH.BUILD`, written by
  `crates/app/build.rs` for every MSVC build (no resource compiler, no dependency).
- **USB driver:** WinUSB, installed by the user ([windows-usb-drivers.md](../operations/windows-usb-drivers.md)).
  The program installs no driver.
- **Code signing:** none; the executable is unsigned, so SmartScreen may warn. Open item of task 174.

The smoke test runs with a `PATH` holding only Windows, on the loopback address, and checks the
checksum, `--version` and the file version against `BUILD-INFO`, the four libraries loaded from the
program directory, the interface, the API, that both hardware drivers are `Available`, and a recording
from the simulated receiver. It ends the program it started (a forced stop).

## CI

`.github/workflows/release-builds.yml` (manual dispatch or a `v*` tag) runs the same scripts and
keeps the files as workflow artifacts; it publishes nothing. The build number is the workflow run
number ([ADR-012](../architecture/decisions/ADR-012-version-and-build-number.md)) unless the input
`build_number` gives one. A tag build takes the run number, which is smaller than the numbers of the
development computers: task 174 decides the numbering of published releases. The workflow has not run:
the repository has no remote.
