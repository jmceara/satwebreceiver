// SPDX-License-Identifier: GPL-3.0-or-later

//! The permission audit of the data directory at start-up (task 122, control OPS-2).
//!
//! Secrets (configuration, credential and key files, the database, backups and their staging
//! directories) must be owner-only; data directories must have nothing for others. A path that is
//! too open produces one `Warning` that names it and the fix; nothing is changed and the start
//! goes on (the files that hold a secret and are read at start-up have their own refusal in the
//! module that reads them). On Windows the access list cannot be read here: the audit reports
//! nothing, and `docs/security/hardening.md` gives the `icacls` guidance.

use std::fs;
use std::path::{Path, PathBuf};

use swr_core::permissions::{Finding, Policy, check};

use crate::datadir::Paths;

/// Names inside the data directory that hold secrets.
const SECRET_DIRS: &[&str] = &[
    "secrets",
    "tls",
    swr_storage::backup::BACKUP_DIR,
    swr_storage::backup::STAGING_DIR,
    swr_storage::backup::UPLOAD_DIR,
];
/// Names inside the data directory that hold data.
const DATA_DIRS: &[&str] = &["logs"];
/// The SQLite companions of the database file.
const SQLITE_SUFFIXES: &[&str] = &["", "-wal", "-shm", "-journal"];
/// Files directly in the data directory that hold a secret.
const SECRET_FILES: &[&str] = &["setup-token"];

/// One path that is more open than its policy allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// The path.
    pub path: PathBuf,
    /// The mode found.
    pub mode: u32,
    /// The mode the policy asks at most.
    pub policy: Policy,
}

impl Issue {
    /// The fix, as a command for the log.
    #[must_use]
    pub fn fix(&self) -> String {
        let mode = match (self.policy, self.path.is_dir()) {
            (Policy::Secret, true) => "700",
            (Policy::Secret, false) => "600",
            (Policy::Data, true) => "750",
            (Policy::Data, false) => "640",
        };
        format!("chmod {mode} {}", self.path.display())
    }
}

fn push(issues: &mut Vec<Issue>, path: &Path, policy: Policy) {
    if let Finding::TooOpen(mode) = check(path, policy) {
        issues.push(Issue {
            path: path.to_path_buf(),
            mode,
            policy,
        });
    }
}

fn push_children(issues: &mut Vec<Issue>, directory: &Path, policy: Policy) {
    let Ok(listing) = fs::read_dir(directory) else {
        return;
    };
    for entry in listing.flatten().take(1000) {
        // A link is not followed: the audit is about the files the application wrote.
        if entry.file_type().is_ok_and(|kind| kind.is_file()) {
            push(issues, &entry.path(), policy);
        }
    }
}

/// Checks the sensitive paths of the station; the list is empty on Windows.
#[must_use]
pub fn audit(paths: &Paths, sqlite_file: &Path) -> Vec<Issue> {
    let mut issues = Vec::new();
    push(&mut issues, &paths.data_dir, Policy::Data);
    push(&mut issues, &paths.config, Policy::Secret);
    push(&mut issues, &paths.products_dir, Policy::Data);
    for name in SECRET_DIRS {
        let dir = paths.data_dir.join(name);
        push(&mut issues, &dir, Policy::Secret);
        push_children(&mut issues, &dir, Policy::Secret);
    }
    for name in DATA_DIRS {
        let dir = paths.data_dir.join(name);
        push(&mut issues, &dir, Policy::Data);
        push_children(&mut issues, &dir, Policy::Data);
    }
    for name in SECRET_FILES {
        push(&mut issues, &paths.data_dir.join(name), Policy::Secret);
    }
    for suffix in SQLITE_SUFFIXES {
        let mut name = sqlite_file.as_os_str().to_os_string();
        name.push(suffix);
        push(&mut issues, Path::new(&name), Policy::Secret);
    }
    issues
}

/// Runs the audit and logs one warning per path.
pub fn report(paths: &Paths, sqlite_file: &Path) {
    for issue in audit(paths, sqlite_file) {
        swr_logging::security!(
            warn,
            mode = format!("{:03o}", issue.mode).as_str(),
            "file permissions are wider than the policy for {}; run: {}",
            issue.path.display(),
            issue.fix()
        );
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn set(path: &Path, mode: u32) {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn open_secrets_are_reported_and_tight_ones_are_not() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().to_path_buf();
        set(&data, 0o750);
        fs::create_dir(data.join("secrets")).unwrap();
        set(&data.join("secrets"), 0o700);
        fs::write(data.join("secrets/database-password"), b"x").unwrap();
        set(&data.join("secrets/database-password"), 0o644);
        fs::write(data.join("satwebreceiver.json"), b"{}").unwrap();
        set(&data.join("satwebreceiver.json"), 0o600);
        fs::write(data.join("metadata.sqlite"), b"").unwrap();
        set(&data.join("metadata.sqlite"), 0o640);
        let paths = Paths {
            data_dir: data.clone(),
            config: data.join("satwebreceiver.json"),
            products_dir: data.join("products"),
        };
        let issues = audit(&paths, &data.join("metadata.sqlite"));
        let names: Vec<_> = issues
            .iter()
            .map(|i| i.path.file_name().unwrap().to_str().unwrap().to_owned())
            .collect();
        assert_eq!(names, ["database-password", "metadata.sqlite"]);
        assert!(issues[0].fix().starts_with("chmod 600 "));
    }
}
