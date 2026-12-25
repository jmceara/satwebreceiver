# REST review

Task 119. The review of every REST endpoint of the router against the REST items of the
[security baseline](baseline.md): validated and bounded input, request size and time limits, method and content type,
security headers, cross-origin and cross-site protection, safe errors, authorization and sensitive data. The table at
the end lists **every route of the registry** (`api_routes()`); the test
`the_review_sheet_covers_every_route` fails when a route is added without a row here. Permissions:
[authorization.md](authorization.md#routes). Headers and origins: [network-security.md](network-security.md).

## Controls applied to every route

The router applies them as layers, so a new endpoint is protected without opting in
([swr-api](../modules/swr-api.md#request-pipeline)):

| Control | Where | Rule |
|---|---|---|
| Request line and headers | `guard` | At most 16 KiB together (`431 api.headers_too_large`); the query string at most 4 KiB (`414 api.query_too_long`) |
| `Host` and `Origin` | `guard` | `Host` in the allow-list (`421`); `POST`, `PUT`, `PATCH`, `DELETE` and the WebSocket handshake need an allowed `Origin` (`403 api.origin_not_allowed`) |
| Body size | `guard`, `DefaultBodyLimit`, `JsonBody` | 64 KiB by default (`413 api.body_too_large`), checked on `Content-Length` before reading and while reading a chunked body |
| Content type | `guard` | A `POST`, `PUT`, `PATCH` or `DELETE` with a body needs `application/json` (optionally `charset=utf-8`), else `415`: a cross-site form or simple request can never carry one |
| Methods | routing | Only the declared methods (`405 api.method_not_allowed` with `Allow`); `HEAD` answers as `GET`; no state change on `GET` |
| Time | `envelope` | 30 s per request, body reading included (`408 api.request_timeout`) |
| Authorization | `enforce` | Deny by default: every route declares its access ([authorization.md](authorization.md)) |
| Security headers | `envelope` | On every response, errors and interface files included ([network-security.md](network-security.md#security-headers)) |
| CORS | — | No `Access-Control-Allow-*` header is ever sent; a cross-origin read with credentials is refused by the browser, a cross-origin write by the `Origin` check |
| Cross-site writes | cookie + `guard` | `SameSite=Strict` session cookie, `Origin` check, JSON content type ([authentication.md](authentication.md#sessions)) |
| Errors | `envelope` | One mapping: stable `code`, `class`, safe `message`, `requestId` (also in `X-Request-Id`); the detail goes to the log with the same identifier ([swr-api](../modules/swr-api.md#error-mapping)) |
| Explicit content type | `envelope` | Every answer with a body has a `Content-Type`; errors are `application/json` |

## Input rules

- **Identifiers** in the path are opaque: looked up in an index or checked against an identifier form before any use;
  no route takes a file name or a path from the client.
- **Queries** are parsed by the resource's own parser: each parameter typed and bounded, unknown, malformed or
  repeated ones refused; a route that takes no parameter ignores the query string, which stays within the 4 KiB bound.
- **Bodies** are typed (`JsonBody<T>`) and every request type refuses unknown fields; the parser's message never
  reaches the client.
- **Pagination**: page size at most 200, opaque cursors.
- **Heavy operations** are bounded: hashing pool (2 threads, 8 waiting), enhancement worker and animation jobs (bounded
  queues, `429`), downloads (semaphore), re-index and retention run (one at a time), SDR commands (blocking pool with
  timeout).

## Review by module

Each section states the inputs, their validation and limits, and what this review fixed. Every route listed in the table
below has been reviewed; no gap is open.

### System and configuration

`src/system.rs`, `src/platform.rs`, `src/config.rs` (tasks 024, 034, 153). `GET /system/info` is
public and carries the version and state only. `GET /system/certificate` and `/system/certificate/authority` (task 124)
are public and take no input: the first answers the HTTPS mode and the fingerprints of the certificate (nothing secret: every
client that connects receives the certificate), the second the PEM certificate of the station's own authority, `404` when
the certificate is not a generated one; no private key is ever read by these handlers. Configuration: `section` path parameter checked against the closed
section list; bodies are JSON values validated whole by `ConfigManager` (types, bounds, allowed values, unknown keys
refused, every issue named); `PUT` needs `If-Match` with the revision (`428`/`412`). `ValidateRequest` and
`RestartRequest` now refuse unknown fields (fixed in this review). Secrets come back as `{"set": bool}`. The
configuration document is returned as the operator wrote it to holders of `config.view`, including any path the
operator configured; the server never adds a path of its own. The restart needs `system.restart` and
`{"confirm": true}`. The recovery reports (`src/recovery.rs`, task 158): the list takes no input and names files
relative to the data directory only (no absolute path, host or secret); the acknowledgement takes no body, and an `id`
that is not an integer of an open report answers `404 system.recovery_report_not_found`.

### Authentication

`src/auth.rs` (tasks 116, 118). Bodies: `SignInBody` and `PasswordBody` with `deny_unknown_fields`;
user name 1–64 characters, passwords 1–128 characters and 512 bytes, checked before any lookup or hashing
(`auth.invalid_request`). The session token comes only from the cookie (64 lowercase hexadecimal digits, else ignored).
Sign-in and sign-out are public (they create or end the request's own session); the password change and sign out
everywhere need a session. Hashing runs on a bounded pool (`auth.busy`). Every sign-in failure is the same `401`.
Responses carry no token, hash or password. Rate limiting: [rate-limiting.md](rate-limiting.md) (task 121); every route declares its rate class next to its permission.

Task 173 adds `POST /auth/setup` (public: `SetupBody` with `deny_unknown_fields`; the setup code is compared as a SHA-256
in constant time, bounded to 64 characters, single use, expires after an hour and is withdrawn after five wrong guesses;
"local" is a loopback peer with no forwarding header, so a reverse proxy on the same host never grants it) and the
administration resources of `src/users.rs`: identifiers in the path are parsed as positive integers (anything else is
`404`), bodies refuse unknown fields, the role is checked against the closed list, passwords follow the policy and are
never returned or logged, the list of sessions carries no token or hash, and every route answers `409 auth.setup_required`
until the first administrator exists, so the first-access code cannot be bypassed. Authorization is `administration.view`
(reads) and `users.manage` (changes).

### Monitoring, storage and quality

`src/monitor.rs`, `src/storage.rs`, `src/quality.rs` (tasks 031, 087, 226). Read-only, answered from
memory or the quality store. `name` of the history is looked up among the published measurements (unknown → `404`).
Quality queries: every parameter typed and bounded, unknown, malformed or repeated ones refused, `maxPoints` bounded.
`GET /storage/status` no longer carries absolute server paths: `dataRoot` is removed and `productsDirectory` is
relative to the data directory (fixed in this review).

### Logs

`src/logs.rs`, `src/ws/logs.rs` (task 156). Read-only history, export and bundle from the rotated files, streamed and
bounded (entries in memory, bytes produced, a five-second read budget). Queries typed and bounded: `from` and `to` in
UTC with `Z`, `category` from the closed list, `level` from the closed list, `q` at most 128 plain characters,
`limit` at most 500, `offset` at most 10 000; unknown, malformed or repeated parameters are refused
(`400 logs.invalid_request`). The `Security` category is left out of every answer, of the bundle and of the live
stream unless the requester holds `logs.security`. Every entry read from a file is redacted again before it leaves the
process; the bundle also replaces the station record by whether one is registered and any configuration value under a
sensitive name by whether it is set. The intake of the interface's errors needs a session, refuses unknown fields,
bounds every text, removes control characters and the value after a sensitive name, cuts addresses at the query, and
accepts at most 20 reports per minute for the whole application (`429 logs.report_rate_limited`).

### Pipelines, plugins and satellites

`src/pipelines.rs`, `src/plugins.rs`, `src/satellites.rs`, `src/catalog.rs` (tasks 074, 164, 165, 218).
`{name}` of a pipeline is checked (`checked`: identifier form and length) and looked up; `{id}` of a plugin must be a
plugin identifier; `{id}` of a satellite is a profile identifier looked up. Parameter bodies are validated by the
pipeline definition. `SelectRequest` now refuses unknown fields (fixed in this review); the selection is saved through
the configuration gate with `If-Match`. Commands run in the blocking pool.

### Antenna

`src/alignment.rs`, `src/orbital.rs`, `src/pointing.rs` (tasks 109–114). Queries typed and bounded (`device`,
`satellite`, `at` in UTC with `Z`, `source` from a closed set); unknown parameters refused. Alignment log entries:
operator text bounded, readings taken by the server, log bounded (`409 alignment.log_full`). Orbital upload: text body
within the global body limit, parsed and validated (checksums, ranges), only tracked satellites kept; `{norad}`
parsed as a catalog number. Fetching from the network only from configured sources and only when enabled. The
propagation failure now answers a fixed safe message; the propagator's text goes to the log (fixed in this review).
Magnetic model (owner review 2026-11-21, ADR-033): no body and no parameter; the update downloads only the fixed NOAA
address, bounded (60 s, 1 MiB archive, 256 KiB file), checks the file before it replaces the kept one, and writes it
under a fixed name in the data directory; one update at a time (`409`).
Pass prediction (`src/passes.rs`, task 208): every parameter typed and bounded (`satellite` up to 32 known
identifiers, `from` in UTC with `Z`, `hours` 1–168, `minElevation` 0–90, `frequencyHz` up to 100 GHz), unknown or
repeated parameters refused; the work is bounded by the window and runs on the blocking pool; at most 300 passes are
returned; the answer never carries the station location; a propagation failure is a status, its text goes to the log.

### SDR devices, spectrum and recordings

`src/sdr/`, `src/recordings.rs` (tasks 048, 055, 064, 159, 204, 262). `{id}` is a device identifier checked by
`device_id` (form and length) and looked up in the device manager; unknown → `404`. Settings bodies refuse unknown
fields and are validated against the capabilities the open device reports (`400 sdr.out_of_range` with the accepted
values); ownership by a running pipeline refuses the change whole (`409`). Spectrum configuration and quality band:
typed bodies with bounds (FFT size, averaging, band within the span). Rescan: one at a time and a shortest interval
(`429`). Commands wait in the blocking pool with the command timeout (`503 device.not_responding`). Recording file
names are made by the server; the request names the device only.

### Alerts

`src/alerts.rs` (task 315). Every query parameter typed and bounded (state, severity and source against their closed
lists, rule text at most 256 bytes without control characters, page size at most 500, offset at most 10 000 000), unknown
or repeated ones refused. `{id}` is parsed as an alert identifier (letters, digits, `-`, `_`, at most 64 bytes) before it
reaches the database, which binds it as a parameter. The acknowledgment takes the user from the session, never from the
body, and is idempotent. Rules are read from the configuration; there is no write route. No answer carries a secret.

`src/alert_channels.rs` (task 318, administrators). `{channel}` is one of a closed list (`webhook`, `telegram` since task 320, `ntfy` since task 321, `email` since task 319). The test takes no address and no text: it
sends a fixed message to the address of the configuration (for Telegram, the fixed Bot API host; for ntfy, the saved server and topic; for e-mail, the saved SMTP server and recipients) ([outbound rules](network-security.md#alert-channels-task-318)), one at a
time, and answers a code and a status, never what the server said. The secret is bounded, checked and write-only: it goes to
the credential store in a redacted type and no answer, log or error carries it.

### Receptions

`src/receptions.rs` (tasks 170, 262). Paged list with filters and sort: every parameter typed and bounded, unknown or
repeated ones refused, page size at most 200, opaque cursor. `{id}` is a reception identifier looked up in the store.
`src/reception_export.rs` (task 351): the export takes the same filters, refuses `limit` and `offset`, needs `format` once, holds at most two
runs at once (`429` beyond), is in the heavy rate class, streams in pages and stops at 100 000 rows, says so in headers; the serial is masked and
the source identifier and predicted pass times are not columns.

### Text search

`src/text_search/` (task 378). Internal routes behind a session; a token never reaches them, and the public API has no scope for message text (a later `texts:read` scope would need an amendment of ADR-041). Reading, the saved filters and the record use `receptions.view`; the export uses `images.export` (ADR-040 decision 7: no new permission). The body of a search is typed (`deny_unknown_fields`) and checked against the fields catalogue: a field, an operator, a column and a sort key are looked up in the table of fields that is also the whitelist of the SQL builder, a value is converted to the type of its field and reaches the engine only as a bound parameter; full-text input is rebuilt from letters and digits in quotes, so the syntax of the engine cannot be used. Limits, each with its own `textsearch.*` code: depth 5, 50 conditions, 200 values of a list, 512 octets of a text value, page size 500, three sort keys, page offset 50 000, a time limit of 5 s that the engine enforces by cancelling the statement (2 s for the count of a total, then the answer says the total is approximate), two searches at once for a user and six in all, two exports at once, 50 saved filters of 64 KB for a user. A saved filter is read and changed only by its owner (another user's identifier is `404`). The export is in the heavy rate class, streams in pages, is limited to 100 000 rows and 128 MiB, applies the formula guard of the table writer and writes an entry of the `Security` log with the user, the source, the format and the rows, never the text or the values. A search is counted in the metrics (`text_index.queries`, `text_index.query_timeouts`) and its text is never logged.

### Interface preferences

`src/preferences/` (task 407). `GET` is public because the sign-in screen needs the station defaults of the interface (five enumerations of the configuration, nothing else; signed out, no revision and no document). `PUT` needs a session and takes no user identifier: the user is always the one of the session, an administrator included, so there is no way to read or write another person's document. The body is checked against the schema and the layout rules, bounded at 48 KiB and refused with `428` without `If-Match` and `409` when stale (the current document of the same user comes back). Every write is a `Security` log entry with user and revision, never the content. Removing a user deletes the row. A test covers each of these ([swr-api.md](../modules/swr-api.md#interface-preferences-task-407)).

### Retention

`src/retention.rs` (task 171). Policy bodies are validated by the configuration gate (`storage.retentionPolicies`
rules); `{id}` is a policy identifier looked up in the configuration. `DigestRequest` (`{"digest"}`) now refuses unknown
fields (fixed in this review); a digest that is not the one of the current preview is refused. Enabling and running need the digest of the
current preview. A run is handed to the retention thread (one at a time); the preview reads only. History pages bounded.

### Backups

`src/backup.rs` (task 030). `{id}` is parsed character by character as a backup identifier before it names a file
(anything else is `404 storage.backup_not_found`). A restore needs `{"confirm": true}` (`ConfirmRequest` refuses unknown
fields) or `?confirm=true` (any other query is refused). Operations are handed to the backup thread, one at a time
(`409 storage.backup_busy`). The two upload paths are the documented exception to API-6 and to the 64 KiB body limit: the
handler accepts only `application/vnd.satwebreceiver.backup` or `application/octet-stream` (`415`), refuses a declared or
received length above 512 MiB (`413`) while streaming to a file the storage names, and the storage then runs the
validation chain of [backup.md](../operations/backup.md#validation-chain); host and origin checks apply as everywhere.

### Animations and comparisons

`src/animations.rs`, `src/compositions.rs` (tasks 222, 250). Requests name product lines or products; the server
resolves the frames, so a client never names a file. Frame counts, sizes and formats bounded by the `images` options;
jobs share a bounded queue (`429 image.export_busy`); `{id}` of a job is looked up.

### Watermark editor

`src/watermark.rs` (task 396, ADR-043). Three routes for the administrator who changes the configuration
(`config.change`; the read of a stored logo, `config.view`). The preview takes the draft of `images.watermark` as
a typed body, validates it by the rules of the configuration (the scope forced on) and draws it on a sample made from
formulas: no product, no file of the station and no address is read, the width is bounded (160 to 1280 pixels), two previews are
drawn at once and the others wait, and the class is `write` (the editor asks at every pause of the mouse). The logo upload is the one picture body: its declared type is one of `image/png`, `image/jpeg`,
`image/webp` or `application/octet-stream`, its length is checked before and while it is read (2 MiB, `413`), and the
picture is decoded and written again as a plain PNG named after its content, so a disguised, damaged, animated or
oversized file is refused and no metadata, text chunk or address is kept. `{name}` of a logo is checked against the
form `logo-<16 hex digits>.png` before any path is built. The directory keeps at most 16 logos; an upload deletes the
oldest ones that the configuration does not use. An upload is logged (`image`, `info`: name, size, files removed).

Task 397 adds the progress of the marked files (`GET .../status`, `config.view`: counts and the state of the marking
thread, no path and no identifier of a product) and two actions without a body (`POST .../regenerate` and `.../cancel`,
`config.change`, answering `202`/`200` with `{accepted}`); neither takes a name or a path from the client. The public
gallery and the downloads are the other side of the same work: with the scope on, `public_gallery.rs` resolves every
product through one gate that returns only the marked file (or its tiles, thumbnail and preview made from it) or
`404 public.not_found`; the marked file is a stand-in product registered in memory, so a client can neither name it nor
reach the original through a public route, a cache key or a direct path. `download_original` and `download_version`
serve the marked copy when the scope covers exports, and `503 image.watermark_unavailable` when the mark cannot be
drawn: never the original. The security tests `crates/swr-api/tests/public_watermark.rs` walk every public route with
the scope on, after the cache is deleted and while the marking thread runs.

### Enhancement, composition and tables

`src/enhance.rs`, `src/compose.rs`, `src/composite.rs`, `src/enhanced_products.rs`, `src/image_tables.rs`,
`src/image_tables2d.rs` (tasks 096, 103–105, 247, 249). Chains, recipes and rules are typed bodies checked against the
operations of the build before any file is read; every problem names its step and parameter. The work runs on a
bounded low-priority worker (`429 image.enhancement_busy` with `Retry-After`). Table imports are untrusted input:
bounded size, parsed and validated to the last value, stored as canonical text under a name reduced to a slug; never
served back as a file. `{id}` of a recipe, table or rule is checked against its identifier form before any path is
built.

### Products and images

`src/products.rs`, `src/export.rs`, `src/overlay.rs`, `src/processing.rs` (tasks 088–106, 218–221, 246). `{id}`
of a product (and `{version}` of a derived version, `{z}/{x}/{y}` of a tile) are looked up in the product index:
a client never names a file. Queries go through one parser (`parameters`: decoded, each name once except the
documented multi-valued ones, at most 160) and typed rules (text filters plain and bounded, times UTC with `Z`, page
1–200, sort and order from closed sets). Downloads: bounded concurrency (semaphore), one byte range, attachment name
sanitized, content type fixed per format. Re-index: one at a time, cancellable. Deleting a derived version never
deletes an original.

### Public gallery

`src/public_gallery.rs` (task 274, [ADR-036](../architecture/decisions/ADR-036-public-gallery-anonymous-access.md)).
Answered without a session, `GET` only. Each route reads `images.publicGallery` first: off, `404 public.not_found`.
`{id}` is looked up in the product index and served only when it is an image, matches a published selector, is not
being received and is inside the age window; any other identifier, valid or not, gets the same `404`. The list
takes `product` (a published selector, at most 32), `region` (plain text, at most 32), `from`/`to` (UTC with `Z`;
`from` can only narrow the age window), `limit` (1–100) and `cursor`; an empty selection answers an empty list
without a query, never "everything". Bodies carry no reception, plugin, checksum, path or metadata. The renditions
are the private handlers after the check, with `Cache-Control: public, max-age=300`. `/overlay` and `/pixel` (task 300) are the private handlers after the same check, class `read`, `no-store`, with the same query validation; their JSON loses `navigationFrom`, and the `source` pixel of a derived image keeps role, channel and count with a blank identifier (a source can be an unpublished product); no station data. `/values` (task 306) answers only the calibration (`calibration`, and `inherited.valuesFrom` with a blank identifier or `valuesReason`): never the reception, file, checksum or path. The download is the browser
image as an attachment with a sanitized name, class `heavy`, and writes no history.

Animations (task 392, amendment of ADR-036 decisions 3 and 6): an animation is served only when an automatic rule made it
(its row carries the rule; an export a person asked for has none), the administrator selected `animation:<rule>`, it is
inside the age window and not being received. `/animation` (inline, to play) and `/download` (attachment) send the stored
file through the reviewed download handler: one byte range, the bound on downloads at once, class `heavy`, `Cache-Control:
public, max-age=300`, a sanitized name, and no `ETag`, checksum or version header and no history entry. The picture of a
card is the thumbnail or preview of the first frame of the animation (the product it derives from), answered under the
animation's own identifier. `/image`, `/tiles`, `/overlay`, `/pixel` and `/values` answer the `404` of a missing product
for an animation, and `/animation` does so for an image. No route creates, queues or cancels an export.

### External API

`src/external/` (task 364, [ADR-041](../architecture/decisions/ADR-041-public-api.md)). The routes are `GET` and take only a token with the scope of the route
([authorization.md](authorization.md#routes-of-the-external-api-tasks-364-and-365)); the session cookie is not read. The routes are not in the table below (that one is the
registry of the interface); `tests/external_api.rs` walks `external_routes()` instead, and the router refuses to build a route of the prefix that is not declared with
a scope. Inputs: every parameter typed and bounded (a filter value is plain text of at most 128 bytes without control characters, at most 20 values, `limit` 1 to 200, the
cursor a bounded number, times RFC 3339 in UTC, at most 12 quality names), unknown and repeated parameters refused, `{id}` read against the shape of an identifier before the
database binds it, so a malformed and an unknown identifier are the same `404`. The `LIKE` pattern that leaves the `security.*` alerts out is fixed text, never an input. Answers are
types of their own with an allow-list of fields: no path, area, device, serial number, client address, user name, station location or pass; the source scan and the contract samples
fail on a field nobody listed. The images and the file are the handlers of the interface after the same checks, so ranges, validators and the download limit are the reviewed ones
(the file is class `heavy`). No CORS header, as everywhere.

### WebSocket handshake

`src/ws/` (tasks 025, 117). The handshake is a `GET` treated as state-changing: it needs an allowed `Origin`
and a session; message validation, limits and re-validation are task 120 ([api-conventions](../architecture/api-conventions.md#limits-and-closing)).

## Gaps fixed by this review

| Gap | Fix |
|---|---|
| `ValidateRequest`, `RestartRequest`, `DigestRequest` and `SelectRequest` accepted unknown fields | `deny_unknown_fields` |
| `orbital.propagation_failed` returned the propagator's text | A fixed safe message; the text goes to the log |
| `GET /storage/status` returned absolute server paths | `dataRoot` removed; `productsDirectory` relative to the data directory |
| No bound of its own on the query string | 4 KiB (`414 api.query_too_long`) |
| A `DELETE` could carry a body of any media type | The JSON rule applies to it too (`415`) |

## Routes

Every route of the registry, with its access and section. Path parameters are opaque identifiers.

| Method | Path | Access | Path parameters | Review |
|---|---|---|---|---|
| `GET` | `/api/v1/system/info` | `public` | — | [System and configuration](#system-and-configuration) |
| `GET` | `/api/v1/system/certificate` | `public` | — | [System and configuration](#system-and-configuration) |
| `GET` | `/api/v1/system/certificate/authority` | `public` | — | [System and configuration](#system-and-configuration) |
| `GET` | `/api/v1/auth/session` | `public` | — | [Authentication](#authentication) |
| `POST` | `/api/v1/auth/setup` | `public` | — | [Authentication](#authentication) |
| `POST` | `/api/v1/auth/sign-in` | `public` | — | [Authentication](#authentication) |
| `POST` | `/api/v1/auth/sign-out` | `public` | — | [Authentication](#authentication) |
| `PUT` | `/api/v1/auth/password` | `authenticated` | — | [Authentication](#authentication) |
| `POST` | `/api/v1/auth/sign-out-everywhere` | `authenticated` | — | [Authentication](#authentication) |
| `GET` | `/api/v1/preferences/ui` | `public` | — | [Interface preferences](#interface-preferences) |
| `PUT` | `/api/v1/preferences/ui` | `authenticated` | — | [Interface preferences](#interface-preferences) |
| `GET` | `/api/v1/users` | `administration.view` | — | [Authentication](#authentication) |
| `POST` | `/api/v1/users` | `users.manage` | — | [Authentication](#authentication) |
| `PUT` | `/api/v1/users/{id}/role` | `users.manage` | `id` | [Authentication](#authentication) |
| `PUT` | `/api/v1/users/{id}/enabled` | `users.manage` | `id` | [Authentication](#authentication) |
| `PUT` | `/api/v1/users/{id}/password` | `users.manage` | `id` | [Authentication](#authentication) |
| `DELETE` | `/api/v1/users/{id}` | `users.manage` | `id` | [Authentication](#authentication) |
| `DELETE` | `/api/v1/users/{id}/sessions` | `users.manage` | `id` | [Authentication](#authentication) |
| `GET` | `/api/v1/sessions` | `administration.view` | — | [Authentication](#authentication) |
| `DELETE` | `/api/v1/sessions` | `users.manage` | — | [Authentication](#authentication) |
| `DELETE` | `/api/v1/sessions/{id}` | `users.manage` | `id` | [Authentication](#authentication) |
| `GET` | `/api/v1/system/platform` | `monitor.view` | — | [System and configuration](#system-and-configuration) |
| `GET` | `/api/v1/system/recovery` | `dashboard.view` | — | [System and configuration](#system-and-configuration) |
| `POST` | `/api/v1/system/recovery/{id}/acknowledge` | `pipelines.control` | `id` | [System and configuration](#system-and-configuration) |
| `GET` | `/api/v1/monitor/snapshot` | `monitor.view` | — | [Monitoring, storage and quality](#monitoring-storage-and-quality) |
| `GET` | `/api/v1/monitor/history/{name}` | `monitor.view` | `name` | [Monitoring, storage and quality](#monitoring-storage-and-quality) |
| `GET` | `/api/v1/metrics/series` | `monitor.view` | — | [Monitoring, storage and quality](#monitoring-storage-and-quality) |
| `GET` | `/api/v1/metrics/history` | `monitor.view` | — | [Monitoring, storage and quality](#monitoring-storage-and-quality) |
| `GET` | `/api/v1/storage/status` | `monitor.view` | — | [Monitoring, storage and quality](#monitoring-storage-and-quality) |
| `GET` | `/api/v1/logs` | `logs.view` | — | [Logs](#logs) |
| `GET` | `/api/v1/logs/export` | `logs.view` | — | [Logs](#logs) |
| `GET` | `/api/v1/logs/bundle` | `logs.view` | — | [Logs](#logs) |
| `POST` | `/api/v1/logs/frontend` | `authenticated` | — | [Logs](#logs) |
| `GET` | `/api/v1/config` | `config.view` | — | [System and configuration](#system-and-configuration) |
| `GET` | `/api/v1/config/schema` | `config.view` | — | [System and configuration](#system-and-configuration) |
| `POST` | `/api/v1/config/validate` | `config.view` | — | [System and configuration](#system-and-configuration) |
| `PUT` | `/api/v1/config/sections/{section}` | `config.change` | `section` | [System and configuration](#system-and-configuration) |
| `GET` | `/api/v1/system/restart` | `config.view` | — | [System and configuration](#system-and-configuration) |
| `POST` | `/api/v1/system/restart` | `system.restart` | — | [System and configuration](#system-and-configuration) |
| `GET` | `/api/v1/satellites` | `satellites.view` | — | [Pipelines, plugins and satellites](#pipelines-plugins-and-satellites) |
| `GET` | `/api/v1/satellites/{id}` | `satellites.view` | `id` | [Pipelines, plugins and satellites](#pipelines-plugins-and-satellites) |
| `PUT` | `/api/v1/satellites/selection/{pipeline}` | `satellites.manage` | `pipeline` | [Pipelines, plugins and satellites](#pipelines-plugins-and-satellites) |
| `GET` | `/api/v1/antenna/orbital` | `satellites.view` | — | [Antenna](#antenna) |
| `POST` | `/api/v1/antenna/orbital/refresh` | `satellites.manage` | — | [Antenna](#antenna) |
| `GET` | `/api/v1/antenna/magnetic-model` | `satellites.view` | — | [Antenna](#antenna) |
| `POST` | `/api/v1/antenna/magnetic-model/update` | `satellites.manage` | — | [Antenna](#antenna) |
| `POST` | `/api/v1/antenna/orbital/upload` | `satellites.manage` | — | [Antenna](#antenna) |
| `GET` | `/api/v1/antenna/orbital/{noradId}` | `satellites.view` | `noradId` | [Antenna](#antenna) |
| `DELETE` | `/api/v1/antenna/orbital/{noradId}` | `satellites.manage` | `noradId` | [Antenna](#antenna) |
| `GET` | `/api/v1/antenna/orbital/{noradId}/position` | `satellites.view` | `noradId` | [Antenna](#antenna) |
| `GET` | `/api/v1/pipelines` | `pipelines.view` | — | [Pipelines, plugins and satellites](#pipelines-plugins-and-satellites) |
| `GET` | `/api/v1/pipelines/{name}` | `pipelines.view` | `name` | [Pipelines, plugins and satellites](#pipelines-plugins-and-satellites) |
| `GET` | `/api/v1/pipelines/{name}/chain` | `pipelines.view` | `name` | [Pipelines, plugins and satellites](#pipelines-plugins-and-satellites) |
| `POST` | `/api/v1/pipelines/{name}/start` | `pipelines.control` | `name` | [Pipelines, plugins and satellites](#pipelines-plugins-and-satellites) |
| `POST` | `/api/v1/pipelines/{name}/stop` | `pipelines.control` | `name` | [Pipelines, plugins and satellites](#pipelines-plugins-and-satellites) |
| `POST` | `/api/v1/pipelines/{name}/restart` | `pipelines.control` | `name` | [Pipelines, plugins and satellites](#pipelines-plugins-and-satellites) |
| `PUT` | `/api/v1/pipelines/{name}/parameters` | `pipelines.control` | `name` | [Pipelines, plugins and satellites](#pipelines-plugins-and-satellites) |
| `GET` | `/api/v1/plugins` | `plugins.view` | — | [Pipelines, plugins and satellites](#pipelines-plugins-and-satellites) |
| `GET` | `/api/v1/plugins/{id}` | `plugins.view` | `id` | [Pipelines, plugins and satellites](#pipelines-plugins-and-satellites) |
| `GET` | `/api/v1/sdr/devices` | `sdr.view` | — | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `POST` | `/api/v1/sdr/devices/rescan` | `sdr.control` | — | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `GET` | `/api/v1/sdr/devices/{id}/capabilities` | `sdr.view` | `id` | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `POST` | `/api/v1/sdr/devices/{id}/probe` | `sdr.control` | `id` | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `POST` | `/api/v1/sdr/remote-sources/{id}/test` | `config.change` | `id` | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `GET` | `/api/v1/sdr/devices/{id}` | `sdr.view` | `id` | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `GET` | `/api/v1/sdr/devices/{id}/status` | `sdr.view` | `id` | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `POST` | `/api/v1/sdr/devices/{id}/connect` | `sdr.control` | `id` | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `POST` | `/api/v1/sdr/devices/{id}/disconnect` | `sdr.control` | `id` | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `PUT` | `/api/v1/sdr/devices/{id}/settings` | `sdr.control` | `id` | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `GET` | `/api/v1/sdr/devices/{id}/spectrum` | `spectrum.view` | `id` | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `PUT` | `/api/v1/sdr/devices/{id}/spectrum` | `spectrum.control` | `id` | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `GET` | `/api/v1/sdr/devices/{id}/signal-quality` | `spectrum.view` | `id` | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `PUT` | `/api/v1/sdr/devices/{id}/signal-quality` | `spectrum.control` | `id` | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `DELETE` | `/api/v1/sdr/devices/{id}/signal-quality` | `spectrum.control` | `id` | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `GET` | `/api/v1/recordings` | `receptions.view` | — | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `POST` | `/api/v1/recordings` | `sdr.control` | — | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `POST` | `/api/v1/recordings/{id}/stop` | `sdr.control` | `id` | [SDR devices, spectrum and recordings](#sdr-devices-spectrum-and-recordings) |
| `GET` | `/api/v1/antenna/alignment/signal` | `antenna.view` | — | [Antenna](#antenna) |
| `GET` | `/api/v1/antenna/alignment/log` | `antenna.view` | — | [Antenna](#antenna) |
| `POST` | `/api/v1/antenna/alignment/log` | `antenna.manage` | — | [Antenna](#antenna) |
| `DELETE` | `/api/v1/antenna/alignment/log/{id}` | `antenna.manage` | `id` | [Antenna](#antenna) |
| `GET` | `/api/v1/antenna/alignment/assistant` | `antenna.view` | — | [Antenna](#antenna) |
| `PUT` | `/api/v1/antenna/alignment/assistant` | `antenna.manage` | — | [Antenna](#antenna) |
| `DELETE` | `/api/v1/antenna/alignment/assistant` | `antenna.manage` | — | [Antenna](#antenna) |
| `GET` | `/api/v1/antenna/pointing` | `antenna.view` | — | [Antenna](#antenna) |
| `GET` | `/api/v1/antenna/satellites` | `antenna.view` | — | [Antenna](#antenna) |
| `GET` | `/api/v1/antenna/alignment/phone` | `antenna.view` | — | [Antenna](#antenna) |
| `POST` | `/api/v1/antenna/alignment/phone` | `antenna.view` | — | [Antenna](#antenna) |
| `GET` | `/api/v1/antenna/passes` | `antenna.view` | — | [Antenna](#antenna) |
| `GET` | `/api/v1/quality/measurements` | `receptions.view` | — | [Monitoring, storage and quality](#monitoring-storage-and-quality) |
| `GET` | `/api/v1/quality/series` | `receptions.view` | — | [Monitoring, storage and quality](#monitoring-storage-and-quality) |
| `GET` | `/api/v1/alerts` | `alerts.view` | — | [Alerts](#alerts) |
| `GET` | `/api/v1/alerts/rules` | `alerts.view` | — | [Alerts](#alerts) |
| `GET` | `/api/v1/alerts/count` | `alerts.view` | — | [Alerts](#alerts) |
| `GET` | `/api/v1/alerts/{id}` | `alerts.view` | `id` | [Alerts](#alerts) |
| `POST` | `/api/v1/alerts/{id}/acknowledge` | `alerts.acknowledge` | `id` | [Alerts](#alerts) |
| `GET` | `/api/v1/alerts/channels` | `alerts.manage` | — | [Alerts](#alerts) |
| `POST` | `/api/v1/alerts/channels/{channel}/test` | `alerts.manage` | `channel` | [Alerts](#alerts) |
| `PUT` | `/api/v1/alerts/channels/{channel}/secret` | `alerts.manage` | `channel` | [Alerts](#alerts) |
| `DELETE` | `/api/v1/alerts/channels/{channel}/secret` | `alerts.manage` | `channel` | [Alerts](#alerts) |
| `GET` | `/api/v1/receptions` | `receptions.view` | — | [Receptions](#receptions) |
| `GET` | `/api/v1/receptions/export` | `receptions.view` | — | [Receptions](#receptions) |
| `GET` | `/api/v1/receptions/facets` | `receptions.view` | — | [Receptions](#receptions) |
| `GET` | `/api/v1/receptions/setting-changes` | `receptions.view` | — | [Receptions](#receptions) |
| `GET` | `/api/v1/receptions/{id}` | `receptions.view` | `id` | [Receptions](#receptions) |
| `GET` | `/api/v1/receptions/{id}/products` | `receptions.view` | `id` | [Receptions](#receptions) |
| `GET` | `/api/v1/receptions/{id}/validation-report` | `receptions.view` | `id` | [Receptions](#receptions) |
| `GET` | `/api/v1/text-search/catalog` | `receptions.view` | — | [Text search](#text-search) |
| `POST` | `/api/v1/text-search/query` | `receptions.view` | — | [Text search](#text-search) |
| `POST` | `/api/v1/text-search/export` | `images.export` | — | [Text search](#text-search) |
| `GET` | `/api/v1/text-search/filters` | `receptions.view` | — | [Text search](#text-search) |
| `POST` | `/api/v1/text-search/filters` | `receptions.view` | — | [Text search](#text-search) |
| `GET` | `/api/v1/text-search/filters/{id}` | `receptions.view` | `id` | [Text search](#text-search) |
| `PUT` | `/api/v1/text-search/filters/{id}` | `receptions.view` | `id` | [Text search](#text-search) |
| `DELETE` | `/api/v1/text-search/filters/{id}` | `receptions.view` | `id` | [Text search](#text-search) |
| `GET` | `/api/v1/text-search/{source}/{id}` | `receptions.view` | `source`, `id` | [Text search](#text-search) |
| `GET` | `/api/v1/storage/retention` | `config.view` | — | [Retention](#retention) |
| `PUT` | `/api/v1/storage/retention/policies/{id}` | `storage.manage` | `id` | [Retention](#retention) |
| `DELETE` | `/api/v1/storage/retention/policies/{id}` | `storage.manage` | `id` | [Retention](#retention) |
| `GET` | `/api/v1/storage/retention/policies/{id}/preview` | `config.view` | `id` | [Retention](#retention) |
| `POST` | `/api/v1/storage/retention/policies/{id}/enable` | `storage.manage` | `id` | [Retention](#retention) |
| `POST` | `/api/v1/storage/retention/policies/{id}/disable` | `storage.manage` | `id` | [Retention](#retention) |
| `GET` | `/api/v1/backups` | `config.view` | — | [Backups](#backups) |
| `POST` | `/api/v1/backups` | `backup.manage` | — | [Backups](#backups) |
| `DELETE` | `/api/v1/backups/{id}` | `backup.manage` | `id` | [Backups](#backups) |
| `GET` | `/api/v1/backups/{id}/download` | `backup.manage` | `id` | [Backups](#backups) |
| `POST` | `/api/v1/backups/{id}/verify` | `backup.manage` | `id` | [Backups](#backups) |
| `POST` | `/api/v1/backups/{id}/restore` | `backup.manage` | `id` | [Backups](#backups) |
| `POST` | `/api/v1/backups/upload/verify` | `backup.manage` | — | [Backups](#backups) |
| `POST` | `/api/v1/backups/upload/restore` | `backup.manage` | `confirm` | [Backups](#backups) |
| `POST` | `/api/v1/storage/retention/policies/{id}/run` | `retention.run` | `id` | [Retention](#retention) |
| `GET` | `/api/v1/storage/retention/runs` | `config.view` | — | [Retention](#retention) |
| `GET` | `/api/v1/storage/retention/product-types` | `config.view` | — | [Retention](#retention) |
| `POST` | `/api/v1/animations/exports` | `images.export` | — | [Animations and comparisons](#animations-and-comparisons) |
| `POST` | `/api/v1/animations/compositions` | `images.export` | — | [Animations and comparisons](#animations-and-comparisons) |
| `GET` | `/api/v1/animations/exports/{id}` | `images.export` | `id` | [Animations and comparisons](#animations-and-comparisons) |
| `DELETE` | `/api/v1/animations/exports/{id}` | `images.export` | `id` | [Animations and comparisons](#animations-and-comparisons) |
| `GET` | `/api/v1/animations/capabilities` | `images.view` | — | [Animations and comparisons](#animations-and-comparisons) |
| `POST` | `/api/v1/images/watermark/preview` | `config.change` | `shape`, `width`, `watermark` | [Watermark editor](#watermark-editor) |
| `POST` | `/api/v1/images/watermark/logo` | `config.change` | — | [Watermark editor](#watermark-editor) |
| `GET` | `/api/v1/images/watermark/logo/{name}` | `config.view` | `name` | [Watermark editor](#watermark-editor) |
| `GET` | `/api/v1/images/watermark/status` | `config.view` | — | [Watermark editor](#watermark-editor) |
| `POST` | `/api/v1/images/watermark/regenerate` | `config.change` | — | [Watermark editor](#watermark-editor) |
| `POST` | `/api/v1/images/watermark/cancel` | `config.change` | — | [Watermark editor](#watermark-editor) |
| `GET` | `/api/v1/images/enhanced-products` | `images.view` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `PUT` | `/api/v1/images/enhanced-products/enabled` | `images.process` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `PUT` | `/api/v1/images/enhanced-products/rules/{id}` | `images.process` | `id` | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `DELETE` | `/api/v1/images/enhanced-products/rules/{id}` | `images.process` | `id` | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `POST` | `/api/v1/images/enhanced-products/reset` | `images.process` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `POST` | `/api/v1/images/enhanced-products/add-missing` | `images.process` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `POST` | `/api/v1/images/enhanced-products/preview` | `images.process` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `GET` | `/api/v1/images/enhanced-products/rules/{id}/backfill` | `images.view` | `id` | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `POST` | `/api/v1/images/enhanced-products/rules/{id}/backfill` | `images.process` | `id` | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `DELETE` | `/api/v1/images/enhanced-products/backfill` | `images.process` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `GET` | `/api/v1/catalog` | `images.view` | — | [Pipelines, plugins and satellites](#pipelines-plugins-and-satellites) |
| `GET` | `/api/v1/products` | `images.view` | — | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/status` | `images.view` | — | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/latest` | `images.view` | — | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/series` | `images.view` | — | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/facets` | `images.view` | — | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/reindex` | `images.view` | — | [Products and images](#products-and-images) |
| `POST` | `/api/v1/products/reindex` | `storage.manage` | — | [Products and images](#products-and-images) |
| `POST` | `/api/v1/products/reindex/cancel` | `storage.manage` | — | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}` | `images.view` | `id` | [Products and images](#products-and-images) |
| `DELETE` | `/api/v1/products/{id}` | `storage.manage` | `id` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/neighbors` | `images.view` | `id` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/metadata` | `images.view` | `id` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/coverage` | `images.view` | `id` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/pixel` | `images.view` | `id` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/image-operations` | `images.view` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `GET` | `/api/v1/image-tables` | `images.view` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `POST` | `/api/v1/image-tables` | `images.process` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `DELETE` | `/api/v1/image-tables/{id}` | `images.process` | `id` | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `GET` | `/api/v1/image-tables-2d` | `images.view` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `POST` | `/api/v1/image-tables-2d` | `images.process` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `DELETE` | `/api/v1/image-tables-2d/{id}` | `images.process` | `id` | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `GET` | `/api/v1/products/{id}/enhancements` | `images.view` | `id` | [Products and images](#products-and-images) |
| `POST` | `/api/v1/products/{id}/enhancements` | `images.process` | `id` | [Products and images](#products-and-images) |
| `DELETE` | `/api/v1/products/{id}/enhancements/{version}` | `images.process` | `id`, `version` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/processing` | `images.view` | `id` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/processing/{version}` | `images.view` | `id`, `version` | [Products and images](#products-and-images) |
| `POST` | `/api/v1/products/{id}/processing/{version}/reapply` | `images.process` | `id`, `version` | [Products and images](#products-and-images) |
| `POST` | `/api/v1/products/{id}/enhancements/preview` | `images.process` | `id` | [Products and images](#products-and-images) |
| `POST` | `/api/v1/products/{id}/enhancements/histogram` | `images.process` | `id` | [Products and images](#products-and-images) |
| `POST` | `/api/v1/products/{id}/enhancements/legend` | `images.process` | `id` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/enhancements/{version}/image` | `images.view` | `id`, `version` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/image-compositions` | `images.view` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `GET` | `/api/v1/products/{id}/scan-siblings` | `images.view` | `id` | [Products and images](#products-and-images) |
| `POST` | `/api/v1/compositions/resolve` | `images.process` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `POST` | `/api/v1/compositions/preview` | `images.process` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `POST` | `/api/v1/compositions` | `images.process` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `GET` | `/api/v1/composition-recipes` | `images.view` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `GET` | `/api/v1/composition-recipes/{id}` | `images.view` | `id` | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `PUT` | `/api/v1/composition-recipes/{id}` | `images.process` | `id` | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `DELETE` | `/api/v1/composition-recipes/{id}` | `images.process` | `id` | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `GET` | `/api/v1/image-composites` | `images.view` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `POST` | `/api/v1/composites/resolve` | `images.process` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `POST` | `/api/v1/composites/preview` | `images.process` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `POST` | `/api/v1/composites` | `images.process` | — | [Enhancement, composition and tables](#enhancement-composition-and-tables) |
| `GET` | `/api/v1/products/{id}/overlay` | `images.view` | `id` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/exports` | `images.export` | `id` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/download` | `images.export` | `id` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/exports/{version}/download` | `images.export` | `id`, `version` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/history` | `images.view` | `id` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/image` | `images.view` | `id` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/thumbnail` | `images.view` | `id` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/preview` | `images.view` | `id` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/tiles` | `images.view` | `id` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/products/{id}/tiles/{z}/{x}/{y}` | `images.view` | `id`, `z`, `x`, `y` | [Products and images](#products-and-images) |
| `GET` | `/api/v1/public/gallery` | `public` | — | [Public gallery](#public-gallery) |
| `GET` | `/api/v1/public/gallery/latest` | `public` | — | [Public gallery](#public-gallery) |
| `GET` | `/api/v1/public/gallery/products` | `public` | `product`, `region`, `from`, `to`, `limit`, `cursor` | [Public gallery](#public-gallery) |
| `GET` | `/api/v1/public/gallery/products/{id}` | `public` | `id` | [Public gallery](#public-gallery) |
| `GET` | `/api/v1/public/gallery/products/{id}/thumbnail` | `public` | `id` | [Public gallery](#public-gallery) |
| `GET` | `/api/v1/public/gallery/products/{id}/preview` | `public` | `id` | [Public gallery](#public-gallery) |
| `GET` | `/api/v1/public/gallery/products/{id}/image` | `public` | `id`, `maxSide` | [Public gallery](#public-gallery) |
| `GET` | `/api/v1/public/gallery/products/{id}/tiles` | `public` | `id` | [Public gallery](#public-gallery) |
| `GET` | `/api/v1/public/gallery/products/{id}/tiles/{z}/{x}/{y}` | `public` | `id`, `z`, `x`, `y` | [Public gallery](#public-gallery) |
| `GET` | `/api/v1/public/gallery/products/{id}/overlay` | `public` | `id`, `layers`, `gridStep` | [Public gallery](#public-gallery) |
| `GET` | `/api/v1/public/gallery/products/{id}/pixel` | `public` | `id`, `x`, `y` | [Public gallery](#public-gallery) |
| `GET` | `/api/v1/public/gallery/products/{id}/values` | `public` | `id` | [Public gallery](#public-gallery) |
| `GET` | `/api/v1/public/gallery/products/{id}/download` | `public` | `id` | [Public gallery](#public-gallery) |
| `GET` | `/api/v1/public/gallery/products/{id}/animation` | `public` | `id` | [Public gallery](#public-gallery) |
| `POST` | `/api/v1/public/gallery/search` | `public` | body: `filter`, `sort`, `page`, `pageSize` | [Public gallery](#public-gallery) |
| `GET` | `/api/v1/ws` | `authenticated` | — | [WebSocket handshake](#websocket-handshake) |
