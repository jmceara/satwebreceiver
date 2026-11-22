# Remote receivers

How to serve a receiver from another computer (for example a Raspberry Pi next to the antenna) to the
station with `rtl_tcp` or `SpyServer`, and what the station does with several of them. Adding a source in the
interface and reading its states: [user guide](../user-guide/remote-sources.md). Options of
`sdr.remoteSources`: [configuration.md](configuration.md#remote-sdr-sources). Decision:
[ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md).

## Contents

- [Choosing the protocol](#choosing-the-protocol)
- [rtl_tcp on a Raspberry Pi](#rtl_tcp-on-a-raspberry-pi)
- [SpyServer on a Raspberry Pi](#spyserver-on-a-raspberry-pi)
- [Firewall](#firewall)
- [Hosts outside the local network](#hosts-outside-the-local-network)
- [Bandwidth](#bandwidth)
- [When a host is off](#when-a-host-is-off)
- [Several sources at once](#several-sources-at-once)
- [Limits](#limits)
- [Tests and figures](#tests-and-figures)

## Choosing the protocol

| | `rtl_tcp` | `SpyServer` |
|---|---|---|
| Receivers | RTL-SDR dongles | RTL-SDR, Airspy One/Mini, Airspy HF+ |
| What travels | The whole band, 8-bit | Only the band the station asks for (decimated on the server), 8 or 16-bit |
| Clients | One | Several; one controls the receiver, the others follow it (read only) |
| Network | Heavy (see [Bandwidth](#bandwidth)) | Light at low rates |

Neither protocol has a password or encryption: see [Firewall](#firewall).

## rtl_tcp on a Raspberry Pi

On Raspberry Pi OS (64-bit) or Debian/Ubuntu:

```sh
sudo apt install rtl-sdr
# Keep the DVB-T driver from taking the dongle.
echo 'blacklist dvb_usb_rtl28xxu' | sudo tee /etc/modprobe.d/blacklist-rtl.conf
sudo reboot
rtl_test -t        # the dongle is found
```

As a service that starts with the board and restarts after a failure, `/etc/systemd/system/rtl_tcp.service`:

```ini
[Unit]
Description=rtl_tcp server
After=network-online.target
Wants=network-online.target

[Service]
# -a: address to listen on (0.0.0.0: every interface; 127.0.0.1 for an SSH tunnel only).
ExecStart=/usr/bin/rtl_tcp -a 0.0.0.0 -p 1234
Restart=always
RestartSec=5
DynamicUser=yes
SupplementaryGroups=plugdev

[Install]
WantedBy=multi-user.target
```

```sh
sudo systemctl daemon-reload
sudo systemctl enable --now rtl_tcp
systemctl status rtl_tcp
```

The station sets the frequency, the rate and the gain itself; nothing else is needed on the server. Variants
and what the station reads of them: [rtl-tcp.md](../hardware/rtl-tcp.md#server-variants).

## SpyServer on a Raspberry Pi

Download the Linux ARM64 build of SpyServer from the Airspy website and unpack it, for example into
`/opt/spyserver`. In `spyserver.config`:

```ini
bind_host = 0.0.0.0
bind_port = 5555
# Do not publish the server in the public directory.
list_in_directory = 0
# 1: the first client controls the receiver. A second client is read only.
allow_control = 1
maximum_clients = 2
device_type = Auto
```

As a service, `/etc/systemd/system/spyserver.service`:

```ini
[Unit]
Description=Airspy SpyServer
After=network-online.target
Wants=network-online.target

[Service]
WorkingDirectory=/opt/spyserver
ExecStart=/opt/spyserver/spyserver spyserver.config
Restart=always
RestartSec=5
DynamicUser=yes
SupplementaryGroups=plugdev

[Install]
WantedBy=multi-user.target
```

Enable it as for `rtl_tcp`. When SDR# or SDR++ connects first and controls the receiver, the station's
source is *read only*: see [When a host is off](#when-a-host-is-off) and
[Several sources at once](#several-sources-at-once).

## Firewall

Allow the port only from the station. With `ufw` on the server (station at `192.168.1.10`):

```sh
sudo ufw allow from 192.168.1.10 to any port 1234 proto tcp   # rtl_tcp
sudo ufw allow from 192.168.1.10 to any port 5555 proto tcp   # SpyServer
sudo ufw enable
```

Never forward these ports from the internet router.

## Hosts outside the local network

Reach the server through a VPN (WireGuard, Tailscale or the router's own VPN) and write its VPN address in
the source, or through an SSH tunnel opened on the station's computer, with the server listening on
`127.0.0.1` only:

```sh
ssh -N -L 1234:127.0.0.1:1234 pi@remote-host      # then the source is 127.0.0.1, port 1234
```

Keep the tunnel up with a service (`autossh` or a systemd unit with `Restart=always`). The link must carry the
whole stream: check [Bandwidth](#bandwidth) against the upload speed of the remote site; a link slower than the
stream loses samples (counted, never hidden).

## Bandwidth

What one source needs on the network, without headers (formula per protocol:
[rtl-tcp.md](../hardware/rtl-tcp.md#bandwidth), [spyserver.md](../hardware/spyserver.md#bandwidth)). The
interface shows the same estimate when a source is edited.

| Source | Rate | Network |
|---|---|---|
| `rtl_tcp` | 1.024 MS/s | 16.4 Mbit/s |
| `rtl_tcp` | 2.4 MS/s | 38.4 Mbit/s |
| `SpyServer`, RTL-SDR, `cu8` | 600 kS/s | 9.6 Mbit/s |
| `SpyServer`, RTL-SDR, `cs16` | 1.2 MS/s | 38.4 Mbit/s |
| `SpyServer`, Airspy Mini, `cs16` | 1.5 MS/s | 48 Mbit/s |

Several sources add up on the station's link. Wi-Fi often falls short of 38 Mbit/s sustained: prefer cable for
`rtl_tcp`.

## When a host is off

- The source becomes *Reconnecting*. The station tries again by itself after the initial interval, then waits twice
  as long after each failure up to the maximum (defaults 2 s and 60 s, per source in
  [configuration.md](configuration.md#remote-sdr-sources)); nobody needs to press anything.
- The source keeps its place in the connection limit and its reception. The reception waits without samples; when
  the host answers, the station re-applies the settings and the reception continues by itself (the gap is recorded
  as a discontinuity).
- A host that is off when the station starts is the same: the source waits as *Reconnecting*.
- The other sources and receptions are not affected (see [Tests and figures](#tests-and-figures)).
- A host that answers with another protocol on the port is not retried: fix the source and press **Connect**.

## Several sources at once

Each source is its own device with its own threads and buffers, and feeds one reception. A station can run, for
example, a reception on the SpyServer of host A, another for another satellite on the `rtl_tcp` of host B and a
third on a USB receiver plugged into the station.

A reception on a SpyServer that **another client controls** cannot tune it. The station starts it only while the
server is on the satellite's frequency and at the rate stored for the source; otherwise the reception waits
with *pipeline.source_read_only* and the reason (both values), and starts by itself when the controller tunes
there. If the controller retunes or changes the rate while the reception runs, the reception stops with the same
code and waits again; a gain change only is accepted.

## Limits

- `sdr.maxConnectedDevices` counts the connected remote sources and USB receivers together. A reconnecting source
  keeps its slot; a configured source nobody connected takes none.
- At most 16 remote sources are configured; one reception per source.
- `rtl_tcp` serves one client: a second client (another station, SDR++) is refused by the server, and the station
  retries.
- No password, no encryption in either protocol.
- The station's CPU and memory per remote source have not been measured on a Raspberry Pi yet
  ([Tests and figures](#tests-and-figures)): size a Pi 3 station for one remote source until they are.

## Tests and figures

| What | Where | Result |
|---|---|---|
| Three receptions at once on a USB receiver (simulated), an `rtl_tcp` server and a `SpyServer`, each on its own port of loopback; each server switched off for longer than the maximum back-off and on again, in turn and both at once | `crates/app/tests/remote_sources.rs` | Passed on Windows x86_64 (2026-11-22, two runs in a row): the reception of the host that went off resumed by itself, the others kept running with no sample lost |
| A reception on a read-only SpyServer next to an `rtl_tcp` reception: refused while the controller is elsewhere, resumes when it comes back, stops when it retunes | Same file | Passed on Windows x86_64 (2026-11-22) |
| CPU, memory, network throughput and ring drops per remote source on the Raspberry Pi 4 profile (2.4 MS/s `rtl_tcp`, a decimated SpyServer rate) | — | Pending: not run in task 284 (unattended session, no server on the test boards) |
| Two real hosts (`rtl_tcp` on one Pi board, SpyServer on the other), two receptions at once, one board power-cycled during a pass | [rtl-tcp.md](../hardware/rtl-tcp.md#real-hardware-tests), [spyserver.md](../hardware/spyserver.md#real-hardware-tests) | Pending: not run in task 284 |

Compatibility is declared only for what the table shows as passed.
