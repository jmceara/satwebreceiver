# Removing the station

Removing the program keeps the settings, the accounts, the history and the received files. Deleting them is
a separate decision that has to be written out, and it cannot be undone: make a backup and save it on
another computer first ([backup.md](backup.md); the products are not in it).

| | Linux (Debian package) | Windows (installer) |
|---|---|---|
| Remove, keep the data | `sudo apt remove satwebreceiver` | *Settings > Apps*, or `msiexec /x <package.msi>` |
| Remove and delete the data | `sudo apt purge satwebreceiver` (also after a removal) | `msiexec /x <package.msi> REMOVEDATA=1`, elevated |
| Always removed | Program, service, device rules | Program, service, start menu entry |
| Data | `/var/lib/satwebreceiver` | `C:\ProgramData\SatWebReceiver` |

- **A later installation** finds the kept data and goes on with them.
- **Data on another disk** (`storage.productsDir`) is never deleted, not even by the purge: links are not followed and
  mounted disks are left alone. Delete it by hand.
- **Changes made with `systemctl edit`** stay in `/etc/systemd/system/satwebreceiver.service.d/`.
- **Linux account:** `satwebreceiver` stays, because files on other disks may belong to it, and a removed identifier could be
  given to another program. To remove it: `sudo deluser satwebreceiver`.
- **Windows account:** `NT SERVICE\SatWebReceiver` exists only while the service does; nothing to remove. A firewall rule made by hand
  ([installation.md](installation.md#windows)) stays: `Remove-NetFirewallRule -DisplayName "SatWebReceiver"`.
- **Windows, already removed with the data kept:** delete `C:\ProgramData\SatWebReceiver` as an administrator.
- **USB driver of Windows** (WinUSB, by Zadig): stays; [windows-usb-drivers.md](windows-usb-drivers.md).
