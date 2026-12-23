# Architecture — API conventions

General format of the REST and WebSocket API served by `swr-api`. Every endpoint and channel
follows this document; endpoint and channel references live in `docs/modules/swr-api.md`. Security
controls: [../security/baseline.md](../security/baseline.md). The API is a stable contract
([modules.md](modules.md#stable-contracts)).

## REST

### Paths and versioning

- Prefix: `/api/v<major>`; the current version is `/api/v1`. Paths outside `/api/` belong to the
  frontend.
- Resources are lowercase, hyphen-separated nouns, plural for collections:
  `/api/v1/devices/{deviceId}`, `/api/v1/pipelines/{pipelineId}/stages`.
- Actions that are not a state replacement are `POST` to a verb sub-path:
  `POST /api/v1/devices/{deviceId}/start`.
- Within a major version, changes are additive only (new endpoints, new optional request fields,
  new response fields). Clients ignore unknown response fields. Removing or changing the meaning of
  a field, a code or an endpoint requires a new major version; the previous one stays served until
  the next minor release of the software and is marked deprecated in the endpoint reference.

### Methods and status codes

| Method | Use | Success |
|---|---|---|
| `GET` | Read; never changes state | 200 |
| `POST` | Create (returns the resource and `Location`) or action | 201 or 200; 202 when the action continues in the background |
| `PUT` | Replace a whole resource or configuration section | 200 |
| `PATCH` | Partial update, JSON Merge Patch (RFC 7396) | 200 |
| `DELETE` | Remove | 204 |

### Bodies

- `application/json; charset=utf-8` for requests and responses, except file downloads and uploads,
  which declare their own type and limit in the endpoint reference.
- Field names in `camelCase`. A response is always a JSON object, never a top-level array.
- Units in the field name when the value has one: `frequencyHz`, `sampleRateSps`, `gainDb`,
  `uptimeSeconds`, `durationMs`, `sizeBytes`. Integers when the unit allows it.
- Times: RFC 3339 in UTC with `Z` and millisecond precision (`2026-11-10T14:03:07.120Z`).
- A value that cannot be determined is present as `null`, never omitted and never guessed.
- Enumerations are strings. Standard states use their exact names (`"Not Implemented"`), with the
  shape `{"state": "Warning", "reason": {"code": "...", "message": "..."}, "since": "<time>"}`;
  `reason` is `null` when not applicable.
- Default request body limit: 64 KiB (declared lengths over it are refused without reading the body).
- Requests with a body must declare `application/json`, optionally with `charset=utf-8`.

### Collections

`GET` on a collection returns `{"items": [...], "nextCursor": "<opaque>" | null}`. Query
parameters: `limit` (default 50, maximum 200) and `cursor` (value of `nextCursor`). Filters and
sort orders are documented per endpoint.

### Concurrent edits

Resources that several clients may edit (configuration sections) return an `ETag`. `PUT` and
`PATCH` on them require `If-Match`; a missing header answers `428`, a mismatch answers the
`conflict` class.

### Errors

Every error response, including those produced by routing, has the body:

```json
{
  "error": {
    "code": "config.invalid_value",
    "class": "invalid_input",
    "message": "The sample rate is not supported by this device.",
    "requestId": "01JC9W4M7Q2V8X1N3K5T6Y0ZAB",
    "fields": [{"field": "sampleRateSps", "code": "config.out_of_range", "message": "..."}]
  }
}
```

`fields` is present only for input validation. `message` is the safe English message; the
frontend shows a translated text when one exists for `code`, and `message` otherwise. Every
response carries the header `X-Request-Id` with the same identifier, which also appears in the log.
For the `internal` class `message` is always the same generic text; the cause is only in the log.

| Error class ([core-concepts.md](core-concepts.md#error-model)) | Status |
|---|---|
| `invalid_input` | 400 |
| `not_authenticated` | 401 |
| `not_permitted` | 403 |
| `not_found` | 404 |
| `conflict` | 409 |
| `unsupported` | 422 |
| `resource_limit_exceeded` | 429 (with `Retry-After` when known) |
| `internal` | 500 |
| `not_implemented` | 501 |
| `temporarily_unavailable` | 503 (with `Retry-After` when known) |

Protocol-level errors produced by `swr-api` itself use these statuses and codes: unknown API path
404 `api.not_found`; wrong method 405 `api.method_not_allowed` (with `Allow`); request over the duration
limit (30 s) 408 `api.request_timeout`; body over the limit 413
`api.body_too_large`; request target and headers over 16 KiB 431 `api.headers_too_large`; query string over 4 KiB 414 `api.query_too_long` (task 119); unsupported media type 415 `api.unsupported_media_type` (a `POST`, `PUT`, `PATCH` or `DELETE` with a body must be `application/json`); malformed body 400
`api.malformed_body`; missing `If-Match` 428 `api.precondition_required`; `Host` not allowed 421
`api.host_not_allowed`; `Origin` missing or not allowed 403 `api.origin_not_allowed`
([../security/network-security.md](../security/network-security.md#host-and-origin-checks)).

### Authentication

Session cookie, implemented by the authentication tasks (milestone M4); design in
[../security/authentication.md](../security/authentication.md). Until they exist, the server
listens on loopback, or on the LAN with the explicit opt-in of
[ADR-016](decisions/ADR-016-lan-access-before-authentication.md)
([../security/baseline.md](../security/baseline.md#network)). Endpoints
that stay public are listed as such in the endpoint reference.

### Public API for third parties

Decided in [ADR-041](decisions/ADR-041-public-api.md), implemented by tasks 361–367 (the read resources exist since task 364: [swr-api.md](../modules/swr-api.md#external-api-task-364); the contract is a draft until task 367). Programs of third parties use
`/api/external/v1`, with its own version, only `GET`, a token in `Authorization: Bearer` and scopes. It follows the rules of this
document for names, units, times, `null` and errors, with these differences:

- answers have types of their own; a field of `/api/v1` is never public by itself;
- stability is longer than that of `/api/v1`: additive changes only, and an old major version is served for 12 months after the new one;
- a collection gives `items` and `nextCursor`, without a total;
- events are server-sent events (`GET /api/external/v1/events`, task 365: [swr-api.md](../modules/swr-api.md#event-stream-task-365)), not the WebSocket below, which does not accept tokens; the limit of 30 s of a request does not bind the stream, and it ends with its token;
- the cursor is opaque (`c` and a number today, which a client must not rely on), the errors have their own codes (`external.invalid_query`, `external.invalid_cursor`, `external.not_found`, with `fields` as above), and every time is UTC;
- a deprecated route says so on every answer with `Deprecation` (RFC 9745), `Sunset` (RFC 8594) and `Link; rel="deprecation"` ([ADR-041](decisions/ADR-041-public-api.md) decision 8).

`/api/v1/public/gallery` ([ADR-036](decisions/ADR-036-public-gallery-anonymous-access.md)) is another thing: anonymous access to selected images.

### First endpoint

`GET /api/v1/system/info` — system information (task 024). Platform description, performance
profile and degradation contract: `GET /api/v1/system/platform` (task 153, additive to `v1`).

## WebSocket

### Endpoint and frames

- One endpoint: `GET /api/v1/ws` (upgrade). Authentication and origin checks happen at the
  handshake.
- **Text frames** carry JSON control messages and structured data. **Binary frames** are reserved
  for bulk numeric data (spectrum and waterfall).
- Keep-alive uses WebSocket ping frames from the server every 20 s; a connection from which no frame
  of any kind (a pong included) arrives for 60 s is closed.
- The handshake needs an allowed `Origin` and `Host` ([network-security.md](../security/network-security.md#host-and-origin-checks));
  a refusal before the upgrade is an HTTP response in the error format of the REST API.
- Messages are small JSON objects; one WebSocket connection is shared by every part of the interface.

### Channels

- Names are lowercase, dot-separated: `<area>.<subject>` with identifier segments where needed:
  `system.status`, `monitor.snapshot`, `devices.<deviceId>.status`. A subject that is a device is a parameter of the
  subscription, not a segment of the name: the identifier of a device holds `:` and capital letters, which a segment
  cannot (`spectrum.frames` with `params.device`, task 048).
- A client receives only the channels it subscribed to. On subscription the server first sends the
  current value (snapshot), then changes. A stream-like channel has no current value and sends no
  snapshot.
- Each channel documents its data shape, its maximum publication rate and its **drop policy**, the
  rule applied to a client whose queue is full: `Latest` (state-like channels: the newest value
  replaces the one the client has not received) or `DropOldest` (stream-like channels: the oldest
  message of that client is dropped). Channel names are a stable contract; segments are lowercase
  letters, digits, `-` and `_`, two to five segments, 64 characters at most.

### Messages

Every text message is an object with `type`. Client → server:

| `type` | Fields | Effect |
|---|---|---|
| `subscribe` | `id` (client-chosen), `channel`, `params` (optional) | Subscribe |
| `unsubscribe` | `id`, `channel` | Unsubscribe |

Server → client:

| `type` | Fields | Meaning |
|---|---|---|
| `subscribed` | `id`, `channel`, `binaryId` (binary channels only) | Subscription accepted |
| `unsubscribed` | `id`, `channel` | Subscription removed |
| `event` | `channel`, `seq`, `time`, `dropped`, `data` | Channel data |
| `error` | `id` (when replying to a request) and `error` (same object as REST) | Request refused or protocol violation |

`seq` increases by one per message of the channel on the connection (the snapshot is 1); `dropped` is
the number of updates lost by this client on this channel since the previous `event` (bounded
per-client queue, [data-flow.md](data-flow.md)). `id` of a request is a text of 1 to 64 characters
without control characters; every valid request gets one answer (`subscribed`, `unsubscribed` or
`error`) repeating its `id`. In an `error` about a message that has no usable `id` the `id` is `null`,
and `error.requestId` is the request identifier of the handshake of the connection (the one in the
log). The fields of a request are `type`, `id`, `channel` and `params`; any other is refused with
`api.ws_unknown_field` (task 120); `params` is an object when present.
Subscribing twice, unsubscribing from a channel that is not subscribed, an unknown channel and the
subscription limit are answered with an `error` and keep the connection.

### Binary frames

Little-endian header followed by the payload:

| Offset | Size | Field |
|---|---|---|
| 0 | 1 | Format version (`3`; a reader also accepts `1` and `2`, see [swr-api.md](../modules/swr-api.md#spectrum-frames)) |
| 1 | 1 | Payload kind (assigned per channel family in the endpoint reference): `1` spectrum frame |
| 2 | 2 | `binaryId` from `subscribed` |
| 4 | 4 | `seq` |
| 8 | 8 | Time, milliseconds since the Unix epoch, UTC |
| 16 | 4 | `dropped` |
| 20 | … | Payload, defined by the channel |

### Limits and closing

Defaults, defined in one place in `swr-api` and adjustable by profile: incoming message 16 KiB,
16 simultaneous connections (excess refused at the handshake with 503), 32 subscriptions per
client, outgoing queue of 64 messages per client (the profile parameter `wsClientQueueCapacity`; 32 on
the Raspberry Pi 3 profile); from task 120 also 8 connections per user and per client address (16 and
8 configurable, 8 in all on the Raspberry Pi 3) and 10 incoming messages per second with bursts of 20.
Close codes: 1000 normal, 1001 server shutting down, 1008 policy violation (repeated invalid or
excessive messages), 1009 message too big, 4401 session ended or authentication required (sign in
again), 4402 session renewed (reconnect at once). A connection refused at the handshake by a limit
answers `503` with the code `api.ws_connection_limit`. An *invalid message* is one that is not a valid
request (not JSON, bad or missing field, unknown field, unknown type or channel, binary frame, or
over the message rate, `api.ws_rate_limited`); the fifth within 60 s is answered with
`api.ws_too_many_violations` and the connection closes with 1008. Security rules:
[../security/websocket-security.md](../security/websocket-security.md). A client that cannot be written to for 30 s is dropped. The
complete table of limits, timeouts and their effects is in
[../modules/swr-api.md](../modules/swr-api.md#limits).

### Channels delivered

`monitor.snapshot` (task 031): the monitoring snapshot; `Latest`, snapshot on subscription; data and
rate in [swr-api.md](../modules/swr-api.md#monitoring).

`pipelines.state` (task 074): the pipeline instances with their states; `Latest`, snapshot on subscription;
data in [swr-api.md](../modules/swr-api.md#pipelines).

`spectrum.frames` (task 048): binary spectrum frames of one device, `Latest` (latest frame wins), no snapshot, with
parameters `device`, `width` and `maxFps`; layout and delivery in [swr-api.md](../modules/swr-api.md#spectrum).

`sdr.devices` (task 204): the SDR device list after each change, with the `devicesChanged` event and the identifiers
that were detected and removed; `Latest`, snapshot on subscription; data in [swr-api.md](../modules/swr-api.md#sdr-devices).

`sdr.status` (task 159): the status of every owned SDR device (`statusChanged`), at most once per interface update
interval; `Latest`, snapshot on subscription; data in [swr-api.md](../modules/swr-api.md#sdr-device-control).

`products.indexed` (task 088): `indexed`, `updated`, `removed` and `reindexed` notices of the image index; `DropOldest`, bounded
per client, no snapshot; data in [swr-api.md](../modules/swr-api.md#products).

`receptions.history` (task 170): `opened`, `checkpointed` and `closed` notices of the reception history; `DropOldest`, bounded per client, no
snapshot; data in [swr-api.md](../modules/swr-api.md#reception-history).

`logs.entries` (task 156): the log entries as they are recorded, in batches, filtered on the server for each client by the `params` of its
subscription (`categories`, `level`, `text`; the second channel with parameters, after `spectrum.frames`); `DropOldest`, bounded per client, no
snapshot; data and limits in [swr-api.md](../modules/swr-api.md#logs-task-156).

`alerts.events` (task 315): one notice for each record of the alert evaluation (`raised`, `repeated`, `resolved`, `withdrawn`); `DropOldest`,
bounded per client, no snapshot (the history is the record of truth); data in [swr-api.md](../modules/swr-api.md#alerts-task-315).

#### `system.status`

`system.status` (task 025): system state and uptime from the same source as
`GET /api/v1/system/info`; published on every state change (at most 4 per second) and every 5 s
otherwise, because the uptime moves. Drop policy `Latest`, with a snapshot. Data:
`{"state": {"state": "Running", "reason": null, "since": "<time>"}, "uptimeSeconds": 3725}`; the
`state` object is the one of the REST endpoint. Sample: `tests/data/api/ws-event-system-status.json`.
