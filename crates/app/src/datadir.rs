// SPDX-License-Identifier: GPL-3.0-or-later

//! Resolution and preparation of the data directory and the configuration path.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Default data directory, relative to the working directory.
pub const DEFAULT_DATA_DIR: &str = "data";
/// Default configuration file name, inside the data directory.
pub const DEFAULT_CONFIG_FILE: &str = "satwebreceiver.json";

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
}

/// Resolves both paths to absolute paths without touching the file system.
///
/// # Errors
/// Returns an error when the working directory is needed and cannot be read.
pub fn resolve(data_dir: Option<&Path>, config: Option<&Path>) -> io::Result<Paths> {
    let data_dir = std::path::absolute(data_dir.unwrap_or(Path::new(DEFAULT_DATA_DIR)))?;
    let config = match config {
        Some(path) => std::path::absolute(path)?,
        None => data_dir.join(DEFAULT_CONFIG_FILE),
    };
    Ok(Paths { data_dir, config })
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
    fn defaults_are_absolute_and_config_lives_in_data_dir() {
        let paths = resolve(None, None).unwrap();
        assert!(paths.data_dir.is_absolute());
        assert!(paths.data_dir.ends_with(DEFAULT_DATA_DIR));
        assert_eq!(paths.config, paths.data_dir.join(DEFAULT_CONFIG_FILE));
    }

    #[test]
    fn explicit_paths_are_made_absolute() {
        let paths = resolve(Some(Path::new("d")), Some(Path::new("c.json"))).unwrap();
        assert!(paths.data_dir.is_absolute() && paths.config.is_absolute());
        assert!(paths.config.ends_with("c.json"));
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
