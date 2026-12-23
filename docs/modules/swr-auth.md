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
`thiserror` ([dependencies](../development/dependencies.md)). The session bus is `swr_core::EventBus`.

## Exclusive resource

Credentials, sessions and permissions. The credential store (`auth.sqlite`) is opened by `swr-storage`
(`Database::open_credentials`) and read and written only through its repository `swr_storage::credentials`, which only
this crate calls.

## Current state

`Available` since task 116 (authentication); task 117 adds authorization (`permission.rs`), task 118 the session life cycle
(`session.rs`, below); task 173 adds the first-access flow (`setup.rs`), the password reset and the change-required
flag, and the administration resources and screens over this contract. Sign-in throttling (task 121) lives in `swr-api` (`src/rate_limit/throttle.rs`), around the calls to
`Authenticator::sign_in` and `change_password`: a refused attempt never reaches this crate, so no hash is computed.

## Contract

### User model (`user.rs`)

| Item | Rule |
|---|---|
| `User` | `id`, `name` (as entered), `role`, `enabled`, `created_at`, `last_sign_in_at`, `must_change_password` (task 173). Never carries the hash |
| User name | 3 to 32 characters, ASCII letters, digits, `.`, `-`, `_`, starting with a letter or a digit (`validate_user_name`). Compared without case: `name_key` is the ASCII lowercase form, unique in the store |
| `Role` | `viewer`, `operator`, `admin` (`Role::name`, `Role::from_name`). `admin` decides the authentication-active predicate; `Role::permissions()` is the role → permission table |

### Authorization (`permission.rs`, task 117)

| Item | Rule |
|---|---|
| `Permission` | Closed catalog of 30 permissions, `<area>.<action>` (`Permission::ALL`, `name`, `from_name`, `module`). Catalog and meaning: [authorization.md](../security/authorization.md#permissions) |
| `PermissionSet` | Bit set (`contains` is one bit test); `all`, `EMPTY`, `of`, `iter`, `names` (catalog order) |
| `Role::permissions` | The one role → permission table ([authorization.md](../security/authorization.md#roles)); each role has every permission of the lower ones |
| `Subject` | `Unrestricted` (authentication not active: every permission), `Anonymous` (no valid session: none), `User(&Principal)` (the role's), `Token` (an API token, task 361: none; see [API tokens](#api-tokens-api_tokenrs-task-361)) |
| `authorize(subject, permission)` | The single decision function: `Ok`, `AuthError::NotAuthenticated` for an anonymous subject, `AuthError::Forbidden` (`auth.forbidden`, class `not_permitted`) for a user without the permission. No code compares role names |

### API tokens (`api_token.rs`, task 361)

Rules: [ADR-041](../architecture/decisions/ADR-041-public-api.md) decisions 3 and 4, [authentication.md](../security/authentication.md#api-tokens). HTTP is task 362; the administration screen and routes, task 363.

| Item | Rule |
|---|---|
| `ApiToken` | `swrt_` and 64 lowercase hexadecimal digits from the operating system random source; `parse` refuses any other form (case, length, prefix, spaces); `hash()` is the SHA-256 of the whole text; `visible()` the first 8 digits; redacted `Debug`, no `Display`; `looks_like(text)` is the test for `swrt_` that routes outside the external API refuse |
| `Scope`, `ScopeSet` | The closed catalog of 7 scopes of ADR-041 decision 4 (`status:read`, `satellites:read`, `receptions:read`, `products:read`, `products:download`, `quality:read`, `alerts:read`), each mapped to one existing permission (`Scope::permission`). Unknown names are refused (`ScopeSet::from_names` is `None`). **No new permission:** `PermissionSet` stays `u32` at 30 of 32 bits |
| `Subject::Token` | A variant that holds no permission: `authorize` refuses it for every permission. Only `authorize_scope(&ApiPrincipal, Scope)` accepts a token |
| `ApiPrincipal` | `token_id`, `user_id`, `name`, `scopes`, `role` (the owner's **present** role). `allows(scope)` needs the scope and the role's permission; `permissions()` is the permissions behind the usable scopes, always a subset of the role's |
| `TokenEnd` | Causes stored with a revocation: `revoked`, `user_disabled`, `user_deleted`, `password_reset`, `password_changed` |
| `TokenEvent` | `Created`, `Revoked` (with the cause), `Expired` (once for each run), `FirstUsed`, `NewAddress` (at most once an hour for each token), on `Authenticator::token_events()`; they carry the identifier, name and owner, never the token or its digits |

| Operation of `Authenticator` | Behaviour |
|---|---|
| `create_api_token(owner, password, NewToken { name, scopes, expires_in_days })` | Name 1 to 64 characters without a control character, at least one known scope, expiry 1 to 365 days (90 by default), else `auth.invalid_request` naming `name`, `scopes` or `expiresInDays`. The current password of the owner is verified on the hash pool (`auth.current_password_incorrect`; throttling is the caller's). 10 live tokens for each user and 50 in all (`auth.token_limit`); a refusal writes nothing. Returns the token **once** with its listing |
| `verify_api_token(text, client_address)` | `ApiPrincipal`, or `auth.token_invalid` for a malformed, unknown, expired or revoked token, with the same work and answer. An unknown token never reads the store after the first use |
| `api_token_standing(token_id)` | The `ApiPrincipal` of an open token with the present role of its owner, or `None` once it was revoked (owner disabled or deleted, password reset), expired or unknown. Memory only: it records no use and publishes nothing. For a connection that outlives its request, the event stream of the external API (task 365) |
| `list_api_tokens(owner)` | `TokenInfo` newest first: owner, name, visible prefix, scopes, times, last use and address, state (`Active`, `Expired`, `Revoked(cause)`); never a token or a hash |
| `revoke_api_token(id)`, `revoke_api_tokens_of(user, cause)` | One token (`auth.token_not_found` when not live) or all of a user |
| `purge_api_tokens()` | Reports expiries and removes rows revoked or expired for 30 days; `purge()` runs it and `PurgeReport` carries `tokens_expired` and `tokens_removed` |
| `set_enabled(false)`, `delete_user`, `reset_password`, `set_role` | Disabling, removal and an administrator's reset revoke the tokens of the user for good (`user_disabled`, `user_deleted`, `password_reset`); a role change is read at the next verification; a change of the own password keeps them |

Time: monotonic within a run; stored times after a restart; a stored creation time more than 5 minutes ahead of the clock makes the token refused **without writing anything** until the clock is right.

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

### Sessions (`session.rs`, task 118)

Rules and their reasons: [authentication.md](../security/authentication.md#sessions).

| Item | Rule |
|---|---|
| `SessionPolicy` | `idle`, `lifetime`, `max_per_user`; `DEFAULT` (8 h, 7 days, 16) and `from_config(&swr_config::Security)` |
| `Clock` | `wall()` and `monotonic()`; `SystemClock` in production, an injected clock in tests (`AuthOptions::clock`) |
| `EndCause` | `sign_out`, `sign_out_everywhere`, `password_changed`, `renewed`, `user_disabled`, `user_deleted`, `role_changed`, `revoked`, `limit`, `idle_timeout`, `lifetime` (`name`, `from_name`, `is_expiry`); stored with the revoked session |
| `SecurityEvent` | `SignInFailed { client, user }` (published by `sign_in`; `user` only when the account exists) and `Lockout { client }` (reported by the throttle of `swr-api` through `report_lockout`, once per address and minute), on `Authenticator::security_events()`. No password, token, hash or typed name of an unknown account (task 314, AUTH-6). Consumer: the alerts ([app.md](app.md#alerts)) |
| `SessionEnded` | `{ session_id, user_id, cause }`, published once per ended session on `Authenticator::session_events()` (an `EventBus`; subscribe with a bounded queue). Consumers: the `app` log, task 120 (WebSocket) |
| `SessionCheck` | Answer of `validate`: `Valid(Principal)`, `Missing`, `Expired(cause)`, `Revoked(cause)` |
| `ClientInfo` | Client address and user-agent summary (printable ASCII, at most 128 bytes) recorded at sign-in |
| `SessionInfo` | A listed session: `id`, `user_id`, `created_at`, `last_used_at`, `expires_at`, `client_address`, `user_agent`, `ended: Option<EndCause>`. Never the token or its hash |

**In memory.** The live sessions are kept in a map bounded by the store bound (1 024, the longest idle dropped when full),
the source of their monotonic ages; the store is read only for a token not in the map (after a restart). A revocation
removes the session from the map before it returns, and an epoch counter makes a concurrent store read retry, so a revoked
session is never put back. Last activity is written to the store at most once per 60 s per session.

### Service (`Authenticator`, `service.rs`)

Created by the composition root with `Authenticator::start_with_options(database, AuthOptions { params, workers, queue,
sessions, clock }, threads)` (`start(database, params, threads)` uses the defaults; both make the dummy hash, so call them
at start-up, outside the runtime). Cheap to clone. Every hash and verification runs on the `HashPool`: 2 `Service`
threads (`swr-auth-hash-N`) fed by a queue of 8; a full queue answers `auth.busy` at once, so neither the runtime, nor an
acquisition or signal thread, ever hashes, and sign-in attempts cannot take unbounded memory.

| Operation | Behaviour |
|---|---|
| `is_active()` / `refresh()` | The authentication-active predicate: at least one enabled `admin` exists. `refresh` reads it from the store; every change made through the service refreshes it |
| `sign_in(name, password)` | Bounds first (`check_sign_in_input`: user name 1–64 characters, password 1–128 characters / 512 bytes, else `auth.invalid_request` naming the fields, before any lookup or hashing). Then one verification on the pool — against the stored hash, or a dummy hash of a random password with the current parameters for an unknown user — so unknown user, wrong password and disabled user all give `SignInFailed` after the same work. On success: re-hash with the current parameters when `needs_rehash`, record the sign-in time, store a new session (new token every time) |
| `sign_in(name, password, client)` | As above; the new session records `client` and may end the oldest of the user (`limit`) |
| `validate(token)` | `SessionCheck`: a live session gets its activity recorded; an expired one is revoked and reported at once |
| `session(token)` | The `Principal` (`session_id`, `user_id`, `name`, `role`, `must_change_password`) of a valid session; `None` otherwise |
| `sign_out(token)`, `end_token(token, cause)` | Ends the session (cause `sign_out` or the one given); returns its user when it was live |
| `sign_out_everywhere(token)` | Ends every session of the user, this one included; returns the user and the count |
| `change_password(token, current, new, client)` | Needs a valid session and the current password; the new one follows the policy. Stores the new hash, ends every session of the user (others `password_changed`, this one `renewed`) and returns a `SignedIn` with a new token |
| `list_sessions(user)`, `revoke_session(id)`, `revoke_user_sessions(user)` | The administration contract (task 173): sessions newest first, ended ones until purged; revoke one (`auth.session_not_found` when not live) or all of a user (`revoked`) |
| `purge()` | Ends the expired sessions nobody used since (monotonic ages for those in memory, stored times for the others) and removes every ended row; also purges the API tokens; returns `PurgeReport { expired, removed, tokens_expired, tokens_removed }` |
| `policy()`, `session_events()` | The expiry policy; the session bus |
| `expire_due()`, `is_live(session_id)` | Task 120: ends the sessions in memory whose idle or absolute age has passed (published like any end; no store read, no activity recorded), so the WebSocket watch can run it every minute; whether a session is live in memory and not expired |
| `create_user(name, role, password)` | Name form, policy, hash, store (`auth.user_exists` for a name taken, without case). `create_user_with(…, must_change_password)` also sets the change-required flag (the administration screen's default) |
| `reset_password(id, password)` | An administrator's reset (task 173): policy against the user's name, hash, store with `must_change_password` set, every session of the user ends (`password_changed`). `change_password` clears the flag |
| `revoke_all_sessions_except(keep)` | Revokes every live session but `keep` (cause `revoked`); returns how many |
| `setup_open()`, `issue_setup_code()`, `complete_setup(SetupRequest, client)` | First access (task 173, [setup.rs](#first-access-setuprs-task-173)) |
| `set_enabled(id, enabled)`, `set_role(id, role)`, `delete_user(id)` | Disabling, a role change or removal ends every session of the user (`user_disabled`, `role_changed`, `user_deleted`). The last enabled administrator cannot be disabled, demoted or removed (`auth.last_administrator`) |
| `list_users()` | Every user, by name, without hashes |
| `shutdown(deadline)` | Stops the hashing threads; the store is closed by its owner |

No error carries a password, a token or a hash. `SignInFailed { known_user }` names the stored user only for the
security log of the API; its code, class and message are the same in every case.

### First access (`setup.rs`, task 173)

Rules: [authentication.md](../security/authentication.md#first-access). `issue_setup_code()` returns a `SetupCode`
(redacted `Debug`, no `Display`; `expose()` is the only copy of the text, `valid_for()` its validity) only while no
administrator exists **and** no usable code exists; the gate keeps the SHA-256 and the expiry (monotonic clock of the
injected `Clock`) in memory, never the text. `complete_setup(SetupRequest { user_name, password, code, local }, client)`
re-reads the predicate (`SetupClosed` when an administrator exists), allows one request at a time (`Busy`), checks the code
unless `local` (`SetupCodeInvalid`: missing, wrong, expired or withdrawn after 5 wrong guesses; compared as hashes in
constant time, input of at most 64 characters, case, spaces and `-` ignored), creates the `admin` user with the usual
rules, uses the code up and returns a `SignedIn`. `local` is decided by the caller (`swr-api`: loopback peer, no forwarding
header); this crate trusts it.

### Credential store (`swr_storage::credentials`, migration set of `auth.sqlite`)

Separate file `auth.sqlite` beside the metadata file, created owner-only (`0600` on Unix; on Windows it takes the access
rules of the data directory, [hardening](../security/hardening.md#file-permissions)), with its own migrations
(`CREDENTIAL_MIGRATIONS`, `src/db/credential_migrations/sqlite/`). Version 1: `users` (`name`, unique `name_key`, `role`,
`enabled`, `password_hash`, times) and the bookkeeping tables of every store. Version 2 (task 118) replaces `sessions`:
`id` (autoincrement, never reused), unique `token_hash`, `user_id`, `created_at`, `last_used_at`, `client_address`,
`user_agent`, `revoked_at`, `revoke_cause`; the sessions of version 1 are dropped (their users sign in again). Repository:
`create_session(NewSession, max_per_user)` (revokes the oldest live sessions of the user beyond the bound, removes ended
rows then the oldest live ones beyond 1 024, and reports both), `session_by_token_hash`, `list_sessions`, `touch_session`,
`revoke_sessions`, `revoke_sessions_of`, `purge_sessions`, `set_role`. Version 3 (task 173) adds `users.must_change_password`
(`set_password(id, hash, must_change)` sets hash and flag; `set_password_hash` leaves the flag, for a re-hash). Version 4 (task 318) adds
`secrets` (`name`, `value`, `updated_at`; repository `swr_storage::secrets`): the secrets of outbound services, today
`alerts.webhook`. `SecretStore` of this crate is the only way to them (`set`, `get` into a redacted type, `is_set`, `remove`; at most
1 024 visible ASCII characters). They are kept as written, since they must be sent, so the protection is the owner-only
file. Version 5 (task 361) adds `api_tokens` (`id`, `user_id`, `name`, unique `token_hash`, `prefix`, `scopes`, `created_at`, `expires_at`, `last_used_at`, `last_used_address`, `revoked_at`, `revoke_cause`; repository `swr_storage::credentials::api_tokens`; the hash is the only form of the token, and removing a user removes its tokens). Bounds: 256 users, 1 024 sessions, 1 024 token rows (ended ones go first). A server backend (PostgreSQL, MariaDB) is `Not Implemented` like the metadata store: authentication is then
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
| `auth.session_not_found` | `not_found` | No live session with this identifier (task 118) |
| `auth.last_administrator` | `conflict` | The operation would leave no enabled administrator |
| `auth.password_change_required` | `not_permitted` | The user must choose a new password first (task 173); sent by `swr-api` for every other request |
| `auth.setup_required` | `conflict` | No administrator exists: create the first one through the first-access flow |
| `auth.setup_closed` | `conflict` | The first-access flow is over (an administrator exists) |
| `auth.setup_code_invalid` | `not_permitted` | The setup code is missing, wrong, expired or used up |
| `auth.token_invalid` | `not_authenticated` | The API token is malformed, unknown, expired or revoked (one answer for all, task 361) |
| `auth.token_not_accepted` | `not_permitted` | An API token was sent to a route outside the external API, valid or not, also beside a session (task 362) |
| `auth.scope_missing` | `not_permitted` | The token lacks the scope of the route, or its owner's role lost the permission behind it |
| `auth.token_limit` | `conflict` | 10 live tokens for the owner or 50 in all |
| `auth.token_not_found` | `not_found` | No live token with this identifier |
| `auth.clock_not_reliable` | `temporarily_unavailable` | A stored time is ahead of the clock; no token is created until the clock is right |
| `auth.busy` | `temporarily_unavailable` | The hashing queue is full, or a first-access request is running |
| `auth.unavailable` | `temporarily_unavailable` | The credential store cannot be used |
| `auth.failed` | `internal` | Random source, hashing library or store failure |

`auth.not_implemented` (before task 116) is retired and not reused.

## Consumers

- `swr-api`: the authentication resources, the session check of every request and the cookie per transport
  ([swr-api.md](swr-api.md#authentication)); the security log entries of the requests.
- `app`: opens the store, starts the service with the `security` policy, reads the predicate for the listen address,
  logs every `SessionEnded`, runs the purge, and the `create-admin` command ([app.md](app.md#authentication)).
- Task 120 (WebSocket) subscribes to `session_events()` and calls `expire_due()` every 60 s while connections hold a session; task 173 uses the list and revoke contract, the setup gate and the reset ([swr-api.md](swr-api.md#administration-task-173)).

## Tests

`cargo test -p swr-auth` (79, plus 2 ignored measurements). Task 361, with the injected clock: the life cycle of an API token (create once, verify, list without token or hash, expiry at its boundary and reported once, purge after 30 days), input and password checks, the limits (10 and 50, a revoked token frees a place), permissions as scopes and the present role (demotion, promotion, `Subject::Token` refused everywhere), disabling, removal and reset revoking for good, revocation of one and of all, malformed/truncated/unknown tokens alike and without a store read, the token in no table, log event or debug output, restart, wall-clock jumps within a run, a clock behind the stored times (refused and written nothing, then recovered; far ahead at start), last-use writes once a minute and the new-address event once an hour. Task 173: the setup code (format, randomness, case and spacing, expiry at its boundary, withdrawn after five wrong guesses, never in the store file or debug output), setup from the machine and with the code, single use and the closed flow, the reset with its forced change and effect on sessions, the creation flag, the revocation of every other session. Task 118, with an injected clock: inactivity and absolute
expiry at their boundaries (activity extends only the idle window), the bounded activity writes, every invalidation cause
ending exactly its sessions and publishing them once, the per-user bound, restart with the stored ages, wall-clock jumps
forward and backward within a run and the fail-safe rule after a backward jump, the purge, the list without token or hash,
the cause names and the user-agent summary. Task 116: policy, user names, hashing (verify, distinct salts, stored
parameters, re-hash on raised parameters), redacted debug output, token form and hash, the hashing pool (refuses at once
when full, stops), the service (predicate, identical failures for unknown, wrong and disabled, bounds checked before any
hashing, re-hash at sign-in, sign-out seen by another service over the same store, new token per sign-in, password change
and its effect on sessions, user creation rules, no password or token in debug output or in the store file, comparable time
for unknown and known users with the real parameters). `cargo test -p swr-storage credentials` (13; 5 of them are task 361's: the token store, its limits, removal with the owner, the row bound, and the migration from version 4 keeping users and sessions): separate owner-only
file, user operations, session creation, lookup, activity, revocation and purge, the per-user bound and the total bound
(ended rows first), refused texts. Ignored: `measure_the_hash_time_with_the_default_parameters` (run with
`--release --ignored --nocapture` on the target) and `hw_measure_the_hash_time_on_a_raspberry_pi_3` (requires real
hardware).
