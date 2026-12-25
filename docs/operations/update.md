# Updating the station

An update is the installation of the new package over the old one. The settings, the accounts, the history
and the products stay where they are; the station is stopped for the seconds the files take to change. The
program never looks for updates by itself: the version in the account menu opens the page where the versions
and their notes are published.

| | Linux (Debian package) | Windows (installer) |
|---|---|---|
| Update | `sudo apt install ./satwebreceiver_<new version>_<architecture>.deb` | Open the new `.msi` |
| Service | Restarted with the new version; a disabled service stays disabled and stopped | Replaced and started |
| Data | `/var/lib/satwebreceiver`, not touched by the package | `C:\ProgramData\SatWebReceiver`, not touched by the installer |
| Older package over a newer one | `apt` asks for `--allow-downgrades` | Refused: remove the newer one first (the data stay) |

Before an important update, make a backup in the interface and save it on another computer
([backup.md](backup.md)).

## What the first start does

1. **Settings:** a file of an older schema is preserved as `satwebreceiver.v<version>.json` before the new
   form replaces it ([recovery.md](recovery.md)).
2. **Databases:** each one with changes to apply is first copied to `backups/` beside it, and the copy is
   opened and verified (`metadata.sqlite.before-v23-to-v24-20261224T101500Z`, one line in the log for each).
3. The changes are applied, each in its own transaction. One that fails is undone, the database stays at the
   last good version, and the log and the state of the database say so; the reception goes on.

The newest 3 copies of each database are kept (`SWR_MIGRATION_BACKUPS_KEPT`, 1 to 100), with the permissions of
the data. Without room for the copy the database is not changed and reports an error;
`SWR_MIGRATION_BACKUP=off` is the owner's explicit way to skip it, and then there is no way back.

## Data of a newer version

A program older than the data does not start: it says which file is newer, writes nothing and ends with
exit code 6, which systemd does not try again. It would otherwise run with the default settings and
without the accounts, that is, open to the network. `satwebreceiver --check` shows the same
([installation.md](installation.md#verify-the-installation)).

## Going back to the previous version

Only the files whose schema changed need to go back; what was recorded after the update is lost with them.

1. Stop the service.
2. For each database the message names (`metadata.sqlite`, `auth.sqlite`, `text-index.sqlite`): delete its
   `-wal` and `-shm` files, which belong to the newer schema, and copy over it the file of `backups/` whose
   `before-v<N>` is the version the older program supports. For the settings, copy
   `satwebreceiver.v<version>.json` over `satwebreceiver.json`. On Linux, the files must belong to the account
   `satwebreceiver`.
3. Install the older package and start the service.
