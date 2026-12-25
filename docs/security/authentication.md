# Authentication and authorization

Decisions the API design depends on. Implemented in milestone M4 (tasks 116–118, 120, 173); first access: task 173; state:
[Implementation state](#implementation-state). Controls: [baseline](baseline.md#sessions-and-credentials).
Storage: [ADR-015](../architecture/decisions/ADR-015-credential-storage.md).

## Users and roles

Local user accounts only (no external identity provider before 1.0). Each user has exactly one role:

| Role | Can |
|---|---|
| `viewer` | Read dashboards, spectrum, images, history and system status |
| `operator` | Everything `viewer` can, plus control reception: devices (gain, frequency, Bias-T), pipelines, satellites, recordings, image processing and export, reception settings |
| `admin` | Everything, including users, security, network, storage paths, backup and restore, logs of the Security category |

Code checks named permissions (`devices.control`, `users.manage`…), never role names; the mapping
of roles to permissions is one table in `swr-auth`. At least one active `admin` always exists: the
last administrator cannot be removed, disabled or demoted.

## First access

Task 173, [ADR-031](../architecture/decisions/ADR-031-open-network-access-by-default.md). A new
installation listens on every interface and is **open** (no sign-in) until its first administrator
exists; creating that administrator activates authentication.

1. While no enabled administrator exists, the interface shows a notice on every page and the
   Administration page offers the **first-access form**: user name, password (twice) and, when
   needed, the setup code. The session answer says `setup: {open, codeRequired}`.
2. **From the station itself** (the peer address is loopback and the request carries none of
   `Forwarded`, `X-Forwarded-For`, `X-Forwarded-Host`, `X-Forwarded-Proto`, `X-Real-IP`) no code is
   needed. A reverse proxy on the same host would otherwise make every remote client look local, so a
   forwarded request is not local. Behind a **trusted** proxy (`network.trustedProxies`, task 124)
   the rule follows the client address the proxy reports: it is local only when that address is
   loopback; a trusted proxy that reports none makes every client unknown, and none is local
   ([network-security](network-security.md#reverse-proxy)).
3. **From anywhere else** the form needs the **one-time setup code**. At start-up, while no
   administrator exists, the server generates it (125 random bits, five groups of five characters of
   the base32 alphabet, for example `ABCDE-FGHIJ-KLMNO-PQRST-UVWXY`) and prints it **once** in the log
   (`Security` category, level `warn`, so it also reaches the console). The server keeps only its
   SHA-256 and the expiry, in memory: the text is never stored and never logged again. The code
   expires after one hour, is used up by the administrator it creates, and is withdrawn after five
   wrong guesses. An expired or withdrawn code is replaced by a new one, printed once, at the next
   periodic check (every 15 minutes), so the station is never left without a way in. A restart issues
   a new code.
4. `POST /api/v1/auth/setup` creates the administrator (role `admin`, no forced password change),
   signs it in (session cookie) and closes the flow; afterwards it answers `409 auth.setup_closed`.
   Wrong, missing or expired code: `403 auth.setup_code_invalid`. The password follows the
   [policy](#passwords); the failures of the policy do not use the code up.
5. The administration resources (users, sessions) answer `409 auth.setup_required` while no
   administrator exists: the first one is created only through this flow, so the code cannot be
   bypassed.
6. The command `satwebreceiver create-admin --user <name>` ([app](../modules/app.md#authentication))
   remains for someone with a shell on the host.

While the flow is open the rest of the API is open too (ADR-031): anyone who can reach the port can
use the station, so it must not be exposed to the internet before the first administrator exists. The
setup code protects the creation of the administrator, not the open state itself.

## Accounts that cannot be read

"No administrator exists" opens the station (ADR-031); "it is not known whether one exists" closes it (task 451).
When the credential store cannot be opened or read at the start, or it was damaged and the empty one that replaced it
has no administrator, every request of the API and of the WebSocket is answered `503 api.accounts_unavailable`, and
the interface shows only that message. There is no exception for the station's own computer, because behind a proxy
installed on it every client looks like it. The system information, the certificate and the public gallery, which need no
account, go on, and so does the reception. No setup code is issued.

- **Store that cannot be opened** (permission, disk, failed migration): the `Security` log has the cause at the start; correct it
  and restart.
- **Damaged store:** it is kept as `auth.sqlite.damaged-<time>`. Create the administrator on the station with
  `satwebreceiver create-admin --user <name>` and restart; the other users have to be created again, or the store put back from a
  copy.

An accounts file that was deleted cannot be told from a new station, which is open for its first access.

## Passwords

- **Argon2id** (`argon2` crate, [dependencies](../development/dependencies.md)), PHC string format,
  random 16-byte salt per hash. Parameters: memory 19 MiB, 2 iterations, parallelism 1 (OWASP
  Password Storage Cheat Sheet minimum, read 2026-11-10). Raised by platform profile only after
  measuring sign-in time on a Raspberry Pi 3.
- Hashing runs on a blocking thread, at most 2 at a time, so sign-in attempts cannot exhaust memory
  or stall the runtime.
- Policy: 12 to 128 characters, any Unicode, no composition rules, not equal to the user name.
  Parameters are stored in the hash, so stronger parameters apply on the next sign-in.
- Sign-in failures return the same error and take the same time whether the user exists or not.
- Throttling (task 121): after 5 consecutive failures per user name (whether the account exists or
  not) or per client address, each attempt waits 1 s doubled per further failure, capped at 15
  minutes, counted from the last failure; the wait is enforced before hashing (`429
  api.sign_in_throttled` with `Retry-After`) and a refused attempt does not count. A success forgets
  the failures of its user/address pair only; failures are forgotten one hour after the last one.
  There is no lock-out ([rate-limiting.md](rate-limiting.md#sign-in-throttling)).

## Sessions

- Created on sign-in: a 256-bit token from the operating system CSPRNG. A new token on every
  sign-in and after every password change (no fixation); a session the browser still named at
  sign-in ends (`renewed`).
- Cookie: `HttpOnly`, `SameSite=Strict`, `Path=/`, host-only (no `Domain`), `Max-Age` equal to the
  absolute lifetime. Over HTTPS (natively, or through a trusted proxy that reports `https`, task 124)
  it is `__Host-swr_session` with `Secure`; over plain HTTP `swr_session` without `Secure`. Cleared on
  sign-out and in the answer that refuses a cookie naming no valid session. The client address stored
  with the session and written in the `Security` log is the one the trusted proxy reports
  ([network-security](network-security.md#reverse-proxy)).
- The store keeps only the SHA-256 of the token, with a public session identifier (never reused),
  user, creation time, last activity, client address, user-agent summary (printable ASCII, 128
  bytes) and, once ended, the time and cause. Sessions are kept in the credential store and survive
  a restart; ended and expired ones are purged every 15 minutes.
- Expiration: 8 h idle, 7 days absolute (`security.sessionIdleMinutes` 15–1440 and
  `security.sessionLifetimeDays` 1–30; a value outside is rejected, never clamped, so expiry cannot
  be turned off). Activity extends only the idle window and is written to the store at most once a
  minute per session.
- Time: within one run the idle and absolute ages are measured on the monotonic clock, so setting
  the wall clock (a station without a real-time clock at start-up or when network time arrives)
  neither ends nor extends a session. A session read from the store after a restart takes its ages
  from the stored wall-clock times; a stored time more than 5 minutes in the future (the clock went
  back) counts as expired. Forward jumps across a restart can end sessions early; never late.
- Bounds: 16 live sessions per user (a new sign-in ends the oldest, cause `limit`) and 1 024
  stored in all (ended rows go first, then the oldest live ones).
- Invalidation, each with its cause: sign-out (`sign_out`); sign out everywhere
  (`sign_out_everywhere`, every session of the user); password change (the other sessions
  `password_changed`, the current one `renewed` and replaced); role change (`role_changed`),
  disabling (`user_disabled`) or removal (`user_deleted`) of the user (all sessions); administrator
  revocation of one session or all of a user (`revoked`); expiry (`idle_timeout`, `lifetime`). Every
  end is published once on the session bus (task 120 closes the WebSocket connections) and logged in
  the `Security` category with the session identifier and cause, never the token.
- CSRF: `SameSite=Strict`, the `Origin` check and the JSON content-type requirement
  ([network-security](network-security.md)); no separate CSRF token.

## Users and passwords of others

Task 173. An administrator creates users, changes their role, disables, enables and removes them,
resets their password and ends their sessions ([authorization](authorization.md#routes);
interface: [user guide](../user-guide/administration.md)).

- A password an administrator sets (a new user, a reset) is **temporary**: the user has
  `mustChangePassword` until they change it. While it is set, every request except the password
  change, the sign-out (and its "everywhere" form) and the session answer is refused with
  `403 auth.password_change_required`, the WebSocket handshake included, and the interface shows
  only the change screen. The user's own change clears the flag (the stored flag survives a re-hash).
- A reset ends every session of the user (`password_changed`). A role change, disabling or removal
  ends them too (task 118). The last enabled administrator cannot be disabled, demoted or removed.
- Credential store migration 3 adds the `must_change_password` column.

## API tokens

Decided in [ADR-041](../architecture/decisions/ADR-041-public-api.md) (decisions 3 to 5), implemented by tasks 361–363 (task 361: the store and the service in `swr-auth`, no HTTP yet). A token identifies a program,
opens only `/api/external/v1`, and is separate from sessions.

- `swrt_` and 64 hexadecimal digits (256 random bits), shown once, stored as SHA-256, sent only as `Authorization: Bearer`.
- Created and revoked only by an administrator with a session, who becomes its owner; creation asks for the current password again.
- Always expires: 1 to 365 days, 90 by default. At most 10 live tokens for each user and 50 in all.
- Disabling or removing the owner, or a password reset by an administrator, revokes it. A role change takes effect at the next request.
- While authentication is not active the external API answers `401`: it is never open.
- **Implementation (task 361).** The service keeps the tokens that are not revoked in memory by hash, read from the store once on first use,
  so an unknown token is refused without a store read and every refusal is the same `auth.token_invalid`. Time follows the sessions (monotonic
  within a run, stored wall-clock times after a restart), with one difference: a token whose stored creation time is more than 5 minutes ahead
  of the clock is **refused and left alone** (nothing is revoked or written) and taken back when the clock is right; creation is refused
  (`auth.clock_not_reliable`) and purging is skipped while the clock is behind a stored time. The last use and its client address are written at most once a minute;
  first use and use from another address (at most once an hour for each token) are events of the `Security` log, with the identifier and name of the token, never the token or its digits.
  Ended and expired rows are removed after 30 days. Credential store migration 5 adds the table. Contract: [swr-auth](../modules/swr-auth.md#api-tokens-api_tokenrs-task-361).

## WebSocket

- The handshake (`GET /api/v1/ws`) requires a valid session cookie and an allowed `Origin`;
  otherwise it is refused with `401`/`403` before the upgrade.
- Each `subscribe` is authorized against the permission of the channel; a refusal answers an
  `error` message with class `not_permitted`.
- A connection whose session ends is closed at once on the session-ended event with close code
  4401 (4402 when the session was renewed by the user's own password change); idle and absolute
  expiry are checked every 60 s. An open connection does not extend the session. Details:
  [websocket-security.md](websocket-security.md#continuous-authorization).

## Implementation state

Task 116 implemented the user model, the credential store, Argon2id hashing with re-hash, the
password policy, sign-in, sign-out, the current-user answer, the change of the own password, the
authentication-active predicate, the sign-in screen and the `Security` log entries. Contract:
[swr-auth](../modules/swr-auth.md), endpoints: [swr-api](../modules/swr-api.md#authentication),
screen: [navigation](../frontend/navigation.md#sign-in-gate).

- **User names** are 3 to 32 ASCII letters, digits, `.`, `-` and `_`, starting with a letter or a
  digit, unique without regard to case; the name keeps the case it was entered with.
- **Use without sign-in.** Authentication is active once an enabled administrator exists. Until
  then nothing is checked and the API is open to every client that can reach the port, from any
  address ([ADR-031](../architecture/decisions/ADR-031-open-network-access-by-default.md): the server
  listens on `network.listenAddress`, `0.0.0.0` by default, with no fallback to loopback). Once it is
  active every request except the public list of [swr-api](../modules/swr-api.md#authentication)
  needs a session, from loopback too.
- **First administrator.** The [first-access flow](#first-access) (task 173): from the station itself
  or with the setup code of the log. `satwebreceiver create-admin --user <name>` also creates one on
  the host, the password read from standard input ([app](../modules/app.md#authentication)). There is
  no default account or password.
- **Sessions** follow the rules above (task 118: expiry, renewal, every invalidation cause, limits,
  purge, the cookie per transport and the session-ended event; contract in
  [swr-auth](../modules/swr-auth.md#sessions-sessionrs-task-118)). The WebSocket connections close
  on the event and on expiry (task 120, [websocket-security.md](websocket-security.md)); request
  rate limiting and sign-in throttling: task 121, [rate-limiting.md](rate-limiting.md).
- **Permissions** (task 117): [authorization.md](authorization.md).
- **Hashing time** with the default parameters (m=19456 KiB, t=2, p=1), one hash or verification,
  release build, ignored tests `measure_the_hash_time_with_the_default_parameters` and
  `hw_measure_the_hash_time_on_a_raspberry_pi_3` of `swr-auth`, three runs each, 2026-11-20:

  | Host | Time | Conditions |
  |---|---|---|
  | Raspberry Pi 3 Model B+ (aarch64, 1 GB) | 195 ms | 61 °C, soft temperature limit active (`throttled=0x80008`): the slow case |
  | Raspberry Pi 4 Model B (aarch64) | 90–93 ms | 45 °C, no throttling |
  | Development computer (Intel Core i7-7700K, Windows 11) | 22 ms | — |

  A sign-in on a Raspberry Pi 3 costs about 0.2 s and 19 MiB per hash, at most 2 at a time: the
  parameters stay at the OWASP minimum on every profile. Raising them is a separate decision.

## Before M4

Milestones M1–M3 had no authentication. The server was reachable on loopback, and on the local
network only with the explicit opt-in of
[ADR-016](../architecture/decisions/ADR-016-lan-access-before-authentication.md), removed by task 116
and replaced by [ADR-031](../architecture/decisions/ADR-031-open-network-access-by-default.md)
([network-security](network-security.md#listening-and-remote-access)).
