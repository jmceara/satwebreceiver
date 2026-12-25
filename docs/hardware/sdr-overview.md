# SDR overview

Overview of the SDR Hardware Abstraction Layer and of the receivers it is planned to support.
Structure, FFI rules and linking policy of the crate:
[../modules/swr-sdr-hal.md](../modules/swr-sdr-hal.md). Requirements:
[../requirements/sdr-hal.md](../requirements/sdr-hal.md). Decision:
[ADR-009](../architecture/decisions/ADR-009-sdr-hal-native-drivers.md) (Accepted 2026-11-25, from the [campaign results](#campaign-results)).

## SDR-HAL in one paragraph

The rest of the system knows one device contract. Each receiver family is reached through a driver
of `swr-sdr-hal`; native libraries are called through FFI isolated inside each driver. Every driver
is a build feature: a binary built without it still lists the driver, with the state `Unsupported`.
Only `swr-device` opens devices; it runs the acquisition on a dedicated thread
([../architecture/threading.md](../architecture/threading.md)). Each device reports its real
capabilities; a feature a device does not have is `Unsupported`, never simulated.

## Driver table

| Device | Driver | Native library | License of the library | Build feature | Implemented by | Real-hardware test |
|---|---|---|---|---|---|---|
| RTL-SDR Blog V3 | `rtlsdr` | librtlsdr (RTL-SDR Blog library V1.4.0) | GPL-2.0-or-later | `driver-rtlsdr` | task 040 | Campaign passed on Windows x86_64, 2026-11-25 ([rtl-sdr.md](rtl-sdr.md#real-hardware-tests)); Linux not tested |
| Airspy (R0/R2) | `airspy` | libairspy | BSD-3-Clause | `driver-airspy` | task 041 | Not tested: no unit (nothing is taken from the Mini) |
| Airspy Mini | `airspy` | libairspy | BSD-3-Clause | `driver-airspy` | task 042 | Campaign passed on Linux ARM64 (Raspberry Pi 4), 2026-11-25; Windows x86_64, 2026-11-12 ([airspy.md](airspy.md#real-hardware-tests)) |
| Other devices with a SoapySDR module (optional) | `soapysdr` | SoapySDR | BSL-1.0 (device modules: own licenses) | `driver-soapysdr` | task 161 | Not tested: no device declared ([soapysdr.md](soapysdr.md#tests)) |
| Simulated device (no hardware) | `simulated` | none | — | `driver-simulated` | task 046 | Not applicable |
| IQ file source: SigMF recordings and raw IQ files (playback, no hardware) | `file` | none | — | `driver-file` | task 065 | Not applicable |
| Remote RTL-SDR served by rtl_tcp ([ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md), [rtl-tcp.md](rtl-tcp.md)) | `rtltcp` | none (pure Rust, TCP; in the default build) | — | `driver-rtltcp` | task 281 | Not tested: no server version declared ([rtl-tcp.md](rtl-tcp.md#real-hardware-tests)) |
| Remote RTL-SDR, Airspy One or Airspy HF+ served by SpyServer ([ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md), [spyserver.md](spyserver.md)) | `spyserver` | none (pure Rust, TCP; in the default build) | — | `driver-spyserver` | task 282 | Not tested: no server version declared ([spyserver.md](spyserver.md#real-hardware-tests)) |
| Remote receiver served by SoapyRemote (planned, ADR-034) | `soapysdr` (`remote` module) | SoapySDR, SoapyRemote | BSL-1.0 | `driver-soapysdr` | task 285 | Not tested |
| Remote receiver served by SDR++ Server (optional, on hold, ADR-034) | `sdrpp` | none (pure Rust, TCP) | — | `driver-sdrpp` | task 286 | Not tested |

Licenses as verified in [../compliance/third-party.md](../compliance/third-party.md#native-libraries-linked-phase-4).
State today: the simulated driver (task 046; in the default build,
[description](../modules/swr-sdr-hal.md#simulated-driver)), the Airspy driver (tasks 041 and 042: Airspy R0/R2
and Airspy Mini, feature `driver-airspy`, [airspy.md](airspy.md)) and the RTL-SDR driver (task 040, feature
`driver-rtlsdr`, [rtl-sdr.md](rtl-sdr.md)) and the rtl_tcp client (task 281, feature `driver-rtltcp`, in the default build,
[rtl-tcp.md](rtl-tcp.md)) and the SpyServer client (task 282, feature `driver-spyserver`, in the default build,
[spyserver.md](spyserver.md)) and the optional SoapySDR driver (task 161, feature `driver-soapysdr`,
[soapysdr.md](soapysdr.md)) are implemented; each is `Unsupported` in a build without its feature. Compatibility is declared only after a level 2 test recorded in the
device document ([../development/testing.md](../development/testing.md#hardware-two-levels)), and only for the platform
of that run (the RTL-SDR Blog V3: Windows x86_64; the Airspy Mini: Windows x86_64 and Linux ARM64).

## Bias-T

A Bias-T powers an LNA or an active antenna through the antenna connector. Powering an input that is
short-circuited or not meant for it can damage equipment, so the behavior is one policy for every driver, owned
by `swr-device` ([policy](../modules/swr-device.md#bias-t-policy)):

| Aspect | Rule |
|---|---|
| Default | Off on every connect and for every new device |
| Switching on | Only by an operator command, or by the choice an operator command stored (`sdr.devices.<id>.biasTee`) |
| Support | Declared by the driver for the connected unit; a unit without a controllable Bias-T refuses the command, switching off included |
| Reported state | `Known` with provenance `read_back` (the driver reads the unit) or `commanded` (last command, never a measurement); `Unknown` while the device is not open |
| Release | Switched off on Disconnect and on shutdown |

What each device offers, from the driver's declaration at its task. A cell is filled only from the device
document with its source and date ([device documents](#device-documents)); until then the unit is not claimed to
have, or lack, anything:

| Device | Driver task | Bias-T declared | Read-back | Voltage / current / port | Real-hardware test |
|---|---|---|---|---|---|
| RTL-SDR Blog V3 | 040 | Supported: raw control of GPIO 0 for every RTL2832U unit ([rtl-sdr.md](rtl-sdr.md#bias-t)); refused off when the EEPROM forces it on | No (last commanded) | Not declared (the unit cannot tell its board); the V3 datasheet documents 4.5 V, about 180 mA | `hw_bias_tee` on a V3 (Windows, 2026-11-14): 5.045 V open circuit on, 0 V off and after shutdown |
| Airspy (R0/R2) | 041 | Supported ([airspy.md](airspy.md#bias-t)) | No (last commanded) | 4.5 V; current not documented | Not tested |
| Airspy Mini | 042 | Supported ([airspy.md](airspy.md#airspy-mini)) | No (last commanded) | 4.5 V; current not documented | `hw_bias_tee` (Windows, 2026-11-12): 4.51 V on, 0 V off; the campaign switched it on and off while streaming on a Raspberry Pi 4 (2026-11-25), status followed |
| Other (SoapySDR) | 161 | Supported only when the module reports a known receive Bias-T setting ([soapysdr.md](soapysdr.md#bias-t)) | No (last commanded) | Not declared: modules do not report them | Not tested |
| RTL-SDR over rtl_tcp | 281 | Supported only when the source declares `rtltcp.biasTeeFork` (command `0x0e`, [rtl-tcp.md](rtl-tcp.md#protocol)); `Unsupported` otherwise | No (last commanded; the protocol never answers) | Not declared | Not tested |
| Receiver over SpyServer | 282 | Unsupported: protocol 2.0.1700 has no Bias-T command ([spyserver.md](spyserver.md#capabilities)) | — | — | Not applicable |
| Simulated | 046 | `Full`: supported; `Minimal`: unsupported | `Full`: yes | None: "Simulated: no power is delivered." | Not applicable |

## Device documents

Capabilities, limits, Bias-T, library version, packages per platform, thread safety of the library
and the record of real-hardware tests live in one document per device, created by the driver task
(planned list in [INDEX.md](INDEX.md)). Numeric specifications (frequency ranges, sample rates,
gains) enter those documents only, with source and date; this overview carries none.

## Campaign results

Task 045: the common campaign ([testing.md](../development/testing.md#hardware-campaign)) on the priority
devices that were available. Result files in [results/README.md](results/README.md) (schema `swr-hardware-campaign/1`); the
full record of each device is in its document. A device is "tested" only for the platform of its run.

| Device | Status | Date | Host, library, firmware | Result |
|---|---|---|---|---|
| Airspy Mini …940B | **Tested** | 2026-11-25 | Raspberry Pi 4 Model B, Debian 13, Linux 6.18.60 aarch64; libairspy 1.0.12; firmware `AirSpy MINI v1.0.0-rc10-6-g4008185 2020-05-08` | Lossless at 3 and 6 MS/s in `cs16` and `cf32` (99.98–99.99 % of the nominal count, no loss in any counter); CPU of the process 22–24 % at 3 MS/s and 37–42 % at 6 MS/s; contract suite 223 checks, 0 violations; unplug detected in 4 ms; **replug not tested** (a soft replug left the unit unresponsive) ([result](results/2026-11-25-220434-airspy-940b-raspberry-pi-4.json)) |
| RTL-SDR Blog V3 …0020 | **Tested** | 2026-11-25 | Windows 11 x86_64; RTL-SDR Blog library V1.4.0; RTL2832U with R820T | Lossless up to 2.56 MS/s (one start-up counter gap per run); 2.88 MS/s 99.2 %, 3.0 MS/s 79.9 %, 3.2 MS/s 99.3 % with counter gaps (loss on the library side, not visible to the driver); contract suite 164 checks, 0 violations ([result](results/2026-11-25-221358-rtlsdr-0020-dev-pc-windows.json)) |
| Airspy Mini | Tested earlier | 2026-11-12 to 2026-11-15 | Windows 11 x86_64; libairspy 1.0.10 | Before the campaign existed: the driver's `hw_airspy_*` tests, 10 min and 60 min acquisitions, a live GOES-19 reception on the Raspberry Pi 4 ([record](airspy.md#real-hardware-tests)) |
| Airspy (R0/R2) | **Not tested** | — | — | No unit available. The same driver serves it; nothing is declared for it |
| PlutoSDR | **Withdrawn** | 2026-11-22 | — | Support removed by the owner (no Bias-T); reachable through the optional SoapySDR driver (task 161) |
| Any device on Linux x86_64 | **Not tested** | 2026-11-25 | WSL2 Ubuntu on the development PC | The campaign runner and its tests ran there against simulated units. USB passthrough to the WSL needs `usbipd-win` with administrator rights, which an unattended session does not have |
| RTL-SDR on Linux ARM64 | **Not tested** | 2026-11-25 | — | The Raspberry Pi 3 did not answer; the Raspberry Pi 4 with an RTL-SDR runs the owner's station and was left alone |
| SoapySDR driver | **Not tested** | 2026-12-23 | — | Driver implemented (task 161) and run through the library with a synthetic module; no receiver was available for it, so nothing is declared for any device ([record](soapysdr.md#tests)) |

## Comparison of the devices

From the campaign results above, on the platform of each run (the two devices were measured on different
hosts: the table compares the devices' behavior, not the hosts):

| Item | Airspy Mini (Raspberry Pi 4, Linux ARM64) | RTL-SDR Blog V3 (Windows x86_64) |
|---|---|---|
| Sample rates | 3 and 6 MS/s | 225 001 to 300 000 and 900 001 to 3 200 000 S/s |
| Highest lossless rate measured | 6 MS/s (the unit's maximum) | 2.56 MS/s |
| Formats delivered | `cs16`, `cf32` (12-bit converter) | `cu8` (8-bit) |
| Loss visible to the driver | Two counters (library and driver), both 0 | Only what the test counter shows; the library reports none |
| Longest wait between reads | 14–25 ms | 11–146 ms (the library's buffer, longest at the lowest rate) |
| CPU of the process, share of one core | 22–42 % (libairspy transfer threads dominate; the reading thread 1–5 %) | 0.0–1.0 % (Windows measure, order of magnitude) |
| Bias-T | 4.5 V, last commanded | GPIO 0 of the RTL2832U, last commanded |
| Reconnect while the process runs | 20 ms | about 1.05 s |

## Windows

The Windows release archive brings the Airspy and RTL-SDR libraries; the receiver still needs the WinUSB
driver ([windows-usb-drivers.md](../operations/windows-usb-drivers.md)).
