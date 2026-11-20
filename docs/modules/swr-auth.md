# swr-auth

Authentication and Authorization (`crates/swr-auth`), layer 4 ([modules.md](../architecture/modules.md)).
Decisions: [authentication.md](../security/authentication.md); storage:
[ADR-015](../architecture/decisions/ADR-015-credential-storage.md).

## Purpose

Users, password hashing, sessions and, from task 117, permissions. Conceptual contract in
[modules.md](../architecture/modules.md).

## Layer and allowed dependencies

Layer 4. May depend on: `swr-core`, `swr-config`, `swr-storage`. The rule is enforced by the manifest and by the test
`crates/app/tests/dependency_direction.rs`. External crates: `argon2`, `getrandom`, `sha2`, `async-channel`,
`thiserror` ([dependencies](../development/dependencies.md)).

## Exclusive resource

Credentials, sessions and permissions. The credential store (`auth.sqlite`) is opened by `swr-storage`
(`Database::open_credentials`) and read and written only through its repository `swr_storage::credentials`, which only
this crate calls.

## Current state

`Available` since task 116 (authentication); task 117 adds authorization (`permission.rs`, below). Not yet: the complete session
life cycle — expiry, renewal, revocation lists, client address and user agent of a session (task 118), sign-in throttling
(task 121), the first-access flow with a setup token and the administration screens (task 173).

## Contract

### User model (`user.rs`)

| Item | Rule |
|---|---|
| `User` | `id`, `name` (as entered), `role`, `enabled`, `created_at`, `last_sign_in_at`. Never carries the hash |
| User name | 3 to 32 characters, ASCII letters, digits, `.`, `-`, `_`, starting with a letter or a digit (`validate_user_name`). Compared without case: `name_key` is the ASCII lowercase form, unique in the store |
| `Role` | `viewer`, `operator`, `admin` (`Role::name`, `Role::from_name`). `admin` decides the authentication-active predicate; `Role::permissions()` is the role → permission table |

### Authorization (`permission.rs`, task 117)

| Item | Rule |
|---|---|
| `Permission` | Closed catalog of 27 permissions, `<area>.<action>` (`Permission::ALL`, `name`, `from_name`, `module`). Catalog and meaning: [authorization.md](../security/authorization.md#permissions) |
| `PermissionSet` | Bit set (`contains` is one bit test); `all`, `EMPTY`, `of`, `iter`, `names` (catalog order) |
| `Role::permissions` | The one role → permission table ([authorization.md](../security/authorization.md#roles)); each role has every permission of the lower ones |
| `Subject` | `Unrestricted` (authentication not active: every permission), `Anonymous` (no valid session: none), `User(&Principal)` (the role's) |
| `authorize(subject, permission)` | The single decision function: `Ok`, `AuthError::NotAuthenticated` for an anonymous subject, `AuthError::Forbidden` (`auth.forbidden`, class `not_permitted`) for a user without the permission. No code compares role names |

### Passwords (`password.rs`)

| Item | Rule |
|---|---|
| `Password` | The password in memory. `Debug` prints `[redacted]`; no `Display`; its bytes are overwritten on drop (best effort) |
| Policy (`check_policy`) | 12 to 128 characters (Unicode scalar values) and at most 512 bytes; any character; no composition rule; not equal to the user name, compared without case. Never truncated |
| `HashParams` | Argon2id parameters of new hashes. `DEFAULT`: 19 456 KiB, 2 iterations, 1 lane |
| `hash_password` | Argon2id v19 with a random 16-byte salt from the operating system; returns the PHC string (`$argon2id$v=19$m=…,t=…,p=…$salt$hash`) |
| `verify_password` | Verifies with the parameters stored in the hash; a text that is not a valid hash never matches |
| `needs_rehash` | True when the stored algorithm, version or parameters differ from the current ones |

### Session tokens (`token.rs`)

`SessionToken`: 32 bytes from `getrandom`, carried as 64 lowercase hexadecimal digits; `Debug` redacted. `parse`
accepts only that form; `hash` is the SHA-256 in hexadecimal, the only form stored.

### Service (`Authenticator`, `service.rs`)

Created by the composition root with `Authenticator::start(database, params, threads)` (makes the dummy hash, so call it
at start-up, outside the runtime). Cheap to clone. Every hash and verification runs on the `HashPool`: 2 `Service`
threads (`swr-auth-hash-N`) fed by a queue of 8; a full queue answers `auth.busy` at once, so neither the runtime, nor an
acquisition or signal thread, ever hashes, and sign-in attempts cannot take unbounded memory.

| Operation | Behaviour |
|---|---|
| `is_active()` / `refresh()` | The authentication-active predicate: at least one enabled `admin` exists. `refresh` reads it from the store; every change made through the service refreshes it |
| `sign_in(name, password)` | Bounds first (`check_sign_in_input`: user name 1–64 characters, password 1–128 characters / 512 bytes, else `auth.invalid_request` naming the fields, before any lookup or hashing). Then one verification on the pool — against the stored hash, or a dummy hash of a random password with the current parameters for an unknown user — so unknown user, wrong password and disabled user all give `SignInFailed` after the same work. On success: re-hash with the current parameters when `needs_rehash`, record the sign-in time, store a new session (new token every time) |
| `session(token)` | The `Principal` (`user_id`, `name`, `role`) of a valid session; `None` for an unknown token or a disabled or removed user. Sessions already checked are kept in a bounded in-memory map (1 024; emptied when full, and per user on every change) |
| `sign_out(token)` | Removes the session from the store and the map; returns its user |
| `change_password(token, current, new)` | Needs a valid session and the current password; the new one follows the policy. Stores the new hash and ends the other sessions of the user (this one stays) |
| `create_user(name, role, password)` | Name form, policy, hash, store (`auth.user_exists` for a name taken, without case) |
| `set_enabled(id, enabled)`, `delete_user(id)` | Disabling or removing ends the sessions of the user. The last enabled administrator cannot be disabled or removed (`auth.last_administrator`) |
| `list_users()` | Every user, by name, without hashes |
| `shutdown(deadline)` | Stops the hashing threads; the store is closed by its owner |

No error carries a password, a token or a hash. `SignInFailed { known_user }` names the stored user only for the
security log of the API; its code, class and message are the same in every case.

### Credential store (`swr_storage::credentials`, migration set of `auth.sqlite`)

Separate file `auth.sqlite` beside the metadata file, created owner-only (`0600` on Unix; on Windows it takes the access
rules of the data directory, [hardening](../security/hardening.md#file-permissions)), with its own migrations
(`CREDENTIAL_MIGRATIONS`, `src/db/credential_migrations/sqlite/`). Version 1: `users` (`name`, unique `name_key`, `role`,
`enabled`, `password_hash`, times), `sessions` (`token_hash` primary key, `user_id`, `created_at`, `last_used_at`), and
the bookkeeping tables of every store. Bounds: 256 users, 1 024 sessions (the oldest is removed when a new one would
exceed it). A server backend (PostgreSQL, MariaDB) is `Not Implemented` like the metadata store: authentication is then
not active. The credential store is not part of the metadata snapshot; backup (task 030) excludes it by default.

## Errors

Error type `AuthError` (`src/error.rs`), convertible into `swr_core::Error` (field problems become `fields`).

| Code | Class | Meaning |
|---|---|---|
| `auth.invalid_request` | `invalid_input` | An input is empty or over its bound (`fields`: `auth.required`, `auth.too_long`) |
| `auth.sign_in_failed` | `not_authenticated` | The user name or password is not correct (also: unknown or disabled user) |
| `auth.not_authenticated` | `not_authenticated` | No valid session |
| `auth.current_password_incorrect` | `invalid_input` | The current password given to change it is wrong (field `currentPassword`) |
| `auth.password_policy` | `invalid_input` | The new password breaks the policy (field code `auth.password_too_short`, `auth.password_too_long` or `auth.password_same_as_user_name`) |
| `auth.invalid_user_name` | `invalid_input` | The user name does not have the allowed form |
| `auth.user_exists` | `conflict` | A user with this name exists |
| `auth.user_not_found` | `not_found` | No such user |
| `auth.last_administrator` | `conflict` | The operation would leave no enabled administrator |
| `auth.busy` | `temporarily_unavailable` | The hashing queue is full |
| `auth.unavailable` | `temporarily_unavailable` | The credential store cannot be used |
| `auth.failed` | `internal` | Random source, hashing library or store failure |

`auth.not_implemented` (before task 116) is retired and not reused.

## Consumers

- `swr-api`: the authentication resources and the session check of every request
  ([swr-api.md](swr-api.md#authentication)); the security log entries.
- `app`: opens the store, starts the service, reads the predicate for the listen address, and the `create-admin`
  command ([app.md](app.md#authentication)).

## Tests

`cargo test -p swr-auth` (25, plus 2 ignored measurements): policy, user names, hashing (verify, distinct salts, stored
parameters, re-hash on raised parameters), redacted debug output, token form and hash, the hashing pool (refuses at once
when full, stops), the service (predicate, identical failures for unknown, wrong and disabled, bounds checked before any
hashing, re-hash at sign-in, sign-out seen by another service over the same store, new token per sign-in, password change
and its effect on sessions, user creation rules, no password or token in debug output or in the store file, comparable time
for unknown and known users with the real parameters). `cargo test -p swr-storage credentials` (5): separate owner-only
file, user and session operations, bounds. Ignored: `measure_the_hash_time_with_the_default_parameters` (run with
`--release --ignored --nocapture` on the target) and `hw_measure_the_hash_time_on_a_raspberry_pi_3` (requires real
hardware).
