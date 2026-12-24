# Security baseline

Controls that are mandatory for the project. Each control has an identifier, used by the
[threat model](threat-model.md), and the milestone from which it is **required**: the first task in
that milestone touching the area implements it, and later tasks may not regress it. Phase 12
(milestones M4 and M8) deepens the controls; it does not introduce them.

| Required from | Meaning |
|---|---|
| M1 | Phases 1 and 2: the first server, configuration, logs and frontend (tasks 011–034) |
| M1-decoder | First task that parses data from the air or from an uploaded file |
| M4 | Authentication, authorization, sessions, REST/WebSocket security, network hardening (tasks 116–124, 173) |
| M8 | Security tests and remaining hardening (task 125 onward) |
| M10 | Packaging and installation (tasks 139–140) |

## Network

| ID | Control | Required from |
|---|---|---|
| NET-1 | The default configuration listens on every interface (`0.0.0.0`) so a headless station is reachable on the local network ([ADR-031](../architecture/decisions/ADR-031-open-network-access-by-default.md)); it was loopback only until 2026-11-20 | M1, changed by ADR-031 |
| NET-2 | Retired by [ADR-031](../architecture/decisions/ADR-031-open-network-access-by-default.md): the configured listen address is always used; the loopback fallback while no administrator exists was removed. Before M4 the opt-in of [ADR-016](../architecture/decisions/ADR-016-lan-access-before-authentication.md) applied | M1 (opt-in), M4 (task 116), ADR-031 |
| NET-8 | Retired by task 116 together with `network.allowUnauthenticatedRemote` and `network.allowedClientNetworks` (it covered the opt-in of ADR-016: client network list, `Warning` state) | M1 until task 116 |
| NET-3 | `Host` header allow-list on every request (DNS rebinding protection) | M1 |
| NET-4 | No CORS: no `Access-Control-Allow-*` headers; state-changing requests and the WebSocket handshake require an `Origin` from the allow-list | M1 |
| NET-5 | Security headers on every response ([network-security](network-security.md#security-headers)) | M1 |
| NET-6 | HTTPS: native TLS with an operator-provided or a generated certificate, or a reverse proxy that terminates it; a station asked for HTTPS that cannot serve it does not start (no fallback to plain HTTP); HSTS only over HTTPS and never with the generated certificate; secure session cookie and `https` `Origin` over HTTPS ([network-security](network-security.md#native-https)) | M4 (task 124) |
| NET-10 | Forwarding headers (client address, scheme, host) are read only from the proxies in `network.trustedProxies`, the client address from the right of the chain; a proxy that is not trusted cannot make a request look local or secure ([network-security](network-security.md#reverse-proxy)) | M4 (task 124) |
| NET-7 | No administrative interface or endpoint is exposed without authentication | M4 |
| NET-9 | Outbound requests only to addresses the operator wrote in the configuration, off by default, bounded in number, size and time, carrying nothing about the station ([network-security](network-security.md#outbound-requests-task-110), [ADR-030](../architecture/decisions/ADR-030-orbital-data-sources-and-outbound-requests.md)); extended to the TCP connections of the remote SDR sources, only to the hosts and ports of `sdr.remoteSources` ([ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md), tasks 279–284) and to the alert channels, only to the address of `alerts.channels`, inside addresses refused unless allowed ([ADR-039](../architecture/decisions/ADR-039-alert-subsystem.md), task 318); and to the webhook hooks, under the same policy, each secret sent only to the origin it was set for ([ADR-040](../architecture/decisions/ADR-040-export-and-integration-hooks.md), from task 356) | M7 (task 110) |

## REST API

| ID | Control | Required from |
|---|---|---|
| API-1 | Validation of all inputs, with explicit types and limits | M1 |
| API-2 | Authentication and authorization on all endpoints, except the strictly public and documented ones | M4 |
| API-3 | Request body size limit (64 KiB default) and request timeouts | M1 |
| API-4 | Request rate limiting; sign-in throttling per account and per client address ([rate-limiting](rate-limiting.md)) | M4 |
| API-5 | Errors return a safe message with no internal details; the detail goes to the log | M1 |
| API-6 | Request bodies require `application/json` (forces a CORS preflight for cross-site requests). Exception: the two backup upload paths (task 030), whose handler accepts only the backup type or `application/octet-stream` (still not a CORS-simple type, so the preflight stays) and its own size limit ([swr-api.md](../modules/swr-api.md#backups)) | M1 |
| API-7 | The external API (`/api/external/`) is read only, accepts only a token, ignores cookies and sends no CORS header; its answers have types of their own built from an allow-list, without station location, serial numbers, client addresses, user names, paths or alert subjects ([ADR-041](../architecture/decisions/ADR-041-public-api.md) decisions 1, 2 and 5) | Tasks 362 (token only, `GET` only, no CORS, cookie ignored: in the code) and 364 |
| API-8 | Each token has its own rate limit and a limit of event streams, below the limits of the address; refused tokens are counted by address without reading the store; bounded event memory, and a stream ends with its token ([ADR-041](../architecture/decisions/ADR-041-public-api.md) decisions 6 and 7) | Tasks 362 (limits of a token and refused tokens by address: in the code) and 365 |
| API-9 | The data of one user (the interface preferences, task 407) is read and written only through the session of that user: the request carries no user identifier, an administrator reads only their own, the row belongs to the user by identifier and creation time, it is deleted with the user, and the document is validated against a schema, bounded at 48 KiB and holds no secret ([swr-api.md](../modules/swr-api.md#interface-preferences-task-407)) | M12 |

## Sessions and credentials

| ID | Control | Required from |
|---|---|---|
| AUTH-1 | Passwords stored only as Argon2id hashes ([authentication](authentication.md#passwords)) | M4 |
| AUTH-2 | Credentials in a dedicated store with owner-only permissions, never in `satwebreceiver.json`, the repository or logs ([ADR-015](../architecture/decisions/ADR-015-credential-storage.md)) | M1 (nothing secret in JSON or logs), M4 (store) |
| AUTH-3 | Sessions: random 256-bit token, stored hashed, `HttpOnly` + `SameSite=Strict` cookie (`Secure` over HTTPS), idle and absolute expiration, invalidation on sign-out and on password or role change | M4 |
| AUTH-4 | First access requires a one-time setup token available only to whoever controls the host | M4 |
| AUTH-5 | WebSocket: session validated at the handshake and periodically; authorization per channel at subscription | M4 |
| AUTH-6 | Security events (sign-in, failure, lockout, user and role changes) logged without secrets | M4 |
| AUTH-7 | API tokens: 256 random bits with a recognizable prefix, stored hashed, shown once, sent only in `Authorization`, always expiring (at most 365 days), created only by an administrator who gives the password again, revoked with the owner; creation, revocation, first use, use from a new address and refusals are logged without the token, and the logs and the diagnostic bundle redact its form ([ADR-041](../architecture/decisions/ADR-041-public-api.md) decisions 3 and 7) | Tasks 361 to 363 (the audit and the redaction of the form `swrt_…` in the log layer and the bundle: task 362) |
| AUTH-8 | A token never holds a permission: only read scopes from a closed catalog, each also needing its permission in the present role of the owner; every route outside `/api/external/` refuses it ([ADR-041](../architecture/decisions/ADR-041-public-api.md) decisions 4 and 5) | Tasks 361 and 362 (in the code: `auth.token_not_accepted` outside the prefix) |

## WebSocket

| ID | Control | Required from |
|---|---|---|
| WS-1 | Message validation and size limit (16 KiB) | M1 |
| WS-2 | Connection limit, subscription limit and bounded outgoing queue per client ([api-conventions](../architecture/api-conventions.md#limits-and-closing)) | M1 |
| WS-3 | Repeated invalid messages close the connection (1008) | M1 |
| WS-4 | Connection limits per user and per client address; incoming message rate limit; a connection closes when its session ends (4401) ([websocket-security](websocket-security.md)) | M4 |
| WS-5 | Closed message set: an unknown type or field is refused and counted as a violation | M4 |

## Files, commands and untrusted data

| ID | Control | Required from |
|---|---|---|
| FILE-1 | Path traversal protection: every external path is normalized and confined to the configured data directories, through the single helper `swr_core::confine` that never follows a symbolic link ([file-protection](file-protection.md)) | M1, M8 (task 122) |
| FILE-2 | No shell commands built with external data; no external process is started with operator input | M1 |
| FILE-3 | Uploaded files (backup restore, IQ import, **image tables**) are validated for type, size and content before use. Backup restore (task 030): declared and detected type, size while receiving, entry count and inflated size, entry names against an allow-list (never a path from the archive), checksums, versions, the configuration through its validation gate and the database restored into a private staging file and integrity-checked, all before anything is applied; the apply is transactional with a safety backup and rollback ([backup.md](../operations/backup.md#validation-chain)). Image tables (task 103): at most 64 KiB, UTF-8 text or a non-interlaced PNG strip of at most 512 pixels (dimensions and decompressed size checked before any allocation), every value range-checked and every count of entries bounded; what is stored is the canonical text the parser produced, never the uploaded bytes, as one small JSON file in `<data>/image-tables/` named by an identifier of lowercase letters, digits and `-` (never a name from the client); a name already taken is refused and nothing is overwritten | First upload task |
| FILE-4 | Data from the air is untrusted: parsers validate every size and limit, never panic, and are fuzz targets | M1-decoder |
| FILE-5 | Reference data and recordings are verified against their SHA-256 before use ([reference-data](../development/reference-data.md#large-files)) | M1 |
| FILE-6 | Files written outside the data directory go only below an export root an administrator configured, which must exist and may not overlap the directories of the application; names are built by the code from sanitized parts with an extension from a closed list, no link is followed, nothing is overwritten or deleted; a text cell of a CSV cannot be a spreadsheet formula ([ADR-040](../architecture/decisions/ADR-040-export-and-integration-hooks.md) decisions 2 and 4) | Tasks 351 (CSV) and 354 (roots) |
| FILE-7 | **Not created: refused by the owner on 2026-12-23** ([ADR-040](../architecture/decisions/ADR-040-export-and-integration-hooks.md) decision 8). No local command hook exists; FILE-2 applies as written. The identifier stays reserved so it is not reused | — |
| FILE-8 | The pre-migration database backups (task 404) are written by the code to `backups/` beside each database, folder `0750` and files `0600` on Linux, with names built from the file name, the schema versions and a UTC time stamp; they hold what the database already holds, are verified before the migration and pruned to the newest few ([backup.md](../operations/backup.md#rollback-after-an-update-schema-backups)) | Task 404 |
| FILE-9 | The metrics history files (task 406) are written by the code to `metrics/` in the data directory, folder `0750` and files `0640` on Linux, with names built only from a UTC date (`YYYYMMDD.swm`); they hold measurement values and series names, no secret, personal data or file path; each frame is checked by a CRC-32 on reading and a damaged one ends the reading of its file ([swr-monitor](../modules/swr-monitor.md#metrics-history-task-406)) | Task 406 |

## Operation

| ID | Control | Required from |
|---|---|---|
| OPS-1 | Least privilege: the service never runs as root/Administrator; SDR access through a device permission rule ([hardening](hardening.md)). Thread priorities are best effort and need no privilege: a refused elevation is logged once and the thread runs at normal priority ([../modules/swr-core.md](../modules/swr-core.md#thread-management)) | M1 (refuse root), M10 (service account and rules) |
| OPS-2 | Configuration, credential and key files have owner-only permissions; checked at start-up (audit of the data directory, [file-protection](file-protection.md#start-up-permission-audit)) | M1 (configuration), M4 (credentials), M8 (task 122) |
| OPS-3 | Resource limits: queues, connections, log size and disk usage are bounded | M1 |
| OPS-4 | Logs never contain passwords, tokens, session identifiers or secrets; what the interface reports of its own errors is scrubbed of sensitive values, control characters and URL queries, and every entry read back from a file is redacted again before an export, a bundle or the screen (task 156); the form of an API token (`swrt_` and what follows) is replaced wherever it appears in a message or a value, a request path included (task 362) | M1, M4 |
| OPS-5 | Backups and recovery after failures ([../requirements/backup.md](../requirements/backup.md)) | M4 |
| OPS-6 | Received files are never deleted without an explicit, configured retention policy | M1 |
| OPS-7 | The station location (`antenna.station`) is personal data: never logged above debug level (the `Debug` output of the record only says whether it is registered) and never copied unmasked into a diagnostic bundle ([station record](../modules/swr-config.md#antenna-options-task-107)) | M7 (task 107); the diagnostic bundle of task 156 replaces the record by whether one is registered, and any configuration value under a sensitive name by whether it is set ([swr-api.md](../modules/swr-api.md#logs-task-156)). The phone page (task 259) keeps a detected position in memory only until the operator confirms it, never writes it to the log or to the browser storage, and stores only the calibration offsets in the browser |
| OPS-8 | Exports and hooks yield to reception: low-priority work outside the reception segments, bounded queues that drop and count, a limit of rate and of simultaneous deliveries, time limits, the free-space guard on the destination volume, visible failures; off by default, and a restored backup never switches them on ([ADR-040](../architecture/decisions/ADR-040-export-and-integration-hooks.md) decisions 4 to 6 and 9) | Tasks 351, 354 and 356 |

## Hardware

| ID | Control | Required from |
|---|---|---|
| HW-1 | Bias-T: off on every connect and for every new device; on only by an explicit operator decision (or the choice it stored), checked against the capability the driver declares for the unit; the reported state never claims a measurement that did not happen; switched off on release and shutdown; every change and refusal logged with its origin ([policy](../modules/swr-device.md#bias-t-policy)) | M1 |
| HW-2 | A serial number is shown masked (at most its last four characters) by the API and the interface. The device identifier carries the whole serial because it is the key of the device's configuration entry: it is not shown as a label, and the API stays under the network rules above ([swr-api.md](../modules/swr-api.md#sdr-devices)) | M1 |
| HW-3 | The commands on a device (connect, disconnect, settings) pass the `Origin` check like every change, go only through the device manager (the API never calls a driver), are validated against the capabilities before they reach the unit, never wait longer than the command timeout, and are refused while a running pipeline reads the device; the Bias-T keeps the policy of HW-1 and its changes are logged with the origin `operator` ([swr-api.md](../modules/swr-api.md#sdr-device-control)) | M2 |

## Dependencies

| ID | Control | Required from |
|---|---|---|
| DEP-1 | Automatic audit in CI (`cargo audit`, `cargo deny`, `npm audit`); pinned versions; committed lock files ([ci](../development/ci.md)) | M1 |
| DEP-2 | Evaluation before adoption; no abandoned libraries; controlled updates ([standards](../development/standards.md#dependencies)) | M1 |

## Change rule

Security settings are not modified without a justification recorded in the task. Relaxing a control
on this page, or moving it to a later milestone, requires an ADR.
