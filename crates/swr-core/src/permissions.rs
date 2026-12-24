// SPDX-License-Identifier: GPL-3.0-or-later

//! Permission checks of sensitive files and directories (task 122, control OPS-2).
//!
//! On Unix the check is the mode: nothing for group or others on a secret (`0600`, `0700`), and
//! nothing for others on the data (`0640`, `0750`). On Windows the access list is the one of the
//! data directory and cannot be read without the security API; the check reports
//! [`Finding::NotChecked`] and `docs/security/hardening.md` gives the `icacls` guidance.

use std::fs;
use std::io;
use std::path::Path;

/// How strict a path must be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    /// Owner only: no access for group or others (`0600` file, `0700` directory).
    Secret,
    /// No access for others (`0640` file, `0750` directory).
    Data,
}

/// The result of checking one path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finding {
    /// The permissions satisfy the policy.
    Ok,
    /// The path is more open than the policy; the mode found (Unix, low 9 bits).
    TooOpen(u32),
    /// Nothing exists at the path.
    Missing,
    /// The platform has no mode to check (Windows).
    NotChecked,
}

/// Creates `path` and the missing parents under the data policy: mode `0750` on Unix whatever the
/// umask allows (the umask can only remove more), the access list of the parent elsewhere. A
/// directory that exists is left as it is: an existing installation is never changed silently
/// (the audit warns, `docs/security/hardening.md` gives the `chmod`).
///
/// # Errors
/// Returns the I/O error when a directory cannot be created.
pub fn create_data_dirs(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o750)
            .create(path)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(path)
    }
}

/// Checks `path` against `policy`. A symbolic link is checked as what it names would be, so the
/// finding is about the target.
#[must_use]
pub fn check(path: &Path, policy: Policy) -> Finding {
    let Ok(metadata) = fs::metadata(path) else {
        return Finding::Missing;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = metadata.permissions().mode() & 0o777;
        let forbidden = match policy {
            Policy::Secret => 0o077,
            Policy::Data => 0o007,
        };
        if mode & forbidden == 0 {
            Finding::Ok
        } else {
            Finding::TooOpen(mode)
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (metadata, policy);
        Finding::NotChecked
    }
}

/// Removes the access `policy` forbids (Unix only; other platforms do nothing).
///
/// # Errors
///
/// The error of the permission change.
pub fn restrict(path: &Path, policy: Policy) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let metadata = fs::metadata(path)?;
        let forbidden = match policy {
            Policy::Secret => 0o077,
            Policy::Data => 0o007,
        };
        let mode = metadata.permissions().mode() & 0o7777;
        if mode & forbidden != 0 {
            fs::set_permissions(path, fs::Permissions::from_mode(mode & !forbidden))?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = (path, policy);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_path_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            check(&dir.path().join("none"), Policy::Secret),
            Finding::Missing
        );
    }

    #[cfg(unix)]
    #[test]
    fn modes_are_checked_against_the_policy_and_restricted() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("f");
        fs::write(&file, b"x").unwrap();
        let set = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
        set(0o600);
        assert_eq!(check(&file, Policy::Secret), Finding::Ok);
        set(0o640);
        assert_eq!(check(&file, Policy::Secret), Finding::TooOpen(0o640));
        assert_eq!(check(&file, Policy::Data), Finding::Ok);
        set(0o644);
        assert_eq!(check(&file, Policy::Data), Finding::TooOpen(0o644));
        restrict(&file, Policy::Data).unwrap();
        assert_eq!(check(&file, Policy::Data), Finding::Ok);
        assert_eq!(check(&file, Policy::Secret), Finding::TooOpen(0o640));
        restrict(&file, Policy::Secret).unwrap();
        assert_eq!(check(&file, Policy::Secret), Finding::Ok);
    }

    #[cfg(not(unix))]
    #[test]
    fn windows_is_not_checked() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(check(dir.path(), Policy::Secret), Finding::NotChecked);
        restrict(dir.path(), Policy::Secret).unwrap();
    }
}
