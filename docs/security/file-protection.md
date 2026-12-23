# File protection

Audit of every file access path and the rules that close the gaps (task 122; controls FILE-1,
FILE-3, OPS-2). Permission tables: [hardening](hardening.md#file-permissions). Threats: T14, T17,
T18 in the [threat model](threat-model.md).

## The confinement helper

One module decides what a path may be: `swr_core::confine` (`crates/swr-core/src/confine.rs`).
Every other place that joins a stored or external relative path to a directory, or checks that a
configured file lies in the allowed directories, calls it; the local variants that existed in
`swr-storage` (`processing`, `retention`, `compaction`, `read`), `swr-sdr-hal` (`confined`) and the
application (`recording`) were removed.

| Function | Use |
|---|---|
| `is_plain_relative`, `is_plain_name` | The grammar of a relative path: `/` separators; no empty, `.` or `..` part; no leading `/`, drive, `:` (also alternate data streams), backslash, control character, `< > " \| ? *`, trailing dot or space; no Windows device name (`CON`, `PRN`, `AUX`, `NUL`, `COM1`–`COM9`, `LPT1`–`LPT9`, `CONIN$`, `CONOUT$`, with or without an extension, any case); no percent-encoded `/`, `\`, `.` or NUL (`%2f`, `%5c`, `%2e`, `%00`), so a second decoding layer can never turn a plain name into a traversal. The rules apply on every platform so a layout moves between systems |
| `resolve_in(root, relative)` | The path of a file under `root` for a read, write or removal: plain, no symbolic link in any existing component, real parent inside the real root, an existing entry is a regular file |
| `open_regular(root, relative)` | `resolve_in` plus the open, then a check that the path still names the opened file (device and inode on Unix), which detects a link swapped in between the check and the open |
| `canonical_dirs`, `confined_in(path, allowed)` | A file named by the configuration (playback files, recordings): its canonical location must be strictly inside one of the canonical allowed directories; a `..`, a missing file or a link leading out gives no path |
| `create_private_temp(dir, prefix)` | A temporary file created exclusively (`create_new`, so an existing entry or a planted link makes the attempt fail and another name is tried), `0600` on Unix, never a name chosen by a client |

Symbolic-link policy: a link is **never followed** inside a confined root. A link in the products
tree, in a backup directory or in the recordings directory makes the entry unusable (`Invalid`,
`NotFound` or "not played"); the retention and the compaction refuse to remove or replace what a
link names. The only links the application follows are the ones the operator puts in the
configuration paths themselves (the data directory, `storage.productsDir`, the recordings
directory), resolved once at start-up.

Residual race: on Windows the identity check after the open compares size and modification time
(no stable file identity without extra system calls). The data directory is private to the service
account, so the window needs an attacker who already writes there.

## Inventory

| Path | Where | Input | Protection |
|---|---|---|---|
| Static assets | `swr-api/assets.rs` | Request path | Looked up by exact name in an embedded set; the request path is never joined to a file path; `.`/`..`/encoded segments refused |
| Product and derived file download, window reads | `swr-storage/read.rs` (`StoredFile`) | Relative path from the database, product identifier from the request | `open_regular` under the area directory; the request carries an identifier, never a path |
| Product write (store, derived, renditions, cache) | `swr-storage/products.rs`, `derived.rs`, `layout.rs` | Names from the decoder and the plugin | `layout` sanitizes every component (`sanitize_component`, `sanitize_name`) and keeps the result inside the area; temporary file then rename in the same directory |
| Derived delete | `swr-storage/processing.rs` | Path from the database | `is_plain_relative` then `resolve_in` |
| Retention delete, compaction, reduction | `swr-storage/retention.rs`, `compaction.rs` | Path from the database | `resolve_in` (through `checked_file`, `checked_path`); never a link, never outside the area |
| Backup create, list, download, verify, restore, delete | `swr-storage/backup/`, `swr-api/backup.rs` | Identifier in the URL | The identifier is parsed character by character (`backup-<time>-<kind>`); the file resolves through `resolve_in`, so a link in `backups/` is not a backup; files `0600`, directories `0700` |
| Backup upload (quarantine) | `swr-api/backup.rs`, `Backups::begin_upload` | Request body | Fixed name `backup-upload/upload.swrbak` (no client name), `create_new`, `0600` in a `0700` directory emptied before each upload; declared type allow-list, size while receiving, then the validation chain of [backup](../operations/backup.md#validation-chain) in a staging directory before anything is applied |
| Image tables upload | `swr-api/image_tables.rs`, `swr-image` | Request body | At most 64 KiB, text or a bounded PNG strip, parsed and stored as the canonical text under an identifier of lowercase letters, digits and `-`; a name taken is refused |
| IQ playback and recordings | `swr-sdr-hal` file driver, `app/recording.rs` | Configuration paths, directory listing | `confined_in` against the canonical recordings and playback directories; names of listed files restricted to `[A-Za-z0-9._-]` |
| Configuration write | `swr-config/persistence` | Operator document | Temporary file and rename in the same directory, `0600` |
| Credential and database password stores | `swr-storage/db/secret.rs`, `credentials` | None (fixed names) | `0600` in a `0700` directory; refuses to read a password file open to group or others |
| TLS keys | `swr-api/tls.rs` | Fixed names | Generated keys `0600`; the operator's key is only read |
| Diagnostic bundle and log export | `swr-api/logs.rs`, `swr-api/export.rs` | Filters from the request | Built in memory from redacted entries and streamed; no path from the request is opened |
| Data directory, logs, products | `app/datadir.rs` | Configuration | Created `0750` on Linux; checked at start-up (below) |

## Start-up permission audit

`app/file_audit.rs` runs once at start-up (after the configuration is validated) and logs one
`Warning` per path that is wider than its policy, naming the path and the command that fixes it.
It changes nothing and does not stop the start; the modules that read a secret (the database
password, the TLS key it generated) keep their own refusal.

| Policy | Paths |
|---|---|
| Owner only (`0600` files, `0700` directories) | Configuration file; `secrets/`, `tls/`, `backups/`, `backup-staging/`, `backup-upload/` and the files in them; `setup-token`; the SQLite database and its `-wal`, `-shm`, `-journal` files |
| No access for others (`0640` files, `0750` directories) | The data directory, the products directory, `logs/` and its files |

The check is `swr_core::permissions::check` (`Finding::TooOpen(mode)` on Linux). On Windows the
access list cannot be read without the security API, so the audit reports nothing; see the
[Windows access list guidance](hardening.md#windows-access-list).

The key file the operator provides (`network.privateKeyFile`) stays a `Warning` (task 124): keys of
public certificate authorities are often group-readable by design, so refusing would break
legitimate installations.

## Tests

| Subject | Test |
|---|---|
| Plain-path grammar: encoded, absolute, `..`, drive, stream, device names, trailing dot | `swr-core` `confine::tests` |
| Symbolic links to a file and to a directory refused for read and write | `swr-core` `confine::tests`, `swr-storage` `read::tests` (Unix links) |
| `confined_in` against a set of directories, `..` and links out | `swr-core` `confine::tests` |
| Temporary files: concurrent creation, unique names, owner-only, a planted link not followed | `swr-core` `confine::tests` |
| Permission modes checked and restricted | `swr-core` `permissions::tests` (Linux) |
| Start-up audit lists exactly the open secrets | `app` `file_audit::tests` (Linux) |
| Backup identifiers with traversal, encodings and device names refused; a link in `backups/` is not a backup | `swr-api` `tests/backup.rs`, `swr-storage` `backup::tests` (Unix link) |
| Static assets with `..` and `%2e%2e` | `swr-api` `tests/contract.rs` |

The tests that create symbolic links run on Linux; on Windows they skip when the account cannot
create links.
