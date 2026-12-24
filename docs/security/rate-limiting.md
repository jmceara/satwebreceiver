# Security — Rate limiting

Task 121 (baseline API-4, threats T5 and T8 of the [threat model](threat-model.md)). How many
requests one client may send, how sign-in attempts are slowed against password guessing, and how
the limiter keeps its own cost bounded. The code is in `swr-api` (`src/rate_limit/`); the request
pipeline it sits in is in [swr-api.md](../modules/swr-api.md#request-pipeline).

On a Raspberry Pi the API shares the processor with reception, so a request flood is both a security
and a continuity problem. The limiter refuses the excess before any authentication, database or
image work, and it never shares a lock with the WebSocket delivery, the reception or the DSP
([data-flow.md](../architecture/data-flow.md)).

## Keys

| When | Key |
|---|---|
| Every request, before authentication | The client address: the one a trusted proxy reports, else the socket peer ([network-security](network-security.md#reverse-proxy)). An IPv6 address counts by its `/64` network, which one host usually owns whole, so a host cannot spread a flood over its own addresses. |
| A request with a signed-in user, after authentication | The user (a keyed hash of the name in lower case) as well: one account is limited across addresses. |
| A request of the external API with a valid token (task 362) | The token (its identifier) as well, **instead of** the owner's user key: [limits of a token](#api-tokens). |

A request must be admitted by both. Behind a reverse proxy that is not listed in
`network.trustedProxies`, every client has the proxy's address and shares one allowance: list the
proxy. Requests from the station itself (loopback) follow the same limits.

## Route classes

Every route declares its class next to its permission (`Routes::class`, `src/router.rs`); a route that
declares none takes the class of its method. An API path that matches no declaration (an unknown path
or method) counts as **write**, the strictest general class. A test checks the heavy and authentication
routes.

| Class | Routes | Computer, Raspberry Pi 4 and 5 | Raspberry Pi 3 |
|---|---|---|---|
| `static` | Files of the interface (every path outside `/api/`) | as `read` | as `read` |
| `read` | `GET` of the API | 1800/min | 1200/min |
| `write` | `POST`, `PUT`, `DELETE` of the API; undeclared API paths | 300/min | 180/min |
| `heavy` | Re-index start, enhanced-product backfill, product and version downloads (the public gallery download included, task 274), the public gallery search (task 393), animation and composition exports, retention preview and run, log export and diagnostic bundle | 30/min | 12/min |
| `auth` | Sign-in, first access, password change (own and reset by an administrator), sign-out, sign-out everywhere | 30/min | 30/min |
| `websocket` | WebSocket upgrade attempts (one per page load) | 120/min | 120/min |

Each class has a **burst** of `rateLimitBurstSeconds` (default 20) seconds of its rate: 600 reads, 100
changes, 10 heavy operations, 10 authentication requests and 40 upgrades at once with the computer
defaults. All values are defaults, chosen by [measurement](#measured-request-profile); backups and
restores have no route yet and will be heavy when they do.

## Algorithm

The generic cell rate algorithm, the exact equivalent of a token bucket of `burst` tokens refilled at
the class rate. Per key and class one integer is kept: the theoretical arrival time of the next
request, in nanoseconds of the monotonic clock of the API (injected in tests). A request at time `t`
is admitted when `max(tat, t) − (burst − 1) × interval ≤ t`, which then advances `tat` by one
`interval` (60 s divided by the rate); otherwise the wait until that holds is the retry interval.
Integer arithmetic only, saturating at the ends, a constant-time decision.

## Refusal

`429 api.rate_limited`, class `resource_limit_exceeded`, with `Retry-After` in whole seconds (at least
1) and the usual error body: code, safe message, request identifier, nothing else. The files of the
interface get the same answer. A refused request is not handled any further: no session lookup, no
handler, no body read.

## API tokens

Task 362, [ADR-041](../architecture/decisions/ADR-041-public-api.md) decision 7. The limit by address comes first and is unchanged; then each token
has its own allowance, a third or less of what an address may read, so one program does not use up
the allowance of a shared address:

| Class of the route | Computer, Raspberry Pi 4 and 5 | Raspberry Pi 3 |
|---|---|---|
| `read` | 600/min | 300/min |
| `heavy` (downloads) | 15/min | 6/min |

The burst is the usual `rateLimitBurstSeconds`. These are constants (`TokenLimits`), not part of the
`security` section; task 367 measures them under load. Over the limit: `429 api.rate_limited` with
`Retry-After`, counted by the pipeline as any other refusal, one `Security` entry per token and minute
under the same global budget, naming `api key <id>`. A disabled limiter (`rateLimitEnabled`) disables these too.

**Refused tokens by address.** Every refused token (malformed, unknown, expired, revoked, in the
query string, or sent to a route that does not accept tokens) counts against its client address;
past 30 a minute from one address the refusal is `429` with `Retry-After` instead of `401`/`403`.
A valid token of the same address is **not** affected, because behind a proxy many clients share
one address. A request without any credential is not a refused token. An unknown token is found in
memory by its hash and never reads the store.

## Sign-in throttling

Separate from the classes, and on even when the rate limiter is off (`src/rate_limit/throttle.rs`,
[authentication.md](authentication.md#passwords)):

- Failures are counted per client address, per user name as typed (in lower case; an unknown name is
  counted exactly like an existing one, so the answers never reveal an account) and per pair of both.
- After **5** consecutive failures of the address or of the name, each attempt must wait **1 s**
  doubled per further failure (2 s, 4 s, … ), at most **15 minutes**, counted from the last failure.
- The check runs **before the password is hashed**: a refused attempt answers `429
  api.sign_in_throttled` with `Retry-After`, costs no hash and does not count as a failure.
- A success forgets the failures of its user/address pair only (they are taken off the address and the
  name): signing in to one's own account does not clear failures made against other accounts.
- A key forgets its failures one hour after the last one.
- The password change (`PUT /api/v1/auth/password`, wrong current password) is counted the same way,
  with the signed-in user as the name.

There is no lock-out. The longest wait is 15 minutes, so the first administrator can always sign in
again; someone who keeps failing against that name keeps it at one attempt per 15 minutes, which is
recorded in the `Security` log with their address.

## Bounded state

The limiter keeps its keys in 8 independent tables (one lock each), and the throttle in three, all
with a fixed capacity allocated at start-up and replacing the least recently used key when full
(`src/rate_limit/lru.rs`). A flood of distinct addresses replaces keys and never adds memory.

| Profile | Limiter keys | Throttle keys (each of address, name, pair) | Memory, at most |
|---|---|---|---|
| Computer, Raspberry Pi 4 and 5 | 8192 | 2048 | 1.2 MiB limiter + 0.9 MiB throttle |
| Raspberry Pi 3 | 2048 | 512 | 0.3 MiB limiter + 0.25 MiB throttle |

Memory per key, measured with `size_of` (test `the_memory_per_key_stays_within_the_documented_bound`):
72 bytes of node plus 82 bytes of index for the limiter (the index is reserved at twice the capacity,
so replacing keys never makes it grow); at most about 180 bytes for the largest throttle table (the
pairs). The tables are allocated when the server starts and never grow. **Eviction tolerance:** a forgotten key comes back with at most one full burst. To be forgotten
a key must be the least recently used of its table, which takes a whole table of newer keys
(≈1000 per table with the computer defaults), themselves limited; a key that keeps sending stays the
most recent and is never forgotten.

## Configuration

In the `security` section, read when the server starts
([configuration.md](../operations/configuration.md)):

| Key | Default | Bounds |
|---|---|---|
| `rateLimitEnabled` | `true` | `false` is refused unless `network.listenAddress` is a loopback address |
| `rateLimitReadPerMinute` | `0` (profile) | 600 to 12000; also the `static` class |
| `rateLimitWritePerMinute` | `0` (profile) | 60 to 3000 |
| `rateLimitHeavyPerMinute` | `0` (profile) | 6 to 600 |
| `rateLimitBurstSeconds` | `20` | 5 to 60 |

The `auth` and `websocket` classes and the sign-in throttle are not configurable: their values protect
the passwords and the connection limits. The floors keep the interface usable; a value below one is
refused by the validation, never clamped.

## Observability

- **Monitoring** (System Monitor page, "Request rate limit"): `api.rate_limited.static`, `.read`,
  `.write`, `.heavy`, `.auth`, `.websocket` (requests refused since the start), `api.sign_in_throttled`
  and `api.rate_limit_evictions` (keys forgotten to make room).
- **Log**, `Security` category: one entry per key and minute ("request rate limit reached", with the
  client or user, the class and how many requests were refused since the previous entry), and at most
  20 entries a minute in all; the rest are reported in one line the next minute. Never one line per
  refused request. Throttled sign-in attempts: one entry per address and minute; every failed sign-in
  itself is logged as before (task 116).

## Interface

The API client (`frontend/src/api/client.ts`) reads `Retry-After` into the error. On `429
api.rate_limited` it reports the wait, and the layout shows one notice ("Too many requests", with the
seconds left) that several refusals extend instead of repeating. A `GET` is tried **once** more after the
wait plus up to one second of random spread (at most 60 s); other methods are never retried, so a
refusal cannot turn into a retry storm. The sign-in screen counts down the wait of `api.sign_in_throttled`
and keeps the button off until it is over.

## Measured request profile

The default limits were set against the requests of the real interface: the whole end-to-end suite
(every module, `frontend/e2e/`, driven by Playwright much faster than a person) against one server, so
every request came from one client address. With `SWR_E2E_REQUEST_LOG=<file>` the fixture records each
request; every test also fails if any answer is `api.rate_limited` or `api.sign_in_throttled`.

Run of 2026-11-21 (157 tests, 3941 requests of the page, debug build on Windows, Edge): peak count of
requests of each class in any sliding window, and the computer default it is compared with.

| Class | Peak in 1 s | Peak in 20 s | Peak in 60 s | Default per minute (burst) |
|---|---|---|---|---|
| `static` | 34 | 223 | 481 | 1800 (600) |
| `read` | 54 | 334 | 617 | 1800 (600) |
| `write` | 9 | 46 | 59 | 300 (100) |
| `heavy` | 2 | 3 | 3 | 30 (10) |
| `auth` | 2 | 3 | 3 | 30 (10) |
| `websocket` (page loads) | 8 | 47 | 86 | 120 (40) |

The busiest minutes are the Antenna alignment signal page (reads) and the zoomable viewer crossing
tile pages (files and tiles). The page `request` events do not include WebSocket upgrades, so the
`websocket` row counts page loads, each of which opens one connection; a first value of 30 a minute
refused reconnections of the Spectrum Analyzer tests and was raised to 120. With the defaults no request
of the suite was refused. The margins are at least 2× on the computer profile and about 1.6× for reads
on the Raspberry Pi 3 (1200/min), where a person cannot reach the pace of the suite.

## Tuning

- **Refusals in Monitoring during normal use**: find the class; raise its rate or the burst
  (`rateLimitBurstSeconds`) a step at a time. A shared address (a reverse proxy not listed as trusted,
  a NAT with several operators) is the usual cause: list the proxy before raising limits.
- **A Raspberry Pi 3 under load from a client**: lower the read rate toward its floor; reception keeps
  its priority either way ([data-flow.md](../architecture/data-flow.md)).
- **Exposed to the internet**: keep the limiter on (it cannot be turned off on a non-loopback address)
  and add limits at the reverse proxy or firewall too (task 124 guidance,
  [network-security.md](network-security.md)).
