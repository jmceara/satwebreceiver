# Installed station

How to install the station on a Raspberry Pi, a Linux computer or Windows, step by step, and what the
installation sets up. No programming is needed; on Linux the commands are copied into a terminal.

## Before you start

| Your computer | File to use |
|---|---|
| Raspberry Pi 3 or 4 with the 64-bit Raspberry Pi OS (Bullseye or later) | `satwebreceiver_<version>_arm64.deb` |
| Computer with 64-bit Debian 11 or later, or Ubuntu 22.04 or later | `satwebreceiver_<version>_amd64.deb` |
| 64-bit Windows 10 or 11 | `satwebreceiver-<version>-windows-x86_64.msi` |

On Linux, `dpkg --print-architecture` answers `arm64` or `amd64`. Any other answer (`armhf` is the 32-bit
Raspberry Pi OS) means that there is no package for this system. What was tested where:
[compatibility.md](compatibility.md).

The files are published on the [page of the versions](https://github.com/jmceara/satwebreceiver/releases). While that page is
empty, build them from the source ([packaging.md](packaging.md)) or start the program from the project folder
([getting-started.md](../user-guide/getting-started.md)).

## Install on Raspberry Pi OS, Debian or Ubuntu

1. Download the `.deb` file and the file with the same name ending in `.sha256` into the same folder, and
   open a terminal there.
2. Check that the download is complete. The answer must end in `OK`:

   ```bash
   sha256sum -c satwebreceiver_*.deb.sha256
   ```

3. Install. The `./` matters: it tells `apt` that this is a file, not a name to look for.

   ```bash
   sudo apt update
   sudo apt install ./satwebreceiver_*.deb
   ```

   The station starts at once, and again whenever the computer does.
4. Plug in the receiver and verify. Every line should say `ok`:

   ```bash
   sudo -u satwebreceiver satwebreceiver --check --data-dir /var/lib/satwebreceiver
   ```

5. Go on with the [first access](#first-access).

## Install on Windows

1. Download the `.msi` file and the one ending in `.sha256`. In PowerShell, in that folder, compare the long number
   of this command with the one inside the `.sha256` file:

   ```powershell
   Get-FileHash .\satwebreceiver-*.msi
   ```

2. Open the `.msi` file. The program is not signed yet, so Windows may show *Windows protected your PC*: after the
   check above, *More info* and *Run anyway*. Accept the administrator prompt.
3. Install the driver of the receiver, once for each one: [windows-usb-drivers.md](windows-usb-drivers.md).
4. In the start menu, open *Open SatWebReceiver in the browser*.
5. To use the station from a phone or another computer, [open the firewall](#windows).
6. Go on with the [first access](#first-access).

## The receiver

| Receiver | Linux | Windows |
|---|---|---|
| Airspy Mini, Airspy R2 | Nothing to do: the package gives the access | WinUSB driver |
| RTL-SDR | Nothing to do: the driver of the system for television sticks gives way by itself | WinUSB driver |

**Bias-T** puts voltage on the antenna cable, to feed an amplifier. It is off until you turn it on. Turn it on only when
the amplifier needs it: an antenna that is a short circuit for direct current can be damaged, or damage the receiver
([sdr-overview.md](../hardware/sdr-overview.md)).

One receiver works for one program at a time. Another program of the same computer that uses it must be stopped.

## What the installation sets up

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

Then follow the first steps the interface shows ([simple-mode.md](../user-guide/simple-mode.md)). To reach the station from outside
your home, read [remote-access.md](../user-guide/remote-access.md) first.

Without a `satwebreceiver.json` the defaults are used; the file appears when a setting is changed.

## Update and remove

A new version is installed over the old one and keeps everything: [update.md](update.md). Removing keeps the data unless you
ask otherwise: [uninstallation.md](uninstallation.md).

## When something goes wrong

| What you see | What to do |
|---|---|
| `package architecture (arm64) does not match system` | The other file is the right one, or the system is 32-bit ([before you start](#before-you-start)) |
| `Unable to locate package` | The `./` before the file name is missing |
| `Download is performed unsandboxed as root` | Harmless: `apt` could not read your folder with its own account and used another way |
| The browser does not open the page on the same computer | `systemctl status satwebreceiver`; then the log ([troubleshooting.md](troubleshooting.md)) |
| It opens on the station and not on the phone | Same network? On Windows, the [firewall](#windows). Write `http://`, the address and `:8790` |
| `--check` says another program holds the port | Stop it, or change `network.port` ([configuration.md](configuration.md)) |
| `--check` finds no receiver | Another USB port and cable; on Windows, the driver |
| `--check` finds the receiver and cannot open it | Unplug it and plug it in again, so that the new access rules apply |
| The receiver opens and gives no signal | Another program may be using it; then [troubleshooting.md](troubleshooting.md) |
| `written by a newer version` | [Data of a newer version](update.md#data-of-a-newer-version) |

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
