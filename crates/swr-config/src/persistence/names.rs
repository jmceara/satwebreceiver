// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixed names of the files kept beside the configuration file
//! (`docs/operations/recovery.md#file-names`).
//!
//! For a main file `<stem>.<ext>` (`satwebreceiver.json` by default):
//!
//! | File | Name |
//! |---|---|
//! | Previous good copy | `<stem>.previous.<ext>` |
//! | Preserved invalid file | `<stem>.invalid-<YYYYMMDDTHHMMSSZ>[-<n>].<ext>` |
//! | Preserved pre-migration file | `<stem>.v<version>.<ext>` |
//! | Recovery record | `<stem>.recovery.<ext>` |
//! | Temporary file of a save | `.<stem>.<ext>.tmp-<pid>-<n>` |

use std::path::{Path, PathBuf};

/// The names derived from one main configuration file. All live in its directory, so that every
/// rename stays on one file system.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileNames {
    main: PathBuf,
    dir: PathBuf,
    name: String,
    stem: String,
    extension: Option<String>,
}

impl FileNames {
    /// Names for the main file `main`.
    #[must_use]
    pub fn new(main: &Path) -> Self {
        let dir = match main.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        };
        let name = main
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let stem = main
            .file_stem()
            .map_or_else(|| name.clone(), |s| s.to_string_lossy().into_owned());
        let extension = main.extension().map(|e| e.to_string_lossy().into_owned());
        Self {
            main: main.to_path_buf(),
            dir,
            name,
            stem,
            extension,
        }
    }

    /// The configuration file.
    #[must_use]
    pub fn main(&self) -> &Path {
        &self.main
    }

    /// Directory of every file of the configuration.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The previous good copy.
    #[must_use]
    pub fn previous(&self) -> PathBuf {
        self.with("previous")
    }

    /// The recovery record.
    #[must_use]
    pub fn recovery(&self) -> PathBuf {
        self.with("recovery")
    }

    /// The preserved copy of a file of schema version `version`, taken before a migrated
    /// document replaced it.
    #[must_use]
    pub fn pre_migration(&self, version: u64) -> PathBuf {
        self.with(&format!("v{version}"))
    }

    /// The preserved invalid file found at `stamp` (`YYYYMMDDTHHMMSSZ`); `sequence` above 1 tells
    /// apart two files preserved in the same second.
    #[must_use]
    pub fn invalid(&self, stamp: &str, sequence: u32) -> PathBuf {
        if sequence <= 1 {
            self.with(&format!("invalid-{stamp}"))
        } else {
            self.with(&format!("invalid-{stamp}-{sequence}"))
        }
    }

    /// Whether `file_name` is a preserved invalid file of this configuration.
    #[must_use]
    pub fn is_invalid_copy(&self, file_name: &str) -> bool {
        let prefix = format!("{}.invalid-", self.stem);
        let suffix = self
            .extension
            .as_ref()
            .map_or_else(String::new, |e| format!(".{e}"));
        file_name.len() > prefix.len() + suffix.len()
            && file_name.starts_with(&prefix)
            && file_name.ends_with(&suffix)
    }

    /// Prefix of every temporary file written by a save of this configuration.
    #[must_use]
    pub fn temporary_prefix(&self) -> String {
        format!(".{}.tmp-", self.name)
    }

    fn with(&self, middle: &str) -> PathBuf {
        let name = match &self.extension {
            Some(extension) => format!("{}.{middle}.{extension}", self.stem),
            None => format!("{}.{middle}", self.stem),
        };
        self.dir.join(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_documented_scheme() {
        let names = FileNames::new(Path::new("/data/satwebreceiver.json"));
        assert_eq!(names.dir(), Path::new("/data"));
        assert_eq!(
            names.previous(),
            Path::new("/data/satwebreceiver.previous.json")
        );
        assert_eq!(
            names.recovery(),
            Path::new("/data/satwebreceiver.recovery.json")
        );
        assert_eq!(
            names.pre_migration(1),
            Path::new("/data/satwebreceiver.v1.json")
        );
        assert_eq!(
            names.invalid("20261111T120000Z", 1),
            Path::new("/data/satwebreceiver.invalid-20261111T120000Z.json")
        );
        assert_eq!(
            names.invalid("20261111T120000Z", 2),
            Path::new("/data/satwebreceiver.invalid-20261111T120000Z-2.json")
        );
        assert_eq!(names.temporary_prefix(), ".satwebreceiver.json.tmp-");
        assert!(names.is_invalid_copy("satwebreceiver.invalid-20261111T120000Z.json"));
        assert!(!names.is_invalid_copy("satwebreceiver.previous.json"));
        assert!(!names.is_invalid_copy("satwebreceiver.invalid-.json"));
    }

    #[test]
    fn a_file_without_extension_or_directory_still_gets_names() {
        let names = FileNames::new(Path::new("station"));
        assert_eq!(names.dir(), Path::new("."));
        assert_eq!(names.previous(), Path::new("./station.previous"));
        assert!(names.is_invalid_copy("station.invalid-20261111T120000Z"));
    }
}
