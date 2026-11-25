# Airspy

Device document of the Airspy family as driven by the `airspy` driver of `swr-sdr-hal`
([../modules/swr-sdr-hal.md](../modules/swr-sdr-hal.md), feature `driver-airspy`). This document
covers the shared driver and the Airspy R0/R2 (task 041) and the [Airspy Mini](#airspy-mini)
(task 042): one driver, one library, one build feature; each model is recognized from what the unit
reports (see [model identification](#model-identification)).

## State

| Item | State |
|---|---|
| Driver | Implemented (task 041): the 15 operations over libairspy, `Available` in a build with `driver-airspy`; Airspy Mini recognized (task 042) |
| Tests without hardware | Mock library with the Airspy, Airspy Mini and unrecognized profiles: call sequences, error mapping, capabilities from unit replies, stream path and loss counters, release, contract suite. FFI: callback path and structure layout against the installed library |
| Real-hardware tests | Executed on an **Airspy Mini** on Windows x86_64 (2026-11-12) and on a Raspberry Pi 4 under Linux ARM64 (hardware campaign, 2026-11-25); never on an Airspy R0/R2 ([record](#real-hardware-tests)) |
| Compatibility | **Airspy Mini** with libairspy 1.0.10 (Windows x86_64) and 1.0.12 (Linux ARM64, Raspberry Pi 4): lossless at 3 and 6 MS/s in `cs16` and `cf32`. **Airspy R0/R2: none declared** (no unit tested; nothing is extrapolated from the Mini). Linux x86_64: none declared (no run) |

## Library

| Item | Value | Source, date |
|---|---|---|
| Library | libairspy, `airspy/airspyone_host`, directory `libairspy/` | GitHub repository, read 2026-11-11 |
| Header the bindings were written from | `libairspy/src/airspy.h`, `AIRSPY_VERSION` 1.0.12 | read 2026-11-11 |
| Behavior facts below | `libairspy/src/airspy.c` of the same revision | read 2026-11-11 |
| License | BSD-3-Clause | [../compliance/third-party.md](../compliance/third-party.md#native-libraries-linked-phase-4) |
| Linking | Dynamic, `#[link(name = "airspy")]` in `drivers/airspy/ffi.rs`; `SWR_AIRSPY_LIB_DIR` adds a search directory (`build.rs`) | [linking policy](../modules/swr-sdr-hal.md#linking-policy) |
| Linux x86_64 and ARM64 | Distribution package `libairspy-dev` (Ubuntu 24.04: 1.0.10-3build1, universe, amd64 and arm64) | packages.ubuntu.com, read 2026-11-11 |
| Windows x86_64 | Official build `airspy_host_tools_win32_x86_x64_v1_0_10.zip` of release v1.0.10, folder `x64/` (`airspy.lib`, `airspy.dll`, with `libusb-1.0.dll` and `pthreadVC2.dll`); SHA-256 `FCF1F0E10A8377A342162D0E7E929C1221B013573F80205544D681E1F9D4A551`. Every function the driver declares is exported by this build (checked with `dumpbin /exports`) | GitHub release, downloaded 2026-11-11 |
| Installation | `run.sh` offers `apt-get install libairspy-dev`; `run.ps1` offers to download the Windows build above, check its SHA-256 and unpack it into `%LOCALAPPDATA%\SatWebReceiver\native\airspy`, then points `SWR_AIRSPY_LIB_DIR` and the DLL path at it ([../development/setup.md](../development/setup.md)) | task 041 |

Declared functions (hand-written from the header, nothing copied): `airspy_list_devices`,
`airspy_open_sn`, `airspy_close`, `airspy_get_samplerates`, `airspy_set_samplerate`,
`airspy_start_rx`, `airspy_stop_rx`, `airspy_is_streaming`, `airspy_board_id_read`,
`airspy_board_id_name`, `airspy_version_string_read`, `airspy_set_sample_type`, `airspy_set_freq`,
`airspy_set_lna_gain`, `airspy_set_mixer_gain`, `airspy_set_vga_gain`, `airspy_set_lna_agc`,
`airspy_set_mixer_agc`, `airspy_set_linearity_gain`, `airspy_set_sensitivity_gain`,
`airspy_set_rf_bias`, `airspy_set_packing`. Not used: `airspy_init`/`airspy_exit` (the open and list
calls create their own libusb context), `airspy_open`, part and serial reads, GPIO, register,
flash and conversion-filter calls.

Structure layout of `airspy_transfer_t` on the 64-bit targets (pointer `device`, pointer `ctx`, pointer
`samples`, `int sample_count`, `uint64_t dropped_samples`, `enum sample_type`): size 48, alignment 8,
offsets of `sample_count` 24, `dropped_samples` 32, `sample_type` 40. Checked by
`the_transfer_layout_matches_the_header` in `ffi.rs`. The calling convention is C on every platform
(`ADDCALL` is `__cdecl` on Windows).

### Thread safety

From `airspy.c` 1.0.12 (read 2026-11-11), FFI rule 7:

- `airspy_start_rx` starts two library threads (USB transfers and consumer); the callback runs on
  the consumer thread. `airspy_stop_rx` returns after it has cancelled the transfers and joined both
  threads, so no callback runs after it returns.
- A non-zero callback return makes the library stop streaming (the consumer loop ends); the driver
  then completes the stop with `airspy_stop_rx`.
- Control calls (frequency, gains, AGC, Bias-T) are USB control transfers made on the calling thread
  while the library threads stream; the library's own `airspy_rx` tool does so. The driver calls them
  only from the control side, one at a time (`&mut self`).
- `airspy_is_streaming` reads two flags the library threads update; the reader calls it through a
  probe that the device revokes, under a write lock, before it stops the stream or closes the handle.
  The reader only ever tries that lock (`try_read`): it never waits on the control side.
- `airspy_set_packing` returns `AIRSPY_ERROR_BUSY` while streaming; `airspy_set_sample_type` has no
  streaming check (the driver sets it only before `airspy_start_rx`).

## Model identification

| What the unit reports | Model shown | Basis |
|---|---|---|
| Board identifier 0 (`AIRSPY`) and a firmware string starting with `AirSpy NOS` | Manufacturer `Airspy`, model `Airspy R0/R2` | Firmware release notes of `airspy/airspyone_firmware` (v1.0.0-rc7 to rc10: the "NOS" firmware is for the R0/R2 boards, the Mini has its own), read 2026-11-11; `airspy_info` output with `AirSpy NOS v1.0.0-rc10-…` on an R2 (FlightAware forum), read 2026-11-11 |
| Board identifier 0 (`AIRSPY`) and a firmware string starting with `AirSpy MINI` | Manufacturer `Airspy`, model `Airspy Mini` | Firmware release notes (rc7: one firmware for the NOS R0/R2 and the Mini boards, with a configuration per board), read 2026-11-12; `airspy_info` output `AirSpy MINI v1.0.0-rc10-3-g7120e77 2018-04-28` on a Mini (FlightAware forum, "Airspy Mini - troubleshooting 6 MSPS limitation") and `AirSpy MINI v1.0.0-rc10-0-g946184a 2016-09-19` (gqrx mailing list, "airspy mini sample rate"), read 2026-11-12 |
| Anything else (another board identifier, another firmware string) | Manufacturer `Unrecognized (board <id> <name>)`, model `Unrecognized libairspy unit (<firmware string>); not a supported model` | No compatibility claim; capabilities as reported |
| Listed by the library but not openable (in use by another program) | Manufacturer `Unidentified`, model `Unidentified libairspy unit (could not be opened: in use by another program)` | Discovery cannot read its identification |

The NOS firmware does not tell an R0 from an R2. Both firmware families report board identifier 0;
the firmware string is what separates them (matched case-sensitively, at its start). Firmware strings are bounded to 128 characters and
cleaned of control characters. Serial: the 64-bit serial the library lists, as 16 hexadecimal
digits; path `airspy:<serial>`.

## Capabilities

Read from the unit at Connect where the library allows it; tabulated values keyed by the
[identification](#model-identification), never by a model name alone.

The Airspy Mini is described in its own section ([Airspy Mini](#airspy-mini)).

| Capability | Airspy R0/R2 | Unrecognized unit | Source, date |
|---|---|---|---|
| Sample rates | As the unit lists them (`airspy_get_samplerates`): a list, sorted; the NOS firmware lists 10 MS/s and 2.5 MS/s (2.5 MS/s marked experimental by the manufacturer) | As the unit lists them | Unit; firmware release notes, read 2026-11-11 |
| Frequencies | 24 MHz – 1700 MHz, continuous; the frequency is applied as commanded (`airspy_set_freq` takes whole hertz and reports no applied value) | 24 MHz – 1750 MHz (the range the header documents for `airspy_set_freq`) | Airspy R2 product page (airspy.com/airspy-r2), read 2026-11-11; `airspy.h`, read 2026-11-11 |
| Bandwidth | Not settable (`None`): the library has no bandwidth control | Same | `airspy.h` |
| Gain stages | `lna` index 0–14, `mixer` index 0–15, `vga` index 0–15 (no calibrated decibel scale). The header documents 0–15 for each; the library clamps the LNA at 14, so 14 is its highest value as applied | Same | `airspy.h`, `airspy.c`, read 2026-11-11 |
| Overall gain | None | None | — |
| Gain presets | `linearity` 0–21, `sensitivity` 0–21 (library tables) | Same | `airspy.h` |
| AGC modes | `lna`, `mixer`, `lna_mixer` (the two per-stage switches of the library) | Same | `airspy.h` |
| Bias-T | Supported, no read-back, 4.5 V, current not documented; limitation: "The voltage is documented for the Airspy R2; the firmware does not tell an R0 from an R2." | Unsupported (not documented) | Airspy R2 product page, read 2026-11-11 |
| Temperature | None: the library has no sensor reading | Same | `airspy.h` |
| Stream formats | `cf32` (preferred) and `cs16`, 12-bit converter | Same | [Sample type](#sample-type); 12-bit ADC from the R2 product page |
| Changes while streaming | Frequency, gain, AGC, Bias-T; not the sample rate | Same | Driver choice: the sample rate needs a stopped stream |
| Device settings | `packing` (bool, default off): 12-bit packing on the USB link; left out when the firmware is older than v1.0.0-rc6 ([firmware](#firmware-dependent-functions)) | Same | `airspy.h` (`airspy_set_packing`); firmware release notes (rc6), read 2026-11-12 |

Notes:

- The library falls back to the list 10 MS/s and 2.5 MS/s when it cannot read the list from the
  firmware at open (`airspy.c`); the driver cannot tell that fallback from a reply of the unit.
- A preset writes the three stages from the library's tables and switches the LNA and mixer AGC off;
  the driver re-applies the AGC setting after a preset, so a gain change never changes the AGC. After
  a preset the stage levels are not known (the tables are not copied); the applied gain is the preset.
- A stage command writes all three stages (the listed ones changed, the others at their last level),
  so the unit holds exactly the levels the applied settings report.

## Airspy Mini

Task 042. Recognized from the firmware string `AirSpy MINI…` on board identifier 0
([model identification](#model-identification)) and listed as manufacturer `Airspy`, model
`Airspy Mini`. Its capabilities are built at Connect from its own replies; nothing is copied from the
Airspy R0/R2.

| Capability | Airspy Mini | Source, date |
|---|---|---|
| Sample rates | As the unit lists them (`airspy_get_samplerates`). Firmware v1.0.0-rc7 to rc10 give the Mini 6 MS/s and 3 MS/s; the product page lists "10, 6 and 3 MSPS IQ output", and a user reports rc10-3 listing only 6 MS/s. The driver claims none of these: the list is the unit's | Unit; firmware release notes (rc7 to rc10), Airspy Mini product page (airspy.com/airspy-mini), FlightAware forum, read 2026-11-12 |
| Frequencies | 24 MHz – 1700 MHz, continuous (below 24 MHz only with the SpyVerter converter, not handled) | Airspy Mini product page, read 2026-11-12 |
| Bandwidth | Not settable (`None`) | `airspy.h` |
| Gain stages, presets, AGC | As the R0/R2: `lna` 0–14, `mixer` 0–15, `vga` 0–15; `linearity` and `sensitivity` 0–21; AGC `lna`, `mixer`, `lna_mixer`. These are library functions with the same tables for every board | `airspy.h`, `airspy.c`, read 2026-11-11 |
| Bias-T | Supported, no read-back, 4.5 V, software switchable, current not documented | Airspy Mini product page, read 2026-11-12 |
| Temperature | None: the library has no sensor reading | `airspy.h` |
| Stream formats | `cf32` (preferred) and `cs16`, 12-bit converter at 20 MSPS | Product page, read 2026-11-12; [sample type](#sample-type) |
| Device settings | `packing`, unless the firmware is older than v1.0.0-rc6 | [Firmware](#firmware-dependent-functions) |

### Differences from the Airspy R0/R2

Only differences that affect operation, each confirmed in official documentation or by test:

| Item | Airspy R0/R2 | Airspy Mini | Effect in the driver | Source, date |
|---|---|---|---|---|
| Firmware string | `AirSpy NOS …` | `AirSpy MINI …` | Model identification | Release notes and `airspy_info` reports above, read 2026-11-12 |
| Sample rates listed by the firmware (rc7 to rc10) | 10 MS/s, 2.5 MS/s (experimental) | 6 MS/s, 3 MS/s | Each unit's own list; a rate of the other model is `sdr.out_of_range` (test `a_rate_of_the_other_model_is_out_of_range`) | Firmware release notes, read 2026-11-12 |
| Frequency range | 24 – 1700 MHz | 24 – 1700 MHz | Same declared range | Product pages, read 2026-11-11 and 2026-11-12 |
| Bias-T | 4.5 V | 4.5 V | Same declaration; the Mini has no R0/R2 ambiguity note | Product pages |
| Device-specific settings | `packing` | `packing` | None (same library call) | `airspy.h` |

No setting exists in only one model at the library level; the models differ in what the unit lists
and in the documented facts.

### Firmware-dependent functions

The firmware version string is shown in the identification (the model name of an unrecognized unit
carries it; `hw_airspy_identification` prints it) and parsed for its release candidate
(`v1.0.0-rc<N>`). From the firmware release notes (read 2026-11-12):

| Function | Needs | When the unit reports an older firmware |
|---|---|---|
| `airspy_set_packing` (bit packing) | v1.0.0-rc6 (with host tools 1.0.6) | `packing` is left out of the capabilities and never called; a Configure that names it is `sdr.unsupported` with feature `packing`. The reason ("USB sample packing needs firmware v1.0.0-rc6 or later; the unit reports v1.0.0-rc<N>") is kept by the driver (`Identity::firmware_limitations`) |
| `airspy_get_samplerates` | v1.0.0-rc4 | Not handled separately: the library itself falls back to 10 MS/s and 2.5 MS/s ([capabilities](#capabilities) notes) |

A firmware string without a recognizable version claims no limitation. The contract has no field for
the reason text; showing it in the interface needs a contract change and is not done here.

### Sample type at the Airspy Mini rates

The driver-side cost per sample does not depend on the rate ([measurement](#sample-type)). At the
highest Mini rate its firmware lists (6 MS/s) the `cf32` path costs about 3.2 ms per second of signal
(0.53 ns × 6 000 000) and the `cs16` path plus conversion about 4.2 ms (0.70 ns × 6 000 000), on the
development host. The choice (`cf32` preferred) stands for the Mini. The library's own conversion
cost at the Mini rates is measured by `hw_airspy_streaming_at_each_rate` on a unit (not run yet).

### Loss counters at the Mini rates

Verified with the mock (test `the_mini_loss_counters_work_at_each_rate_it_lists`): at each rate the
unit lists, a library-reported loss is counted with its origin and the next read reports the
discontinuity. On a unit: `hw_airspy_streaming_at_each_rate` (not run yet).

## Sample type

The library delivers `AIRSPY_SAMPLE_FLOAT32_IQ` (`cf32`), `AIRSPY_SAMPLE_INT16_IQ` (`cs16`), real-only
variants and raw packed samples; for the IQ types it unpacks and converts before the callback, and
`sample_count` counts complex pairs. The driver offers `cf32` and `cs16`; real and raw types are not
used. Packing is a transport setting (fewer USB bytes); it never changes the stream format.

Measurement (task 041, 2026-11-11; Windows 11, Intel Core i7-7700, release build; driver side only, the
callback copy into the ring plus the read, 4 000 transfers of 65 536 samples, three runs):

| Path | ns per sample |
|---|---|
| `cs16`: callback copy and read | 0.27–0.28 |
| `cs16` then conversion to `cf32` (the canonical processing format) | + 0.39–0.42 |
| `cf32`: callback copy and read | 0.51–0.53 |

Choice: **`cf32` preferred** (first in the capabilities): the lowest measured cost to the canonical
format. Not measured yet: the library's own conversion cost for each type, and any ARM64 platform; both
are measured by `hw_airspy_streaming_at_each_rate` on real hardware (task 042 confirms the choice at
the Airspy Mini rates). Either format can be configured.

## Stream path and sample loss

- The callback (library consumer thread) takes a block of a pre-allocated `swr_core::BlockPool`
  (16 blocks of 65 536 samples: one unpacked library transfer per block, about 0.2 s at 10 MS/s;
  8 MiB in `cf32`), copies the transfer and queues it in a ring as long as the pool. It never blocks,
  allocates or logs; it runs inside `catch_unwind`, and a panic or an unexpected sample type faults the
  stream and asks the library to stop. A transfer longer than a block spans several blocks.
- No free block: the transfer (or its remaining part) is dropped and counted.
- Two status counters, each keeping its origin: `ReportedByLibrary` (events and samples of the
  per-transfer `dropped_samples`, in complex samples) and `DetectedByDriver` (transfers dropped by the
  full ring). The read that follows a loss reports `discontinuity` and `samples_lost` (both origins
  added).
- The reader waits by parking its thread; the callback wakes it, with a 5 ms bound. While it waits it
  probes `airspy_is_streaming` at most every 50 ms: a library that stopped on its own (unit removed,
  USB error) ends the reader with `Disconnected`, and the device reports `Lost`.
- StopStream revokes the probe, stops the library stream (threads joined) and returns the queued
  blocks; the pool is freed when the reader is dropped too. Dropping the reader makes the next callback
  stop the library; the device completes the stop before any new stream.

## Bias-T

Supported on the Airspy R0/R2 (see [capabilities](#capabilities)). Switching only through
`airspy_set_rf_bias`; the state reported is the last commanded one (`LastCommanded`). At Connect the
driver calls `airspy_set_rf_bias(0)` before any other setting, on every unit, including an unrecognized
one whose Bias-T is not declared; the library's open does not change it. Verified by the mock test
`connect_identifies_reads_the_rates_and_switches_everything_off` (call order); on hardware, by
`hw_airspy_identification` and the policy test `hw_bias_tee` of `swr-device` (not executed). The
policy that decides when it may be switched: [../modules/swr-device.md](../modules/swr-device.md#bias-t-policy).

## Errors

| Library result | Contract error |
|---|---|
| `airspy_list_devices` cannot initialize libusb (`AIRSPY_ERROR_LIBUSB`) | `sdr.driver_unavailable` |
| Open: `AIRSPY_ERROR_NOT_FOUND` and the serial still listed | `sdr.device_busy` (the library skips a unit it cannot claim) |
| Open: `AIRSPY_ERROR_NOT_FOUND`, serial not listed, but seen by Discovery or a Connect of this process and not lost while open | `sdr.device_busy` (Windows also drops a unit another program holds from the list). A unit already busy when the process started, or lost while open, is `sdr.device_not_found` |
| Open: `AIRSPY_ERROR_NOT_FOUND` and the serial not listed | `sdr.device_not_found` |
| A second Connect of a unit open in this process | `sdr.device_busy` (before any library call) |
| A USB failure after the stream stopped on its own | `sdr.device_disconnected` |
| Any other code | `sdr.library_error` with the code `invalid_param`, `not_found`, `busy`, `no_memory`, `unsupported_by_library`, `usb_error`, `thread_error`, `streaming_thread_error`, `streaming_stopped`, `other_error` or `unknown_error`, and the call and value in the context |

A library failure during Configure leaves the unit in an unknown state: the applied settings are
forgotten and a new Configure is needed before StartStream. A Connect that fails after the open
closes the unit before returning.

## Discovery

Discovery lists the serials (`airspy_list_devices`) and opens each unit briefly to read its board
identifier and firmware string; a unit open in this process is reported from its descriptor without
reopening it. Limitations from the library (`airspy.c`, read 2026-11-11): a unit the user has no
permission to open is not listed at all; a unit in use by another program is listed as unidentified.
`discovery_while_streaming` stays `false` in the registry: listing opens a second handle on every unit
and has not been verified on a unit that streams.

## Operating-system prerequisites

- **Linux.** The user running the application needs access to the USB device (vendor 1d50, product
  60a1, from `airspy.c`). The permission rule and its installation are tasks 139 and 140; until then
  the operator installs the rule shipped with the distribution packages, when there is one (not
  verified in this task).
- **Windows.** libusb needs the WinUSB driver bound to the unit. Whether Windows binds it without an
  installer has not been verified (no unit on the development machine); the first Windows run records
  it here.

## Real-hardware tests

`crates/swr-sdr-hal/tests/hw_airspy.rs`, run on the machine the unit is plugged into
([../development/testing.md](../development/testing.md#hardware-two-levels)):

```text
cargo test -p swr-sdr-hal --features driver-airspy --test hw_airspy -- --ignored hw_ --nocapture --test-threads 1
```

| Test | What it checks |
|---|---|
| `hw_airspy_contract_suite` | The contract suite on the unit |
| `hw_airspy_identification` | Descriptor `Airspy` / `Airspy R0/R2` or `Airspy Mini` (`SWR_HW_MODEL` selects the expected one), rates listed, Bias-T declared and off after Connect |
| `hw_airspy_streaming_at_each_rate` | 5 s at each listed rate in `cs16` and `cf32`: at least 90 % of the nominal sample count, both loss counters present; prints the counts (sample type record) |
| `hw_airspy_each_gain_stage_preset_and_agc_switch` | Each stage at 0 and its maximum, each preset at 0 and 21, each AGC mode, while streaming |
| `hw_airspy_unplug_while_streaming` | Operator unplugs the unit: the reader ends with `Disconnected`, Disconnect succeeds |
| `hw_airspy_busy_in_another_program` | `SWR_HW_BUSY_RX` is the path of `airspy_rx`; after Discovery the test starts it on the unit: Connect is `sdr.device_busy`, and the unit is free again after `airspy_rx` ends |

Hardware campaign (task 045, [testing.md](../development/testing.md#hardware-campaign)):

```text
cargo test --release -p swr-sdr-hal --features driver-airspy,test-support --test hardware_campaign -- --ignored hw_campaign_airspy --nocapture --test-threads 1
```

Sustained acquisition through the device manager (task 056), `crates/swr-device/tests/hw_acquisition.rs`:

```text
SWR_HW_SECONDS=600 cargo test --release -p swr-device --features swr-sdr-hal/driver-airspy --test hw_acquisition -- --ignored hw_ --nocapture
```

| Test | What it checks |
|---|---|
| `hw_acquisition_sustains_the_goes_hrit_rate_without_loss` | Airspy Mini at 3 MS/s `cs16` (GOES HRIT rate, `SWR_HW_RATE` for another) for `SWR_HW_SECONDS` (default 600), pool and queue sized by the profile, one consumer reading every block: at least 99 % of the nominal samples and no loss (driver, empty pool, timing, consumer); prints the counters every 10 s |
| `hw_recording_of_the_goes_hrit_band_is_complete_and_lossless` (`crates/app/tests/hw_recording.rs`, task 064; `cargo test --release -p satwebreceiver --features driver-airspy --test hw_recording -- --ignored hw_ --nocapture`) | An IQ recording of the GOES HRIT band at 3 MS/s `ci16_le` for `SWR_HW_SECONDS` (default 60) into `SWR_HW_DIR`: complete, no loss annotation, at least 99 % of the nominal samples; prints the summary for the record |
| `hw_pipeline_runs_on_a_real_receiver_without_holding_acquisition` (`crates/app/tests/hw_pipeline.rs`, task 070; `cargo test --release -p satwebreceiver --features driver-airspy --test hw_pipeline -- --ignored hw_ --nocapture`) | A catalog pipeline (conversion, DC removal, low-pass, resampling by 1/2) placed by the machine's profile, fed through a processing subscription at 3 MS/s `cs16` for `SWR_HW_SECONDS` (default 300): no acquisition loss, no drop of the processing queue, at least 99 % of the nominal samples, a graceful stop; prints the pipeline status, the stop report and the acquisition counters |

The SDR device resources over a real receiver (task 204, `crates/swr-api/tests/hw_sdr_devices.rs`; `cargo test -p swr-api --features swr-sdr-hal/driver-airspy --test hw_sdr_devices -- --ignored hw_ --nocapture`): `hw_the_resources_list_probe_and_rescan_a_real_receiver` lists the unit after a rescan, reads its capabilities by a probe, checks it is free and `lastKnown` afterwards and `live` and `owned` once connected. Not executed on an Airspy Mini: the Airspy library is not installed on the development machine (only the RTL-SDR one is); the same test passed on the RTL-SDR ([rtl-sdr.md](rtl-sdr.md#real-hardware-tests)).

Record (equipment, firmware, platform, date, result):

| Date | Equipment and firmware | Platform | Tests | Result |
|---|---|---|---|---|
| — | — | — | — | No run yet: no Airspy on the development machine (task 041) |
| 2026-11-12 | None found: `airspy_info` (host tools 1.0.10) reports `AIRSPY_ERROR_NOT_FOUND` | Windows 11 x86_64 | — | Not run: no unit connected to the development machine (task 042). No compatibility declared for the Airspy Mini |
| 2026-11-12 | Airspy Mini, serial …940B, firmware `AirSpy MINI v1.0.0-rc9-0-ga56adfd`, libairspy 1.0.10, antenna connector open (no antenna) | Windows 11 x86_64, WinUSB bound (class `USBDevice`) | `hw_airspy_contract_suite`, `hw_airspy_identification`, `hw_airspy_streaming_at_each_rate`, `hw_airspy_each_gain_stage_preset_and_agc_switch` | Passed. 5 s at 3 and 6 MS/s in `cs16` and `cf32`: 100.2–100.4 % of the nominal count, both loss counters 0 |
| 2026-11-12 | Same unit | Same | `hw_bias_tee` (`crates/swr-device`, task 044), 60 s on | Passed. Multimeter on the SMA centre pin: 4.51 V on, 0 V before, after Off and after shutdown (operator measurement). The test now selects a gain preset when the unit has no overall gain |
| 2026-11-12 | Same unit, `airspy_rx` holding it | Same | `hw_airspy_busy_in_another_program` | **Failed** before the fix: Connect returned `DeviceNotFound` because Windows drops a unit held by another program from `airspy_list_devices` too. Fixed (serial seen earlier in the process); passed on the rerun: `DeviceBusy`, and the unit free again after `airspy_rx` ended |
| 2026-11-12 | Same unit | Same | `hw_airspy_unplug_while_streaming` | Passed (second attempt; the first run timed out because the unit was not unplugged in the 30 s window). Reader ended with `Disconnected`, status `Lost`/`Stopped`, loss counters 0, Disconnect succeeded |
| 2026-11-12 | Airspy Mini …940B, firmware rc9, libairspy 1.0.10 | Windows 11 x86_64, release build | `hw_acquisition` (task 056), 600 s at 3 MS/s `cs16` | Passed: 1,800,077,312 of 1,800,037,227 nominal samples (100.002 %), pool exhausted 0, queue drops 0, processing load 0 %. Antenna connector open, no signal |
| 2026-11-12 | Same unit | Windows 11 x86_64, release build | `hw_recording` (task 064), 60 s at 3 MS/s `ci16_le` | Passed: 180,158,464 samples (720 MB), `Complete`, 0 losses, pool exhausted 0. In a **debug** build the same run lost samples (279 loss events, pool exhausted 373 times): run the sustained tests with `--release` |
| 2026-11-12 | None (no unit connected) | Windows 11 x86_64 | `hw_acquisition` | Not run: no unit connected to the development machine (task 056). Sustained acquisition at the GOES HRIT rate is not declared |
| 2026-11-12 | None (no unit connected) | Windows 11 x86_64 | `hw_recording` | Not run: no unit connected to the development machine (task 064). Recording the GOES HRIT band is not declared |
| 2026-11-12 | None (no Airspy among the present USB devices) | Windows 11 x86_64 | `hw_pipeline` | Not run: no unit connected to the development machine (task 070). A sustained pipeline run fed by a real receiver is not declared |
| 2026-11-12 | Airspy Mini …940B, firmware rc9, libairspy 1.0.10 | Windows 11 x86_64 (i7-7700), release build | `hw_pipeline` (task 070), 300 s at 3 MS/s `cs16`, GOES HRIT band, preset `linearity` 10 | Passed: 900,071,424 samples (100.008 % of nominal), acquisition losses 0, pool exhausted 0; processing queue (capacity 64) offered and delivered 13,734 blocks, high water 5, 0 dropped; placement `SignalDecode` gave one unit (`swr-sig-hw-test`, the four catalog stages are all signal stages, so no link); graceful stop in 6.3 ms, nothing discarded. Antenna connector open, no signal. The build needs `SWR_AIRSPY_LIB_DIR` set (else `LNK1181` for `airspy.lib`) |
| 2026-11-11 | Airspy Mini …940B, firmware rc9, libairspy 1.0.11; Discovery Dish (KrakenRF) with its L-band feed (integrated LNA and filter), São Paulo state, Brazil | Raspberry Pi 4, Linux 6.18.50 aarch64, `airspy_rx -t 2` | GOES HRIT reference recordings of task 077 (`capture-goes19.sh`); not a SatWebReceiver test, and no SatWebReceiver support for ARM64 is declared by it | Recorded: GOES-19 at 1694.1 MHz, 3 MS/s `ci16_le`, 60 s nominal (gain 15), 30 s at gain 5, 10 s with the Bias-T off; exact sample counts, SHA-256 as on the station. Goestools decoded 3 371 of 3 394 frames of the nominal recording and none of the other two ([catalogue](../../tests/data/goes-hrit/README.md#recordings)) |
| 2026-11-14 | Airspy Mini …940B, firmware rc10, libairspy 1.0.11; Discovery Dish (KrakenRF) with its L-band feed, São Paulo state, Brazil | Raspberry Pi 4, Linux 6.18.50 aarch64, goesrecv `80ece1a` | GOES HRIT capture of task 200 (`capture-goes19.sh`); not a SatWebReceiver test, and no SatWebReceiver support for ARM64 is declared by it | Recorded: 40 min of VCDUs (16:48:03 to 17:28:04 UTC, gain 21, Bias-T on): 135 782 VCDUs, no counter gap, Reed-Solomon median 0, Viterbi median 216; then 20 min of IQ at 3 MS/s plus 60 s degraded and 10 s noise (not catalogued yet). Goestools assembled 1 721 LRIT files, among them GOES-19 and GOES-18 images ([catalogue](../../tests/data/goes-hrit/README.md#recordings)) |
| 2026-11-15 | None: the development computer's receivers have no antenna; the station's dish feeds the Raspberry Pi 4 running Goestools | — | GOES HRIT live reception through SatWebReceiver (task 086, scope item 6) | **Not executed — requires real hardware**: a supported receiver on the L-band antenna running SatWebReceiver. Reception from a live antenna is not declared; the station's recorded IQ replays through the whole chain ([compatibility report](../protocols/goes-hrit-compatibility.md#real-reception-test)) |
| 2026-11-15 | Airspy Mini …940B, libairspy 1.0; Discovery Dish with its L-band feed (LNA on the Bias-T), São Paulo state, Brazil | Raspberry Pi 4 Model B Rev 1.4, Linux 6.18.50 aarch64, **dev** build | GOES-19 HRIT live reception through SatWebReceiver (task 238), 3 MS/s `cf32`, preset `sensitivity` 15 | **Failed**: `device.consumer_overloaded` and `pipeline.input_drops` one second after the start, processing queues at 100 %. Cause: unoptimized build (the dev profile cannot run the demodulator in real time on this board) |
| 2026-11-15 | Same, preset `linearity` 21 (the gain Goestools uses on this station) | Same, **release** build, profile `raspberry_pi_4` | Same, 10 min | Partly passed: frames decoded, products stored (EMWIN text and graphics, DCS, ABI images); input drops of 5–8 s about every 3 min, each when an ABI image was encoded (PNG encoding runs in the decode unit and filled the 16-block `decodeQueueCapacity`, about 0.2 s of soft symbols) |
| 2026-11-15 | Same | Same, release, `processing.profileOverrides` `decodeQueueCapacity` 1024 (about 11 s of soft symbols) | Same, 40 min | Images and text received: 6 GOES-19 full-disk channels complete (16 of 16 segments), 12 mesoscale images complete, EMWIN text and graphics, the administrative message; no drop during image delivery. Two drops (12:36:08 and 12:40:26 UTC) coincided exactly with **under-voltage** reported by the board (`get_throttled` 0xd0005, ARM clock 600 MHz); temperature up to 81.8 °C. CPU of the process 121.6 % of one core over 300 s (signal unit about 80 %, decode unit about 24 %); Goestools on the same board: see task 238. Re-test after the power supply change pending |
| 2026-11-15 | Same | Same, power supply replaced, release build with the demodulator of task 239 | Same, 42 min (14:54–15:36 UTC) | **Passed**: no sample loss, no input drop, 143 624 frames, 0 decoding errors, 35 images (GOES-19 full-disk channels complete), 860 EMWIN products; `get_throttled` 0x0 throughout, up to 50.1 °C. CPU 80.8 % of one core (signal unit 41.5, decode unit 22.4, libairspy 13.1, acquisition 2.9); Goestools on the same station 70.9 % (task 239). Channel error rate 1.93 % against Goestools' 2.23 %; Reed-Solomon 443 octets in 42 min against about 156 per second |
| 2026-11-15 | Same | Same, release build with the final code of task 239 (`fd4a53d`) | Same, 10 min (22:44–22:54 UTC), then Goestools 10 min on the same station | **Passed**: no sample loss, no buffer overrun, 34 013 frames decoded, 0 decoding errors, 0 packets lost, 4 images, 148 EMWIN products; ARM clock 1.8 GHz. CPU **51.3 %** of one core (signal unit 25.7, decode unit 8.4, libairspy 13.2, acquisition 3.2) against Goestools **71.1 %** in the next 10 min (demodulator 35.3, decoder 19.8, airspy 13.2, goesproc 1.6, monitor 1.2). Channel error rate 1.86 % at the end against Goestools 2.01 % average; Reed-Solomon 379 octets in 10 min against about 133 per second (task 239) |
| 2026-11-25 | Airspy Mini …940B, firmware `AirSpy MINI v1.0.0-rc10-6-g4008185 2020-05-08`, libairspy 1.0.12 file (`/usr/local/lib/libairspy.so.1.0.12`; `airspy_info` prints 1.0.11), Discovery Dish L-band feed with its LNA on the Bias-T connected | Raspberry Pi 4 Model B Rev 1.4, Debian 13, Linux 6.18.60 aarch64, **release** build | `hw_campaign_airspy` (task 045), 20 s per run, [result](results/2026-11-25-220434-airspy-940b-raspberry-pi-4.json) | **Passed except the replug step.** Contract suite 223 checks, 0 violations. Streaming: 99.98–99.99 % of the nominal count at 3 and 6 MS/s in `cs16` and `cf32`, losses 0 in the reads, the library counter and the driver counter, longest wait between reads 25 ms (3 MS/s) and 14 ms (6 MS/s). CPU as a share of one core, whole process (libairspy threads included) / reading thread: `cs16` 22.0 % / 1.3 % at 3 MS/s and 37.0 % / 2.0 % at 6 MS/s; `cf32` 24.1 % / 2.6 % and 41.5 % / 4.7 %. 12 setting round trips consistent; retune while streaming (24 to 137.1 MHz) kept the samples flowing; Bias-T on and off while streaming, status follows (last commanded); 5 connect cycles of 20 ms each; `throttled=0x0`, 40 °C. Unplug: the reader ended `Disconnected` 4 ms after the unplug and the status was `Lost`/`Stopped` |
| 2026-11-25 | Same unit | Same | `hw_campaign_airspy`, replug half of the step | **Failed, and the unit was left unresponsive.** The unplug and replug were done with `echo 0` then `echo 1 > /sys/bus/usb/devices/1-1.4/authorized`: the second write failed (`I/O error`) and the kernel logged `can't set config #1, error -71`; later `usbreset`, a driver unbind and bind and `uhubctl -l 1-1 -p 4 -a cycle` (the Pi 4 does not switch the port's power: the kernel's own port power cycle failed too) ended in `Device not responding to setup address`. **The unit needs a physical unplug**; do not use a soft replug on an Airspy Mini. The replug half is *not tested* ([testing.md](../development/testing.md#hardware-campaign)) |
