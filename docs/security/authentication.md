# Authentication and authorization

Decisions the API design depends on. Implemented in milestone M4 (tasks 116–118, 120, 173); state:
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

1. At start-up, when the credential store has no administrator, the server enters the **setup**
   state and generates a one-time **setup token** (128-bit random, base32).
2. The token is written to `setup-token` in the data directory (owner-only permissions) and printed
   on the console. It is never written to the log.
3. The first-access screen asks for the token, a user name and a password; the server creates the
   `admin` user, deletes the token file and leaves the setup state.
4. While in setup, every other endpoint except system information answers `401`.

Whoever can read a file on the host can create the administrator; nobody on the network can.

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
- Throttling: after 5 consecutive failures per account or per client address, each attempt waits
  an exponentially growing delay, capped at 15 minutes; reset on success.

## Sessions

- Created on sign-in: a 256-bit token from the operating system CSPRNG, sent in the cookie
  `swr_session` with `HttpOnly`, `SameSite=Strict`, `Path=/` and `Secure` when the request arrived
  over HTTPS. A new token on every sign-in (no fixation).
- The store keeps only the SHA-256 of the token, with user, creation time, last use, client address
  and user agent.
- Expiration: 8 h idle, 7 days absolute (configurable within 15 min–24 h and 1–30 days).
- Invalidation: sign-out; password change (all sessions of the user except the current one); role
  change, disabling or removal of the user (all sessions); administrator action.
- CSRF: `SameSite=Strict`, the `Origin` check and the JSON content-type requirement
  ([network-security](network-security.md)); no separate CSRF token.

## WebSocket

- The handshake (`GET /api/v1/ws`) requires a valid session cookie and an allowed `Origin`;
  otherwise it is refused with `401`/`403` before the upgrade.
- Each `subscribe` is authorized against the permission of the channel; a refusal answers an
  `error` message with class `not_permitted`.
- The server re-validates the session every 60 s and immediately on an invalidation event; a
  connection whose session ended is closed with 1008.

## Implementation state

Task 116 implemented the user model, the credential store, Argon2id hashing with re-hash, the
password policy, sign-in, sign-out, the current-user answer, the change of the own password, the
authentication-active predicate, the sign-in screen and the `Security` log entries. Contract:
[swr-auth](../modules/swr-auth.md), endpoints: [swr-api](../modules/swr-api.md#authentication),
screen: [navigation](../frontend/navigation.md#sign-in-gate).

- **User names** are 3 to 32 ASCII letters, digits, `.`, `-` and `_`, starting with a letter or a
  digit, unique without regard to case; the name keeps the case it was entered with.
- **Local use without sign-in.** Authentication is active once an enabled administrator exists.
  Until then nothing is checked and the server listens on loopback only, whatever
  `network.listenAddress` says; once it is active every request except the public list of
  [swr-api](../modules/swr-api.md#authentication) needs a session, from loopback too.
- **First administrator.** Until the first-access flow above (task 173) exists, the administrator is
  created on the host with `satwebreceiver create-admin --user <name>`, the password read from
  standard input ([app](../modules/app.md#authentication)). Only someone with a shell on the host can
  do it; there is no default account or password.
- **Sessions** follow the rules above for the token, its hash, the cookie and the invalidation on
  sign-out, password change, disabling and removal. Expiry, the client address and user agent of a
  session and the 60 s re-validation of the WebSocket are task 118; throttling is task 121.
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
([network-security](network-security.md#listening-and-remote-access)).
