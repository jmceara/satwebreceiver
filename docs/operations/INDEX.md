# Operations — index

Installation, configuration, backup and diagnostics of the station, for those who administer the
system.

| Document | Purpose | Consult when |
|---|---|---|
| [packaging.md](packaging.md) | The Debian package, the Windows installer and the portable archives: what each one installs and where, the default configuration, versions, and the checks of a package | Building, checking or changing a package |
| [installation.md](installation.md) | The installed station: the service on Linux and Windows, its account and directories, the first access, `--check`, another disk for the data | After installing a package; the service does not start |
| [update.md](update.md) | Installing a new version over the old one, what its first start changes, and going back | Before an update, or when the program refuses data of a newer version |
| [uninstallation.md](uninstallation.md) | Removing the program and keeping, or deleting, the data | Before removing the station |
| [configuration.md](configuration.md) | Reference for `satwebreceiver.json`: location, sections and options, defaults, environment variables, precedence, schema versions |
| [compatibility.md](compatibility.md) | Which satellite transmissions the station declares compatible, the test behind each (Level 2 required), and what a Meteor-M real-pass test must record | Checking whether a satellite is supported; recording a real-signal test |
| [animation-export.md](animation-export.md) | The animation export: GIF always, MP4 through an `ffmpeg` program you install (per platform), the limits, and the reasons MP4 can be unsupported | Enabling MP4; an export that fails or is refused |
| [backup.md](backup.md) | Backups of the settings and the database: what they hold, where they live, the schedule and kept count, the validation chain of a verification or restore, the transactional restore with rollback, the archive format and limits | Making, verifying or restoring a backup; checking why a file was refused |
| [storage.md](storage.md) | The file layout of the data root, file names, how a file is written and referenced, immutable originals, the disk-space guard, the storage status | Finding received products; a Warning or Error of the storage; choosing the products folder |
| [retention.md](retention.md) | Retention policies of received files: the guarantees (nothing deleted without an enabled policy, preview before enabling), the policy options, what is selected and protected, a run, the audit and the history | Freeing space on purpose; checking what a policy removed |
| [recovery.md](recovery.md) | Atomic saves of the configuration, the invalid configuration at startup (preserved file, fallback, recovery record), file names; the recovery after an unexpected shutdown (run marker, second instance, verification sequence, incomplete files, operating state, crash loop, report) | A warning about a recovered configuration; checking the files beside `satwebreceiver.json`; a recovery report on the Dashboard or a refused second start | Configuring the station |
| [windows-usb-drivers.md](windows-usb-drivers.md) | WinUSB for the Airspy and RTL-SDR on Windows, installed with Zadig, and how to check it | A receiver does not appear on Windows |
| [remote-receivers.md](remote-receivers.md) | Serving a receiver from another computer: `rtl_tcp` and SpyServer on a Raspberry Pi as a service, firewall, VPN or SSH tunnel, bandwidth, what the station does when a host is off, several sources at once and the limits | Setting up a remote receiver; a remote reception that waits |
| [troubleshooting.md](troubleshooting.md) | Where the log is, what to look at first for each symptom, the diagnostic bundle for a support request, and reading the files when the interface cannot be reached | Something fails and you need to know why |

Related: requirements in [../requirements/configuration.md](../requirements/configuration.md) and
[../requirements/backup.md](../requirements/backup.md); operator guide in
[../user-guide/](../user-guide/INDEX.md).
