# Recovery

What the station does by itself when something it depends on is found damaged, and what the operator
sees and does afterwards. Module: [swr-config](../modules/swr-config.md#persistence). Requirements:
[backup.md](../requirements/backup.md), [configuration.md](../requirements/configuration.md),
[ADR-006](../architecture/decisions/ADR-006-persistence.md).

Recovery after an unexpected shutdown (database verification, files of other modules) is task 158 and
will be added here.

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

When the file found at startup is empty, truncated, not JSON, larger than 1 MiB, fails validation, or
belongs to a newer version of the application (schema version above the supported one), the station
does **not** stop:

1. The bad file is **preserved**: renamed, untouched, to `satwebreceiver.invalid-<UTC time>.json`. It
   is never edited or deleted, except by the bound below.
2. The **previous good copy** is used if it exists and validates; otherwise the **defaults**, which keep
   the secure network settings (local address only, no remote access) and the data directory of this
   run. A file of a newer version is never migrated down.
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

## Manual check: power cut

Not part of CI. On a Raspberry Pi with an SD card: start the station, run repeated saves (from task 034,
through the interface or the API), cut the power during the saves, power on. Expected: the station
starts, `satwebreceiver.json` is a complete valid document (old or new), no recovery is reported unless
the file was in fact damaged, and no temporary file remains. Record the board, card, number of cuts and
result in the task that runs it.
