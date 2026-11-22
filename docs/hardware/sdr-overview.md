# SDR overview

Overview of the SDR Hardware Abstraction Layer and of the receivers it is planned to support.
Structure, FFI rules and linking policy of the crate:
[../modules/swr-sdr-hal.md](../modules/swr-sdr-hal.md). Requirements:
[../requirements/sdr-hal.md](../requirements/sdr-hal.md). Decision:
[ADR-009](../architecture/decisions/ADR-009-sdr-hal-native-drivers.md) (Proposed).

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
| RTL-SDR Blog V3 | `rtlsdr` | librtlsdr (RTL-SDR Blog library V1.4.0) | GPL-2.0-or-later | `driver-rtlsdr` | task 040 | Passed on Windows x86_64, 2026-11-14 ([rtl-sdr.md](rtl-sdr.md#real-hardware-tests)); Linux not tested |
| Airspy | `airspy` | libairspy | BSD-3-Clause | `driver-airspy` | task 041 | Not tested |
| Airspy Mini | `airspy` | libairspy | BSD-3-Clause | `driver-airspy` | task 042 | Not tested |
| PlutoSDR | `plutosdr` | libiio | LGPL-2.1-or-later (always dynamic) | `driver-plutosdr` | task 043 | Not tested |
| Other devices with a SoapySDR module (optional) | `soapysdr` | SoapySDR | BSL-1.0 (device modules: own licenses) | `driver-soapysdr` | task 161 | Not tested |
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
[spyserver.md](spyserver.md)) are implemented; the other native drivers are `Unsupported`
without their feature and `Not Implemented` with it. Compatibility is declared only after a level 2 test recorded in the
device document ([../development/testing.md](../development/testing.md#hardware-two-levels)), and only for the platform
of that run (the RTL-SDR Blog V3: Windows x86_64).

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
| Airspy Mini | 042 | Supported ([airspy.md](airspy.md#airspy-mini)) | No (last commanded) | 4.5 V; current not documented | Not tested (`hw_bias_tee` of `swr-device` and `hw_airspy_*`, pending a unit on the test machine) |
| PlutoSDR | 043 | Not documented yet | Not documented yet | Not documented yet | Not tested |
| Other (SoapySDR) | 161 | Per unit, from the module | Per unit | Per unit | Not tested |
| RTL-SDR over rtl_tcp | 281 | Supported only when the source declares `rtltcp.biasTeeFork` (command `0x0e`, [rtl-tcp.md](rtl-tcp.md#protocol)); `Unsupported` otherwise | No (last commanded; the protocol never answers) | Not declared | Not tested |
| Receiver over SpyServer | 282 | Unsupported: protocol 2.0.1700 has no Bias-T command ([spyserver.md](spyserver.md#capabilities)) | — | — | Not applicable |
| Simulated | 046 | `Full`: supported; `Minimal`: unsupported | `Full`: yes | None: "Simulated: no power is delivered." | Not applicable |

## Device documents

Capabilities, limits, Bias-T, library version, packages per platform, thread safety of the library
and the record of real-hardware tests live in one document per device, created by the driver task
(planned list in [INDEX.md](INDEX.md)). Numeric specifications (frequency ranges, sample rates,
gains) enter those documents only, with source and date; this overview carries none.

## Comparison of the devices

Filled from the device documents as the drivers are implemented and tested; until then there is
no verified data to compare.
