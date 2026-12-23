# SoapySDR

Device document of the optional `soapysdr` driver of `swr-sdr-hal`
([../modules/swr-sdr-hal.md](../modules/swr-sdr-hal.md#soapysdr-driver), feature `driver-soapysdr`),
task 161. It reaches receivers that have no native driver through SoapySDR and the device module the
operator installed. The driver knows no device: it declares what the module answers, and nothing else.

## State

| Item | State |
|---|---|
| Driver | Implemented (task 161): the 15 operations over the C API of SoapySDR, `Available` in a build with `driver-soapysdr`; the feature is off by default |
| Tests without hardware | Mock library with two sets of module replies; the installed library with its null device and with a synthetic module ([tests](#tests)) |
| Real-hardware tests | **None executed** |
| Compatibility | **None declared**, for any device, module or platform |

## Library

| Item | Value | Source, date |
|---|---|---|
| Library | SoapySDR 0.8.1, ABI `0.8`. `ffi.rs` compares `SoapySDR_getABIVersion` before any other call; another ABI gives `sdr.driver_unavailable` | Tag `soapy-sdr-0.8.1`, read 2026-12-23 |
| Headers the bindings were written from | `SoapySDR/Device.h`, `Types.h`, `Errors.h`, `Constants.h`, `Version.h` of 0.8.1 | Debian package `libsoapysdr-dev` 0.8.1-5+b2, read 2026-12-23 |
| License | BSL-1.0; device modules have their own | [../compliance/third-party.md](../compliance/third-party.md#native-libraries-linked-phase-4) |
| Linking | Dynamic, `#[link(name = "SoapySDR")]`; `SWR_SOAPYSDR_LIB_DIR` adds a search directory | [linking policy](../modules/swr-sdr-hal.md#linking-policy) |
| Linux | `libsoapysdr-dev` to build; to receive, the module of the device (for example `soapysdr-module-hackrf`) | Debian 13 |
| Windows x86_64 | No official standalone build was found. The driver compiles and passes clippy; **linking and running are not tested** | Checked 2026-12-23 |

A device module is a shared library that SoapySDR loads into the process from its module directories and
from `SOAPY_SDR_PLUGIN_PATH`. It runs with the rights of the station: install only modules you trust.

### Thread safety

The headers ask one thing: a stream handle is not used by two threads at once. The driver reads a stream
on one thread only and serializes every control call. Control calls run beside `readStream`, as
clients of the library do; a module that does not support this is a defect of the module.

### Errors

The C API catches every exception and keeps its text per thread. A caught exception is `call_failed`
with that text; otherwise the code of `Errors.h` is used: `library_timeout`, `stream_error`,
`corruption`, `overflow`, `not_supported_by_module`, `time_error`, `underflow`, `unknown_error`. The driver
adds `invalid_reply` (a reply outside its contract, or a value the module did not take) and
`no_receive_channel`. All reach the station as `sdr.library_error` with the text in the detail.

## Identity and precedence

Discovery calls `enumerate` without a filter. Some modules open a free unit for a moment to read it
(SoapyRTLSDR reads the tuner), so Discovery does not run while a unit of this driver streams.

| Field | From |
|---|---|
| Path | `driver=<module>,serial=<serial>`; without a serial, every argument but the label and the tuner |
| Manufacturer | `manufacturer`, else "Not reported (SoapySDR module …)" |
| Model | `product`, else `label`, else `device`, else the module name |
| Serial | `serial`. The `airspy` module prints it without leading zeros: it is given in the 16 digits of the native driver |

Not listed: the library's `null` device, and the entries of the `remote` module, because remote receivers
are configured and never discovered ([ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md);
SoapyRemote is task 285). Two units of one module with the same path are listed once.

**Precedence.** A unit that a native driver also reports is listed once, by the native driver: the entries
are matched by serial ([swr-device.md](../modules/swr-device.md#duplicates-across-drivers)). A unit
**without a serial number** cannot be matched and is then listed by both drivers; open it with the native one.

## Capabilities

Asked at Connect, for receive channel 0 only. A unit without a receive channel is refused.

| Capability | Query | Rule |
|---|---|---|
| Frequencies | `getFrequencyRange` | Ranges in whole Hz, taken inward; a negative lower bound becomes 0 |
| Sample rates | `getSampleRateRange` | A list when every range holds one value; a fractional rate is shown rounded and commanded exactly |
| Bandwidths | `getBandwidthRange` | Absent when none is reported. "The driver chooses" writes back the value the module had when it was opened |
| Gain stages | `listGains`, `getGainElementRange` | One stage in dB per element with a usable range; an element of a single value is left out |
| Overall gain | `getGainRange` | The module distributes it over its elements |
| AGC | `hasGainMode` | One mode, `auto` |
| Bias-T | `getSettingInfo`, `getChannelSettingInfo` | [Below](#bias-t) |
| Formats | `getStreamFormats` | `CF32`, `CS16`, `CU8` in this order; `CS8` widened to `cs16` when none of them is offered. Resolution not declared. `cf32` is preferred because its full scale is ±1 in every module |
| Temperature, other settings | — | Not offered: their names and units are free text of each module |

A malformed range (not a number, inverted, infinite) is dropped. A module that reports no frequency, rate
or format is refused by the sanity check of the contract. Every applied value is read back; a module that
ignores a command without an error gives `invalid_reply`.

The API does not say what may change while streaming. The driver allows frequency, gain, AGC and
Bias-T, and requires a stopped stream for the sample rate and the bandwidth.

### Bias-T

Offered only when the module reports a **boolean** setting with one of these keys (read in the sources
of the modules, 2026-12-23):

| Key | Module |
|---|---|
| `biastee` | SoapyRTLSDR, SoapyAirspy |
| `biasT_ctrl` | SoapySDRPlay3 |
| `biastee_rx` | SoapyBladeRF |

The state is the last command: `readSetting` returns the module's own variable, not the unit. Voltage and
current are not declared. Every boolean setting whose key contains "bias" is switched **off at Connect**,
because a module may start with it on (SoapySDRPlay3 reports `true` as its default); the transmit ones
(`bias_tx` of SoapyHackRF, `biastee_tx` of SoapyBladeRF) are never offered. SoapyRTLSDR reports the
setting for every dongle, so its presence does not prove that the board has the circuit.

## Stream and loss

A thread of the driver reads with a 100 ms timeout into a ring of about one million samples.

| Event | Meaning for the station |
|---|---|
| `SOAPY_SDR_OVERFLOW`, `SOAPY_SDR_CORRUPTION`, flag `END_ABRUPT` | Discontinuity; one event in `ReportedByLibrary`, with the sample count unknown |
| Ring full | Discontinuity with its count in `DetectedByDriver` |
| `SOAPY_SDR_STREAM_ERROR` | Unit lost (`Disconnected`) |
| No samples for 5 s | Unit lost: some modules only time out after their unit was unplugged |
| Any other error | `Fault`; the unit stays open and the cause is in the status |

A module that does not report its overflows hides them: the counter then stays at 0.

## Tests

| Date | What | Platform | Result |
|---|---|---|---|
| 2026-12-23 | Mock library: discovery, capability mapping, control, stream, loss, contract suite with two modules | Windows x86_64, Linux ARM64 | Passed |
| 2026-12-23 | SoapySDR 0.8.1 with its null device: layout, every query, exception text | Linux ARM64 (Raspberry Pi 4, Debian 13) | Passed |
| 2026-12-23 | `tests/hw_soapysdr.rs` over the **synthetic module**: contract suite 221 checks, 0 violations; `cf32` and `cs16` at 2 MS/s for 5 s each, no discontinuity | Same | Passed. No radio is involved: it verifies the calls of the library, not a receiver |
| — | A real receiver through its module | — | **Not executed: requires real hardware** |

Real unit, on the machine it is plugged into, with nothing on the antenna port that must not be powered:

```text
cargo test -p swr-sdr-hal --features driver-soapysdr --test hw_soapysdr -- --ignored hw_ --nocapture --test-threads 1
```

`SWR_HW_DEVICE` chooses the unit by serial. The campaign has `hw_campaign_soapysdr`
([testing.md](../development/testing.md#hardware-campaign)). The synthetic module is
`crates/swr-sdr-hal/tests/soapysdr_module/synthetic.cpp`; its header has the build command, and
`SOAPY_SDR_ROOT=/nonexistent` keeps the installed modules, and so the real units, out of that run.
