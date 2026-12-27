# RTL-SDR

Device document of the RTL2832U receivers driven by the `rtlsdr` driver of `swr-sdr-hal`
([../modules/swr-sdr-hal.md](../modules/swr-sdr-hal.md#rtl-sdr-driver), feature `driver-rtlsdr`),
task 040. The priority device is the RTL-SDR Blog V3 (RTL2832U with an R820T2 tuner). The driver
cannot tell a V3 from other R820T boards ([model identification](#model-identification)): it
describes every unit by what it reports, and its capabilities follow the tuner.

## State

| Item | State |
|---|---|
| Driver | Implemented (task 040): the 15 operations over librtlsdr, `Available` in a build with `driver-rtlsdr` |
| Tests without hardware | Mock library with R820T, E4000 and tunerless units: call sequences, error mapping, capabilities from unit replies, sampling input, forced Bias-T, stream path and loss counters, release, contract suite. FFI: callback path and layout; enumeration against the installed library |
| Real-hardware tests | Executed on an RTL-SDR Blog V3 under Windows x86_64, including the hardware campaign of 2026-11-25 ([record](#real-hardware-tests)); not on Linux |
| Compatibility | RTL-SDR Blog V3 on **Windows x86_64** with the RTL-SDR Blog library V1.4.0 ([record](#real-hardware-tests)). Linux x86_64 and ARM64: none declared (no run). Other RTL2832U boards: none declared |

## Library

Variant: the **RTL-SDR Blog library** (`rtlsdrblog/rtl-sdr-blog`), the driver distributed by
rtl-sdr.com for its dongles, in its latest release. Reason: it is the vendor's library for the
priority device and the project owner asked to use the latest one rtl-sdr.com offers (2026-11-14). It
keeps the upstream osmocom API: every function the driver declares has the same prototype in the
upstream header, so the upstream library links too, but it is not the supported variant (its
behavior differs below 24 MHz and for the Bias-T, see [differences](#differences-from-the-upstream-library)).

| Item | Value | Source, date |
|---|---|---|
| Library | RTL-SDR Blog library, release V1.4.0 (tag `V1.4.0`, commit `aed0ea19f3a273370a13c9009b96313c75d54c7b`, published 2026-08-10); DLL version string `v0.6.0-131-gaed0` | GitHub release, read 2026-11-14 |
| Header the bindings were written from | `include/rtl-sdr.h` of V1.4.0 | read 2026-11-14 |
| Behavior facts below | `src/librtlsdr.c` and `src/tuner_r82xx.c` of V1.4.0 | read 2026-11-14 |
| License | GPL-2.0-or-later (file headers; repository `COPYING`) | [../compliance/third-party.md](../compliance/third-party.md#native-libraries-linked-phase-4) |
| Linking | Dynamic, `#[link(name = "rtlsdr")]` in `drivers/rtlsdr/ffi.rs`; `SWR_RTLSDR_LIB_DIR` adds a search directory; without it, a native Linux build also searches `/usr/local/lib` when the library is there (`build.rs`) | [linking policy](../modules/swr-sdr-hal.md#linking-policy) |
| Windows x86_64 | The release's own build, `Release.zip` (1 328 379 bytes, SHA-256 `7EF33F1304647F65E5E0FDE43637A73D54F076E91E651A3CECC4F55A17FD9815`), folder `x64/`: `rtlsdr.lib`, `rtlsdr.dll` (libusb linked in; needs the Visual C++ runtime), with the `rtl_*` tools, `pthreadVC2.dll` and `msvcr100.dll`. All 38 exported functions checked with `dumpbin /exports` | GitHub release, downloaded 2026-11-14 |
| Linux x86_64 and ARM64 | No distribution package of this library: build the release tag with CMake (`libusb-1.0-0-dev`, `cmake`; `cmake --install` puts `librtlsdr.so` and `librtlsdr.pc` under `/usr/local`), and remove the distribution's `librtlsdr` packages so the two do not mix. The distribution package `librtlsdr-dev` (upstream) links but is not the supported variant | Repository README, read 2026-11-14 |
| Installation | `run.ps1 -Features driver-rtlsdr` offers to download the Windows build above, check its SHA-256 and unpack it into `%LOCALAPPDATA%\SatWebReceiver\native\rtlsdr` ([../development/setup.md](../development/setup.md)). `run.sh` checks the `librtlsdr` pkg-config module, which the CMake install provides; when it is missing it offers `scripts/install-rtlsdr-blog.sh` (task 230), which builds and installs this library from the `V1.4.0` tag (commit `aed0ea19f3a273370a13c9009b96313c75d54c7b`, checked) as the README describes, never the distribution's upstream package. Without `-Features`/`--features` both scripts include `driver-rtlsdr` when the library is installed and offer to install it when not ([../development/setup.md](../development/setup.md)). CI builds the tag on Linux and uses the Windows build ([../development/ci.md](../development/ci.md)) | task 040 |

Declared functions (hand-written from the header, nothing copied): `rtlsdr_get_device_count`,
`rtlsdr_get_device_usb_strings`, `rtlsdr_open`, `rtlsdr_close`, `rtlsdr_get_usb_strings`,
`rtlsdr_read_eeprom`, `rtlsdr_set_center_freq`, `rtlsdr_set_freq_correction`,
`rtlsdr_get_tuner_type`, `rtlsdr_get_tuner_gains`, `rtlsdr_set_tuner_gain`,
`rtlsdr_set_tuner_bandwidth`, `rtlsdr_set_tuner_gain_mode`, `rtlsdr_set_sample_rate`,
`rtlsdr_get_sample_rate`, `rtlsdr_set_testmode`, `rtlsdr_set_agc_mode`,
`rtlsdr_set_direct_sampling`, `rtlsdr_set_offset_tuning`, `rtlsdr_reset_buffer`,
`rtlsdr_read_async`, `rtlsdr_cancel_async`, `rtlsdr_set_bias_tee`. Not used: the synchronous read,
`rtlsdr_wait_async` (deprecated), the crystal, EEPROM-write, IF-gain and per-GPIO Bias-T calls,
`rtlsdr_get_index_by_serial` (the driver matches serials itself) and the fork-only
`rtlsdr_check_dongle_model`.

The library exposes no structure; the callback receives a byte buffer of interleaved I/Q pairs,
read as `Cu8` (two `u8`, size 2, alignment 1; checked by `the_sample_layout_is_two_bytes` in
`ffi.rs`). The calling convention is C on every platform (`RTLSDR_API` only adds the DLL import or
export attribute).

### Return values

The library returns its own `-1` (generic failure), `-2` (a call-specific refusal), `-EINVAL` (a
refused sample rate), and, from `rtlsdr_open`, libusb error codes. Facts of V1.4.0 the driver
depends on:

- `rtlsdr_open` returns `-1` when no unit has the index; `LIBUSB_ERROR_BUSY` when another program
  claimed the interface (Linux); `LIBUSB_ERROR_ACCESS` for a unit it may not open (Linux: no
  permission; Windows: held by another program).
- `rtlsdr_set_freq_correction` returns `-2` when the correction is already the requested one (the
  driver takes it as a success).
- `rtlsdr_set_offset_tuning` returns `-2` for an R820T or R828D tuner (and switches the Bias-T,
  see below).
- `rtlsdr_read_eeprom` returns a byte count on success, a negative value on failure.
- `rtlsdr_get_device_usb_strings` for an index past the list returns 0 with empty strings (its
  libusb initialization result replaces the "not found" value); the driver only asks for indices
  below the count it has just read.
- `rtlsdr_set_center_freq` returns 0 when the R82xx PLL does not lock (the tuner code prints
  "PLL not locked!"); a lock failure is not reported to the driver.

### Thread safety

From `librtlsdr.c` V1.4.0 (read 2026-11-14), FFI rule 7. The library has no lock; its stream state
is plain integers.

- `rtlsdr_read_async` blocks and runs the callback on the calling thread, inside libusb's event
  loop. The driver calls it from a thread it owns, `swr-rtlsdr-rx` (the acquisition context of the
  unit), which keeps the callback's context alive until the loop returns.
- `rtlsdr_cancel_async` only marks the loop to stop, and only once the loop runs; the loop notices it
  within its one-second event timeout. The callback calls it to stop (a dropped reader, a fault), as
  the library's `rtl_sdr` tool does; `StopStream` calls it from the control side, repeating until the
  stream thread has left the loop, then joins the thread. This cross-thread call writes two integers
  the loop polls, as the library's own tools do from signal handlers.
- `rtlsdr_close` waits for the read loop to be inactive without cancelling it; the driver closes only
  after the stream thread is joined.
- Control calls (frequency, gain, AGC, Bias-T) are USB control transfers on the calling thread while
  the loop streams, as `rtl_tcp` does. The driver calls them from the control side only, one at a
  time (`&mut self`).
- Unit lost: the loop ends on its own and returns (the libusb transfers fail; on Windows any failed
  transfer marks the unit lost). The stream thread then clears its "active" flag, which the reader
  reads without any lock.

### Differences from the upstream library

Behavior of V1.4.0 not in the upstream osmocom library (read in `librtlsdr.c` and described by the
repository README as its "hacks" 3, 4 and 6, read 2026-11-14), and what the driver does about it:

| Behavior | Effect in the driver |
|---|---|
| With the normal input, `rtlsdr_set_center_freq` below 24 MHz switches an R820T unit to Q-branch direct sampling, and back at or above 24 MHz (not on a "Blog V4L") | The R820T range starts at 500 kHz ([capabilities](#capabilities)). A retune to 0 Hz switches the input, so the driver never selects the input before a frequency is set ([sampling input](#sampling-input)) |
| `rtlsdr_open` reads the EEPROM: when the IR endpoint flag (byte 7, bit `0x02`) is clear it switches the Bias-T on, and `rtlsdr_set_bias_tee(0)` then keeps it on | The driver reads the same byte at Connect and declares the Bias-T forced ([Bias-T](#bias-t)) |
| `rtlsdr_set_offset_tuning` on an R820T or R828D switches the Bias-T instead of refusing | Offset tuning is not offered for those tuners and never called |

## Model identification

What a unit reports: the three USB strings (manufacturer, product, serial; read by Discovery without
opening the unit for streaming), and after Connect the tuner type and the EEPROM configuration byte.

| What the unit reports | Shown | Basis |
|---|---|---|
| Strings readable | Manufacturer: the reported string; model: `<product> (RTL2832U)`, then `<product> (RTL2832U, <tuner> tuner)` once connected; serial: the reported one | No compatibility claim from the strings |
| Strings not readable (unit held by another program on Windows, no permission on Linux) | Manufacturer `Unidentified`, model `Unidentified RTL2832U unit (could not be opened: in use by another program or not permitted)` | Discovery cannot read them |
| A unit open in this process | Its descriptor from Connect | On Windows its strings cannot be read while it is open |

An RTL-SDR Blog V3 does not identify itself: published `rtl_test` output of V3 units shows
`Realtek, RTL2838UHIDIR, SN: 00000001` and a "Rafael Micro R820T" tuner, the same as other R820T
boards (searched 2026-11-14), and the RTL-SDR Blog library has no V3 detection (it recognizes only
the V4 and V4L by their strings). The unit tested here reports `Realtek`, `SAT_54W_BEACON`,
`00000020` (an EEPROM programmed by its owner) and an R820T tuner. So no unit is named an RTL-SDR
Blog V3, and facts documented only for the V3 (Bias-T voltage and current) appear in the Bias-T
limitation text, not as declared values.

Strings are bounded to 128 characters and cleaned of control characters. Path: `rtlsdr:<index>`,
the library's index, which changes when units are plugged or unplugged (not stable). Connect finds
the unit by its serial when the descriptor has one (the index breaks a tie between units with the
same serial; repeated serials are common, `00000001` being a factory default) and checks the serial
again after the open; without a serial, by the index. The device manager identifies a unit with a
missing or repeated serial by this path ([../modules/swr-device.md](../modules/swr-device.md)).

## Capabilities

Read from the unit at Connect where the library allows it (tuner, gain table, EEPROM flag); the rest
from the header or the RTL-SDR Blog V3 datasheet, keyed by the tuner, never by a model name.

| Capability | Value | Source, date |
|---|---|---|
| Sample rates | Two ranges: 225 001 – 300 000 S/s and 900 001 – 3 200 000 S/s. The header warns that samples may be lost above 2.4 MS/s; the V3 datasheet gives "up to 2.4 MHz stable" ([measured](#real-hardware-tests)). The applied rate is the library's (`rtlsdr_get_sample_rate`: the resampler's exact rate truncated, never below the request, e.g. 900 001.019 S/s for 900 001) | `rtl-sdr.h`, `librtlsdr.c` V1.4.0; RTL-SDR Blog V3 datasheet (rtl-sdr.com), read 2026-11-14 |
| Frequencies, R820T tuner, normal input | 500 kHz – 1766 MHz, continuous (below 24 MHz through the library's automatic Q-branch sampling) | RTL-SDR Blog V3 datasheet ("500 kHz – 1766 MHz (500 kHz – 24 MHz in direct sampling mode)"; the R820T tunes from about 24 MHz), read 2026-11-14; `rtlsdr_set_center_freq` V1.4.0 |
| Frequencies, sampling inputs (`i_branch`, `q_branch`) | 0 – 28.8 MHz (the DDC frequency) | `rtl-sdr.h`, `rtlsdr_set_direct_sampling` |
| Frequencies, other tuners, normal input | 1 Hz – 4 294 967 295 Hz: the range of the library call. No source documents those tuners; the tuner refuses what it cannot tune | `rtl-sdr.h` |
| Bandwidth | R820T and R828D: one setting, 6 MHz (the setting the tuner code names "6 MHz", selected by any request above 2.43 MHz up to 6 MHz, at the default 3.57 MHz IF); `None` lets the library follow the sample rate. Not offered: the 7 and 8 MHz settings (they raise the IF to 4.57 MHz, so the local oscillator exceeds the tuner's limit at the top of the range: "No valid PLL values for 1770570000 Hz" at 1766 MHz on the tested unit) and the narrower steps (computed by the tuner code, not reported back). Other tuners: not settable | `tuner_r82xx.c` V1.4.0, read 2026-11-14; contract suite on the unit |
| Gain | Overall gain, the tuner's table as the library reports it, in tenths of a decibel. R820T: 29 values, 0 – 49.6 dB. FC2580 and units without a supported tuner: none (the library's table is a placeholder) | Unit (`rtlsdr_get_tuner_gains`) |
| AGC modes | `tuner` (the tuner's AGC, `rtlsdr_set_tuner_gain_mode(0)`), `rtl` (the RTL2832's digital AGC, `rtlsdr_set_agc_mode`), `tuner_rtl` (both). Without a gain table only `rtl` | `rtl-sdr.h` |
| Bias-T | Supported (raw control of GPIO 0), no read-back, voltage and current not declared ([Bias-T](#bias-t)) | `rtl-sdr.h` |
| Temperature | None: the library has no sensor reading | `rtl-sdr.h` |
| Stream format | `cu8` only (the native 8-bit pairs), resolution 8 bits | RTL-SDR Blog V3 datasheet (RTL2832U 8-bit ADC) |
| Changes while streaming | Frequency, gain, AGC, Bias-T; not the sample rate, the bandwidth or the device settings | Driver choice |
| Device settings | `frequency_correction` (integer ppm, −1000 – 1000, default 0; the library takes any `int`, the bound is the driver's; the V3 has a 1 PPM TCXO); `direct_sampling` (choice `normal`, `i_branch`, `q_branch`; without a tuner `i_branch`, `q_branch`, default `i_branch`); `offset_tuning` (bool; only E4000, FC0012, FC0013, FC2580); `test_mode` (bool: the RTL2832 sends an 8-bit counter instead of samples) | `rtl-sdr.h`; offset tuning per `librtlsdr.c` |

Notes:

- The gain is written in manual mode first, then the AGC switches: setting a gain selects the manual
  mode in the R82xx code, and selecting the manual mode resets the R82xx gain, so the driver always
  writes the gain after `rtlsdr_set_tuner_gain_mode(1)` and re-applies the tuner AGC afterwards.
- With a sampling input the tuner is switched off (`rtlsdr_set_direct_sampling` calls its exit), so
  the gain has no effect there; it stays declared because the input is a setting of the same unit.

### Sampling input

The frequency range depends on the `direct_sampling` setting. The device reports the capabilities of
the input in use; `capabilities_for` gives those of the input a Configure asks for, so the whole set
is validated against the right range ([contract](../modules/swr-sdr-hal.md#device-contract)).
Changing the input raises the capabilities revision. Configure switches the input before the
frequency, and only when it changes; Connect leaves the input as `rtlsdr_open` set it (the normal
input, or `i_branch` for a unit without a supported tuner): switching it before any frequency is set
would retune to 0 Hz, which the RTL-SDR Blog library answers by switching an R820T unit to the Q
input.

## Stream path and sample loss

- The stream thread `swr-rtlsdr-rx` runs `rtlsdr_read_async` with 15 transfers of 65 536 bytes
  (32 768 samples; a multiple of 16 384 as the header advises). The callback copies each buffer into
  blocks of a pre-allocated `swr_core::BlockPool` (64 blocks of 32 768 samples: 4 MiB, about 0.87 s at
  2.4 MS/s) queued in the ring the native drivers share (`drivers/ring.rs`). It never blocks,
  allocates or logs; it runs inside `catch_unwind`, and a panic or a malformed buffer faults the
  stream and cancels the loop.
- No free block: the buffer, or its remaining part, is dropped and counted (`DetectedByDriver`). The
  read that follows reports `discontinuity` and `samples_lost`.
- The library reports no loss of its own (no dropped-sample count, no overflow flag): that origin is
  reported as `NotObservable`, never as zero. The test mode makes such loss visible to a test (the
  counter skips), which `hw_rtlsdr_streaming_at_each_rate` uses.
- The reader waits by parking its thread; the callback wakes it, with a 5 ms bound. A read loop that
  ended on its own (unit removed) ends the reader with `Disconnected` once the queued blocks are read,
  and the device reports `Lost`.
- StopStream marks the stream stopped (the reader returns `Stopped`), cancels the loop and joins the
  thread; the pool is freed when the reader is dropped too. Dropping the reader makes the next callback
  cancel the loop; the device completes the stop before any new stream. `rtlsdr_reset_buffer` is
  called before each start.

## Bias-T

Raw control of GPIO 0 of the RTL2832U through `rtlsdr_set_bias_tee`, declared for every unit since
the linked library exposes it. The unit cannot report whether it has a Bias-T, so the declaration
carries no voltage or current, and a limitation text: "Raw control of GPIO 0 … the RTL-SDR Blog V3
datasheet documents 4.5 V and about 180 mA on that pin; other boards may use the pin otherwise." State
reported: the last commanded one (`LastCommanded`).

- At Connect the driver calls `rtlsdr_set_bias_tee(0)` before any other setting.
- Forced on: when the EEPROM's IR endpoint flag is clear, the RTL-SDR Blog library keeps the Bias-T on
  whatever is commanded. The driver reads that byte at Connect (`rtlsdr_read_eeprom`, a failed read
  claims nothing), reports the Bias-T on, adds the limitation "Forced on by the unit's EEPROM … switching
  it off is refused", and refuses a Configure or SetBiasTee that asks for it off with
  `sdr.unsupported`, feature `bias_tee_off`. Verified by the mock test
  `a_bias_tee_forced_by_the_eeprom_is_reported_on_and_cannot_be_switched_off`; the tested unit does not
  force it.
- Never through offset tuning ([differences](#differences-from-the-upstream-library)).

Measured on the tested V3 (2026-11-14, `hw_bias_tee` of `swr-device`, multimeter on the SMA centre pin,
nothing connected): 5.045 V on, 0 V after Off and after shutdown. That is open circuit, above the
datasheet's 4.5 V; the voltage under an LNA's load was not measured. The driver still declares no
voltage, since the unit cannot tell its board. The policy that decides when the
Bias-T may be switched: [../modules/swr-device.md](../modules/swr-device.md#bias-t-policy) (task 044).

## Errors

| Library result | Contract error |
|---|---|
| Open: `LIBUSB_ERROR_BUSY` | `sdr.device_busy` |
| Open: `LIBUSB_ERROR_ACCESS` | Windows: `sdr.device_busy` (a unit held by another program cannot be opened); Linux: `sdr.library_error`, code `access_denied` (no permission) |
| Open: `-1`, `LIBUSB_ERROR_NO_DEVICE`, `LIBUSB_ERROR_NOT_FOUND`; a serial not listed; the serial read after the open differs from the descriptor's | `sdr.device_not_found` |
| A serial not among the readable units, while a unit whose strings cannot be read is listed | `sdr.device_busy` (Windows hides the strings of a unit another program holds) |
| A second Connect of a unit open in this process | `sdr.device_busy` (before any library call) |
| `LIBUSB_ERROR_NO_DEVICE` from a control call, or any failure after the read loop ended on its own | `sdr.device_disconnected` |
| The stream thread could not be started | `sdr.library_error`, code `thread_error` |
| Any other value | `sdr.library_error` with the code `failed`, `refused`, `access_denied`, `no_device`, `not_found`, `busy`, `timeout`, `invalid_value` or `unknown_error`, and the call and value in the context |

A library failure during Configure leaves the unit in an unknown state: the applied settings are
forgotten and a new Configure is needed before StartStream. A Connect that fails after the open
closes the unit before returning. Discovery has no error of its own: the library returns a count,
0 when it cannot enumerate.

## Discovery

`rtlsdr_get_device_count` (units of the USB identifiers the library knows, among them 0bda:2838) and,
per index, `rtlsdr_get_device_usb_strings`, which opens the unit briefly without claiming it. Discovery
never calls `rtlsdr_open` (which initializes the tuner). `discovery_while_streaming` stays `false` in
the registry: listing opens a USB handle on every unit and has not been verified on a unit that
streams.

## Operating-system prerequisites

- **Windows.** libusb needs the WinUSB driver bound to interface 0 of the unit (Zadig, or the
  installer of the SDR program used before). On the test machine interface 0 was bound (class
  `USBDevice`) and interface 1 had no driver, which is normal. The service never runs as administrator
  and needs no rights for this. The Visual C++ runtime must be installed for `rtlsdr.dll`.
- **Linux.** From the library's README (V1.4.0, read 2026-11-14): remove the distribution's
  `librtlsdr` packages first, build and install the library (`cmake ../ -DINSTALL_UDEV_RULES=ON`,
  `make`, `sudo make install`), copy `rtl-sdr.rules` to `/etc/udev/rules.d/` (USB access for the user
  running the application), run `ldconfig`, and blacklist the DVB-T kernel driver
  (`blacklist dvb_usb_rtl28xxu` in `/etc/modprobe.d/`) so it does not hold the unit. The README also
  gives a Debian package build (`dpkg-buildpackage`) for systems that depend on the `librtlsdr0`
  packages. `scripts/install-rtlsdr-blog.sh` (task 230) automates these steps for a development build
  (purge of the distribution's packages, build dependencies, the tag at its checked commit,
  `-DINSTALL_UDEV_RULES=ON`, install, `ldconfig`, the blacklist file `blacklist-rtlsdr-dvb.conf`);
  installation by the packages is tasks 139 and 140. Not run on a Linux machine yet.

## Real-hardware tests

`crates/swr-sdr-hal/tests/hw_rtlsdr.rs`, run on the machine the unit is plugged into
([../development/testing.md](../development/testing.md#hardware-two-levels)):

```text
cargo test --release -p swr-sdr-hal --features driver-rtlsdr --test hw_rtlsdr -- --ignored hw_ --nocapture --test-threads 1
```

| Test | What it checks |
|---|---|
| `hw_rtlsdr_contract_suite` | The contract suite on the unit (switches the Bias-T on and off: nothing DC-shorted on the antenna port) |
| `hw_rtlsdr_identification` | Descriptor, capabilities and status as built from the unit; Bias-T off after Connect unless forced |
| `hw_rtlsdr_streaming_at_each_rate` | 5 s in test mode at 225 001, 300 000, 900 001, 1 024 000, 2 048 000, 2 400 000, 2 560 000, 2 880 000 and 3 200 000 S/s: samples read against the nominal count (at least 90 % up to 2.4 MS/s), gaps of the test counter (loss the library cannot report), driver loss |
| `hw_rtlsdr_each_gain_and_agc_mode_while_streaming` | Every gain of the table and every AGC mode while streaming at 2.4 MS/s |
| `hw_rtlsdr_unplug_while_streaming` | Operator unplugs the unit: the reader ends with `Disconnected`, the status is `Lost`, Disconnect succeeds |
| `hw_rtlsdr_busy_in_another_program` | Starts `rtl_test` (`SWR_HW_BUSY_RX`, default on the `PATH`) on the unit: Connect is `sdr.device_busy`, Discovery shows it unidentified, and the unit is free again after `rtl_test` ends |

Hardware campaign (task 045, [testing.md](../development/testing.md#hardware-campaign)):

```text
cargo test --release -p swr-sdr-hal --features driver-rtlsdr,test-support --test hardware_campaign -- --ignored hw_campaign_rtlsdr --nocapture --test-threads 1
```

Record (equipment, library, platform, date, result):

| Date | Equipment and library | Platform | Tests | Result |
|---|---|---|---|---|
| 2026-11-14 | RTL-SDR Blog V3 (stated by its owner; reports `Realtek` / `SAT_54W_BEACON` / `00000020`, R820T tuner, EEPROM does not force the Bias-T), RTL-SDR Blog library V1.4.0 (Windows build) | Windows 11 x86_64, WinUSB on interface 0, release build | `hw_rtlsdr_identification`, `hw_rtlsdr_busy_in_another_program`, `hw_rtlsdr_each_gain_and_agc_mode_while_streaming` | Passed. Busy: Connect `DeviceBusy` while `rtl_test` held the unit, Discovery showed it unidentified, free again afterwards |
| 2026-11-14 | Same | Same | `hw_rtlsdr_streaming_at_each_rate` | Passed. 100.0 % of the nominal count from 225 001 to 2 560 000 S/s with one counter gap per run from 900 001 S/s (none at the two lowest rates); 2 880 000 S/s: 99.5 %, 786 gaps; 3 200 000 S/s: 98.5 %, 2 552 gaps. Driver loss 0 at every rate: the gaps above 2.56 MS/s are loss on the library side, which the driver cannot see (`NotObservable`). Antenna input not characterized (test mode replaces the samples) |
| 2026-11-14 | Same | Same | `hw_rtlsdr_contract_suite` | **Failed** first: (1) a second Connect returned `DeviceNotFound`, because Windows hides the strings of a unit this process holds; (2) `set_bandwidth(8 MHz)` failed at 1766 MHz ("No valid PLL values for 1770570000 Hz"). Fixed (an open unit with the serial is busy; only the 6 MHz bandwidth setting offered); passed on the rerun: 164 checks, 0 violations. The tuner printed "PLL not locked!" at 1766 MHz, which the library does not report |
| 2026-11-14 | Same | Same | `hw_rtlsdr_unplug_while_streaming` | Passed on the third attempt (the first two runs missed the operator's timing: no unplug in the window, then the unit already out before the open). Reader ended with `Disconnected`, status `Lost`/`Stopped`, driver loss 0, Disconnect succeeded |
| 2026-11-14 | Same unit, SMA open (nothing connected) | Same | `hw_bias_tee` (`crates/swr-device`, task 044), 30 s on | Passed. Multimeter on the SMA centre pin: 5.045 V on (open circuit), 0 V after Off and after shutdown (operator measurement). The test now takes the lowest gain of the declared table when the unit has an overall gain (a fixed 10 dB is not an R820T value) |
| 2026-11-14 | Same unit, SMA open (nothing connected) | Same, debug build | `hw_the_resources_list_probe_and_rescan_a_real_receiver` (`crates/swr-api/tests/hw_sdr_devices.rs`, task 204; `cargo test -p swr-api --features swr-sdr-hal/driver-rtlsdr --test hw_sdr_devices -- --ignored hw_ --nocapture`) | Passed. A rescan listed the unit as `rtlsdr:sn:00000020` (`Realtek`, `SAT_54W_BEACON (RTL2832U)`, serial shown as `****0020`), free; its capabilities were `unknown` before the probe; the probe read them by opening the unit briefly (revision 1: 0.5 to 1766 MHz, rates 225 001 to 300 000 and 900 001 to 3 200 000 S/s, one 6 MHz bandwidth, 29 gains of the table, AGC modes `tuner`, `rtl`, `tuner_rtl`, `cu8` 8 bit, the Bias-T declared with the driver's limitation text, device settings such as `frequency_correction`) and released it; the list then showed `lastKnown`; after Connect the resource answered `live` with the same capabilities and the list showed the unit `owned` |
| 2026-11-15 | Same unit, SMA open (nothing connected) | Same, debug build | `hw_the_control_resources_connect_configure_and_retune_a_real_receiver` (`crates/swr-api/tests/hw_sdr_devices.rs`, task 159; `cargo test -p swr-api --features swr-sdr-hal/driver-rtlsdr --test hw_sdr_devices -- --ignored hw_the_control --nocapture`) | Passed. Through the API only: connect (the unit `owned`, `connected`, its Bias-T `supported`, state not read back from the unit so shown `commanded`), a first configuration (137.1 MHz, 225 001 S/s, the lowest gain 0 dB, `cu8`) applied and read back, a frequency of 1 Hz refused with `sdr.out_of_range` and `It accepts: 500000 Hz to 1766000000 Hz`, a stream started, a retune to 137.62 MHz while streaming (one retune counted, no discontinuity), the status of the stream (688 128 samples in about 3 s, 227 481 S/s measured, no loss, the driver's counter `detectedByDriver` 0 and the unit's `notObservable`, no temperature sensor reported as `supported: false`), then disconnect: the unit free again. The Bias-T was never switched on by this test. The `lastError` of the status shows the `sdr.invalid_state` of the Bias-T switch-off the manager sends at connect before the first configuration (see [swr-api.md](../modules/swr-api.md#sdr-device-control)) |
| 2026-11-25 | Same unit (RTL-SDR Blog V3, `Realtek` / `SAT_54W_BEACON` / `00000020`, R820T tuner, EEPROM does not force the Bias-T), RTL-SDR Blog library V1.4.0, SMA open | Windows 11 x86_64 (Intel i7, 8 logical CPUs), **release** build | `hw_campaign_rtlsdr` (task 045), 15 s per run, test mode, [result](results/2026-11-25-221358-rtlsdr-0020-dev-pc-windows.json) | **Passed.** Contract suite 164 checks, 0 violations. Streaming in test mode (loss counted by the counter, because the library reports none): 100.0 % of the nominal count with no gap from 225 001 to 300 000 S/s and with **one gap per run (the start-up artifact)** from 900 001 to 2 560 000 S/s; **2 880 000 S/s: 99.2 %, 3 606 gaps; 3 000 000 S/s: 79.9 %, 96 502 gaps (a rate the unit does not sustain); 3 200 000 S/s: 99.3 %, 3 558 gaps**. Driver loss 0 and reported loss 0 at every rate (the loss above 2.56 MS/s is on the library side and `NotObservable`). Longest wait between reads 146 ms at 225 001 S/s to 11 ms at 3.2 MS/s. CPU of the process 0.0–1.0 % of one core at every rate (Windows measure, order of magnitude). 11 setting round trips consistent; retune from 0.5 MHz to 137.1 MHz while streaming kept the samples flowing; Bias-T on and off while streaming, status follows (last commanded); 5 connect cycles, about 1.05 s each (the Windows library's open). Lossless rates by the criterion of the campaign: up to 2.56 MS/s. Unplug and replug: not run in the campaign (no soft unplug on Windows; the manual test passed on 2026-11-14) |
| 2026-11-25 | None | Linux x86_64 (WSL2 Ubuntu on the development PC), Linux ARM64 (Raspberry Pi 4 and 3) | `hw_campaign_rtlsdr` | **Not run on Linux**: the WSL on the development PC cannot reach the dongle (USB passthrough needs `usbipd-win`, installed with administrator rights); the Raspberry Pi 3 did not answer; the Raspberry Pi 4 with an RTL-SDR runs the owner's station and was left alone. The campaign runner and its tests ran on Linux x86_64 against simulated units only. Nothing declared for Linux |
