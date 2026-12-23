# ADR-041 — Public API: namespace, tokens, scopes, events and stability policy

- **Status:** Accepted within task 360. The points under [For the owner's review](#for-the-owners-review) were decided
  on the safe side and have **not** been confirmed by the owner. Nothing is published before task 367, so until then a different answer
  costs no compatibility.
- **Date:** 2026-12-23
- **Related:** epic 193 and tasks 360–367, [ADR-015](ADR-015-credential-storage.md),
  [ADR-031](ADR-031-open-network-access-by-default.md), [ADR-036](ADR-036-public-gallery-anonymous-access.md),
  [ADR-039](ADR-039-alert-subsystem.md), [ADR-040](ADR-040-export-and-integration-hooks.md),
  [baseline.md](../../security/baseline.md), [threat-model.md](../../security/threat-model.md).

## Context

Programs of third parties should read what the station receives without a person signing in. The internal `/api/v1` is made for the
interface: it changes with it, it controls the station, and its answers carry serial numbers, client addresses and pass times. A public
contract cannot be taken back, and a long-lived credential that travels in programs is easier to steal than a session cookie.

## Decision

### 1. Namespace

- Prefix **`/api/external/v1`**, called the *external API* in the code and the documentation. It has its own major version, independent of
  `/api/v1` and of the version of the software.
- **Not a marked subset of `/api/v1`:** a separate prefix lets a reverse proxy publish only these routes, lets a test refuse any internal type
  in them, and lets each side change its version alone. **Not `/api/v1/public/`:** that is the anonymous gallery of ADR-036, which stays as it
  is. "Public" there means *without an account*; the external API always needs a token.
- Answers have types of their own, built from an allow-list of fields (as in ADR-036), and use the queries of the internal handlers.
  The conventions of [api-conventions.md](../api-conventions.md) (names, units, times, `null`, errors, status codes) apply.
- Every route is `GET`. A test refuses any other method under the prefix.

### 2. Resources of the first version

Paths are relative to `/api/external/v1`. A time is UTC; an unknown value is `null`.

| Path | Scope | Answer |
|---|---|---|
| `/token` | any valid token | `name, scopes, expiresAt` of the token used |
| `/openapi.json` | any valid token | The description (decision 9) |
| `/status` | `status:read` | `state {state, reason {code, message}, since}, version, startedAt, uptimeSeconds, now` |
| `/satellites`, `/satellites/{id}` | `satellites:read` | `id, name, operator, orbitType, longitudeDeg, status, selected, transmissions [{id, frequencyHz, polarization}]` (the frequency in effect) |
| `/receptions`, `/receptions/{id}` | `receptions:read` | `id, satellite, startedAt, endedAt, endedAtIsCheckpoint, inProgress, endReason, playback, frequencyHz, packetsReceived, packetsLost, decodingErrors, filesReconstructed, imagesReceived, quality {indicator, samples, min, avg, max}, productCount` |
| `/products`, `/products/{id}` | `products:read` | `id, satellite, channel, region, type, title, format, media, status, time, timeFromReception, indexedAt, receptionId, relayedVia, derivedFrom, rule, widthPx, heightPx, sizeBytes, sha256` |
| `/products/latest` | `products:read` | `items`: the newest product of each satellite, channel and region, by the rule of the internal resource |
| `/products/{id}/thumbnail`, `/products/{id}/preview` | `products:read` | The image, with `ETag` |
| `/products/{id}/download` | `products:download` | The stored file, with `ETag` and ranges |
| `/quality/measurements` | `quality:read` | `items [{name, unit, provenance, current, lastStoredAt}], keepDays` |
| `/quality/series` | `quality:read` | `bucketMinutes, series [{name, unit, points [{time, min, mean, max, last, samples, unavailable}]}]` |
| `/alerts` | `alerts:read` | Active alerts: `id, rule, source, condition, threshold, severity, value, subjectCount, state, since, raisedAt, endedAt, acknowledged` (yes or no) |
| `/alerts/{id}` | `alerts:read` | One alert, ended ones included: an event names it |
| `/events` | the scope of each event | Decision 6 |

- **Collections:** `{items, nextCursor}`, newest first, `limit` 1 to 200 (default 50). The cursor is opaque. Filters: receptions `satellite, from, to`;
  products `satellite, channel, region, type, status, media, receptionId, from, to`. An unknown parameter is refused. The first version gives no total.
- **Left out on purpose:** the station name and location, antenna, passes, orbital data and the predicted pass of a reception (OPS-7); devices, serial
  numbers and the source of a reception (HW-2); the subjects of an alert, which can be a device identifier with its serial or a client address, who
  acknowledged it, and every alert of a `security.*` source; hardware, operating system, volumes, configuration, logs, users, sessions, backups, retention,
  pipelines, plugins and recordings; spectrum and constellation; processing, map layers, pixel values, tiles and exports. Each can be added later;
  none could be withdrawn. Tables and NetCDF of ADR-040, if added, take `receptions:read`, `products:read` and `products:download`.
- **No control.** No route changes the station, its configuration or an alert, and no scope exists for it. Control by token needs another ADR.
- **What remains:** the start and end of receptions of a polar satellite, with public orbital elements, let a reader estimate roughly where the
  station is, even without the pass data. The description of `receptions:read`, `products:read` and the events says so.

### 3. Tokens

- **Form:** `swrt_` and 64 lowercase hexadecimal digits: 256 bits of the operating system generator. The prefix lets a secret scanner and the log
  redaction find it, and differs from the session cookie `swr_session`. Only the SHA-256 of the whole text is stored; the first 8 digits
  are kept to recognize it in a list. It is shown once, in the answer of its creation (`Cache-Control: no-store`).
- **Sent** only as `Authorization: Bearer`. Never in an address, a cookie or a body.
- **Who:** only an administrator creates, lists and revokes tokens, by session. The creator is the **owner**; nobody creates a token for someone else.
  Creation asks for the **current password** again, under the sign-in throttling, so that a stolen session cannot be turned into a credential that outlives it.
- **Fields:** name (1 to 64 characters, no control character), scopes (at least one, none preselected), expiry. Scopes and expiry cannot be edited: revoke and create.
- **Expiry is optional (amended 2026-12-23, see the owner review):** 1 to 365 days, default 90; an administrator may also create a token without expiry. The interface warns 14 days before.
- **Limits:** 10 live tokens for each user and 50 in all.
- **Life of the owner.** Permissions are read at each request, so a demoted owner's token loses at once what the new role lacks. Disabling or removing
  the owner, and a password reset by an administrator, **revoke** the tokens for good: enabling the user again does not bring them back. A change of
  the own password keeps them, and the interface offers to revoke them.
- **Time.** As the sessions: monotonic within a run, stored times after a restart, a creation time more than 5 minutes ahead is refused. Unlike a session, a refusal
  because of time writes nothing: a station that starts with a wrong clock refuses its tokens until the clock is right, and does not lose them.
  Revoked and expired rows are removed after 30 days.
- **Verification in memory.** The live tokens, 50 at most, are kept in memory by hash. An unknown token is refused without reading the store.
- **Authentication not active:** the external API answers `401`. The rule that opens the station before the first administrator (ADR-031) does not apply to it, and
  no token can exist yet.
- Tokens are not part of a backup, as the rest of the credential store.

### 4. Scopes, and the permission set

Scopes are a **catalog of their own** in `swr-auth` (`Scope`, `ScopeSet`), outside `PermissionSet`. Each maps to one existing permission.

| Scope | Permission the owner must have | Opens |
|---|---|---|
| `status:read` | `dashboard.view` | Status |
| `satellites:read` | `satellites.view` | Satellites |
| `receptions:read` | `receptions.view` | Receptions and their events |
| `products:read` | `images.view` | Products, thumbnails, previews and their events |
| `products:download` | `images.export` | The stored file |
| `quality:read` | `receptions.view` | Quality history |
| `alerts:read` | `alerts.view` | Alerts and their events |

- A request is allowed when the token has the scope **and** the present role of the owner has its permission. No scope includes another,
  there is no "all", and a scope added later is never given to an existing token.
- **No new permission.** The set stays at **30 of 32 bits**. Creating and revoking tokens takes `users.manage`, listing them `administration.view`: both are the
  administrator's, and a token is a credential like the ones they already cover. Both free bits stay free. If more than two are ever needed, the private mask
  becomes `u64`, which changes no contract; no task of this epic needs it.
- **A token is not a user.** `Subject` gets a variant for it that holds **no** permission, so `authorize` refuses it everywhere. Only the check of a scope
  accepts it, and only routes under `/api/external/` can declare a scope.

### 5. Checks of a request

- **External routes** take only a token. A session cookie is ignored: it neither opens a route, nor adds to a token, nor is cleared.
- **Every other path under `/api/`** refuses a Bearer value that starts with `swrt_` with `403 auth.token_not_accepted`, a session beside it included, without saying whether the token is
  valid. The WebSocket is one of them. Any other `Authorization` value is ignored as today, because a reverse proxy may use the header for itself.
- **`Host`** is checked as always. **`Origin`** is not required, since every route is a `GET`; the rule for changes and for the WebSocket is untouched.
- **No CORS**, not even a list (NET-4). A page of another site calls the API from its own server, where the token is not visible to visitors.
- **Plain HTTP** is accepted, as in the rest of the station (ADR-031). The creation screen and the guide say that the token then travels in clear and that
  access from outside needs HTTPS.
- **Answers:** no token `401 auth.not_authenticated`; malformed, repeated, unknown, expired or revoked `401 auth.token_invalid`, the same for all; both with
  `WWW-Authenticate: Bearer`. A missing scope, or a permission the owner lost, is `403 auth.scope_missing` and names the scope of the route. An unknown path answers `404` only to a valid token.

### 6. Events

- **Transport:** server-sent events, `GET /events`, `text/event-stream`. Any HTTP client reads it, with the same token and checks as the other routes.
  The internal WebSocket stays internal.
- **Types:** `product.stored` (the product entered the index), `product.completed` (one that was still being received got its final status), `reception.started`,
  `reception.ended`, `alert.raised`, `alert.ended` (resolved or withdrawn; the resource says which). The first two have the names of ADR-040.
- **Shape:** the lines `id`, `event` and `data`, with `data` as `{"type", "time", "id", "resource"}`: the identifier of the object and its address. The client reads the
  resource. The state is there, so a lost or repeated event does no harm.
- **Filter:** `types=`, separated by commas. A type without its scope is refused; without the parameter the client gets every type its scopes allow, and `403` when there is none.
- **Resumption:** the server keeps the last 1 024 events in memory (256 on the Raspberry Pi 3). `Last-Event-ID` continues from there. After a restart, beyond the memory, or for a client too slow,
  the stream sends `stream.gap` and goes on: the client reads the lists again. There is no guarantee of delivery.
- **Limits:** 2 streams for each token and 8 in all (4 on the Raspberry Pi 3), else `503 api.stream_limit`; a comment every 20 s; a client that cannot be written to for 30 s is dropped.
  The 30 s limit of a request does not apply to this route only. `X-Accel-Buffering: no` asks the proxy not to buffer.
- **End:** at once when the token is revoked, the owner loses the permission or the station stops; at most 60 s after the expiry.

### 7. Limits of rate and audit

- The limit by client address applies first and is unchanged. Then each token has its own allowance, instead of the one of its owner: **600** reads a minute (300 on the
  Raspberry Pi 3) and **15** heavy requests, the downloads (6), with the usual burst. That is a third or less of the reads, and half of the heavy ones, that an address may do, so
  one program does not use up the allowance of a shared address. The values are constants; task 367 measures them under load.
- **Refused tokens** are counted by address: over 30 a minute the answer is `429`. A valid token of the same address is not affected, because behind a proxy many clients share one.
- **`Security` log**, with the identifier and name of the token: creation (owner, scopes, expiry), revocation and its cause, expiry, first use, use from another address
  than the last one (at most once an hour for each token), and refusals, summarized as today. Never the token, its hash or its first digits.
- The list for administrators shows the last use, its time and address, written at most once a minute.

### 8. Stability and deprecation

- The guarantee starts with **the first release that contains task 367**. Until then the namespace is a draft.
- **Stable within `v1`:** paths, parameters, names, types, units and meaning of the fields, error codes and their status, scopes and what they open, event types and their shape.
- **May be added at any time:** routes, optional parameters, fields, error codes, scopes, event types and values of an enumeration. A client ignores what it does not know.
- **Not part of the contract:** message texts, the order of fields, the form of a cursor and of an event identifier, limits (read `Retry-After`), and which measurements,
  channels, satellites and rules exist.
- **Deprecation:** marked in the description and in the release notes, with the header `Deprecation` (RFC 9745) on each answer, `Sunset` (RFC 8594) once the date is known, and a `Link` with
  `rel="deprecation"`.
- **Removal** only in a new major version. The old one is served for at least **12 months** after the release of the new one. The one exception is a security defect that
  cannot be closed otherwise: the release notes say what was withdrawn and why.

### 9. OpenAPI

- **OpenAPI 3.1**, written by hand as one JSON file, `docs/api/external-v1.json`, embedded in the program and served at `/openapi.json`. One copy, no generator and **no new dependency**
  ([evaluation](../../development/dependencies.md#openapi-task-360)). 3.2 describes event streams better, but fewer tools read it; the stream is described as text with a schema for each `data`.
- **It cannot drift:** tests compare its routes, methods and scopes with the route table in both directions, and check the real answers, errors included, against its schemas. The checker is test code
  for the few keywords the file uses, and fails on any other keyword. The last released file is kept beside the samples; a removed or changed item fails the test.
- `openapi-spec-validator` checks the validity of the document in development and CI; it is not part of the product.
- No interactive page: it would need scripts from outside or a large library.

### 10. Several stations (task 194)

Nothing here prevents a hub that reads stations by this API with one token for each. Identifiers are unique only within a station. Pairing and control between stations are decisions of 194.

## Owner review (2026-12-23)

1. **The list of resources** (decision 2): approved as written.
2. **Control by token:** approved. A token never controls the station in this version; control by token would need its own ADR.
3. **Who creates tokens:** approved. Administrators only.
4. **Expiry: changed.** The owner allows tokens without expiry. Expiry stays the default (90 days) and the longest chosen value is one year, but an administrator may create a token that never expires.
   Decision 3 (mandatory expiry) is amended by this answer; the code of tasks 361, 362 and 365 and task 363 still apply the old rule and are adjusted by a follow-up task.
   A token without expiry is shown as such in the interface, is listed with a warning, and revocation remains the only way to end it.
5. **The approximate position** that receptions of polar satellites reveal (decision 2): accepted and documented for the holder of a token.

## Threats

T35 to T41 of the [threat model](../../security/threat-model.md#threats-and-controls), answered by AUTH-7, AUTH-8, API-7 and API-8.

## Consequences

- The same data has two sets of types, internal and external. That is the price of a contract the interface cannot change by accident.
- A program in a browser page cannot use the API directly.
- A proxy that asks for a password through `Authorization` must leave `/api/external/` out, since the header can carry only one credential.

## Alternatives considered

- **Publishing part of `/api/v1`:** every change of the interface would be a change of the contract, and cookies and tokens would meet on the same routes.
- **Sessions on the external routes too:** a second way in to test, and a reason for CORS later.
- **Permissions as scopes, or a permission for each scope:** the names of the internal catalog would become public, control permissions would be one check box away, and seven bits do not fit.
- **A permission `apiTokens.manage`:** the same person as `users.manage` today; it can be added when operators get tokens.
- **Signed tokens (JWT):** cannot be revoked without a store, and add a key and a dependency.
- **The WebSocket with a token:** a second kind of client on the internal protocol, whose channels are not a public contract.
- **The whole object in the event:** saves a request, but fixes two shapes for each object. Fields can be added later.

## Sources

Read on 2026-12-23: [RFC 9745](https://www.rfc-editor.org/rfc/rfc9745.html) (section 2), the list of versions of the
[OpenAPI Specification](https://spec.openapis.org/oas/) and the crates.io and PyPI records of the evaluated libraries.
