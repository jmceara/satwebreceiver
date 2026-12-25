# Recovery

What the station does by itself when something it depends on is found damaged, and what the operator
sees and does afterwards. Module: [swr-config](../modules/swr-config.md#persistence). Requirements:
[backup.md](../requirements/backup.md), [configuration.md](../requirements/configuration.md),
[ADR-006](../architecture/decisions/ADR-006-persistence.md).

After a power cut, a crash or a forced stop, the next start detects it and verifies everything the
stop could have damaged: [Unexpected shutdown](#unexpected-shutdown).

## Saving the configuration

Every save of `satwebreceiver.json` either replaces the file completely or leaves the previous one
intact, even if the process or the power fails in the middle:

1. The new document, already validated, is written to a temporary file in the same directory
   (owner-only permissions) and flushed to disk.
2. The file in use is copied to the **previous good copy** (itself through a temporary file and a
   rename). Only a file that passed validation becomes the previous good copy.
3. The temporary file is renamed over the main file, and the rename is made durable (Linux: the
   directory is flushed; Windows: see below).
4. Only then does the application use the new document.

A failure at any step leaves the main file a complete document (the old one; the new one only if the
failure came after the rename) and reports `config.write_failed`; the document in use does not change.

Saves are made one at a time. A save based on a document that someone else changed in the meantime is
refused (`config.stale_revision`). If the file on disk was **changed outside the application** since it
was loaded or last written (for example edited by hand), a save does not overwrite it
(`config.external_change`): reload it first. A reload validates the file on disk and applies it; an
invalid file is rejected and nothing changes. Saving and reloading from the web interface are task 034.

The first start without a file writes nothing: the defaults are used and the first save creates the
file.

### Platforms

| Platform | Durability of the rename |
|---|---|
| Linux (ARM64, x86_64) | Temporary file flushed (`fsync`), rename, directory flushed (`fsync`) |
| Windows x86_64 | Temporary file flushed (`FlushFileBuffers`), rename with replace-existing semantics, the renamed file flushed again, which commits its metadata to the NTFS journal. A directory cannot be flushed through the standard library; the manual power-cut check is the evidence |

Permissions: on Linux the file, the copies, the record and the temporary files are created `0600`. On
Windows they inherit the access list of the data directory, which the installation restricts
([hardening.md](../security/hardening.md#file-permissions)).

## Invalid configuration

A file that belongs to a newer version of the application (schema version above the supported one) stops the
start and is not touched ([update.md](update.md#data-of-a-newer-version), task 141). When the file found at
startup is empty, truncated, not JSON, larger than 1 MiB or fails validation, the station does **not** stop:

1. The bad file is **preserved**: renamed, untouched, to `satwebreceiver.invalid-<UTC time>.json`. It
   is never edited or deleted, except by the bound below.
2. The **previous good copy** is used if it exists and validates; otherwise the **defaults**, which keep
   the secure network settings (local address only, no remote access) and the data directory of this
   run.
3. The document in use is written as the main file, so the next start is clean.
4. It is **reported**: warnings in the System log (what was found, every error with its setting and
   code, what is used instead, the name of the preserved file) and on the console, the `Warning` state
   of the Configuration Manager (`config.recovered_from_invalid_file`), and a **recovery record** kept in
   `satwebreceiver.recovery.json` until the operator acknowledges it. The record survives restarts;
   the configuration screen (task 034) shows it and offers the acknowledgement.

A file that exists but **cannot be read** (permissions) is not treated as invalid: the startup stops
with exit code 3 and nothing is changed. If the bad file cannot be preserved (renamed), it is left in
place and not overwritten; the fallback is used for this run only and saves are refused until the
file is fixed.

At most **10** preserved invalid files are kept; when an eleventh is preserved, the oldest is removed and
the removal is logged. At most 10 unacknowledged records are kept.

Temporary files left by a save interrupted by a crash or a power cut are removed at the next start,
with a log entry.

### What to do

1. Read the warning in the log (or, from task 034, on the configuration screen): it names the problem
   and the preserved file.
2. Compare the preserved file with `satwebreceiver.json`; correct the setting that was lost, or fix the
   preserved file and copy it back while the station is stopped.
3. Acknowledge the recovery (task 034). Delete preserved files that are no longer needed.

### Older schema version

A valid file of an older schema version is migrated; before the migrated document is written, the
original is preserved as `satwebreceiver.v<version>.json` (an existing copy of the same version is never
overwritten). If writing fails, the migration is repeated in memory at every start and the original is
preserved by the next save.

## File names

All in the directory of the configuration file; with `--config station.json` the names follow its stem
(`station.previous.json`…).

| File | Name | Written |
|---|---|---|
| Configuration | `satwebreceiver.json` | Each save; after a recovery or a migration |
| Previous good copy | `satwebreceiver.previous.json` | Each save, from the file in use |
| Preserved invalid file | `satwebreceiver.invalid-<YYYYMMDDTHHMMSSZ>.json` (`-2`, `-3`… for the same second) | At a recovery (rename, content untouched) |
| Preserved pre-migration file | `satwebreceiver.v<version>.json` | Before a migrated document replaces an older file |
| Recovery record | `satwebreceiver.recovery.json` | At a recovery; removed when acknowledged |
| Temporary file of a save | `.satwebreceiver.json.tmp-<process>-<n>` | During a save; leftovers removed at startup |

### Recovery record

```json
{
  "records": [
    {
      "time": "2026-11-11T12:00:00Z",
      "found": "malformed",
      "errors": [{ "code": "config.malformed", "path": "", "message": "line 2, column 12: expected value" }],
      "used": "previousGood",
      "preservedFile": "satwebreceiver.invalid-20261111T120000Z.json",
      "mainRewritten": true
    }
  ]
}
```

`found`: `empty`, `malformed` (not JSON, truncated, not UTF-8), `tooLarge`, `invalid` (fails validation;
one entry per error with the issue code of [swr-config](../modules/swr-config.md#validation-issue-codes)),
`newerVersion`. `used`: `previousGood` or `defaults`. `preservedFile` is `null` when the file could not be
preserved. Messages carry no path of the station and no offending value.

## Unexpected shutdown

Task 158. Code: `crates/app/src/recovery.rs` (sequence), `swr_storage::recovery` (run marker, history
of unclean starts, temporary-file scan, operating-state repository and reports, migration 20),
`swr_core::recovery` (participant contracts and report types). Requirement: *recovery after unexpected
shutdown* of [backup.md](../requirements/backup.md).

### Detection

At startup, right after the configuration is loaded and before anything else is written to the data
directory, the station takes the **run marker** `<data>/recovery/run.marker` (owner-only on Linux)
and holds it under an exclusive lock of the operating system for the whole run. The marker holds the
start time, the application version and the process identifier; it is removed as the last step of
the shutdown, after every service has stopped.

| At startup | Meaning | What happens |
|---|---|---|
| No marker | The previous run ended cleanly (or this is the first start) | Normal start, no report |
| A marker that can be locked | The previous run did not reach the end of its shutdown | Recovery (below) |
| A marker whose lock is held | Another instance runs with this data directory | The start is refused with exit code 4 and `another instance of the application is running with this data directory` on standard error; nothing is changed |

The lock goes with the process whatever ends it, so a crash, a `kill -9` or a power cut never leaves a
held lock, and a process identifier reused after a reboot cannot be mistaken for a running instance.
The content is written in place after the lock is taken: a marker torn by a power cut is still an
unexpected shutdown (its time and version are reported as unknown). A stop refused before the
services start (invalid configuration, logging that cannot start) also removes the marker. Every stop
that runs the shutdown sequence counts as clean, including one whose services exceeded the shutdown
timeout (exit code 5): the log records that case.

### Verification sequence

On an unclean start, in this order, before any module that uses the database or writes files is built:

1. **Configuration**: the load-and-recover routine of [Invalid configuration](#invalid-configuration)
   already ran; its result is recorded (`passed`, or `recovered` with what was found and used).
2. **Database**: the integrity check of the store
   ([swr-storage](../modules/swr-storage.md#integrity-snapshots-and-export)). The store checks itself
   at opening when it was left in use, and that result is taken; otherwise the check runs now.
   `passed`, `problems` (with the number of findings), `recovered` (a damaged SQLite file was kept
   aside and replaced, task 154) or `unavailable` (a server not reachable, a refused store). A
   database that cannot be used never stops the start.
3. **Files**: each participant of the incomplete-file contract (`swr_core::recovery::IncompleteFiles`)
   deals with its own files. Received data is never deleted or rewritten: an incomplete received file
   is kept (or moved to a quarantine area inside the data directory) and listed; only the temporary
   files of the application's own atomic writes are removed. A participant that fails is reported and
   the others still run.

| Participant | Files | Action |
|---|---|---|
| `products` | `<data>/tmp/*.part`, product writes in flight (task 087) | Removed, by the store's own `remove_orphans` (which the store also runs at each start) |
| `database-password` | `<data>/secrets/.database-password.<process>.part` | Removed |
| `compaction` | A compaction cut by the stop (task 223), from its journal | `completed` (the backup removed), `restored` (the original back in place) or `unresolved` (nothing removed); the retention still settles its journal at its own start too |

The configuration file has its own temporary files, removed by its loader at every start
([File names](#file-names)). A module that later writes long-lived files registers its participant in
`crate::recovery::file_participants` and documents its rule here.

### Operating state

Modules record the state the operator intends for each of their subjects (started or stopped) in the
`operating_state` table (`swr_storage::recovery::record_state_blocking`). After an unclean start the
recovery service, started after every other service and before the Web API, asks each participant of
the operating-state contract (`swr_core::recovery::OperatingState`) to restore its recorded states.
A participant must refuse what the current configuration no longer allows and never weakens a
security setting; a refusal is reported with its reason and the start goes on. A recorded state of a
participant this version does not have is reported as not restored ("no module of this version restores
it"). The restore runs off the startup path (a blocking task of the recovery service), so reception and
the Web API never wait for it; the report is published when it is done.

**Participant `pipelines`** (task 342; `crate::recovery_pipelines`). The subject is the instance name.
The Web API records `running` after a successful `POST /api/v1/pipelines/{name}/start` or `/restart` and
`stopped` after a successful `/stop` (off the request's runtime worker; a failure to record is logged and
never fails the command). The autostart and the pass gate record nothing: they are not operator intent. A
saved configuration that removes an instance drops its record. After an unclean start, with resuming
allowed:

- `running`: the instance is started again, waiting up to 60 seconds for its source to be listed and
  connected. Reported as not restored, with a short reason and no path or host, when the instance no longer
  exists in the configuration, the pass gate drives it (the gate decides), the plugins cannot run it
  (`pipeline.instance_invalid`), its source is not available, its device is owned by another instance or
  controlled by another client, or the hardware does not support it. An instance already running (started by
  the autostart) counts as restored.
- `stopped`: nothing to do, restored.

The previous state is resumed only when `general.resumeAfterUnexpectedShutdown` is on (default on) and
the start is not part of a crash loop:

| Option | Default | Range |
|---|---|---|
| `general.resumeAfterUnexpectedShutdown` | `true` | on or off |
| `general.crashLoopLimit` | 3 | 1 to 20 |
| `general.crashLoopWindowMinutes` | 30 | 1 to 1440 |

Each unclean start is added to `<data>/recovery/unclean-starts.json` (the last 64 times, written
through a temporary file and a rename; it does not depend on the database). When the unclean starts
within the window, this one included, are more than the limit, the station starts without resuming
and says so in the report (`crashLoop`). The three options are read at startup only; they are set in
the file or on the configuration screen (Advanced mode), with no environment variable.

### Recovery report

What was detected, each verification with its result, each file handled (at most 200 listed, the
rest counted), the resumption decision and each state restored or not with the reason. It is:

- written to the log, System category, one warning per check, file and state;
- stored in the `recovery_reports` table when the database is usable (otherwise kept in memory until
  the next stop), at most 10 open: beyond, the oldest is acknowledged automatically;
- served by `GET /api/v1/system/recovery` ([swr-api](../modules/swr-api.md#recovery-reports)) and shown
  on the Dashboard ([user guide](../user-guide/dashboard.md#recovery-after-an-unexpected-shutdown))
  until it is acknowledged (`POST /api/v1/system/recovery/{id}/acknowledge`, permission
  `pipelines.control`).

While a report is open the system state is `Warning` with the reason `system.unexpected_shutdown`, also
after a clean restart; acknowledging the last open report returns it to `Running`. Nothing is shown
after a clean start. The report names files relative to the data directory and never carries an
absolute path, a host or a secret. The tables are part of every backup.

### What to do

1. Open the details on the Dashboard: a check with `problems`, a file `unresolved` or a state not
   restored needs attention; the log has the same entries.
2. Database problems: restore the database from a backup
   ([backup-restore](../user-guide/backup-restore.md)) or keep using it and watch the integrity
   measurement in System Monitor.
3. `crashLoop`: the station keeps stopping; read the log of the previous runs before restarting what
   was running.
4. Acknowledge the report.

## Manual check: power cut

Not part of CI. On a Raspberry Pi with an SD card: start the station, run repeated saves (from task 034,
through the interface or the API), cut the power during the saves, power on. Expected: the station
starts, `satwebreceiver.json` is a complete valid document (old or new), no recovery is reported unless
the file was in fact damaged, and no temporary file remains. Record the board, card, number of cuts and
result in the task that runs it.

For the recovery after an unexpected shutdown: start the station, start a reception, cut the power
during it, power on. Expected: one recovery report on the Dashboard whose checks are `passed` or
`recovered`, no `*.part` file left in `<data>/tmp`, no received file removed, and no new report at the
next clean restart (task 158; not executed in that task).
