// SPDX-License-Identifier: GPL-3.0-or-later

//! Build-number counter (ADR-012). Shared by `build.rs` and, for its tests, by the application
//! crate, through `#[path]`; it depends on the standard library only.

// Included by the build script, which uses only part of it.
#![allow(dead_code)]

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Lowest number ever seeded: the first allocation of a new counter is `FLOOR + 1` (or one above
/// any number already used, see [`resolve`]).
pub const FLOOR: u64 = 1000;

/// Where a build number came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// `SWR_BUILD_NUMBER` was set (allocated elsewhere, for example by `scripts/next-build-number.py`
    /// or by CI).
    Environment,
    /// Per-user counter file.
    Counter,
    /// The counter could not be used; the number is 0.
    Failed,
}

/// Location of the per-user counter file (ADR-012), never inside a working tree.
///
/// `SWR_BUILD_COUNTER_FILE` wins; then `%LOCALAPPDATA%\SatWebReceiver\build-number` on Windows and
/// `$XDG_DATA_HOME/SatWebReceiver/build-number` or `~/.local/share/SatWebReceiver/build-number`
/// elsewhere. `None` when the environment gives no place.
pub fn counter_path(
    explicit: Option<&str>,
    local_app_data: Option<&str>,
    xdg_data_home: Option<&str>,
    home: Option<&str>,
    windows: bool,
) -> Option<PathBuf> {
    let set = |v: Option<&str>| {
        v.map(str::trim)
            .filter(|t| !t.is_empty())
            .map(PathBuf::from)
    };
    if let Some(path) = set(explicit) {
        return Some(path);
    }
    let base = if windows {
        set(local_app_data)?
    } else {
        set(xdg_data_home).or_else(|| set(home).map(|h| h.join(".local").join("share")))?
    };
    Some(base.join("SatWebReceiver").join("build-number"))
}

/// A number handed out by the counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allocation {
    /// The build number.
    pub number: u64,
    /// The counter file was empty or new and was seeded from the floor.
    pub seeded: bool,
}

/// Resolves the build number.
///
/// `env_value` is `SWR_BUILD_NUMBER`; a valid value is used unchanged and the counter is left
/// alone. Otherwise the counter file is incremented under an exclusive lock, or only read when
/// `freeze` is set. `floor` is the highest number known to be used already (for example the one of
/// the previous per-checkout counter); a new counter starts above `max(FLOOR, floor)`. Any failure
/// yields `(0, Source::Failed)` and a warning message.
pub fn resolve(
    env_value: Option<&str>,
    file: Option<&Path>,
    floor: u64,
    freeze: bool,
) -> (u64, Source, Option<String>) {
    if let Some(text) = env_value.map(str::trim).filter(|t| !t.is_empty()) {
        return match text.parse::<u64>() {
            Ok(n) => (n, Source::Environment, None),
            Err(_) => (
                0,
                Source::Failed,
                Some(format!("SWR_BUILD_NUMBER is not a number: {text:?}")),
            ),
        };
    }
    let Some(file) = file else {
        return (
            0,
            Source::Failed,
            Some("build counter unavailable: no per-user data folder".to_owned()),
        );
    };
    match next(file, floor, freeze) {
        Ok(a) => (
            a.number,
            Source::Counter,
            a.seeded.then(|| {
                format!(
                    "build counter {} was empty and started above {}; a build on another host or \
                     in an archive must receive the number with SWR_BUILD_NUMBER \
                     (scripts/next-build-number.py)",
                    file.display(),
                    a.number.saturating_sub(1)
                )
            }),
        ),
        Err(error) => (
            0,
            Source::Failed,
            Some(format!("build counter unavailable: {error}")),
        ),
    }
}

/// Increments (or, when frozen, reads) the counter file; the number never goes backwards.
pub fn next(file: &Path, floor: u64, freeze: bool) -> std::io::Result<Allocation> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut handle: File = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(file)?;
    handle.lock()?;
    let result = update(&mut handle, floor, freeze);
    let _ = handle.unlock();
    result
}

fn update(file: &mut File, floor: u64, freeze: bool) -> std::io::Result<Allocation> {
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    let (last, seeded) = match text.trim() {
        "" => (FLOOR.max(floor), true),
        t => (
            t.parse::<u64>().map_err(|e| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("invalid counter: {e}"),
                )
            })?,
            false,
        ),
    };
    if freeze {
        return Ok(Allocation {
            number: last,
            seeded: false,
        });
    }
    let value = last + 1;
    file.seek(SeekFrom::Start(0))?;
    file.set_len(0)?;
    file.write_all(value.to_string().as_bytes())?;
    file.flush()?;
    Ok(Allocation {
        number: value,
        seeded,
    })
}

/// Highest number of the previous per-checkout counter (`.build/build-number`), or 0.
pub fn legacy_floor(root: &Path) -> u64 {
    fs::read_to_string(root.join(".build").join("build-number"))
        .ok()
        .and_then(|t| t.trim().parse().ok())
        .unwrap_or(0)
}

/// Short anonymized tag (`h` + 5 hex digits) from a machine identifier; never the host name.
pub fn host_tag(machine_id: &str) -> String {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    "swr-host-tag".hash(&mut hasher);
    machine_id.trim().hash(&mut hasher);
    format!("h{:05x}", hasher.finish() & 0xf_ffff)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("nested").join("build-number")
    }

    #[test]
    fn new_counter_starts_above_the_floor_then_increments() {
        let dir = tempfile::tempdir().unwrap();
        let f = file(&dir);
        let first = next(&f, 0, false).unwrap();
        assert_eq!(
            first,
            Allocation {
                number: FLOOR + 1,
                seeded: true
            }
        );
        assert_eq!(next(&f, 0, false).unwrap().number, FLOOR + 2);
        assert!(!next(&f, 0, false).unwrap().seeded);
    }

    #[test]
    fn seed_is_above_any_number_already_used() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(next(&file(&dir), 1411, false).unwrap().number, 1412);
    }

    #[test]
    fn counter_never_goes_backwards_when_the_floor_is_lower() {
        let dir = tempfile::tempdir().unwrap();
        let f = file(&dir);
        fs::create_dir_all(f.parent().unwrap()).unwrap();
        fs::write(&f, "5000").unwrap();
        assert_eq!(next(&f, 1411, false).unwrap().number, 5001);
    }

    #[test]
    fn freeze_reads_without_incrementing() {
        let dir = tempfile::tempdir().unwrap();
        let f = file(&dir);
        assert_eq!(next(&f, 0, true).unwrap().number, FLOOR);
        next(&f, 0, false).unwrap();
        assert_eq!(next(&f, 0, true).unwrap().number, FLOOR + 1);
        assert_eq!(next(&f, 0, true).unwrap().number, FLOOR + 1);
    }

    #[test]
    fn environment_overrides_and_leaves_the_counter_alone() {
        let dir = tempfile::tempdir().unwrap();
        let f = file(&dir);
        let (n, source, warning) = resolve(Some("4521"), Some(&f), 0, false);
        assert_eq!((n, source, warning), (4521, Source::Environment, None));
        assert!(!f.exists());
    }

    #[test]
    fn empty_environment_falls_back_to_the_counter() {
        let dir = tempfile::tempdir().unwrap();
        let f = file(&dir);
        let (n, source, warning) = resolve(Some("  "), Some(&f), 0, false);
        assert_eq!((n, source), (FLOOR + 1, Source::Counter));
        assert!(warning.unwrap().contains("SWR_BUILD_NUMBER"));
        let (n, _, warning) = resolve(None, Some(&f), 0, false);
        assert_eq!(n, FLOOR + 2);
        assert!(warning.is_none());
    }

    #[test]
    fn invalid_environment_value_warns_and_uses_zero() {
        let dir = tempfile::tempdir().unwrap();
        let (n, source, warning) = resolve(Some("abc"), Some(&file(&dir)), 0, false);
        assert_eq!((n, source), (0, Source::Failed));
        assert!(warning.is_some());
    }

    #[test]
    fn unreadable_counter_never_fails_the_build() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("build-number");
        fs::write(&f, "not a number").unwrap();
        let (n, source, warning) = resolve(None, Some(&f), 0, false);
        assert_eq!((n, source), (0, Source::Failed));
        assert!(warning.unwrap().contains("counter"));
        // The parent path is a regular file: it cannot be created as a directory.
        let plain = dir.path().join("plain");
        fs::write(&plain, "x").unwrap();
        assert_eq!(
            resolve(None, Some(&plain.join("n")), 0, false).1,
            Source::Failed
        );
        assert_eq!(resolve(None, None, 0, false).1, Source::Failed);
    }

    #[test]
    fn parallel_threads_never_share_a_number() {
        let dir = tempfile::tempdir().unwrap();
        let f = file(&dir);
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let f = f.clone();
                std::thread::spawn(move || {
                    (0..10)
                        .map(|_| next(&f, 0, false).unwrap().number)
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut all: Vec<u64> = handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect();
        all.sort_unstable();
        assert_eq!(all, (FLOOR + 1..=FLOOR + 80).collect::<Vec<_>>());
    }

    #[test]
    fn path_prefers_the_explicit_value_then_the_user_data_folder() {
        let p = |a, l, x, h, w| counter_path(a, l, x, h, w);
        assert_eq!(
            p(Some("/c/n"), None, None, None, false),
            Some(PathBuf::from("/c/n"))
        );
        assert_eq!(
            p(None, Some("C:/L"), None, None, true),
            Some(PathBuf::from("C:/L/SatWebReceiver/build-number"))
        );
        assert_eq!(
            p(None, None, Some("/x"), Some("/h"), false),
            Some(PathBuf::from("/x/SatWebReceiver/build-number"))
        );
        assert_eq!(
            p(None, None, None, Some("/h"), false),
            Some(PathBuf::from("/h/.local/share/SatWebReceiver/build-number"))
        );
        assert_eq!(p(Some(" "), None, None, None, true), None);
    }

    #[test]
    fn legacy_floor_reads_the_previous_counter() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(legacy_floor(dir.path()), 0);
        fs::create_dir_all(dir.path().join(".build")).unwrap();
        fs::write(dir.path().join(".build").join("build-number"), "1411\n").unwrap();
        assert_eq!(legacy_floor(dir.path()), 1411);
    }

    #[test]
    fn host_tag_is_stable_short_and_anonymous() {
        let tag = host_tag("0123-machine-id");
        assert_eq!(tag, host_tag(" 0123-machine-id\n"));
        assert_eq!(tag.len(), 6);
        assert!(tag.starts_with('h'));
        assert_ne!(tag, host_tag("other-machine"));
        assert!(!tag.contains("machine"));
    }
}
