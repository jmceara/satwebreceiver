# Hardening

Initial version: process privileges, file permissions, USB device access and resource limits.
Deepened in milestones M8 (tasks 122, 124) and M10 (packaging, tasks 139–140). Controls:
[baseline](baseline.md#operation).

## Unprivileged execution

- **Linux:** the process refuses to start with effective user id 0 and exits with an error that
  explains how to run it (implemented by task 140; `create-admin` refuses too, `--check` reports it). Packages create a system user `satwebreceiver` with no login
  shell and no home outside the data directory.
- **Windows:** runs as a normal user or, installed, as the service account
  `NT SERVICE\SatWebReceiver`, never as `LocalSystem`. An elevated process is neither refused nor
  reported (not implemented).
- The application never starts external processes with operator or received data (FILE-2) and
  needs no capability beyond opening the USB device and its listen port (> 1024 by default).

## File permissions

| Item | Linux | Windows |
|---|---|---|
| Data directory | `0750`, owned by the service user | ACL: service account and Administrators |
| `satwebreceiver.json` and its backups | `0600` | Same ACL |
| Credential store, `setup-token`, TLS private key | `0600` | Same ACL |
| Products, recordings, logs | `0640` files in `0750` directories | Same ACL |

- Files are created with these modes (umask `077` for the credential store and keys); writes are
  atomic (temporary file + rename in the same directory). The generated TLS keys
  (`<dataDir>/tls/authority-key.pem`, `server-key.pem`, task 124) are created `0600` on Linux; on
  Windows they take the access list of the data directory; [Windows access list](#windows-access-list)
  gives the command that restricts it.
- At start-up the service checks the credential store, the setup token and the TLS key; on Linux, a
  file readable by group or others stops the start-up with a message naming the file and the fix.
  The configuration file with wider permissions only produces a `Warning`, since it holds no
  secret.
- The TLS key the operator provides (`network.privateKeyFile`) is only read. A key file that group
  or others can read produces a `Warning` in the `Network` log at start-up (task 124); keys of
  public certificate authorities are often group-readable by design, which is why task 122 keeps
  it a warning and not a refusal.
- Task 122 adds a start-up audit of the data directory (`app/file_audit.rs`): one `Warning` in the
  `Security` log per path wider than its policy (configuration, `secrets/`, `tls/`, `backups/`,
  staging and upload directories, `setup-token` and the database files owner-only; the data
  directory, products and logs without access for others), naming the path and the `chmod` that
  fixes it. Nothing is changed and the start goes on. Details and the list:
  [file-protection](file-protection.md#start-up-permission-audit).
- Paths from the configuration and from stored references go through one confinement helper
  (`swr_core::confine`): canonicalized, inside the configured directories, no symbolic link
  followed (FILE-1; [file-protection](file-protection.md)).

### Directories created by the station

Every directory the station creates under the data directory (the data directory itself, `products/`,
the animation, derived, cache and bulletin trees, recordings, logs) is created by one helper
(`swr_core::permissions::create_data_dirs`) with mode `0750` on Linux whatever the umask (the umask can
only remove more); `secrets/` and `recovery/` stay `0700`. **A directory that already exists is not
changed**: an installation created by an earlier build can show `0775` directories, which the start-up
audit reports as warnings naming the path. Fix them once, as the service user:

```
chmod -R o-rwx,g-w <dataDir>          # keeps the group read access, removes the rest
```

or `find <dataDir> -type d -exec chmod 750 {} +` for the directories only.

### Thread priority

The acquisition threads ask for a raised priority (nice −10). Linux grants that only to a process with
`CAP_SYS_NICE` or an `RLIMIT_NICE` above the default, so an unprivileged service logs one `Warning`
per role at start-up (`acquisition threads run without their requested priority: ...`) and runs at the
default priority. This is expected and **reception works without it**; the raised priority only helps
on a board that is also busy with something else. Options, in the order of least privilege:

| Option | How | Trade-off |
|---|---|---|
| `LimitNICE=-10` | in the `[Service]` section of the unit | Only lets the service lower its nice value to −10 (it can raise nothing else); nothing else changes. Preferred |
| `AmbientCapabilities=CAP_SYS_NICE` (and `CapabilityBoundingSet=CAP_SYS_NICE`) | in the unit | Also allows changing the scheduling policy and priority of other processes of the same user; broader than `LimitNICE` |
| `setcap cap_sys_nice+ep <binary>` | outside systemd | Same breadth as the capability, and is lost whenever the binary is replaced |

The station never asks for real-time classes and never runs as root to obtain the priority
([baseline](baseline.md), OPS-1). Windows needs nothing.

### Windows access list

The audit cannot read the access list of Windows, so it reports nothing there. The data directory
should be readable only by the service account and Administrators. For a directory the service
account `SatWebReceiver` owns (run from an elevated prompt):

```
icacls "C:\ProgramData\SatWebReceiver" /inheritance:r /grant:r "SatWebReceiver:(OI)(CI)F" "Administrators:(OI)(CI)F" "SYSTEM:(OI)(CI)F"
```

Files created inside inherit the access list, so the configuration, the generated TLS keys, the
database and the backups are then closed to other users. The Windows installer applies this list to
`C:\ProgramData\SatWebReceiver`, with the account of its service (`NT SERVICE\SatWebReceiver`).

## Network exposure (task 124)

What the station listens on, how it speaks HTTPS and which proxies it believes are decided by
`network.*` and described in [network-security](network-security.md): the listen address is
`0.0.0.0` by default ([ADR-031](../architecture/decisions/ADR-031-open-network-access-by-default.md))
and is always honored; HTTPS that is configured and cannot be served stops the start; forwarding
headers are read only from `network.trustedProxies`; HSTS and the secure session cookie follow the
transport the browser used. Operator guide:
[remote-access](../user-guide/remote-access.md). Recommendation for a station that is reached from
outside the local network: a VPN, or a reverse proxy with a certificate from a public authority.

## USB device access

Access is granted to the service user by a device rule, never by running as root.

- **Linux:** a udev rule file installed by the package gives group `plugdev`, which the service
  account joins, read/write access to the supported devices, by USB vendor and product identifier. The
  group is the one the driver projects and the other SDR programs of Debian use: a group of the station
  would take a shared receiver away from them. The bundled librtlsdr releases a receiver held by the
  kernel DVB driver, so nothing is blacklisted. Identifiers verified on hardware in task 045.

  | Device | Identifiers | Source (udev rules of the driver project, read 2026-11-10) |
  |---|---|---|
  | Airspy, Airspy Mini | `1d50:60a1` | `airspy/airspyone_host`, `airspy-tools/52-airspy.rules` |
  | RTL-SDR | `0bda:2838`, `0bda:2832` | `osmocom/rtl-sdr`, `rtl-sdr.rules` |
- **Windows:** the device uses the WinUSB driver (installed with Zadig for RTL-SDR and Airspy). No elevated rights are needed after installation.
- The Device Manager holds an exclusive claim on each opened device (no concurrent access from two
  sessions of the application).

## Service sandbox (Linux, M10)

The unit of the Debian package (`packaging/debian/satwebreceiver.service`) runs the station as
`satwebreceiver` without any capability. It writes only to `/var/lib/satwebreceiver`
(`StateDirectory=`, `ProtectSystem=strict`, `ProtectHome=yes`, `PrivateTmp=yes`), reaches only the USB
devices (`DevicePolicy=closed`, `DeviceAllow=char-usb_device rw`) and the address families
`AF_INET AF_INET6 AF_UNIX AF_NETLINK`, and cannot gain privileges (`NoNewPrivileges=yes`). The other
options are in the file. Another products directory needs `ReadWritePaths=`
([installation](../operations/installation.md#data-on-another-disk)).

## Resource limits

- Queues, buffers and per-client structures are bounded ([data-flow](../architecture/data-flow.md));
  connections and subscriptions per client are limited
  ([api-conventions](../architecture/api-conventions.md#limits-and-closing)).
- Logs rotate by size with a fixed number of files.
- Disk guard: below a configured free-space threshold, recordings and new products stop with a
  `Warning` state before the disk is full; nothing received is deleted to make room (OPS-6).
- Uploads are streamed to a temporary file in the data directory with a size limit, never held
  whole in memory.
- Platform profiles bound worker counts and memory use on small hardware
  ([../requirements/platforms.md](../requirements/platforms.md)).
