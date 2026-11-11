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

The default address is local only. A non-local address is accepted by the loader; refusing to expose the
server without authentication is enforced where the server starts
([network-security.md](../security/network-security.md)).

## Precedence

Command line, then environment variable, then file, then default. The log at startup shows each
effective setting with its origin (`default`, `file`, `environment`, `command line`). A variable with
the `SATWEBRECEIVER_` prefix that is not listed here is ignored with a warning.

## Errors

An unreadable or malformed file, a newer schema version or an invalid value stops the startup with exit
code 3 and a message naming the file and the position, or the key, where the value came from and the
accepted values. The file is not changed. Exit codes: [app.md](../modules/app.md#exit-codes).
