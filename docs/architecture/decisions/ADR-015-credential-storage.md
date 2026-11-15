# ADR-015 — Credential storage in a dedicated SQLite database

- **Status:** Accepted — amended by [ADR-024](ADR-024-database-backends.md) (with a server backend the
  credential database is a separate `<name>_auth` database on the same server)
- **Date:** 2026-11-10

## Context

Passwords and secrets cannot be in `satwebreceiver.json`
([ADR-006](ADR-006-persistence.md), [../../security/baseline.md](../../security/baseline.md)). The
system needs to store user accounts with password hashes, session records and, later, secrets that
must be usable in clear (for example a key for an external data service). It runs headless on a
Raspberry Pi as well as on Windows.

## Decision

- Credentials live in a **dedicated SQLite database**, `auth.sqlite`, in the data directory, separate
  from the metadata database. Only `swr-auth` reads and writes it, through a connection opened by
  `swr-storage`; its schema is versioned by migrations like the metadata database.
- Contents: users (name, role, state, Argon2id PHC hash, timestamps), sessions (SHA-256 of the
  token, never the token), sign-in throttling state, and a `secrets` table for values that must be
  used in clear.
- Protection is by **file permissions** (owner-only, checked at start-up,
  [../../security/hardening.md](../../security/hardening.md#file-permissions)). Values in `secrets`
  are not encrypted: a key kept on the same disk adds no real protection, and the project writes no
  cryptography of its own.
- The setup token is a separate one-time file (`setup-token`), deleted after first access.
- TLS private keys stay in operator-provided files referenced by path in the configuration.
- **Backup:** the default backup excludes `auth.sqlite`. Including it is an explicit administrator
  choice; the backup is then marked as containing credentials, and restore replaces users and ends
  every session.

## Consequences

- The metadata database can be deleted, rebuilt or shared for diagnosis without exposing
  credentials.
- One more database file and migration set, using the same `rusqlite` dependency.
- Anyone with read access to the service user's files can read the secrets in clear; the threat
  model accepts this as equivalent to controlling the service.

## Alternatives considered

- Table in the metadata database: mixes credentials with data that is reindexed, exported and
  backed up by default.
- Separate JSON file: needs its own atomic write, locking and migration code that SQLite already
  provides.
- Operating system keyring: not available on a headless Raspberry Pi without a desktop session;
  adds a dependency per platform.
- Encryption at rest with a local key: the key sits next to the data; complexity without a gain.
