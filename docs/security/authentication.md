# Authentication and authorization

Initial version: the decisions the API design depends on. Implemented in milestone M4 (tasks 116–118,
120, 173); those tasks complete this page. Controls: [baseline](baseline.md#sessions-and-credentials).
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

## Before M4

Milestones M1–M3 have no authentication. The server is reachable on loopback, and on the local
network only with the explicit opt-in of
[ADR-016](../architecture/decisions/ADR-016-lan-access-before-authentication.md)
([network-security](network-security.md#listening-and-remote-access)); endpoints are designed with
their future permission named in the endpoint reference, so M4 adds checks without changing paths.
