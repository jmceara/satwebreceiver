# swr-config

Configuration Manager (`crates/swr-config`), layer 1 ([modules.md](../architecture/modules.md)).
Operator reference: [configuration.md](../operations/configuration.md).

## Purpose and state

Owns `satwebreceiver.json`: the only crate that reads (and, later, writes) it; no other crate opens or
parses the file. State `Available` for what is delivered: the complete versioned schema (task 027:
`schemaVersion` and the 13 sections, a default for every option), **read-only** loading with
overrides and origins (task 017; network keys of task 024), the migration chain, the field
descriptors, the validation gate (task 028) and the manager of the current document (snapshots,
revision, change event, pending restart). Not delivered yet: writing, atomic persistence and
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
- Default port 8790 (`DEFAULT_PORT`; 8787 until task 027, moved because it is often in use by other
  local services); default address `127.0.0.1`.
- List settings (`allowedClientNetworks`, `allowedHosts`) are JSON arrays of texts in the file and comma-separated texts in the environment; an empty list is valid, an empty entry is not, and a list has at most 64 entries. Host names are stored lowercase. `allowedClientNetworks` defaults to loopback, private and link-local ranges; when set it replaces the default (an empty list serves nobody).
- `Settings` is the whole document: one strongly typed structure per section (`General`, `Network`,
  `Interface`, `Security`, `Sdr`, `Satellites`, `Antenna`, `Pipelines`, `Processing`, `Storage`,
  `Images`, `Monitoring`, `Plugins`), each with `Default`. A section whose consumer does not exist is
  an empty struct (`src/schema/reserved.rs`); the task that implements the consumer adds its options.
  `Processing` has `profile_overrides` (`swr_core::ProfileOverrides`, task 153), written as the object
  `processing.profileOverrides` (flags as `true`/`false`).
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
  in memory only, behind the validation gate; writing (029) is added after it.
- `apply` validates the typed document first and `apply_document(expected, &Value)` validates a
  candidate JSON document (the entry of the interface and of restore); a rejected document returns
  `config.validation_failed` and changes nothing: same snapshot, same revision, no event. Warnings of
  an applied document are in `Applied::Changed { warnings, .. }`. `dry_run(&Value)` returns the issues
  and applies nothing. `ConfigManager::with_validator` receives the gate built by the composition
  root.
- `Revision`: `<start>-<sequence>` (start value in 16 hexadecimal digits, chosen per process run, so a
  token from before a restart never matches; sequence 1 at startup). `Display` and `FromStr`.
- The log names the revision and the changed sections, never the whole document.

## Field descriptors

`fields()` (and `field(key)`) return a `FieldDescriptor` per option, in schema order: `key`, `kind`
(`boolean`, `integer`, `path`, `enumeration` with its values, `ipAddress`, `networkList`,
`hostNameList`, `profileOverrides`: an object of profile parameters whose keys, units and limits are
those of `swr_core::Parameter`, reported with the profile by `GET /api/v1/system/platform`), `default` (taken from `Settings::default()`), `minimum`, `maximum`, `maxLength`,
`maxItems`, `unit`, `restartRequired`, `affectsReception`, `environment` and `descriptionKey`
(`config.<section>.<option>`, translated by the interface in task 034). Serializable as JSON
(`camelCase`). Maintained beside the typed structures in `src/descriptor.rs`; a test fails when an
option has no descriptor or a descriptor names no option. Every option of version 1 is
`restartRequired`; only `processing.profileOverrides` affects reception (it sizes the buffers, queues
and threads of the reception path).

## Validation

One gate for every document (`src/validation/`): loading the file, `apply`, `apply_document`, dry run
and, later, restore. It is a **pure function** of the candidate document and the registered
validators (no file or device access, deterministic), and it is **all or nothing**: the document is
validated completely (all errors, up to `MAX_ISSUES` = 100), and only a document without errors
becomes a typed `Settings` (`Validator::validate` returns `Validated { settings, warnings }` or the
`ValidationReport`). A document with only warnings is applied and the warnings are returned.

Order: (1) structure: top-level object, document size (1 MiB), `schemaVersion`, sections are objects,
**unknown keys are errors** (a mistyped key never falls back to a default unnoticed); (2) field rules
driven by the descriptors, so the limit shown by the interface is the limit enforced: type, range,
enumeration, length, list size, IP address, CIDR, host name, the shape of paths (non-empty,
no NUL, no `..`, no `.` component), and the profile overrides (each key a profile parameter, each
value of its kind inside its hard limits and a power of two where required; problems at
`processing.profileOverrides.<key>`); (3) cross-field rules on the typed document; (4) the validators
registered by higher layers.

Cross-field rules: `general.dataDir` is absolute (the built-in relative default `data` is resolved by
the application), is not the file system root and is not the directory of the executable (given by
the composition root in `ValidationContext`, which keeps the validation free of I/O); a listening
address that is not a loopback address needs `network.allowUnauthenticatedRemote` (ADR-016) while
authentication does not exist (task 116 will add the authentication alternative), and then
`network.allowedClientNetworks` is validated as a CIDR list, an empty list giving a warning. The
helpers `rules::thresholds_ordered` (warning reached before critical, either direction),
`rules::unique_identifiers` and `rules::reference_exists` are the building blocks for the rules of
sections that gain such options; no option uses them yet.

`Validator::validate_settings` applies the same rules to a typed document (it validates the JSON the
document writes as), which is what the composition root does with the effective settings after the
overrides, before anything starts, and what `apply` does. `load` runs the structural and field rules
on the file, so a hand-edited file gets every problem reported at once (`config.validation_failed`);
values from the command line and the environment keep the one-at-a-time `config.invalid_value`.

Registered validators: `SectionValidator` (`section()`, `validate(&Value, &mut ValidationReport)`)
is defined here so that `swr-config` depends on no higher layer; `Validator::register` is called in
the composition root (`crates/app/src/modules.rs`, `config_validator`). A validator adds issues whose
path starts with its section key and must not assume the shape of the document.

### Validation issue codes

Stable contract, consumed by the API (`fields[]` of the error) and translated by the interface; the
backend returns the code and the `params`, and never echoes the offending value. Add codes, never
renumber or reuse. Each issue is `{ path, code, params, severity }`; `path` is `section.option`,
`section.option[index]`, or empty for the document.

| Code | Params | Meaning |
|---|---|---|
| `config.malformed_json` | `line`, `column` | The text is not valid JSON |
| `config.document_too_large` | `maxBytes` | The document is larger than 1 MiB |
| `config.invalid_type` | `expected`, `found` | Wrong JSON type |
| `config.unknown_key` | none | The key is not part of the schema |
| `config.unsupported_schema_version` | `found`, `supported` | `schemaVersion` is not the current version |
| `config.out_of_range` | `minimum`, `maximum` | A number is outside its limits |
| `config.not_allowed_value` | `allowed` | Not one of the accepted texts |
| `config.too_long` | `maxLength` | A text is longer than its limit (bytes) |
| `config.too_many_items` | `maxItems` | A list has more entries than its limit |
| `config.invalid_format` | `format` (`ip_address`, `cidr`, `host_name`, `path`) | The text does not have the format |
| `config.path_traversal` | none | A path has a `..` component |
| `config.path_not_normalized` | none | A path has a `.` component |
| `config.path_not_absolute` | none | A path is not absolute |
| `config.path_forbidden` | `reason` (`file_system_root`, `executable_directory`) | A path names a location that cannot be used |
| `config.remote_requires_opt_in` | `address`, `requires` | A non-local listening address without the opt-in |
| `config.no_client_networks` | none (warning) | Remote access is on and no client network is allowed |
| `config.threshold_order` | `warningPath`, `direction` | Warning threshold not reached before the critical one |
| `config.duplicate_entry` | `firstIndex` | An identifier is repeated in a list |
| `config.unknown_reference` | none | A reference names an entry that does not exist |
| `config.not_power_of_two` | none | A number must be a power of two (profile overrides `blockSizeSamples` and `fftMaxSize`) |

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
| `config.validation_failed` | `invalid_input` | The document broke one or more validation rules; the report (issue codes above) is in `ConfigError::Validation`, and in the API error as one `fields[]` entry per error |

## Tests

`cargo test -p swr-config`: defaults, sections, precedence, every environment variable, invalid values,
malformed inputs, newer schema, unknown keys and variables, byte order mark, locations, file never
modified, size limit, and 5000 pseudo-random inputs that must not panic (`tests/loader.rs`); complete
default document from an absent file and from `{}`, round trip of the default and a populated document,
the historical samples in `tests/data/config/`, newer version refused with the file untouched, reserved
sections, and 2000 generated documents (fixed printed seed) that must read back equal
(`tests/document.rs`); migration chain order, missing and failing steps; change event, identical
document, stale revision, pending restart, revision tokens and concurrent writers; descriptor coverage
(unit tests). `tests/validation.rs`: one rejected sample per rule (`tests/data/config/invalid/`, each
with its expected path and code), accepted documents, all errors at once, the remote-listening rules,
size limits, path rules, thresholds/unique/reference building blocks, a registered validator,
all-or-nothing application through the manager (snapshot, revision and event unchanged), the
documented issue codes, 500 generated valid documents (each passes; one field beyond its limit fails
with that field's path) and hostile input. Fuzz target `config_document` (`fuzz/`, parse and
validate; seed corpus `tests/data/config/`).
