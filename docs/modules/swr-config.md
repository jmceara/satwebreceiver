# swr-config

Configuration Manager (`crates/swr-config`), layer 1 ([modules.md](../architecture/modules.md)).
Operator reference: [configuration.md](../operations/configuration.md).

## Purpose and state

Owns `satwebreceiver.json`: the only crate that reads (and, later, writes) it; no other crate opens or
parses the file. State `Available` for what is delivered: the complete versioned schema (task 027:
`schemaVersion` and the 13 sections, a default for every option), **read-only** loading with
overrides and origins (task 017; network keys of task 024), the migration chain, the field
descriptors and the manager of the current document (snapshots, revision, change event, pending
restart). Not delivered yet: validation rules (028), writing, atomic persistence and recovery (029),
backup and restore (030), changes from the interface (034).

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
- Default port 8790 (`DEFAULT_PORT`; 8787 until task 027, moved because it is often in use by other
  local services); default address `127.0.0.1`.
- List settings (`allowedClientNetworks`, `allowedHosts`) are JSON arrays of texts in the file and comma-separated texts in the environment; an empty list is valid, an empty entry is not, and a list has at most 64 entries. Host names are stored lowercase. `allowedClientNetworks` defaults to loopback, private and link-local ranges; when set it replaces the default (an empty list serves nobody).
- `Settings` is the whole document: one strongly typed structure per section (`General`, `Network`,
  `Interface`, `Security`, `Sdr`, `Satellites`, `Antenna`, `Pipelines`, `Processing`, `Storage`,
  `Images`, `Monitoring`, `Plugins`), each with `Default`. A section whose consumer does not exist is
  an empty struct (`src/schema/reserved.rs`); the task that implements the consumer adds its options.
  `Section` names the sections (`key()`, `from_key()`, `ALL` in schema order) and
  `Settings::changed_sections(&other)` lists those that differ.
- Serialization with Serde: `Settings::to_json()` (formatted, `schemaVersion` first) and
  `Settings::to_value()`. The loader is the only parser, so a written document reads back equal
  (round trip and generated property tests).
- This loader accepts no secret. Values are logged in full because none is sensitive; tasks that add
  sections with secrets must use `swr_core::Sensitive` and keep them out of this file.

## Schema and migration

`SCHEMA_VERSION` (1) is the current version; `migration::OLDEST_VERSION` (1) is assumed for a file
without `schemaVersion`. A file of a newer version returns `ConfigError::UnsupportedVersion` before any
other reading (task 029 decides what to do with it; the file is never touched). An older file goes
through `migration::migrate`: pure steps (`Step { from, apply }`, raw JSON object in and out) applied
in version order, each result stamped with its new version, before the typed reading. `STEPS` is empty
while the schema has one version; the chain itself is tested with synthetic steps, and a test checks
that `STEPS` has exactly one step per older version. Change rule and version history:
[configuration.md](../operations/configuration.md#schema-versions-and-migration).

## Manager

`ConfigManager::new(settings, EventBus<ConfigurationChanged>)`, created by the composition root after
loading:

- `snapshot()` returns the current `Arc<Snapshot>` (`revision()`, `settings()`). The lock is held only
  to clone the pointer; readers work without a lock and a snapshot never changes. Acquisition and DSP
  threads read their values once, when a stream or pipeline starts.
- `startup()` is the document read at startup: the effective value of every `restart_required`
  option. `restart_pending()` lists the keys whose stored value differs from it.
- `apply(expected, settings)` replaces the document when `expected` is the current `Revision`
  (otherwise `config.stale_revision`). An identical document returns `Applied::Unchanged` and
  publishes nothing; a different one gets the next revision and publishes one
  `swr_core::ConfigurationChanged` (revision text, changed section keys, restart pending). It works
  in memory only: validation (028) and writing (029) are added in front of it.
- `Revision`: `<start>-<sequence>` (start value in 16 hexadecimal digits, chosen per process run, so a
  token from before a restart never matches; sequence 1 at startup). `Display` and `FromStr`.
- The log names the revision and the changed sections, never the whole document.

## Field descriptors

`fields()` (and `field(key)`) return a `FieldDescriptor` per option, in schema order: `key`, `kind`
(`boolean`, `integer`, `path`, `enumeration` with its values, `ipAddress`, `networkList`,
`hostNameList`), `default` (taken from `Settings::default()`), `minimum`, `maximum`, `maxLength`,
`maxItems`, `unit`, `restartRequired`, `affectsReception`, `environment` and `descriptionKey`
(`config.<section>.<option>`, translated by the interface in task 034). Serializable as JSON
(`camelCase`). Maintained beside the typed structures in `src/descriptor.rs`; a test fails when an
option has no descriptor or a descriptor names no option. Every option of version 1 is
`restartRequired` and none affects reception.

## Errors

| Code | Class | Meaning |
|---|---|---|
| `config.read_failed` | `internal` | The file exists but cannot be read |
| `config.file_too_large` | `invalid_input` | The file is larger than 1 MiB |
| `config.malformed` | `invalid_input` | Not valid JSON, wrong shape or wrong `schemaVersion` type; message has line and column when known |
| `config.unsupported_version` | `unsupported` | `schemaVersion` is newer than supported |
| `config.invalid_value` | `invalid_input` | A value is not acceptable; names the key and accepted values |
| `config.stale_revision` | `conflict` | `apply` was given a revision that is no longer current |
| `config.serialization_failed` | `internal` | The document cannot be written as JSON (for example a data directory that is not valid Unicode) |

## Tests

`cargo test -p swr-config`: defaults, sections, precedence, every environment variable, invalid values,
malformed inputs, newer schema, unknown keys and variables, byte order mark, locations, file never
modified, size limit, and 5000 pseudo-random inputs that must not panic (`tests/loader.rs`); complete
default document from an absent file and from `{}`, round trip of the default and a populated document,
the historical samples in `tests/data/config/`, newer version refused with the file untouched, reserved
sections, and 2000 generated documents (fixed printed seed) that must read back equal
(`tests/document.rs`); migration chain order, missing and failing steps; change event, identical
document, stale revision, pending restart, revision tokens and concurrent writers; descriptor coverage
(unit tests).
