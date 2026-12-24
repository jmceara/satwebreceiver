# Security — WebSocket

Task 120. The controls of the WebSocket endpoint `GET /api/v1/ws` (baseline AUTH-5, WS-1 to WS-5):
who may open a connection, how long it may live, what it may send and how much it may cost. The
protocol itself (messages, channels, delivery) is in [swr-api.md](../modules/swr-api.md#websocket);
the channel permissions in [authorization.md](authorization.md).

Every check lives in `swr-api` (`src/ws/`): producers of real-time data never know the clients, and
nothing here adds locking, allocation or logging to the acquisition or DSP paths. Enforcement is at
the handshake, in the connection task and at the bounded per-client queue.

## Handshake

Checked by the layers of the router **before the upgrade**, so a refused handshake allocates nothing
for a connection:

| Check | Refusal |
|---|---|
| `Host` allowed | `421 api.host_not_allowed` |
| `Origin` present and allowed (the station's own origin and `network.allowedHosts`, with the scheme of the transport) | `403 api.origin_not_allowed`; a missing `Origin` is refused too |
| Rate of upgrade attempts of the client address (and of the user, once signed in): the `websocket` class, 120 a minute with a burst of 40 ([rate-limiting](rate-limiting.md), task 121) | `429 api.rate_limited` with `Retry-After` |
| Session cookie valid, while authentication is active (never a credential in the URL) | `401 auth.not_authenticated`; a stale cookie is cleared |
| Password change due | `403 auth.password_change_required` |
| Upgrade request well formed | `400 api.ws_handshake_invalid` |
| Connection limits: total, per user, per client address | `503 api.ws_connection_limit` |

While authentication is not active there is no session: only the `Origin` and the limits apply.

## Continuous authorization

A connection never outlives its session or its permissions. The connection records the session it
was opened with (its public identifier, never the token) and the permissions of the role at that
moment. Every change of either ends the session (task 118), so one mechanism covers all of them:

- **Session end event.** Every session end the authentication service publishes (sign-out, sign out
  everywhere, revocation, user disabled or deleted, role changed, password changed elsewhere, expiry)
  closes the connections of that session at once (in practice within milliseconds; the tests require
  under 2 s), with close code **4401**.
- **Own password change.** The session of the browser that changed the password is renewed: its
  connection closes with **4402** and the interface reconnects at once with the new cookie.
- **Expiry.** Every `session_check_interval` (60 s) the sessions held in memory are checked for idle
  and absolute expiry without counting as activity (`Authenticator::expire_due`); an expired session
  is ended and published, which closes its connections. An open WebSocket does **not** extend the
  session: only requests do.
- **Authentication becoming active.** Connections opened while authentication was not active have no
  session; once an administrator exists they are closed with 4401 at the next check (at most 60 s).
- **Lost events.** If the session events overflow their queue (256), every connection whose session
  is no longer live in memory is closed.

A session evicted from the bounded session map (more than 1 024 live sessions) is still closed on its
end event; only its expiry is then found by the 15-minute purge instead of the 60 s check.

## Messages

- A closed set of typed commands: `subscribe` and `unsubscribe`, with the fields `type`, `id`,
  `channel` and `params`. An unknown `type` is `api.ws_unknown_type`; an **unknown field** is
  `api.ws_unknown_field` (the error never names or echoes it); a wrong type or value is
  `api.ws_malformed_message` with the field. Channel parameters are validated by their channel.
  Keep-alive is the protocol's own ping and pong, not a message.
- Binary frames from the client are refused (`api.ws_binary_not_supported`): no channel defines them.
- The parser is total, bounded and a fuzz target (`fuzz/fuzz_targets/ws_client_message.rs`; the
  deterministic smoke run is `crates/swr-api/tests/parser_fuzz.rs`).
- Every invalid message counts as a **violation**: the fifth within 60 s is answered with
  `api.ws_too_many_violations` and the connection closes with 1008.

## Limits

| Limit | Default | Bounds and setting | Effect |
|---|---|---|---|
| Incoming frame and message | 16 KiB | — | Refused by the transport before buffering; close 1009 |
| Connections, total | 16; 8 on the Raspberry Pi 3 profile | `security.wsMaxConnections` 1–64, `0` = the profile's | `503` at the handshake |
| Connections per user | 8 | `security.wsMaxConnectionsPerUser` 1–64 | `503` at the handshake |
| Connections per client address | 8 | `security.wsMaxConnectionsPerAddress` 1–64 | `503` at the handshake |
| Subscriptions per connection | 32 | — | `api.ws_subscription_limit` |
| Incoming message rate | 10 per second, bursts of 20 | — | `api.ws_rate_limited`, counted as a violation (so a flood closes with 1008 after five) |
| Violations | 5 within 60 s | — | Close 1008 |
| Keep-alive | ping every 20 s; closed after 60 s without any frame | — | Dropped (unresponsive peer) |
| Write of one frame | 30 s | — | Dropped (stalled consumer) |
| Outgoing queue | `wsClientQueueCapacity` (64; 32 on the Raspberry Pi 3) | Profile | Updates dropped for that client only ([data-flow rule 6](../architecture/data-flow.md)) |

The per-address limit counts the address a trusted reverse proxy reports, or the peer address.
Behind a proxy that is not listed in `network.trustedProxies` every browser has the proxy's
address: list the proxy, or raise the limit. The rate of upgrade **attempts** is limited per client address and user by the `websocket` class of the request rate limiter ([rate-limiting.md](rate-limiting.md), task 121).

A slow consumer keeps losing updates through its bounded queue; one that stops reading is dropped
when a write cannot complete in 30 s. Neither affects the other clients nor the reception.

## Close codes

| Code | Meaning | Interface |
|---|---|---|
| 1000 | Normal close | — |
| 1001 | The server is stopping | Reconnects with backoff |
| 1008 | Policy violation: repeated invalid or excessive messages | Reconnects with backoff |
| 1009 | Message too big | Reconnects with backoff |
| 4401 | The session ended, or authentication became required | Stops reconnecting, shows the sign-in screen (the page stays behind it); connects again after sign-in |
| 4402 | The session was renewed | Reconnects at once |

A refused handshake is not visible to a browser (it sees a close without code): the interface keeps
its bounded backoff (0.5 s doubling to 30 s, with jitter), and connects only while the session allows
it (`connectionKey` in `frontend/src/api/connection.ts`), so it never loops against a refusal.

## Disconnection

Every way a connection ends — client close, abrupt loss, invalid input, rate, keep-alive, write
timeout, session end, shutdown — drops its `Client`, which removes its subscriptions, its queue, its
spectrum and log routes and its place in every connection count. Verified by the leak test of
`crates/swr-api/tests/websocket_security.rs` (2 050 connections through every path, counters back to
zero, admission at the limit still possible).

## Outgoing data review

Each channel sends only what its permission covers; no message carries a token, a session
identifier or a password hash, and none a file path (the one system path sent, a volume mount
point, is noted below); errors follow the safe-error rule (stable code,
fixed text, the request identifier of the handshake).

| Channel | Permission | Data | Review |
|---|---|---|---|
| `system.status` | `dashboard.view` | Standard state and uptime | No path or identity |
| `monitor.snapshot` | `monitor.view` | Monitoring snapshot | Carries the **mount point** of each measured volume (`/`, `/mnt/data`, `C:\`), the same as `GET /api/v1/monitor/snapshot`: operator information under `monitor.view`, accepted; never a file or data-directory path |
| `pipelines.state` | `pipelines.view` | Pipeline instances and states | Identifiers and states only |
| `pipelines.constellation` | `pipelines.view` | Demodulator symbols | Numbers only |
| `pipelines.chain` | `pipelines.view` | Counters of the signal chain | Numbers and fixed reasons; instance names only |
| `sdr.devices` | `sdr.view` | Device list | Device identifiers, no host path |
| `sdr.status` | `sdr.view` | Status of the owned devices | Measurements only |
| `spectrum.frames` | `spectrum.view` | Binary spectrum frames | Numbers only |
| `products.indexed` | `images.view` | Change notices with a product identifier | No file path |
| `receptions.history` | `receptions.view` | Change notices with a reception identifier | No file path |
| `animation.export` | `images.export` | Job state | Product identifier, no output path; errors by code |
| `logs.entries` | `logs.view` | Log entries | `Security` entries only with `logs.security`; the log never holds secrets (LOG baseline) |

## Security log and counters

`Security` category, at most 20 entries per 60 s window (the rest counted and reported once):
handshakes refused by a connection limit (with the limit), connections closed for repeated invalid
or excessive messages (with the error code) and connections closed because their authorization ended
(with the reason). Origin and session refusals are logged by the layers that make them. Never a
message, a token or a session identifier.

`Hub::stats()` (`WsStats`) gives the monitoring the counters: connections accepted and refused (and
of them per user and per address), invalid and rate-limited messages, and the closes by reason
(session ended, policy violation, too big, keep-alive, write timeout), besides the delivery counters
of [swr-api.md](../modules/swr-api.md#counters).

## Event stream of the external API (task 365)

The WebSocket accepts no token ([ADR-041](../architecture/decisions/ADR-041-public-api.md) decision 5). Programs that hold a token read
`GET /api/external/v1/events`, a server-sent event stream with the same guarantees where they apply. Details and limits:
[swr-api.md](../modules/swr-api.md#event-stream-task-365).

| Control | The stream |
|---|---|
| Who | Any valid token; the scope of each type asked for (`products:read`, `receptions:read`, `alerts:read`) or `403 auth.scope_missing`. A session cookie is not read |
| Continuous authorization | Revocation (so a disabled or deleted owner and a reset password) ends it at once through the token events; expiry and a lost permission of the owner at the next check, every 5 s, from memory (`api_token_standing`), within the 60 s of the ADR. The last block says why (`: end revoked`, `: end token`) |
| What it sends | The type, a time, the identifier and the address of the object, nothing else: no state, no subject, no path. No `security.*` alert. The client reads the state from the resource with the same token |
| Connections | 2 for each token, 8 in all (4 on the Raspberry Pi 3), `503 api.stream_limit` beyond; the place is taken before the answer |
| Slow consumer | One memory of 1 024 events (256 on the Raspberry Pi 3) for all clients, each holding only a number: it loses events without cost to the others and is told (`stream.gap`). A chunk unread for 30 s drops the stream and closes the connection |
| Keep-alive and end | A comment every 20 s; an orderly last comment at shutdown |
| Sources | One subscriber of each source whatever the number of clients, with a bounded queue: reception and the WebSocket hub do not know the clients |
| Request limit | The 30 s limit of a request ends with the headers and does not bind the body; every other route keeps it |

## Tests

`crates/swr-api/tests/external_events.rs` (every event from its source, filter and scopes, order and numbers, slow client, resumption inside and
beyond the memory, loss of a source, end with revocation, expiry and a disabled or deleted owner, bounds, a client that does not read, the maximum of clients
with the hub and the sources unchanged, and a real connection through a shutdown with a request limit shorter than the stream); `src/connections.rs`
(a handler closing its connection); `crates/swr-api/tests/websocket_security.rs` (handshake with and without authentication, every
session end, authentication becoming active, unknown field, flood, per-user and per-address limits,
leak test), `crates/swr-api/tests/websocket.rs` (size, violations, total limit, stalled consumer,
keep-alive, shutdown), the unit tests of `src/ws/` and `swr-auth` (`expire_due`, `is_live`), and
`frontend/src/api/socket.test.ts` and `connection.test.ts` (close codes, bounded backoff, when to
connect).
