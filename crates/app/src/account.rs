// SPDX-License-Identifier: GPL-3.0-or-later

//! The account of the process (control OPS-1): the station never runs as the superuser.

/// Said when the superuser starts the program.
pub const REFUSAL: &str = "the station does not run as root: start it as a normal user, or as the service account \
     (sudo systemctl start satwebreceiver, or sudo -u satwebreceiver satwebreceiver ...)";

/// Whether the effective user is the superuser. The owner of `/proc/self` is the effective user of
/// the process; where it cannot be read, nothing is refused.
#[cfg(target_os = "linux")]
#[must_use]
pub fn is_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").is_ok_and(|found| found.uid() == 0)
}

/// Windows: an elevated process is not refused (`docs/security/hardening.md`).
#[cfg(not(target_os = "linux"))]
#[must_use]
pub fn is_root() -> bool {
    false
}
