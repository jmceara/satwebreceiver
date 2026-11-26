# Backup and restore

A backup saves the settings of the station and its database: the product index and every history
(receptions, quality, processing, alignment, retention). It does not save the received images, IQ
recordings or user accounts. Keep a copy of a backup on another computer: if the SD card or the disk
of the station is replaced, a restore brings the station back as it was.

Details and the archive format: [../operations/backup.md](../operations/backup.md).

## Where

**Configuration → Storage**, the **Backups** panel. Viewing the list needs `config.view`; every
operation needs the `backup.manage` permission (administrators).

## Automatic backups

The station makes a backup every 24 hours and keeps the last 7. Change this in the Storage form:

- **Automatic backup interval** — in hours; `0` turns automatic backups off.
- **Automatic backups kept** — the oldest are removed after each new one. Manual backups are never
  removed automatically.

The panel shows when the next automatic backup is due. While products are being written it waits.

## Making and downloading a backup

1. Click **Create backup**. The panel shows *Creating a backup…* and then the result.
2. Click **Download** on the line of the backup to save the `.swrbak` file. Keep it somewhere safe: it
   contains the settings of the station.

## Verifying a backup

**Verify** on a line, or **Verify a file** for a file on your computer, checks the backup completely
without changing anything: the file structure, every checksum, the versions, the settings (with the
same rules as the Configuration forms) and the database. The result says which version made it and
whether a restore would convert it to this version.

## Restoring

1. Click **Restore** on a line, or **Restore from a file** and choose the file.
2. Read the confirmation and click **Restore**.

Before anything changes, the station makes a **safety backup** of its current state (shown in the list
as *Safety (before a restore)*). If the backup is not valid, nothing changes and the panel says why. If
something fails while restoring, the station is put back as it was.

The station keeps its own database settings and data directory; everything else comes from the backup.
When the restore ends, the panel lists the settings that need a restart; restart the application in any
case, so every page shows the restored histories.

## Deleting a backup

**Delete** removes the file after a confirmation. It cannot be undone; download the backup first if you
may need it.

## When something goes wrong

| Message | Meaning |
|---|---|
| The file is not a valid backup | Not a `.swrbak` file, damaged, cut short, or changed after it was made (the detail names the check) |
| The backup was made by a newer version | Update the application first |
| The configuration in the backup is not valid | A setting does not pass this version's rules (the detail names the field) |
| The database in the backup is not valid | The database part is damaged |
| A backup operation is already in progress | Wait for it to end |
| The file is larger than … | The upload limit is 512 MiB |
