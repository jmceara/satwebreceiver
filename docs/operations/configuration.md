# Configuration

Reference for `satwebreceiver.json` as read by this version. Module: [swr-config](../modules/swr-config.md).
Requirements: [configuration.md](../requirements/configuration.md).

This version only **reads** the file, and only the `general` and `network` sections. Other sections
may be present and are ignored. The application never creates or modifies the file; without it, the
defaults apply and the fact is logged. Never put passwords, tokens or other secrets in this file.

## Location

In order: `--config <path>`, the variable `SATWEBRECEIVER_CONFIG`, or `satwebreceiver.json` inside the
data directory. The data directory used to place the file is `--data-dir`, the variable
`SATWEBRECEIVER_DATA_DIR`, or `data` under the working directory. Maximum file size: 1 MiB. The file
must be UTF-8 JSON (a byte order mark is accepted).

## Format

```json
{
  "schemaVersion": 1,
  "general": { "dataDir": "data", "logLevel": "information" },
  "network": { "listenAddress": "127.0.0.1", "port": 8787 }
}
```

Keys are `camelCase`, one object per section. `schemaVersion` is optional (assumed 1); a file with a
higher version than the application supports is refused. Unknown keys inside `general` and `network`
produce a warning in the log and are ignored.

## Settings

| Key | Default | Environment variable | Accepted values |
|---|---|---|---|
| `general.dataDir` | `data` | `SATWEBRECEIVER_DATA_DIR` (and `--data-dir`) | Non-empty path of at most 4096 bytes. A relative value in the file is relative to the file's directory; elsewhere to the working directory |
| `general.logLevel` | `information` | `SATWEBRECEIVER_GENERAL_LOG_LEVEL` | `error`, `warning`, `information`, `debug`, `trace` (any case) |
| `network.listenAddress` | `127.0.0.1` | `SATWEBRECEIVER_NETWORK_LISTEN_ADDRESS` | IPv4 or IPv6 address (not a host name) |
| `network.port` | `8787` | `SATWEBRECEIVER_NETWORK_PORT` | Integer 1 to 65535 (a JSON number in the file) |
| `network.allowUnauthenticatedRemote` | `false` | `SATWEBRECEIVER_NETWORK_ALLOW_UNAUTHENTICATED_REMOTE` | `true` or `false` (a JSON boolean in the file). Allows a listen address that is not a loopback address while authentication does not exist |
| `network.allowedClientNetworks` | loopback, private and link-local ranges (`127.0.0.0/8`, `::1/128`, `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `169.254.0.0/16`, `fc00::/7`, `fe80::/10`) | `SATWEBRECEIVER_NETWORK_ALLOWED_CLIENT_NETWORKS` | List of networks in CIDR notation (`192.168.1.0/24`; a bare address is one host): a JSON array of texts in the file, comma-separated in the variable. At most 64 entries; an empty list serves nobody. Used only while `allowUnauthenticatedRemote` is on |
| `network.allowedHosts` | none | `SATWEBRECEIVER_NETWORK_ALLOWED_HOSTS` | List of host names (letters, digits, hyphens and dots) accepted in the `Host` header besides `localhost` and the loopback addresses; same list format. Needed to reach the server by a name, for example `receiver.local` |

The default address is local only. The loader accepts any address; the server refuses one that is not a
loopback address unless `network.allowUnauthenticatedRemote` is `true`: the process then ends at startup
with exit code 3, a message on standard error and an entry in the `Security` log
([network-security.md](../security/network-security.md#listening-and-remote-access)).

**Remote access on a trusted network (until authentication exists).** Set `listenAddress` to the address
of the network interface (or `0.0.0.0`) and `allowUnauthenticatedRemote` to `true`. The system then runs
in the `Warning` state (`network.unauthenticated_remote`), the log says so, only clients inside
`allowedClientNetworks` are served (the others have the connection closed), and the server accepts
requests addressed by IP. To reach it by a name add the name to `allowedHosts`. Never forward the port to
the internet; the zero-risk alternative is an SSH tunnel
(`ssh -L 8787:127.0.0.1:8787 <host>`). Example:

```json
{ "network": { "listenAddress": "0.0.0.0", "allowUnauthenticatedRemote": true,
  "allowedClientNetworks": ["192.168.1.0/24"], "allowedHosts": ["receiver.local"] } }
```

## Precedence

Command line, then environment variable, then file, then default. The log at startup shows each
effective setting with its origin (`default`, `file`, `environment`, `command line`). A variable with
the `SATWEBRECEIVER_` prefix that is not listed here is ignored with a warning.

## Errors

An unreadable or malformed file, a newer schema version or an invalid value stops the startup with exit
code 3 and a message naming the file and the position, or the key, where the value came from and the
accepted values. The file is not changed. Exit codes: [app.md](../modules/app.md#exit-codes).
