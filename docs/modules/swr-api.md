# swr-api

Web API (`crates/swr-api`), layer 4 ([modules.md](../architecture/modules.md)). The only crate that
knows HTTP. General format of the API: [api-conventions.md](../architecture/api-conventions.md).

## Purpose

Serves the REST API and the web interface over HTTP, enforces the request limits and the network
rules of [network-security.md](../security/network-security.md), and maps the errors of the modules to
the error format of the conventions. The WebSocket endpoint is added by task 025.

## Layer and allowed dependencies

Layer 4. May depend on: `swr-core`, `swr-config`, `swr-storage`, `swr-logging`, `swr-monitor`, `swr-auth`. The rule is enforced by the manifest and by the test
`crates/app/tests/dependency_direction.rs`.

## Exclusive resource

The HTTP listener (and, from task 025, the WebSocket endpoint on the same listener).

## Current state

`Available`: server and lifecycle, conventions, limits, security headers, `Host` and `Origin` checks,
the system information endpoint and the embedded web interface (task 024). Not delivered: the
WebSocket endpoint (025), authentication (116–118), REST security hardening (119), rate limiting (121),
HTTPS and proxy use (124), every other endpoint.

## Server

`ApiServer` implements `swr_core::Service` and is started by the composition root after the other
services, so it stops first.

- **Listening.** `plan(&Network)` decides the address and the access rules from the configuration
  ([configuration.md](../operations/configuration.md)). The default is `127.0.0.1:8787`. A listen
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
  startup (platform identification) or kept in memory (`SystemStatus`). Nothing in the crate touches
  the reception paths.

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
| `api.host_not_allowed` | `invalid_input` | 421 | `Host` not in the allow-list |
| `api.origin_not_allowed` | `not_permitted` | 403 | `Origin` missing or not in the allow-list |
| `api.headers_too_large` | `resource_limit_exceeded` | 431 | Request target and headers over the limit |
| `api.internal_error` | `internal` | 500 | Unexpected failure while serving a request |
| `api.listen_address_refused` | `invalid_input` | — | Startup: non-loopback address without the opt-in (exit code 3) |

## Tests

`cargo test -p swr-api`:

- **Contract** (`tests/contract.rs`, router driven in-process): prefix and version; system information
  fields and types; absent values as `null`; each protocol error (404, 405, 413, 415, 421, 431, 403,
  400) in the error format; request identifier in header and body; `Host` and `Origin` rules; security
  headers on every kind of response and no CORS header; static serving (entry page, content types,
  cache headers, client routes, API paths not falling back, plain and encoded traversal). It verifies
  the samples in `tests/data/api/`; `SWR_UPDATE_SAMPLES=1` rewrites them.
- **Unit and socket tests** (`src/tests.rs` and per-module tests): every error class to its status and
  body; an injected internal error returns the generic message with no detail; JSON body reading,
  malformed and oversized bodies; request duration limit; listen rules; one test over a real loopback
  socket on a free port; graceful stop with a request in flight; busy port; a client outside the
  allowed networks has its connection closed.
- Process level (`crates/app/tests/process.rs`): the binary serves the API on the configured port and
  releases it on stop, refuses a non-loopback address (exit 3), fails on a busy port (exit 4) and starts
  in `Warning` with the opt-in.

No test needs hardware. The hardware model on a Raspberry Pi is verified manually when one is
available; until then: **Requires real hardware**.
