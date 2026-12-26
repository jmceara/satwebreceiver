# swr-api

Web API (`crates/swr-api`), layer 4 ([modules.md](../architecture/modules.md)). The only crate that
knows HTTP. General format of the API: [api-conventions.md](../architecture/api-conventions.md).

## Purpose

Serves the REST API and the web interface over HTTP, enforces the request limits and the network
rules of [network-security.md](../security/network-security.md), and maps the errors of the modules to
the error format of the conventions. It also serves the WebSocket endpoint, with its channels, its
per-client queues and its limits (task 025), and the spectrum of a device (task 048).

## Layer and allowed dependencies

Layer 4. May depend on: `swr-core`, `swr-config`, `swr-storage`, `swr-logging`, `swr-monitor`, `swr-satellite`, `swr-plugin`, `swr-pipeline`, `swr-dsp`, `swr-auth`, `swr-sdr-hal` (the capability types) and `swr-device`. The rule is enforced by the manifest and by the test
`crates/app/tests/dependency_direction.rs`.

## Exclusive resource

The HTTP listener; the WebSocket endpoint is served on the same listener.

## Current state

`Available`: server and lifecycle, conventions, limits, security headers, `Host` and `Origin` checks,
the system information endpoint and the embedded web interface (task 024); the WebSocket endpoint with
the `system.status` channel (task 025); the platform endpoint (task 153); the monitoring resources and the `monitor.snapshot` channel (task 031); the satellite resources (task 165); the plugin resources (task 164); the pipeline resources and the `pipelines.state` channel (task 074); the SDR device list, capabilities, probe and rescan and the `sdr.devices` channel (task 204); the SDR device detail, status, connect, disconnect and settings and the `sdr.status` channel (task 159); the spectrum resources and the binary `spectrum.frames` channel (task 048); the product resources and the `products.indexed` channel (task 088); the reception history resources and the `receptions.history` channel (task 170); the log resources and the `logs.entries` channel (task 156); the alert resources and the `alerts.events` channel (task 315); the read resources of the external API (task 364). HTTPS, the trusted proxies and the certificate resources (124); WebSocket security (120); request rate
limiting and sign-in throttling (121). Not delivered: every other endpoint and channel.

## Server

`ApiServer` implements `swr_core::Service` and is started by the composition root after the other
services, so it stops first.

- **Listening.** `plan(&Network)` decides the address and the access rules from the
  configuration ([configuration.md](../operations/configuration.md)). The default is `0.0.0.0:8790`
  and the configured address is always used (ADR-031; the loopback fallback of task 116 was
  removed). While a non-loopback address is used, `Host`
  headers with an IP literal are accepted. The exception of ADR-016 (opt-in, client network list,
  NET-8) was removed by task 116. The server passes the client address to the handlers
  (`ConnectInfo`) for the security log.
- **Transport** (task 124). `ListenPlan::prepare_tls` reads the operator's certificate or loads or
  creates the generated one (`src/tls.rs`, rustls with the `ring` provider, `rcgen` for the
  certificates); with `network.https` other than `off` the server serves HTTPS on the listen port
  through `TlsListener` (the handshake of each connection runs in its own task, with a 10 s limit and
  at most 128 at once) and fails the start when the certificate was not prepared, never serving plain
  HTTP instead. `network.httpRedirectPort` starts a second plain HTTP listener (`src/redirect.rs`) that
  answers `307` to the `https` address of an allowed `Host` and `421` to any other. The
  composition root prepares the plan before the services (`listen_plan` in `run.rs`): a failure exits
  with the startup code (4). Details: [network-security](../security/network-security.md#native-https).
- **Address for a phone** (task 444). `ListenPlan::prepare_phone_tls` prepares the generated certificate and `ApiServer` serves a second
  router over `TlsListener` on `network.phoneHttpsPort`, its context differing only in certificate and transport rules
  ([network-security](../security/network-security.md#https-address-for-a-phone)).
- **Request route** (task 124, `src/route.rs`). `RequestRoute::resolve` reads the TCP peer and the
  forwarding headers against `network.trustedProxies` (`TrustedProxies`), once per request, in the
  outermost layer: client address (right to left over `X-Forwarded-For` or `Forwarded`, skipping
  trusted proxies), scheme, forwarded host, and the "from the machine itself" verdict of first access.
  The result is a request extension (`RequestRoute`) for the handlers, and a secure request also gets
  the `SecureTransport` extension (session cookie name and `Secure`). Forwarding headers from a peer
  that is not a trusted proxy are ignored
  ([network-security](../security/network-security.md#reverse-proxy)).
- **Certificate resources** (task 124, `src/certificate.rs`, public): `GET /api/v1/system/certificate`
  (`https` `off`/`files`/`generated`, `secure` for this connection, `certificate` with `source`,
  `fingerprintSha256`, `authorityFingerprintSha256`, `names`, `notAfter`, `authorityDownload`, and `phonePort`, task 444, additive) and
  `GET /api/v1/system/certificate/authority` (the PEM of the authority as `satwebreceiver-authority.crt`,
  `404 api.not_found` when the certificate is not a generated one). Neither reads a private key.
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
3. **Header and query size.** Request target plus headers over 16 KiB answer `431
   api.headers_too_large`; a query string over 4 KiB (`ApiLimits::max_query_bytes`) answers `414
   api.query_too_long` (task 119).
4. **`Host` check** (NET-3): allowed are `localhost`, loopback addresses, the listen address, the names
   in `network.allowedHosts` and, while a non-loopback address is used, any IP literal; otherwise (also when absent or
   repeated) `421 api.host_not_allowed`, before routing. The name checked is the one a trusted proxy
   forwards (`X-Forwarded-Host`, `Forwarded: host=`) when there is one, else `Host`.
5. **`Origin` check** (NET-4): `POST`, `PUT`, `PATCH`, `DELETE` and the WebSocket handshake need an
   `Origin` with the scheme of the connection (`https` when the server speaks HTTPS or a trusted proxy
   says the request was HTTPS, `http` otherwise) and an allowed host; otherwise `403
   api.origin_not_allowed`. No `Access-Control-*` header is ever sent. `Strict-Transport-Security` is
   added to the response of a secure request when the transport allows it (task 124).
6. **Body size and media type.** A declared body over 64 KiB answers `413 api.body_too_large` without
   being read; one without a declared length is cut at the limit by the body extractor. A `POST`,
   `PUT`, `PATCH` or `DELETE` with a body must be `application/json` (optionally `charset=utf-8`), else
   `415 api.unsupported_media_type` (API-6; `DELETE` since task 119). Every request body type refuses
   unknown fields. The duration limit also stops a body that never ends.
7. **Rate limit by client address** (task 121, `src/rate_limit/`): every request, the files of the
   interface included, is counted against its client address in the rate class its route declares;
   over the limit `429 api.rate_limited` with `Retry-After`, before the session check
   ([rate-limiting.md](../security/rate-limiting.md)).
8. **Session check** (task 116, [Authentication](#authentication)): while authentication is active,
   an `/api/` request outside the public list without a valid session cookie answers `401
   auth.not_authenticated`, the WebSocket handshake included. Task 362 adds the token rules to this
   layer (`src/authorization.rs`, [Bearer authentication](#bearer-authentication)):
   - Under `/api/external/` only a token is read: the session cookie is ignored, neither opens a route
     nor is cleared. No `Authorization: Bearer` header answers `401 auth.not_authenticated`; a malformed,
     repeated, unknown, expired or revoked token, or one in the query string, `401 auth.token_invalid`
     (the same answer for all); both with `WWW-Authenticate: Bearer`. A token without the scope of the
     route, or whose owner lost its permission, `403 auth.scope_missing` naming the scope.
   - Under every other `/api/` path (the WebSocket and the public routes included) a Bearer value that
     starts with `swrt_` is `403 auth.token_not_accepted`, valid or not, also beside a valid session; any
     other `Authorization` value is ignored.
   - Every refused token counts against its client address; past 30 a minute the answer is `429`,
     while a valid token of the same address is not affected.
9. **Rate limit by user or by token** (task 121, task 362): a request with a signed-in user is counted
   against the user too, so one account is limited across addresses; a request with a token is counted
   against the token, with limits of its own and not the owner's.
10. **Routing.** `/api/v1/...` goes to the endpoints. Any other path under `/api` answers `404
   api.not_found` and never falls through to the interface. A known path with another method answers
   `405 api.method_not_allowed` with `Allow`. Paths outside `/api` belong to the interface.
11. **Completion.** Errors get the JSON error body; every response gets the security headers
   (`Cache-Control: no-store` on `/api/` responses, except the thumbnails and the renditions, which set their own validated private caching) and `X-Request-Id`; the request is logged.

Limits are defined in one place, `ApiLimits` (`src/limits.rs`), and apply to every endpoint. The
review of every route against these controls, kept complete by a test:
[rest-review.md](../security/rest-review.md) (task 119).
Endpoints that will accept other media types (uploads) declare their own limit when they are added.

### Bearer authentication

Task 362, [ADR-041](../architecture/decisions/ADR-041-public-api.md) decisions 5 and 7.

- **Declaration.** A route takes a token only when it is declared with `Routes::get_external(path,
  scope, handler)`: the path must be under `/api/external/`, the method is `GET`, and the declaration
  (`RouteDecl::token`, `TokenAccess::Any` or `Scope`) carries the scope. The builder panics for a
  token route outside the prefix and for any other kind of route inside it, so the prefix is deny by
  default. Its `access` is `Access::Public` with a fixed reason, since no session is read.
- **Handlers** get the verified `swr_auth::ApiPrincipal` (token identifier, owner, scopes, present role)
  as a request extension; a token has no `Principal`, and `swr_auth::authorize` refuses it everywhere.
- **`Origin`.** Not needed for a `GET`; a change or the WebSocket handshake needs it as before, token or
  not, so a cookie never relaxes it. `Host` is checked as always. No CORS header.
- **Audit** in the `Security` category, within one budget of 20 a minute for the refusals of tokens
  (apart from the one of the sessions, the rest reported in one line): `API token refused` with the
  code, `key_id` (only when the token is known), the client and `METHOD path`. Creation, revocation,
  expiry, first use and use from another address come from `TokenEvent` through the authentication
  service of the application. The field is `key_id`, never one with `token` in its name, which the log
  drops. The log layer and the diagnostic bundle also replace the form of a token (`swrt_` and the
  characters that follow) wherever it appears in a message or a value, a path included.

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

### Authentication

Task 116 (`src/auth.rs`), over the `Authenticator` of `swr-auth` given with `ApiContext::with_auth`
([swr-auth.md](swr-auth.md)); without it the session state says `authenticationActive: false` and the other
resources answer `501 api.not_implemented`. Decisions: [authentication.md](../security/authentication.md).

| Method and path | Access | Request | Answer |
|---|---|---|---|
| `GET /api/v1/auth/session` | public | — | `200 {"authenticationActive": bool, "user": {"name", "role", "mustChangePassword"} \| null, "permissions": […], "setup": {"open": true, "codeRequired": bool}}`; `setup` only while no administrator exists (`codeRequired` is false only for a request from the machine itself); a cookie that names no session is cleared |
| `POST /api/v1/auth/setup` | public | `{"userName", "password", "setupCode"?}`, unknown fields refused | First access (task 173, [authentication.md](../security/authentication.md#first-access)): `200` as a sign-in with a new session cookie, the user being the new administrator; `403 auth.setup_code_invalid` (no, wrong, expired or used-up code from a request that is not local); `409 auth.setup_closed` once an administrator exists; `400 auth.invalid_user_name`, `400 auth.password_policy` (field `password`); `503 auth.busy` |
| `POST /api/v1/auth/sign-in` | public | `{"userName", "password"}`, unknown fields refused | `200 {"user": {"name", "role"}}` and a new session cookie (a session the request's cookie still named ends, `renewed`); `401 auth.sign_in_failed` for an unknown user, a wrong password or a disabled user alike; `400 auth.invalid_request` for an empty field, a user name over 64 characters or a password over 128 characters (checked before any hashing); `503 auth.busy` when the hashing queue is full; `429 api.sign_in_throttled` with `Retry-After` after too many failures of the address or the name, before any hashing (task 121, [rate-limiting.md](../security/rate-limiting.md#sign-in-throttling)) |
| `POST /api/v1/auth/sign-out` | public | no body needed | `204`; the session is removed on the server and the cookie cleared (`Max-Age=0`), with or without a session |
| `PUT /api/v1/auth/password` | session | `{"currentPassword", "newPassword"}` | `204` and a new session cookie: every session of the user ends and this client gets a new identifier (task 118); `400 auth.current_password_incorrect` (field `currentPassword`); `400 auth.password_policy` (field `newPassword`); `401 auth.not_authenticated`; `429 api.sign_in_throttled` as the sign-in |
| `POST /api/v1/auth/sign-out-everywhere` | session | no body needed | `204`; every session of the user ends, this one included, and the cookie is cleared (task 118) |

- **First access and "local"** (task 173). A request is local when its peer address is loopback and it
  carries none of `Forwarded`, `X-Forwarded-For`, `X-Forwarded-Host`, `X-Forwarded-Proto`, `X-Real-IP`;
  without connection information it is not local. Only the setup request and the `setup` member of the
  session answer depend on it. Success and refusals are logged in the `Security` category with the client
  address; the setup code never appears in an answer or a log line.
- **Password change required** (task 173). The authorization layer refuses every request of a session
  whose `mustChangePassword` is set, except `PUT /api/v1/auth/password` and
  `POST /api/v1/auth/sign-out-everywhere` (the public ones need no session), with
  `403 auth.password_change_required`.
- **Cookie** (task 118). `swr_session=<64 hexadecimal digits>; Path=/; HttpOnly; SameSite=Strict;
  Max-Age=<lifetime>`, host-only, over plain HTTP; `__Host-swr_session=…; …; Secure` for a request
  that carries the `SecureTransport` extension (put there by the outermost layer when the server speaks
  HTTPS or a trusted proxy reports `https`, task 124; over plain HTTP, `http://localhost` keeps working). The secure name wins
  when a request carries both. A refusal of a cookie that names no valid session clears it (the
  error envelope keeps the `Set-Cookie`). The token never appears in a body, a URL or the log.
- **Authorization** (task 117, `authorization.rs`). Routes are registered only through `Routes`
  (`get`/`post`/`put`/`delete` with an `Access`: a permission, `Access::Authenticated` or
  `Access::Public(reason)`); `api_routes()` is every endpoint with its access. One layer after
  routing looks up the matched path and method, resolves the subject (unrestricted while
  authentication is not active, anonymous without a valid session, the user otherwise), calls
  `swr_auth::authorize` and puts the `Principal` in the request extensions. No session → `401
  auth.not_authenticated`; no permission → `403 auth.forbidden`; an undeclared route → `403` and an
  error log entry, whatever the authentication state; an unknown API path or method needs a session
  before its `404`/`405`. Public: `GET /api/v1/auth/session`, `POST /api/v1/auth/sign-in`, `POST
  /api/v1/auth/sign-out`, `POST /api/v1/auth/setup`, `GET /api/v1/system/info`, `GET
  /api/v1/system/certificate`, `GET /api/v1/system/certificate/authority` and the interface files. The `Host` and
  `Origin` checks run first. The WebSocket handshake needs a session; each channel declares its
  permission (`ChannelSpec::new(name, policy, permission)`) and a subscription without it answers
  an `error` message `auth.forbidden`. The session and sign-in answers carry `permissions`. Refusals
  are logged in the `Security` category, at most `DENIAL_LOG_LIMIT` (20) per `DENIAL_LOG_WINDOW`
  (60 s). Full table: [authorization.md](../security/authorization.md).
- **Security log** (`Security` category, with the client address): `sign-in succeeded; session
  created` (user, session identifier, and whether the hash was renewed), `signed out everywhere`, `sign-in failed` (the user name only when the user exists; `sign-in
  failed for an unknown user name` otherwise), `signed out`, `password changed`, `password change
  refused`. Never a password, a token or a hash.
- **Bodies.** Passwords are read into a type whose debug output is redacted and handed to `swr-auth`;
  the request body is never logged.

### Administration (task 173)

`src/users.rs`, over the same `Authenticator`. While no administrator exists every one of these answers `409
auth.setup_required` (the first administrator is created only by the first-access flow). Every change is logged in
the `Security` category with the acting user and the target, never a password. Access: [authorization.md](../security/authorization.md#routes).

| Method and path | Access | Request | Answer |
|---|---|---|---|
| `GET /api/v1/users` | `administration.view` | — | `200 {"users": [{"id", "name", "role", "enabled", "createdAt", "lastSignInAt", "mustChangePassword", "sessions"}], "roles": ["viewer", "operator", "admin"]}`; `sessions` counts the live ones |
| `POST /api/v1/users` | `users.manage` | `{"userName", "role", "password", "mustChangePassword"?}` (default `true`) | `201` with the user; `409 auth.user_exists`; `400 auth.invalid_user_name`, `auth.password_policy`, `auth.invalid_request` (field `role`, code `auth.invalid_role`) |
| `PUT /api/v1/users/{id}/role` | `users.manage` | `{"role"}` | `204`; every session of the user ends; `409 auth.last_administrator`; `404 auth.user_not_found` |
| `PUT /api/v1/users/{id}/enabled` | `users.manage` | `{"enabled"}` | `204`; disabling ends every session; `409 auth.last_administrator` |
| `PUT /api/v1/users/{id}/password` | `users.manage` | `{"password"}` | `204`: a reset; the user must choose a new password at the next sign-in and every session of the user ends; `400 auth.password_policy` |
| `DELETE /api/v1/users/{id}` | `users.manage` | — | `204`; `409 auth.last_administrator` |
| `DELETE /api/v1/users/{id}/sessions` | `users.manage` | — | `200 {"revoked": n}` |
| `GET /api/v1/sessions` | `administration.view` | — | `200 {"sessions": [{"id", "userId", "userName", "createdAt", "lastUsedAt", "expiresAt", "clientAddress", "userAgent", "current"}]}`: the live sessions, newest first; never a token or its hash; `current` marks the caller's own |
| `DELETE /api/v1/sessions/{id}` | `users.manage` | — | `204`; `404 auth.session_not_found` when it is not live |
| `DELETE /api/v1/sessions` | `users.manage` | — | `200 {"revoked": n}`: every live session except the caller's own |

A revoked session is refused at once on REST (`401`) and at the WebSocket handshake; the open connections of the
session are closed by task 120 on the `SessionEnded` event.

### `GET /api/v1/system/info`

System information; read-only, from real data. Public. Response `200`:

| Field | Type | Meaning |
|---|---|---|
| `name` | text | Product name, `SatWebReceiver` |
| `version` | text | `MAJOR.MINOR.PATCH`, the same value the interface shows (workspace version, mirrored in `frontend/package.json`; a test keeps them equal) |
| `build` | object | `number` (integer), `revision` (short commit hash, `-dirty` when the tree had changes, `unknown` outside Git), `kind` (`ci` or `local`) |
| `state` | object | Standard state of the system: `state` (exact name), `reason` (`{code, message}` or `null`), `since` (RFC 3339 UTC, milliseconds). `Running` normally |
| `startTime` | text | RFC 3339 UTC with milliseconds |
| `uptimeSeconds` | integer | Seconds since the start, from a monotonic clock |
| `os` | object | `name` and `version`, each text or `null` |
| `architecture` | text | Architecture of the binary (`x86_64`, `aarch64`) |
| `hardwareModel` | text or `null` | Model as the platform reports it |
| `timeZone` | text or `null` | IANA name of the time zone of the server; the interface writes its clock beside the times in UTC |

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
| `GET /api/v1/pipelines/{name}/chain` | The signal chain of the instance (task 413, [below](#signal-chain)). `404 pipeline.unknown_instance`; `501 api.not_implemented` without the chain source or for an instance whose protocol has no chain layout |
| `POST /api/v1/pipelines/{name}/start`, `/stop`, `/restart` | The detail after the command. Start of a running instance and stop of a stopped one are successes. A successful command records the intended state (`running`; `stopped` after a stop) for the recovery after an unexpected shutdown ([recovery](../operations/recovery.md#operating-state), task 342) |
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

#### Signal chain

Task 413. `src/chain.rs`: `GET /api/v1/pipelines/{name}/chain` (`pipelines.view`) and the channel `pipelines.chain`
(`pipelines.view`). The server derives the chain from counters the stages and the engine already keep, once per
read, on the monitoring side ([swr-pipeline](swr-pipeline.md#signal-chain)); `swr-api` only reads a
`ChainSource` that the composition root provides. The answer:

`{instance, pipeline, run, running, stages: [{stage, state, unit, in, out, outDerived, lost, dropped, pending, produced, events}]}`

- `stage`: `receiver` (samples), `demodulator` (samples), `frame-sync` (frames), `error-correction` (frames), `packets`,
  `files`, `images`, `storage` (products), in the order of the signal; a protocol lists the stages it has. `unit` is
  the unit the stage **receives**.
- `state`: `counting`, or `notImplemented` (the stage exists in the protocol but no counter feeds it: `storage`
  today, and `images` of a pipeline that does not declare `images_received`). Then every number is `null`.
- `in`, `out`, `pending`: `null` while the pipeline never ran or the stage does not count that number. `out` is the part
  of `in` that was used. `outDerived: true` when the stage counts its losses but not what it passed on, so `out` is
  `in − lost − dropped` (the error correction stages; frames in a queue between two stages count as passed).
- `lost`, `dropped`: lists of `{reason, count}`, or `null` when the stage does not count them (**not zero**: a stage that
  does not count its losses says so). `lost` is damage (`uncorrectable`, `sequence_gap`); `dropped` is what a setting
  left out on purpose, and no stage counts it yet, so it is `null` everywhere. The reasons are fixed identifiers.
- `produced`: what the stage produces when it changes unit (the demodulator: `{count, unit: "symbols"}`).
- `events`: counts that are not part of the balance: `queue_gaps` (receiver), `sync_losses`, `sync_slips`,
  `markers_with_errors` (frame synchronization).
- Where every term is counted, `in = out + sum(lost) + sum(dropped) + pending`; the tests check it on the replayed
  passes of GOES HRIT and Meteor LRPT and on the synthetic HimawariCast recording.

**Channel `pipelines.chain`.** Data: `{"instances": [<the answer above for each instance with a chain layout>]}`. `Latest`,
snapshot on subscription, at most one message per second, **only while a client is subscribed** (the source is not read
otherwise) and only when the chain changed. The channel `pipelines.eye` of the style reference is **not offered**: no
demodulator gives an eye diagram, so the interface shows that option as `unsupported`.

**Constellation feed.** `pipelines.constellation` (task 228) gains `modulation` (`bpsk` or `qpsk`) and serves the symbols
of Meteor LRPT (QPSK, ideal points at `(±1, ±1)` after the normalization by the component amplitude, MER calculated on
the QPSK decision) as well as GOES HRIT; HimawariCast has no feed yet. It remains bounded (1 024 points, 200 ms,
under 3 KiB, `Latest`) and copies nothing without a subscriber. **Spectrum feed:** `spectrum.frames` is unchanged
and meets the widget (a width and a rate per subscription, binary frames, drop-oldest of the device); a widget never
connects or tunes a receiver.

**Cost** (`cargo bench -p swr-api --bench chain`): see the table in [swr-pipeline](swr-pipeline.md#signal-chain).

### SDR devices

Task 204. Source: the `ConnectionManager` of [swr-device.md](swr-device.md) (which holds the device manager),
given to the context with `ApiContext::with_sdr(SdrServices::new(connections))`; without it every resource answers
`501 api.not_implemented`. The JSON is built in `src/sdr/` (`swr-device` and `swr-sdr-hal` know no JSON). The
resources read the list the device manager keeps as a snapshot and its worker queues; anything that can wait for a
driver or a device runs in the blocking pool, and nothing here runs on an acquisition thread or opens a device that
is in use ([data-flow.md](../architecture/data-flow.md)). The commands (connect, disconnect, settings) and the status
are task 159, [below](#sdr-device-control). Contract version: `/api/v1`; both tasks only add resources and channels.

| Resource | Answer |
|---|---|
| `GET /api/v1/sdr/devices` | `revision`, `lastScan`, `scanIntervalSeconds` and `devices`: the detected devices in the order of the device manager, then the configured devices that are not detected. Each: `id`, `driver`, `manufacturer`, `model`, `serial` (masked, below), `firmware` (always `null`: no driver reports one yet), `simulated`, `stableIdentifier`, `detected`, `configured` (the device has an entry in `sdr.devices`), `availability` and `capabilities` (`live`, `lastKnown` or `unknown`). Also `drivers`: `id`, `state`, `reason`, `devices` and `scanPostponed` for every known driver |
| `GET /api/v1/sdr/devices/{id}/capabilities` | `device`, `source` (`live`: read now from the open device; `lastKnown`: read earlier since the application started; `unknown`), `observedAt` and `capabilities`, which is `null` for `unknown`: nothing is guessed from the model. Never opens a device |
| `POST /api/v1/sdr/devices/{id}/probe` | Reads the capabilities of a detected device that nobody owns by opening it briefly ([probe](swr-device.md#capability-cache-and-probe)); answers as the capability resource, with `source: "probed"`. A device that is already open answers from the open device (`live`) and stays connected |
| `POST /api/v1/sdr/devices/rescan` | Scans now and answers with the list after it plus `scan`: `added`, `removed`, `changed` and `postponedDrivers` (drivers whose scan was postponed because one of their units streams: their devices are shown as last seen) |
| `POST /api/v1/sdr/remote-sources/{id}/test` | Task 283. The connection test of a configured [remote source](#remote-sdr-sources): opens it once, reads what the server greets with and closes it. Administrator only |

`availability`: `state` is `free` (listed, nobody owns it), `owned` (connecting, connected, streaming or being
reconnected), `error` (the last open failed, or the unit was lost: `reason` has the driver's code) or `disconnected`
(configured, not detected: `manufacturer`, `model` and `lifecycle` are `null`, the station keeps no description of a
unit it does not see). `lifecycle` and `standardState` are those of the device manager; `owner` is
`{"pipeline": "<instance name>", "liveSettings": [...]}` when a pipeline instance that is initializing, running or in
warning reads the device, otherwise `null`. `liveSettings` (task 262, additive) is the subset of `gain`, `agc`,
`biasTee` that may change now under the pipeline ([below](#sdr-device-control), [ADR-029](../architecture/decisions/ADR-029-live-gain-of-a-pipeline-owned-device.md)); `[]` when none
may, and absent from a server before task 262 (an interface reads it as none).

`capabilities` is the contract of the driver as JSON: `revision`; `frequencies`, `sampleRates` and `bandwidths`
(`null`: not settable) as accepted-values sets `{"kind": "list", "values": [...]}` or `{"kind": "ranges", "ranges":
[{"min", "max", "step"}]}` in hertz or samples per second (`step` is `null` for a continuous range); `gain` with `stages`
(`name` and `scale`: `{"kind": "decibels", "values": <set in dB>}` or `{"kind": "index", "max"}`), `overall` (a set in
dB, or `null`) and `presets` (`name`, `maxIndex`); `agcModes` (empty: no AGC); `biasTee` (`supported`, `readback`,
`voltageMv`, `maxCurrentMa`, `limitations`: as the driver declares them, `null` when it does not); `temperatureSensor`;
`formats` (`format`, `resolutionBits`); `streamingChanges` (which settings the unit accepts while streaming) and
`deviceSettings` (`key`, `label`, `kind` (`bool`, `integer`, `float` or `choice`), `min`, `max`, `step`, `choices`,
`default`).

Every entry also has `remote` (task 283, additive): `null` for a unit on USB, a file or the simulator, and for a
remote source (ADR-034) `sourceId`, `name`, `protocol` (`rtltcp` or `spyserver`), `host`, `port`, `driverState` and
`driverReason` (the standard state of the driver of the protocol in this build: `Unsupported` or `Not Implemented`
means the source is listed but cannot be opened), `unreachable` (the reason the last attempt failed; `null` before any
attempt and after one that answered), `server` (`manufacturer`, `model` and masked `serial` of the receiver the server
served the last time it answered, from `sdr.devices.<id>.remoteIdentity`; `null` before the first answer), `attempt`
(the reconnection attempts since the source was lost, 0 when it is not reconnecting) and `nextAttemptInMs` (the time
left to the next attempt when the answer is made, from the clock of the device manager; `null` when none is awaited).
A remote entry has no serial and empty `manufacturer` and `model` until a server answered. The list is published again
at each state change and at each `ReconnectAttempt`, so the interface counts the seconds down on its own from
`nextAttemptInMs`. A remote source is listed whether or not it has an entry in `sdr.devices` (`configured` says that).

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

#### Remote SDR sources

Task 283, [ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md); `src/sdr/remote.rs`.

- **Configuration.** Read and written as `sdr.remoteSources` through the [configuration](#configuration) resources:
  `PUT /api/v1/config/sections/sdr` with `config.change` (the administrator), every invalid entry refused with its path
  (`sdr.remoteSources.0.host`). The `SaveCheck` of the composition root refuses removing or changing the host, port,
  protocol, timeouts or options of a source that is connected with `409 device.remote_source_in_use`; a name or a
  reconnection policy changes at once. A saved source is listed at once (a rescan is requested).
- **Test connection.** `POST /api/v1/sdr/remote-sources/{id}/test` (`id` is the source's identifier in
  `sdr.remoteSources`), permission `config.change`, rate class `Heavy`. It opens the **saved** source once with its own
  timeouts through the capability probe of the device manager ([swr-device.md](swr-device.md#remote-sources)), reads the
  server's identity and closes the connection; nothing stored for the source is applied and nothing is persisted. It
  never connects to an address the request carries (rule NET-9), and one test runs at a time per source (a second one
  meets the owned device). It holds one of the `sdr.maxConnectedDevices` places while it lasts and is bounded by the
  source's connect timeout plus 5 s. Answer `200` `{sourceId, protocol, host, port, ok, elapsedMs, server, reason}`:
  `ok: true` with `server` (`manufacturer`, `model`, masked `serial`: for rtl_tcp the tuner type and gain count of the
  greeting, for SpyServer the device type and serial), or `ok: false` with `reason` (`code` of the driver, for example
  `sdr.connection_refused`, `sdr.connection_timeout`, `sdr.name_unresolved`, `sdr.device_busy` for a server that did not
  greet, `sdr.protocol_error`, `sdr.driver_not_compiled`, or `device.not_responding`): a server that cannot be reached is
  an answer, never an error of the request, and no byte the server sent is echoed. Errors of the request: `404
  device.not_listed` (no such source), `409 device.already_connected` (the source is in use), `409 device.limit_reached`
  (no place for the test). A failed test leaves the device's last reason (`Failed`) and its reachability, like any
  failed open, and never starts a reconnection.

**Channel `sdr.devices`.** Data: `event` (`devicesChanged`), `detected` and `removed` (the identifiers that entered and
left the list since the previous message) and the same JSON as `GET /api/v1/sdr/devices`. Drop policy `Latest` with a
message on subscription; published after each change of the device list, of the state of a device and of the pipeline
that owns one, at most once per interface update interval. The whole list is authoritative: a client that missed a
message still has the right list.

### SDR device control

Task 159. The detail, the status and the commands of one device, on the services of [SDR devices](#sdr-devices)
(`src/sdr/control.rs` and `status.rs`). The API never touches a driver: every command goes through the
`ConnectionManager` of [swr-device.md](swr-device.md), whose worker serializes the commands of a device and bounds each
by the command timeout (the open timeout for connect). The handler waits in the blocking pool, so a device that does not
answer costs a request `503 device.not_responding` after that timeout, never an open-ended request and never a runtime
worker. Contract version: `/api/v1`, additive. Identifiers, `404 device.not_listed` and the masking of serials are those
of the resources above.

| Resource | Answer |
|---|---|
| `GET /api/v1/sdr/devices/{id}` | The detail: `device` (the entry of the list) and `status` (below) |
| `GET /api/v1/sdr/devices/{id}/status` | The status alone. Read from the last snapshot of the open device (refreshed every status interval, 1 s by default): it never waits for the device |
| `POST /api/v1/sdr/devices/{id}/connect` | Opens a detected device and owns it; the settings stored for it are applied, with the Bias-T off. The detail after the command |
| `POST /api/v1/sdr/devices/{id}/disconnect` | Stops the stream, releases the device and cancels a reconnection; succeeds for a device nobody owns. The detail after the command |
| `PUT /api/v1/sdr/devices/{id}/settings` | Changes settings of the open device (below). The detail after the change |

**Status.** `device`; `state` (`lifecycle` of the device manager, `standardState`, `reason`; all `null` for a configured
device that is not detected); `settings` (the settings the driver reports as applied, `null` while the device is not open
or was never configured): `frequencyHz`, `sampleRateSps`, `bandwidthHz` (the bandwidth the driver chose when none was
asked; `null` without a bandwidth setting), `gain` (one of `{"overallDb"}`, `{"stages": [{"stage", "db", "index"}]}` with
`db` or `index` set, or `{"preset", "index"}`), `agc` (`{"mode"}`, a `null` mode is off), `biasTee`, `format` and
`deviceSettings`; `stream` (counters of the acquisition stage since the connection: `blocks`, `samples`, `samplesLost`,
`discontinuities`, `interruptions`, `retunes`, `exhaustedBlocks`, `exhaustedSamples`, `timingGaps`, `timingLostSamples`
(an estimate), `readTimeouts`, `throughputSps`; `null` while not owned); `sampleLoss` (the counters of the driver, one
per origin `reportedByLibrary`, `detectedByDriver` or `notObservable`, with `events` and `samples`, `null` when the unit
cannot count; the whole field is `null` until the driver's status was read); `temperature` (`supported`: whether the unit
has a sensor, `null` while its capabilities were never read; `valueC`: the last reading in degrees Celsius, `null`
without a reading); `biasTee` (`support`: `supported`, `unsupported` or `unknown` (the device is not open); `enabled`;
`provenance`: `read_back`, or `commanded` when the unit cannot report it and the last command is shown; `storedChoice`);
`reconnectAttempts`; `readOnly` (task 282/283, additive: `true` while another client controls a SpyServer, so the
settings shown are the server's and every setting command is refused with `sdr.read_only`; always `false` for a unit on
USB); `remote` (task 283, additive; `null` for a device that is not a remote source): `nextAttemptInMs` (as in the list)
and `receivedBytesPerSecond` (the samples per second of the stream times the bytes of a sample of the format applied,
measured on the station's side; `null` while nothing is received or the rate is not yet measured); `lastError` (the last error of a device operation since it was opened; a device that was just
connected may show the refusal of the Bias-T switch-off the manager sends before the first configuration). A value that
is not known is `null`, never a guess; `unsupported` is the standard `Unsupported` state of a feature the unit does not
have.

**Settings request.** Fields to change; the others keep their value; at least one; unknown fields are refused.
`frequencyHz` and `sampleRateSps` (whole numbers), `bandwidthHz` (a whole number, or `null` to let the driver choose),
`gain` (exactly one of `{"overallDb"}`, `{"stages": [{"stage", "db"} or {"stage", "index"}]}` (1 to 16 stages) and
`{"preset", "index"}`), `agc` (`{"mode": "<mode of the capabilities>"}`, or `{"mode": null}` for off) and `biasTee`
(the operator's explicit decision: it is stored and applied again on connect and reconnect, the
[Bias-T policy](swr-device.md#bias-t-policy)). The setters of a device need a configured device, so one that was never
configured (`status.settings` is `null`) needs `frequencyHz`, `sampleRateSps` and `gain` in the first request, which
applies them as one `Configure` (the others take their neutral value: the driver's bandwidth, AGC off, Bias-T off, the
first format of the capabilities); a request without them is `400 api.field_required` with one entry of `fields` for each
missing one. On a configured device the request is validated as a whole against the capabilities the open device reports
now and the state of its stream, with the rules of the HAL ([swr-sdr-hal.md](swr-sdr-hal.md#capability-detection)),
before anything is applied; then it is applied in the order sample rate, frequency, bandwidth, gain, AGC, Bias-T. A step
the device then fails stops the change: the steps before it stay applied and the failure names the field (read the detail
for the state). Settings are persisted as the device manager persists them.

**Refusals.** Each field the device refuses is an entry of `fields` (`field`: `frequencyHz`, `sampleRateSps`,
`bandwidthHz`, `gain`, `agc` or `biasTee`; `code` of the device; `message` with what was asked and what the device
accepts, at most 8 values listed); the first one is the error itself.

| Error | Status | When |
|---|---|---|
| `sdr.unsupported` | 422 | The unit lacks the feature (bandwidth, AGC, Bias-T, an overall gain or a preset it does not have) |
| `sdr.out_of_range` | 400 | A value outside what the unit accepts; the message lists what it accepts |
| `sdr.invalid_state` | 409 | A setting that cannot change while the stream runs (the unit's `streamingChanges`) |
| `api.device_owned_by_pipeline` | 409 | A running pipeline instance reads the device and the request asks for what it does not allow ([live settings](#live-settings-under-a-pipeline)): disconnect, frequency, sample rate, bandwidth, or a gain, AGC or Bias-T change the rule refuses now. The request is refused whole; the message names the pipeline and `fields` has one entry per refused field with the reason. Stopping the pipeline lifts the refusal. Reading is never refused |
| `api.field_required` | 400 | A device that was never configured lacks `frequencyHz`, `sampleRateSps` or `gain` |
| `device.not_connected` | 409 | The device is not open (also a settings change on a detected device) |

#### Live settings under a pipeline

Task 262, [ADR-029](../architecture/decisions/ADR-029-live-gain-of-a-pipeline-owned-device.md) (`src/sdr/live.rs`). While a pipeline instance reads a device, the settings request
accepts `gain`, `agc` and `biasTee`, alone or together, and nothing else: a request with `frequencyHz`, `sampleRateSps` or
`bandwidthHz` is refused whole (the pipeline was built for them), and so are disconnect and the first configuration. Each
live field is checked on its own, from the capabilities the open device reports and the settings applied:

| Field | Allowed when |
|---|---|
| `gain` | The unit has a gain that can be set, its driver declares `streamingChanges.gain`, and the AGC applied **after** the request is off (`{"agc": {"mode": null}, "gain": ...}` in one request is accepted) |
| `agc` | The unit declares AGC modes and its driver declares `streamingChanges.agc` |
| `biasTee` | The unit has a controllable Bias-T and its driver declares `streamingChanges.biasTee`; then the unchanged [Bias-T policy](swr-device.md#bias-t-policy) applies (operator command, stored choice, audit) |

A refused field is a `fields` entry of `409 api.device_owned_by_pipeline` with the reason (`it stays as the pipeline was
built for`, `the AGC is on and sets the gain itself`, `the receiver does not accept ... while it streams`, `the receiver
has no ...`). An allowed request takes the validated path of every other change (HAL validation, the device's worker,
the command timeout), so the acquisition never waits for it; the pipeline instance is not told and not restarted. The
same rule gives `owner.liveSettings`. Every applied change is recorded with the reception
([reception history](#reception-history), `setting-changes`).
| `device.already_connected`, `device.limit_reached` | 409 | Connect of an open device; no place left among `sdr.maxConnectedDevices` |
| `device.reconnecting`, `device.queue_full` | 503 | The device is being reconnected; it has too many pending commands |
| `device.not_responding` | 503 | The device did not answer within the timeout; for connect, the device becomes connected when the open finishes |
| `sdr.device_busy`, `sdr.permission_denied`, … | the class of each | The driver's own refusals of connect |

`api.malformed_body` (400) answers a body that is not the one above (a gain with two forms, a negative number, a name
over 64 characters). Commands are `POST` and `PUT`, so they need the `Origin` of the interface like every other change.

**Channel `sdr.status`.** Data: `{"event": "statusChanged", "devices": [<status>]}`: the status (as above) of every device
the manager owns, none when it owns none. Drop policy `Latest` with a message on subscription. Published after each
periodic snapshot of an owned device and each change of a device (state, settings, capabilities), at most once per
`interfaceUpdateIntervalMs`, whatever the number of devices. The device list and the state changes stay on `sdr.devices`.

**With the spectrum.** The control and the spectrum meet at the device: connect it here (a pipeline connects its own
source), tune it, then subscribe to `spectrum.frames`; the tap follows a retune made through these resources (its first
frame after it is flagged as a break) and ends when the device is disconnected. A client that subscribes to a device that
is not connected still gets `device.not_connected`: the spectrum starts a stream but never opens a device.

### Spectrum

Task 048. The spectrum of a device: its configuration over REST and its frames over the binary channel
`spectrum.frames`. Source: the spectrum service of [swr-dsp.md](swr-dsp.md#spectrum-service), given to the
context with `ApiContext::with_spectrum(spectrum)`; without it the resources answer `501 api.not_implemented`
and a subscription to the channel is refused with the same error. The device must be **connected** (by a
reception pipeline or the device control of task 159, [below](#sdr-device-control)): subscribing to the channel of a device that is
not connected is refused with `device.not_connected`; the spectrum starts the device's stream when nobody has
(the same way as the IQ recorder) and never stops it.

| Resource | Answer |
|---|---|
| `GET /api/v1/sdr/devices/{id}/spectrum` | `device`; `config` (`fftSize`, `window`, `framesPerSecond`: the default, 2 048 bins, `hann`, 15 per second within the platform profile, until changed; `averageMode` `off` by default, `averageCount` 8 and `averageTimeConstantMs` 1 000, the parameter of each mode); `limits` (`fftSizeMin`, `fftSizeMax` and `maxFramesPerSecond` from the profile, `windows`, `averageModes` (`off`, `block`, `exponential`), `averageCountMin`/`averageCountMax` (2 to 256), `averageTimeConstantMinMs`/`averageTimeConstantMaxMs` (10 to 60 000), `widthMin`, `widthMax`, `widthDefault` of the channel); `format` (`version` of the binary format, `floorDb`, `stepDb` of the quantization); `status` of the tap (`running`, `consumers`, `sampleRateHz`, `centerFrequencyHz`, `framesPublished`, `blocksLost`, `discontinuities`). `404 device.not_listed` for a device that is neither detected nor configured |
| `PUT /api/v1/sdr/devices/{id}/spectrum` | Body `{"fftSize"?, "window"?, "framesPerSecond"?, "averageMode"?, "averageCount"?, "averageTimeConstantMs"?}`: the fields to change (unknown fields refused); answers like `GET`. `429 dsp.fft_size_not_allowed` (not a power of two in [16, `fftSize` of the profile]) and `429 dsp.fft_rate_not_allowed` (0 or above the profile's `fftMaxFramesPerSecond`) are the class of a limit of the platform profile; an unknown `window` or `averageMode`, or a value of the wrong type, is `400 api.malformed_body`; an `averageCount` or `averageTimeConstantMs` outside the limits is `400 dsp.invalid_parameter` (the averaging, [swr-dsp.md](swr-dsp.md#spectrum-service), restarts when it changes: the next frame is flagged as a break). A refused change keeps the configuration; an accepted one is applied to a running tap at its next block (the first frame after it is flagged as a break). Held in memory: not persisted |
| `GET /api/v1/sdr/devices/{id}/signal-quality` | Task 055. `device`; `provenance` (always `calculated`) and `method` (`spectrum-band-snr`); `thresholds` (`weakSnrDb` 3, `usableSnrDb` 8, `goodSnrDb` 15, `occupiedMinSnrDb`, `occupiedFraction`, `noiseCutDb`, `minBandBins`); `band` (`centerHz`, `bandwidthHz`) or `null`; `measurement` or `null`: the latest frame measured (`time`, `frameSequence`, `band` with the `centerHz`, `bandwidthHz` and `bins` actually measured, `channelPowerDbfs`, `noisePowerDbfs`, `noiseDensityDbfsHz`, `snrDb`, `occupiedBandwidthHz` or `null`, `level` `none`/`weak`/`usable`/`good`). `measurement` is `null` while no band is selected, nobody watches the device (its spectrum tap does not run) or no frame was measured yet. For the consumers that do not watch the frames (the dashboard SDR block, the alignment tools). `404 device.not_listed` |
| `PUT /api/v1/sdr/devices/{id}/signal-quality` | Body `{"centerHz", "bandwidthHz"}` (absolute hertz, both required, unknown fields refused): selects the band to measure; answers like `GET`. A center or width that is not a positive finite number is `400 dsp.invalid_parameter`; a missing field or a value of the wrong type is `400 api.malformed_body`. Applied to a running tap at its next frame without restarting its FFT. Held in memory: not persisted |
| `DELETE /api/v1/sdr/devices/{id}/signal-quality` | Clears the band (the frames stop carrying a measurement); answers like `GET`; clearing no band is not an error |

**Channel `spectrum.frames`.** One channel for every device (the device is a parameter): the identifier of a
device holds `:` and capital letters, which a channel segment cannot, so the `spectrum.<deviceId>` of the
conventions became `spectrum.frames` with `params.device`. A binary channel (it answers `subscribed` with a
`binaryId`), drop policy `Latest` (latest frame wins), no snapshot. A client has **one** subscription; to change
its parameters it unsubscribes and subscribes again.

| `params` | Meaning |
|---|---|
| `device` (required) | Identifier of the device, as in the resources |
| `width` | Bins the client wants, 16 to 8 192, default 1 024. Each frame is reduced to it by taking the maximum of the FFT bins that share an output bin ([swr-dsp.md](swr-dsp.md#spectrum-service)); a client that asks for more bins than the FFT has gets the FFT's bins, never interpolated ones |
| `maxFps` | Most frames per second the client wants, a whole number from 1 to the profile's `fftMaxFramesPerSecond` (above it: `dsp.fft_rate_not_allowed`). Default: every frame the spectrum computes |

Refusals (an `error` message with the `id` of the request, the connection stays open): the parameters that are
missing or not valid are `api.ws_malformed_message` with `fields` `params.device`, `params.width`,
`params.maxFps`; `maxFps` above the profile `dsp.fft_rate_not_allowed`; the device's own error
(`device.not_connected`, `device.subscriber_limit`, …); `dsp.spectrum_limit` (four devices already have a tap);
`api.ws_already_subscribed`; `api.not_implemented`.

**Delivery.** The tap computes one frame per FFT and publishes it once; the forwarder of the API gives it to each
subscribed client of its device:

1. **Rate gate per client.** A frame is not sent when less than 0.9 intervals of `maxFps` have passed since the
   last one sent to that client (a tenth of tolerance for jitter), so the rate is *at most* `maxFps`.
2. **Degradation.** The treatment the load gives to secondary visuals ([data-flow.md](../architecture/data-flow.md#consumer-classes))
   sets a stride over the frames that passed the gate: every frame at `full`, every second at `reduced`, every
   fourth at `minimal`. This is on top of the tap's own thinning (one block in 2 or 4 reaches the tap), so the
   rate falls first and the acquisition is untouched. A break flagged on a frame that is not sent reaches the
   client on the next frame it gets.
3. **Resolution per width.** The frame reduced to a width is shared by the clients that asked for that width
   (one reduction and one buffer, `Arc`), so the cost does not grow with the number of clients of the same screen.
4. **Latest frame wins.** The message goes to the one slot the client has for the channel and replaces the frame
   it has not read: a client that does not read holds one frame, whatever the rate, and is told how many it lost
   (`dropped` in the header). The server's memory does not grow with a slow client; the connection is closed by the
   write timeout like any other.

The forwarder reads the frames from a bounded queue of 8; a frame it cannot take in time is lost and counted
(`frames_lost`). Counters (`Hub::spectrum_stats`): `frames_received`, `frames_sent`, `frames_rate_limited`,
`frames_degraded`, `frames_lost`. Taking a lease on the tap may wait for the device's worker, so it runs in the
blocking pool. The tap stops when the last client unsubscribes or disconnects; when the device is released the
frames simply stop (the client sees the state in `sdr.devices` and subscribes again).

#### Spectrum frames

Binary message, little-endian, **version 3** (task 055; versions 1, task 048, and 2, task 052, are still read by the reference reader and the interface). The header of every binary frame
([api-conventions.md](../architecture/api-conventions.md#binary-frames)), 20 bytes, with kind `1` (spectrum frame)
and `time` the moment the frame was queued, then the payload:

| Offset | Size | Field |
|---|---|---|
| 20 | 8 | `f64` center frequency of the device, hertz |
| 28 | 8 | `f64` span, hertz: the sample rate; the bins cover the center ± span/2 |
| 36 | 8 | `u64` capture time of the frame, microseconds since the Unix epoch |
| 44 | 8 | `u64` frame sequence of the spectrum since its tap started; it counts the frames the tap computed, so a gap is a frame this client was not sent (rate gate, degradation, replacement) |
| 52 | 4 | `u32` bin count of this frame (the bytes that follow the header) |
| 56 | 4 | `u32` bins of the FFT the frame was reduced from |
| 60 | 4 | `f32` level of the value 0, dBFS (`floorDb`, −120) |
| 64 | 4 | `f32` dB per step (`stepDb`, 0.5) |
| 68 | 1 | `u8` flags: bit 0 = discontinuity (samples were lost, the device was retuned, or the FFT was reconfigured just before this frame, or before one that was not sent); bit 1 = the quality block holds a measurement (version 3) |
| 69 | 1 | `u8` signal quality level (version 3): 0 `none`, 1 `weak`, 2 `usable`, 3 `good`; zero without a measurement |
| 70 | 2 | reserved, zero |
| 72 | 4 | `f32` noise floor estimate, dBFS (version 2): the median of the bins of the (averaged) spectrum at the full FFT resolution, before quantization and reduction ([swr-dsp.md](swr-dsp.md#spectrum-service)) |
| 76 | 8 | `f64` center of the band measured, hertz (version 3; the quality block, offsets 76 to 107, is zero without a measurement) |
| 84 | 4 | `f32` width of the band measured, hertz: the band selected, cut to the span and to whole FFT bins |
| 88 | 4 | `f32` channel power, dBFS (signal plus noise in the band) |
| 92 | 4 | `f32` noise power in the band, dBFS |
| 96 | 4 | `f32` noise density, dBFS per hertz |
| 100 | 4 | `f32` SNR, dB (signal power over noise power in the band) |
| 104 | 4 | `f32` occupied bandwidth (99 % of the signal power), hertz; not a number when the SNR is too low to tell |
| 108 | bin count | one `u8` per bin, ascending frequency: `dBFS = floorDb + value · stepDb` |

A message is `108 + bin count` bytes (1 132 for the default width). **Version 2** ended the header at offset 76 (`76 + bin count` bytes) and **version 1** had no noise floor either (the bins started at offset 72); a reader tells them apart by the first byte and takes the noise floor as absent in version 1 and the quality block as absent in versions 1 and 2. The quality block describes the band selected with `PUT /api/v1/sdr/devices/{id}/signal-quality` ([swr-dsp.md](swr-dsp.md#signal-quality)); every value is calculated from the spectrum, none is a hardware measurement. The server sends version 3 only. Bin `i` of `N` source bins is at
`center + (i − N/2) · span / N` hertz (DC at `N/2`); an output bin of a reduced frame `j` of `W` covers the source
bins `⌊j·N/W⌋ … ⌊(j+1)·N/W⌋`. A reader refuses a version it does not know and a length that does not match the bin
count. `swr_api::decode_message` is the reference reader used by the tests; `encode_payload` writes the payload.
The format is versioned by the first byte: a change that is not additive raises it.

### Recordings

IQ recordings (task 064, [swr-dsp](swr-dsp.md#iq-recording)); `501 api.not_implemented` until the
composition root injects them (`ApiContext::with_recordings`). Start and stop run in the blocking pool.

| Endpoint | Meaning |
|---|---|
| `GET /api/v1/recordings` | `{recordings: [...], maxSizeMib, maxDurationSeconds, minFreeMib}`: every recording, newest first, each `{id, device, state, started, datatype, sampleRate, samples, bytes, losses, stopReason}`, and the default limits |
| `POST /api/v1/recordings` | Body `{"device": "<device id>", "maxSizeMib"?: n, "maxDurationSeconds"?: n}` (unknown fields refused): `201` with the recording. Errors: the device's own (`device.not_connected`, …), `409 dsp.recording_busy`, `dsp.recording_limit`, `dsp.recording_low_space`, `400 dsp.recording_invalid_limit` |
| `POST /api/v1/recordings/{id}/stop` | The recording, finalized; `404 dsp.recording_not_found`; `503 dsp.recording_stop_timeout` when the writer did not finish within 10 s (the recording completes in the background and is listed afterwards; no summary is invented) |

### Storage status

The state of the product store (task 087, [swr-storage](swr-storage.md#product-store),
[storage.md](../operations/storage.md)); `501 api.not_implemented` until the composition root injects the store
(`ApiContext::with_storage`). It answers from memory: no disk or database call.

| Endpoint | Meaning |
|---|---|
| `GET /api/v1/storage/status` | `{state, reason, layoutVersion, productsDirectory, space: {freeBytes, minFreeBytes, level}, counters: {stored, storedBytes, duplicates, renamed, notStored, rejected, abandoned, referenced, unreferenced, failedAttempts, orphansRemoved}, queue: {queued, capacity, queuedBytes, maxQueuedBytes, refused}, lastStored}`. `state` is the standard state name (`Running`, `Warning`, `Error`, `Stopped`) with `reason: {code, message}` (`storage.insufficient_space`, `storage.low_space`, `storage.write_failing`, `storage.reference_failing`) or `null`; `space.level` is `unknown`, `ok`, `low` or `exhausted`; `freeBytes` is `null` when the volume cannot be measured; `lastStored` is a UTC time or `null` |

`productsDirectory` is relative to the data directory and `dataRoot` is gone since task 119: no answer carries an absolute server path ([rest-review](../security/rest-review.md)). No interface screen read either.

### Retention

Task 171 ([swr-storage](swr-storage.md#retention), [retention.md](../operations/retention.md)); `501 api.not_implemented`
until the composition root injects the retention (`ApiContext::with_retention`). Policy changes go through the
validation gate of the configuration (`ConfigManager::apply_document`): a refused policy is `400 config.validation_failed`
with one `fields` entry per problem at `storage.retentionPolicies.<id>.<option>`. Contract test
`crates/swr-api/tests/retention.rs`.

| Endpoint | Meaning |
|---|---|
| `GET /api/v1/storage/retention` | `{state, reason, runningPolicy, nextRun, intervalMinutes, compactionVerifyFailed, policies: [{id, name, enabled, action, area, satellite, productType, <criterion>, digest}]}`; `state` `Stopped`, `Available`, `Running` or `Error` with `reason` `storage.retention_failed` |
| `PUT /api/v1/storage/retention/policies/{id}` | Saves a policy: body `{name, action?, area, satellites?, productTypes?, statuses?, rule?, <one criterion: maxAge {value, unit} \| maxTotalMib \| maxFiles>, schedule? {every, unit}}` (the shape with `satellite`, `productType` and `maxAgeDays` is accepted and answered in the new one; task 257); `enabled` is refused (`400 storage.retention_invalid_request`). A new policy is saved disabled; a changed selection disables it; a rename keeps the flag. `200` with the policy |
| `GET /api/v1/storage/retention/product-types` | `{items: [{productType, group, count, bytes, deliverable}]}` by name (task 257): the product types in the store and those the receiving plugin can deliver (`ApiContext::with_product_types`), `group` `images` or `other`; permission `config.view` |
| `DELETE /api/v1/storage/retention/policies/{id}` | Removes the policy, never a file: `204`; `404 storage.retention_policy_unknown` |
| `GET /api/v1/storage/retention/policies/{id}/preview` | What the policy selects now, oldest first, changing nothing: `{policyId, digest, count, totalBytes, estimate, items: [{id, area, path, sizeBytes, sizeOnDiskBytes, productTime, satellite, productType, dependants}], nextCursor}`; `estimate` is `null` except on the first page of a `compactLossless` policy, where it is `{samples, sampleBytesBefore, sampleBytesAfter, savingBytes}` from really encoding up to 5 of the files in memory (task 223; "estimate from N samples", `null` when none could be encoded); `path` is relative to the area; `sizeOnDiskBytes` is `null` for a missing file. Query `limit` (1 to 200, default 50) and `cursor` (or `offset`); anything else `400 storage.retention_invalid_request`. Runs on a blocking thread |
| `POST /api/v1/storage/retention/policies/{id}/enable` | Body `{digest}` of the preview: `200` with the policy enabled; `409 storage.retention_preview_outdated` when the policy changed |
| `POST /api/v1/storage/retention/policies/{id}/disable` | `200` with the policy disabled; a run of it stops at its next batch |
| `POST /api/v1/storage/retention/policies/{id}/run` | Body `{digest}`: `202 {requested: true}`; `409 storage.retention_policy_disabled`, `storage.retention_preview_outdated`, `storage.retention_busy`; `503 storage.retention_stopped` |
| `GET /api/v1/storage/retention/runs` | `{items: [{id, policyId, policyName, action, criterion, trigger, startedAt, endedAt, outcome, outcomeDetail, filesRemoved, bytesReleased, errors, filesSkipped}], total, nextCursor}`, newest first (for a `compactLossless` run `filesRemoved` is the files compacted, `bytesReleased` the octets saved and `filesSkipped` the files left as received); `outcome` `null` while running; query `limit` (1 to 200) and `cursor` |

`PUT /api/v1/config/sections/storage` refuses a document that creates a policy enabled or enables a disabled one
(`400 config.validation_failed`, field code `config.retention_enable_requires_preview`).

Task 249: a policy may carry `rule` (an identifier): the derived versions one rule of automatic enhanced products made
(see below). It is in the body and the answer only when set; a change of it is a change of the selection.

### Recovery reports

Task 158 ([recovery](../operations/recovery.md#unexpected-shutdown)), `crates/swr-api/src/recovery.rs`. The
composition root injects `RecoveryServices` (`ApiContext::with_recovery`), which the recovery service fills
once the startup is complete; while a report is open the system state is `Warning`
(`system.unexpected_shutdown`). Contract test `crates/swr-api/tests/recovery.rs`, sample
`tests/data/api/system-recovery.json`.

| Endpoint | Meaning |
|---|---|
| `GET /api/v1/system/recovery` (`dashboard.view`) | `{reports: [{id, detectedAt, previousStartedAt, previousVersion, problems, checks: [{subject, outcome, detail}], files: [{participant, path, action, detail}], filesNotListed, resume: {decision, crashCount, crashWindowMinutes}, states: [{participant, subject, intended, restored, reason}]}]}`, oldest first; empty after a clean start and without the service. `subject` `configuration`, `database`, `files`; `outcome` `passed`, `recovered`, `problems`, `unavailable`; `action` `removed`, `keptIncomplete`, `quarantined`, `restored`, `completed`, `unresolved`; `decision` `resumed`, `disabled`, `crashLoop`, `unavailable`. `id` 0 is a report the database could not keep |
| `POST /api/v1/system/recovery/{id}/acknowledge` (`pipelines.control`) | `204`; the state returns to `Running` when no report is left open. `404 system.recovery_report_not_found` for an identifier that is not an open report; `501 api.not_implemented` without the service |

### Backups

Task 030 ([swr-storage](swr-storage.md#backup-and-restore), [backup.md](../operations/backup.md)),
`crates/swr-api/src/backup.rs`; `501 api.not_implemented` until the composition root injects the backups
(`ApiContext::with_backups`). Reading the list needs `config.view`; every other route `backup.manage`.
Making, verifying and restoring are jobs: `202 {requested: true}`, then the list reports how the job ended.
Contract test `crates/swr-api/tests/backup.rs`.

| Endpoint | Meaning |
|---|---|
| `GET /api/v1/backups` | `{backups: [{id, kind, createdAt, size}], status: {running, queued, postponed, nextAutomatic, last}, schedule: {intervalHours, keep}, limits: {maxUploadBytes}}`, newest first; `running`/`queued` `create`, `verify`, `restore` or `upload`; `last` `{kind, source, startedAt, finishedAt, ok, error: {code, detail} \| null, created, verified: {kind, application, createdAt, databaseEngine, configurationSchemaVersion, databaseSchemaVersion, configurationMigrated, databaseMigrated, tables, records, contentBytes} \| null, restored: {safetyBackup, restartRequired, records} \| null}` |
| `POST /api/v1/backups` | Makes a manual backup: `202`; `409 storage.backup_busy` |
| `GET /api/v1/backups/{id}/download` | The file, `application/vnd.satwebreceiver.backup`, `Content-Disposition: attachment`, `Cache-Control: no-store`; `404 storage.backup_not_found` for any identifier that is not a stored backup's (rate class heavy) |
| `POST /api/v1/backups/{id}/verify` | Verifies a stored backup, applying nothing: `202` |
| `POST /api/v1/backups/{id}/restore` | Body `{confirm: true}`: `202`; `400 storage.backup_confirmation_required` without it |
| `DELETE /api/v1/backups/{id}` | Removes the file: `204`; `409 storage.backup_busy` while a job runs |
| `POST /api/v1/backups/upload/verify` | Body: the file (`application/vnd.satwebreceiver.backup` or `application/octet-stream`, else `415`); `413 api.body_too_large` when the declared or received length passes the limit (512 MiB), checked while streaming to a file of the storage's choosing; `202` |
| `POST /api/v1/backups/upload/restore?confirm=true` | The same, then a restore; `400 storage.backup_confirmation_required` without `confirm=true` |

The two upload paths are the one exception to API-6 (JSON bodies only) and to the 64 KiB body limit of the
request guard (`backup::UPLOAD_PATHS`): their handler applies its own type allow-list and limit and never
buffers the body. Their request time limit is `UPLOAD_REQUEST_TIMEOUT` (600 s); the host and origin checks
still apply.

### Automatic enhanced products

Task 249 ([ADR-027](../architecture/decisions/ADR-027-automatic-derived-products.md),
[swr-image.md](swr-image.md#automatic-enhanced-products-task-249)), `crates/swr-api/src/enhanced_products.rs`. The rules are
configuration (`images.enhancementRules`, [swr-config.md](swr-config.md#automatic-enhanced-products)): a change goes through the
validation gate of the configuration **after** the Image Manager checked that the rule can run, so a rule that cannot is
`400 image.invalid_rule` with one field (`recipe.steps`, `recipe.example`, `recipe.type`...) and the reason, and a shape the
configuration refuses is `400 config.validation_failed`. The state and the back-fill need the runner
(`ApiContext::with_enhanced_products`): without it `counters` and `backfill` are `null`, `running` is `false` and the back-fill
answers `501 api.not_implemented`. Contract test `crates/swr-api/tests/enhanced_products.rs`.

| Endpoint | Meaning |
|---|---|
| `GET /api/v1/images/enhanced-products` | `{enabled, running, counters: {waiting, done, skipped, givenUp, failed, dropped}\|null, backfill\|null, rules: [rule], compositions: [{id, title, note, requires}], composites: [...], maxRules, maxBackfillDays, missingBuiltIn: [{id, name, enabled}], animationUpgradable: [{id, name, enabled}]}` (`missingBuiltIn`, task 398, additive: the built-in rules the station does not have; `animationUpgradable`, task 400, additive: the saved built-ins that are unedited and have no animation); a rule is its configuration (`name`, `enabled`, `kind`, `satellites`, `regions`, `channels`, `products`, `recipe`, `overlay`, `legend`, `waitMinutes`, `neighbourMinutes?`, `description?`) with `id`, `problem` (`{field, reason}` when it cannot run, else `null`), `needs` (the channels of a rule of several channels) and `status` (`{done, skipped, failed, givenUp, replaced, lastError, lastMade}` since the start, `null` without the runner). `backfill` is the one running or the last one: `{rule, from, to, total, processed, made, skipped, failed, running, cancelled}` |
| `PUT /api/v1/images/enhanced-products/enabled` | Body `{enabled}`: the master switch (`images.enhancedProducts`). `200` with the state |
| `PUT /api/v1/images/enhanced-products/rules/{id}` | Saves a rule (new or changed; the body is the rule). `200` with the rule; `400 image.invalid_rule` (the field and the reason), `400 config.validation_failed`, `429 image.invalid_rule` beyond 32 rules. It applies to the next image that arrives |
| `DELETE /api/v1/images/enhanced-products/rules/{id}` | Removes the rule (never a product it made): `204`; `404 image.rule_not_found` |
| `POST /api/v1/images/enhanced-products/reset` | The rules become the default set (the master switch is kept; the products made are kept). `200` with the state |
| `POST /api/v1/images/enhanced-products/add-missing` | Task 398. Adds the built-in rules whose identifier the station has not saved (a built-in the owner deleted counts as missing), each exactly as `default_rules()` defines it, with the built-in's own `enabled`. A saved rule is never changed or removed, the master switch is kept, nothing is back-filled, and with none missing nothing is written (the revision stays). One change of the `images` section through the validation gate, read and written under one revision (a concurrent save fails with the configuration conflict). Task 400: the added rules carry the built-in's animation (24 frames); with `?enableAnimation=true` the unedited built-ins without an animation (`animationUpgradable`) also get it, in the same change (an edited rule never does), listed in `animated`. `200` `{added: [{id, name, enabled}], animated: [{id, name, enabled}], state}`; `429 image.invalid_rule` when the result would pass 32 rules. Permission `images.process`, as the other rule actions; the rules actions have no audit log of their own, the change is the configuration's |
| `POST /api/v1/images/enhanced-products/preview` | Body `{rule, productId?, maxSide?}` (`maxSide` default 768): a PNG of what the rule makes on the product named, or on the most recent complete original of the last seven days the rule selects (`X-Product-Id` names it), with the headers of the enhancement preview. A chain rule is previewed with its overlay and legend; a rule of several channels shows its composition (its finish is drawn on the stored product). Nothing is stored. `400 image.invalid_rule`; `404 image.product_not_found` when no recent product is selected; `409 image.composition_mismatch` when a channel of the scan is missing; the busy answers of the enhancement preview |
| `GET /api/v1/images/enhanced-products/rules/{id}/backfill?from&to` | `{count, truncated, from, to}`: the originals of `[from, to]` (RFC 3339 UTC, at most 31 days) the rule would work on, each scan once for a rule of several channels (`truncated` beyond 20 000 originals looked at). `400 image.invalid_time`, `404 image.rule_not_found`, `400 image.invalid_rule` |
| `POST /api/v1/images/enhanced-products/rules/{id}/backfill` | Body `{from, to}`: starts the back-fill, whether the rule is enabled or not; `202` with the back-fill; `409 image.backfill_running`, `404 image.rule_not_found`, `400 image.invalid_rule`, `400 image.invalid_time`. It never starts by itself |
| `DELETE /api/v1/images/enhanced-products/backfill` | Asks the running back-fill to stop after the original it works on: `204`; `404 image.backfill_not_running` |

### Products

The index of the stored products (task 088, [swr-image.md](swr-image.md)); `501 api.not_implemented` until the
composition root injects the index (`ApiContext::with_images`). Products are addressed by their **identifier**
(32 lowercase hexadecimal characters) only: no request carries a path and no answer shows one. Unknown or repeated
query parameters are refused with `400 image.invalid_query` and one `fields` entry per problem.

| Endpoint | Meaning |
|---|---|
| `GET /api/v1/products` | `{items, total, offset, limit, nextCursor, groups?}`. Query: `satellite`, `channel`, `region`, `type`, `format` (plain text, 1 to 128 bytes, equality) and `status` (`complete`, `incomplete`, `in_progress`, `unknown`), each **repeatable** (`channel=C02&channel=C13`: a product with any of the values; at most 20 values per criterion, a repeated value counts once, more is `400` with `image.invalid_filter`; different criteria all apply); `media` (`image`, `other`); `from` (inclusive) and `to` (exclusive), RFC 3339 UTC with `Z`; `timeFrom` and `timeTo` (task 092), a time of day in UTC as `HH:MM` (`00:00` to `23:59`; `timeFrom` from the start of that minute, `timeTo` **up to the end of that minute**; `timeTo` before `timeFrom` is `image.invalid_time`; the filter applies to the time of day of the product time whatever its date); `sort` (`time` default, `satellite`, `channel`, `region`, `type`, `format`, `status`) and `order` (`asc`, `desc`; the time defaults to `desc`, the others to `asc`); `group` (task 092: `date`, `satellite`, `channel`, `region`, `type`, `format`, `status`, and `rule` since task 249; any other value `400` with `image.invalid_sort`); `limit` (1 to 200, default 50); `offset` (0 to 10 000 000) or `cursor` (the `nextCursor` of an answer, `o<offset>`), not both. Any other parameter, or a repeated one that is not a criterion, is refused. With `group` the products of a group are together, the groups follow one another in the order of their value (ascending, `NULL` last; the date newest day first unless the listing is oldest first) and the sort and its order apply inside each group; the answer also has `groups: {by, items: [{value, count}], truncated}` with **every** group of the listing and its count over every page (at most 200 groups, `truncated` says there are more; `value` is `null` for the products where the criterion is unknown and, for `date`, the UTC day as `YYYY-MM-DD`). Without `group` there is no `groups`. This collection also returns `total` and `offset` because the gallery pages by number. An item: `{id, satellite, channel, region, productType, format, status, media, time, timeFromReception, widthPx, heightPx, bitDepth, reception, relayedVia?, sizeBytes, indexedAt}`; a value the product does not carry is `null`. `satellite` is the satellite the image is **of**; `relayedVia` (task 243, present only then, an addition that older clients ignore) is the satellite profile of the reception that stored it when that is another one (`satellite` `goes-18`, `relayedVia` `goes-19`: a GOES-18 image received through a GOES-19 reception); it is absent for an image of the receiving satellite and when either satellite is unknown. Task 249: the filter `rule` (repeatable, an identifier of a rule of automatic enhanced products) and the item member `rule`, present only for a derived version a rule made (each rule is a product line of its own). Task 270: the item member `title` (an addition that older clients ignore), present only when the index derived a name for a product that has no channel (the ABI level 2 product, the recipe of a composite, the line of an animation, the name of a weather graphic: [swr-image.md](swr-image.md#extraction)); absent for the others and for the products indexed before the title existed; the product detail carries it too |
| `GET /api/v1/products/facets` | Task 092. For the filter bar: `{satellite, channel, region, type, format, status, rule, earliest, latest}` (`rule`: task 249); each criterion is `{values: [{value, count}], truncated}`, the distinct values present in the index with how many products have each, **computed under every other filter** (the criterion's own filter is left out, so a value can be added to a selection), at most 200 values, the most frequent first (`truncated` says there are more). A product with no value for a criterion (unknown) is in no facet. `earliest` and `latest` are the UTC times of the first and last product that match the criteria and the media, whatever the date range and the time of day say, or `null` when none. Query: the filters of the list (`satellite` … `status`, `media`, `from`, `to`, `timeFrom`, `timeTo`, validated as there); `sort`, `order`, `group`, `limit`, `offset` and `cursor` are not accepted (`400 image.invalid_query`, field code `image.unknown_parameter`). Read-only, computed by the database at each request |
| `DELETE /api/v1/products/{id}` | Task 294. Deletes the stored image the operator chose, with the versions made from it, their files, index rows and caches (`storage.manage`): `204`. `404 image.product_not_found`; an image still being received is `409 image.in_progress`; a file that could not be removed is `500 image.not_removed` and the image keeps its reference. Recorded in the retention history as a run of the policy `manual-deletion` (trigger `manual`) and announced on `products.indexed` as `removed` |
| `GET /api/v1/products/{id}` | The item with `checksum`, `checksumAlgorithm` (`sha256`) and `plugin`; for a reduced product (`status` `reduced`, task 224) also `reduction`: `scaleDivisor`, `encoding` (`jpeg` or `webpLossless`), `quality` (JPEG only), `toneMapped`, `widthPx`, `heightPx`, `format`, `at` and `previous` (`sizeBytes`, `widthPx`, `heightPx`, `checksum`, `status`, `format`, `bitDepth`: what was replaced). `400 image.invalid_identifier`, `404 image.product_not_found` |
| `GET /api/v1/products/{id}/neighbors` | Task 091. Where the product stands in a listing: `{previous, next, position, total}` (identifiers or `null` for the first and the last; `position` from 1; `total` is the size of the listing). Query: the filters, the sort and the grouping of the list (`satellite`, `channel`, `region`, `type`, `format`, `status` (repeatable), `media`, `from`, `to`, `timeFrom`, `timeTo`, `sort`, `order`, `group`, validated as there; with `group` the order is the grouped order of the list); `limit`, `offset` and `cursor` are not accepted (`400 image.invalid_query`, field code `image.unknown_parameter`). The order is the one of `GET /api/v1/products` (the same SQL ordering). A product that exists but is not part of the listing: `404 image.not_in_listing`; unknown: `404 image.product_not_found`; `400 image.invalid_identifier`. Read-only, no file is opened |
| `GET /api/v1/products/{id}/metadata` | Task 093. Everything recorded about the product, in sections: `product` (`satellite`, `channel`, `region`, `productType`, `format`, `status`, `time`, `timeFromReception`, `widthPx`, `heightPx`, `bitDepth`), `file` (`format`, `sizeBytes`, `checksum`, `checksumAlgorithm`, `path`, `storedAt`), `reception` (`reception`, `status`, `plugin`), `sourceHeaders` (`[{name, value, truncated, replaced}]` as stored, in order, values are text) and `derivedVersions` (`[{id, kind, sizeBytes, createdAt}]`). `path` is the area and the path **inside the data root** (`products/...`), `null` when the stored path is not a plain relative path; an absolute path of the server is never sent. `calibration` (task 244, additive: `null` when the product has no usable image data function, so it has no physical value): `{quantity (brightness_temperature, reflectance_factor, other), name, unit (K, mm, 1 for unitless, as the product gives it), bitsPerPixel, direction (increasing, decreasing), minValue, maxValue, fillCount (the count the producer gives to lines it did not receive, or null), values}`, where `values` has `2^bitsPerPixel` entries, the value of each count and `null` where none is defined. No parameter is accepted (`400 image.invalid_query`, `image.unknown_parameter`); unknown product `404 image.product_not_found`; `400 image.invalid_identifier`. Read-only; the file of the product is not opened, only its small record (for `calibration`). Task 245 adds `navigation`: `null` when the image is not georeferenced (not an image, no record, no usable navigation record: nothing is guessed), otherwise `{projection, subSatelliteLongitude, sweepAxis, source, columnOriginRad, columnStepRad, lineOriginRad, lineStepRad, semiMajorAxisM, semiMinorAxisM, perspectivePointHeightM}`: the projection name of the navigation record, the sweep axis (`x` for GOES-R), where the angles come from (`fixed_grid`, the GOES-R fixed grid of the ancillary text checked against the record, or `navigation_record`), the scan angle of the centre of pixel 0 and of one pixel (radians, `y` north positive, so `lineStepRad` is negative), the ellipsoid and the satellite height in metres ([swr-image.md](swr-image.md#native-navigation), LRIT-IMG-15). Task 292 (additive, a **derived image only**; absent for an original, so its answer is unchanged): `inherited: {navigationFrom?, navigationReason?, valuesFrom?, valuesReason?}`: `navigationFrom` `{id, role, channel}` is the source whose navigation the version is drawn and located with, `valuesFrom` `{id, role, channel, calibration}` the source of its values under the cursor with the calibration of that source (the shape above), and each `…Reason` the stable sentence of why there is none (`the version has no recorded recipe`, `a step of the version moved its pixels (crop, rotation or flip)`, `the sources of the version are no longer stored`, `the size of the version does not match its sources`, `no source of the version is georeferenced`, `no source of the version has a physical value`). `role` is the role or slot in the recipe, `""` for a chain ([swr-image.md](swr-image.md#map-layers-and-values-of-a-derived-version-task-292)) |
| `GET /api/v1/products/{id}/pixel` | Task 244. The count of one pixel of the **original**, as transmitted (the renditions the viewer draws are not the counts): `?x=<column>&y=<line>`, both required, decimal digits (at most 8), from 0; nothing else is accepted (`400 image.invalid_query` with the field code `image.invalid_coordinate`, `image.unknown_parameter` or `image.repeated_parameter`). Answer `{id, x, y, count, received}`: `count` 0 to 255, `received` is `false` for a line of an incomplete image that was never received (its count is the fill value, not a measurement). The physical value is `calibration.values[count]` of the metadata. **For a colour version** (task 251: an RGB or RGBA derived version) the answer has **no `count`** and has the additive members `channels` (3 or 4) and `color`, the `[r, g, b]` or `[r, g, b, a]` of the pixel, each 0 to 255 (alpha 255 is opaque): `{id, x, y, received, channels, color}`. A colour is not a measurement, so there is no physical value for it (the metadata of a colour version has `calibration: null`) and no calibration is invented. The members `channels` and `color` are absent from the answer for a grayscale product, whose shape is unchanged. A pixel outside the image `400 image.pixel_out_of_range` (the message gives the size); not an image `404 image.not_an_image`; an original that is not 8 bits or cannot be decoded `422 image.pixel_unavailable`. The first request for an image decodes the original (kept in memory for two minutes, one image at most); later ones for the same image are answered from memory. Task 245: a georeferenced image adds `location` to the answer: `{onDisk: true, latitude, longitude, sunElevation}` (degrees; geodetic latitude north positive, longitude east positive in -180 to 180, the centre of the pixel in the native projection; `sunElevation` the geometric elevation of the Sun at the image time, absent when the product has no time of its own) or `{onDisk: false}` for a pixel of the space around the Earth. An image that is not georeferenced has no `location` member, so the answer of task 244 is unchanged for it. Task 292 (additive): for a **derived image** `location` is computed in the navigation it inherits (absent in a legend band or when it inherits none), and `source` `{id, role, channel, x, y, count, received}` is the pixel of the source of its values whose area holds the centre of the pointed pixel, with its transmitted count; the value is `inherited.valuesFrom.calibration.values[count]` of the metadata. `source` is absent for an original, for a version without a source of values, in a legend band, or when the source pixel cannot be read. The server keeps two decoded originals (the version and its source) |
| `GET /api/v1/image-operations` | Task 096. The enhancement operations of the build: `{operations: [{id, version, bitDepth, channels, parameters: [{name, type, unit, ...}]}], maxSteps, minPreviewSide, maxPreviewSide}`. A parameter is `{type: "integer", min, max, default, scale}` (the interface shows `value / scale`, a fraction being hundredths of a percent), `{type: "boolean", default}` or `{type: "choice", options, default}`. The forms of the interface are built from this answer, so a later operation needs no change of the interface. No parameter is accepted; `501 api.not_implemented` without the image index |
| `GET /api/v1/image-tables` | Task 103. The tables of the colour operations: `builtin` (the 28 tables of the catalog, each `{id, kind: "lut"\|"colormap"\|"gradient", title, description, unit, range: {min, max}\|null, transparent, credit: {source, author, license, url, note}}`: the `id` is a value of the `preset` parameter of the operation of that kind), `imported` (the library, each `{id, kind, name, unit, definition, entries, range, transparent, format, createdAt}`; `definition` is the table as text, the value of the `custom` parameter of a step that uses it) and `limits` (`maxBytes` 65 536, `maxStrip` 512, `maxImported` 64, `maxTextBytes` 8 192, `maxName` 40). No parameter is accepted; `501 api.not_implemented` without the product store |
| `POST /api/v1/image-tables` | Task 103. Body `{"kind": "lut"\|"colormap"\|"gradient", "name", "format": "text"\|"goestools"\|"png-strip", "data"?: text, "dataBase64"?: standard base64, "unit"?, "min"?, "max"?}` (exactly one of `data` and `dataBase64`; no other member). Reads the file with [`swr_image::table_import`](swr-image.md#table-import), validates every value and stores the canonical text in the library under the identifier made of the name (a Goestools file with several `[handler.gradient.NAME]` blocks stores `<name>-<block>` for each). `unit` (default `K` for a gradient) names the unit a Goestools file or a PNG strip does not give; `min` and `max` (both or none) are the values of the first and last pixel of a PNG strip gradient. `201 {items: [table]}`; `400 image.invalid_table` with `fields[].message` naming what is wrong (unreadable text, a colour or number out of range, a PNG that is not a strip, a name that is not 1 to 40 letters, digits, spaces, dots, dashes and underscores); `409 image.table_exists`; `413 api.body_too_large`; `422 image.invalid_table` for a format the combination does not offer; `429 image.invalid_table` for a file or a table over the limits and `429 image.too_many_tables` when the library is full. A refused import writes nothing |
| `DELETE /api/v1/image-tables/{id}` | Task 103. Removes an imported table from the library, `204`; `404 image.table_not_found` for any other identifier, a built-in one included. A step or a stored version that carries the table is not affected |
| `GET /api/v1/image-tables-2d` | Task 105. The two-dimensional false colour tables: `builtin` (each `{id, title, curve, columnCurve, credit: {source, author, license, url, note}}`: `wxstar`, `wxstar-sat20`, `usradioguy`, `split-window`, and since task 380 `usradioguy-night`, `usradioguy-natural`, `himawari9`, `himawari9-night`; `columnCurve` is empty except for the Himawari-9 tables), `imported` (each `{id, title, hasCurve}`), `maxTables` 16 and `maxPngBytes` 524 288. The `id` is the value of `merge.table` of a recipe; an imported table's curve has the same id as a `merge.curve`. `501 api.not_implemented` without the product store |
| `POST /api/v1/image-tables-2d` | Task 105. Body `{"id", "title", "tablePngBase64", "curvePngBase64"?, "replace"?}`: a PNG of 256 x 256 pixels, 8-bit RGB or RGBA (alpha dropped), and optionally a 256 x 1 8-bit grayscale PNG, each at most 512 KiB, validated by [`swr_image::table2d`](swr-image.md#two-dimensional-tables-task-105) and stored as the decoded octets. `201 {id, title, hasCurve}`; `400 image.invalid_table` with the field (`tablePngBase64`, `curvePngBase64`, `id`, `title`); `409 image.table_exists` (an imported or built-in identifier, unless `replace` names an imported one); `429 image.table_library_full`. A refused import writes nothing |
| `DELETE /api/v1/image-tables-2d/{id}` | Task 105. Removes an imported table and its curve, `204`; `404 image.table_not_found` for any other identifier, a built-in one included. A stored version is not affected; a recipe that names the table is refused (`merge.table`) until it is imported again |
| `POST /api/v1/products/{id}/enhancements/preview` | Task 096. Body `{"chain": [{"id", "version"?, "parameters"?}], "maxSide": 1024}` (`maxSide` 64 to 2048, default 1024; no other member). Answers an **8-bit grayscale PNG** (task 103: **8-bit RGB or RGBA** when the chain ends in a colour map or a gradient; `X-Image-Channels` is `1`, `3` or `4`; the same chain can be stored, task 251) (`image/png`, `Cache-Control: private, no-store`, `X-Image-Variant: enhancement-preview`) of the result of the chain on the original reduced to `maxSide`; headers `X-Image-Width`, `X-Image-Height` (the picture), `X-Source-Width`, `X-Source-Height` (the full image), `X-Image-Bit-Depth` (the transmitted depth the stored version keeps) and `X-Image-Reduced` (`true`/`false`). An empty chain answers the original. Nothing is stored. `400 image.invalid_chain` names the step and parameter in `error.fields[].field` (`chain`, `chain[1]`, `chain[1].id`, `chain[1].version`, `chain[1].parameters.blackPoint`) with a message that says what is wrong; `400 image.invalid_query` with `image.invalid_size`; `404 image.not_an_image`, `image.product_not_found`; `422 image.enhancement_unavailable` (the original cannot be decoded); `429 image.enhancement_busy` with `Retry-After` when the queue of the worker is full; `503 image.enhancement_busy` when it did not answer in time |
| `POST /api/v1/products/{id}/enhancements/histogram` | Task 099. Body `{"chain": [...], "maxSide": 1024, "bins": 256}` (`maxSide` 64 to 2048, default 1024; `bins` 1 to 1024, default 256; no other member). Answers JSON `{bitDepth, maxValue, bins, total, excluded}`: the histogram of the result of the chain on the original reduced to `maxSide` (an empty chain: of the image itself), at the transmitted bit depth, the counts grouped into `bins` equal ranges of `0..=maxValue` (a colour result counts its colour channels together). `excluded` is the number of samples left out because they stand for lines that were never received (the fill count of an incomplete image with known missing lines); `total` the samples counted. Nothing is stored; the same errors as the preview (`400 image.invalid_chain` naming the step and parameter, `400 image.invalid_query` with `image.invalid_size` or `image.invalid_bins`, `404`, `422 image.enhancement_unavailable`, `429` or `503 image.enhancement_busy`) |
| `POST /api/v1/products/{id}/enhancements/legend` | Task 248. Body `{"chain": [...], "maxTicks": 6}` (`maxTicks` 2 to 12, default 6; no other member). Answers JSON `{colour, legend, facts}`: `legend` is `null` when the chain makes no gradient or colour map picture (grayscale, or a two-dimensional false-colour table: a caption only), else `{unit, kelvin, stops: [{position, color, alpha}], ticks: [{text, celsius, position, hardStep}]}` generated from the gradient or colour map the chain ends in (`unit` is empty when the colours stand for counts; `celsius` is set for kelvin; `position` 0 to 1 on the bar; two stops at one position are a hard step); `facts` holds the caption fields the product has (`satellite`, `product`, `channel`, `region`, `time`, `recipe`, `station`). Any `annotate` step of the chain is ignored. The chain runs on a small reduction of the original; nothing is stored. Errors as the preview (`400 image.invalid_chain`, `400 image.invalid_query` with `image.invalid_ticks` on `maxTicks`, `404`, `422 image.enhancement_unavailable`, `429` or `503 image.enhancement_busy`) |
| `POST /api/v1/products/{id}/enhancements` | Task 096. Body `{"chain": [...]}` (at least one step, at most 16). Runs the chain on the **full** original at the bit depth it was transmitted with and stores the result as a derived version with its parent and its chain recorded ([swr-image.md](swr-image.md#enhancement)). `201` `{created: true, version}` for a new version, `200` `{created: false, version}` when the same chain on the same original had been stored (nothing is written twice). `version`: `{id, kind: "enhanced", widthPx, heightPx, bitDepth, channels, sizeBytes, createdAt, fileName, checksum, checksumAlgorithm, chain, digest, available}`; its download is `GET /api/v1/products/{id}/exports/{id}/download` (the export resources above) under the name `..._derived-enhanced.png`. The original is never modified. The version is **also a product of the gallery** (its product identifier is `version.id`, `productType` `enhanced`, with the satellite, channel, region and time of the original and the new `derivedFrom` member naming the original; `GET /api/v1/products?type=enhanced` lists only versions) and a notice `products.indexed` tells the open galleries. Its download (`GET /api/v1/products/{id}/download` with its own identifier) is named `..._derived-enhanced.png` and carries `X-Export-Version: derived-enhanced`. A chain that makes a colour image (a colour map or a gradient, task 103) is **stored like any other** (task 251) as an 8-bit RGB or RGBA PNG: `version.channels` is `3` or `4` and `version.bitDepth` is `8` (the `501` refusal of a colour chain that task 103 added no longer exists); the version has a thumbnail, a preview, tiles, a pixel readout (above) and is listed in the gallery like a grayscale one. Errors as the preview, plus `400 image.invalid_chain` for an empty chain or a step that leaves no image, `429 image.too_many_versions` (at most 100 per original) and `500 image.enhancement_failed` (the file could not be stored; the reason is in the `Storage` log, nothing is left behind) |
| `GET /api/v1/products/{id}/enhancements` | Task 096. The derived versions made by enhancement, oldest first: `{items: [version], maxVersions: 100}`, each with the chain that made it (rebuilt from the metadata of the version; `null` when the metadata is missing) and, since task 251, its `channels` (`1` grayscale, `3` RGB, `4` RGBA; a version stored before the member existed is `1`). No parameter is accepted |
| `GET /api/v1/products/{id}/enhancements/{version}/image[?maxSide=1024\|2048\|4096]` | Task 096. The picture of a stored version, an **8-bit** PNG: grayscale, or RGB or RGBA for a colour version (`X-Image-Channels` `1`, `3` or `4`; `X-Image-Variant: enhanced-version`; the version itself keeps the transmitted depth); without `maxSide` the full size. `Cache-Control: private, max-age=300`. A version that is not an enhancement of the product (another product's, the display rendition, an unknown identifier) is `404 image.version_not_found`; `400 image.invalid_size` |
| `GET /api/v1/products/{id}/processing` | Task 106. The processing history of an original: `{items: [{id, kind, chain, recipe?, createdAt, softwareVersion, parents: [{role?, id, available}], reapplicable}]}`, oldest first. `kind` is `chain`, `composition` or `composite`; `chain` is `[{id, version, parameters}]` (empty for a recipe); `reapplicable` says whether this build still has every operation and version of the chain. A version made from several originals is listed under each of them. Empty `items` when nothing was made |
| `GET /api/v1/products/{id}/processing/{version}` | Task 106. The record of one version made from the product (the same shape); `404 image.version_not_found` for another identifier, a version of another product included |
| `POST /api/v1/products/{id}/processing/{version}/reapply` | Task 106. Applies the chain recorded for `version` (a version of any original) to the product `{id}` and stores the result as its derived version, like `POST .../enhancements`: `201` new, `200` the same chain was stored on it before. A chain with an operation or version this build no longer has is refused with `400 image.invalid_chain` naming the step (`chain[N].version`); a version made by a recipe is `400 image.not_a_chain`; no record is `404 image.version_not_found`; queue errors as the save |
| `DELETE /api/v1/products/{id}/enhancements/{version}` | Task 106. Deletes a derived version of the product, its file and its rows together: `204`. An original is `409 image.not_a_derived_version` and is never touched; an identifier that is not a version of the product is `404 image.version_not_found`; a version another one is made from is `409 image.version_in_use`. The history of each original gets a `derived_deleted` entry |
| `GET /api/v1/image-compositions` | Task 104. What an interface needs to offer RGB compositions: `{roles: ["red","green","blue"], schema: 1, toleranceSeconds: 60, examples: [{id, title, note, example: true, requires: [channel], recipe}], recipes: [{id, name, description, example: false, createdAt, updatedAt, recipe}], limits}`. The examples are labelled in their `note` "Example, not a calibrated product."; `limits`: `{maxRecipes: 64, maxRecipeBytes, maxIdChars: 48, maxNameChars: 60, maxDescriptionChars: 200, maxChannelChars: 16, maxSteps: 16, minPreviewSide, maxPreviewSide, maxVersions: 100}`. No parameter ([details](#rgb-composition-task-104)). Since task 381 the examples include `usrg-geocolor`, `usrg-geofusion` and their `-himawari9` forms, and a recipe may carry the merge kind `geocolor` ([swr-image-proc.md](swr-image-proc.md)) |
| `GET /api/v1/products/{id}/scan-siblings` | Task 104. The original images of the same scan as the product, **one per channel**, ordered by channel: `{anchor: {...}, toleranceSeconds, items: [{id, satellite, region, channel, status, time, widthPx, heightPx, bitDepth, sizeBytes, offsetMs, usable, coverageKnown, reason: {code, message}\|null, anchor}]}`. An incomplete original is listed with `usable: false` and `reason.code` `source_incomplete`, unless every missing part of it is known (`coverageKnown: true`, `usable: true`, [ADR-037](../architecture/decisions/ADR-037-composition-of-pass-images-with-known-gaps.md)); a derived version is not listed. A product with no region (a Meteor LRPT pass image) is looked up by its reception. The resolution of the composition screen (`POST /api/v1/compositions/resolve`) follows the same rules; the composition it stores carries the gaps of its sources and is `incomplete` when one is. `404 image.product_not_found`, `400 image.invalid_identifier` |
| `POST /api/v1/compositions/resolve` | Task 104. Body `{"recipe": {...} \| "recipeId": "...", "anchor": "<product id>"}` (exactly one of `recipe` and `recipeId`, the identifier of a saved recipe or of a built-in example): for each role the file of the scan of the anchor to use: `{anchor, toleranceSeconds, recipe, roles: [{role, channel, status: "found"\|"missing"\|"refused", product?: {..., offsetMs}, reason?: {code, message}}], complete}`. `400 image.invalid_recipe`, `404 image.recipe_not_found` (`recipeId`), `404 image.product_not_found` (field `anchor`) |
| `POST /api/v1/compositions/preview` | Task 104. Body `{"recipe": {...}, "sources": {"red": id, "green": id, "blue": id}, "maxSide": 1024}` (`maxSide` 64 to 2048, default 1024; no other member). Answers an **8-bit RGB PNG** with the headers of the preview of a chain (`X-Image-Variant: composition-preview`, `X-Image-Channels: 3`, `X-Image-Bit-Depth: 8`, `X-Image-Width`, `X-Image-Height`, `X-Source-Width` and `X-Source-Height` = the grid of the full-size version, `X-Image-Reduced`; `Cache-Control: private, no-store`). Every source is reduced before its steps run; nothing is stored. `post` (task 273, optional): the chain applied **after the combination**, the `overlay` and `annotate` steps only, `[]` or absent for none; it is applied to the finished picture with the navigation of the source of its size (a reduced preview: of the full-size grid) and recorded with the recipe under `post`, as the rules of task 249 do; another step is `400 image.invalid_chain` with `post[N].id`, an invalid parameter `post[N].parameters.<name>`, and a step the picture cannot take (no navigation) `post[N]`. `400 image.invalid_recipe`, `409 image.composition_mismatch`, `429 image.enhancement_busy` (`Retry-After`), `503 image.enhancement_unavailable` |
| `POST /api/v1/compositions` | Task 104. Body `{"recipe": {...}, "sources": {"red": id, "green": id, "blue": id}, "post": [...]}` (`post` as the preview, task 273). Composes the full-size originals and stores the result as a derived version with **all three parents** recorded (the red source is the primary one). `201` `{kind: "composition", created: true, version, gridWidthPx, gridHeightPx}`, `200` with `created: false` when the same recipe on the same files had been stored. `version` is a version of the list below with `kind: "enhanced"`, `derivation: "composition"`, `channels: 3`, `bitDepth: 8`, `chain: null`, `parents: [{role, id, checksum, channel, available}]`, `recipe` and `recipeDigest`. Errors as the preview, plus `409 image.composition_mismatch` with the field code `source_changed` (a file is not the one that was chosen any more), `429 image.too_many_versions` (100 per red source) and `500 image.enhancement_failed` |
| `GET /api/v1/composition-recipes` | Task 104. The saved recipes by identifier and the built-in examples: `{items: [recipe], examples: [example], maxRecipes}`. No parameter |
| `GET /api/v1/composition-recipes/{id}` | Task 104. A saved recipe, or a built-in example by its identifier (`"example": true`). `404 image.recipe_not_found` |
| `PUT /api/v1/composition-recipes/{id}` | Task 104. Body `{"recipe": {...}, "replace"?: bool}` (no other member). Checks the recipe against the operations of the build and saves it in the library (`<data directory>/image-recipes/<id>.json`, canonical form) under the identifier (1 to 48 lower case letters, digits and single dashes). `201` `{created: true, recipe}`; `200` `{created: false, recipe}` when `replace` is true and it replaced one (the creation time is kept); `409 image.recipe_exists` when the identifier is taken, or is a built-in example's, and `replace` is not set; `400 image.invalid_recipe`; `429 image.recipe_library_full` (64) |
| `DELETE /api/v1/composition-recipes/{id}` | Task 104. Removes a saved recipe, `204`; `404 image.recipe_not_found` for any other identifier, a built-in example included. A stored version that was made with it is not affected |
| `GET /api/v1/image-composites` | Task 247. What an interface needs to offer composites: `{schema: 1, toleranceSeconds: 60, modes: ["blend","layer","dayNight"], examples: [{id, title, note, example: true, requires: [channel], credit, recipe}], limits: {maxNameChars, maxDescriptionChars, maxOpacity: 10000, minElevationTenths: -180, maxElevationTenths: 900, sunStepPx: 16, minPreviewSide, maxPreviewSide, maxVersions: 100}}`. The three examples (`fc-ir-cold-tops-blend`, `fc-ir-cold-tops-layer`, `fc-day-ir-night`) are labelled "Visual enhancement, not a calibrated product." No parameter. There is no library of saved composite recipes: a recipe is sent in the body |
| `POST /api/v1/composites/resolve` | Task 247. Body `{"recipe": {...}` or `"recipeId": "<example>", "anchor": "<product id>"}` (exactly one of the first two). For each slot of the recipe (`base.red`, `base.green`, `top`, ...): `{slot, part, role?, channel, status: found|missing|refused, product?, reason?: {code, message}}`; `complete` is true when every slot has a usable file. Nothing is read from the images or stored |
| `POST /api/v1/composites/preview` | Task 247. Body `{"recipe": {...}, "sources": {"<slot>": id, ...}, "maxSide": 1024}` (one source per slot, no more; `maxSide` 64 to 2048). Answers an 8-bit RGB (or RGBA) PNG with the headers of the preview of a chain (`X-Image-Variant: composite-preview`). Every source is reduced before its steps run; nothing is stored. `post` (task 273, optional): the chain applied **after the combination**, the `overlay` and `annotate` steps only, `[]` or absent for none; it is applied to the finished picture with the navigation of the source of its size (a reduced preview: of the full-size grid) and recorded with the recipe under `post`, as the rules of task 249 do; another step is `400 image.invalid_chain` with `post[N].id`, an invalid parameter `post[N].parameters.<name>`, and a step the picture cannot take (no navigation) `post[N]`. `400 image.invalid_recipe` (the member and, for a step that cannot be applied, `code: step`), `409 image.composition_mismatch` (`fields[0].field` = `sources.<slot>`, `code` = the reason: `time_apart`, `source_incomplete`, `channel_wrong`, `shape_different`, `source_changed`, `source_missing`, `source_unknown`, ...), `422 image.enhancement_unavailable` (a day/night merge of an image with no navigation), `429 image.enhancement_busy` (`Retry-After`) |
| `POST /api/v1/composites` | Task 247. Body `{"recipe": {...}, "sources": {"<slot>": id, ...}, "post": [...]}` (`post` as the preview, task 273). Combines the full-size originals and stores the result as a derived version (product type `enhanced`) with **every source** recorded as a parent (the first is the primary one); `201 {kind: "composite", created: true, version}` or `200` with `created: false` when the same recipe on the same files was stored. `version` is the one of a saved enhancement with `derivation: "composite"` and `parents: [{slot, id, checksum, channel, available}]` (an RGB composition has `role` and no `slot`); the version is listed under each source in `GET /products/{id}/enhancements`. Errors as the preview, plus `429 image.too_many_versions` and `500 image.enhancement_failed` |
| `GET /api/v1/products/{id}/overlay` | Task 246. The map layers of an original, projected into its own pixels, as vectors for the viewer: `?layers=borders,states,grid` (default `borders`; the answer holds the layers asked, in that order) and `gridStep` 1 to 30 degrees (default 10). `{id, georeferenced: true, widthPx, heightPx, gridStepDegrees, credit, layers: [{id, lines: [[x0, y0, x1, y1, ...], ...]}]}`; a coordinate is in pixels of the image (a pixel centre is a whole number), rounded to a tenth. Task 292: a **derived image** is projected with the navigation it inherits from a source and adds `navigationFrom` `{id, role, channel}` (absent for an original); `widthPx` and `heightPx` are the size of the version. An image with no native navigation, and a derived version that inherits none, answer `200` with `{id, georeferenced: false, reason, credit, layers: []}` (the reasons of the metadata's `inherited`). `404 image.not_an_image`; `400` naming `layers` (`image.invalid_layers`), `gridStep` (`image.invalid_grid_step`) or `query` (`image.unknown_parameter`, `image.repeated_parameter`). Nothing is stored |
| `GET /api/v1/products/{id}/coverage` | Task 094. Which parts of an image were received: `{id, status, known, segmentsExpected, segmentsReceived, missingSegments, missingRegions: [{x, y, width, height, kind}], regionsComplete, missingLines, filledLines, widthPx, heightPx, closedBy, reason}`. Regions are in image pixels from the top left; `kind` is `missing` or `recovered-fill`. What the product does not say is `null`, and `known: false` means the coverage is unknown (never "complete"); nothing is estimated. A complete product has no region. No parameter is accepted (`400 image.invalid_query`, `image.unknown_parameter`); `404 image.product_not_found`; `404 image.not_an_image`; `400 image.invalid_identifier`. Read-only, no file is opened. The items of the list and the detail of an `incomplete` or `in_progress` product also carry `completeness` `{segmentsReceived, segmentsExpected}` (each `null` when unknown; absent for the other products). `GET .../image` of an image whose coverage is known with missing lines answers a **partial rendition**: `X-Image-Variant: partial-rendition`, a grayscale PNG with alpha, transparent where nothing was received ([swr-image.md](swr-image.md#incomplete-images)) |
| `GET /api/v1/products/{id}/exports` | Task 095. What can be downloaded: `{original: {fileName, format, sizeBytes, checksum, checksumAlgorithm, status, incomplete, available}, derived: [{id, kind, format, widthPx, heightPx, sizeBytes, createdAt, fileName, checksum, checksumAlgorithm, available}]}`. `incomplete` is true for any status other than `complete` (the download is the file as stored); `available: false` says the reference has no file on disk; `checksum` of a derived version is `null` for a cache rendition. The derived list is the display rendition (once it exists, id `display`) and the stored files whose parent is the original, oldest first ([swr-image.md](swr-image.md#export)). No parameter (`400 image.invalid_query`); `404 image.product_not_found`; `400 image.invalid_identifier`. No file is read beyond its first octets |
| `GET /api/v1/products/{id}/download` | Task 095. The original, **byte-identical to the stored file**, streamed in 64 KiB chunks. Headers set by the server: `Content-Type` fixed per format, `Content-Length`, `Content-Disposition: attachment; filename="<sanitized name>"`, `X-Content-Type-Options: nosniff`, `Accept-Ranges: bytes`, `ETag` and `X-Checksum-SHA256` (both the stored checksum), `X-Export-Version: original`, `Cache-Control: private, no-cache`. One `Range: bytes=…` is answered `206` with `Content-Range`; several ranges, a malformed one or one with `If-Range` get the whole file; a start beyond the end is `416` with `Content-Range: bytes */<size>` and the standard error `image.range_not_satisfiable`. A matching `If-None-Match` is `304`; `HEAD` answers the headers only. No parameter. A reference whose file is missing is `404 image.file_missing` (safe message, no path) with a `Storage` log entry, and nothing is regenerated; an unreadable one `500 image.file_unreadable`. At most 4 downloads run at once: another is `429 image.too_many_downloads` with `Retry-After`. Each download that starts at the first octet is an `Image` log entry (product and version) and an `exported` history entry; a `HEAD`, a `304` and a continuation range are not counted |
| `GET /api/v1/products/{id}/exports/{version}/download` | Task 095. A derived version, with the same headers and limits (`X-Export-Version: derived-<kind>`; `X-Checksum-SHA256` is the stored checksum, or the SHA-256 of the cache file for the display rendition). `version` is `display` or the 32-character identifier of a stored file; anything else is `400 image.invalid_identifier`, and a version that is not a derived version of this product (another product's included) is `404 image.version_not_found` |
| `GET /api/v1/products/{id}/history` | Task 093. A page of what happened to the product, newest first: `{items: [{seq, time, type, detail}], total, offset, limit}`. `type` is an open set of stable identifiers (`received`, `stored`, `indexed`, `status_changed`, `reindexed`, `rendition_created`, `exported`, ...); `detail` is a small object. Query: `limit` (1 to 200, default 50) and `offset`; anything else `400 image.invalid_query` (field codes `image.invalid_page`, `image.unknown_parameter`). Unknown product `404 image.product_not_found`. Read-only |
| `GET /api/v1/products/{id}/thumbnail` | The thumbnail of an image product: `image/png`, `ETag` (`"<first 16 characters of the checksum>-<size>"`) and `Cache-Control: private, max-age=300`; `304` for a matching `If-None-Match`. Not made yet: `503 image.thumbnail_not_ready` with `Retry-After: 2` (it is queued; ask again). A product that will have none (not an image, damaged, unsupported): `422 image.thumbnail_unavailable`. `400 image.invalid_identifier`, `404 image.product_not_found`. No image is ever invented |
| `GET /api/v1/products/{id}/image` | Task 090. The image in a form a browser shows ([swr-image.md](swr-image.md#image-content)): the **stored file as stored** (`X-Image-Variant: original`, the media type fixed by the server from the content: `image/png`, `image/gif` or `image/jpeg`) when a browser shows it faithfully (PNG of at most 8 bits, GIF, JPEG), else a **display rendition**, an 8-bit grayscale PNG (`X-Image-Variant: display-rendition`). Optional `maxSide` (the only parameter): `1024`, `2048` or `4096`, any other value `400 image.invalid_query` with the field error `image.invalid_size`, any other parameter `image.unknown_parameter`; an image not larger than `maxSide` is sent as it is. `ETag` (`"<first 16 characters of the checksum>-original"`, `-display-full` or `-display-<side>`) and `Cache-Control: private, max-age=86400`; a matching `If-None-Match` is answered `304` **without reading the file**. A rendition not made yet: `503 image.rendition_not_ready` with `Retry-After: 2` (it is queued; ask again). Not an image: `404 image.not_an_image`; an image that cannot be shown (damaged, unsupported): `422 image.rendition_unavailable`; `400 image.invalid_identifier`, `404 image.product_not_found`. Serving never modifies the stored file |
| `GET /api/v1/products/{id}/preview` | Task 219. The preview of an image product: `image/jpeg`, longest side `images.previewMaxSide` (a three-component JPEG for a colour version; `image/png` for a colour version with an alpha channel, task 251: the `Content-Type` says which). `ETag` (`"<first 16 characters of the checksum>-preview-<max side>-q<quality>"`) and `Cache-Control: private, max-age=86400`; `304` for a matching `If-None-Match`. Not made yet: `503 image.rendition_not_ready` with `Retry-After: 2` (it is queued; ask again). Not an image: `404 image.not_an_image`. An image that will have none (damaged, unsupported): `422 image.rendition_unavailable`. `400 image.invalid_identifier`, `404 image.product_not_found`. No image is ever invented |
| `GET /api/v1/products/{id}/preview?size=card` | The picture of a card on a phone: the preview at 768 pixels on its longer side, JPEG quality 70. It is written with the preview; for an older image it is made on the first request, and the full preview answers meanwhile. Any other query is `400` |
| `GET /api/v1/products/{id}/tiles` | Task 219. The manifest of the tile pyramid: `{format: "swr-tiles/1", width, height, tileSize, levels, encoding: "jpeg", quality, sourceChecksum}` (`encoding` is `"png"` for the pyramid of a colour version with an alpha channel, task 251; sample `tests/data/api/tiles-manifest.json`). Level `levels - 1` is full resolution, each level below half of it rounded up, level 0 one tile; edge tiles are smaller. `ETag` (`"<checksum>-tiles-<tile size>-q<quality>"`), same caching. The pyramid is built on the first request of the manifest or of a tile: until then `503 image.rendition_not_ready` with `Retry-After`. An image not larger than its preview has no tiles: `422 image.rendition_unavailable`. `404 image.not_an_image` |
| `GET /api/v1/products/{id}/tiles/{z}/{x}/{y}` | Task 219. One tile, `image/jpeg` (`image/png` when the manifest says `"encoding": "png"`, a colour version with alpha): level, column and row, decimal integers. Outside the range of the manifest, or not an integer: `400 image.invalid_tile`. `ETag` (`"<checksum>-tile-<tile size>-q<quality>-<z>-<x>-<y>"`), same caching and the same other answers as the manifest |
| `GET /api/v1/products/latest` | Task 220. The newest indexed **image** of every product kind, channel and region of one satellite: `{satellite, items: [{id, satellite, productType, channel, region, time, status, width, height}]}`, at most 200 rows, ordered by product type, channel and region (the client orders them for display). `satellite` is required and must be the identifier of a loaded profile of the Satellite Manager (matched without regard to case in the index); a missing or empty one is `400 image.invalid_query` (field code `image.invalid_filter`), a repeated or other parameter `400` (`image.repeated_parameter`, `image.unknown_parameter`), an unknown profile `404 satellite.unknown_profile`, no Satellite Manager `501`. A value the product does not carry is `null`; no path is sent. Task 249: an item has `rule` (present only for the outputs of a rule of automatic enhanced products), and each rule is a line of its own. Task 270: an item has `title` (present only when the index derived one), and the products that have no channel are one line for each title. Computed by the database at each request (`ROW_NUMBER() OVER (PARTITION BY product_type, channel, region, rule, title ORDER BY product_time DESC)`); the page keeps it current from the `products.indexed` channel, it does not poll |
| `GET /api/v1/products/series` | Task 221. The frames of one product in a time range, for the animation: `?satellite&productType&channel&region&from&to`, **all required**: `{frames: [{id, time, status}], gaps: [{from, to, missingFrames}], truncated}`. The frames are the image products of that satellite (without regard to case), product type, channel and region with the product time in `[from, to)`, **oldest first**; an empty `channel` or `region` selects the products that have none. `rule` (task 249, optional) names the rule of automatic enhanced products whose outputs form the series; without it the series holds the products no rule made. `from` and `to` are RFC 3339 UTC times, `from` before `to`, at most **7 days** apart. At most `images.animationMaxFrames` frames (default 96, 10 to 300) are returned: the newest ones, with `truncated: true`, when more match, and the frames left out are never reported as gaps. `gaps` come from `swr_image::series::gaps` with the `nominalRepeatMinutes` of the product type in the plugin catalogs (none without one): see [swr-image.md](swr-image.md#series-task-221). A missing, repeated, unknown or malformed parameter, `from >= to` and a range over 7 days are `400 image.invalid_query` with the field codes `image.invalid_filter`, `image.invalid_time`, `image.repeated_parameter` and `image.unknown_parameter`; `501` without the image index. Frames carry no path; the pictures are the previews (`/api/v1/products/{id}/preview`) |
| `POST /api/v1/animations/exports` | Task 222. Asks for the export of the animation of a series as a GIF or an MP4: `{series: {satellite, productType, channel?, region?, rule?, from, to}, frameIds?, fps?, maxSide?, format?, dwellLastMs?, writeTimes?, utcOffsetMinutes?}` (task 458: `writeTimes` writes the time of each picture on its frame, UTC and, with `utcOffsetMinutes` from -840 to 840, the local time beside it) (unknown members are `400 api.malformed_body`). The series is checked as the series resource above checks its query (range at most 7 days); the frames are its products in the range, at most `images.animationMaxFrames` (the newest), or the subset `frameIds` names (in the order of the series; an identifier outside the series, or more than the maximum, is refused); **at least two** frames are needed. Defaults: `format` `gif`, `fps` 8 (1 to 20), `maxSide` 768 (256 to `images.previewMaxSide`), `dwellLastMs` 500 (0 to 2 000). `202` with the job (below). `400 image.invalid_export` names the member (`fps`, `maxSide`, `dwellLastMs`, `format`, `frameIds`, `series`, `series.from`, `series.to`, `series.satellite`, …), `422 image.export_unsupported` for an MP4 without a working program, `429 image.export_busy` when one export runs and four wait, `503 image.export_unavailable` while the image manager stops, `501` without the image index. A job: `{id, state: "queued" \| "running" \| "done" \| "failed" \| "cancelled", format, framesDone, framesTotal, framesSkipped, productId, error: {code, message} \| null, queuedAt, marked: "notAsked" \| "encoding" \| "made" \| "failed", markedError: string \| null}` (task 395: `marked` is the second output, the copy with the watermark, [ADR-043](../architecture/decisions/ADR-043-watermark.md#animations-task-395); `markedError` says why there is no copy, the original being stored); `productId` is the animation product when `done` (a derived product of type `animation`, listed in the gallery, downloaded with `GET /api/v1/products/{id}/download` or as a derived version of its first frame); `error.code` is `image.export_failed`, `image.export_no_frames`, `image.export_too_large` or `image.export_unsupported`. See [swr-image.md](swr-image.md#animation-export-task-222) |
| `POST /api/v1/animations/compositions` | Task 250. Queues a **multi-panel animation**, a **transition animation** or a **contact sheet** (the same jobs, resources and channel as the exports above; the answer is `202` with the job). The body is tagged by `kind` (an unknown kind or member is `400 api.malformed_body`): `{kind: "panels", range: {from, to}, lines: [Line…], layout: "side" \| "grid2x2" \| "grid3x3", fps?, maxSide?, format?: "gif" \| "mp4", dwellLastMs?}`; `{kind: "transition", range, lines: [Line, Line], transition?: {style?: "crossfade" \| "wipe", holdMs?, transitionMs?}, fps?, maxSide?, format?}`; `{kind: "contactSheet", productIds: [2 to 9 ids], labels?: [text \| null…], maxSide?, format?: "png" \| "jpeg"}`; `Line = {satellite, productType, channel?, region?, rule?, label?}` (the criteria of a series; `label` at most 64 bytes). The range is checked as the series resource's (at most 7 days); the frames of each line are its newest `images.animationMaxFrames` in the range. The first line must have at least two frames (it sets the frames); the frames of the other lines are matched to it by scan time within 60 s and a line with none shows a gap. A layout takes `side` 2 lines, `grid2x2` 2 to 4, `grid3x3` 2 to 9. A transition has exactly two lines. The pictures of a sheet must be products of the index (images) that are **renditions of one scan** (times within 60 s of the first). Defaults: `format` gif (png for a sheet), `maxSide` 768 (256 to the smaller of the preview size and the profile cap of `capabilities.composition.maxSide`), `fps` 8, `holdMs` 800 (0 to 5 000), `transitionMs` 1 000 (100 to 5 000, at most 900 output frames in all). `400 image.invalid_export` names the member (`layout`, `lines`, `lines[n]`, `lines[n].satellite`, `range.from`, `range.to`, `transition.style`, `holdMs`, `transitionMs`, `fps`, `maxSide`, `format`, `frames`, `productIds`, `labels`), `422 image.export_unsupported` for an MP4 without a program, `429 image.export_busy`, `501` without the image index. The product is a derived product of type `animation` or `contact-sheet` that the gallery lists (a PNG sheet with a thumbnail), downloaded with `GET /api/v1/products/{id}/download`. See [swr-image.md](swr-image.md#comparison-animations-and-contact-sheets-task-250) |
| `POST /api/v1/images/watermark/preview` | Task 396. Draws the draft `images.watermark` on a synthetic sample with the engine of the marked files: `{watermark, shape: "1:1"\|"16:9"\|"4:3", width?}` (160 to 1280 px, the longer side). The draft is validated by the configuration's own validation (scope forced to `all`): a refused draft is `400` with the field problems (`images.watermark.*`); a draft that cannot be drawn is `image.watermark_not_drawable`, a bad request `image.watermark_invalid_preview`. Answer `{width, height, mediaType: "image/png", image (base64), bounds}`. Permission `config.change`, class `write`; two previews at once, the others wait |
| `POST /api/v1/images/watermark/logo` | Task 396. Raw picture (PNG, JPEG or still WebP, declared in `Content-Type`; at most 2 MiB and 2048 px) stored as `logo-<16 hex>.png` in `<data>/watermark/`; keeps the 16 newest logos and never one in use. Answer `{file, width, height}`; `415` for another type, `413` over the limit, `image.watermark_logo_invalid` for a picture that cannot be used. Permission `config.change`, class `heavy`; an exception to the JSON-only body rule, like the backup upload |
| `GET /api/v1/images/watermark/status` | Task 397. The marked files of the public gallery: `{scope, galleryEnabled, state: "off"\|"unavailable"\|"scanning"\|"working"\|"idle"\|"cancelled", hash, reason, ready, outOfDate, made, failed, unmarkable, dropped, cleaned, markedBytes, perMinute, lastError}`; `ready` and `outOfDate` count the published products with and without the copy of the saved mark. The products status carries the same counts as `watermark`. Permission `config.view` |
| `POST /api/v1/images/watermark/regenerate` | Task 397. Asks for a pass now (also after a cancel); `{accepted}` is false when there is no plan to run (scope off, gallery off or the mark unavailable). Permission `config.change` |
| `POST /api/v1/images/watermark/cancel` | Task 397. Stops the pass after the product it is making; `{accepted}` tells whether one was running. Permission `config.change` |
| `GET /api/v1/images/watermark/logo/{name}` | Task 396. The stored logo as `image/png` (`private, max-age=3600`, `nosniff`); a name that is not `logo-<16 hex>.png` or a missing file is `404` (`image.watermark_logo_missing`). Permission `config.view` |
| `GET /api/v1/animations/exports/{id}` | Task 222. The job: where it is, the frames done and left out, the product or the error. Jobs live in memory: after a restart the identifier is `404 image.export_not_found`. The page follows it from the `animation.export` channel and by this resource |
| `DELETE /api/v1/animations/exports/{id}` | Task 222. Cancels a job: `{outcome: "cancelled" \| "requested" \| "finished", job}` — a waiting job is cancelled at once, a running one is told to stop (it ends at its next frame; an MP4 encoder is killed), a job that has ended is left as it is. `404 image.export_not_found` |
| `GET /api/v1/animations/capabilities` | Task 222. What can be exported: `{gif: true, mp4: {state: "available" \| "unsupported", reason, encoder}, limits: {fps, maxSide, dwellLastMs, defaultFps, defaultMaxSide, defaultDwellLastMs, maxFrames, maxExportBytes}, composition: {layouts: [{id, panels}], transitionStyles, sheetFormats, maxPanels, holdMs, transitionMs, defaultHoldMs, defaultTransitionMs, maxSide, maxOutputFrames, toleranceSeconds}}` (task 250: `composition.maxSide.max` is the cap of the hardware profile for composed pictures). MP4 is `unsupported` with the reason (no program configured, not an absolute path, not a file, no answer to `-version`) until `images.animationFfmpegPath` names a working one; `encoder` is the first line the program printed. The program is probed (5 s at most) the first time and again when its path changes |
| `GET /api/v1/products/status` | `{state, reason, products, indexed, updated, removed, failed, dropped, thumbnails: {sizePx, made, failed, dropped, queued}}`: the standard state of the index and its counters since the start; `products` is the number of rows |
| `GET /api/v1/products/reindex` | The progress or result of the last re-indexing: `{state, phase, failure, filesSeen, indexed, updated, unchanged, referencesAdded, unparsable, unparsableCount, missing, missingCount, errors, startedAt, finishedAt}`; `state` is `idle` before the first, then `running`, `cancelling`, `finished`, `cancelled`, `failed` |
| `POST /api/v1/products/reindex` | Starts a re-indexing from the files: `202` with the report; `409 image.reindex_running` |
| `POST /api/v1/products/reindex/cancel` | `200` with the report; `409 image.reindex_not_running` |

#### RGB composition (task 104)

Three grayscale originals of **one scan** are merged by a recipe into one colour image ([swr-image.md](swr-image.md#rgb-composition), the engine in [swr-image-proc.md](swr-image-proc.md#rgb-composition-task-104)).
Requests are checked in this order, and each problem is reported once: the body (`api.malformed_body`), the recipe (`400 image.invalid_recipe`), the products (`404 image.product_not_found` or `400 image.invalid_identifier`,
the field says `sources.<role>` or `anchor`), the rules of the scan (`409 image.composition_mismatch`), then the queue (`429 image.enhancement_busy`). The same permissions and checks as the enhancement resources apply
(the Origin and Host checks, the body limit); the work runs on the low-priority worker of the Image Manager and the originals are never modified.

Error fields. `image.invalid_recipe`: `fields[0].field` is the path of the member at fault **inside the recipe object** (`schema`, `name`, `roles.green.channel`, `roles.red.chain[1].parameters.gamma`, `finish[0]`; `$` for the
recipe itself; `id` for a bad identifier of a saved recipe) and `fields[0].code` is the stable code of the recipe rules (`shape`, `missing`, `unknown_member`, `schema`, `name`, `description`, `channel`, `too_many_steps`, `unknown_operation`,
`unknown_version`, `parameter`, `invalid_combination`, `empty_result`, `colour_operation`, `geometry_in_role_chain`, `operation_not_composable`, `no_calibration`, `unit_mismatch`, `invalid_table`, plus `id`, `too_large`
and `step`: a step the recipe allows but the image cannot take, found when it is applied, with its place as the field). `image.composition_mismatch` (`409`): `fields[0].field` is `sources.red`, `sources.green` or `sources.blue` and
`fields[0].code` the reason: `source_derived`, `source_incomplete`, `channel_missing`, `satellite_unknown`, `satellite_different`, `region_unknown`, `region_different`, `time_apart`, `channel_wrong`, `shape_different` (a source is not
the same area as the largest), `source_changed`; the message is a sentence naming the roles. New stable codes: `image.invalid_recipe`, `image.composition_mismatch`, `image.recipe_not_found`, `image.recipe_library_full`, `image.recipe_exists`,
`image.recipes_unavailable` (503, the folder cannot be read or written).

Additive members of existing resources (every consumer of the earlier shapes keeps working): each item of `GET /api/v1/products/{id}/enhancements` and each `version` gains `derivation` (`"chain"` for an enhancement, `"composition"` for a
composition; `kind` is unchanged and is still the product type `enhanced`), and for a composition `parents`, `recipe` and `recipeDigest` (`chain` is `null`); a composition is listed under **every one of its three sources**, and its picture is served
under each (`.../{id}/enhancements/{version}/image`). `GET /api/v1/products/{id}` of a composition gains `derivedFromAll: [{role, id}]` (red, green, blue; `derivedFrom` keeps its meaning: the primary parent, the red source); it is
absent for every other product and in the lists. The version is a product of the gallery (`productType` `enhanced`, `channel` absent: a composition is three), listed beside its red source.

### Public gallery

Task 274, [ADR-036](../architecture/decisions/ADR-036-public-gallery-anonymous-access.md), `src/public_gallery.rs`.
Read-only routes under `/api/v1/public/gallery`, declared `public`, answered without a session. Each reads
`images.publicGallery` at the request: off (or no configuration), `404 public.not_found`. A product is served when it is
an image, matches a published selector (`rule:<id>` — `i.rule`, never an animation; `channel:<id>` and `title:<text>` — no rule and neither the
product type `enhanced` nor `animation`, so hand-made versions and exports are never public; `animation:<id>`
(task 392) — product type `animation` listed under the rule `<id>`, which only an animation an automatic rule
made is), is not `in_progress` and is no older than `maxAgeDays`;
any other identifier, valid or not, answers the same `404`. The listing goes through `IndexQuery::selection`
(`swr-storage`, one `OR` of fixed fragments); an empty selection is answered empty without a query.

**Watermark gate (task 397, [ADR-043](../architecture/decisions/ADR-043-watermark.md#serving-rules-marked-views-and-back-fill-task-397)).**
`find_published` returns the product with its `Pixels` (`Original`, `Marked(mark)` or `Closed`), taken from `images.watermark` at the
request: `Marked` when the scope is `publicGallery` or `all`. Under `Marked` a product whose marked file of the current mark is not
ready (`ImageIndex::is_marked`, with the marked first frame as well for an MP4) is the same `404 public.not_found` on **every** route
and is left out of the listing, the search and `latest` (`visible_page` scans the index in pages of 200, at most 100 000 products, so
`total`, offsets and cursors count the visible ones). Thumbnail, preview, image, tiles, tile and download are made from the product's
**marked view** (`ImageIndex::marked_view`), never from the original; the animation route sends the marked copy, and `sizeBytes` of an
animation is its size. `overlay`, `values` and `pixel` stay as they were (coordinates and numbers, no picture) but need the product to
be ready. The downloads of the signed-in routes (`download_original`, `download_version`) serve the marked copy under a scope that
covers exports, and answer `503 image.watermark_unavailable` when the mark cannot be drawn. Tests: `tests/public_watermark.rs`.

| Route | Answer |
|---|---|
| `GET /api/v1/public/gallery` | `{title, maxAgeDays, products: [{selector, kind, value, name?}], station: {latitude, longitude} \| null}`; `station` rounded to 0.1° and only with `showStationLocation` |
| `GET /api/v1/public/gallery/latest` | `{items}`: the newest product of each selector, in the order of the configuration |
| `GET /api/v1/public/gallery/products` | `{items, total, nextCursor}`; `product` (repeated), `region` (repeated), `from` (narrows the window only), `to`, `limit` 1–100 (48), `cursor` |
| `POST /api/v1/public/gallery/search` | Task 393: `{filter?, sort?: newest\|oldest, page?, pageSize?}` (at most 8 KiB, `application/json`) → `{items, total, page, pageSize, nextPage}`; class `heavy`. `public_gallery/search.rs`: one validator (allow-list of fields, operators by type, depth ≤ 3, ≤ 12 conditions, ≤ 20 values per `in`, page ≤ 60, ≤ 1000 reachable) builds an `index::IndexFilter` that `IndexQuery` ANDs with the published-set conditions; any failure is `400 public.invalid_search` with the path of the node, a page past 1000 is `400 public.search_too_deep`, a query over 5 s is `503 public.search_timeout`. The description (`GET /api/v1/public/gallery`) serves the catalog and bounds as `search` |
| `GET /api/v1/public/gallery/products/{id}` | One product |
| `…/{id}/thumbnail`, `/preview`, `/image`, `/tiles`, `/tiles/{z}/{x}/{y}` | The private handlers after the check; `Cache-Control: public, max-age=300` |
| `…/{id}/overlay`, `/pixel` | The private handlers (`overlay.rs`, `products.rs`) after the check, same query and answer, class `read`, `no-store`, minus `navigationFrom` and `source` (a derived image names the sources it inherits from, which may not be published); never a station marker or reception data (task 300) |
| `…/{id}/values` | Task 306: only `calibration` (original) and `inherited.valuesFrom`/`valuesReason` (derived, source identifier blank); `products::public_values`; `/pixel` keeps the `source` pixel with a blank identifier |
| `…/{id}/download` | The `/image` answer as an attachment named `<satellite>_<region>_<product>_<time>Z.<ext>`; class `heavy`; no history entry. For an animation the stored file (task 392) |
| `…/{id}/animation` | Task 392: the file of a published animation, `inline`, one byte range, `export::Delivery::Public` (no `ETag`, checksum or version header, no history entry), `public, max-age=300`, class `heavy`; `404` for an image |

A product body has `id`, `product` (the selector it matches), `satellite`, `channel`, `region`, `rule`, `title`, `status`,
`time`, `widthPx`, `heightPx`, `kind` (`image` or `animation`) — never the reception, plugin, checksum, path or metadata.
An animation adds `format`, `frameCount`, `durationMs` and `sizeBytes`, read from the metadata its export wrote; its
`/thumbnail` and `/preview` are those of its first frame (its parent), and `/image`, `/tiles`, `/overlay`, `/pixel` and
`/values` answer `404 public.not_found` for it. Tests: `tests/public_gallery.rs` (the search: isolation of the published set under an `OR` of everything, injection, bounds, off, rate limit) and the unit tests of `search.rs` (bounds at the limit and one over, a deterministic random-tree run).

### Reception history

Task 170 (`501 api.not_implemented` without the history). The receptions the station recorded: one for each run of a pipeline that reached `Running`
([swr-storage.md](swr-storage.md#reception-history)). Times are UTC with the zone (`...Z`); a statistic the pipeline does not provide is `null`, never `0`.
Every query parameter has an explicit type and limit; an unknown, malformed or repeated one (except the multi-value filters) is `400 reception.invalid_query`
with one `fields` entry for each problem (field codes `reception.invalid_filter`, `invalid_time`, `invalid_sort`, `invalid_page`, `unknown_parameter`,
`malformed_query`). Contract test `crates/swr-api/tests/receptions.rs`.

| Request | Answer |
|---|---|
| `GET /api/v1/receptions` | A page, newest start first: `{items: [reception], total, offset, limit, now}`. `now` is the server time (UTC), the reference of the duration of a reception in progress. Query: `satellite`, `pipeline` and `end` (each repeatable, at most 20 values; `end` is `in_progress`, `stopped`, `error` or `interrupted`), `from` (started at or after) and `to` (started before), RFC 3339 in UTC, `sort=start` (the only one), `order` (`asc`, `desc`; default `desc`), `limit` (1 to 200, default 50), `offset` |
| `GET /api/v1/receptions/export` | Task 351 ([ADR-040](../architecture/decisions/ADR-040-export-and-integration-hooks.md) decision 2; permission `receptions.view`; heavy rate class). The history as a download: `format=csv` or `format=json` (required, once) and the filters and `order` of the list; `limit`, `offset` and `sort` other than `start` are `400 reception.invalid_query` (also `reception.invalid_format`). Every matching reception that started before the request, at most 100 000, newest first unless `order=asc`, read in pages of 200 and streamed (`Content-Disposition: attachment; filename="swr-receptions-<UTC stamp>.csv"`, `no-store`). Headers: `X-Export-Total` (matches), `X-Export-Rows` (rows promised: the smaller of the total and the limit), `X-Export-Truncated` (`true` when the total is over the limit) and `X-Export-Format` (`swr.receptions; version=1`). A CSV has no line that is not data. At most two exports run at once: another is `429 reception.too_many_exports` with `Retry-After`. Columns and units: [the user guide](../user-guide/export.md#columns-of-the-reception-export); the writer: [swr-storage.md](swr-storage.md#table-export). Contract tests in `crates/swr-api/tests/receptions.rs` |
| `GET /api/v1/receptions/facets` | `{satellites: [..], pipelines: [..]}`: the values present in the history, sorted (the filters offer them). No parameter |
| `GET /api/v1/receptions/{id}` | `{reception, now}`. Unknown: `404 reception.not_found`; an identifier that is not plain text of at most 64 characters: `400 reception.invalid_identifier`. No parameter |
| `GET /api/v1/receptions/{id}/products` | The products the reception received, in the shape and with the filters, sort and paging of `GET /api/v1/products` (the items carry the identifier of the reception in `reception`); same errors as the detail |
| `GET /api/v1/receptions/{id}/validation-report` | Task 310. One JSON download (`Content-Disposition: attachment`, `no-store`; heavy rate class) for the owner to hand over: `reportVersion`, `generatedAt`, `application` (name, version, OS, architecture), `reception` (identifier, instance, UTC times, end, versions, frequency, rate, source as `driver` and `model` only), `pass` (the predicted rise, set and maximum elevation, an estimate, and the seconds the reception began after the rise and ended after the set; `null` for a reception the gate did not start), `statistics` (including `link`, the summary the plugin kept, `null` when unavailable), `receiverSettings` (gain, AGC and Bias-T changes), `products` (type, channel, status, size, SHA-256), `iqRecordings` (the recordings of the same receiver that overlap the reception, with their file names), `log` (warnings and errors from one minute before to one minute after, scrubbed) and `unavailable` (the parts that could not be filled, each `null`, never empty). No station location, serial number, network address, user or credential. Built from stored data, so it serves any reception, also after the fact. Same errors as the detail. The detail's `statistics` also carries `linkSummary` |
| `GET /api/v1/receptions/setting-changes` | Task 262 (times are read to the whole second, as by every reception resource; `to` is exclusive, so a client that wants the current second rounds `to` up) ([ADR-029](../architecture/decisions/ADR-029-live-gain-of-a-pipeline-owned-device.md)). The receiver gain, AGC and Bias-T recorded with the receptions, oldest first: `{items: [{reception, seq, changedAt, setting, previous, value, actor}], total, offset, limit, from, to}`. `setting` is `gain`, `agc` or `biasTee`; `previous` and `value` are in the form of the SDR status (`settings.gain`, `{"mode"}`, a boolean), `previous` is `null` for the value in effect when the reception opened; `actor` is `null` while the station has no sign-in. Query: `from` and `to` (RFC 3339 in UTC; `to` defaults to now, `from` to one hour before it; at most 31 days apart, `reception.range_too_long`), `reception` (one identifier), `limit` (1 to 1 000, default 500), `offset` |

A **reception** is `{id, instance, startedAt, endedAt, endedAtIsCheckpoint, inProgress, endReason, endDetail, lastCheckpointAt, satellite, satelliteVersion, plugin,
pluginVersion, pipeline, pipelineVersion, source: {kind, playback, id, model, serial}, frequencyHz, sampleRateHz, pass, statistics, productCount}`. `pass` (task 303) is `null`, or for a
reception the pass gate started `{estimate: true, aos, los, maxElevationDeg}`, the predicted rise, set and maximum elevation. `endReason` is
`stopped` (the operator stopped it, or its source ended), `error` (`endDetail` is the code of the failure) or `interrupted` (the application stopped unexpectedly
while it ran: `endedAt` is then the **last checkpoint**, `endedAtIsCheckpoint` is `true`, and `endedAt` is `null` when no checkpoint was ever written; the end is
never invented). `source.playback` is true for an IQ file played back. `statistics` is `{packetsReceived, packetsLost, decodingErrors, filesReconstructed,
imagesReceived, sampleLoss, bufferOverruns, quality}` with `quality` `{indicator, samples, min, avg, max}` or `null` (today the indicator is `mer_db`, in dB,
of the GOES HRIT demodulator). Read-only, computed by the database at each request.

### Pointing

Tasks 111 and 112 (`crates/swr-api/src/pointing.rs`). The angles from the registered station to a tracked satellite, at an instant. Contract version: `/api/v1`, additive.

| Resource | Answer |
|---|---|
| `GET /api/v1/antenna/pointing?satellite=<id>&at=<UTC time>&source=auto\|nominal\|orbital` | `satellite` (`id`, `name`, `kind`, `orbit`, `noradId`), `time`, `position` (`source` `nominal` or `orbital`, `nominalLongitudeDeg`, and for an orbital position its `elements`: `noradId`, `epoch`, `ageSeconds` from the epoch to `time`, `ageState`, `warnAfterDays`, `source`, `fetchedAt`), `azimuth` (`defined`, `trueDeg`, `magneticDeg`), `magneticDeclination` (`deg`, `source`) or `null`, `rangeKm`, `warnings` |

Since task 112 the answer also has `elevation` (`geometricDeg`; `apparentDeg` and `usedDeg`; `refraction` with `enabled`, the `model` and the correction `deg`), `visibility` (`state` `visible`, `belowMask` or `belowHorizon`, `maskDeg`, `lowElevationWarning`, `lowElevationThresholdDeg`) and `skew` (`state` `available`, `notApplicable` with the reason `notGeostationary` or `circularPolarization`, or `unavailable` with `atZenith`; `deg`; `polarization`, `null` for an operator satellite). The refraction is **off unless `antenna.pointing.refraction` is true** and the mask is `antenna.pointing.elevationMaskDeg` (default 0, the horizon).

`satellite` defaults to the target of `antenna.pointing`, `at` to now (a UTC time, percent escapes allowed), `source` to `auto`: the position SGP4 gives from the stored orbital elements when there are some
([Orbital data](#orbital-data)), else the nominal longitude of a geostationary satellite; `nominal` and `orbital` force one. A satellite in another orbit with no stored elements is
`409 pointing.no_position`, nothing is invented. Errors: `409 pointing.station_not_registered`, `409 pointing.no_target`, `404 pointing.unknown_satellite`, `409 pointing.no_orbital_elements`,
`400 pointing.invalid_query` (an unknown or repeated parameter, a malformed value), and the `orbital.*` refusals of an unreadable set of elements or a time more than 400 days from the epoch. `warnings` holds
`pointing.elements_old` when the elements are older than `antenna.orbitalData.warnAfterDays` at `time`. The location of the station is **never part of the answer**. `501 api.not_implemented` without the configuration.
Tests: `crates/swr-api/tests/pointing.rs`.

**Satellites for the place** (task 440, `offer.rs`; `antenna.view`, additive). `GET /api/v1/antenna/satellites` takes no parameter and answers `located`, `lowestElevationDeg` (5),
`best` (an identifier, or `null` without a place or when none can be received) and `satellites`, the ones that can be received first: `id`, `name`, `elevationDeg` (`null` without a
place or for one that passes), `receivable`, `reason` (`notTransmitting`, `testingPasses`, `belowHorizon`, `onHorizon`, `testingLargeDish`, `testing`, or `null`) and
`needsClearHorizon` (receivable under 15 degrees). The rule is `swr_satellite::offer`, from the nominal longitudes. The place is never part of the answer.

**Alignment phone** (task 441, `alignment_phone.rs`; additive). Tells the page on the computer that the phone is open. `POST /api/v1/antenna/alignment/phone` (`antenna.view`), sent every 4 s by the phone
page, answers 204; `GET` of the same address (`antenna.view`) answers `connected`, true for 12 s after the last `POST`. Only the time of the last one is kept, in memory: nothing about the phone.

**Declination.** `magneticDeclination` is the operator's (`antenna.pointing.magneticDeclinationDeg`, source `magneticDeclinationSource` or `operator input`) when configured; otherwise the declination
of the station's position, height and `time` from the [magnetic model](#magnetic-model) valid at `time`, with the source `<model name> (model)`; otherwise `null` and no magnetic azimuth.

### Pass prediction

Task 208 (`crates/swr-api/src/passes.rs`). The passes of the tracked satellites over the registered station in a window. Contract version: `/api/v1`, additive.
Permission `antenna.view`.

| Resource | Answer |
|---|---|
| `GET /api/v1/antenna/passes?satellite=<id>&from=<UTC time>&hours=<n>&minElevation=<deg>&frequencyHz=<hz>` | `estimate` (always `true`), `from`, `to`, `hours`, `minElevationDeg`, `horizonMask` (`azimuthDeg`, `elevationDeg`), `refraction`, `frequencyHz`, `satellites`, `passes`, `truncated` |

`satellite` may be repeated (up to 32 tracked identifiers; every tracked satellite without it). `from` defaults to now, `hours` (1 to 168) to
`antenna.pointing.passWindowHours` (48), `minElevation` (0 to 90) to `antenna.pointing.passMinElevationDeg` (else `elevationMaskDeg`); the
horizon mask and the refraction come from `antenna.pointing`. `frequencyHz` (up to 100 GHz) adds `dopplerHz` to every point; nothing is tuned.

Each of `satellites`: `id`, `name`, `kind`, `orbit`, `noradId`, `status` (`predicted`; `alwaysVisible` or `neverVisible` for a geostationary
satellite, nominal or with geosynchronous elements, judged at `from` against the minimum and the mask, with its `elevationDeg`; `noElements` for a
satellite in another orbit with none stored; `failed` when the stored elements cannot be read or the window is more than 400 days from their
epoch), `positionSource` (`nominal`, `orbital` or `null`), `elements` (`noradId`, `epoch`, `ageSeconds` **from now**, `ageState`,
`warnAfterDays`, `source`, `fetchedAt`), `passCount` and `warnings` (`passes.elements_old`). Each of `passes` (all satellites, rise order, at most
300; `truncated` when more were found): `satelliteId`, `rise`, `culmination` and `set` (`time`, `azimuthDeg` or `null` at the zenith,
`elevationDeg`, `rangeKm`, `rangeRateKmS`, `dopplerHz`), `maxElevationDeg`, `durationSeconds`, `direction` (`northbound`/`southbound`),
`startsBeforeWindow`, `endsAfterWindow` and `path` (25 points). The calculation ([swr-satellite.md](swr-satellite.md#pass-prediction)) runs
on the blocking pool. The location of the station is **never part of the answer**. Errors: `409 passes.station_not_registered`,
`404 passes.unknown_satellite`, `400 passes.invalid_query` (unknown or repeated parameter, value out of range), `501 api.not_implemented`
without the configuration. Tests: `crates/swr-api/tests/passes.rs`.

### Magnetic model

Owner review 2026-11-21 (`crates/swr-api/src/magnetic.rs`, [ADR-033](../architecture/decisions/ADR-033-world-magnetic-model.md)). The World Magnetic Model kept in `<data>/magnetic/WMM.COF`
(`ApiContext::with_magnetic(directory, client)`; a kept file that does not read as a model is ignored and logged).

| Resource | Permission | Answer |
|---|---|---|
| `GET /api/v1/antenna/magnetic-model` | `satellites.view` | `{state, name, epoch, validUntil, release, updatedAt, source, canUpdate}`: `state` `available` (used), `expired` (kept, past its validity, not used) or `missing`; years as decimal years; `source` the address an update downloads from; `canUpdate` whether the build has an HTTP client |
| `POST /api/v1/antenna/magnetic-model/update` | `satellites.manage` | Downloads the archive from the fixed NOAA address (60 s, 1 MiB), takes the `.COF` entry out, checks it reads as a model, writes it to a temporary name and renames it; answers like `GET`. Errors: `pointing.magnetic_update_unavailable` (no client), `pointing.magnetic_update_running` (409), `pointing.magnetic_download_failed` (the transfer, with the reason), `pointing.magnetic_archive_invalid`, `pointing.magnetic_model_invalid` (400), `pointing.magnetic_model_not_saved` (500). A failed update keeps the previous model |

Without the service the resources answer `pointing.magnetic_model_unavailable` (501). Tests: `crates/swr-api/tests/magnetic.rs` (a fake client: the tests never reach the network). Run once against the real address (task 277, 2026-11-21, release build on Windows x86_64): `missing` before, the update answered 200 in 845 ms, `WMM-2025` (epoch 2025, valid until 2030, release 11/13/2024) kept in `<data>/magnetic/WMM.COF` and logged.

### Orbital data

Task 110 (`crates/swr-api/src/orbital.rs`, [ADR-030](../architecture/decisions/ADR-030-orbital-data-sources-and-outbound-requests.md)). The orbital elements (TLE or OMM) kept for the satellites the station knows, their age, the refresh from the configured
sources, the upload of a file and the position of a satellite at a time. Contract version: `/api/v1`, additive. **Tracked satellites:** the built-in profiles with a NORAD number and the operator satellites of
`antenna.pointing`; elements of any other object are never stored (counted as `ignored`).

| Resource | Answer |
|---|---|
| `GET /api/v1/antenna/orbital` | `fetch` (`enabled`, `available` = this build has an HTTP client, `refreshHours`, `warnAfterDays`, `sources`, `running`, `lastRefresh`), `satellites` (each tracked satellite with `id`, `name`, `kind` `builtin` or `operator`, `orbit`, `noradId` or `null` and its `elements` or `null`) and `other` (stored sets of satellites no longer tracked) |
| `GET /api/v1/antenna/orbital/{noradId}` | The elements: `valid` (and `problem` when the stored text no longer passes the checks), `epoch`, `ageSeconds` (from the epoch), `ageState` (`fresh` or `warning` against `warnAfterDays`), `format`, `source` (a source identifier or `upload`), `fetchedAt`, `fetchedAgeSeconds`, `geosynchronous`, `inclinationDeg`, `eccentricity`, `meanMotionRevPerDay`, `raw` (the text as received). `404 orbital.not_found` |
| `DELETE /api/v1/antenna/orbital/{noradId}` | `{noradId}`; `404 orbital.not_found` |
| `GET /api/v1/antenna/orbital/{noradId}/position?at=<UTC time>` | `time`, `epoch`, `offsetSeconds` (from the epoch, negative before it), `ageState`, `warnAfterDays`, `source`, `fetchedAt`, `eci` and `eciVelocityKmS` (TEME), `ecef` (km), `latitudeDeg`, `longitudeDeg`, `altitudeKm`. `at` is `YYYY-MM-DDTHH:MM:SSZ` (now when absent): `400 orbital.invalid_time`; more than 400 days from the epoch `400 orbital.time_out_of_range`; `409 orbital.elements_unreadable` or `orbital.propagation_failed` |
| `POST /api/v1/antenna/orbital/upload` | Body `{format: "tle" \| "omm-json", text}` (the 64 KiB body limit applies): reads and validates every entry and stores the tracked ones with the source `upload`. `stored` (each `{noradId, source, outcome}`, outcome `inserted`, `replaced`, `refreshed`, `keptNewer` or `full`), `ignored` (read but not tracked) and `rejected` (up to 20: `position`, `label`, `code`, `detail`). `400 orbital.unknown_format`, `orbital.no_elements`, `orbital.not_json`, `orbital.input_too_large`, `orbital.input_too_many`. Needs no network |
| `POST /api/v1/antenna/orbital/refresh` | Fetches the tracked satellites from the configured sources now; the report (`trigger`, `startedAt`, `finishedAt`, `requests`, `stored`, `ignored`, `errors` with `source`, `noradId`, `code`, `detail`, `rejected`). `403 orbital.fetch_disabled` while `antenna.orbitalData.enabled` is false (**no request is made**), `422 orbital.fetch_unavailable` when this build has no HTTP client, `409 orbital.refresh_running` |

**Network.** Only the sources written in `antenna.orbitalData.sources`; the URL of every request is built from a source and the catalog numbers (no request carries a URL), at most 40 requests per refresh with a pause of 0.5 s
between them, through the `Fetcher` the composition root injected (`ApiContext::with_orbital(database, fetcher)`). A failed request is an entry of `errors` and does not stop the others; one that gave no usable elements
(`orbital.no_elements`, for instance a source's answer to an unknown catalog number) is an error of that request, never stored. `501 api.not_implemented` without the store. **Schedule:**
`ApiContext::orbital_refresh_due()` (the option is on, an HTTP client exists, none is running and the interval has passed since the last attempt, or since the newest fetch in the store after a restart; after an attempt that stored nothing and failed the wait is
at most an hour) and `refresh_orbital_data("scheduled")` are what the composition root's thread calls. Tests: `crates/swr-api/tests/orbital.rs` (the fetch off by default with no request, no client, the requests made to the configured source only, a
plain URL keeping the tracked satellites, a failing source, an upload with a damaged line, unreadable uploads, an old set flagged, a position with its epoch and age, deletion, OMM, the missing store).

### Antenna alignment

Task 114 (`crates/swr-api/src/alignment.rs`). The signal an operator watches while moving an antenna, and the log of the positions and readings recorded while doing it. Contract version: `/api/v1`, additive.

| Resource | Answer |
|---|---|
| `GET /api/v1/antenna/alignment/signal?device=<id>` | `time`; `minIntervalMs`; `degradation`; `spectrum` (`state` `measuring`, `waiting`, `noBand`, `noDevice` or `notImplemented`, `provenance` always `calculated`, `device`, `measuredAt`, `snrDb`, `channelPowerDbfs`, `level`); `decoder` (`state` `available` or `unavailable`, and `channelErrorRatePercent`, `signalLevelDbfs`, `framesSynchronized`, `syncLosses`, each `{value, provenance, sampledAt}`) |
| `GET /api/v1/antenna/alignment/log` | `limit` (1 000) and `entries`, newest first |
| `POST /api/v1/antenna/alignment/log` | Body `{device?, satellite?, azimuthDeg?, elevationDeg?, skewDeg?, notes?}`; `201` with the entry. Since task 260 each entry has `gain` (additive) |
| `DELETE /api/v1/antenna/alignment/log/{id}` | `{deleted}`; `404 alignment.entry_not_found` |
| `GET /api/v1/antenna/alignment/assistant` | `session`: `null` when there is none, else `startedAt`, `updatedAt`, `step` (1 to 8), `satellite` (`null` until chosen) and `completedAt` (`null` while open). Since task 115 |
| `PUT /api/v1/antenna/alignment/assistant` | Body `{step, satellite?, completed?}`; the same answer. Starts the session when there is none, keeps its `startedAt`, keeps the first `completedAt`, and reopens a completed session when `completed` is false. `400 alignment.invalid_assistant` with `fields` (`step`: `alignment.out_of_range`, 1 to 8; `satellite`: `alignment.invalid_name`, 1 to 256 bytes); an unknown field or a missing step is `400 api.malformed_body` |
| `DELETE /api/v1/antenna/alignment/assistant` | `{cleared}`: `false` when there was no session |

**Signal.** One answer combines the two sources and labels each. The **spectrum estimate** is the measurement of the band selected for the device with `PUT /api/v1/sdr/devices/{id}/signal-quality` ([Spectrum](#spectrum), task 055),
calculated from its averaged spectrum; the server measures only while somebody watches the device (a `spectrum.frames` subscription), so the page keeps one of the smallest width and rate. The **decoder** values are the monitor
measurements `pipeline.channel_error_rate_percent` and `pipeline.signal_level_dbfs` (estimates of the demodulator) and the counters `pipeline.frames_synchronized` and `pipeline.sync_losses`, each with the provenance the monitor
gives it; a counter that grows between two readings means the decoder is synchronized. A source with nothing says why (`state`) and carries `null` values: **nothing is filled in and nothing is zero**. `device` is the only query
parameter (at most 256 bytes); anything else, an empty or a repeated one is `400 alignment.invalid_query`. The resource needs no store.

**Rate.** `minIntervalMs` is the shortest interval the page should read the signal at: half the `interfaceUpdateIntervalMs` of the performance profile, never below 250 ms, then stretched by the degradation level as operational information
(twice when reduced, four times when minimal). It is higher than the rate of the other state channels and bounded by the platform, and only the page that is open and in front reads it.

**Log.** `501 api.not_implemented` without the store. The operator enters the positions and notes; the readings stored with an entry are the ones **the server reads at that moment** (the same two sources, a source that has none leaves
its part `null`), never values sent by the client: a body with any other field is `400 api.malformed_body`. Ranges: azimuth 0 to 360, elevation -90 to 90, skew -180 to 180 degrees, notes at most 2 000 bytes, identifiers 1 to 256 bytes; each
field outside them is an entry of `fields` of `400 alignment.invalid_entry` (`alignment.out_of_range`, `alignment.too_long`, `alignment.invalid_name`). A full log is `409 alignment.log_full`. The station location is not part of an entry.

**Assistant state** (task 115, additive; `501 api.not_implemented` without the store; `antenna.view` to read, `antenna.manage` to change). The place of the eight-step alignment assistant, so a session resumes from another
browser: one session at a time, kept in the table `alignment_assistant`. It holds the step, the satellite profile chosen and the times, **no location, no reading and no secret**; the positions the operator records are the
entries of the log. Contract tests in `crates/swr-api/tests/alignment.rs` (no session, start and resume, the start kept by later steps, completion, clear, the step and satellite limits, unknown field, without the store).

**Gain of an entry** (task 260, additive). Each entry has `gain`: the receiver gain the named device reports as applied when the entry is recorded, in the form of `settings.gain` of the
[SDR status](#sdr-device-control) (`{"overallDb"}`, `{"stages": [{"stage", "db", "index"}]}` or `{"preset", "index"}`), read by the server from the last status snapshot of the device (it never waits for
the device), like the readings. `null` when no device is named, the device is not open or was never configured, and for entries recorded before. The client cannot send it. Contract test in
`crates/swr-api/tests/sdr_control.rs` (a simulated device: not open, an overall gain, a preset, no device, the list).
Storage: [swr-storage.md](swr-storage.md#alignment-log). Contract test `crates/swr-api/tests/alignment.rs`; the `measuring` state needs a running tap and is covered by the browser test `frontend/e2e/antenna-signal.spec.ts`.

### Text search API (task 378)

`crates/swr-api/src/text_search/` (`501 api.not_implemented` while the text index is off). Internal routes behind the session for the search screen (task 379) and
for scripts of a signed-in user; they are **not** part of the public API of [ADR-041](../architecture/decisions/ADR-041-public-api.md) (a token never reaches
them; a `texts:read` scope would need an amendment). They search the received text of the two sources, `bulletins` (EMWIN) and `dcs` (GOES DCS), kept by the
[text index](text-index.md) (memory buffer first, then the database), with the typed filter tree of that module.

| Request | Answer |
|---|---|
| `GET /api/v1/text-search/catalog` | `receptions.view`. The fields of each source (`key`, `labelKey`, `type`, `sortable`, `filterable`, `selectable`, `defaultColumn`, `operators`, `values` of an enumeration), the operators of each type, the default columns and sort, the limits (`LimitsBody`: depths, sizes, `defaultPageSize`, `maxPageSize`, timeouts) and `{recordCount, recordCountApproximate, oldestAt, newestAt}` of each source |
| `POST /api/v1/text-search/query` | `receptions.view`; a POST, so the write rate class (the limits below protect it too). Body `{source, filter?, columns?, sort?: [{field, direction?}], page?, pageSize?, includeTotal?}` (`page` is 1-based; `includeTotal` is `false` by default). Answer `{source, columns: [{key, type}], rows: [{id, values, cut?}], page, pageSize, hasMore, total, totalApproximate, sourceRows, elapsedMs}`; `total` is `null` (and `totalApproximate` true) when the count took more than its limit or `includeTotal` was not asked |
| `POST /api/v1/text-search/export` | `images.export`, heavy rate class. Body `{source, filter?, columns?, sort?, format}` (no paging; `format` is `csv` or `json`). The matching rows received up to the request, newest first unless `sort` says otherwise, read in pages of 500 and streamed; headers `X-Export-Total`, `X-Export-Rows`, `X-Export-Truncated`, `X-Export-Format` (`swr.text-bulletins; version=1`) and `Content-Disposition: attachment; filename="swr-text-<source>-<UTC stamp>.<format>"` |
| `GET /api/v1/text-search/{source}/{id}` | `receptions.view`. One record with every field and the whole text (a table cell is cut at 300 characters, `cut` lists the columns). Unknown: `404 textsearch.not_found` |
| `GET /api/v1/text-search/filters`, `POST` | The caller's saved filters (`?source=` narrows; most recently changed first) and the creation of one (`201`): `{name, source, definition}` |
| `GET`, `PUT`, `DELETE /api/v1/text-search/filters/{id}` | One saved filter of the caller; another user's identifier is `404 textsearch.not_found`; `DELETE` is `204` |

**The filter** is a recursive group `{"op": "and"|"or"|"not", "children": [...]}` whose leaves are conditions `{"field", "operator", "value"|"values"}`; a body may also
be a single condition. A group may hold groups, to the depth of the limits, so `A and (B or (C and not D))` is one request. A group with no child is dropped; a request with
nothing left selects everything. Operators by type: text (`equals`, `not_equals`, `contains`, `starts_with`, `ends_with`, `in`, `not_in`, `is_empty`, `not_empty`), the
field `text` (`match`, a full-text search with words, `prefix*` and "phrases", `contains`, `starts_with`, `ends_with`, `is_empty`, `not_empty`), integer and decimal (`equals`,
`not_equals`, `greater`, `greater_or_equal`, `less`, `less_or_equal`, `between`, `in`, `not_in`, `is_empty`, `not_empty`), datetime (the comparisons and `between`, RFC 3339 in UTC or
milliseconds), enumeration and boolean (`equals`, `not_equals`, `in`, `not_in` for an enumeration, `is_empty`, `not_empty`). A value is converted to the type of its field; a `null`
`value` on `is_empty` and `not_empty` is the same as none. `between` with swapped bounds is put in order.

**Where the idea comes from.** The dynamic filter (groups of conditions, each group with its own AND/OR, each condition a field, an operator and a value, chosen by the user) is the
one of the owner's `flightdata_feeder` project. What is different here: the groups are a **tree** of any depth up to the limit instead of two fixed levels, with `not`; the
operators are **typed** (a number is never compared as text, an enumeration lists its values); every field, operator, column and sort key is looked up in the catalogue, which is also
the whitelist of the SQL builder, and every value is a bound parameter; the limits are explicit and each has its code; and the same body runs on the memory buffer and on the database.

**Limits** (`textsearch.*`, `400` unless noted; the field path is in `fields`): depth 5 (`too_deep`), 50 conditions (`too_many_conditions`), 200 values in a list (`too_many_values`), 512 octets in a text value
(`value_too_long`), 3 sort keys (`too_many_sort_keys`), page size 1 to 500 (`invalid_page`), page offset at most 50 000 (`page_too_deep`; use a narrower filter or the export). The statement
has 5 s, a total 2 s; past its time the query is `429 textsearch.query_timeout` and a total is approximate. Two searches at once for a user and six in all
(`429 textsearch.too_many_searches`, `Retry-After`), two exports at once (`429 textsearch.too_many_exports`). Other codes: `unknown_source`, `invalid_filter`, `unknown_field`,
`unknown_operator`, `operator_not_allowed`, `invalid_value`, `invalid_columns`, `invalid_sort`, `invalid_format`, `invalid_name`, `definition_too_large`, `filter_name_taken` (`409`),
`filter_limit` (`429`, 50 saved filters for a user) and `not_found` (`404`). The limits are the same in the catalogue answer.

**Export.** At most 100 000 rows and 128 MiB; past the size the stream is cut with an error, because the headers have already promised the rows, so narrow the filter or drop the `text` column.
Text cells follow the formula guard of the [table writer](swr-storage.md#table-export). Each export writes two entries of the `Security` log (started, finished) with the user, source, format, row and column
counts, never text. Saved filters: [swr-storage.md](swr-storage.md#saved-text-search-filters). Contract tests: `crates/swr-api/tests/text_search.rs` (every operator of every type against known data,
nested groups, hostile values, pages, sort, totals, approximate totals, time limit, concurrency, saved filters of two users, export equal to the query, permissions and a token); the engine-side tests are
in [text-index.md](text-index.md#tests). Security review: [rest-review.md](../security/rest-review.md#text-search).

### Reception quality history

Tasks 226 and 423 (`501 api.not_implemented` without the history; `crates/swr-api/src/quality.rs`). The per-minute aggregates of the reception and pipeline measurements
([swr-monitor.md](swr-monitor.md#minutes-of-the-quality-history-task-423), written by the recorder of [app.md](app.md#quality-history); the rows that earlier versions left in the database are joined to them), served with **server-side downsampling** so a chart of minutes or of weeks never
receives more than `maxPoints` points of a series. Times are UTC with the zone (`...Z`); a value a measurement did not have in a minute is `null`, never `0`. Every query parameter has an explicit type
and limit; an unknown, malformed or repeated one is `400 quality.invalid_query` with one `fields` entry for each problem (field codes `quality.invalid_name`, `too_many_names`, `missing_names`, `invalid_time`,
`range_too_long`, `invalid_points`, `unknown_parameter`, `malformed_query`). Contract test `crates/swr-api/tests/quality.rs`; the parameter rules also have unit tests in the module. The resources are
read-only and public while authentication does not exist.

| Request | Answer |
|---|---|
| `GET /api/v1/quality/measurements` | `{enabled, keepDays, measurements: [{name, unit, provenance, current, lastStoredAt}]}`, sorted by name. `enabled` and `keepDays` are `monitoring.qualityHistory.enabled` and `keepDays` (the longest range of a series). `unit` and `provenance` (`measured`, `calculated`, `estimate`, `unavailable` **now**) come from the monitor measurement of the same name; a name the monitor no longer publishes is listed with `current: false` and `null` unit and provenance (its history is kept until it ages out). The monitor specification has no description: the interface labels the names itself. No parameter |
| `GET /api/v1/quality/series?names=a,b&from=&to=&maxPoints=` | `{bucketMinutes, series: [{name, unit, points}]}` with one series for each name asked for, in the order asked; `unit` is `null` when the monitor does not publish the name. A point is `[minuteStart, min, mean, max, last, samples, unavailable]`: the start of the minute or of the bucket (UTC), the smallest, the mean weighted by the samples, the largest and the last value (`null` without a value), the samples folded and the samples that were unavailable. A name with nothing stored in the range has an empty series. `bucketMinutes` is 1 when the range has at most `maxPoints` minutes, otherwise `ceil(minutes / maxPoints)`: the stored minutes are aggregated in buckets of that many minutes counted from `from` (the last bucket may be shorter) |

Query of the series: `names` is required, 1 to 12 distinct names of lowercase letters, digits, `_` and `.` of at most 64 characters, separated by commas; `from` and `to` are RFC 3339 times in UTC (`2026-11-14T12:00:00Z`),
the range is rounded outward to whole minutes, `to` defaults to now and `from` to one hour before `to`, and the range may not be longer than `monitoring.qualityHistory.keepDays` days (counted on the times given);
`maxPoints` is a whole number from 10 to 2000 (default 720), and a series never has more points than that.

### Product catalog

`GET /api/v1/catalog` (task 218; `501 api.not_implemented` without the satellite manager or the image index). Per satellite of the loaded profiles, what
the plugins of its transmissions describe, joined to the counts of the index (`swr_storage::index::counts`):
`{ satellites: [{ id, name, activeTransmission, productKinds: [...], channels: [...] }] }`. The **active transmission** is the first transmission of the
profile. A **product kind** is `{ id, described, name, description, virtualChannels, nominalRepeatMinutes, source, verifiedOn, count, latest }`; a **channel** is
`{ id, described, instrument, number, wavelengthMicrometers, category, shortName, shows, uses, transmissions, source, verifiedOn, count, latest,
carriedByActiveTransmission }`. The texts are `{ "en", "pt-BR" }`; the interface picks the language. `count` is the number of indexed products and `latest` the UTC time of the latest
(`null` for none). `carriedByActiveTransmission` is true when the channel's `transmissions` contains the active transmission id. A value present in the index and
absent from the catalogs follows the described ones as `{ id, described: false, count, latest }` (a channel also `carriedByActiveTransmission: false`); a satellite
present in the index with no profile is listed with every value undescribed. Without a catalog in the context every value is undescribed. Read-only, computed at each request;
contract test `crates/swr-api/tests/products.rs`.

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

### Metrics history (task 406)

Permission `monitor.view`. Source: the `MetricsHistory` of [swr-monitor.md](swr-monitor.md#metrics-history-task-406),
given with `SystemContext::with_metrics`; without it both resources answer `501 api.not_implemented`.
The live append of a chart uses the existing `monitor.snapshot` channel.

`GET /api/v1/metrics/series` lists the series kept: `enabled`, `keepDays`, `flushMinutes`, `startedAt` (the `fine` tier holds nothing older) and `series`, each `{name, unit, kind, provenance, thresholds, oldest, kept}`.
Task 425 added `capacity` (most series kept), `bytesPerSeries`, `kept` (`false` for a series no longer recorded that still has points) and `leftOut`: `[{name, unit, reason}]`, the numeric measurements that are not recorded,
with `reason` `cap` (no place left) or `notSelected` (`monitoring.metricsHistory.series` chose others). The fields are additive.

`GET /api/v1/metrics/history` answers the points of one to 24 series:

| Query | Meaning |
|---|---|
| `names` | Comma separated, 1 to 24 valid, distinct names. An unknown name answers an empty series with `kind: null` |
| `range` | `15m`, `1h`, `6h`, `24h` or `7d`; or `from` and `to` (Unix seconds or RFC 3339), never both forms, at most 7 days |
| `maxPoints` | 10 to 2 000, default 720 |
| `compare` | `previous`: the same length of time before the range, as `previous` |

A point is `[time, min, mean, max, last]` (Unix seconds; a gap is `null` in the four values). The answer
has `from`, `to`, `stepSeconds`, `tier` and, per series, `name`, `unit`, `kind`, `points`, `summary`
(`min`, `mean`, `max`, `change`), `latest` and `previous`. A bad query answers `400 metrics.invalid_query`
with the offending fields. Tests: `tests/metrics.rs`.

### Alerts (task 315)

`501 api.not_implemented` without the alert history. Alerts only inform: no endpoint acts on the station. Times are UTC with the zone (`...Z`); a value an
alert does not have is `null`. Parameters are validated like the other histories: `400 alert.invalid_query` with one `fields` entry for each problem
(`alert.invalid_filter`, `invalid_time`, `invalid_page`, `unknown_parameter`, `malformed_query`).

| Resource | Permission | Answer |
|---|---|---|
| `GET /api/v1/alerts` | `alerts.view` | `{items, total, offset, limit, now}`, last raised first. Filters: `from`, `to` (time raised, UTC), `state` (`active`, `resolved`, `withdrawn`), `severity`, `source`, `rule`, `acknowledged` (`true`/`false`); `limit` 1 to 500 (default 50), `offset` |
| `GET /api/v1/alerts/{id}` | `alerts.view` | `{alert}`; `404 alert.not_found`, `400 alert.invalid_identifier` |
| `GET /api/v1/alerts/count` | `alerts.view` | `{active}` |
| `POST /api/v1/alerts/{id}/acknowledge` | `alerts.acknowledge` | `{alert, changed}`. Records the signed-in user and the time (`local` while the station has no sign-in); idempotent: a second call changes nothing, answers `changed: false` and keeps the first acknowledgment. An ended alert can be acknowledged |
| `GET /api/v1/alerts/rules` | `alerts.view` | `{items, noise, revision}`: the rules and noise settings in effect, read from the configuration. Each item has `id`, `source`, `condition`, `threshold`, `forSeconds`, `severity`, `enabled` and `status`: `available`, or `notImplemented` for a source this version does not read yet (`AlertSource::is_connected`): the rule is kept and never fires. Rules change with `PUT /api/v1/config/alerts` (`config.change`, with its version check); there is no write endpoint here |
| `GET /api/v1/alerts/channels` | `alerts.manage` | `{items}` (task 318), each with `channel`, `enabled`, `configured`, `secretSet` (`null` when the credential store cannot be read), `queued`, `delivered`, `failed`, `dropped` (since the start) and `last`: `{at, delivered, error, status, attempts, test}` or `null`. The settings are `alerts.channels` of the configuration |
| `POST /api/v1/alerts/channels/{channel}/test` | `alerts.manage` | One test message to the **saved** address, also while the channel is off; answers its outcome (as `last`) with `200` when it was delivered or not. `409 alert.channel_not_configured`, `409 alert.channel_test_running` |
| `PUT /api/v1/alerts/channels/{channel}/secret` | `alerts.manage` | Body `{secret}`, 1 to 1024 visible ASCII characters with inner spaces (for `email`, the password, which therefore cannot have other characters); answers `{channel, secretSet}`, never the secret. `400 alert.invalid_secret` |
| `DELETE /api/v1/alerts/channels/{channel}/secret` | `alerts.manage` | Removes it; the same answer |

An unknown channel is `404 alert.channel_not_found` in the three last ones. The diagnostic bundle replaces the URL of a channel by whether it is set.

An alert has `id`, `rule`, `source`, `condition`, `threshold`, `severity`, `subjects`, `subjectCount`, `value`, `occurrences`, `state`, `since`, `raised`,
`repeated`, `repeats`, `ended` and `acknowledged` (`{at, by}` or `null`). No answer or notice carries a secret. The channel is `alerts.events`
([Channels](#channels)). Tests: `tests/security/alerts.rs` (authorization of each endpoint per role, filters, paging, acknowledgment, no secret),
`tests/websocket.rs` (a raised alert reaches a subscribed client), the endpoint matrix of the security suite (every route, every kind of caller).

### External API (task 364)

`src/external/` ([ADR-041](../architecture/decisions/ADR-041-public-api.md) decisions 1, 2 and 8). Seventeen `GET` routes under `/api/external/v1` (the sixteen resources of task 364 and the event stream of task 365), declared in
`external_routes()` with `Routes::get_external` and served by `router()` beside the routes of the interface. A token opens a route with its
scope ([authorization.md](../security/authorization.md#routes-of-the-external-api-tasks-364-and-365)); the pipeline of a token request is in
[Bearer authentication](#bearer-authentication). The bodies are types of their own, written field by field (no `flatten`, no `skip_serializing_if`, no
internal type: a source scan in `external/mod.rs` fails otherwise), so a field added to an internal type is never public by itself; the queries are the
ones of the internal handlers (`receptions::list`, `index::list`, `quality::query_series`, `alerts::list` ...), the image and download handlers are the
internal ones after the same checks. A key is always present: an unknown value is `null`.

| Route | Scope | Answer |
|---|---|---|
| `/token` | any | `name`, `scopes`, `expiresAt` of the token used |
| `/status` | `status:read` | `state {state, reason, since}`, `version`, `startedAt`, `uptimeSeconds`, `now` |
| `/satellites`, `/satellites/{id}` | `satellites:read` | `id`, `name`, `operator`, `orbitType` (`geostationary`, `other`), `longitudeDeg`, `status`, `selected`, `transmissions [{id, frequencyHz, polarization}]` (the frequency in effect, an operator override included) |
| `/receptions`, `/receptions/{id}` | `receptions:read` | `id`, `satellite`, `startedAt`, `endedAt`, `endedAtIsCheckpoint`, `inProgress`, `endReason`, `playback`, `frequencyHz`, `packetsReceived`, `packetsLost`, `decodingErrors`, `filesReconstructed`, `imagesReceived`, `quality {indicator, samples, min, avg, max}`, `productCount`. Filters `satellite` (repeatable, up to 20), `from`, `to` (start time) |
| `/products`, `/products/{id}` | `products:read` | `id`, `satellite`, `channel`, `region`, `type`, `title`, `format`, `media`, `status`, `time`, `timeFromReception`, `indexedAt`, `receptionId`, `relayedVia`, `derivedFrom`, `rule`, `widthPx`, `heightPx`, `sizeBytes`, `sha256` (of the stored file). Filters `satellite`, `channel`, `region`, `type`, `status` (repeatable), `media`, `receptionId`, `from`, `to` (product time) |
| `/products/latest?satellite=` | `products:read` | `items`: the newest product of each kind, channel and region of the satellite (at most 200), with the fields of the index row (`id`, `satellite`, `channel`, `region`, `type`, `title`, `status`, `time`, `rule`, `widthPx`, `heightPx`); `satellite` is required, `404` for one the station has no profile of |
| `/products/{id}/thumbnail`, `/preview` | `products:read` | The PNG or JPEG, with `ETag`, `Cache-Control: private` and `304` to `If-None-Match`; `503 image.thumbnail_not_ready` or `image.rendition_not_ready` with `Retry-After` while it is made |
| `/products/{id}/download` | `products:download` | The stored file, with `ETag`, `304`, one `Range` (`206`; `416` beyond the end); rate class `heavy`, 4 downloads at once in all |
| `/quality/measurements` | `quality:read` | `items [{name, unit, provenance, current, lastStoredAt}]`, `keepDays` |
| `/quality/series` | `quality:read` | `names` (1 to 12, required), `from`, `to` (at most `keepDays` apart; the last hour without them), `maxPoints` (10 to 2 000): `bucketMinutes`, `series [{name, unit, points [{time, min, mean, max, last, samples, unavailable}]}]` |
| `/alerts`, `/alerts/{id}` | `alerts:read` | `id`, `rule`, `source`, `condition`, `threshold`, `severity`, `value`, `subjectCount`, `state`, `since`, `raisedAt`, `endedAt`, `acknowledged` (yes or no). The list is the active alerts, last raised first; the detail also reads an ended one. **No `security.*` alert** is served: it is absent from the list and `404` by identifier |

Collections give `{items, nextCursor}` newest first, with no total: `limit` 1 to 200 (default 50) and the opaque `cursor` (`nextCursor` of the previous page, `null`
on the last). Every other parameter, a repeated one (except the filters above) and a malformed one is `400 external.invalid_query` with a `fields` entry
(`external.invalid_parameter`, `external.invalid_cursor`, `external.unknown_parameter`, `external.malformed_query`); an unknown or malformed identifier
is `404 external.not_found`, the same answer. Left out on purpose: the station name and location, devices, serial numbers and the source of a reception, the
subjects of an alert and who acknowledged it, paths, areas, the bit depth, pass predictions, plugin and pipeline names. The errors of the renditions and of the
file keep their `image.*` codes. Contract samples of every answer, errors included, are `tests/data/api/external-v1/*.json`: the test of `tests/external_api.rs`
fails when a field is removed, renamed, added or changes type, and `SWR_UPDATE_SAMPLES=1` writes them again after a deliberate change.

**Deprecation** (decision 8). `Routes::deprecated(Deprecation {since, sunset, link})`, right after the declaration, adds to every answer of the route
`Deprecation: @<since>` (RFC 9745), `Sunset: <IMF-fixdate>` (RFC 8594, when the date is known) and `Link: <link>; rel="deprecation"`; the entry of the endpoint
reference names the same dates. It only takes a route of the external API. No route is deprecated in the first version; `token_tests.rs` tests it on a test route.

### Event stream (task 365)

`GET /api/external/v1/events`, server-sent events (`text/event-stream`), in `src/external/` (`events.rs` the route, `feed.rs` the sources, `stream.rs` the memory;
[ADR-041](../architecture/decisions/ADR-041-public-api.md) decision 6). The route takes any valid token (`any` in the table of
[authorization.md](../security/authorization.md#routes-of-the-external-api-tasks-364-and-365)); the scope of each type is checked by the handler, because one stream
may carry several. Security review of the stream: [websocket-security.md](../security/websocket-security.md#event-stream-of-the-external-api-task-365).

| Type | When | Scope | `resource` |
|---|---|---|---|
| `product.stored` | the product entered the index (`IndexEvent::Indexed`) | `products:read` | `/api/external/v1/products/{id}` |
| `product.completed` | a product that was still being received when it was indexed got a final status (`IndexEvent::Updated` with a status other than `in_progress`; the ids seen in progress are remembered, at most 512) | `products:read` | same |
| `reception.started`, `reception.ended` | `ReceptionEvent::Opened`, `Closed` (a checkpoint is not an event) | `receptions:read` | `/api/external/v1/receptions/{id}` |
| `alert.raised`, `alert.ended` | a record `raised`; a record `resolved` or `withdrawn` (the resource says which). A repeat is not an event. **No `security.*` alert** | `alerts:read` | `/api/external/v1/alerts/{id}` |
| `stream.gap` | events were lost (below); sent whatever the filter | none | `null` |

Each block has the lines `id` (a number, increasing, never reused in a run), `event` (the type) and `data`: `{"type", "time", "id", "resource"}`, where `id` is the
identifier of the product, reception or alert (`null` for a gap), `time` is UTC and `resource` is its address. The state is read from the resource, so a lost or
repeated event does no harm. The stream starts with `retry: 3000` (the wait of a client that reconnects), and every 20 s of silence sends a comment (`: keep-alive`).

- **Filter.** `types=` lists types separated by commas; any other parameter, a repeated one, an unknown type or `stream.gap` is `400 external.invalid_query`. A type
  without its scope is `403 auth.scope_missing` naming it; without the parameter the client gets every type its scopes allow, and `403` (naming `products:read`)
  when there is none.
- **One memory for all.** The feed subscribes once to each source (the index, the receptions and the alerts, queues of 256) and writes the events to a ring of 1 024
  (256 on the Raspberry Pi 3: `StreamLimits::for_profile`). A client only holds the number of the last event it was sent, so a slow client costs the others and the
  sources nothing, and no queue grows with the number of clients. A feed that lost events (a full queue of a source) writes a `stream.gap` into the ring, in place.
- **Resumption.** A client that sends `Last-Event-ID` continues from there if the ring still has what follows it; if it does not, or the id comes from another run
  (the numbers start at the time in milliseconds, so every number of a later run is higher), the stream sends `stream.gap` first (its `id` line is the number before the
  first event kept, so a break right after it resumes exactly there) and goes on from the oldest event kept. A client that was too slow is told the same way. A
  `Last-Event-ID` that is not a number is ignored. No guarantee of delivery: after a gap the client reads the lists again.
- **Bounds.** 2 streams for each token and 8 in all (4 on the Raspberry Pi 3), else `503 api.stream_limit`; the place is taken before the answer and given back when the
  body is dropped. A chunk the transport did not take for 30 s (a client that does not read) drops the stream and **closes its connection**
  (`ConnectionControl`, a handle each request carries to close the connection it came on), and its place goes back at once.
- **The limit of a request.** The 30 s limit (`request_timeout`) is the time to the answer's headers, which the stream sends at once; what follows is bounded by the
  checks above and below, so the limit stays unchanged for every other route.
- **The token.** A revoked token (which includes a disabled or deleted owner and a reset password) ends the stream at once: the stream subscribes to the token events.
  Every 5 s (`recheck`) `Authenticator::api_token_standing` is read (memory only, no use is recorded): an expired token, or an owner whose role no longer holds the
  permission behind a scope the stream carries, ends it, so an expiry is seen within 5 s (the ADR allows 60 s). The last block is a comment (`: end revoked`,
  `: end token`, `: end shutdown`) and the body ends; a reconnection is answered `401` or `403` as any request. The three scopes of the stream belong to the viewer
  role, so a demotion cannot reach them today; the check is there for a scope of a higher role.
- **Shutdown.** The shutdown signal ends every stream with `: end shutdown`; the server's graceful stop waits for them.
- **Proxy.** `X-Accel-Buffering: no` and `Cache-Control: no-cache, no-transform` are sent; the settings of the proxy are in
  [network-security.md](../security/network-security.md#reverse-proxy).

### Interface preferences (task 407)

The dashboard style, theme, density, menu variant and the layout of each style of a person, kept by the server so a choice follows the
person to every device ([ADR-044](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md), decision 4; the shape is
[ui-preferences.schema.json](../frontend/schemas/ui-preferences.schema.json)). `src/preferences/` (`mod.rs` the resources, `validate.rs` the check
of the document); the store is [`swr_storage::ui_preferences`](swr-storage.md#interface-preferences-task-407).

| Request | Access | Answer |
|---|---|---|
| `GET /api/v1/preferences/ui` | `public` | `{revision, updatedAt, preferences, defaults}` with `ETag: "<revision>"`. `defaults` are the five administrator defaults (`interface.dashboardStyle`, `dashboardPreset`, `theme`, `density`, `menuVariant` of the configuration, [swr-config.md](swr-config.md#configuration-screen-support-task-034)). Signed out, or with authentication off, `revision`, `updatedAt` and `preferences` are `null`. Signed in without a document, `revision` is 0 and `preferences` `null`. A stored document of a newer `schemaVersion` (after a return to an older binary) is answered as `preferences: null` with its revision and is replaced only when the user saves |
| `PUT /api/v1/preferences/ui` | `authenticated` | Body: the whole document. `If-Match: "<revision>"` is required (`"0"` creates). `200 {revision, updatedAt}` with the new `ETag` |

- There is no user identifier in the request: the user of the session is the only one that can be read or written, administrators included. With authentication
  off there is no user: `PUT` is `501 api.not_implemented` and the interface keeps its choices in the browser.
- Errors: `428 api.precondition_required` (no `If-Match`); `400 api.malformed_body` (an `If-Match` that is not a revision); `400 preferences.invalid` with one `fields`
  entry for each problem (`field` is a path such as `$.theme` or `$.dashboards.widgets-story.pages.main.grids.pc[1]`, `code` one of `unknown_key`, `wrong_type`,
  `not_accepted`, `missing`, `pattern`, `out_of_range`, `too_many`, `too_many_widgets`, `too_long`, `repeated`, `unknown_widget`, `placed_twice`,
  `wider_than_the_grid`, `overlap`, `too_large`); `409 preferences.stale_revision` with the error object and, beside it, `revision`, `updatedAt` and `preferences` of
  the current document (with its `ETag`); the size errors of the API above the general limit of 64 KiB.
- The document is bounded at 48 KiB of JSON, 48 widgets for each style, 8 pages for each style and 24 pins. The server checks the schema, the layout rules that a schema cannot
  express (unique instance identifiers, a place only for an existing instance, no place outside the columns of its device class, no overlap) and the form of each widget `type`
  and `options` (a flat, bounded object); it does not know the widget catalogue, which the interface checks with its registry. An unknown key is refused: the schema is the only
  accepted shape. No secret belongs in it.
- Every successful write is a `Security` log entry (user and revision, never the content); the rate class is the one of every write. Removing a user deletes their row.
- Tests: `tests/preferences.rs` (signed-out read, own-only access, revision and conflict, invalid and oversized documents, newer schema, removal of the user), the
  tests of `src/preferences/validate.rs` (the example of the schema and every invalid variation of `scripts/check-ui-schemas.py`) and the public allow-list of `tests/auth.rs`.

### Logs (task 156)

The history of the log files, the export, the diagnostic bundle and the intake of the interface's errors;
the live stream is the `logs.entries` channel below. The data is read with `swr_logging::query`
([swr-logging.md](swr-logging.md#reading-the-files-back-swr_loggingquery-task-156)): streamed, bounded and
redacted again. Every resource needs `logs.view` (operator), except the intake (`authenticated`). The
`Security` category is **left out of every answer** (history, export, bundle and stream) unless the requester
holds `logs.security` (administrator); asking for it by name does not return it. Without the logging system
(`ApiContext::with_logs`) the resources answer `501 api.not_implemented`. When file output is off the history
and the export read the recent-entries buffer and say so (`source: "memory"`).

| Resource | Behavior |
|---|---|
| `GET /api/v1/logs` | A page, newest first: `{entries: [{seq, time, level, category, message, fields}], total, complete, more, offset, limit, source, categories, levels}`. Query: `from`, `to` (RFC 3339 in UTC with `Z`), `category` (names, comma-separated), `level` (`error`, `warning`, `information`, `debug`, `trace`: the least severe wanted), `q` (words that must all appear, at most 128 plain characters), `offset` (at most 10 000), `limit` (1 to 500, default 100). Unknown, malformed or repeated parameters are `400 logs.invalid_request` naming the parameter in `fields`. `complete: false` means the read stopped after five seconds and older entries may be missing |
| `GET /api/v1/logs/export` | The same filters (without `offset` and `limit`) plus `format` = `jsonl` (default, one JSON object per line as stored) or `text` (the console lines). Oldest first, at most 8 MiB; a download (`Content-Disposition: attachment; filename="satwebreceiver-logs-<UTC time>.jsonl"` or `.log`, `Cache-Control: no-store`). `X-Log-Entries` is the number of entries in it and `X-Log-Truncated` is `true` when more matched than fit |
| `GET /api/v1/logs/bundle` | One `.tar` archive (ustar, written without a dependency) for a support request: `README.txt`; `info.json` (the system information, the platform and performance profile, the number of log entries and whether `Security` is included); `config.json` (the effective configuration: every field the schema marks secret replaced by `{"set": <bool>}`, the station record replaced by `{"registered": <bool>}` because its location is personal data, and any value under a name containing `password`, `passwd`, `token`, `secret`, `api_key` or `credential` replaced by whether it is set); `logs.jsonl` (the latest 2 000 entries, oldest first). Named `satwebreceiver-diagnostics-<UTC time>.tar` |
| `POST /api/v1/logs/frontend` | `{level: "error" \| "warning" \| "information", message, component?, detail?, url?}` (unknown members are refused; the message at most 512 characters, the component 64, the detail 2 000 and the address 256). Written to the `Frontend` category with the fields `component`, `url` and `detail`; control characters are replaced by spaces, the value after a sensitive name (`token=...`, `"password": "..."`) is replaced by `[redacted]`, the address loses its query and fragment, and the log keeps the first 256 characters of the detail. `204`. At most **20 reports per minute for the whole application** (a fixed window); the next one is `429 logs.report_rate_limited`. A bad body is `400 logs.invalid_request` |

The interface limits itself further (five different reports per minute, the same message once), see
[../frontend/components.md](../frontend/components.md#logs-task-156).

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
| No valid session while authentication is active | 401 | `auth.not_authenticated` |
| Password change due | 403 | `auth.password_change_required` |
| Connection limit reached (total, per user or per client address), or the application is stopping | 503 | `api.ws_connection_limit` |

The session is checked by the authorization layer like any request (the route is `authenticated`);
the handler records the user, the session identifier and the client address of the connection for
the limits and the session watch. A connection closes with 4401 when its session ends and 4402 when
it is renewed (task 120, [websocket-security.md](../security/websocket-security.md)).

### Messages

JSON text frames, an object with `type`. Client to server: `subscribe` and `unsubscribe` (fields
`id`, `channel`, optional `params`). Server to client: `subscribed`, `unsubscribed`, `event` and
`error`. The tables of the conventions apply; decisions where they left a detail open:

- `id` is a text of 1 to 64 characters without control characters; the answer repeats it. The fields
  are `type`, `id`, `channel` and `params`; any other is refused with `api.ws_unknown_field` (task 120;
  before it, unknown fields were ignored), which counts as a violation.
- `params` must be an object when present. Only the [spectrum channel](#spectrum) takes parameters; for every other
  channel a non-empty `params` is refused as an invalid field.
- Every valid request gets exactly one answer: `subscribed`/`unsubscribed`, or `error` with the same
  `id`. An `error` for a message with no usable `id` carries `"id": null`. The `error` object is the
  one of the REST API (`code`, `class`, `message`, `requestId`, `fields` for invalid fields);
  `requestId` is the request identifier of the handshake of the connection, which is also in the log.
- Binary frames from the client are refused with `api.ws_binary_not_supported`. A channel of binary frames answers
  `subscribed` with `binaryId`, the number its frames carry on this connection ([Spectrum frames](#spectrum-frames)).
- Samples: `tests/data/api/ws-*.json`, verified by the backend and read by the frontend tests.

### Channels

Names: `<area>.<subject>[.<more>]`, two to five segments of lowercase letters, digits, `-` and `_`
(at most 32 characters per segment, 64 in all). A subscription to a name the server does not offer is
refused (`api.ws_unknown_channel`). Channel names are a stable contract.

| Channel | Data | Rate | Drop policy |
|---|---|---|---|
| `monitor.snapshot` | The monitoring snapshot ([Monitoring](#monitoring)) | After each sample of the monitor, at most one per `interfaceUpdateIntervalMs` | `Latest`, snapshot on subscription |
| `pipelines.constellation` | `{"instance", "time", "locked", "merDb", "modulation", "count", "points"}`: the symbols of the running GOES HRIT (BPSK) or Meteor LRPT (QPSK, task 413) demodulator (task 228); `points` is Base64 of `count` interleaved `i`, `q` pairs as `i8`, normalized by the symbol amplitude `A` with `±127` for `±2A` (at most 1 024 points); `merDb` calculated, `null` while unlocked. With no pipeline, one message with `instance: null` and `count: 0` | Every 200 ms while at least one client is subscribed, and only when the frame changed; nothing is asked of the demodulator and nothing is sent without a subscriber | `Latest`, snapshot on subscription |
| `pipelines.chain` | The signal chain of every instance ([Signal chain](#signal-chain)) | At most once per second while at least one client is subscribed, and only when it changed; nothing is read without a subscriber | `Latest`, snapshot on subscription |
| `pipelines.state` | The pipeline instances ([Pipelines](#pipelines)) | After each change of an instance and each state transition, at most one per `interfaceUpdateIntervalMs` | `Latest`, snapshot on subscription |
| `sdr.devices` | `{"event": "devicesChanged", "detected", "removed", ...}` and the device list ([SDR devices](#sdr-devices)) | After each change of the list, of a device state or of the owning pipeline, at most one per `interfaceUpdateIntervalMs` | `Latest`, snapshot on subscription |
| `sdr.status` | `{"event": "statusChanged", "devices": [...]}`: the status of every owned device ([SDR device control](#sdr-device-control)) | After each snapshot of an owned device and each change of a device, at most one per `interfaceUpdateIntervalMs` | `Latest`, snapshot on subscription |
| `products.indexed` | `{"event": "indexed" \| "updated" \| "removed" \| "reindexed", "id": "<product id>" \| null}`: a notice that the index changed (task 088); the client reloads what it shows | One per change; a re-indexing sends one `reindexed` at its end | `DropOldest`, bounded per client, no snapshot |
| `animation.export` | The job body of the export resources above (task 222): `{"id", "state", "format", "framesDone", "framesTotal", "framesSkipped", "productId", "error", "queuedAt", "marked", "markedError"}` at every change of state and at every frame of a running job | One per change; one per frame while a job runs | `DropOldest`, bounded per client, no snapshot (the state of a job is always readable with `GET`) |
| `logs.entries` | `{"entries": [<entry>, ...], "skipped": <n>}`: the entries of one batch that the filter of **this client** selects, oldest first, each as in the history resource. `skipped` is how many entries were recorded since the last message but could not be carried (the subscription of the publisher overflowed, or the message was full): it is `0` when nothing was lost. Subscribe with `params` `{"categories": ["SDR", ...], "level": "warning", "text": "words"}`, all optional and validated like the query of the history (anything else is `api.ws_malformed_message` naming `params`); the `Security` category is left out unless the client holds `logs.security`. Needs `logs.view` | At most one per interface update interval (250 ms or more) per client, whatever the rate of the log; at most 256 entries and 192 KiB per message | `DropOldest`, bounded per client; the `dropped` count of the message says how many messages the client lost. No snapshot: what was written before the subscription is in the history. One subscription per connection |
| `alerts.events` | `{"event": "raised" \| "repeated" \| "resolved" \| "withdrawn", "alert": {"id", "rule", "source", "severity", "subjects": [...], "subjectCount", "value", "occurrences", "raised", "ended"}}`: one notice for each record the evaluation makes (task 315); `ended` is `null` until the alert resolves or is withdrawn. The notice has no acknowledgment: read it from the history. Needs `alerts.view` | One per record; the evaluation bounds the rate (grouping, repeat interval, quiet periods) | `DropOldest`, bounded per client (256 notices wait for the publisher); the `dropped` count of the message says how many a client lost. No snapshot: the history is the record of truth. Alerts rank with "update of operational information" in the degradation order |
| `receptions.history` | `{"event": "opened" \| "checkpointed" \| "closed", "id": "<reception id>"}`: a notice that a reception of the history opened, had its statistics written (every checkpoint interval, not for each block or packet) or ended (task 170); the client reloads what it shows | One per change | `DropOldest`, bounded per client, no snapshot |
| `spectrum.frames` | Binary spectrum frames of one device, at the width and rate the client asked for ([Spectrum](#spectrum)) | At most the rate of the device's spectrum (`fftMaxFramesPerSecond` or less), lowered by `maxFps` and by degradation | `Latest` (latest frame wins), no snapshot, binary |
| `system.status` | `{"state": {"state", "reason", "since"}, "uptimeSeconds"}`: the standard state of the system (the same object as `state` of `GET /api/v1/system/info`) and the uptime, from the same source | On every change of the state (at most one per `interfaceUpdateIntervalMs` of the profile, 250 ms or more, so at most 4 per second) and every 5 s otherwise (`status_interval`) | `Latest`, snapshot on subscription |

Measured values only: no demonstration or random data.

### Delivery and drop policy

The event stream of the external API has its own policy, a shared ring of events and a number for each client, in [Event stream](#event-stream-task-365).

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

Defined in one place, `WsLimits` inside `ApiLimits` (`src/limits.rs`), with the values below. The
three connection limits are configurable in the `security` section (`ApiLimits::with_security`,
task 120).

| Limit | Value | Effect when exceeded |
|---|---|---|
| Incoming message and frame | 16 KiB | Close with 1009 (the transport refuses it before reading the payload) |
| Simultaneous connections | 16; 8 on the Raspberry Pi 3 profile (`ApiLimits::for_profile`); `security.wsMaxConnections` | Handshake refused with 503 `api.ws_connection_limit` |
| Connections per user / per client address | 8 / 8; `security.wsMaxConnectionsPerUser`, `security.wsMaxConnectionsPerAddress` | Handshake refused with 503 `api.ws_connection_limit` |
| Incoming message rate | 10 per second, bursts of 20 | `error` `api.ws_rate_limited`, counted as a violation |
| Expiry check of the sessions of open connections | 60 s (`session_check_interval`) | An expired session ends and its connections close with 4401 |
| Subscriptions per client | 32 | `error` `api.ws_subscription_limit`; the connection stays |
| Outgoing queue per client | Profile `wsClientQueueCapacity` (64; 32 on the Raspberry Pi 3), set by `ApiLimits::for_profile` | Drop per the policy of the channel |
| Queue between bus and hub | 256 events | Oldest events dropped and counted |
| Invalid messages | 5 within 60 s | `error` `api.ws_too_many_violations`, then close with 1008 |
| Ping interval / silence timeout | 20 s / 60 s | Connection dropped when no frame of any kind arrives for 60 s |
| Write of one frame | 30 s | Connection dropped (the client does not read) |
| Wait for the client's close frame | 2 s | The connection is dropped. When the read fails after our close frame (input refused unread, as for a message over the limit), the socket is still held until this timeout: dropping it with unread input resets the connection, and on Windows the reset discards the close frame before the client reads it (task 201) |
| Wait for the clients at shutdown | 5 s | The connections are dropped; a warning is logged |
| Period of `system.status` | 5 s | — |
| `pipelines.chain` | one message per second, the chain of every instance (about 4 KiB for one) | The message is sent only when it changed |
| `pipelines.constellation` | one message per 200 ms, 1 024 points, under 3 KiB a message | Points beyond 1 024 are not sent; coordinates beyond `±2A` are clipped |

An *invalid message* is a message that is not a valid request: not JSON or not an object, a missing,
unknown or bad field, an unknown `type`, an unknown or malformed channel, a binary frame, or a message
over the rate. A valid request that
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
(gauge), `connections_accepted`, `connections_refused` (of them `refused_user_limit` and
`refused_address_limit`), `messages_sent`, `invalid_messages`, `rate_limited_messages`, the closes by
reason (`closed_session_ended`, `closed_policy_violation`, `closed_message_too_big`,
`closed_keep_alive`, `closed_write_timeout`; task 120) and the updates dropped per reason:
`dropped_queue_full`, `dropped_replaced`, `dropped_bus_overflow`.

The request rate limiter (task 121) has its own counters, registered in Monitoring by the composition
root from `ApiContext::rate_limit_source()`: `api.rate_limited.{static,read,write,heavy,auth,websocket}`,
`api.sign_in_throttled` and `api.rate_limit_evictions` ([rate-limiting.md](../security/rate-limiting.md#observability)).

### Log

Category `Network`: refusals while the application stops (`information`), the opening and closing of
a connection with the reason and duration (`debug`). Category `Security` (`warning`, at most 20 per
60 s, the rest counted): handshakes refused by a connection limit, connections closed for repeated
invalid or excessive messages, connections closed because their session ended (task 120). Messages,
tokens and session identifiers are never logged.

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
| `api.device_owned_by_pipeline` | `conflict` | 409 | A command on an SDR device that a running pipeline instance reads (the message names the pipeline) |
| `api.field_required` | `invalid_input` | 400 | A request without a field the operation needs (`fields` names them) |
| `api.rate_limited` | `resource_limit_exceeded` | 429 | The client address or the user sent more requests of the route's class than its rate allows (`Retry-After`; task 121) |
| `api.sign_in_throttled` | `resource_limit_exceeded` | 429 | Too many failed sign-in or password-change attempts of the address or the user name (`Retry-After`; task 121) |
| `api.accounts_unavailable` | `temporarily_unavailable` | 503 | The accounts could not be read at the start: every request except the system information, the certificate and the public gallery ([authentication.md](../security/authentication.md#accounts-that-cannot-be-read); task 451). Logged as information; the cause is one error at the start |
| `image.*` | various | various | The product resources: [swr-image.md](swr-image.md#errors) |
| `logs.invalid_request` | `invalid_input` | 400 | A log query or an interface report that is not valid (`fields` names the parameter or member; the codes of the fields are `logs.invalid_value`, `logs.unknown_parameter`, `logs.repeated_parameter`, `logs.malformed_query` and `logs.too_many_parameters`) |
| `logs.report_rate_limited` | `resource_limit_exceeded` | 429 | More than 20 reports of the interface in a minute |
| `api.internal_error` | `internal` | 500 | Unexpected failure while serving a request |
| `api.ws_handshake_invalid` | `invalid_input` | 400 | The request to `/api/v1/ws` is not a valid WebSocket upgrade |
| `api.ws_connection_limit` | `temporarily_unavailable` | 503 | Connection limit reached, or the application is stopping |
| `api.stream_limit` | `temporarily_unavailable` | 503 | The event stream of the external API: the token has its 2 streams open, or the station its 8 (4 on the Raspberry Pi 3); task 365 |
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
| `dsp.fft_size_not_allowed`, `dsp.fft_rate_not_allowed`, `dsp.spectrum_limit`, `dsp.spectrum_unavailable` | `resource_limit_exceeded` (the first three), `temporarily_unavailable` | 429, 503 | Codes of the spectrum resources and channel, owned by `swr-dsp`; the first two also answer a subscription with `maxFps` above the profile |
| `satellite.unknown_profile`, `satellite.invalid_identifier` | `not_found`, `invalid_input` | 404, 400 | Codes of the satellite resources, owned by `swr-satellite` |
| `plugin.unknown_plugin`, `plugin.invalid_identifier` | `not_found`, `invalid_input` | 404, 400 | Codes of the plugin resources, owned by `swr-plugin` |
| `device.*` and the `sdr.*` codes of the drivers | the class of each | 404, 409, 422, 400, 503 by class | Codes of the SDR resources and commands, owned by `swr-device` and `swr-sdr-hal` (`device.not_listed`, `device.limit_reached`, `device.not_responding`, `device.not_connected`, `device.already_connected`, `device.reconnecting`, `sdr.unsupported`, `sdr.out_of_range`, `sdr.invalid_state`, ...) |

Codes without a status are sent in `error` messages of the WebSocket, not in HTTP responses.

## Tests

`cargo test -p swr-api`:

- **Logs** (`tests/logs.rs`, with the real logging system and its files): the history filters and pages what the
  writer wrote (category, level, words in a field, order, `more`), bad parameters, the export in both formats with its
  headers, the interface's reports (written to `Frontend`, no secret or query reaches the log, bad bodies, the
  rate limit), the bundle (the four files, no secret, no station location), the `Security` category for the
  operator and the administrator on every resource, `logs.view` for the viewer, and the live stream: filters
  per client, refused parameters, a burst reported as `skipped`, the operator and the administrator on the
  channel.
- **External API** (`tests/external_api.rs`, task 364; deprecation in `src/token_tests.rs`): every route with its scope present, missing and held by a session instead of a token
  (and the documented table equal to the router), the paging to the end, filters, invalid queries and identifiers of each resource, the images and the file (`ETag`, `304`, a list of tags, ranges, `416`, the
  scope of the download), nothing private in any answer (source device, serial number, subjects, who acknowledged, paths), hostile query strings on every route never reaching a
  `500`, and the contract samples with a test that the comparison fails when a field is removed, renamed, added or retyped.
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
  socket on a free port; graceful stop with a request in flight; busy port; the configured address is
  always used.
- **Authentication** (`tests/auth.rs`, task 116): the cookie and its attributes; identical status, code
  and message for an unknown user, a wrong password and a disabled user; empty and over-long fields
  refused by validation and unknown body fields refused; sign-out ends the session on the server (the
  old cookie no longer passes) and clears the cookie; the password change needs the current password
  and the old one stops working; the session check only while authentication is active, with the
  public list; no default credential; `Origin` required. `tests/auth_log.rs`: the real log writer
  records sign-in success and failure, password change and sign-out in the `Security` category, with no
  password, token or hash and without the name of an unknown user.
- **Rate limiting** (`src/rate_limit/`, `tests/rate_limit.rs`, task 121, injected clock): burst, steady
  rate, refill and retry interval; keys and classes independent, an IPv6 `/64` as one key; profile and
  configuration limits; a disabled limiter; 200 000 distinct addresses keeping the tables at their
  bound, an evicted key regaining at most one burst; one log entry per key and minute and the global
  budget; the Monitoring counters. Through the router: `429`, `Retry-After` and the safe body; every
  class with its own limit and an undeclared API path counted as a change; the heavy and
  authentication routes declared as such; a user limited across addresses; sign-in slowed per name
  alike for known and unknown names and per address, the right password refused while the wait lasts
  (no hashing). The other route suites run with the limiter off (`RateLimits::disabled()`).
- **WebSocket security** (`tests/websocket_security.rs`, task 120): the handshake with and without authentication (no, unknown and expired session, foreign and missing origin); sign-out, user disabled, role change, own password change (4402) and idle expiry closing the connection within 2 s; authentication becoming active closing the connections without a session; an unknown field refused without echo; a flood rate-limited then closed with 1008 while another client keeps its rate; the per-user and per-address limits refusing without disturbing the others; 2 050 connections through every close path leaving the counters at zero.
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
  a slow client the newest value; the messages match the shared samples; `pipelines.constellation`
  (task 228) asks nothing of its source without a subscriber, sends one message per 200 ms at most,
  each under 3 KiB with 1 024 points, says once that no pipeline runs and stops asking after the
  unsubscription; units encode Base64 per RFC 4648, quantize to `±2A` and keep a full frame under the
  limit.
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
- **SDR device control** (`tests/sdr_control.rs`, simulated driver, no hardware): `501` without the services; the detail and status of a free device (everything not known is `null`) and of a configured device that is not detected; `404` for an unknown or malformed identifier on every resource; connect and disconnect through the states (`device.already_connected`, disconnect of a free device), the refusals of connect (`sdr.device_busy`, `device.limit_reached`) and a connect that does not finish in time (`503 device.not_responding` well before the open ends, the device connected when it does); a change of a device that is not connected; the first configuration of a device never configured (`api.field_required`, then applied and read back) and refused whole; a partial change keeping the other settings; refusals with what the device accepts (out of range, each unsupported feature with its own field) and a change with several refusals applying nothing; malformed bodies; every setting of the `Full` profile commanded and read back (bandwidth and the driver's choice, the three forms of the gain, AGC, Bias-T with its provenance and stored choice, several settings at once); while streaming (the retune counted, the sample rate refused with `sdr.invalid_state`, the temperature, the counters and the sample loss of the driver in the status); a unit without a sensor; every command refused on a device a running pipeline reads, naming it, and accepted again after it stops; the `sdr.status` channel over a real WebSocket (snapshot, the device joining and leaving, the counters, the rate bounded by the interface update interval). Units in `src/sdr/control.rs` (the request parser, the refusal texts). `tests/spectrum.rs` also connects, tunes, retunes and disconnects a device through these resources while a client watches its spectrum.
- **Signal quality** (task 055, `tests/spectrum.rs` and `src/ws/spectrum/tests.rs`): the resource read with no band (`provenance` `calculated`, the thresholds), the band selected, kept when the FFT is changed, refused when not valid (`dsp.invalid_parameter`, `api.malformed_body` for a missing or unknown field), cleared (twice without error), `404` for an unknown device and `501` without the service; a real client subscribed to the simulated tone receiving frames of version 3 whose quality block reads a good indicator, an SNR over 15 dB and the band cut to bins, the resource showing the same reading with its time, and the frames carrying nothing after the band is cleared; the quality block round trip (with and without an occupied bandwidth and without a band) and a version 2 frame still read.
- **Spectrum** (`tests/spectrum.rs`, simulated driver with a tone, real WebSocket; `src/ws/spectrum/tests.rs`, frames injected into the service): `501` without the service; the configuration read, changed partially and refused outside the profile (size, rate, window, types, unknown fields) with nothing kept, per device, `404` for an unknown device; the averaging fields read, changed one by one, kept across modes and refused outside their limits; a client receiving frames of the connected simulated device (version 2, with a finite noise floor far under the tone) at the configured 20 per second for two seconds, reduced to its 256 bins, with the tone at its bin 40 dB over the floor, header fields and consecutive `seq`; a second client with another width and `maxFps` served from the same tap; the FFT changed over REST reaching the running tap with a flagged frame; unsubscribing and closing releasing the tap; a client that does not read leaving the acquisition at full rate with no sample lost and the reading client at its rate; `device.not_connected`, the parameter refusals and a second subscription refused with the connection kept. Units: parameters (defaults, bounds, every field named); a version 1 frame still read without a noise floor, and a version 2 header cut to the old length refused; the frame format round trip, damaged and truncated messages, the sequence wrapping and the loss saturating; peaks kept at every width; one payload shared per width and device filtering; the per-client rate gate, the stride of each treatment (80, 40, 20 of 80) and the forwarder following a controller from `normal` to `elevated` to `high`; a stalled client holding one frame with the newest winning and the loss reported; a break carried to the next frame sent; the subscription rules and the release of the tap on unsubscribe and on drop.
- **Parser fuzzing** (`tests/parser_fuzz.rs`): 60 000 random and mutated inputs and hostile structures
  from a fixed seed in the normal test run, plus the libFuzzer target
  `fuzz/fuzz_targets/ws_client_message.rs` ([testing.md](../development/testing.md#rust-test-conventions)).
- Process level (`crates/app/tests/process.rs`): the binary serves the API on the configured port and
  releases it on stop, refuses a non-loopback address (exit 3), fails on a busy port (exit 4) and starts
  in `Warning` with the opt-in.

No test needs hardware. The hardware model on a Raspberry Pi is verified manually when one is
available; until then: **Requires real hardware**.

Task 095 (`crates/swr-api/tests/products.rs`, real store, database and index; `src/export.rs` for the range parser): the original is byte-identical to the
stored file with its checksum, headers, name, `ETag` and `304`, one range, a suffix, an open range, a range beyond the end (`416` with the standard error),
several ranges ignored and `HEAD`; no parameter, a path-like identifier or an unknown product is refused; the list of the exports matches the references
(display rendition once it exists, stored derived files with their dimensions and checksum), a version of another product, an unknown one and a malformed
identifier are refused; a missing file is the safe error with no path and is not recreated; each download adds an `exported` history entry with its version
and a `HEAD` does not; downloads above the bound are `429` and a finished one frees its place (responses that are not read hold their place, so a slow
client holds one chunk and one permit, never the file). Not measured: throughput of a large product on a Raspberry Pi; not run on Linux.

Task 243 (`crates/swr-api/tests/products.rs`, real store, database and index, **synthetic** stand-in products): a product stored by the `goes-19` reception whose
record says `image.satellite=GOES-18` is listed by `satellite=goes-18` with `relayedVia` `goes-19` (also in the detail of the product), is not listed by
`satellite=goes-19`, whose own image has no `relayedVia`, and the satellite facet offers both.
- **Reception quality history** (task 226, `tests/quality.rs` and the unit tests of `src/quality.rs`): the stored names with the unit and provenance of the monitor and
  `current: false` for a name it no longer publishes; a series with its points, `null` for a minute without a value and an empty series for an unknown name; a 30-day range
  downsampled to at most 10, 100, 720 and 2000 points with every sample accounted for and `bucketMinutes` equal to `ceil(minutes / maxPoints)`; every limit of the query (names 1 to 12,
  well-formed and distinct, `maxPoints` 10 to 2000, RFC 3339 times, the range not longer than `keepDays`, no unknown or repeated parameter) refused in the standard error format
  with its field and accepted at its edge; `501` without the history. Not run: a browser, and a server database.

- **Physical values** (task 244, `tests/products.rs`): the metadata carries the calibration of an image (quantity, name, unit, bits, direction, ends, fill count, and the 256 values with count 255 = 89.62 and count 0 = 340.3495 for a real channel 13 function) and `null` for an image without a function, with a refused one (values that go up and down) and for a text product; the pixel resource gives the transmitted count at the corners and inside of a real 8-bit PNG, says which lines were not received, accepts the parameters in either order, answers a grayscale product with exactly the members `count`, `id`, `received`, `x` and `y`, refuses every malformed, missing, repeated, unknown and over-long parameter in the standard error format, a pixel outside the image with its size, an unknown product, a malformed identifier, a 16-bit image (`422`) and a text product (`404`). Not run: a browser against the real binary on a live reception.
- **Native navigation** (task 245, `tests/products.rs`): the metadata carries the navigation of an image with a navigation record (projection, sub-satellite longitude, sweep axis, source, the scan angles of 5.6e-5 rad per pixel, the ellipsoid and the height) and `null` for an image without one and for a text product; the pixel of the sub-satellite point is 0°, 75° W with a sun elevation, one column east is 0.0185° of longitude further east, a line further down is further south, the count is unchanged; a pixel off the disk answers `location` with `onDisk: false` and nothing else.
- **Enhancement** (task 096, `tests/enhance.rs`, a real store, database, index and worker): without the index the resources are `501`; the list of operations with the descriptors of every parameter (the scale and unit of `levels`, the options of `rotate`, the limits) and `400` for a parameter; a preview is a PNG whose pixels are the chain applied, with the headers of its size, the bit depth and the reduction, no-store, and stores nothing; each way a chain can be wrong (not an array, an unknown operation, an unknown version, a value out of range, an unknown parameter, a choice that is not offered, a black point above the white point, margins that leave nothing, an extra member, more than 16 steps, an empty chain to store, a step that leaves no image) is `400 image.invalid_chain` with the field of the step and parameter, for the preview and for the store alike, and a size out of range is `image.invalid_size`; a stored version answers `201` with its chain and kind, `200` and the same identifier the second time, is listed with its chain, is in the export list and downloads as a PNG whose SHA-256 is the one announced, has a picture at full size and reduced, and **the original downloads as the same bytes with the same checksum and the products area has no new file**; a text product is `404 image.not_an_image`, an unknown product, a malformed identifier, an unknown version, the display rendition's identifier and a bad `maxSide` are refused. Not run: a browser against the real binary on a live reception, a 10-bit original through the API (the Image Manager tests it).
- **RGB composition** (task 104, `tests/compose.rs`, 9 tests over a real store, database, image index and worker, and 2 unit tests of the failure mapping in `src/compose.rs`): without the index every resource is `501`; the catalog (roles, tolerance, the
  three examples labelled as examples, the limits, `400` for a parameter); the library (create `201`, canonical form on disk under `image-recipes/`, list, read, a built-in example by identifier, `409 image.recipe_exists` for a taken
  identifier and for an example's, replace `200` with the creation time kept, `400 image.invalid_recipe` naming `roles.green.channel` and `id`, an unknown member, removal `204` and `404 image.recipe_not_found` for a built-in example, an unknown and a
  malformed identifier, 64 recipes and the 65th `429 image.recipe_library_full`); the siblings of a scan (one per channel in order, the anchor, signed offsets, an incomplete original with `source_incomplete`, another region and the next scan left out, `404`, `400`);
  the resolution (found, `missing`, `refused`, by recipe, by the identifier of an example and of a saved recipe, neither or both refused, an unknown or malformed identifier `404`, an invalid recipe, an unknown anchor with the field `anchor`); the preview (an RGB PNG
  with every header, 100 x 75 for a 400 x 300 version with a half-size source, whole size not reduced, nothing stored, `maxSide` out of range, a missing or unknown source named by its role, no unknown member); eight invalid recipes refused with the field and the code by the preview,
  the save and the resolution, and a step that cannot be applied named by its place; the mismatches (time, region, incomplete, derived, wrong channel) refused by the preview and the save with `409`, `sources.<role>` and the reason, nothing stored; a composition stored with all its
  parents (`201`, `kind`, `created`, the grid, `derivation`, `channels` 3, `bitDepth` 8, `chain: null`, `parents` with role, id, channel, checksum and `available`, the recipe and the digests; the same request `200` and a renamed recipe the same version),
  listed with its parents and recipe under **each** of the three sources and its picture served under each (the pixels equal to the formula), `derivedFrom` the red source and `derivedFromAll` in its detail, absent from an original, in the gallery as `enhanced` with no channel, its
  metadata and the history of every parent and of the version, the originals byte for byte, and a chain version beside it with `derivation: "chain"` and no `parents`; a file changed on disk refused with `source_changed` and nothing stored; a parent removed from the index reported with
  `available: false` while the version and its picture stay. Not run: a browser, Linux, a Raspberry Pi; the `429 image.enhancement_busy` of a composition is covered by the Image Manager test of the queue and the mapping unit test.
- **Image tables and colour operations** (task 103, `tests/image_tables.rs`, 8 tests over a real store, database and image index): the 9 operations with their text parameters and `grayToColor`; the catalog of 28 tables with the credit of every entry; import, listing, duplicate refusal (`409`) and removal of a table, nothing else written and a built-in table not removable; a Goestools file giving one table per block and a base64 PNG strip read as a colour map; every refusal (unreadable text, unknown kind or format, a name that tries a path, missing or doubled data, bad base64 or PNG, over the limits, unknown member) leaving no file behind; a gradient preview of a product with a real image data function (an RGB PNG, `X-Image-Channels: 3`), a colour map, a lookup table that stays grayscale, the refusal after a step that changes the counts (`chain[1]`), a colour chain saved (task 251: `201`, `channels` 3, listed, its picture an RGB PNG with `X-Image-Channels: 3`, the same chain again `200`, a grayscale chain with `channels` 1, the pixel readout of the version with `channels` and `color` and no `count`, `calibration` null), an unreadable table and a step after a colour step; and a gradient on an image with no data function saying it has no physical value.
- **Derived versions in the gallery** (task 096, `tests/enhance.rs`): a stored version is in the list (2 products), is the only result of `type=enhanced`, carries `derivedFrom`, the channel, satellite and size of its result, while the original has no `derivedFrom`; its image and its download are served, the download named `derived-enhanced` and never `original` (also in the export list), and its enhancement metadata are its source headers.
