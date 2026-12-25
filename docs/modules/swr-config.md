# swr-config

Configuration Manager (`crates/swr-config`), layer 1 ([modules.md](../architecture/modules.md)).
Operator reference: [configuration.md](../operations/configuration.md).

## Purpose and state

Owns `satwebreceiver.json`: the only crate that reads and writes it; no other crate opens or parses
the file. State `Available` for what is delivered: the complete versioned schema (task 027:
`schemaVersion` and the 15 sections, a default for every option), loading with overrides and origins
(task 017; network keys of task 024), the migration chain, the field descriptors, the validation gate
(task 028), the manager of the current document (snapshots, revision, change event, pending restart)
and the persistence (task 029: atomic write, previous good copy, external change detection,
load-and-recover of an invalid file). The store reports `Warning` while a recovery is not
acknowledged. Not delivered yet: backup and restore (030), changes from the interface (034).

## Layer and allowed dependencies

Layer 1. May depend on `swr-core` (it uses its `Cidr` type for network ranges). Enforced by the manifest and
`crates/app/tests/dependency_direction.rs`.

## Exclusive resource

The `satwebreceiver.json` file and the files beside it: previous good copy, preserved invalid and
pre-migration files, recovery record, temporary files of a save
([recovery.md](../operations/recovery.md#file-names)).

## Contract

- `locate(cli, env)` gives the file path and the bootstrap data directory.
- `read_file(path)` reads without modifying: `Ok(None)` when missing, refuses more than 1 MiB or invalid
  UTF-8.
- `open(path, default_data_dir, &Validator)` opens the file at startup and returns `Opened` (the
  `ConfigStore`, the validated file document, its text for `load`, the `Outcome` and notes for the
  log): see [Persistence](#persistence).
- `load(&LoadInput)` is a pure function of (file content, environment snapshot, command line) that
  returns `Loaded`: the effective `Settings`, the `Origin` of each value (`default`, `file`,
  `environment`, `command line`) and `Note`s for the log. It never touches the file system or the
  process environment, which makes it testable and fuzzable.
- Key naming decision (stable contract): `camelCase` keys, one object per section, top-level
  `schemaVersion`; environment variables `SATWEBRECEIVER_<SECTION>_<KEY>` in upper snake case, plus
  `SATWEBRECEIVER_DATA_DIR` and `SATWEBRECEIVER_CONFIG`. `env_names::ALL` lists the variables read;
  any other `SATWEBRECEIVER_` variable is ignored with a warning note. `env_names::REMOVED` pairs the
  variables of options removed by a schema version with the option they set
  (`SATWEBRECEIVER_NETWORK_ALLOW_UNAUTHENTICATED_REMOTE`, `SATWEBRECEIVER_NETWORK_ALLOWED_CLIENT_NETWORKS`,
  version 2): they are ignored too, with a warning note that names the removed option and says that
  remote access now requires authentication; they never fail the load.
- Default port 8790 (`DEFAULT_PORT`; 8787 until task 027, moved because it is often in use by other
  local services); default address `0.0.0.0`.
- The list setting `network.allowedHosts` is a JSON array of texts in the file and comma-separated texts in the environment; an empty list is valid, an empty entry is not, and the list has at most 64 entries. Host names are stored lowercase.
- `network.listenAddress` accepts any IP address: the validation has no rule on loopback versus other addresses. The server always uses the configured address (ADR-031) ([network-security.md](../security/network-security.md#listening-and-remote-access)).
- HTTPS and the trusted proxies (task 124) are read only from the file: `network.https` (`HttpsMode`: `off`, `files`, `generated`; default `off`), `network.certificateFile` and `network.privateKeyFile` (texts, empty by default, at most 4096 bytes), `network.httpRedirectPort` (0 to 65535, default 0 = off) and `network.trustedProxies` (a list of addresses or CIDR networks, at most 64, default empty; `swr_core::Cidr` is the type that reads them). Texts and lists are the typed `String` and `Vec<String>` of `Network`; the certificate and key files are read by `swr-api`, never here.
- `Settings` is the whole document: one strongly typed structure per section (`General`, `Network`,
  `Interface`, `Security`, `Sdr`, `Satellites`, `Antenna`, `Pipelines`, `Processing`, `Storage`,
  `Images`, `Monitoring`, `Plugins`), each with `Default`. A section whose consumer does not exist is
  an empty struct (`src/schema/reserved.rs`); the task that implements the consumer adds its options.
  `Satellites` has `selection` and `frequency_overrides` (task 165, `src/schema/satellites.rs`: maps of identifiers and of
  hertz, with the identifier and frequency limits and `is_identifier`, `override_key`, `split_override_key`).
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

`SCHEMA_VERSION` (2) is the current version; `migration::OLDEST_VERSION` (1) is assumed for a file
without `schemaVersion`. A file of a newer version returns `ConfigError::UnsupportedVersion` before any
other reading; at startup `open` preserves it as an invalid file and never migrates it down. An older file goes
through `migration::migrate`: pure steps (`Step { from, apply }`, raw JSON object in and out) applied
in version order, each result stamped with its new version, before the typed reading. `STEPS` has one
step: from version 1, `drop_unauthenticated_remote` removes `allowUnauthenticatedRemote` and
`allowedClientNetworks` (`migration::REMOVED_IN_2`) from the `network` object and changes nothing else
(a `network` value that is not an object is left to the validation). The chain itself is tested with
synthetic steps, and a test checks that `STEPS` has exactly one step per older version. In a version 2
document the two keys are unknown keys. Change rule and version history:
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
  `swr_core::ConfigurationChanged` (revision text, changed section keys, restart pending). Behind
  the validation gate; with a store (`ConfigManager::with_store`) the document is first written to
  the file atomically and the snapshot is replaced only once the file is durable (a manager built
  with `new`/`with_validator` works in memory only). Writers are serialized by a lock separate from
  the snapshot pointer, so readers never wait for the disk. The document is written as given: the
  overrides of the environment and the command line are not written unless they are part of it.
- `reload()` reads the file again and applies it when it passes the gate (new revision, event); an
  invalid file returns its error and changes nothing. `store()` gives the `ConfigStore`.
- `apply` validates the typed document first and `apply_document(expected, &Value)` validates a
  candidate JSON document (the entry of the interface and of restore); a rejected document returns
  `config.validation_failed` and changes nothing: same snapshot, same revision, no event. Warnings of
  an applied document are in `Applied::Changed { warnings, .. }`. `dry_run(&Value)` returns the issues
  and applies nothing. `ConfigManager::with_validator` receives the gate built by the composition
  root.
- `Revision`: `<start>-<sequence>` (start value in 16 hexadecimal digits, chosen per process run, so a
  token from before a restart never matches; sequence 1 at startup). `Display` and `FromStr`.
- The log names the revision and the changed sections, never the whole document.

## Persistence

`src/persistence/` (task 029). Operator view, file names and the record format:
[recovery.md](../operations/recovery.md).

- **Write sequence** (`atomic_write`): temporary file `.<name>.tmp-<pid>-<n>` created `0600`
  (`create_new`) in the directory of the main file → write → `sync_all` → copies (pre-migration copy
  when the file in use is of an older version, then the previous good copy, each itself atomic) →
  `rename` over the main file → durability: Unix flushes the directory; Windows reopens the renamed
  file and flushes it (`FlushFileBuffers`; the standard library gives no directory flush, and no
  dependency with `unsafe` platform calls was added). A failure before the rename removes the temporary
  file; the main file is always a complete document. `WriteStep` names the steps for fault injection
  (`ConfigStore::inject_fault`, hidden, tests only).
- **Previous good copy** (`good_copy`): made by each save from the bytes of the file in use, which are
  known valid because their content hash equals the one taken when the file was loaded or written.
- **External change** (`external_change`): the store keeps the content hash (`DefaultHasher`) of the
  main file as last loaded or written (`None` when absent). A save first compares it with the file on
  disk: a difference, a file that appeared or disappeared, returns `config.external_change` and writes
  nothing. `ConfigManager::reload` makes the file on disk the known one when it is valid.
- **Serialization**: the manager's writer lock covers revision check, write and snapshot replacement;
  the store's state lock covers the comparison and the write.
- **Load-and-recover** (`open`, `recovery`): removes leftover temporary files; reads the main file;
  a missing file is `Outcome::Missing` (defaults with `default_data_dir`, nothing written, no warning).
  A file is valid when `load` (no overrides) succeeds and `Validator::validate_settings` accepts it
  with `general.dataDir` set to `default_data_dir` when the file has none. An unreadable file
  (`config.read_failed`) is the only error. Any other failure: the file is renamed to
  `<stem>.invalid-<stamp>.<ext>` (content untouched, permissions unchanged); the previous good copy is
  used if it passes the same checks, otherwise `Settings::default()` with `default_data_dir`; the
  document in use is written atomically as the main file (only when the bad file was preserved); a
  `RecoveryRecord` is appended to `<stem>.recovery.<ext>` (atomic write, not SQLite) and the notes
  carry the summary and one entry per error. `Outcome::Recovered(record)`.
- **Records**: `RecoveryRecord { time, found: Finding, errors: [RecordedError { code, path, message }],
  used: Fallback, preserved_file, main_rewritten }`, JSON `camelCase`. `ConfigStore::recovery_records()`
  lists the unacknowledged ones, `state()` is `Warning` (`RECOVERED_STATE_CODE`
  `config.recovered_from_invalid_file`, the latest summary) while any exists, and
  `acknowledge_recovery()` removes the file (for the API of task 034). Messages never carry a path of
  the station or an offending value.
- **Bounds**: `MAX_PRESERVED_INVALID` = 10 preserved invalid files (the oldest beyond is removed, with a
  note), `MAX_RECOVERY_RECORDS` = 10.
- **Migration write-back**: a valid file of an older version is copied to `<stem>.v<N>.<ext>` (never
  overwriting an existing one) and the migrated raw document is written; on failure the original stays
  and the next save makes the copy.
- Everything here is file I/O on the startup path or the I/O side, never on acquisition or DSP threads.

## Field descriptors

`fields()` (and `field(key)`) return a `FieldDescriptor` per option, in schema order: `key`, `kind`
(`boolean`, `integer`, `path`, `text` (free text up to `maxLength`, metadata version 4, task 154), `enumeration` with its values, `ipAddress`, `networkList` (a list of networks in CIDR notation; no option of schema version 2 uses it),
`hostNameList`, `satelliteSelection` (object of pipeline identifier to profile identifier), `satelliteFrequencyOverrides` (object of `<profile>/<transmission>` to hertz), `sdrPlaybackFiles` (object of file name to raw-file entry, task 198), `pipelineInstances` (object of instance name to instance entry, task 074), `sdrDevices` (object of device identifier to device entry; `FieldKind::is_map` tells the kinds that are objects edited as a whole), `profileOverrides`: an object of profile parameters whose keys, units and limits are
those of `swr_core::Parameter`, reported with the profile by `GET /api/v1/system/platform`), `default` (taken from `Settings::default()`), `minimum`, `maximum`, `maxLength`,
`maxItems`, `unit`, `items`, `restartRequired`, `affectsReception`, `environment` and `descriptionKey`
(`config.<section>.<option>`, translated by the interface in task 034). Serializable as JSON
(`camelCase`). Maintained beside the typed structures in `src/descriptor.rs`; a test fails when an
option has no descriptor or a descriptor names no option. Every option of version 1 is
`restartRequired`; only `processing.profileOverrides` affects reception (it sizes the buffers, queues
and threads of the reception path).

### Item metadata (task 203)

`METADATA_VERSION` = 4 (task 154 added the `text` kind; task 206 added `choice`, `integer`, `values` and `options`; version 2 is task 203). For a list or map kind (`FieldKind::is_list`, `is_map`) `items` is an
`ItemsDescriptor { key, value }` (`key` is `None` for a list); for every other kind it is `None`. Each is an
`ItemDescriptor { kind, choices, minimum, maximum, maxLength, unit }` — `kind` (`ItemKind`): `text`,
`identifier`, `cidr`, `hostName`, `frequency`, `integer` (a whole number between `minimum` and `maximum`), `choice` (one of `values`), `parameterValue` (kind, unit and limits of the parameter
named by the key, from the choice source), `transmissionReference` (`<profile>/<transmission>`) or `entry`
(an object with its own options); `choices` (`ChoiceSource`): `profileParameters`, `satellitePipelines`,
`satelliteProfiles`, `satelliteTransmissions` — each an existing endpoint, named in the doc comment. The
limits are those of the validation (tests compare them with the constants):

| Option | Key | Value |
|---|---|---|
| `network.allowedHosts` | — | `hostName`, 253 bytes |
| `network.trustedProxies` | — | `cidr`, 49 bytes |
| `processing.profileOverrides` | `text` from `profileParameters` | `parameterValue` from `profileParameters` |
| `satellites.selection` | `identifier` (64) from `satellitePipelines` | `identifier` (64) from `satelliteProfiles` |
| `satellites.frequencyOverrides` | `transmissionReference` (129) from `satelliteTransmissions` | `frequency`, 1 000 000 to 40 000 000 000 Hz |
| `sdr.devices` | `text` (256) | `entry` |
| `sdr.playbackFiles` | `text` (128) | `entry` with `options` (below) |
| `pipelines.instances` | `identifier` (64) | `entry` |

`options` (version 3, task 206) lists, in the order a form shows them, the options of an `entry` that can be
described, each `{ name, item }` with the same `ItemDescriptor` (`values` for a `choice`). Only the playback
file entry has them; the other entries (SDR devices, pipeline instances) are edited by their own editors. The
playback file options, from the constants of the validation (a test compares them):

| Option | Item |
|---|---|
| `path` | `text`, 4096 bytes |
| `format` | `choice`: `cu8`, `cs16`, `cf32` (`SAMPLE_FORMATS`) |
| `sampleRate` | `integer`, 1 to 1 000 000 000, `sps` |
| `frequencyHz` | `frequency`, 0 to 40 000 000 000, `Hz` |

`values` and `options` are omitted from the JSON when absent. Additive: the document, the validation and the
other descriptor members are unchanged. Consumers: the configuration screen (tasks 034, 203, 206) and the
contract test of `swr-api`.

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
the composition root in `ValidationContext`, which keeps the validation free of I/O). The listening
address has no cross-field rule (the rule of ADR-016 that required `network.allowUnauthenticatedRemote`
for an address that is not a loopback address was removed with the option by task 116). The
`network` options of task 124 have three (`network.phoneHttpsPort`, task 444, has none: where it does not apply it is ignored): `network.https` = `files` needs `network.certificateFile` and
`network.privateKeyFile`, both absolute with no `..` (`config.required`, `config.path_not_absolute`,
`config.path_traversal`); `network.httpRedirectPort` other than 0 needs HTTPS and a port different from
`network.port` (`config.not_allowed_value`, reason `requires_https` or `same_as_port`); no
`network.trustedProxies` entry may have prefix 0 (`config.not_allowed_value`, reason
`trusts_every_address`). The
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
| `config.threshold_order` | `warningPath`, `direction` | Warning threshold not reached before the critical one |
| `config.duplicate_entry` | `firstIndex` | An identifier is repeated in a list |
| `config.unknown_reference` | none | A reference names an entry that does not exist |
| `config.not_power_of_two` | none | A number must be a power of two (profile overrides `blockSizeSamples` and `fftMaxSize`) |
| `config.not_implemented` | none | The value names something this version does not have (a database server backend before tasks 235 and 236) |
| `config.required` | `when` (`server_backend`, `exactly_one_criterion`) | The option must have a value in this combination (the host, name and user of a database server; exactly one criterion of a retention policy, with `allowed`) |
| `config.retention_conflict` | `policy` | Two retention policies select the same files (area, satellite set, product type set, status set, rule) with the same action and the same kind of criterion; reported on the later one, naming the first |
| `config.retention_enable_requires_preview` | none | A saved document creates a retention policy enabled or enables a disabled one; only the enable command, after the preview, does that |

Retired codes, never reused: `config.remote_requires_opt_in` and `config.no_client_networks` (the remote
access rules of ADR-016, removed with their options by schema version 2, task 116).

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
| `config.write_failed` | `internal` | A step of the atomic write failed; the main file is a complete document and the snapshot is unchanged |
| `config.external_change` | `conflict` | The file on disk changed since it was loaded or written; nothing was written, reload first |

## Tests

`cargo test -p swr-config`: defaults, sections, precedence, every environment variable, invalid values,
malformed inputs, newer schema, unknown keys and variables, the variables of removed options ignored
with a warning that names the option, a version 1 file carrying the removed options (even with values
version 1 refused) loading without them, byte order mark, locations, file never
modified, size limit, and 5000 pseudo-random inputs that must not panic (`tests/loader.rs`); complete
default document from an absent file and from `{}`, round trip of the default and a populated document,
the historical samples in `tests/data/config/` (`v1.json` loads equal to `v2.json`), the removed options
as unknown keys in a version 2 document, newer version refused with the file untouched, reserved
sections, and 2000 generated documents (fixed printed seed) that must read back equal
(`tests/document.rs`); migration chain order, missing and failing steps, the version 2 step (drops
exactly the two keys; a document without them changes only its version); change event, identical
document, stale revision, pending restart, revision tokens and concurrent writers; descriptor coverage
(unit tests). `tests/validation.rs`: one rejected sample per rule (`tests/data/config/invalid/`, each
with its expected path and code), accepted documents, all errors at once, any listening address
accepted and the removed options refused as unknown keys,
size limits, path rules, thresholds/unique/reference building blocks, a registered validator,
all-or-nothing application through the manager (snapshot, revision and event unchanged), the
documented issue codes, 500 generated valid documents (each passes; one field beyond its limit fails
with that field's path) and hostile input. `tests/persistence.rs`: first save creates the file, previous good copy equals the
document in use before the save, identical document writes nothing, an injected failure at each
`WriteStep` leaves a complete valid main file (old, or new after the rename) and no temporary file,
stale revision, concurrent saves of one revision (one wins, the file equals the snapshot), external
change refused and applied by reload, invalid file rejected by reload, a file appearing after a first
start, leftover temporary files removed, `0600` modes (Unix). `tests/recovery.rs`: the matrix of empty,
white space, truncated, not JSON, not UTF-8, failing validation, unknown key and newer version, each with
a valid previous good copy, without one and with an invalid one (preserved file byte-identical, document
in use, main file rewritten, `Warning` state, record, clean next start); newer version never migrated
down; a version 1 file (`v1.json`) migrated at startup: original preserved byte for byte as
`satwebreceiver.v1.json`, main file written at version 2 without the two options, clean next start; one
record entry per validation error; missing file is not a recovery; record kept until
acknowledged; bound of preserved files; corrupt record file; unreadable file (Unix). Unit tests: file
names, atomic write steps, leftovers, hash comparison, record file round trip, migration write-back with
synthetic versions. Fuzz target `config_document` (`fuzz/`, parse and
validate; seed corpus `tests/data/config/`).

## Satellite options (task 165)

`satellites.selection` and `satellites.frequencyOverrides` ([swr-satellite.md](swr-satellite.md)) are the
first options of the `satellites` section. The loader reads them from the file only (no environment
variable); validation checks the shape (an object of at most 64 entries, identifiers of lowercase
letters, digits and hyphens up to 64 bytes, `<profile>/<transmission>` keys, frequencies from 1 MHz to
40 GHz), reported at `satellites.<option>.<key>`. Whether a profile or transmission exists is not
checked here (this crate depends on no other module): `swr-satellite` reports what matches nothing. Both
descriptors are `restartRequired: false` and `affectsReception: true`. Tests: `tests/validation.rs`,
`tests/loader.rs`.

## SDR options (task 037)

`sdr.scanIntervalSeconds` (`u64`, 1–60, default 3; `MIN_SCAN_INTERVAL_SECONDS`, `MAX_SCAN_INTERVAL_SECONDS`,
`DEFAULT_SCAN_INTERVAL_SECONDS`) and `sdr.simulatedDevicesEnabled` (`bool`, default `false`), in `Sdr`
(`src/schema/sdr.rs`), consumed by the device manager ([swr-device.md](swr-device.md)). Additive options with
defaults: the schema version stays 1. The loader reads them from the file only (no environment variable);
the validation checks the type and the limits from the descriptors. Both are `restartRequired` (read when the
manager starts) and do not affect reception. Tests: `tests/loader.rs`, `tests/validation.rs`.

Task 038 adds `sdr.maxConnectedDevices` (`u64`, 1–8, default 1, `restartRequired`) and `sdr.devices`
(`BTreeMap<String, SdrDevice>`, at most `MAX_DEVICE_ENTRIES` = 64, `restartRequired: false`,
`affectsReception: true`): `SdrDevice { connect_at_startup, reconnect: SdrReconnect { enabled,
initial_interval_ms, max_interval_ms }, settings: Option<SdrDeviceSettings>, bias_tee }`. `SdrDeviceSettings` mirrors the
device contract's settings without depending on `swr-sdr-hal` (frequency, sample rate, optional bandwidth,
`SdrGain` overall/stages/preset, optional AGC mode, format text, device-specific `SdrSettingValue`s) and never
holds the Bias-T. Task 044 adds `bias_tee` (`biasTee`, boolean, default `false`): the operator's Bias-T choice of
the device, applied by the device manager when it connects ([policy](swr-device.md#bias-t-policy)); written
only after an operator command, always written out so that the choice in force is visible. Real numbers are `Real(f64)`, compared by their bits so that `Settings` stays `Eq`. Rules
(`src/validation/sdr.rs`): the key has the form of a device identifier, unknown options are refused,
required settings, types and limits, `maxIntervalMs` not below `initialIntervalMs`; problems are reported at
`sdr.devices.<id>.<option>`. The loader and the typed builder share `devices_from_value`. Additive: the
schema version stays 1. Shape and limits for the operator:
[configuration.md](../operations/configuration.md#sdr-device-entries). The device manager writes the entries
through `ConfigManager::apply` ([swr-device.md](swr-device.md#persistence)).

Task 280 adds `sdr.remoteSources` (`Vec<SdrRemoteSource>`, at most `MAX_REMOTE_SOURCES` = 16, default `[]`,
`restartRequired: false`, `affectsReception: true`; descriptor kind `sdrRemoteSources`, a list of entries; schema
`src/schema/remote_sources.rs`, rules `src/validation/remote_sources.rs`): `SdrRemoteSource { id, name, protocol,
host, port, connect_timeout_ms, inactivity_timeout_ms, reconnect, options }` with the limits and defaults of
ADR-034 decision 1 (`REMOTE_PROTOCOLS`, `REMOTE_OPTIONS`, `is_host`: a DNS name or an IP literal and nothing else).
`SdrDevice` gains `remote_identity` (`remoteIdentity`, written only when present), and the entry of a remote
identifier (`<protocol>:net:<id>`) is written without `reconnect` and refuses one. `ConfigManager::candidate_settings`
gives the typed document of a valid candidate, for the check the configuration facade runs before a save. Additive:
the schema version stays. Shape and limits for the operator:
[configuration.md](../operations/configuration.md#remote-sdr-sources).

Task 198 adds `sdr.playbackFiles` (`BTreeMap<String, SdrPlaybackFile>`, at most `MAX_PLAYBACK_FILES` = 64,
default `{}`, `restartRequired`, no reception effect): third-party raw IQ files for the IQ file source,
`SdrPlaybackFile { path, format, sample_rate, frequency_hz }`. Descriptor kind `sdrPlaybackFiles` (a map
kind). Rules (`src/validation/sdr.rs`, `check_playback_files`): name of letters, digits, `.`, `_`, `-` (at
most 128 bytes), path of at most 4096 bytes, `format` one of `SAMPLE_FORMATS`, sample rate 1 to
1 000 000 000, frequency 0 to 40 000 000 000, unknown keys refused; problems at
`sdr.playbackFiles.<name>.<option>`. The loader and the typed builder share `playback_files_from_value`.
Additive: the schema version stays 1. The path confinement stays in the HAL; the composition root logs a
declared file outside the allowed directories once. Shape for the operator:
[configuration.md](../operations/configuration.md#raw-playback-files).

Task 074 gives the `pipelines` section its first option, `pipelines.instances`
(`BTreeMap<String, PipelineInstance>`, at most `MAX_PIPELINE_INSTANCES` = 32, not `restartRequired` since task 232: the composition root applies each save to the instance manager,
`affectsReception`; descriptor kind `pipelineInstances`, a map kind): `PipelineInstance { plugin, pipeline,
source: PipelineSource, satellite: Option<String>, parameters, autostart }`, `PipelineSource::Device(id)` or
`File(name)` (written as `{"device": ...}` or `{"file": ...}`; `device_id()` gives the device identifier, `file:sn:<name>`
for a file), parameter values `PipelineParameter` (bool, integer, real as `Real`, text) by stage and key. Rules
(`src/validation/pipelines.rs`): the instance name, plugin, pipeline and satellite are identifiers
(`is_identifier`), the source has exactly one key with a device identifier or a file name, stage identifiers
and keys are lowercase names of at most 64 bytes, at most 64 stages and 64 values per stage, text values of at
most 256 bytes, unknown options refused; problems at `pipelines.instances.<name>.<option>`. The loader and the
typed builder share `instances_from_value`. Whether the plugin, the pipeline and the values exist is checked by
the instance manager ([swr-pipeline.md](swr-pipeline.md#instances)), which knows the plugins: this crate does
not. Additive; the schema version stays 1. Shape for the operator:
[configuration.md](../operations/configuration.md#pipeline-instances). Task 303 adds the optional `passGate`
(`Option<PassGate { start_margin_seconds, stop_margin_seconds }>`, each 0 to `MAX_PASS_MARGIN_SECONDS` = 900, default
`DEFAULT_PASS_MARGIN_SECONDS` = 60, not written when absent): a gated instance needs a `satellite` (`config.required` at
`.satellite`) and may not have `autostart: true` (`config.not_allowed_value` at `.autostart`). Additive with a default: no
migration step.

## Storage options (task 233)

`storage.productsDir` (`PathBuf`, default `products`), in `Storage` (`src/schema/storage.rs`; the section is
no longer reserved, its retention and limit options come with their own tasks). Absolute, or relative to the data
directory: `Storage::resolved_products_dir(data_dir)` is the one resolution (`data_dir.join(..)`, which an absolute
value replaces); the composition root resolves it once at startup and the sink factory again when a reception
starts. Read from the file only. Field rules (`FieldKind::Path`, `check_path`): bounded, non-empty, no NUL, no
`..` (`PATH_TRAVERSAL`) or `.` component (`PATH_NOT_NORMALIZED`). Cross-field rule
(`check_products_dir`, `src/validation/cross_field.rs`), all `config.path_forbidden` with a `reason`: the file
system root (`file_system_root`), the directory of the executable (`executable_directory`), a system directory
(`system_directory`: a fixed list compared on the text, so no file access) and a relative path that is not plain
(`not_plain_relative`, Windows rooted or drive-relative: joined to the data directory it would leave it).
`restart_required: false`: the option applies when a reception starts with none running
([app.md](app.md#product-output)). Additive; the schema version stays 1. Tests: `tests/loader.rs`,
`tests/validation.rs`.

`storage.minFreeMib` (`u64`, default `DEFAULT_MIN_FREE_MIB` = 512, task 087): the free space of the volume of the
products the store keeps, in MiB; `FieldKind::Integer`, 0 to `MAX_MIN_FREE_MIB` (2^30), unit `MiB`; `0` turns the
guard off; `Storage::min_free_bytes()` converts it (saturating). Read from the file only; `restart_required: false`: the
sink factory gives it to the store when a reception starts ([app.md](app.md#product-output)). The data root of the
layout is the existing `general.dataDir` (restart required; a change never moves files), not a second key. Additive;
the schema version stays 1. Tests: `tests/loader.rs`, `tests/validation.rs`, the schema sample of the API.

**Backup options (task 030).** `storage.backupIntervalHours` (`u64`, default 24, 0 to 8 760, unit `h`; `0` turns the
automatic backup off) and `storage.backupKeep` (`u64`, default 7, 1 to 100): read by the backup scheduler at each
check and after each automatic backup ([swr-storage](swr-storage.md#backup-and-restore)); `restart_required: false`.
Additive; the schema version stays 2. Tests: `tests/validation.rs`, the schema sample of the API.

<a id="text-index-options"></a>
**Text index options (task 376).** In `storage`, flat keys read live by the writer of the text index
([text-index.md](text-index.md#configuration)): `textIndexEnabled` (bool, default `true`), `textIndexFlushSeconds`
(default 60, 5 to 3 600, `s`; 0 is refused), `textIndexFlushBatch` (default 500, 1 to 10 000), `textIndexBufferRecords`
(default 2 000, 100 to 200 000), `textIndexBufferMib` (default 16, 1 to 512, `MiB`), `textIndexBulletinDays`
(default 30, 0 to 3 650, `d`; 0 follows the bulletin retention tiers), `textIndexDcsDays` (default 30, 1 to 3 650,
`d`) and `textIndexMaxMib` (default 1 024, 1 to 1 048 576, `MiB`; the oldest rows go first). Additive (schema
version stays 2); `restart_required` false. **DCS filter (task 377):** `textIndexDcsAllPlatforms` (bool, default
`true`) and `textIndexDcsFilterFile` (text of at most 1 024 octets, default empty; `MAX_DCS_FILTER_FILE_BYTES`), also
flat keys of `storage`, read by the DCS hub at each file ([goes-dcs.md](../protocols/goes-dcs.md)); the path is a text
field, not a `path` field, because a relative path is allowed and the file may not exist yet. The limits are constants of the schema (`TEXT_INDEX_*`) that
`swr_storage::text_index::limits` repeats, because this crate sits below `swr-storage`; `IndexConfig::from_storage`
clamps. Tests: `tests/validation.rs` (defaults and ranges), `text_index/tests.rs` (the clamp and a reload).

**Weather bulletin retention (task 212).** In `storage`: `bulletinBudgetMib` (`u64`, default 256, 1 to 65 536, unit
`MiB`), `bulletinAlertGraceDays` (default 3, 0 to 90, `d`), `bulletinFollowDays` (default 30, 1 to 365, `d`),
`bulletinMaxEventDays` (default 14, 1 to 60, `d`) and two comma-separated text options, `bulletinFollow` (default
empty; at most 64 entries) and `bulletinDropClasses` (default `other`; at most 16 entries), each entry at most 80
characters with no space (`validation/fields.rs`, `check_bulletin_lists`: too many entries is `too_many_items`, a long
or spaced entry is `invalid_format`). The lists are text, not arrays, so the existing text editor shows them; `Storage`
has `bulletin_follow_entries()` and `bulletin_drop_entries()`. The limits are constants of the schema because this
crate sits below `swr-storage`; the application checks that they equal `swr_storage::bulletins::limits`. Read by the
bulletin worker at each cycle (`restart_required: false`); the intake queue capacity and the largest bulletin are not
settings. Additive; the schema version stays 2. Tests: `tests/validation.rs`, the schema sample of the API.

**Backup document (task 030).** `swr_config::backup`: `backup_document(&Settings)` (the stored document without any
field marked `secret`), `restore_document(bytes)` (a JSON object of at most 4 MiB, schema version not newer than
`SCHEMA_VERSION`, migrated by `migration::migrate` when older; `BackupDocumentError`), `keep_machine_local` (the
`MACHINE_LOCAL` options, `database` and `general.dataDir`, taken from the current document). The validation of a
restored document is the manager's (`dry_run`, then `apply_document`).

**Retention options (task 171).** `storage.retentionPolicies` (`BTreeMap<String, RetentionPolicy>`, at most
`MAX_RETENTION_POLICIES` = 32, default: the four enabled policies of the USRG composites, `default_composite_policies()` (task 431: rule selector, `maxAge` `COMPOSITE_RETENTION_DAYS` = 2 days, area `derived`; a file with the key, even `{}`, replaces them), and none other; descriptor kind `retentionPolicies`, a map
kind, `restart_required: false`) and `storage.retentionIntervalMinutes` (`u64`, default 60, 5 to 10 080, unit `min`,
`restart_required: false`). `src/schema/retention.rs`: `RetentionPolicy { name, enabled, action, area, satellites,
product_types, statuses, rule, criterion, schedule }`, written flat as `{ "name", "enabled", "action", "area",
"satellites", "productTypes", "statuses", ["rule",] <criterion>, ["schedule"] }` (absent `enabled` is `false`, absent
`action` is `delete`, the three sets are lists, empty meaning all, sorted without repeats; task 257). The shape before
task 257 (`satellite`, `productType`, `maxAgeDays`) is read and converted by `policy_from_value`, never written;
`normalize_policy_entry` does the same for the entry of an API save; `RetentionAction` is
`delete` or `compactLossless` (task 223: stores an image original again as lossless WebP, [retention.md](../operations/retention.md#lossless-compaction);
the validation requires area `products`, criterion `maxAge` and no status, else `config.not_allowed_value` at the area, the
criterion key or `statuses`); `reduce` (task 224: `RetentionAction::Reduce(ReduceParams)`, `scale_divisor` 1, 2 or 4 and `ReduceEncoding::Jpeg(quality 60..=95)` or `WebpLossless`, [retention.md](../operations/retention.md#reduced-fidelity-archival); area `products`, criterion `maxAge` of at least `MIN_REDUCE_AGE_DAYS` (7), no status; keys `scaleDivisor`, `encoding`, `quality`; the divisor 1 with `webpLossless` is `config.not_allowed_value` at `encoding`);
`RetentionArea` `products`, `derived`, `all`; `RetentionCriterion` exactly one of `maxAge` (`Period { value, unit }`, units `minutes`, `hours`, `days`, `weeks`, from 5
minutes to 36 500 days; `RetentionCriterion::days(n)` builds the old one), `maxTotalMib` (1 to 2^30) and `maxFiles` (1 to
10^9); `schedule` is a `Period` too (`{ "every", "unit" }`, 5 minutes to 52 weeks); `RetentionStatus` `complete` or
`incomplete`. Rules (`src/validation/retention.rs`): identifier keys, a name of 1 to 64 bytes
without control characters, known area and action, satellite sets of identifiers and product type sets of layout components (`is_product_type`), at most
`MAX_POLICY_SELECTORS` = 64 each and not mixed with the single key of the old shape (`config.duplicate_entry`), a status set,
periods inside their bounds in minutes (`config.out_of_range` at the age or the schedule), exactly one criterion (`config.required`, `when: exactly_one_criterion`),
limits in range (zero and negative refused), unknown keys refused; cross-field: two contradictory policies
(`RetentionPolicy::contradicts`: same action, area, selector sets, status set, rule and kind of criterion; the schedule is not part of it) are refused with
`config.retention_conflict`. `retention_enabling_issues(current, candidate)` is the rule that needs the document in force
(a pure function, called by the save path of the configuration API): a new policy must be disabled and a disabled policy
cannot be enabled by saving the document (`config.retention_enable_requires_preview`); the retention commands of the API
enable it after the preview ([retention.md](../operations/retention.md)). A file edited by hand is the operator's explicit
configuration and is accepted as it is. Additive; the schema version stays 1. Tests: unit tests of both files,
`tests/validation.rs`, `tests/loader.rs`, the schema sample of the API.

Rendition options of `images` (task 219), all `FieldKind::Integer`, read from the file only, `restart_required: false` (read each time a
rendition is made or asked for, [swr-image.md](swr-image.md#renditions)): `images.previewMaxSide` (`u32`, default 2048, 512 to 4096, `px`),
`images.tileSize` (`u32`, default 512; the field rule bounds it to 256–512 and the cross-field rule `check_tile_size` refuses anything but 256 or
512 with `config.not_allowed_value`; the loader refuses it in a file), `images.jpegQuality` (`u8`, default 85, 50 to 95) and
`images.tilesKeepDays` (`u32`, default 7, 1 to 365, `days`). The task named them `Images.renditions.*`; they are options of the section because
an option key is `section.option` and the configuration has no nested option. Additive; the schema version stays 1. Tests: `tests/loader.rs`,
`tests/validation.rs`, the schema sample of the API.

`images.animationMaxFrames` (`u32`, default `DEFAULT_ANIMATION_MAX_FRAMES` = 96, 10 to 300, task 221): the most frames the series of an image
animation returns (the newest ones when more match); `FieldKind::Integer`, no unit, read from the file only, `restart_required: false`: the
series resource reads it at each request. The task named it `Images.animation.maxFrames`; as for the rendition options it is an option of the
section because the configuration has no nested option. Additive; the schema version stays 1. Tests: `tests/loader.rs`, `tests/validation.rs`,
the schema sample of the API.

`images.animationFfmpegPath` (`String`, default empty, `FieldKind::Text` up to `MAX_FFMPEG_PATH_BYTES` = 4 096 bytes, task 222): the **absolute path** of
the external `ffmpeg` program that makes the MP4 export; empty means none and MP4 is `Unsupported`. The field rule is the text rule (no control
characters); the cross-field rule `check_ffmpeg_path` refuses a path that is not absolute or has a `..` part (`config.path_forbidden`, reasons
`not_absolute` and `traversal`), so what runs never depends on the search path or on the directory the station started from. Whether the file exists and
works is **not** validated here: the export probes it (`-version`, 5 seconds) and reports the reason, so the validation stays free of the file system.
`images.animationMaxExportMib` (`u32`, default `DEFAULT_ANIMATION_MAX_EXPORT_MIB` = 200, 1 to 2 048, `MiB`): the largest exported animation file; a larger
export is aborted. Both are read at each request (`restart_required: false`), from the file only, additive, the schema version stays 1. Tests:
`tests/loader.rs`, `tests/validation.rs`, the schema sample of the API.

**Easy mode of the colour images (task 252).** `images.colourFalseColour` and `images.colourInfrared` (`bool`, default `false`: the false colour
of channels 02 and 13, and the enhanced infrared images, are made by themselves when a scan completes), `images.colourRegionFd`,
`images.colourRegionM1` and `images.colourRegionM2` (`bool`, default `true`: the regions `FD`, `M1` and `M2`) and
`images.colourWaitMinutes` (`u32`, default `DEFAULT_COLOUR_WAIT_MINUTES` = 5, 1 to 60, unit `min`: how long a scan waits for its second
channel). All are `FieldKind::Boolean` or `Integer`, read from the file only, `restart_required: false`: the runner of `swr-image` reads
them at each image that arrives (`app::images::colour_settings`), so a change applies to the next one. A file written before the task has
none of the keys and loads with the defaults, that is, everything off; the schema version stays 1 (additive). The task named an output
format (`jpg` or `png`) and a JPEG quality: they are **not options**, because the derived versions are stored as lossless PNG (a JPEG cannot
be read back by the thumbnail, preview and tile paths without a new dependency, see [swr-image.md](swr-image.md#automatic-enhanced-products-task-249))
and the preview is served at `images.jpegQuality`. The regions are three switches and not a list because the configuration has no
string-list option. Mapping to the rules of the later task 249: `colourFalseColour` is the rule *false colour of FD, M1, M2 from channels 2
and 13* and `colourInfrared` the six rules *channel N through its Goestools gradient*; each region switch removes that region from every
rule; `colourWaitMinutes` is the wait of a multi-channel rule. Tests: `tests/validation.rs`
(`the_colour_images_easy_mode_is_off_by_default_and_validated`: defaults, an older file, types and the 1 to 60 range), the schema sample of
the API. **Since task 249 these six options are compatibility aliases** (see [Automatic enhanced products](#automatic-enhanced-products)):
they are still read and validated, the configuration screen keeps them without showing them, and they decide only what a file without the
new keys gets.

### Automatic enhanced products

Task 249 ([ADR-027](../architecture/decisions/ADR-027-automatic-derived-products.md)), in `schema/enhancement.rs` and
`validation/enhancement.rs`. Additive: the schema version stays 1.

- `images.enhancedProducts` (`bool`, `FieldKind::Boolean`, Simple mode, label *Colour images like Goestools*): the master switch. **Off by
  default on every hardware profile** (the cost was measured on Windows x86_64 only, [swr-image.md](swr-image.md#automatic-enhanced-products-task-249)).
  Without the key it follows the switches of task 252: on when `colourFalseColour` or `colourInfrared` is on.
- `images.enhancementRules` (`FieldKind::EnhancementRules`, a map of at most `MAX_ENHANCEMENT_RULES` = 32 entries keyed by an identifier,
  item metadata `entry`; edited through `/api/v1/images/enhanced-products`, never as a field of the form). A rule:

  | Key | Type and limits |
  |---|---|
  | `name` | Text, 1 to 64 bytes, no control character (required) |
  | `enabled` | `bool`, default `false` |
  | `kind` | `enhanced`, `false-colour` or `composite`: the product kind of the outputs (required) |
  | `satellites`, `regions`, `channels`, `products` | Lists of at most 16 selector values (letters, digits, `.`, `_`, `-`, at most 32 bytes); empty or absent: any value. `channels` and `products` (Level 2+ product codes, `ACHT`) apply to a chain rule |
  | `recipe` | `{"type": "chain", "steps": [...]}` (1 to 16 steps, each an object with a text `id`, an optional `version` and `parameters`), `{"type": "composition", "example": <id>}` or `{"type": "composite", "example": <id>}` (required) |
  | `overlay` | `null` or `{"borders", "states", "grid": bool, "colour": "white" | "black" | "gray"}` |
  | `legend` | `bool`, default `false`: the legend and caption band of task 248 |
  | `waitMinutes` | `u32`, 1 to 60, default `DEFAULT_RULE_WAIT_MINUTES` = 5: the wait of a rule of several channels |
  | `neighbourMinutes` | `u32`, 0 to 15, default 0 (task 446), for a composition only: how far in time the other channels may be when the scan itself does not have them once the wait is over. Written only when above 0. The built-in `usrg-geocolor` carries 10; an entry saved before it reads as 0 |
  | `animationFrames` | `u32`, `0` (none) or 2 to 48 (task 392): after each new output the station makes an animated GIF of the newest outputs of the same product line; `1` is refused. Written to the file only when above 0. A saved entry without the key is read as 0 (`DEFAULT_RULE_ANIMATION_FRAMES`, nothing changes silently on a saved station); the built-in rules carry `BUILT_IN_RULE_ANIMATION_FRAMES` = 24 explicitly (task 400, every one of the 20) |
  | `animationFrameMs` | `u32`, 100 to 2000, default 500 (task 392): the time one frame of that animation is shown |
  | `description` | Optional text, at most 200 bytes |

  Only the **shape** is checked here (unknown keys, types, limits, names); whether the operations of a chain and the built-in recipe exist
  is checked by the Image Manager (`swr_image::rules`), which the API calls before it saves a rule. Issues name the member
  (`images.enhancementRules.<id>.recipe.type`, `config.not_allowed_value`).
- **Defaults** (`default_rules()`): the owner's Goestools configuration (`goes_config_samples/goesproc-goesr.conf`) and the Level 2+
  colouring of `GOESnoncmip.conf`, for any satellite (no crate but `swr-satellite` names one; the images with these channels are the GOES-R
  imagery the broadcast carries), regions `FD`, `M1`, `M2`, every rule enabled, borders and state
  lines on all: `ch07-enhanced` (`goestools-ch07`), `ch08-enhanced` and `ch09-enhanced` (`goestools-wv`), `ch13-enhanced`, `ch14-enhanced`
  and `ch15-enhanced` (`goestools-ir`), `fc` (composition `false-colour-fc`), and `l2-sst`, `l2-lst`, `l2-dsi`, `l2-tpw` (borders black),
  `l2-rrqpe`, `l2-acht`, `l2-acha` (borders white), each through its `l2-*` gradient. Task 380 adds six rules on the full disk only:
  `fc-usradioguy`, `fc-usradioguy-night`, `fc-usradioguy-natural` and `ch02-usradioguy` (a `lut` step with the preset
  `usradioguy-ch02`, channel 2) for `goes-19` and `goes-18`, and `fc-himawari9` and `fc-himawari9-night` for `himawari-9`; they are enabled,
  and the easy mode leaves them off and on their own regions (`default_rules_following`). Task 381 adds `usrg-geocolor` and `usrg-geofusion`
  (`goes-19`, `goes-18`) and `usrg-geocolor-himawari9` and `usrg-geofusion-himawari9` (`himawari-9`), full disk only, enabled, treated alike. A station whose file already holds
  `enhancementRules` keeps its rules: the new ones come with *Add missing built-in rules* (task 398; `missing_default_rules(saved_ids)` returns the default rules whose id is not saved, exactly as `default_rules()` defines them, so a later task changes how an added rule looks in this one function; since task 400 they carry `animationFrames` 24 and `animationFrameMs` 500), `animation_upgradable_rules(saved)` lists the saved built-ins that are identical to the shipped rule except for having no animation (the ones the action may give it, only when asked, with `built_in_animation_keys(id)`), or with *Reset to the defaults* (which removes its own rules), or are added by hand.
- **Public gallery default (task 400).** `PublicGallery::default()` (a station that never saved `images.publicGallery`) is off, with
  `products` = one `animation:<id>` selector for each built-in rule that makes an animation (today all 24, inside the 128 the gallery may
  publish), so the **Animations** group is selected. A saved section is read as saved (`public_gallery_from_value` starts from an empty
  list: a saved section without `products` publishes nothing, never the default selection).
- **Following the easy mode.** A file without `enhancementRules` gets `Images::following_rules()`: the defaults, unless `colourFalseColour`
  or `colourInfrared` is on; then the false colour rule is enabled as `colourFalseColour` was, on the regions that were on, with
  `colourWaitMinutes` as its wait, the six infrared rules as `colourInfrared` was, and the Level 2+ rules off (the easy mode never made
  them). Both the loader and the validation of a document apply it, so the first save writes the migrated rules.
- **Output format.** No `format` or JPEG quality option: the outputs are PNG (the decision of task 252).

Tests: `schema/enhancement.rs` (the defaults round-trip and mirror the Goestools configuration; following the easy mode; a minimal rule),
`validation/enhancement.rs` (the defaults are valid; invalid rules with their paths and codes; too many rules or selector values),
`tests/validation.rs` (`the_enhancement_rules_follow_the_easy_mode_and_are_validated`), the schema sample of the API.

The retention policies (task 171) gained an optional `rule` selector (an identifier): the derived versions one rule made, through the
`rule` of their index row. It is written only when set, so a file and the digest of a policy without it are unchanged.

**Discarding incomplete images (task 256).** `images.discardIncomplete` (`bool`, default `false`: the documented behaviour, an incomplete
image is stored filled and listed) and `images.minimumCompletePercent` (`u8`, default `DEFAULT_MINIMUM_COMPLETE_PERCENT` = 100, 1 to 100,
unit `%`: the least share of segments received an incomplete image needs to be kept). `FieldKind::Boolean` and `Integer`, from the file only,
`restart_required: false`: the plugin's stages read them when a pipeline instance is built, through `Images::incomplete_floor()` (`None` when
the switch is off, otherwise the percentage), so a change applies at the next start and a running reception keeps what it does. The
percentage is stored while the switch is off and applies only when it is on. A file written before the task has neither key and loads with
the defaults (origins `Default`); the schema version stays 1 (additive). Tests: `tests/validation.rs`
(`discarding_incomplete_images_has_its_defaults_range_and_types`), `tests/loader.rs`
(`discarding_incomplete_images_is_off_by_default_and_read_from_the_file`), the schema sample of the API.

`images.thumbnailSize` (`u32`, default `DEFAULT_THUMBNAIL_SIZE` = 256, task 089): the length of the longer side of a gallery thumbnail,
in pixels; `FieldKind::Integer`, 64 to 1024, unit `px`. The `images` section is no longer reserved: `Images` (`src/schema/images.rs`) holds it;
read from the file only; `restart_required: false`: the thumbnail worker reads it each time it makes a thumbnail
([swr-image.md](swr-image.md#thumbnails)). Additive; the schema version stays 1. Tests: `tests/loader.rs`, `tests/validation.rs`, the
schema sample of the API.

### Watermark (task 394)

`images.watermark` (`FieldKind::Watermark`, `schema/watermark.rs`, `validation/watermark.rs`,
[ADR-043](../architecture/decisions/ADR-043-watermark.md)): edited as a whole, `restart_required: false`, read from the file only.
Additive: a file without the key loads with the watermark off and the schema version stays 1. An unknown key is refused. Fractions
are numbers; colours are `#rrggbb`.

| Key | Default | Values |
|---|---|---|
| `scope` | `off` | `off`, `publicGallery`, `exports`, `all` |
| `mode` | `text` | `text`, `textAndLogo`, `logo` |
| `text.content` | empty | At most 200 characters on 5 lines; fields `{station}`, `{satellite}`, `{product}`, `{channel}`, `{region}`, `{time}`; `{{` and `}}` are braces. Required when the scope is not `off` and the mode has text |
| `text.font`, `text.bold` | `sora`, `true` | `sora` or `jetbrainsMono`; boolean |
| `text.size` | `0` | `0` fills the rectangle; else 0.005 to 0.5 of the image height, reduced when it does not fit |
| `text.colour`, `text.opacity` | `#ffffff`, `0.8` | Opacity 0.05 to 1 |
| `text.align`, `text.wrap` | `center`, `true` | `left`, `center`, `right`; boolean |
| `text.outline` | `{enabled: false, width: 0.05, colour: "#000000"}` | Width 0 to 0.3 of the text size |
| `shadow` | `{enabled: true, offsetX: 0.05, offsetY: 0.05, blur: 0.1, colour: "#000000", opacity: 0.6}` | Of the text size: offsets -1 to 1, blur 0 to 1; opacity 0 to 1 |
| `logo.file` | empty | A name the logo import gave (`logo-<16 hexadecimal digits>.png`), never a path or an address. Required when the scope is not `off` and the mode has a logo |
| `logo.scale`, `logo.opacity` | `1`, `1` | 0.25 to 10 times the height of the text; 0.05 to 1 |
| `logo.position`, `logo.spacing` | `left`, `0.4` | `left`, `right`, `above`, `below` of the text; 0 to 4 text sizes |
| `placement.x`, `.y`, `.width`, `.height` | `0.66`, `0.91`, `0.32`, `0.07` | Fractions of the image: `x` and `y` 0 to 1, sides 0.02 to 1 |
| `placement.anchor`, `placement.margin` | `bottomRight`, `0.01` | One of nine places (`topLeft`, `top`, …, `center`, …, `bottomRight`); 0 to 0.25 of the shorter side |
| `repeat` | `{enabled: false, gap: 0.1}` | Covers the image with the mark; gap 0 to 1 |

Tests: `tests/validation.rs` (`the_watermark_is_checked_and_read`), `tests/loader.rs`, the schema sample of the API; that the fields and
the fonts are those of the engine is tested in `swr-image`.

## Security options (task 118)

`security.sessionIdleMinutes` (`u64`, default 480, 15 to 1 440, unit `min`) and `security.sessionLifetimeDays` (`u64`,
default 7, 1 to 30, unit `d`): the session expiry, read by the composition root when the authentication service starts
(`restart_required`), only from the file. Out-of-bound values are rejected by the validation, never clamped
([authentication.md](../security/authentication.md#sessions)). Additive keys with defaults: no schema version change.

Task 120 adds the WebSocket connection limits, read when the server starts (`restart_required`), only from the file:
`security.wsMaxConnections` (`u64`, default 0 = the value of the performance profile, 0 to 64),
`security.wsMaxConnectionsPerUser` and `security.wsMaxConnectionsPerAddress` (`u64`, default 8, 1 to 64), applied by
`ApiLimits::with_security` ([websocket-security.md](../security/websocket-security.md#limits)).
The `security` section was an empty reserved section before; `schema/reserved.rs` is gone.

Task 121 adds the request rate limits, read when the server starts (`restart_required`), only from the file,
applied by `RateLimits::with_security` of `swr-api` ([rate-limiting.md](../security/rate-limiting.md#configuration)):
`security.rateLimitEnabled` (`bool`, default true), `security.rateLimitReadPerMinute`,
`security.rateLimitWritePerMinute` and `security.rateLimitHeavyPerMinute` (`u64`, default 0 = the value of the
performance profile; otherwise 600 to 12 000, 60 to 3 000 and 6 to 600) and `security.rateLimitBurstSeconds` (`u64`,
default 20, 5 to 60, unit `s`). `security.httpHeaderReadTimeoutSeconds` (`u64`, default 10, 2 to 60, unit `s`) and
`security.httpMaxConnections` (`u64`, default 512, 16 to 4096) bound the HTTP connections (task 343). The descriptors allow 0 up to the maximum; the cross-field rule `check_rate_limits`
refuses a value other than 0 below the floor (`config.out_of_range`) and `rateLimitEnabled: false` while
`network.listenAddress` is not a loopback address (`config.not_allowed_value`, reason
`requires_loopback_listen_address`).

## Monitoring options (task 226)

`monitoring.qualityHistory` (`QualityHistory`, `src/schema/monitoring.rs`; the section is no longer reserved): an object edited as a whole (`FieldKind::QualityHistory`, a map kind with no
item metadata the form edits), with the keys `enabled` (`bool`, default `true`), `prefixes` (default `["pipeline.", "reception."]`; 1 to 16 distinct texts of 1 to 64 printable ASCII characters, `is_quality_prefix`) and
`keepDays` (default 30, 1 to 365). A missing key takes its default; an unknown key, a wrong type, an empty or repeated list and any value out of range are reported at their own path
(`monitoring.qualityHistory.keepDays`, `.prefixes[2]`, …; `src/validation/monitoring.rs`). Read from the file only; `restart_required: false`: the recorder of the composition root reads it at each monitoring
period ([app.md](app.md#quality-history)). Additive: the schema version stays 1 and no migration step is needed (a file of version 1 without the key gets the defaults). The generic form of the Configuration page
keeps the object as it is (like the retention policies): it is changed in the file. Tests: `tests/validation.rs` (defaults, the limits and the type of each key, a partial object), `tests/loader.rs` and the unit tests of
the module.

`monitoring.metricsHistory.series` (task 425, `MetricsHistory::series`): optional, 1 to `MAX_METRICS_SERIES` (96) distinct names or prefixes that end with a point (`is_metrics_series`), absent by default and
left out of the serialized document while absent. The other keys: [configuration.md](../operations/configuration.md).

## Alert options (task 311)

`src/schema/alerts.rs` and `src/validation/alerts.rs`; operator reference
[configuration.md](../operations/configuration.md#alert-rules), design
[ADR-039](../architecture/decisions/ADR-039-alert-subsystem.md). `Alerts { rules, noise, channels }`: `alerts.rules`
(`FieldKind::AlertRules`, `AlertRule` by identifier) and `alerts.noise` (`FieldKind::AlertNoise`, `AlertNoise`), each
edited as a whole, `restart_required: false`, read from the file only. `AlertSource` (23), `AlertCondition` (5) and
`AlertSeverity` (3) own the stable names; `AlertSource::spec()` gives the conditions, unit and threshold range of a
source, the only place they are declared. Problems are reported at `alerts.rules.<id>.<key>` and
`alerts.noise.quietPeriods[n].<key>` with the existing issue codes; new parameters: `format` `time_of_day`, `reason`
`condition_without_threshold` and `same_as_from`. An enabled rule gets the **warning** `config.not_implemented` until
`AlertSource::is_connected` says which sources the evaluation reads (every source since task 314), and an enabled rule on another one has the warning `config.not_implemented`. `alerts.channels` (`FieldKind::AlertChannels`, `AlertChannels { webhook }`, task 318) has the settings of the delivery channels, never a secret: the URL (at most 2048 bytes, `http` or `https`, no credentials, no fragment, required when the channel is on) and the header name are validated here, the addresses it resolves to at each connection. Without `rules` the disabled `default_alert_rules()` apply; `{}` is a station
without rules. Additive: `schemaVersion` stays 2 and no migration step exists. Tests: every source with its valid and
refused conditions, thresholds and durations, the noise limits (`tests/validation.rs`), files of versions 1 and 2
without the section (`tests/loader.rs`), the atomic write (`tests/persistence.rs`).

## Antenna record (task 108)

`antenna.antenna` (`AntennaUnit`, `src/schema/antenna_unit.rs`; rules in `src/validation/antenna_unit.rs`): the antenna record, an object edited as a whole (`FieldKind::AntennaUnit`, a map kind) whose keys are
all optional and nothing is invented (the default is `{}`): `type` (`dish`, `grid`, `patchHelix`, `other`), `diameterM`, `widthM` and `heightM` (meters, 0.01 to 30), `feed` (free text, up to 64 characters),
`polarization`, `mount` (`fixed`, `polar`, `azEl`), `frontEnd` (up to 12 objects in signal order from the antenna, each with a `kind`: `lna`, `filter`, `cable` or `other`, and an optional `description` of up to 64
characters) and `notes` (up to 500 characters). Every problem is reported at its own path (`antenna.antenna.diameterM`, `antenna.antenna.frontEnd.0.kind`, …). Read from the file only; `restart_required: false`.
The record holds no location, so it is not personal data; it sits in the same `antenna` section as the station, and the Antenna page saves the whole section with the station kept as stored.

## Orbital data record (task 110)

`antenna.orbitalData` (`schema/orbital.rs`, `validation/orbital.rs`, descriptor kind `OrbitalData`, loader origin `antenna.orbitalData`, default `{}`). An object with the optional keys `enabled` (boolean, **default false**:
the station makes no outbound request), `sources` (up to 8 objects with a unique `id`, a `name` of up to 64 characters, a `url` and a `format` of `tle` or `omm-json`; **absent means the documented default**, CelesTrak
one request per satellite, `DEFAULT_SOURCE_URL`, and an explicit empty list means no source), `refreshHours` (1 to 168, default 24) and `warnAfterDays` (1 to 365, default 7). A URL is at most 512 bytes, ASCII,
`http` or `https`, has a host, **no credentials** (`@` in the authority) and no braces other than the `{noradId}` placeholder (`source_url_problem` gives the reason); whether the host answers is decided when it is
fetched. Typed accessors: `OrbitalData::fetch_enabled`, `effective_sources`, `refresh_interval_hours`, `warn_days`. A change applies at once. It is edited as a whole by the Orbit page of Antenna Alignment; the Configuration
page keeps it as it is. Tests: `schema/orbital.rs` and `validation/orbital.rs`.

## Pointing record (task 109)

Since task 111 the record also holds `magneticDeclinationDeg` (a number from -180 to 180, east positive) and `magneticDeclinationSource` (up to 100 characters, the text of where the operator read it): the
declination used for the magnetic azimuth, `elevationMaskDeg` (0 to 60 degrees, default 0, the horizon) and `refraction` (boolean, default false, task 112): the elevation under which a satellite is not counted as visible and whether the atmospheric refraction is added to the elevation. No declination model is built in; the Satellite page keeps both when it saves the target and the operator satellites.

Since task 208 it also holds the settings of the [pass prediction](swr-satellite.md#pass-prediction): `passWindowHours` (integer, 1 to 168,
default 48), `passMinElevationDeg` (0 to 60; absent means `elevationMaskDeg`) and `horizonMask` (up to 36 points `{ "azimuthDeg": 0 to <360,
"elevationDeg": 0 to 60 }`, no azimuth twice; joined by straight lines around the circle; absent or empty means no obstruction). Read through
`Pointing::pass_window()` and `Pointing::pass_min_elevation()`. Every problem is reported at its path (`antenna.pointing.horizonMask.2.azimuthDeg`).
No page edits them yet: they are set in the configuration file; the Satellite page keeps them when it saves.


`antenna.pointing` (`Pointing`, `src/schema/pointing.rs`; rules in `src/validation/pointing.rs`; `FieldKind::Pointing`, a map kind edited as a whole by the Satellite page): an object whose keys are optional
(the default is `{}`): `target` (the identifier of the satellite to point at: a built-in profile or an operator satellite; whether it exists is decided by the page, so a target that disappeared is shown as no longer
listed, not rejected) and `satellites` (up to 16 operator satellites for pointing only). Each has `id` (lowercase letters, digits and hyphens, unique in the list), `name` (up to 64 characters), `orbit`
(`geostationary`, which requires `longitudeDegrees` from -180 to 180, or `other`, which requires `noradId`, 1 to 999999999) and optional `notes` (up to 500 characters). Every problem is reported at its own path
(`antenna.pointing.satellites.0.noradId`). Read from the file only; `restart_required: false`. It sits in the same `antenna` section as the station and the antenna, which the page saves whole.

**Polarization** is an enumeration: `linear` (what GOES uses), `rhcp` and `lhcp` (right-hand and left-hand circular; NOAA APT and Meteor LRPT are right-hand circular) and `dual` (a feed with both senses).

**Beamwidth estimate.** It is not stored and not computed by the server: the Antenna page calculates the half-power beamwidth of a dish as `HPBW ≈ 70 · λ / D` degrees (`λ = c / f`, `D` the diameter), for a
frequency typed on the page (it starts at 1694.1 MHz, GOES-R HRIT), and always shows it labelled *Estimate*. The factor 70 is the usual figure for a typical feed illumination (real values lie roughly between 65 and 75); the
formula ignores the feed, the blockage and the surface, and no estimate is shown for any type but a dish with a diameter (`estimateBeamwidthDeg` in `frontend/src/modules/antenna-alignment/antennaModel.ts`).
Additive: the schema version stays 1 and no migration step is needed. Tests: the unit tests of the two files, `cargo test -p swr-api --test config` (the schema sample) and `antennaPage.test.tsx`.

## Antenna options (task 107)

`antenna.station` (`Station`, `src/schema/antenna.rs`; the section is no longer reserved): the station record, an object edited as a whole (`FieldKind::Station`, a map kind) whose keys are all
optional: `name` (up to 64 characters), `latitude` (decimal degrees, WGS84, -90 to 90, north positive), `longitude` (-180 to 180, east positive), `altitudeM` (meters, -500 to 9000),
`altitudeReference` (`msl`, the default when an altitude is given, or `ellipsoid`: the altitude is stated, never assumed), `timeZone` (an IANA name: letters, digits and `_ + - /`, up to 64 bytes; whether the
zone exists is decided by the browser that shows it) and `notes` (up to 500 characters). **Nothing is invented:** the default is `{}` and a station is *registered* only when it has both coordinates; one
coordinate without the other is refused (`config.required` on the missing one). Every problem is reported at its own path (`antenna.station.latitude`, …; `src/validation/antenna.rs`). Read from the file
only; `restart_required: false`.

**Typed accessor** for the calculations of tasks 111 and 112: `Antenna::station_location()` (and `Station::location()`) returns `Option<StationLocation>` (`latitude_deg`, `longitude_deg`,
`altitude_m: Option<f64>`, `altitude_reference`), `None` while the station is not registered, so a calculation never runs on an assumed place.

**Personal data.** The location is personal data ([security baseline](../security/baseline.md)): the `Debug` output of `Station` only says whether it is registered (`Station { registered: true, .. }`), so no
log line or error that formats the settings can carry a coordinate, and no code path writes a coordinate to the log at information level or above. The configuration screen shows it only to the interface that
asked. **The diagnostic bundle does not exist yet** (a task of its own): when it is made it must take the section through the masked form and never copy `antenna.station` as it is. The Configuration page
keeps the object as it is; it is edited by the Station page of the Antenna Alignment module ([Antenna Alignment](../user-guide/antenna-alignment.md)). Additive: the schema version stays 1 and no
migration step is needed. Tests: the unit tests of `schema/antenna.rs` and `validation/antenna.rs` (defaults, round trip, ranges, both coordinates together, the masked `Debug`), `tests/document.rs`,
`tests/validation.rs` and the API contract test over `tests/data/api/config-schema.json`.

## Kinds stored (task 255)

`storage.keepOnlyImages` (`bool`, default `true`) and the choices `keepOriginalImageFiles`, `keepEmwinText`,
`keepEmwinGraphics`, `keepTextMessages`, `keepDcsFiles`, `keepOtherFiles` (`bool`, default `true`), in `Storage`
(`src/schema/storage.rs`). `Storage::kept_kinds()` gives the plugin-neutral `KeptKinds` (the images only when
`keepOnlyImages` is on, which wins over everything). **Alias rule**: `keepOriginalImageFiles`, `keepDcsFiles` and
`keepOtherFiles` absent from the document take the value of `plugins.goesHritStoreLritFiles`
(`Storage::follow_store_lrit_files`, applied by the loader and by the validation of a candidate document); a value
in the document wins. Descriptors: booleans, `restart_required: false` (read when a pipeline instance is built).
Change of default: an absent `keepOnlyImages` means `true`. Additive: the schema version stays 1. Tests:
`tests/loader.rs`, `tests/validation.rs`, the unit tests of the module.

## Plugin options (task 168)

`plugins.goesHritStoreLritFiles` (`bool`, default `true`; since task 255 the compatibility alias of three choices of [Kinds stored](#kinds-stored-task-255)), in `Plugins` (`src/schema/plugins.rs`; the section is
no longer reserved). An option of this section is named after its plugin, and the plugin declares the same
parameter in its metadata (`configurationParameters`, key `store_lrit_files`). Read from the file only; the
validation checks the type from the descriptor. `restart_required: false`: the composition root reads it when a
pipeline instance is built, so a change applies at the next start of the instance. Additive; the schema
version stays 1. Tests: `tests/loader.rs`, `tests/validation.rs`.

## Interface defaults (task 407)

Five more keys of the `interface` section, in `src/schema/interface.rs`, are the administrator default of the choices each person makes for themself (ADR-044, decision 4; the person's own choice,
kept by the API, wins): `interface.dashboardStyle` (`widgets-story` default, `clean-analytics`, `mission-control`, `signal-chain`), `interface.dashboardPreset` (`owner` default, `operator`, `minimal`),
`interface.theme` (`light` default, `dark`, `system`), `interface.density` (`style` default, meaning the density of the dashboard style, `comfortable`, `compact`) and `interface.menuVariant`
(`story` default, `analytics`, `mission`, `signal`, `classic`). They are enumerations (`DASHBOARD_STYLES`, `DASHBOARD_PRESETS`, `THEMES`, `DENSITIES`, `MENU_VARIANTS`), only the file sets them (no
environment variable), they need `config.change`, apply without a restart (`restart_required: false`) and are edited in *Configuration → Interface*. Test: `tests/interface_defaults.rs`.

## Configuration screen support (task 034)

- **`interface.language`** (`InterfaceLanguage`, `src/schema/interface.rs`): `en` or `pt-BR`, default `en`
  ([ADR-001](../architecture/decisions/ADR-001-project-identity.md)). Only the file sets it (no environment
  variable, no command-line argument). It is the first option with `restart_required: false`: saving it
  changes nothing in the process, the interface reads it and switches language.
- **`FieldDescriptor.secret`**: a secret option is never sent to the interface, which only learns whether it
  is set (`mask_secrets` in `swr-api`). No option is secret yet; the first one (authentication, task 116)
  sets the flag. A test keeps every descriptor non-secret until then.
- The screen uses `fields()` (metadata), `ConfigManager::dry_run`, `apply_document` (atomic write, new
  revision), `snapshot` and `restart_pending` as they are.
- **Log level.** `general.logLevel` stays `restart_required`: the logging layer fixes its most verbose level
  at start (`swr-logging`), so a run-time change needs a change in that crate. It is the follow-up of task
  034 (see its execution log).
