# Backup and restore

How the station backs up its settings and its database, how a backup is verified and restored, and
the archive format (task 030). Operator steps: [../user-guide/backup-restore.md](../user-guide/backup-restore.md).
Module contract: [../modules/swr-storage.md](../modules/swr-storage.md#backup-and-restore); endpoints:
[../modules/swr-api.md](../modules/swr-api.md#backups). Requirements:
[../requirements/backup.md](../requirements/backup.md).

## What a backup holds

| Included | Not included |
|---|---|
| The configuration document (`satwebreceiver.json` as stored, at its schema version) | Received products and images, derived versions, caches |
| Every table of the metadata database: product index and metadata, reception, quality, processing, alignment and retention histories, orbital elements, stored-file references | IQ recordings |
| | The credential store (`auth.sqlite`: user accounts, password hashes, sessions) and the database password file |
| | Any configuration value marked secret (none exists in this version) |
| | Log files, TLS certificate and key |

A backup contains the station location (`antenna.station`, personal data under OPS-7 of
[../security/baseline.md](../security/baseline.md)) and the whole history of the station: the files are
owner-only, downloading one needs `backup.manage`, and a downloaded copy should be kept private.

The histories cannot be rebuilt from the received files (ADR-006), which is why the database is
backed up whole. The product index of a restored station may list images whose files are not on that
machine: they are not part of a backup by requirement.

## The watermark logo

The backup holds `images.watermark` with the **name** of the logo file (`logo-<16 hex>.png`), not the picture: the archive format
(v1) has a fixed list of entries. After restoring on another station, upload the same logo again in Configuration → Images →
Watermark; the same picture gets the same name, so the restored settings find it. Until then the panel reports the missing file and
no image is marked with it (the engine never marks without a logo it was asked for). Test:
`the_backup_keeps_the_name_of_the_watermark_logo_and_restores_it`.

## Where backups live

`<data>/backups/<id>.swrbak`, owner-only on Linux. The identifier is
`backup-<YYYYMMDD>T<HHMMSS>Z-<kind>` (UTC), with `-2` … `-99` when two backups of a kind share a second;
`<kind>` is `manual`, `automatic` or `safety`. Only files named like this are listed, and only they are
ever removed by the application. Work files are written to `<data>/tmp/backup-staging/` and an upload to
`<data>/tmp/backup-upload/`; both are emptied before and after each operation and at startup.

A backup is written to `<id>.swrbak.part`, synchronized, then renamed: a failed backup leaves no file.

## Making backups

- **Manual**: the Create backup button, or `POST /api/v1/backups`. Kept until the operator deletes it.
- **Automatic**: every `storage.backupIntervalHours` hours (default 24; `0` turns it off), counted from the
  newest automatic backup, or 10 minutes after startup when there is none. After each one the oldest
  automatic backups beyond `storage.backupKeep` (default 7, 1 to 100) are removed. Both options apply
  without a restart.
- **Safety**: taken before every restore; the newest 3 are kept.

The scheduler is the `swr-backup` thread at low priority. It never runs during another operation (one
operation at a time), and while products wait in the write queue the due automatic backup is
postponed, not run (`postponed` in the API, one log line). The database snapshot is taken on a reader
connection in one read transaction, so reception and writes continue during a backup.

## Rollback after an update (schema backups)

An update whose new version changes a database schema first writes a verified copy of each database that
migrates into `backups/` beside it (`metadata.sqlite.before-v23-to-v24-20261224T101500Z`, one line in the
log per copy). An older program refuses a newer schema, so to go back to the previous version:

1. Stop the service.
2. Delete `metadata.sqlite-wal` and `metadata.sqlite-shm` (they belong to the newer schema), then copy the
   backup over `metadata.sqlite` (same for `credentials` and the text index when they were migrated; take the
   backup whose `before-vN` is the schema of the older program).
3. Start the older binary (keep the previous binary before replacing it: see the deploy recipe in
   [../hardware/platform-linux-arm64.md](../hardware/platform-linux-arm64.md)).

The newest 3 copies per database are kept (`SWR_MIGRATION_BACKUPS_KEPT`, 1 to 100). The folder has the
permissions of the data tree (`0750`) and holds what the database already holds. A volume without room for
the copy stops the update with an error instead of migrating; `SWR_MIGRATION_BACKUP=off` is the owner's
explicit way to skip it. These copies are not part of the `.swrbak` archives below.

## Verifying

A verification runs the whole validation chain below and applies nothing: on a stored backup
(Verify) or on a file chosen by the operator (Verify a file). Its result shows the version that made
the backup, its creation time, the engine, the record count, and whether a restore would migrate it.

## Validation chain

Every archive read for a verification or a restore, stored or uploaded, is untrusted input and goes
through these checks in order; the first failure stops it and nothing is applied:

1. Upload only: declared type `application/vnd.satwebreceiver.backup` or `application/octet-stream`
   (`415 api.unsupported_media_type`); declared length and received length at most the upload limit
   (512 MiB; `413 api.body_too_large`), enforced while receiving; streamed to the upload file.
2. Detected type: the archive magic (`wrong_type`); container version (`newer_format` → `storage.backup_newer`).
3. File size, each entry's declared length and the total once inflated (4 GiB) against the limits;
   an entry that inflates past its declared length is a compression bomb (`too_large`).
4. Entry names against the allow-list, in order: `manifest.json`, `configuration.json`,
   `database.jsonl`; no other name, no repeat, no fourth entry (`entry_not_allowed`), none missing
   (`missing_entry`). A name never becomes a path: the files are written under names chosen by the code.
5. The SHA-256 of every entry and of the whole archive (`checksum`); a short file is `truncated`; bytes
   after the end or bad compressed data are `corrupt`.
6. The manifest: present, well formed, every field checked; its entries agree with the container.
7. Versions: a configuration or database schema newer than this version's is refused
   (`storage.backup_newer`); an older one is migrated.
8. The configuration document: migrated if older, then the station's machine-local options are put in
   (below), then the full validation gate of the configuration (`storage.backup_configuration_invalid`,
   detail: the first field paths and codes).
9. The database export: restored into a private SQLite file in the staging directory at the backup's
   schema version, migrated to the current one, integrity-checked (engine check and foreign keys), and
   exported again for the restore (`storage.backup_database_invalid`, detail: the database error code or
   the first finding).

The refusal detail names the check (`wrong_type`, `too_large`, `truncated`, `entry_not_allowed`,
`missing_entry`, `checksum`, `corrupt`, `manifest <field>`, `archive format N`, `configuration schema N`,
`database schema N`).

## Restoring

A restore needs an explicit confirmation (`{"confirm": true}`, or `?confirm=true` for an upload); it is
refused while another operation runs (`409 storage.backup_busy`). After the validation chain:

1. A safety backup of the current state. If it fails, nothing changes.
2. The configuration document is applied through the configuration manager (validated, written
   atomically, change event published).
3. Every record of the database is replaced in one transaction of the store (deferred foreign keys,
   checked at commit); the store information row of the station is kept.
4. The integrity of the store is checked.

A failure after step 2 applies the previous configuration document again; a failure after step 3 also
replaces the records with those of the safety backup. The result is
`storage.backup_restore_failed` (previous state put back) or, if putting it back failed too,
`storage.backup_rollback_failed` naming what could not be put back (restore it from the safety backup).
Events `RestoreStarting` and `Restored` or `RestoreFailed` are written to the log (Storage category).

**Machine-local options.** The restore keeps the station's own `database` section and `general.dataDir`:
the backup restores into whichever database engine the station is configured with, and the data stays
where it is. Every other option comes from the backup.

**After a restore.** The result lists the restored options that take effect after a restart. A restart
is also recommended so every module reads the restored histories again from the database.

The same archive restores into SQLite, PostgreSQL or MariaDB (the database part is the backend-neutral
logical export); only SQLite is implemented in this version (tasks 235–237).

## Archive format

File extension `.swrbak`, media type `application/vnd.satwebreceiver.backup`. Stable contract: a change
increments the version and keeps the reading of older ones. All integers little-endian.

```text
magic        8 bytes  "SWRBK\r\n\x1a"
version      u16      1
entry ×3     u8 1 | u16 name length | name | u8 method (0 stored, 1 raw DEFLATE)
                  | u64 stored length | u64 length | 32 bytes SHA-256 of the content | data
trailer      u8 0 | u16 entry count | 32 bytes SHA-256 of every preceding byte
```

The manifest is stored; the configuration and the database export are compressed (raw DEFLATE, level 6,
`miniz_oxide`). No new dependency: the container is the project's own code, a few hundred lines with
explicit limits (the reasons the `zip` crate was not adopted for EMWIN apply here:
[../development/dependencies.md](../development/dependencies.md)).

### Manifest

```json
{"format": "satwebreceiver-backup", "formatVersion": 1, "kind": "manual",
 "application": "0.4.0", "createdAt": "2026-11-25T14:30:00Z",
 "configurationSchemaVersion": 2, "databaseSchemaVersion": 19, "databaseEngine": "sqlite",
 "entries": [{"name": "configuration.json", "size": 1234, "sha256": "…"},
             {"name": "database.jsonl", "size": 5678, "sha256": "…"}]}
```

`database.jsonl` is the logical export `satwebreceiver-database-export` version 1
([swr-storage.md](../modules/swr-storage.md#integrity-snapshots-and-export)).

### Limits

| Limit | Value |
|---|---|
| Archive (and upload) | 512 MiB |
| Total once inflated | 4 GiB |
| Manifest | 64 KiB |
| Configuration document | 4 MiB |
| One line of the database export | 16 MiB |
| Upload request time | 600 s (other requests: 30 s) |

## Files and samples

Valid and malicious sample archives: `tests/data/backup/` (checked by the test
`the_sample_archives_give_their_documented_result`; written again with `SWR_UPDATE_SAMPLES=1`). They seed
the fuzz target `backup_archive` (`fuzz/`).
