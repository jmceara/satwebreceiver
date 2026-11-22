# rtl_tcp

An RTL-SDR dongle served over TCP by `rtl_tcp` on a local or remote host, opened by the station as a
device of the device manager through the driver `rtltcp` (feature `driver-rtltcp`, task 281,
[ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md)). Driver structure and rules:
[swr-sdr-hal.md](../modules/swr-sdr-hal.md#rtl_tcp-driver). The dongle itself (tuners, gain tables,
library behaviour): [rtl-sdr.md](rtl-sdr.md).

## State

| Item | State |
|---|---|
| Driver | Implemented (task 281); in the default build, no native library |
| Tests without hardware | Protocol bytes, capabilities per greeting, device against the scriptable test server on loopback (commands on the wire, stream, busy, wrong greeting, closure, refusal, silence), contract suite for five kinds of greeting |
| Real server | **Tested** (task 287): RTL-SDR Blog V1.4.0 `rtl_tcp` with an RTL-SDR Blog V3 on a Pi 4, wired gigabit ([real-hardware tests](#real-hardware-tests)) |

## Protocol

Read on 2026-11-21 from `src/rtl_tcp.c`, `src/librtlsdr.c` and `include/rtl-sdr.h` of the osmocom rtl-sdr
repository (`https://github.com/osmocom/rtl-sdr`, branch master) and the RTL-SDR Blog fork
(`https://github.com/rtlsdrblog/rtl-sdr-blog`, branch master), both GPL-2.0-or-later. The protocol code of
the two `rtl_tcp.c` files is the same. Nothing is copied: the layout and the codes below are interface
facts written from that reading ([licensing.md](../compliance/licensing.md)).

- **Greeting**, sent once to each accepted client: 12 bytes, `RTL0`, tuner type (`u32`), gain count
  (`u32`), both big-endian. A field the server could not read stays 0.
- **Stream**: after the greeting, raw IQ bytes from `rtlsdr_read_async` and nothing else; 8-bit unsigned
  interleaved I/Q is the librtlsdr convention (the server forwards the buffers unchanged).
- **Commands**: 5 bytes, a code and a big-endian `u32` parameter. The server never answers.
- **One client at a time**: `listen(sock, 1)`; while a client is served the server does not call
  `accept`, so a second client completes the TCP handshake in the backlog and receives no greeting until
  the first one leaves. The server drops its client when no IQ buffer arrives for 5 s or a send fails.
- **Server defaults**: port 1234, address 127.0.0.1 (`-a` to listen elsewhere), 2.048 MS/s, 100 MHz,
  tuner AGC (gain 0), Bias-T off unless `-T`.

| Code | Call on the server | Parameter | Used by the driver |
|---|---|---|---|
| `0x01` | `rtlsdr_set_center_freq` | hertz | Yes |
| `0x02` | `rtlsdr_set_sample_rate` | samples per second | Yes |
| `0x03` | `rtlsdr_set_tuner_gain_mode` | 0 tuner AGC, 1 manual | Yes |
| `0x04` | `rtlsdr_set_tuner_gain` | tenths of a decibel | Yes (known table) |
| `0x05` | `rtlsdr_set_freq_correction` | ppm, two's complement | Yes |
| `0x06` | `rtlsdr_set_tuner_if_gain` | stage in the high 16 bits, gain (signed) in the low 16 | No |
| `0x07` | `rtlsdr_set_testmode` | 0 / 1 | Yes (`test_mode`) |
| `0x08` | `rtlsdr_set_agc_mode` (RTL2832 digital AGC) | 0 / 1 | Yes |
| `0x09` | `rtlsdr_set_direct_sampling` | 0 off, 1 I input, 2 Q input | Yes |
| `0x0a` | `rtlsdr_set_offset_tuning` | 0 / 1 | Yes (not R82xx) |
| `0x0b` | `rtlsdr_set_xtal_freq` (RTL2832 clock) | hertz | No |
| `0x0c` | `rtlsdr_set_xtal_freq` (tuner clock) | hertz | No |
| `0x0d` | `rtlsdr_set_tuner_gain` with entry `index` of the server's table | index | Yes (table not known) |
| `0x0e` | `rtlsdr_set_bias_tee` (GPIO 0) | 0 / 1 | Only when declared |

Any other code is ignored by both servers; neither has a code above `0x0e`.

**Correction to ADR-034 and to the task text.** Both were written expecting the Bias-T command in the
RTL-SDR Blog fork only. The osmocom master read on 2026-11-21 has the same `0x0e`. Older releases and
the compatible servers may not have it, and the protocol gives no reply, so the driver still offers the
Bias-T only when the operator declares it with the source option `rtltcp.biasTeeFork`. The option keeps
its name (configuration contract of task 280); it now means "the server accepts the Bias-T command".

### Server variants

| Server | Status |
|---|---|
| osmocom rtl-sdr `rtl_tcp` | Protocol read (above); not tested |
| RTL-SDR Blog `rtl_tcp` | Protocol read (above); not tested |
| rtl_tcp_andro, rsp_tcp, rtlmux, SDRangel Remote TCP sink in rtl_tcp mode | Named compatible by ADR-034; not read, not tested |

A server is declared compatible here only after a recorded real test.

## Capabilities

Built from the greeting, the source options and facts of librtlsdr; nothing is read back.

| Capability | Value | Source |
|---|---|---|
| Frequencies | R820T: 500 kHz – 1766 MHz (as [rtl-sdr.md](rtl-sdr.md#capabilities)); any other tuner: 1 Hz – 4 294 967 295 Hz (the `u32` of the command); a sampling input: 0 – 28.8 MHz | RTL-SDR Blog V3 datasheet; `rtl-sdr.h` |
| Sample rates | (225 kHz, 300 kHz] and (900 kHz, 3.2 MHz] | `rtlsdr_set_sample_rate` |
| Bandwidth | None: the protocol has no bandwidth command; the server's library follows the sample rate | `rtl_tcp.c` |
| Gain | The tuner's table when its length equals the gain count of the greeting: E4000 14 values (−1.0 – 42.0 dB), FC0012 5 (−9.9 – 19.2 dB), FC0013 23 (−9.9 – 19.7 dB), R820T and R828D 29 (0 – 49.6 dB), set with `0x04`. Otherwise, with a gain count of 2 or more and a tuner other than FC2580 or unknown, a stage `tuner` with indices `0 … count − 1`, set with `0x0d`. FC2580, unknown tuners (placeholder table) and a count below 2: no gain | `rtlsdr_get_tuner_gains`, identical in both repositories |
| AGC modes | `tuner` (`0x03` with 0), `rtl` (`0x08`), `tuner_rtl`; without gain only `rtl` | `rtl_tcp.c` |
| Device settings | `frequency_correction` (−1000 – 1000 ppm), `direct_sampling` (`normal`, `i_branch`, `q_branch`; an unknown tuner only the two sampling inputs, default `i_branch`), `offset_tuning` (not R820T/R828D, not an unknown tuner), `test_mode` | Same keys as the RTL-SDR driver |
| Bias-T | `Supported` (no read-back, state `LastCommanded`) only when the source declares `rtltcp.biasTeeFork`; `Unsupported` otherwise | Operator declaration |
| Format | `cu8`, 8 bits | librtlsdr convention |
| Changes while streaming | Frequency, gain, AGC, Bias-T; not the sample rate | Driver choice (as the RTL-SDR driver) |

At Connect the driver sends test mode off, RTL AGC off, manual gain at the lowest value of the table (or
index 0), and Bias-T off when declared. An undeclared Bias-T is never commanded, so a server started with
`-T` keeps powering its antenna.

## Identity

The descriptor of a connected server: manufacturer `rtl_tcp`, model `<tuner>, <count> gain values` (for
example `R820T tuner, 29 gain values`), no serial, path `<host>:<port>`. The device manager stores it as
the server identity (ADR-034 decision 3), so a different dongle behind the same address is noticed.

## Stream and sample loss

The server streams from the moment a client connects; the station's reader thread drains the socket all
the time and keeps the bytes only while a stream runs. The ring holds 64 blocks of 32 768 samples
(4 MiB, about 0.87 s at 2.4 MS/s). Two loss counters: the server's own queue drops (up to 500 buffers,
`-n`) are not reported by the protocol (`NotObservable`); a full ring in the station is counted
(`DetectedByDriver`) and the next block carries the discontinuity.

## Errors

| Situation | Code | Retried by the device manager |
|---|---|---|
| Name, host, port, connect timeout | `sdr.name_unresolved`, `sdr.host_unreachable`, `sdr.connection_refused`, `sdr.connection_timeout` | Yes |
| Connected, no greeting within the connect timeout (another client holds the server) | `sdr.device_busy` | Yes |
| Source already open in this station | `sdr.device_busy` at once | Yes |
| Greeting without `RTL0` (another protocol on the port) | `sdr.protocol_error` | No (final) |
| Server closes, resets, or a command write fails | `sdr.device_disconnected` | Yes |
| No byte for the inactivity timeout | `sdr.stream_silent` | Yes |

A server of another protocol that waits for the client to speak first also sends no greeting, and is
therefore reported busy, not as a protocol error.

## Bandwidth

The whole band as 8-bit IQ, 2 bytes per sample: 1.024 MS/s ≈ 16.4 Mbit/s, 2.048 MS/s ≈ 32.8 Mbit/s,
2.4 MS/s ≈ 38.4 Mbit/s, 3.2 MS/s ≈ 51.2 Mbit/s (ADR-034 decision 8). The protocol has no compression.
Measurement on the test boards: pending (task 284 did not run it; [operator guide](../operations/remote-receivers.md#tests-and-figures)).

## Real-hardware tests

`crates/swr-sdr-hal/tests/hw_rtltcp.rs`. Start `rtl_tcp -a 0.0.0.0 -p 1234` on the host the dongle is
plugged into, then on the station:

```text
SWR_HW_RTLTCP_HOST=<server address> cargo test -p swr-sdr-hal --test hw_rtltcp -- --ignored hw_ --nocapture --test-threads 1
```

| Test | What it checks |
|---|---|
| `hw_rtltcp_contract_suite` | The contract suite against the real server |
| `hw_rtltcp_streams_at_2048_ksps` | 10 s at 2.048 MS/s at the highest gain: samples read at least 90 % of the nominal count; prints throughput and losses |

Record (server version, hosts, network, date, throughput, result):

| Date | Server and dongle | Station and network | Tests | Result |
|---|---|---|---|---|
| — | rtl_tcp on the Pi 4 test board | Windows x86_64 station | — | Pending: not run in task 281 (unattended session, no server started on the board) |
| — | rtl_tcp on one Pi test board, SpyServer on the other, two receptions at once, one board power-cycled during a pass (task 284) | Windows x86_64 station | — | Pending: not run in task 284 (unattended session, no server on the boards); the loopback test `crates/app/tests/remote_sources.rs` passed |
| 2026-11-22 | RTL-SDR Blog V1.4.0 `rtl_tcp -T` (Bias-T on at the server), RTL-SDR Blog V3 (R820T), Pi 4 `pi-server-1` | Windows x86_64 station, wired gigabit | `hw_rtltcp_contract_suite`, `hw_rtltcp_streams_at_2048_ksps` | Passed: 162 checks, 0 violations; 1.955 MS/s (31.3 Mbit/s), 0 lost (task 287) |
| 2026-11-22 | Same server, plus SpyServer/Airspy Mini on `pi-station` (Wi-Fi), two GOES HRIT receptions at once | Windows x86_64 release station | Interface: add, save, test; servers killed (`kill -9`) and restarted | Passed: both reconnected without a command and resumed; no carrier lock (no antenna). `SIGTERM` does not stop `rtl_tcp`: it drops the client and keeps listening. With `rtltcp.biasTeeFork` the Bias-T was commanded on, off and on (`commanded`, not measured) (task 287) |
