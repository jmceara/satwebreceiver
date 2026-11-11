# swr-config

Configuration Manager (`crates/swr-config`), layer 1 ([modules.md](../architecture/modules.md)).
Operator reference: [configuration.md](../operations/configuration.md).

## Purpose and state

Owns `satwebreceiver.json`: the only crate that reads (and, later, writes) it. State `Available` for
what is delivered: **read-only** loading of the `general` and `network` sections (the network keys added by task 024: `allowUnauthenticatedRemote`, `allowedClientNetworks`, `allowedHosts`). Not delivered yet: the
complete schema and migration (task 027), validation rules (028), writing, atomic persistence and
recovery (029), backup and restore (030), changes from the interface (034).

## Layer and allowed dependencies

Layer 1. May depend on `swr-core` (it uses its `Cidr` type for network ranges). Enforced by the manifest and
`crates/app/tests/dependency_direction.rs`.

## Exclusive resource

The `satwebreceiver.json` file.

## Contract

- `locate(cli, env)` gives the file path and the bootstrap data directory.
- `read_file(path)` reads without modifying: `Ok(None)` when missing, refuses more than 1 MiB or invalid
  UTF-8.
- `load(&LoadInput)` is a pure function of (file content, environment snapshot, command line) that
  returns `Loaded`: the effective `Settings`, the `Origin` of each value (`default`, `file`,
  `environment`, `command line`) and `Note`s for the log. It never touches the file system or the
  process environment, which makes it testable and fuzzable.
- Key naming decision (stable contract): `camelCase` keys, one object per section, top-level
  `schemaVersion`; environment variables `SATWEBRECEIVER_<SECTION>_<KEY>` in upper snake case, plus
  `SATWEBRECEIVER_DATA_DIR` and `SATWEBRECEIVER_CONFIG`.
- Default port 8787 (no earlier document fixed it); default address `127.0.0.1`.
- List settings (`allowedClientNetworks`, `allowedHosts`) are JSON arrays of texts in the file and comma-separated texts in the environment; an empty list is valid, an empty entry is not, and a list has at most 64 entries. Host names are stored lowercase. `allowedClientNetworks` defaults to loopback, private and link-local ranges; when set it replaces the default (an empty list serves nobody).
- The `Settings` types are plain data and are extended, not replaced, by task 027.
- This loader accepts no secret. Values are logged in full because none is sensitive; tasks that add
  sections with secrets must use `swr_core::Sensitive` and keep them out of this file.

## Errors

| Code | Class | Meaning |
|---|---|---|
| `config.read_failed` | `internal` | The file exists but cannot be read |
| `config.file_too_large` | `invalid_input` | The file is larger than 1 MiB |
| `config.malformed` | `invalid_input` | Not valid JSON, wrong shape or wrong `schemaVersion` type; message has line and column when known |
| `config.unsupported_version` | `unsupported` | `schemaVersion` is newer than supported |
| `config.invalid_value` | `invalid_input` | A value is not acceptable; names the key and accepted values |

## Tests

`cargo test -p swr-config`: defaults, sections, precedence, every environment variable, invalid values,
malformed inputs, newer schema, unknown keys and variables, byte order mark, locations, file never
modified, size limit, and 5000 pseudo-random inputs that must not panic.
