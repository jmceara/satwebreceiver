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
| RTL-SDR Blog V3 | `rtlsdr` | librtlsdr | GPL-2.0-or-later | `driver-rtlsdr` | task 040 | Not tested |
| Airspy | `airspy` | libairspy | BSD-3-Clause | `driver-airspy` | task 041 | Not tested |
| Airspy Mini | `airspy` | libairspy | BSD-3-Clause | `driver-airspy` | task 042 | Not tested |
| PlutoSDR | `plutosdr` | libiio | LGPL-2.1-or-later (always dynamic) | `driver-plutosdr` | task 043 | Not tested |
| Other devices with a SoapySDR module (optional) | `soapysdr` | SoapySDR | BSL-1.0 (device modules: own licenses) | `driver-soapysdr` | task 161 | Not tested |
| Simulated device (no hardware) | `simulated` | none | — | `driver-simulated` | task 046 | Not applicable |

Licenses as verified in [../compliance/third-party.md](../compliance/third-party.md#native-libraries-linked-phase-4).
State today: only the simulated driver is implemented (task 046; in the default build,
[description](../modules/swr-sdr-hal.md#simulated-driver)); the native drivers are `Unsupported`
without their feature and `Not Implemented` with it. **No device is declared compatible**: compatibility is declared only
after a level 2 test recorded in the device document
([../development/testing.md](../development/testing.md#hardware-two-levels)).

## Device documents

Capabilities, limits, Bias-T, library version, packages per platform, thread safety of the library
and the record of real-hardware tests live in one document per device, created by the driver task
(planned list in [INDEX.md](INDEX.md)). Numeric specifications (frequency ranges, sample rates,
gains) enter those documents only, with source and date; this overview carries none.

## Comparison of the devices

Filled from the device documents as the drivers are implemented and tested; until then there is
no verified data to compare.
