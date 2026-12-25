# Packages

What an end user installs: a Debian package or a Windows installer, or the portable archive of each
system. How the archives are built is in
[release-artifacts.md](../development/release-artifacts.md); publishing is task 174.

| Platform | Package | Portable |
|---|---|---|
| Debian 11 and later, Raspberry Pi OS 64-bit, Ubuntu 22.04 and later (ARM64) | `satwebreceiver_<version>_arm64.deb` | `satwebreceiver-<version>-linux-arm64.tar.gz` |
| The same systems (x86_64) | `satwebreceiver_<version>_amd64.deb` | `satwebreceiver-<version>-linux-x86_64.tar.gz` |
| Windows 10 and 11, 64-bit | `satwebreceiver-<version>-windows-x86_64.msi` | `satwebreceiver-<version>-windows-x86_64.zip` |

`<version>` is `MAJOR.MINOR.PATCH.BUILD`. Each file has a `.sha256`. A package is made **from the
portable archive** (`scripts/build-deb.sh`, `scripts/build-msi.ps1`), so both hold the same program,
libraries and licences; nothing is compiled again. The build scripts of the archives call them.

## Default configuration

No package holds a `satwebreceiver.json`: without the file the program uses its own defaults, so there
is one source for them; the file appears when a setting is changed. The listen address is therefore the one of
[ADR-031](../architecture/decisions/ADR-031-open-network-access-by-default.md): every address of the
computer, open until the first administrator exists. A package limited to this computer would make a
new Raspberry Pi without a screen unreachable, which is why that decision was taken. To limit it,
set `network.listenAddress` to `127.0.0.1` ([configuration.md](configuration.md)).

## Debian package

| Path | Content |
|---|---|
| `/usr/bin/satwebreceiver` | Link to the program |
| `/usr/lib/satwebreceiver/` | The program and, in `lib/`, the USB libraries it was built with |
| `/usr/lib/udev/rules.d/70-satwebreceiver.rules` | Access to the Airspy and RTL-SDR receivers for the group `plugdev` and for who sits at the computer |
| `/usr/lib/systemd/system/satwebreceiver.service` | The service ([installation.md](installation.md)) |
| `/usr/share/doc/satwebreceiver/` | `copyright`, `licenses/`, `BUILD-INFO`, `changelog.gz` |
| `/usr/share/man/man1/satwebreceiver.1.gz` | Manual page |

- **Dependencies:** `libc6`, `libgcc-s1`, `libudev1` and `adduser`. The USB libraries are bundled
  ([why](../development/release-artifacts.md#decisions)); `ffmpeg` is only suggested (MP4 export).
- **Installation script:** creates the system account `satwebreceiver` (no shell, member of
  `plugdev`) and its data directory `/var/lib/satwebreceiver` (`0750`), asks udev to read the rules
  again, and enables and starts the service. It resets no device and can run twice; a service the
  administrator disabled stays disabled.
- **Removal:** the service stops and every file of the package goes; the account and the data stay
  (task 142).

## Windows installer

Windows Installer (MSI) for the whole computer, in `C:\Program Files\SatWebReceiver`, with the service
`SatWebReceiver`, its data in `C:\ProgramData\SatWebReceiver` and one entry in the start menu, *Open
SatWebReceiver in the browser* ([installation.md](installation.md#windows)). It installs no driver
([windows-usb-drivers.md](windows-usb-drivers.md)) and changes no firewall rule.

- **Silent:** `msiexec /i <package.msi> /qn` from an elevated prompt.
- **Version:** Windows Installer compares three numbers, so it receives `MAJOR.MINOR.BUILD` (the build
  number never goes backwards, [ADR-012](../architecture/decisions/ADR-012-version-and-build-number.md))
  and the name shows the full version. A newer package replaces the installed one; an older one is refused.
- **Not signed:** Windows shows a warning for an unknown publisher (task 174).
- **Tool:** WiX 5.0.2, evaluated in
  [dependencies.md](../development/dependencies.md#windows-installer-tool-task-139). It is downloaded
  from nuget.org, pinned by SHA-256, and installed nowhere.

## Checks

| Script | What it verifies |
|---|---|
| `scripts/test-deb.sh <deb> --lint` | `lintian` of Debian 13: no error, no warning |
| `scripts/test-deb.sh <deb> --image <image> [--platform linux/arm64]` | In a new container: installation with its dependencies, the account, the data directory, the rules, the service enabled, the bundled libraries, `--check`, root refused, the interface served by the unprivileged account, removal without leftovers and with the data kept. A container has no systemd, so the service itself is verified on a machine |
| `scripts/test-deb-upgrade.sh <old deb> <new deb> --image <image>` | The new package over the old one, with a station whose database has schema 12: settings, accounts and products kept, the copy before the change, data of a newer version refused, the way back ([update.md](update.md)). Not in the workflow: it needs an older package |
| `scripts/build-msi.ps1` | The consistency rules of Windows Installer (ICE) after each build |
| `scripts/test-msi.ps1 <msi> -Archive <zip>` | Extracts without installing: every file equal to the archive, name, shortcut, account of the service |
| the same with `-Install` | Installs; the service answers, its account, the access list of the data, `--check`; removes and the data is kept; elevated prompt of a disposable system only |

`.github/workflows/release-builds.yml` runs all of them. It has never run (no CI service is connected).
