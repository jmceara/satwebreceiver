# ADR-006 — Persistence: JSON, SQLite and files

- **Status:** Accepted — amended by [ADR-021](ADR-021-image-storage-tiers-and-reduced-fidelity-archival.md)
  (lossless compaction and opt-in reduced-fidelity archival of originals) and by
  [ADR-024](ADR-024-database-backends.md) (the database engine is SQLite by default, PostgreSQL or
  MariaDB by choice of the operator)
- **Date:** 2026-11-10

## Context

The operator needs a configuration that is readable, portable and recoverable. The system also
accumulates queryable metadata, histories and indexes, as well as large files (images, LRIT/HRIT, IQ).

## Decision

- **`satwebreceiver.json`** is the main source of all settings. It has a schema version number,
  default values, validation before saving, migration between versions, atomic write (temporary
  file + rename), backup and recovery from an invalid file.
- **SQLite** stores metadata, histories, statistics, indexes and operational information. It does
  not replace the configuration file. Schema versioned by migrations.
- **Independent files** for images, received products, LRIT/HRIT files and IQ recordings. The
  database references them; it does not store the content.
- **Secrets outside the JSON.** Passwords and secrets are not kept in plain text in the
  configuration file; credentials use their own storage with hashing and restricted permissions
  ([../../security/baseline.md](../../security/baseline.md)).
- Received originals are never modified, except by lossless compaction or by an enabled
  reduced-fidelity archival policy (ADR-021); enhancement operations produce derived versions with
  the parameters recorded. Nothing received is deleted without an explicit, configured retention policy.

## Consequences

- The database can be rebuilt from the files in case of loss (reindexing), except for operational
  histories — which is why they are included in the backup.
- The backup of configuration and metadata is small; IQ and images stay out of the automatic backup.

## Alternatives considered

- Configuration in the database: makes manual editing, inspection, copying and recovery harder.
- Files only, without a database: gallery and history queries would be slow on limited hardware.
