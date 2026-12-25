# Installed station

What a package sets up ([packaging.md](packaging.md)): the station as a service that starts with the
computer, under an account of its own without privileges. The guide for each platform, step by step, is
task 143.

| | Linux (Debian package) | Windows (installer) |
|---|---|---|
| Install | `sudo apt install ./satwebreceiver_<version>_<architecture>.deb` | Open the `.msi` file |
| Service | `satwebreceiver` (systemd) | `SatWebReceiver` |
| Account | `satwebreceiver`, no shell, in the group `plugdev` for the receivers | `NT SERVICE\SatWebReceiver`, a virtual account of Windows |
| Data and settings | `/var/lib/satwebreceiver`, mode `0750` | `C:\ProgramData\SatWebReceiver`, open only to the service, the administrators and the system |
| Stop, start | `sudo systemctl stop satwebreceiver`, `start` | `Stop-Service SatWebReceiver`, `Start-Service` (elevated) |
| Log | `sudo journalctl -u satwebreceiver`, and `logs/` in the data | `logs\` in the data |

The program refuses to run as root on Linux, by hand too
([hardening.md](../security/hardening.md#unprivileged-execution)).

## First access

Open `http://<address of the station>:8790`. Until the first administrator exists, everyone who reaches
the port can use the station ([ADR-031](../architecture/decisions/ADR-031-open-network-access-by-default.md)):
create it first. From another computer the page asks for the code the log shows
([administration.md](../user-guide/administration.md#create-the-first-administrator)):

```bash
sudo journalctl -u satwebreceiver | grep "setup code"
```

Without a `satwebreceiver.json` the defaults are used; the file appears when a setting is changed.

## Verify the installation

`--check` prints one line for each item and changes nothing. Run it as the account of the service,
because it reports what **that** account may do; it can run beside the station.

```bash
sudo -u satwebreceiver satwebreceiver --check --data-dir /var/lib/satwebreceiver
```

| Item | `ok` means | Otherwise |
|---|---|---|
| `account` | Not root | A problem: the station would not start |
| `configuration` | The file is valid, or absent and the defaults are used | The first errors; the file is not touched |
| `data directory` | It exists and accepts files | A warning when the first start will create it |
| `databases` | None was written by a newer version | Which one ([update.md](update.md#data-of-a-newer-version)) |
| `permissions` | Closed to the other users (Linux; not verified on Windows) | The `chmod` commands that fix it |
| `port` | Free, or the station itself answers on it | Another program holds it |
| `receivers` | This account can open every USB receiver found | None found (a warning), or the access is refused |

The exit code is 0 without problems, 3 for the configuration and 4 for anything else. On Linux the
receivers are read from the kernel list and only their device file is opened, so a reception is not
disturbed. On Windows the drivers list them, only while the station is stopped.

## Linux

- `systemctl edit satwebreceiver` changes an option of the unit without losing it in an update.
- The unit tries again five seconds after a failure, except for a wrong option or an invalid
  configuration (exit codes 2 and 3), and for data of a newer version (6).

### Data on another disk

The unit can write only to `/var/lib/satwebreceiver`. For products on another disk, give the account the
directory and allow it in the unit:

```bash
sudo install -d -o satwebreceiver -g satwebreceiver -m 750 /mnt/disk/products
sudo systemctl edit satwebreceiver
# [Service]
# ReadWritePaths=/mnt/disk/products
```

and set `storage.productsDir` to it ([configuration.md](configuration.md)).

## Windows

- The receiver needs the WinUSB driver, installed once with Zadig
  ([windows-usb-drivers.md](windows-usb-drivers.md)).
- **Other computers and the phone:** the Windows firewall blocks them until a rule exists. The installer
  does not open the computer by itself; from an elevated PowerShell, for private networks only:

  ```powershell
  New-NetFirewallRule -DisplayName "SatWebReceiver" -Direction Inbound -Protocol TCP -LocalPort 8790 -Profile Private -Action Allow
  ```

- `satwebreceiver.exe --service` is how Windows starts it; by hand it only explains itself.
- Windows does not restart the service after a crash (not configured).
