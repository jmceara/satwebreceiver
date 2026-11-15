# swr-api

Web API (`crates/swr-api`), layer 4 ([modules.md](../architecture/modules.md)). The only crate that
knows HTTP. General format of the API: [api-conventions.md](../architecture/api-conventions.md).

## Purpose

Serves the REST API and the web interface over HTTP, enforces the request limits and the network
rules of [network-security.md](../security/network-security.md), and maps the errors of the modules to
the error format of the conventions. It also serves the WebSocket endpoint, with its channels, its
per-client queues and its limits (task 025).

## Layer and allowed dependencies

Layer 4. May depend on: `swr-core`, `swr-config`, `swr-storage`, `swr-logging`, `swr-monitor`, `swr-satellite`, `swr-plugin`, `swr-pipeline`, `swr-dsp`, `swr-auth`, `swr-sdr-hal` (the capability types) and `swr-device`. The rule is enforced by the manifest and by the test
`crates/app/tests/dependency_direction.rs`.

## Exclusive resource

The HTTP listener; the WebSocket endpoint is served on the same listener.

## Current state

`Available`: server and lifecycle, conventions, limits, security headers, `Host` and `Origin` checks,
the system information endpoint and the embedded web interface (task 024); the WebSocket endpoint with
the `system.status` channel (task 025); the platform endpoint (task 153); the monitoring resources and the `monitor.snapshot` channel (task 031); the satellite resources (task 165); the plugin resources (task 164); the pipeline resources and the `pipelines.state` channel (task 074); the SDR device list, capabilities, probe and rescan and the `sdr.devices` channel (task 204). Not delivered: authentication (116–118, 120), REST security
hardening (119), rate limiting (121), HTTPS and proxy use (124), every other endpoint and channel.

## Server

`ApiServer` implements `swr_core::Service` and is started by the composition root after the other
services, so it stops first.

- **Listening.** `plan(&Network)` decides the address and the access rules from the configuration
  ([configuration.md](../operations/configuration.md)). The default is `127.0.0.1:8790`. A listen
  address that is not a loopback address is refused unless `network.allowUnauthenticatedRemote` is
  `true` (NET-2, [ADR-016](../architecture/decisions/ADR-016-lan-access-before-authentication.md)):
  the composition root writes a `Security` log entry and exits with the configuration code (3). With
  the opt-in on (NET-8) only clients inside `network.allowedClientNetworks` are served (the other
  connections are closed at accept, before any byte is read, and recorded in the `Security` category at
  most once every 10 s), the system state is `Warning` with reason `network.unauthenticated_remote`,
  and `Host` headers with an IP literal are accepted. The `Warning` is also logged at startup.
- **Start failures.** A port already in use, an address not available on the computer or a port the
  user may not use fail the start with a message naming the port; the process exits with the startup
  code (4).
- **Stop.** The shutdown signal stops the accept loop and lets the requests in flight finish; the
  composition root bounds the wait (15 s for all services). `stop` blocks, so it runs on a thread that
  is not a runtime thread.
- **Threads.** Handlers run on the Tokio workers and do no blocking work: they read data cached at
  startup (platform description and performance profile, `swr_core::Platform`, given to
  `ApiContext::new`) or kept in memory (`SystemStatus`). Nothing in the crate touches
  the reception paths. Besides the listener, the server starts the task of the WebSocket hub and the
  publisher of `system.status`; both end with the shutdown signal.

## Request pipeline

Every request, in this order (`src/middleware.rs`, `src/router.rs`):

1. **Request identifier.** A 26-character ULID-style identifier (48 bits of time, 80 of noise), created
   for every request. It is returned in `X-Request-Id`, in the `requestId` of error bodies and in the
   log. It correlates, it is not a secret.
2. **Duration limit.** 30 s; longer requests answer `408 api.request_timeout`.
3. **Header size.** Request target plus headers over 16 KiB answer `431 api.headers_too_large`.
4. **`Host` check** (NET-3): allowed are `localhost`, loopback addresses, the listen address, the names
   in `network.allowedHosts` and, with the opt-in, any IP literal; otherwise (also when absent or
   repeated) `421 api.host_not_allowed`, before routing.
5. **`Origin` check** (NET-4): `POST`, `PUT`, `PATCH` and `DELETE` need an `Origin` with the `http`
   scheme and an allowed host; otherwise `403 api.origin_not_allowed`. No `Access-Control-*` header is
   ever sent.
6. **Body size and media type.** A declared body over 64 KiB answers `413 api.body_too_large` without
   being read; one without a declared length is cut at the limit by the body extractor. A request with
   a body must be `application/json` (optionally `charset=utf-8`), else `415
   api.unsupported_media_type` (API-6).
7. **Routing.** `/api/v1/...` goes to the endpoints. Any other path under `/api` answers `404
   api.not_found` and never falls through to the interface. A known path with another method answers
   `405 api.method_not_allowed` with `Allow`. Paths outside `/api` belong to the interface.
8. **Completion.** Errors get the JSON error body; every response gets the security headers
   (`Cache-Control: no-store` on `/api/` responses) and `X-Request-Id`; the request is logged.

Limits are defined in one place, `ApiLimits` (`src/limits.rs`), and apply to every endpoint.
Endpoints that will accept other media types (uploads) declare their own limit when they are added.

### Error mapping

An endpoint returns `Result<_, ApiFailure>`; `From<swr_core::Error>` takes the status from the class
(table in [api-conventions.md](../architecture/api-conventions.md#errors)) and the body from the code,
class, safe message and field problems of the error. `retry_after_seconds` becomes `Retry-After`.
The internal detail and the cause chain never leave the process: they are written to the log, with the
request identifier, when the status is 5xx. For the `internal` class the message is always the generic
text `An internal error occurred. Check the log with the request identifier.`, whatever the module
wrote, and field problems are dropped. Responses produced by the framework (empty 404, 405, 413…)
are recognized by their status and rewritten in the same format. A client-visible message is never
built from a parser or a library error: a malformed body is always the same message.

`JsonBody<T>` is the extractor for JSON request bodies (size limit, parse, `api.malformed_body`).

### Request log

Category `Network`: method, sanitized path (at most 200 characters, control characters replaced),
status, duration in milliseconds and request identifier. Never bodies, credentials, headers or query
values. Level: `debug` for successful requests, `information` for refused ones (4xx), `error` for 5xx
(with the log detail of the error).

## Endpoint reference

All paths are under `/api/v1`. Every endpoint is **public** at this stage (no authentication exists,
[authentication.md](../security/authentication.md)); the list of public endpoints is the list below.

### `GET /api/v1/system/info`

System information; read-only, from real data. Public. Response `200`:

| Field | Type | Meaning |
|---|---|---|
| `name` | text | Product name, `SatWebReceiver` |
| `version` | text | `MAJOR.MINOR.PATCH`, the same value the interface shows (workspace version, mirrored in `frontend/package.json`; a test keeps them equal) |
| `build` | object | `number` (integer), `revision` (short commit hash, `-dirty` when the tree had changes, `unknown` outside Git), `kind` (`ci` or `local`) |
| `state` | object | Standard state of the system: `state` (exact name), `reason` (`{code, message}` or `null`), `since` (RFC 3339 UTC, milliseconds). `Running` normally; `Warning` with `network.unauthenticated_remote` while the opt-in is on |
| `startTime` | text | RFC 3339 UTC with milliseconds |
| `uptimeSeconds` | integer | Seconds since the start, from a monotonic clock |
| `os` | object | `name` and `version`, each text or `null` |
| `architecture` | text | Architecture of the binary (`x86_64`, `aarch64`) |
| `hardwareModel` | text or `null` | Model as the platform reports it |

A value the platform does not report is `null`; nothing is inferred (a Raspberry Pi is not assumed
from `aarch64`). Samples shared with the frontend tests: `tests/data/api/system-info.json` and
`system-info-absent-values.json`.

### Configuration

Task 034. Source: the `ConfigManager` of [swr-config.md](swr-config.md), given to the context with
`ApiContext::with_config(ConfigServices)`; without one every resource answers `501 api.not_implemented`.
The server validates everything; the interface only mirrors the rules. Public at this stage like every
endpoint ([authentication.md](../security/authentication.md)).

| Resource | Meaning |
|---|---|
| `GET /api/v1/config` | `revision`, `restartPending` (keys of the stored options that differ from the ones in effect) and `settings` (the document, secrets replaced by `{"set": <bool>}`). `ETag: "<revision>"` |
| `GET /api/v1/config/schema` | `schemaVersion`, `metadataVersion` (3 since task 206, 2 since task 203; absent means 1), `sections` (the 13 keys) and `fields`: the metadata of every option (`kind`, `default`, limits, `unit`, `items`, `restartRequired`, `affectsReception`, `environment`, `descriptionKey`, `secret`). `items` (additive, version 2): `{key, value}` describing the keys and values of a list (`key` `null`) or map option — `kind`, `choices` (the endpoint the interface reads the choices from), `minimum`, `maximum`, `maxLength`, `unit`, and, since version 3 and only when present, `values` (the accepted texts of a `choice`) and `options` (the described options of an `entry`: the playback files); `null` for the other options ([swr-config.md](swr-config.md#item-metadata-task-203)). Sample shared with the frontend: `tests/data/api/config-schema.json` (contract test in `tests/config.rs`) |
| `POST /api/v1/config/validate` | Body `{section, values}`; a dry run of the document with that section replaced: `{valid, issues: [{path, code, params, severity}]}`. Nothing is applied. The offending value is never in an issue |
| `PUT /api/v1/config/sections/{section}` | Body: the section object; **`If-Match: "<revision>"` required**. Validates the whole candidate document, writes it atomically and answers `{revision, changedSections, restartPending, warnings}` with the new `ETag`. A section absent from the body takes its defaults |
| `GET /api/v1/system/restart` | `{available}`: whether the platform can restart the application |
| `POST /api/v1/system/restart` | Body `{"confirm": true}`; `202 {"restarting": true}` |

Errors: unknown section `404 api.not_found`; body that is not an object `400 api.malformed_body`; missing
`If-Match` `428 api.precondition_required`; unreadable `If-Match` `400`; stale revision `409
config.stale_revision`; invalid document `400 config.validation_failed` with one `fields` entry per
problem (`field`, `code`, safe English `message`); file changed outside the application `409
config.external_change`; write failure `500` with the generic message. Restart: no restart control `422
api.restart_unsupported`; no confirmation `400 api.malformed_body`.

**Restart.** The composition root gives a `RestartControl` only when something outside the process (a
service manager) brings it back. None is integrated yet (packaging, milestone 10), so today
`GET /api/v1/system/restart` answers `available: false`, the action is `unsupported` and the interface says
to restart from the service manager. The mechanism is tested with a fake control.

### Satellites

Task 165. Source: the `SatelliteManager` of [swr-satellite.md](swr-satellite.md), given to the context with
`ApiContext::with_satellites`; the resources also need the configuration services (the selection is saved
through the configuration manager), and without either of them answer `501 api.not_implemented`. Public at
this stage like every endpoint.

| Resource | Meaning |
|---|---|
| `GET /api/v1/satellites` | `revision` (also the `ETag`, to send with a selection), `profiles` (each: `profile` as verified with sources and dates, `effectiveTransmissions` with the override identified, `suggested`, `selectedBy`), `skipped` (profile files not accepted: `origin`, `reasons`), `ignoredOverrides` (`key`, `reason`), `selections` (per pipeline: `pipelineId`, `profileId`, `source` `configured`/`suggested`/`none`, `status`, `staleProfileId`) and `suggestion`. An empty `profiles` is the honest state of a build with no verified profile |
| `GET /api/v1/satellites/{id}` | One profile view, as in the list. Unknown identifier: `404 satellite.unknown_profile` |
| `PUT /api/v1/satellites/selection/{pipeline}` | Body `{"profileId": "<id>"}`; **`If-Match: "<revision>"` required**, the revision of the configuration. Saves `satellites.selection` through `ConfigManager::apply_document` (the same validation, atomic write and conflict rules as `PUT /config/sections/{section}`) and answers `{revision, selection, status, notTransmitting, warnings}` with the new `ETag`. A satellite that is not transmitting can be selected: `notTransmitting` is `true` |

Errors: unknown profile `404 satellite.unknown_profile`; invalid pipeline or profile identifier `400
satellite.invalid_identifier`; missing `If-Match` `428 api.precondition_required`; stale revision `409
config.stale_revision`; body without `profileId` `400 api.malformed_body`. Samples shared with the
frontend tests: `tests/data/api/satellites-list.json`, `satellite-detail.json`, `satellite-selected.json`
(contract tests in `tests/satellites.rs`).

### Plugins

Task 164. Read-only. Source: the `PluginRegistry` of [swr-plugin.md](swr-plugin.md#registry), built at
startup by the composition root and given to the context with `ApiContext::with_plugins`; without it the
resources answer `501 api.not_implemented`. The JSON is built in `src/plugins.rs` (`swr-plugin` knows no
JSON). Nothing installs, removes or loads a plugin. Public at this stage like every endpoint.

| Resource | Meaning |
|---|---|
| `GET /api/v1/plugins` | `contract` (the plugin contract of this build, `major.minor`) and `plugins`, every registered plugin, valid or not, in registration order: `position`, `id`, `name`, `protocol`, `version` (what the plugin declares, `null` when missing or refused), `state` (`available`, `running`, `error`, `unsupported`) and `reasons` (`code`, `field`, `message`). An empty `plugins` is the honest state of a build with no plugin |
| `GET /api/v1/plugins/{id}` | The summary above and `metadata`: the 13 fields (`id`, `name`, `version`, `description`, `protocol`, `supportedSatellites`, `capabilities`, `hardwareRequirements` `{minSampleRate, minBandwidthHz, platforms}`, `configurationParameters` `[{key, kind: {type, …limits}, unit, default, descriptionKey, live}]`, `availablePipelines` `[{id, name, version, contractVersion, stages: [{id, kind, inputs, outputs, parameters}], links: [{from, to, capacityClass, capacityFixed}]}]`, `outputFormats`, `dependencies` `[{plugin, minVersion}]`, `compatibility` `{pluginContract, pipelineContract, stageContract, validatedPlatforms}`); `null` when the metadata itself was refused |

**Stage parameters (task 207).** Each stage of `availablePipelines` carries `parameters`: the descriptors of what an
instance of that stage accepts (`key`, `kind`, `unit`, `default`, `descriptionKey`, `live`, the shape of
`configurationParameters`), read from the stage factory of its `kind` that the instance manager holds. A stage that
takes no parameter has `[]`; `null` means the application has no stage factory of that kind (or no instance manager),
so the parameters are not known and the interface does not guess them. The field is additive in `plugin-detail.json`
(plugin contract unchanged); the instance editor of the Configuration page renders its parameter form from it before
any instance exists, with the same descriptors `GET /api/v1/pipelines/{name}` shows for a built one.

Errors: an identifier that is not lowercase letters, digits and hyphens `400 plugin.invalid_identifier`
(checked before the lookup); no plugin with that identifier `404 plugin.unknown_plugin`. The reason texts
are written by the binary (field names and identifiers). Samples shared with the frontend tests, built from
the test-only plugin: `tests/data/api/plugins-list.json`, `plugin-detail.json` (contract tests in
`tests/plugins.rs`: list with states and reasons, the 13 fields, a refused plugin, unknown and malformed
identifiers, the empty registry, no registry).

### Pipelines

Task 074. Source: the `InstanceManager` of [swr-pipeline.md](swr-pipeline.md#instances), given to the context with
`ApiContext::with_pipelines`; without it the resources answer `501 api.not_implemented`. The JSON is built in
`src/pipelines.rs` (`swr-pipeline` knows no JSON). A command waits for the supervisor of the pipeline, so it runs
in the blocking pool. Public at this stage like every endpoint.

| Resource | Answer |
|---|---|
| `GET /api/v1/pipelines` | `instances`, sorted by name: `name`, `plugin`, `pipeline`, `source`, `satellite`, `autostart`, `state` (`name`, `reason` `{code, key, stage, attempt}` or `null`, `since`), `lastError` (`code`, `message`, `time`, or `null`) and `restartNeeded` (task 232, additive to `v1`: `true` when the saved definition differs from the one in effect, or the instance is no longer saved, and applies when it stops or restarts; [swr-pipeline.md](swr-pipeline.md#applying-a-saved-list)). Empty when none is configured. The list follows each save of `pipelines.instances` without a restart |
| `GET /api/v1/pipelines/{name}` | The summary and `stages` (`id`, `kind`, `name`, `version` (`null` until the instance was built), `state`, `parameters` with `key`, `kind`, `unit`, `default`, `descriptionKey`, `live` and the current `value`) and `history` (the state transitions of the run, oldest first: `sequence`, `stage`, `previous`, `next`, `reason`, `time`) |
| `POST /api/v1/pipelines/{name}/start`, `/stop`, `/restart` | The detail after the command. Start of a running instance and stop of a stopped one are successes |
| `PUT /api/v1/pipelines/{name}/parameters` | Body `{"changes": [{"stage", "key", "value"}]}` (1 to 64): the detail after the change. A whole number is accepted for a real parameter |

Errors: `404 pipeline.unknown_instance` (also a name longer than 64 characters), `400 pipeline.instance_invalid`,
`503 pipeline.source_not_ready`, `409 pipeline.source_in_use` (the message names the instance that holds the
source), `409 pipeline.restart_required`, the value errors `400 pipeline.parameter_range`, `pipeline.parameter_type`,
`pipeline.parameter_choice`, `pipeline.parameter_text`, `pipeline.unknown_parameter`, `404 pipeline.unknown_stage`,
`500 pipeline.parameters_not_saved`, the build and start errors of the engine, and `400 api.malformed_body` for a
body that is not the one above.

**Channel `pipelines.state`.** Data: the same JSON as `GET /api/v1/pipelines`. Drop policy `Latest` with a
message on subscription; published after each change of an instance and each state transition of a pipeline,
at most once per interface update interval. Samples shared with the frontend tests (times normalized):
`tests/data/api/pipelines-list.json`, `pipeline-detail.json` (contract tests in `tests/pipelines.rs` and the
channel test in `src/pipelines.rs`).

### SDR devices

Task 204. Source: the `ConnectionManager` of [swr-device.md](swr-device.md) (which holds the device manager),
given to the context with `ApiContext::with_sdr(SdrServices::new(connections))`; without it every resource answers
`501 api.not_implemented`. The JSON is built in `src/sdr/` (`swr-device` and `swr-sdr-hal` know no JSON). The
resources read the list the device manager keeps as a snapshot and its worker queues; anything that can wait for a
driver or a device runs in the blocking pool, and nothing here runs on an acquisition thread or opens a device that
is in use ([data-flow.md](../architecture/data-flow.md)). The commands (connect, disconnect, configure) are task 159,
which builds on these resources. Contract version: `/api/v1`; this task only adds resources and a channel.

| Resource | Answer |
|---|---|
| `GET /api/v1/sdr/devices` | `revision`, `lastScan`, `scanIntervalSeconds` and `devices`: the detected devices in the order of the device manager, then the configured devices that are not detected. Each: `id`, `driver`, `manufacturer`, `model`, `serial` (masked, below), `firmware` (always `null`: no driver reports one yet), `simulated`, `stableIdentifier`, `detected`, `configured` (the device has an entry in `sdr.devices`), `availability` and `capabilities` (`live`, `lastKnown` or `unknown`). Also `drivers`: `id`, `state`, `reason`, `devices` and `scanPostponed` for every known driver |
| `GET /api/v1/sdr/devices/{id}/capabilities` | `device`, `source` (`live`: read now from the open device; `lastKnown`: read earlier since the application started; `unknown`), `observedAt` and `capabilities`, which is `null` for `unknown`: nothing is guessed from the model. Never opens a device |
| `POST /api/v1/sdr/devices/{id}/probe` | Reads the capabilities of a detected device that nobody owns by opening it briefly ([probe](swr-device.md#capability-cache-and-probe)); answers as the capability resource, with `source: "probed"`. A device that is already open answers from the open device (`live`) and stays connected |
| `POST /api/v1/sdr/devices/rescan` | Scans now and answers with the list after it plus `scan`: `added`, `removed`, `changed` and `postponedDrivers` (drivers whose scan was postponed because one of their units streams: their devices are shown as last seen) |

`availability`: `state` is `free` (listed, nobody owns it), `owned` (connecting, connected, streaming or being
reconnected), `error` (the last open failed, or the unit was lost: `reason` has the driver's code) or `disconnected`
(configured, not detected: `manufacturer`, `model` and `lifecycle` are `null`, the station keeps no description of a
unit it does not see). `lifecycle` and `standardState` are those of the device manager; `owner` is
`{"pipeline": "<instance name>"}` when a pipeline instance that is initializing, running or in warning reads the
device, otherwise `null`.

`capabilities` is the contract of the driver as JSON: `revision`; `frequencies`, `sampleRates` and `bandwidths`
(`null`: not settable) as accepted-values sets `{"kind": "list", "values": [...]}` or `{"kind": "ranges", "ranges":
[{"min", "max", "step"}]}` in hertz or samples per second (`step` is `null` for a continuous range); `gain` with `stages`
(`name` and `scale`: `{"kind": "decibels", "values": <set in dB>}` or `{"kind": "index", "max"}`), `overall` (a set in
dB, or `null`) and `presets` (`name`, `maxIndex`); `agcModes` (empty: no AGC); `biasTee` (`supported`, `readback`,
`voltageMv`, `maxCurrentMa`, `limitations`: as the driver declares them, `null` when it does not); `temperatureSensor`;
`formats` (`format`, `resolutionBits`); `streamingChanges` (which settings the unit accepts while streaming) and
`deviceSettings` (`key`, `label`, `kind` (`bool`, `integer`, `float` or `choice`), `min`, `max`, `step`, `choices`,
`default`).

**Serial numbers.** `serial` shows at most the last four characters and never more than half of the serial, the rest
replaced by `*` (`****************4567`). The identifier `id` still carries the whole serial (`<driver>:sn:<serial>`):
it is the key of the device's entry in the configuration and the path segment of the resources, so the masking covers
the serial as displayed, not the identifier. Control HW-2 of the [security baseline](../security/baseline.md#hardware).

**Rescan.** One at a time and not more often than every `DEFAULT_MIN_RESCAN_INTERVAL` (2 s, from the end of the last
one): `409 api.rescan_in_progress` while another runs, `429 api.rescan_rate_limited` with the `Retry-After` header
within the interval. The periodic discovery of the device manager (`sdr.scanIntervalSeconds`, default 3 s) is separate
and is not limited. A rescan opens no device and never disturbs a reception: the device manager keeps the entry of an
open device as it is and postpones the scan of a driver whose enumeration is not safe while one of its units streams
([swr-device.md](swr-device.md#no-disturbance-of-reception)).

Errors: `404 device.not_listed` (an identifier that is not well formed, or a device that is neither detected nor
configured; for the probe, one that is not detected), and the device's own for the probe: `sdr.device_busy`,
`sdr.permission_denied`, `409 device.limit_reached` (the probe holds one of the `sdr.maxConnectedDevices` places while
it lasts), `device.not_responding`.

**Channel `sdr.devices`.** Data: `event` (`devicesChanged`), `detected` and `removed` (the identifiers that entered and
left the list since the previous message) and the same JSON as `GET /api/v1/sdr/devices`. Drop policy `Latest` with a
message on subscription; published after each change of the device list, of the state of a device and of the pipeline
that owns one, at most once per interface update interval. The whole list is authoritative: a client that missed a
message still has the right list.

### Recordings

IQ recordings (task 064, [swr-dsp](swr-dsp.md#iq-recording)); `501 api.not_implemented` until the
composition root injects them (`ApiContext::with_recordings`). Start and stop run in the blocking pool.

| Endpoint | Meaning |
|---|---|
| `GET /api/v1/recordings` | `{recordings: [...], maxSizeMib, maxDurationSeconds, minFreeMib}`: every recording, newest first, each `{id, device, state, started, datatype, sampleRate, samples, bytes, losses, stopReason}`, and the default limits |
| `POST /api/v1/recordings` | Body `{"device": "<device id>", "maxSizeMib"?: n, "maxDurationSeconds"?: n}` (unknown fields refused): `201` with the recording. Errors: the device's own (`device.not_connected`, …), `409 dsp.recording_busy`, `dsp.recording_limit`, `dsp.recording_low_space`, `400 dsp.recording_invalid_limit` |
| `POST /api/v1/recordings/{id}/stop` | The recording, finalized; `404 dsp.recording_not_found`; `503 dsp.recording_stop_timeout` when the writer did not finish within 10 s (the recording completes in the background and is listed afterwards; no summary is invented) |

### `GET /api/v1/system/platform`

Task 153. The platform detected at startup, the selected performance profile with the overrides in
effect, and the degradation contract; read-only, from the values detected once at startup. Public.
Response `200`:

| Field | Type | Meaning |
|---|---|---|
| `description.os` | object | `family` (`linux`, `windows`, `other`), `name` and `version` (text or `null`) |
| `description.architecture` | text | Architecture of the binary |
| `description.hardwareModel` | text or `null` | Model as the platform reports it |
| `description.board` | text | `raspberry_pi_3`, `raspberry_pi_4`, `raspberry_pi_5`, `other`, `unknown` |
| `description.logicalCores`, `description.physicalCores` | integer or `null` | Core counts |
| `description.totalMemoryBytes` | integer or `null` | Installed memory |
| `description.simd` | array of texts | Detected sets: `neon`, `sse4.2`, `avx2`, `avx512f` |
| `description.dataStorageClass` | text | Storage of the data directory: `sd_card`, `usb`, `ssd`, `hdd`, `unknown` |
| `profile.id`, `profile.name` | text | `raspberry_pi_3`… and its display name |
| `profile.selectionReason` | text | `board`, `operating_system`, `unknown_arm64_board`, `unsupported_platform` |
| `profile.fallback` | boolean | The conservative fallback was selected |
| `profile.parameters` | array | One object per parameter, in catalog order: `key`, `kind` (`number` or `flag`), `unit`, `value` (effective), `profileValue`, `minimum` and `maximum` (hard limits, `null` for flags), `powerOfTwo`, `overridden`, `estimate` |
| `profile.overrides` | array | `{key, value, profileValue}` for each override in effect |
| `degradation.priorities` | array of texts | The six priorities, preserved longest first |
| `degradation.hysteresisPercent` | integer | Points below a threshold before a level is left |
| `degradation.levels` | array | `{level, fromLoadPercent, treatments: [{priority, treatment}]}` per level |

Flag values are booleans, number values integers. Samples shared with the frontend:
`tests/data/api/system-platform.json` (Raspberry Pi 4 with two overrides) and
`system-platform-fallback.json` (unknown ARM64 platform, every measured value `null`). The current
degradation level is not reported: no load signal exists before task 031.

### Monitoring

Task 031. Source of the data: the `Monitor` of [swr-monitor.md](swr-monitor.md), given to the context
with `ApiContext::with_monitor`; handlers read memory only. Public, like every endpoint at this stage.

`GET /api/v1/monitor/snapshot` answers `200` with the latest value of every measurement (also the
data of the `monitor.snapshot` channel):

| Field | Type | Meaning |
|---|---|---|
| `sequence` | integer | Increases with every sample taken by any group |
| `time` | text | RFC 3339 UTC, milliseconds |
| `degradationLevel` | text | `normal`, `elevated`, `high`, `critical` |
| `measurements` | array | In registration order, below |

| Measurement field | Type | Meaning |
|---|---|---|
| `name` | text | `<group>.<subject>`, a stable name |
| `unit` | text | `s`, `bytes`, `percent`, `celsius`, `count`, `text` |
| `value` | number, text or `null` | `null` exactly when `provenance` is `unavailable` (never zero) |
| `provenance` | text | `measured`, `calculated`, `estimate`, `unavailable` |
| `sampledAt` | text or `null` | RFC 3339 UTC; `null` before the first sample |
| `thresholds` | object or `null` | `{warning, error}`: values from which the interface marks a warning and an error, from the performance profile; `null` when the measurement has none |

`GET /api/v1/monitor/history/{name}` answers `200` with `name`, `unit`, `capacity` (0 for a measurement
without history) and `points`: `{time, value}` oldest first, `value` `null` for a moment the measurement
was unavailable. An unknown name answers `404 monitor.unknown_measurement`. Samples:
`tests/data/api/monitor-snapshot.json` and `monitor-history.json` (times normalized), read by the
frontend tests.

**Channel `monitor.snapshot`.** The task text calls it the `monitor` topic; channel names need two
segments ([api-conventions.md](../architecture/api-conventions.md#channels)), so the name is
`monitor.snapshot`. Data: the snapshot above. Drop policy `Latest` with a snapshot on subscription. The
publisher (`src/ws/monitor.rs`) publishes once at start and then after the monitor takes a sample, at
most once per `interfaceUpdateIntervalMs` of the profile (250 ms or more): samples within the gap
coalesce into one message, so the rate does not grow with the number of sources. A slow client has at
most one pending `monitor.snapshot` message and receives the newest.

## WebSocket

Task 025. Message format and close codes: [api-conventions.md](../architecture/api-conventions.md#websocket).
The code is in `src/ws/`; it is the only place that knows the protocol. Producers know only the event
bus ([swr-core.md](swr-core.md#event-bus)); the hub forwards.

### Endpoint

`GET /api/v1/ws` (upgrade), on the listener of the REST API. It goes through the same layers: the
`Host` check, the header size limit and, for the handshake, the `Origin` check (an `Origin` with the
`http` scheme and an allowed host is **required**; otherwise `403 api.origin_not_allowed`). Refusals
before the upgrade use the error format of the REST API:

| Situation | Status | Code |
|---|---|---|
| Not a valid upgrade request (no `Upgrade`, wrong version, no key…) | 400 | `api.ws_handshake_invalid` |
| `Origin` missing or not allowed | 403 | `api.origin_not_allowed` |
| `Host` not allowed | 421 | `api.host_not_allowed` |
| Connection limit reached, or the application is stopping | 503 | `api.ws_connection_limit` |

The handshake has one place for the authentication step (`authorize_handshake` in `src/ws/mod.rs`):
task 120 validates the session there, before the upgrade, and answers 401/403 without any change to
the message protocol. Until then the endpoint is public, like every endpoint.

### Messages

JSON text frames, an object with `type`. Client to server: `subscribe` and `unsubscribe` (fields
`id`, `channel`, optional `params`). Server to client: `subscribed`, `unsubscribed`, `event` and
`error`. The tables of the conventions apply; decisions where they left a detail open:

- `id` is a text of 1 to 64 characters without control characters; the answer repeats it. Unknown
  fields in a request are ignored.
- `params` must be an object when present. No channel of this version takes parameters, so a non-empty
  `params` is refused as an invalid field.
- Every valid request gets exactly one answer: `subscribed`/`unsubscribed`, or `error` with the same
  `id`. An `error` for a message with no usable `id` carries `"id": null`. The `error` object is the
  one of the REST API (`code`, `class`, `message`, `requestId`, `fields` for invalid fields);
  `requestId` is the request identifier of the handshake of the connection, which is also in the log.
- Binary frames from the client are refused with `api.ws_binary_not_supported`.
- Samples: `tests/data/api/ws-*.json`, verified by the backend and read by the frontend tests.

### Channels

Names: `<area>.<subject>[.<more>]`, two to five segments of lowercase letters, digits, `-` and `_`
(at most 32 characters per segment, 64 in all). A subscription to a name the server does not offer is
refused (`api.ws_unknown_channel`). Channel names are a stable contract.

| Channel | Data | Rate | Drop policy |
|---|---|---|---|
| `monitor.snapshot` | The monitoring snapshot ([Monitoring](#monitoring)) | After each sample of the monitor, at most one per `interfaceUpdateIntervalMs` | `Latest`, snapshot on subscription |
| `pipelines.state` | The pipeline instances ([Pipelines](#pipelines)) | After each change of an instance and each state transition, at most one per `interfaceUpdateIntervalMs` | `Latest`, snapshot on subscription |
| `sdr.devices` | `{"event": "devicesChanged", "detected", "removed", ...}` and the device list ([SDR devices](#sdr-devices)) | After each change of the list, of a device state or of the owning pipeline, at most one per `interfaceUpdateIntervalMs` | `Latest`, snapshot on subscription |
| `system.status` | `{"state": {"state", "reason", "since"}, "uptimeSeconds"}`: the standard state of the system (the same object as `state` of `GET /api/v1/system/info`) and the uptime, from the same source | On every change of the state (at most one per `interfaceUpdateIntervalMs` of the profile, 250 ms or more, so at most 4 per second) and every 5 s otherwise (`status_interval`) | `Latest`, snapshot on subscription |

Measured values only: no demonstration or random data.

### Delivery and drop policy

```
producer → EventBus (swr-core) → hub task → queue of client A → connection A → socket A
                                          → queue of client B → connection B → socket B
```

- Producers publish to the event bus and never wait. The hub is its subscriber (queue of 256 events).
  It pushes each event into the queue of every client subscribed to the channel; pushing never blocks.
- Each client has **one outgoing queue** of `wsClientQueueCapacity` messages from the performance
  profile (64; 32 on the Raspberry Pi 3 profile). When it is full the update is dropped for that
  client alone and counted. The connection task writes from the queue; a client that stops reading
  fills only its own queue.
- The policy belongs to the channel:
  - `Latest` (state-like channels such as `system.status`): the newest value **replaces** the value of
    the same channel the client has not received yet, so a client that catches up sees the current state,
    and the queue holds at most one message per channel. On subscription the client first receives the
    last published value (the snapshot).
  - `DropOldest` (stream-like channels such as the logs of task 156): messages wait in order; when the
    queue is full the oldest message of that client is dropped. No snapshot.
- `seq` is assigned when a message is written, so it increases by one with no gap; `dropped` counts the
  updates of the channel this client lost since its previous message of the channel (replaced, or
  displaced from a full queue). A message queued for a channel is discarded when the client
  unsubscribes.
- A write that does not complete within the write timeout (30 s) closes the connection: the client
  does not read. Until then it costs its queue and nothing else.
- Memory is bounded: the bus queue, the 64-message queue per client, one counter pair per subscribed
  channel (at most 32), and the transport buffers (the write buffer is limited to 1 MiB).

### Limits

Defined in one place, `WsLimits` inside `ApiLimits` (`src/limits.rs`), with the values below; task 027
makes them configurable.

| Limit | Value | Effect when exceeded |
|---|---|---|
| Incoming message and frame | 16 KiB | Close with 1009 (the transport refuses it before reading the payload) |
| Simultaneous connections | 16 | Handshake refused with 503 `api.ws_connection_limit` |
| Subscriptions per client | 32 | `error` `api.ws_subscription_limit`; the connection stays |
| Outgoing queue per client | Profile `wsClientQueueCapacity` (64; 32 on the Raspberry Pi 3), set by `ApiLimits::for_profile` | Drop per the policy of the channel |
| Queue between bus and hub | 256 events | Oldest events dropped and counted |
| Invalid messages | 5 within 60 s | `error` `api.ws_too_many_violations`, then close with 1008 |
| Ping interval / silence timeout | 20 s / 60 s | Connection dropped when no frame of any kind arrives for 60 s |
| Write of one frame | 30 s | Connection dropped (the client does not read) |
| Wait for the client's close frame | 2 s | The connection is dropped. When the read fails after our close frame (input refused unread, as for a message over the limit), the socket is still held until this timeout: dropping it with unread input resets the connection, and on Windows the reset discards the close frame before the client reads it (task 201) |
| Wait for the clients at shutdown | 5 s | The connections are dropped; a warning is logged |
| Period of `system.status` | 5 s | — |

An *invalid message* is a message that is not a valid request: not JSON or not an object, a missing or
bad field, an unknown `type`, an unknown or malformed channel, or a binary frame. A valid request that
cannot be honored (limit, already subscribed, not subscribed) is answered with its error and does not
count.

### Disconnection and shutdown

- Any end of a connection (close frame, reset, timeout, error) releases its subscriptions and its queue:
  the connection task owns the client, and the client removes itself from the hub when it drops.
- The server pings every 20 s; any frame from the client (a pong included) shows that it is alive.
- On shutdown the new handshakes are refused (503), every connection receives a close frame with 1001
  and is given 2 s to answer, and `stop` waits (at most 5 s) until every client is gone. Upgraded
  connections are not tracked by the HTTP server, so the hub does the waiting. The WebSocket clients are
  closed before the reception modules stop ([threading.md](../architecture/threading.md#shutdown-order)).

### Counters

`ApiContext::hub().stats()` returns `WsStats` for the monitoring module (task 031): `clients_connected`
(gauge), `connections_accepted`, `connections_refused`, `messages_sent`, `invalid_messages` and the
updates dropped per reason: `dropped_queue_full`, `dropped_replaced`, `dropped_bus_overflow`.

### Log

Category `Network`: connection limit refusals (`information`), the opening and closing of a connection
with the reason and duration (`debug`). Category `Security`: a connection closed for repeated invalid
messages (`warning`). Messages and their data are never logged.

## Web interface

The files of `frontend/dist/` are embedded in the binary at build time (`rust-embed`, with
`debug-embed` so that development and release builds behave alike). Build steps:
[build.md](../development/build.md#frontend-embedded-in-the-binary).

- Files are found by **exact name** in the embedded set. A request path is percent-decoded and then
  refused with `400` if it has an empty, `.` or `..` segment, a backslash or a NUL, or is not UTF-8
  (so `/../x`, `/%2e%2e/x`, `/..%2fx` are rejected). No part of a path is ever joined to a file system
  path.
- Cache: files under `assets/` have a content hash in the name and are `public, max-age=31536000,
  immutable`; the entry page and every other file are `no-cache`.
- Content types come from the file extension; `text/*` gets `charset=utf-8`.
- A path without a file extension that is not a file is a client route and answers the entry page
  (`200`) so a deep link loads. A missing path with an extension answers `404`. API paths never fall
  back to the entry page.
- Only `GET` and `HEAD`; other methods answer `405`.
- Without the frontend in the build (a development build only) the root answers `503` with a plain-text
  explanation of how to build it; no page is faked. A release build without the frontend does not
  compile.
- The security headers include a content security policy that allows only same-origin resources, so the
  frontend build does not inline assets as `data:` URIs (`build.assetsInlineLimit: 0`).

## Errors

Error type `ApiError` (`src/error.rs`), convertible into `swr_core::Error`. Protocol-level statuses are
fixed by the conventions; `ApiError::status()` is their single source.

| Code | Class | Status | Meaning |
|---|---|---|---|
| `api.not_implemented` | `not_implemented` | 501 | The module does not exist yet in this version |
| `api.not_found` | `not_found` | 404 | Unknown API path |
| `api.method_not_allowed` | `invalid_input` | 405 | Method not supported by the resource |
| `api.request_timeout` | `temporarily_unavailable` | 408 | The request exceeded the duration limit |
| `api.body_too_large` | `resource_limit_exceeded` | 413 | Body over the limit |
| `api.unsupported_media_type` | `invalid_input` | 415 | Body is not `application/json` |
| `api.malformed_body` | `invalid_input` | 400 | Body (or a header such as `Content-Length`) not valid |
| `api.precondition_required` | `invalid_input` | 428 | Missing `If-Match` (used by the configuration endpoints) |
| `api.restart_unsupported` | `unsupported` | 422 | This installation cannot restart the application |
| `api.host_not_allowed` | `invalid_input` | 421 | `Host` not in the allow-list |
| `api.origin_not_allowed` | `not_permitted` | 403 | `Origin` missing or not in the allow-list |
| `api.headers_too_large` | `resource_limit_exceeded` | 431 | Request target and headers over the limit |
| `api.rescan_in_progress` | `conflict` | 409 | A device rescan was asked while another one runs |
| `api.rescan_rate_limited` | `resource_limit_exceeded` | 429 | A device rescan was asked within the shortest interval after the last one (`Retry-After`) |
| `api.internal_error` | `internal` | 500 | Unexpected failure while serving a request |
| `api.listen_address_refused` | `invalid_input` | — | Startup: non-loopback address without the opt-in (exit code 3) |
| `api.ws_handshake_invalid` | `invalid_input` | 400 | The request to `/api/v1/ws` is not a valid WebSocket upgrade |
| `api.ws_connection_limit` | `temporarily_unavailable` | 503 | Connection limit reached, or the application is stopping |
| `api.ws_malformed_message` | `invalid_input` | — | WebSocket message not a valid request; `fields` lists the problems |
| `api.ws_unknown_type` | `invalid_input` | — | WebSocket message with an unknown `type` |
| `api.ws_unknown_channel` | `not_found` | — | No channel with this name |
| `api.ws_binary_not_supported` | `invalid_input` | — | Binary frame from a client |
| `api.ws_subscription_limit` | `resource_limit_exceeded` | — | The client has as many subscriptions as allowed |
| `api.ws_already_subscribed` | `conflict` | — | Already subscribed to the channel |
| `api.ws_not_subscribed` | `not_found` | — | Not subscribed to the channel |
| `api.ws_message_too_big` | `resource_limit_exceeded` | — | Incoming message over the limit (the connection closes with 1009) |
| `api.ws_too_many_violations` | `resource_limit_exceeded` | — | Repeated invalid messages (the connection closes with 1008) |
| `api.ws_field_required`, `api.ws_field_invalid` | — | — | Codes of the field problems in `fields` of `api.ws_malformed_message` |
| `satellite.unknown_profile`, `satellite.invalid_identifier` | `not_found`, `invalid_input` | 404, 400 | Codes of the satellite resources, owned by `swr-satellite` |
| `plugin.unknown_plugin`, `plugin.invalid_identifier` | `not_found`, `invalid_input` | 404, 400 | Codes of the plugin resources, owned by `swr-plugin` |
| `device.not_listed`, `device.limit_reached`, `device.not_responding` and the `sdr.*` codes of the drivers | `not_found`, `conflict` and the class of each | 404, 409 and the class table | Codes of the SDR resources, owned by `swr-device` and `swr-sdr-hal` |

Codes without a status are sent in `error` messages of the WebSocket, not in HTTP responses.

## Tests

`cargo test -p swr-api`:

- **Contract** (`tests/contract.rs`, router driven in-process): prefix and version; system information
  fields and types; absent values as `null`; the platform endpoint (description, every profile
  parameter inside its limits, overrides, degradation table, fallback with `null` values, `GET` only); each protocol error (404, 405, 413, 415, 421, 431, 403,
  400) in the error format; request identifier in header and body; `Host` and `Origin` rules; security
  headers on every kind of response and no CORS header; static serving (entry page, content types,
  cache headers, client routes, API paths not falling back, plain and encoded traversal). It verifies
  the samples in `tests/data/api/`; `SWR_UPDATE_SAMPLES=1` rewrites them.
- **Unit and socket tests** (`src/tests.rs` and per-module tests): every error class to its status and
  body; an injected internal error returns the generic message with no detail; JSON body reading,
  malformed and oversized bodies; request duration limit; listen rules; one test over a real loopback
  socket on a free port; graceful stop with a request in flight; busy port; a client outside the
  allowed networks has its connection closed.
- **WebSocket** (`tests/websocket.rs`, real loopback connections with a WebSocket client and raw TCP
  clients): subscribe, receive the snapshot and the periodic and on-change `system.status`, unsubscribe;
  only the subscribed channels arrive; unknown channel, malformed and binary messages get the error and
  the connection stays; repeated violations close with 1008 and valid refused requests do not count;
  a message over 16 KiB closes with 1009 and one just under it is accepted; the connection limit refuses
  at the handshake and frees a place when a client leaves; the subscription limit; `Origin`, `Host` and
  non-upgrade handshakes; a client that stops reading does not delay another client, its updates are
  dropped and counted and it is closed by the write timeout; an abrupt close releases the client; the
  keep-alive timeout closes a silent connection while a client that answers stays; shutdown closes every
  client with 1001 and does not wait forever for one that ignores the close; a state-like channel gives
  a slow client the newest value; the messages match the shared samples.
- **Units** of the WebSocket (`src/ws/`): validation of every field, sizes and nesting; channel names;
  the queue (order, `Latest` replacement, `DropOldest` displacement, capacity never exceeded, counters,
  `dropped` reported once, a push before the wait is not lost); the hub (routing, snapshot, limits,
  release on drop, bus overflow, single start, no admission after shutdown); the violation window.
- **Monitoring** (`tests/monitor.rs`): snapshot fields, types and provenance; the shared samples;
  every value unavailable before the first sample; history order and capacity; a measurement without
  history; 404 for an unknown name in the error format; `GET` only; a real WebSocket client that does
  not read while 200 samples are taken receives far fewer than 200 messages and the newest value.
- **Configuration** (`tests/config.rs`): read with revision, `ETag` and pending restart; schema with the 13
  sections and the metadata; dry run by field (nothing applied); unknown section and non-object body; save
  with the current `ETag` and the new one returned; a change that needs a restart names the option; an
  invalid section refused with field messages, the value not echoed and nothing saved; missing `If-Match`
  (428), stale (409) and unreadable; an unchanged section keeps the revision; a saved value survives a
  restart (the file is opened again); not implemented without a manager; secret masking; the restart
  unsupported, needing the confirmation and asking the platform.
- **SDR devices** (`tests/sdr.rs`, simulated driver, no hardware): `501` without the services; a detected device free with the serial masked; a configured device that is not detected as `disconnected`; an owned device and a failed open with the driver's reason; capabilities `unknown` until read and never opening the device; the probe for the `Full` and `Minimal` profiles (different capabilities, Bias-T supported or not) releasing the device and then served as `lastKnown`; an open device answering `live` and never probed; `404` for an unknown or malformed identifier; the last known capabilities of an absent device; a probe with no place free refused; a rescan that finds a plugged device and forgets a removed one; the rate limit with `Retry-After`; concurrent rescans one at a time; ten rescans during a stream with no sample lost and no discontinuity; the `sdr.devices` channel on plug, removal and state changes over a real WebSocket. Units in `src/sdr/` (serial masking, owner, rescan guard).
- **Parser fuzzing** (`tests/parser_fuzz.rs`): 60 000 random and mutated inputs and hostile structures
  from a fixed seed in the normal test run, plus the libFuzzer target
  `fuzz/fuzz_targets/ws_client_message.rs` ([testing.md](../development/testing.md#rust-test-conventions)).
- Process level (`crates/app/tests/process.rs`): the binary serves the API on the configured port and
  releases it on stop, refuses a non-loopback address (exit 3), fails on a busy port (exit 4) and starts
  in `Warning` with the opt-in.

No test needs hardware. The hardware model on a Raspberry Pi is verified manually when one is
available; until then: **Requires real hardware**.
