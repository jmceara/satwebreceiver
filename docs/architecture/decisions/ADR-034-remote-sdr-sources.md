# ADR-034 — Remote SDR sources: receivers served over the network as devices of the device manager

- **Status:** Accepted within task 278 (2026-11-21), pending the owner's review. The three points the owner decided in
  chat on 2026-11-21 (a changed but compatible receiver is a warning only; a SpyServer controlled by another client is
  read in read-only mode; remote sources count in `sdr.maxConnectedDevices`) are recorded as his decisions; the rest
  was chosen by the task from the proposals of the task file and may be revised by the owner before task 279 starts.
- **Date:** 2026-11-21
- **Related:** [requirements](../../requirements/sdr-hal.md#remote-receivers), tasks 278–286,
  [swr-device.md](../../modules/swr-device.md#connection-management),
  [swr-sdr-hal.md](../../modules/swr-sdr-hal.md#device-contract), [swr-pipeline.md](../../modules/swr-pipeline.md#instances),
  [data-flow.md](../data-flow.md), [baseline.md](../../security/baseline.md) (NET-9),
  [ADR-009](ADR-009-sdr-hal-native-drivers.md), [ADR-029](ADR-029-live-gain-of-a-pipeline-owned-device.md),
  [ADR-030](ADR-030-orbital-data-sources-and-outbound-requests.md).

## Context

The owner wants RTL-SDR dongles served by another machine (or by the station itself on `localhost`) read like local
receivers, first through rtl_tcp and SpyServer, several at once on different hosts feeding different pipelines. The
host is not always on; when it comes back the station must reconnect alone. Today a driver finds its units by
enumeration and a unit that fails to open is `Failed` and never retried; a remote source is instead an address the
operator writes, and a host that is off must be waited for. These are contract and behaviour changes.

## Decision

1. **Configuration.** `sdr.remoteSources`: a list of at most **16** entries, each `{ id, name, protocol, host, port,
   connectTimeoutMs, inactivityTimeoutMs, reconnect: { enabled, initialIntervalMs, maxIntervalMs }, options }`.
   `id` is a slug `[a-z0-9][a-z0-9-]{0,31}`, unique; `name` 1–64 characters; `protocol` `rtltcp` or `spyserver`
   (later `soapyremote`, `sdrpp`; an unknown value is refused); `host` a DNS name (RFC 1123 labels, at most 253
   bytes), an IPv4 literal or an IPv6 literal (with or without brackets) — no scheme, path, user or port; `port`
   1–65535; connect timeout 1–30 s (default 5 s); inactivity timeout 1–60 s (default 5 s); reconnection enabled by
   default, initial interval 2 s, maximum 60 s, both within 0.5 s–3600 s and initial ≤ maximum; `options` only the
   keys the protocol declares (for example `rtltcp.biasTeeFork`, `spyserver.format`), validated per protocol. The
   reconnection policy of a remote source lives only here: `sdr.devices.<id>` keeps, as for every device, the stored
   settings, the Bias-T choice and `connectAtStartup` (default off), and a `reconnect` block there for a remote
   identifier is refused. The configuration write is the administrator's only (the configuration facade's rule);
   nothing secret is stored. **Live changes:** adding a source lists it at once (a rescan is requested); removing or
   editing a source nobody owns applies at once; name and reconnection policy of an owned source apply at once; the
   API refuses removal, a host, port, protocol or option change of an owned source with `device.remote_source_in_use` (the
   operator disconnects it first). A change that still reaches an owned source (a file edited before a restart) is
   used at its next connection. Changing the protocol makes a new device (new identifier).
2. **Driver shape.** One HAL driver per protocol, `rtltcp` (feature `driver-rtltcp`) and `spyserver` (feature
   `driver-spyserver`), pure Rust over `std::net`, no native library and no new crate (nothing in the two protocols
   needs one: fixed binary headers, big- or little-endian integers, TCP). A shared private transport
   `drivers/net/` (task 279). **Contract version 1.2**, a compatible addition in `contract/remote.rs`:
   `RemoteEndpoint { source_id, driver, host, port, connect_timeout, inactivity_timeout, options }`,
   `RemoteEndpoint::descriptor()` (the `DeviceDescriptor` of the source, built without I/O: manufacturer and model
   unknown until connected, no serial, connection path `<host>:<port>`, not simulated), and
   `DriverEntryPoint::new_remote(connect_remote)` with `connect_remote(&RemoteEndpoint) -> Result<Box<dyn Device>>`,
   `is_remote()` and `validated()` wrapping it like `connect`. A remote entry point's `discover()` returns nothing and
   its `connect(&descriptor)` is `DeviceNotFound`. Consumers surveyed: `swr-device` (lists the configured sources and
   calls `connect_remote` for them — the only new caller), the existing drivers (unchanged: they never build a remote
   entry point), the contract suite (gains a remote run against the test server of task 279), the test stubs
   (unchanged). Drivers stay stateless: the endpoint is handed at each connection.
3. **Discovery and identity.** Every configured source whose protocol has a known driver is listed, reachable or
   not; a source whose driver is not compiled or not implemented is listed too, with that driver state, and its
   Connect is refused with the driver's code. Discovery never opens a connection: reachability comes from the last
   attempt (`Available` before any attempt or after one that answered, the failure reason otherwise). Identifier
   `<driver>:net:<source id>` (`rtltcp:net:a`, `spyserver:net:b`, later `soapysdr:net:c`, `sdrpp:net:d`), stable when
   host or port change; a remote entry is never merged with a USB unit (the same dongle served on `localhost` is held
   by its server, so its USB entry is busy). The loss rule "absent from two scans" does not apply to remote sources.
   **Server identity:** rtl_tcp → `(tuner type, gain count)` of the greeting; SpyServer → `(device type, serial)` of
   `DEVICE_INFO`. The last one seen is stored in `sdr.devices.<id>.remoteIdentity`, written only when it changes.
   First connection: recorded. A different identity is **compatible** when the source's stored settings validate
   against the new receiver's capabilities (the HAL validation layer, `capabilities_for` and the `check_*`
   functions); then it is accepted (owner's decision), stored, `ConnectionEvent::IdentityChanged { id, previous,
   current }` is published, logged once at `Warning` in the SDR category, and the device's state carries the warning
   `device.identity_changed`: its standard state is `Warning` while the life cycle is `Connected` or `Streaming`,
   until the operator disconnects it. An **incompatible** receiver met by an automatic connection (reconnection,
   start-up, an instance's source connector) is refused: the connection is closed, nothing is applied, the stored
   identity is kept, the device is `Reconnecting` with `device.identity_incompatible` (the reason names the first
   setting refused) and retried by its policy, in case the right receiver comes back. An operator's own Connect
   accepts it like a USB unit (refused stored values logged, the unit opens with its defaults) with the warning.
4. **Unattended reconnection.** For a remote source a network failure is never `Failed`: at an operator's Connect,
   at start-up (`connectAtStartup`) and from an instance's source connector (task 234), the device takes its worker
   and its slot and becomes `Reconnecting` with the reason; `connect(id)` returns `ConnectionError::Reconnecting`
   carrying it. Reconnectable: `sdr.name_unresolved`, `sdr.host_unreachable`, `sdr.connection_refused`,
   `sdr.connection_timeout`, `sdr.device_busy` (no greeting within the connect timeout, a SpyServer that refuses a
   new client), `sdr.stream_silent` (no byte for the inactivity timeout while streaming, or for the inactivity
   timeout plus the `PING` interval while idle), `sdr.device_disconnected` (closed, reset, failed write) and
   `device.identity_incompatible`. Final (`Failed`, no retry, the operator reconnects): `sdr.protocol_error` (wrong
   greeting or magic: another protocol on the port; a malformed message), `sdr.protocol_version` (a SpyServer major
   version other than 2), a driver not compiled. Policy per source (decision 1), no attempt limit; reconnection off
   makes a network failure at Connect `Failed` and a loss `Lost`, as today. The 600 s cap of `ReconnectPolicy` is
   raised to 3600 s for remote identifiers only. On success the existing path runs unchanged: stored settings and
   Bias-T choice re-applied, the stream resumes on the same lease, the first read is a discontinuity, so a running
   pipeline continues without the operator. Each attempt is a `ReconnectAttempt` with its failure. Disconnect
   cancels.
5. **Several sources at once.** Each remote source is its own device: its own worker (`swr-dev-<n>`), its own
   reader thread (`swr-net-<n>`) and its own bounded ring; one pipeline per source stays the rule. Remote sources
   count in `sdr.maxConnectedDevices` with the USB devices (owner's decision); a reconnecting source keeps its slot;
   a configured source nobody connected takes none; the "test connection" action of task 283 is a probe and holds a
   slot while it lasts ([probe](../../modules/swr-device.md#capability-cache-and-probe)). An rtl_tcp server busy with
   another client is `sdr.device_busy`, retried. **Read-only SpyServer** (owner's decision): when `CLIENT_SYNC` says
   control is not allowed the device connects anyway in read-only mode: the stream follows the controller's
   frequency, gain and rate; the applied settings and the capabilities' current values are the server's as reported;
   every setting command is refused with `sdr.read_only` (class conflict, the message says another client controls the
   receiver); the device status carries `read_only: true`. (a) The source preparer of an instance (task 168) refuses
   the start of an instance on a read-only source whose rate differs from the rate it would set, or whose centre
   frequency differs from the one it would tune by more than the tuning resolution of the server, with
   `pipeline.source_read_only` (class unavailable, both values in the message); nothing is built, the autostart keeps
   waiting and polls again, never a silent wrong reception. A controller that changes frequency or rate while an
   instance runs makes the composition root stop that instance with the same code, after which it waits as above;
   a gain change is only recorded with the reception. (b) When `CLIENT_SYNC` reports control allowed, the station
   takes control, re-applies its stored settings (a discontinuity), publishes `SettingsChanged` and leaves read-only.
   If task 282 finds on a real server that control is not handed to a connected client, a read-only source whose
   stream no running instance holds reconnects at its reconnection interval to try again; one an instance holds
   is not interrupted.
6. **Reception first.** Network reads only on the source's reader thread, which reads into pool blocks, always
   drains the socket and pushes into the ring; a full ring drops and counts (`DetectedByDriver`); no allocation, lock
   or log per block. Name resolution runs on a short-lived thread with the connect timeout as its limit, at most one
   in flight per source (an abandoned one still running makes the next attempt fail with `sdr.name_unresolved`
   without a new thread). Connects use `connect_timeout` per resolved address within the connect timeout overall,
   writes a write timeout; the manager's open wait for a remote source is its connect timeout plus 5 s. Control
   messages arriving on the stream socket (SpyServer) reach the device through a latest-value hand-over the reader
   never waits on. No unbounded queue.
7. **Security.** Rule NET-9 is extended: outbound TCP only to the hosts and ports written in `sdr.remoteSources`
   (none by default), bounded in number (16 sources, one connection each, one test at a time per source), in time
   (the timeouts) and in memory (the rings); no discovery (no SSDP, mDNS or broadcast). Nothing about the station is
   sent: rtl_tcp carries only commands, the SpyServer `HELLO` carries the fixed client name `SatWebReceiver`. ADR-030
   stays the only outbound **HTTP**; the remote sources are the second kind of outbound connection. The protocols have
   neither authentication nor encryption: the operator guide (task 284) recommends a VPN or an SSH tunnel for a host
   outside the local network and a firewall rule on the server. Private and loopback addresses are allowed (the use
   case); the administrator who writes an address is trusted, and the errors and logs carry codes only, never bytes
   received from a server, so a wrong address does not reflect content into the interface.
8. **Bandwidth** (shown by the interface as an estimate before a source is used, task 283): rtl_tcp sends the whole
   band as 8-bit IQ, 2 bytes per sample: 1.024 Msps ≈ 16.4 Mbit/s, 2.048 Msps ≈ 32.8 Mbit/s, 2.4 Msps ≈ 38.4 Mbit/s,
   3.2 Msps ≈ 51.2 Mbit/s. SpyServer sends the decimated band: rate after decimation × 2 (`uint8`), 4 (`int16`) or
   8 (`float`) bytes; for example an RTL-SDR at 2.4 Msps decimated by 2 in `uint8` ≈ 19.2 Mbit/s, an Airspy Mini at
   6 Msps decimated by 4 in `int16` ≈ 48 Mbit/s. Protocol headers add under 1 %. A Raspberry Pi 3 (100 Mbit/s
   Ethernet on the USB bus) or a Wi-Fi link may not carry rtl_tcp at 2.4 Msps reliably; measured by task 284.
   *Note of task 295 (2026-11-22, ADR-035):* the formula is unchanged; the interface takes the rate from the sample
   rate chosen in the receiver settings (a SpyServer's capabilities list the rates after decimation, so the decimation
   is 1) and the format from the connection, instead of separate estimate inputs.
9. **Protocol survey** (2026-11-21, from the public sources named; each implementing task confirms the details
   against them and declares compatibility only after its test):

   | Protocol | Server side (source) | Status |
   |---|---|---|
   | rtl_tcp — osmocom rtl-sdr, RTL-SDR Blog fork; compatible servers rtl_tcp_andro, rsp_tcp, rtlmux, SDRangel Remote TCP sink in rtl_tcp mode | `src/rtl_tcp.c` of the osmocom and RTL-SDR Blog repositories: raw 8-bit IQ of the whole band, 12-byte greeting (`RTL0`, tuner type, gain count, big-endian), 5-byte commands (code + big-endian `u32`), one client, default port 1234 | Implement (task 281); each variant declared only when tested |
   | SpyServer 2.0.1700 (Airspy, closed source) | Airspy One, Airspy HF+, RTL-SDR; server-side decimation, `uint8`/`int16`/`float` IQ, several clients with one controlling, default port 5555; protocol read from public clients (SDR++ `spyserver_source`, SDRangel, gr-osmosdr) | Implement (task 282) |
   | SoapyRemote | `SoapySDRServer`: any SoapySDR device, TCP control, UDP or TCP stream, default port 55132 | Through the SoapySDR driver (task 161) and its `remote` module (task 285), no protocol code of the station |
   | SDR++ Server | SDR++ `server` module (GPL-3.0), protocol defined only by its source, optional zstd compression, default port 5259 | Optional, on hold until the owner orders it (task 286) |
   | KiwiSDR, OpenWebRX, WebSDR | HF or narrow audio streams | Not suitable: no wideband IQ for satellite reception |
   | SDRangel Remote Sink/Input (UDP with FEC), ka9q-radio (multicast RTP) | Specialised | Not now; recorded as alternatives |

10. **Tests the implementation tasks run** (no network beyond loopback, no dongle, unless marked real): the
    transport against the scriptable test server (greeting, stream, stall, close, refuse, restart on the same port,
    IPv4 and IPv6 loopback, slow resolution bounded) — 279; configuration validation by path, listing without a
    connection, the network failures at Connect, start-up and source connector becoming `Reconnecting`, the 3600 s
    cap, the slot kept, identity compatible (warning) and incompatible (refused, retried), live changes and
    `device.remote_source_in_use` — 280; the contract suite of each driver against a scripted server, each failure mapped to
    its code, busy server retried, read-only mode, hand-over of control, sequence gaps counted — 281, 282; API and
    E2E of the editor and the states — 283; several sources and pipelines with servers stopped and restarted, no
    effect on the others, the Pi 4 measurement and the marked real test on the two Pi boards — 284.

## Consequences

- A remote receiver is an ordinary device: the SDR Manager, the instances, ADR-029's live gain and the reception
  history need no special path; only listing, connection failures and identity differ, all in `swr-device`.
- The contract grows by one compatible addition (1.2); USB drivers are untouched.
- A source reconnects for as long as it is configured and connected, so an unreachable host costs one attempt per
  interval (at most one per 2 s to one per hour) and one slot.
- Unauthenticated, unencrypted links are the operator's choice, documented, not hidden.

## Alternatives considered

- **Enumerating remote sources by Discovery with a connection per scan**: shows reachability live but opens
  connections the operator did not ask for and disturbs a server busy with another client. Rejected.
- **Endpoints as a global setting the driver reads itself**: the HAL depends only on `swr-core` and reads no
  configuration. Rejected for the endpoint handed at each connection.
- **One generic "network" driver with the protocol as an option**: mixes two unrelated protocols and their
  capabilities in one module. Rejected.
- **Final `Failed` for an incompatible receiver**: simpler, but a host that briefly serves another dongle would stop
  the reception until the operator returns. Rejected for retry with the reason.
- **Refusing a SpyServer controlled by another client**: owner chose read-only instead.
- **Separate limit for remote sources**: owner chose one limit for all devices.
- **SDR++ Server first or a native SoapyRemote client**: larger protocols, GPL source or a new dependency for less
  common servers. Deferred (tasks 285, 286).
