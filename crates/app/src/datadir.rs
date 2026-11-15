// SPDX-License-Identifier: GPL-3.0-or-later

//! Resolution and preparation of the data directory and the configuration path.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const PROBE_FILE: &str = ".write-probe";

/// Failure to prepare the data directory.
#[derive(Debug)]
pub struct DataDirError {
    path: PathBuf,
    action: &'static str,
    source: io::Error,
}

impl fmt::Display for DataDirError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "cannot {} data directory {}: {}",
            self.action,
            self.path.display(),
            self.source
        )
    }
}

impl std::error::Error for DataDirError {}

/// Resolved locations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// Absolute data directory.
    pub data_dir: PathBuf,
    /// Absolute configuration file path.
    pub config: PathBuf,
    /// Absolute products directory at startup (`storage.productsDir` resolved against the data
    /// directory).
    pub products_dir: PathBuf,
}

/// Makes a path absolute against the working directory without touching the file system.
///
/// # Errors
/// Returns an error when the working directory is needed and cannot be read.
pub fn absolute(path: &Path) -> io::Result<PathBuf> {
    std::path::absolute(path)
}

/// Creates the data directory when missing (owner and group only on Unix) and checks that it is
/// writable.
///
/// # Errors
/// Returns an error when the directory cannot be created or written.
pub fn prepare(path: &Path) -> Result<(), DataDirError> {
    let fail = |action, source| DataDirError {
        path: path.to_path_buf(),
        action,
        source,
    };
    create(path).map_err(|e| fail("create", e))?;
    let probe = path.join(PROBE_FILE);
    fs::write(&probe, b"").map_err(|e| fail("write to", e))?;
    fs::remove_file(&probe).map_err(|e| fail("clean up in", e))
}

#[cfg(unix)]
fn create(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o750)
        .create(path)
}

#[cfg(not(unix))]
fn create(path: &Path) -> io::Result<()> {
    // The directory inherits the access list of its parent; restricting it is part of
    // docs/security/hardening.md and of the packaging tasks.
    fs::create_dir_all(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_become_absolute() {
        assert!(absolute(Path::new("d")).unwrap().is_absolute());
        assert!(absolute(Path::new("d")).unwrap().ends_with("d"));
    }

    #[test]
    fn creates_missing_directory_and_leaves_no_probe() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("a").join("b");
        prepare(&target).unwrap();
        assert!(target.is_dir());
        assert!(!target.join(PROBE_FILE).exists());
        prepare(&target).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn created_directory_is_not_world_accessible() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("data");
        prepare(&target).unwrap();
        let mode = fs::metadata(&target).unwrap().permissions().mode();
        assert_eq!(mode & 0o007, 0);
    }

    #[test]
    fn unusable_location_is_an_error() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("file");
        fs::write(&file, b"x").unwrap();
        let err = prepare(&file.join("data")).unwrap_err();
        assert!(err.to_string().contains("cannot"));
    }
}
