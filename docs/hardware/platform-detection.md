# Hardware — platform detection runs

Record of the level 2 test of the platform detection (task 153): `crates/swr-core/tests/hw_platform.rs`,
run on the machine itself. A run checks that the board is identified, that its profile is selected
without the fallback, and that cores, memory, SIMD and the storage class are read; on Linux it also
checks that the captured sources replay into the same description. Requirements and selection rules:
[../requirements/platforms.md](../requirements/platforms.md#performance-profiles).

A successful run is not a declaration of support for the platform (that is Phase 13, tasks 126–131).

## How to run

On the board, from a checkout of the repository (a native build with the Rust toolchain of the
project):

```bash
SWR_HW_EXPECTED_PROFILE=raspberry_pi_4 SWR_HW_CAPTURE=/tmp/raspberry-pi-4-captured.txt cargo test -p swr-core --test hw_platform -- --ignored hw_ --nocapture
```

`SWR_HW_EXPECTED_PROFILE` is the profile the machine must get. The test prints the description and a
capture of the sources in the format of `tests/data/platform/`; `SWR_HW_CAPTURE` also writes it to a
file, which can replace the reconstructed sample of that board. The storage class is read for the
data directory, by default the current directory; when the checkout is on a memory file system
(`/tmp` is `tmpfs` on Raspberry Pi OS 13), set `SWR_HW_DATA_DIR` to a directory on the board storage,
such as `$HOME`.

The profiles of the Raspberry Pi boards need a 64-bit operating system (64-bit userland and
toolchain, `aarch64`). On a 32-bit system (`armv7`, even with a 64-bit kernel) detection identifies
the board but selects the Raspberry Pi 3 profile as fallback (`unsupported_platform`), as the
selection rules state.

## Runs

| Date | Machine | Operating system | Expected profile | Result | Notes |
|---|---|---|---|---|---|
| 2026-11-11 | Desktop `x86_64` (product `DC2C-T`), 4 cores / 8 threads, 16 GB | Windows 11 (26100) | `windows_computer` | Passed | SSE4.2 and AVX2 detected, no AVX-512; storage class `unknown` (not determined on Windows in this version) |
| 2026-11-11 | Raspberry Pi 3 Model B+ Rev 1.3, 1 GB, SD card | Debian 13 (Raspberry Pi OS) 64-bit | `raspberry_pi_3` | Passed | 4 cores, NEON, storage `sd_card`; capture in `tests/data/platform/raspberry-pi-3-model-b-plus.txt`. A first attempt from a checkout under `/tmp` (`tmpfs`) failed only on the storage check |
| 2026-11-11 | Raspberry Pi 4 Model B Rev 1.4, 2 GB, SD card | Raspbian 11 32-bit (`armv7` userland, 64-bit kernel) | `raspberry_pi_3` fallback, `unsupported_platform` | Behaves as specified | Not a supported system: board `raspberry_pi_4`, 4 cores, storage `sd_card` read; architecture `arm` gives the fallback, NEON not probed on `armv7`. Does not replace the 64-bit run |
| 2026-11-11 | Raspberry Pi 4 Model B Rev 1.2, 2 GB, SD card | Raspberry Pi OS 64-bit | `raspberry_pi_4` | Passed | 4 cores, NEON, storage `sd_card`; capture in `tests/data/platform/raspberry-pi-4-model-b.txt` |
| — | Raspberry Pi 5 | Raspberry Pi OS 64-bit | `raspberry_pi_5` | Not tested | No board available for tests (owner, 2026-12-24); detection covered only by the reconstructed sample |
| — | Linux `x86_64` computer | — | `linux_computer` | Pending | |
