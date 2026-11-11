// SPDX-License-Identifier: GPL-3.0-or-later

//! The copies kept beside the configuration: the previous good copy (written by every save,
//! from the file that was in use), the preserved invalid files and the pre-migration copies.

use std::fs;
use std::io;
use std::path::PathBuf;

use super::names::FileNames;

/// Most preserved invalid files kept. Below it none is removed; beyond it the oldest is removed
/// and the removal is logged (a bounded directory, `docs/security/baseline.md`).
pub const MAX_PRESERVED_INVALID: usize = 10;

/// Most files preserved in the same second before giving up.
const MAX_SAME_SECOND: u32 = 100;

/// Moves the invalid main file aside under its timestamped name, without reading or changing its
/// content, and makes the rename durable. Returns the new path.
pub(crate) fn preserve_invalid(names: &FileNames, stamp: &str) -> io::Result<PathBuf> {
    let target = (1..=MAX_SAME_SECOND)
        .map(|sequence| names.invalid(stamp, sequence))
        .find(|candidate| !candidate.exists())
        .ok_or_else(|| io::Error::new(io::ErrorKind::AlreadyExists, "no free preserved name"))?;
    fs::rename(names.main(), &target)?;
    sync_dir(names);
    Ok(target)
}

/// Removes the oldest preserved invalid files beyond [`MAX_PRESERVED_INVALID`]. Returns the
/// names removed and those that could not be removed.
pub(crate) fn prune_invalid(names: &FileNames) -> (Vec<String>, Vec<(String, io::Error)>) {
    let mut copies: Vec<(String, PathBuf)> = fs::read_dir(names.dir())
        .map(|entries| {
            entries
                .flatten()
                .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
                .filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    names.is_invalid_copy(&name).then(|| (name, entry.path()))
                })
                .collect()
        })
        .unwrap_or_default();
    // The UTC stamp in the name orders the files by age.
    copies.sort();
    let excess = copies.len().saturating_sub(MAX_PRESERVED_INVALID);
    let mut removed = Vec::new();
    let mut failed = Vec::new();
    for (name, path) in copies.into_iter().take(excess) {
        match fs::remove_file(&path) {
            Ok(()) => removed.push(name),
            Err(error) => failed.push((name, error)),
        }
    }
    (removed, failed)
}

/// Best effort flush of the directory entry after a rename that is not part of a save.
fn sync_dir(names: &FileNames) {
    #[cfg(unix)]
    {
        if let Ok(dir) = fs::File::open(names.dir()) {
            let _ = dir.sync_all();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = names;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_invalid_file_is_moved_unchanged_and_names_never_collide() {
        let dir = tempfile::tempdir().unwrap();
        let names = FileNames::new(&dir.path().join("satwebreceiver.json"));
        fs::write(names.main(), b"\xff{").unwrap();
        let first = preserve_invalid(&names, "20261111T120000Z").unwrap();
        assert!(!names.main().exists());
        assert_eq!(fs::read(&first).unwrap(), b"\xff{");
        fs::write(names.main(), b"second").unwrap();
        let second = preserve_invalid(&names, "20261111T120000Z").unwrap();
        assert_ne!(first, second);
        assert_eq!(fs::read(&second).unwrap(), b"second");
    }

    #[test]
    fn only_the_oldest_beyond_the_maximum_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let names = FileNames::new(&dir.path().join("satwebreceiver.json"));
        for day in 1..=MAX_PRESERVED_INVALID {
            fs::write(names.invalid(&format!("202611{day:02}T000000Z"), 1), b"x").unwrap();
        }
        assert_eq!(prune_invalid(&names).0, Vec::<String>::new());
        fs::write(names.invalid("20261130T000000Z", 1), b"x").unwrap();
        fs::write(names.previous(), b"{}").unwrap();
        let (removed, failed) = prune_invalid(&names);
        assert_eq!(removed, ["satwebreceiver.invalid-20261101T000000Z.json"]);
        assert_eq!(failed.len(), 0);
        assert!(names.previous().exists());
    }
}
