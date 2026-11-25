# SpyServer

A receiver served over TCP by Airspy SpyServer (RTL-SDR, Airspy One, Airspy HF+) on a local or remote host,
opened by the station as a device of the device manager through the driver `spyserver` (feature
`driver-spyserver`, task 282, [ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md)). Driver
structure and rules: [swr-sdr-hal.md](../modules/swr-sdr-hal.md#spyserver-driver). The receivers themselves:
[rtl-sdr.md](rtl-sdr.md), [airspy.md](airspy.md).

## State

| Item | State |
|---|---|
| Driver | Implemented (task 282); in the default build, no native library |
| Tests without hardware | Protocol bytes and parsing with every range check, the reader side (framing, gaps, malformed messages, hand-over, `PING`), the device against a loopback stand-in (`testing::spyserver_server`, which numbers its IQ messages as one series and its other messages 0, as the real server does): stream selection, commands, `cs16` and `cu8`, read-only mode and hand-over, gaps, no gap from a `PONG` between IQ messages, keep-alive, refusals; contract suite for an RTL-SDR (`cs16`, `cu8`) and an Airspy |
| Real server | **Tested** (task 287): SpyServer 2.0.1922 arm64 with an Airspy Mini on a Pi 4 ([real-hardware tests](#real-hardware-tests)). Its RTL-SDR backend hung after repeated open/close (see the record) |

## Protocol

SpyServer is closed source. Protocol 2.0.1700 is restated here from public clients: the SDR++
`spyserver_source` module (`source_modules/spyserver_source/src/spyserver_protocol.h` and
`spyserver_client.cpp`, `https://github.com/AlexandreRouma/SDRPlusPlus`, branch master, GPL-3.0), read on
2026-11-21 and again on 2026-11-22; gr-osmosdr's `spyserver` source and SDRangel's `remotetcpinput` were the
other clients named by ADR-034 (gr-osmosdr's file was not found at its former path on 2026-11-22). Nothing is
copied: the layout below is interface facts written from that reading
([licensing.md](../compliance/licensing.md#procedure-for-reusing-code),
[third-party.md](../compliance/third-party.md#protocols-studied)).

- **Integers**: every field is a little-endian `u32`.
- **Command** (client to server): `CommandType`, `BodySize`, body. `HELLO` (0): `ProtocolVersion`
  (`2 << 24 | 0 << 16 | 1700` = `0x020006A4`) followed by the client name, no terminator; the station sends
  `SatWebReceiver` and nothing else (ADR-034 decision 7). `SET_SETTING` (2): `Setting`, `Value`. `PING` (3):
  empty body.
- **Settings**: `STREAMING_MODE` 0 (IQ only = 1), `STREAMING_ENABLED` 1, `GAIN` 2, `IQ_FORMAT` 100,
  `IQ_FREQUENCY` 101, `IQ_DECIMATION` 102, `IQ_DIGITAL_GAIN` 103 (not sent), FFT settings 200–205 (not sent:
  the station computes its own spectrum).
- **Message** (server to client): a 20-byte header `ProtocolID`, `MessageType`, `StreamType`,
  `SequenceNumber`, `BodySize`, then the body (at most 1 MiB, `SPYSERVER_MAX_MESSAGE_BODY_SIZE`). The low 16
  bits of `MessageType` are the type; SDR++ reads the high 16 bits of an IQ message as a gain in decibels
  and scales the samples by it; the station ignores them (no level is calibrated from the samples).
- **Message types**: `DEVICE_INFO` 0, `CLIENT_SYNC` 1, `PONG` 2, `READ_SETTING` 3, IQ 100–103 (`uint8`,
  `int16`, `int24`, `float`), AF 200–203, FFT 300–301.
- **`DEVICE_INFO`** (48 bytes): `DeviceType` (0 none, 1 Airspy One, 2 Airspy HF+, 3 RTL-SDR),
  `DeviceSerial`, `MaximumSampleRate`, `MaximumBandwidth`, `DecimationStageCount`, `GainStageCount`,
  `MaximumGainIndex`, `MinimumFrequency`, `MaximumFrequency`, `Resolution`, `MinimumIQDecimation`,
  `ForcedIQFormat` (0 none, 1 `uint8`, 2 `int16`, 3 `int24`, 4 `float`, 5 `dint4`).
- **`CLIENT_SYNC`** (36 bytes): `CanControl`, `Gain`, `DeviceCenterFrequency`, `IQCenterFrequency`,
  `FFTCenterFrequency`, `MinimumIQCenterFrequency`, `MaximumIQCenterFrequency`, `MinimumFFTCenterFrequency`,
  `MaximumFFTCenterFrequency`.
- **Several clients**: one controls the receiver (`CanControl`), the others receive its band.

Confirmed against SpyServer 2.0.1922 (2026-11-22): the IQ messages form their own numbered series and the
server's other messages (the `CLIENT_SYNC` it repeats about once a second) carry number 0, so the station
counts gaps across IQ messages only. Not confirmed from the sources read: whether a client without control may choose its own
decimation and IQ frequency inside the controller's band; whether the server hands control to a connected
client when the controller leaves (it sends a new `CLIENT_SYNC`, or not); and what a server with no room
for another client does (closes, stays silent, or sends a `DEVICE_INFO` of type 0: all three are
`sdr.device_busy`). Each is checked by the real-server test and recorded below.

## Handshake and validation

The station sends `HELLO` and reads at most 16 messages within the connect timeout until it has
`DEVICE_INFO` and `CLIENT_SYNC`, then sends `STREAMING_MODE` (IQ only), `IQ_FORMAT` and `IQ_DECIMATION`.
Every field is range-checked: a body over 1 MiB, a maximum rate of 0 or over 100 MS/s, more than 24
decimation stages, a minimum decimation over the stage count, a maximum gain index over 1000, a frequency
range that is empty, a forced `dint4` or unknown format, a gain index of `CLIENT_SYNC` over the maximum, a
`CLIENT_SYNC` or `DEVICE_INFO` shorter than its fields, an IQ message of another format or of a split
sample: `sdr.protocol_error`, final. A major version from 0 to 15 other than 2 on a known message type is
`sdr.protocol_version`; any other identifier (an `rtl_tcp` greeting reads as major `0x30`) is another protocol
on the port, `sdr.protocol_error`. Bodies are read through fixed buffers: nothing the server sends sizes an
allocation.

## Capabilities

From `DEVICE_INFO` and the connection's format:

| Item | Value |
|---|---|
| Frequencies | `MinimumFrequency`–`MaximumFrequency`, continuous |
| Sample rates | `MaximumSampleRate >> d` for `d` from `MinimumIQDecimation` to `DecimationStageCount`: the server decimates; the pipeline chooses the least rate that suits it |
| Gain | One stage `gain`, indices `0..=MaximumGainIndex` (none when it is 0); the index is the server's, not decibels |
| Bandwidth, AGC, Bias-T | None: protocol 2.0.1700 has no command (`Unsupported`) |
| Format | `cs16` by default; `cu8` with the source option `spyserver.format`; a format the server forces wins (`float` as `cf32`; `int24` is `sdr.unsupported`) |
| Resolution | The lesser of `Resolution` and the format's bits |
| Changes while streaming | Frequency and gain; not the rate |

## Control and read-only mode

When `CLIENT_SYNC` says control is allowed the station sets decimation, IQ frequency and gain. When it says
another client controls the receiver the device is read-only (owner's decision, ADR-034 decision 5): the
applied settings are the server's (IQ centre and gain of the latest `CLIENT_SYNC`; the rate of the
decimation the station asked for at Connect), every setting command is refused with `sdr.read_only`, and the
stream follows the controller; a change of IQ centre is a discontinuity. A valid `Configure` refused then is
kept; when a `CLIENT_SYNC` reports control allowed the station writes that decimation, frequency and gain
and leaves read-only, and the device manager publishes the settings. The fallback of ADR-034 decision 5 b
(reconnect at the reconnection interval when a real server never hands control over) is not implemented:
it waits for the real-server test. A reception on a read-only source starts only while the server is on its
frequency and rate, and stops when the controller retunes ([app.md](../modules/app.md#reception), task 284).

## Identity

Descriptor: manufacturer `SpyServer`, model the receiver type (`RTL-SDR`, `Airspy One`, `Airspy HF+`, or
`receiver type <n>`), serial `DeviceSerial` in eight hexadecimal digits, path `<host>:<port>`: the server
identity `(device type, serial)` of ADR-034 decision 3.

## Stream and sample loss

IQ bodies go straight into the transport's ring. Two loss counters, both `DetectedByDriver`: messages the
server's sequence numbers show lost (a gap counts the missing messages times the samples of the last IQ
message, and the next block is a discontinuity), and the station's ring when full. `PING` every 2 s keeps an
idle connection; while the stream is off (`STREAMING_ENABLED` 0, sent at each stop) the silence limit is
the inactivity timeout plus 2 s.

## Errors

| Situation | Code | Retried |
|---|---|---|
| Source already open in this process | `sdr.device_busy` | yes |
| Server closes, stays silent or offers no receiver (type 0) during the handshake | `sdr.device_busy` | yes |
| Major version other than 2 | `sdr.protocol_version` | no |
| Another protocol, malformed or oversized message | `sdr.protocol_error` | no |
| Forced `int24` format | `sdr.unsupported` | no |
| Setting command while another client controls | `sdr.read_only` | — |
| Closure, reset, failed write; silence | `sdr.device_disconnected`; `sdr.stream_silent` | yes |

## Bandwidth

The decimated band only: rate after decimation × 2 bytes (`uint8`), 4 (`int16`) or 8 (`float`), plus under
1 % of headers (ADR-034 decision 8).

| Receiver | Decimation | Rate | `cu8` | `cs16` |
|---|---|---|---|---|
| RTL-SDR at 2.4 MS/s | 0 | 2.4 MS/s | 38.4 Mbit/s | 76.8 Mbit/s |
| RTL-SDR at 2.4 MS/s | 1 | 1.2 MS/s | 19.2 Mbit/s | 38.4 Mbit/s |
| RTL-SDR at 2.4 MS/s | 2 | 600 kS/s | 9.6 Mbit/s | 19.2 Mbit/s |
| Airspy Mini at 6 MS/s | 2 | 1.5 MS/s | 24 Mbit/s | 48 Mbit/s |

## Real-hardware tests

`crates/swr-sdr-hal/tests/hw_spyserver.rs`. Start `spyserver` on the host the receiver is plugged into, then
on the station:

```text
SWR_HW_SPYSERVER_HOST=<server address> cargo test -p swr-sdr-hal --test hw_spyserver -- --ignored hw_ --nocapture --test-threads 1
```

| Test | What it checks |
|---|---|
| `hw_spyserver_contract_suite` | The contract suite against the real server |
| `hw_spyserver_throughput_per_decimation` | 10 s at each of the four highest rates in `cs16`: at least 90 % of the nominal count; prints throughput, losses and server gaps |
| `hw_spyserver_second_client_is_read_only` | With SDR# or SDR++ connected first: read-only, `sdr.read_only`; prints whether control is handed over within 60 s after that client leaves |

Record (date, SpyServer version, hosts, network, throughput per decimation, result):

| Date | Server and receiver | Station and network | Tests | Result |
|---|---|---|---|---|
| — | SpyServer with an RTL-SDR on the Pi 3 or Pi 4 test board | Windows x86_64 station | — | Pending: not run in task 282 (unattended session, no server on the boards) |
| — | Two hosts at once with rtl_tcp (task 284) | Windows x86_64 station | — | Passed in task 287: see [rtl-tcp.md](rtl-tcp.md#real-hardware-tests) |
| 2026-11-22 | SpyServer 2.0.1922 arm64, Airspy Mini, Pi 4 `pi-station` (`enable_bias_tee = 1`) | Windows x86_64 station, board on Wi-Fi (~100 Mbit/s) | `hw_spyserver_contract_suite`, `hw_spyserver_throughput_per_decimation` | Contract passed: 160 checks, 0 violations. Throughput failed at 6 MS/s: 3.2 MS/s received (102 Mbit/s, the Wi-Fi limit). Use decimation or `cu8` over Wi-Fi (task 287) |
| 2026-11-22 | SpyServer 2.0.1922 arm64, RTL-SDR Blog V3, Pi 4 `pi-server-1` | Windows x86_64 station, wired gigabit | `hw_spyserver_contract_suite` | Failed: 156 checks, 2 violations (`sdr.device_busy`): the server stops accepting after a few quick open/close cycles (CLOSE-WAIT, needs `kill -9`). Server-side; the client did not hang (task 287) |
| 2026-11-22 | SpyServer 2.0.1922 arm64 as a systemd service on `pi-station`, Airspy Mini at 6 MS/s, `maximum_bandwidth = 3000000`, `force_8bit = 1`, `enable_bias_tee = 1` | Windows x86_64 station, board on Wi-Fi | `hw_spyserver_contract_suite`, `hw_spyserver_throughput_per_decimation` (reads `cu8` when the server offers only 8-bit) | Passed: 160 checks, 0 violations; 2.99 MS/s (47.9 Mbit/s), 1.50, 0.75, 0.37 MS/s, **0 lost**. The earlier loss figures were a driver defect: the server numbers its other messages (repeated `CLIENT_SYNC`, number 0) apart from the IQ series, and the driver compared them; fixed (task 287 follow-up) |
| — | Second client read-only | — | `hw_spyserver_second_client_is_read_only` | Pending: needs SDR# or SDR++ connected first |
