# Platform samples

Detection sources of one machine per file, read by `crates/swr-core/tests/platform_detection.rs`
(task 153). Each file holds what the detection reads on that machine; the test runs the detection and
the profile selection on it with the SIMD answer the file gives.

Format: `#` comment lines; header lines `@family`, `@architecture`, `@product` (firmware product
name), `@simd` (space separated: `neon`, `sse4.2`, `avx2`, `avx512f`), `@data_dir` and
`@link <path> -> <target>` (a resolved symbolic link, such as `/sys/dev/block/<major>:<minor>`); then
`=== <path>` followed by the content of that file, `\0` standing for a NUL character.

| File | Machine | Origin |
|---|---|---|
| `raspberry-pi-3-model-b.txt` | Raspberry Pi 3 Model B, data on the SD card | Reconstructed |
| `raspberry-pi-3-model-b-plus.txt` | Raspberry Pi 3 Model B+ 1 GB, 64-bit, data on the SD card | Captured 2026-11-11 |
| `raspberry-pi-4-model-b.txt` | Raspberry Pi 4 Model B 2 GB, 64-bit, data on the SD card | Captured 2026-11-11 |
| `raspberry-pi-4-usb-ssd.txt` | Raspberry Pi 4 Model B 4 GB, booted from a USB SSD | Reconstructed |
| `raspberry-pi-5-model-b.txt` | Raspberry Pi 5 8 GB, booted from NVMe | Reconstructed |
| `unknown-arm64-board.txt` | RK3399 board without a profile, data on eMMC | Reconstructed |
| `linux-x86-64-desktop.txt` | `x86_64` desktop, 4 cores with SMT, data on a SATA SSD | Reconstructed |
| `linux-x86-64-server.txt` | `x86_64` server, two packages, data on a rotational disk | Reconstructed |
| `raspberry-pi-4-restricted.txt` | Raspberry Pi 4 where only the device tree model is readable | Synthetic edge case |
| `arm64-no-sources.txt` | Linux ARM64 with no readable source | Synthetic edge case |

**Reconstructed** samples follow the formats the Linux kernel and the Raspberry Pi firmware document
(`/proc/cpuinfo`, `/proc/meminfo`, `proc(5)` `mountinfo`, device tree `model` and `compatible`); they
were not copied from a real machine. A capture made on real hardware by the `hw_` test
(`SWR_HW_CAPTURE`, [docs/hardware/platform-detection.md](../../../docs/hardware/platform-detection.md))
replaces the reconstructed file of that board, with its origin changed to **Captured** and the date.
Serial numbers in a capture are replaced by zeros before committing.
