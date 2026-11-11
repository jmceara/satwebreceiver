// SPDX-License-Identifier: GPL-3.0-or-later

//! Build-number counter (ADR-012). Shared by `build.rs` and, for its tests, by the application
//! crate, through `#[path]`; it depends on the standard library only.

// Included by the build script, which uses only part of it.
#![allow(dead_code)]

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

/// Where a build number came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// `SWR_BUILD_NUMBER` was set (official build).
    Environment,
    /// Per-host counter file.
    Counter,
    /// The counter could not be used; the number is 0.
    Failed,
}

/// Resolves the build number.
///
/// `env_value` is `SWR_BUILD_NUMBER`; a valid value is used unchanged. Otherwise the counter file
/// `<dir>/build-number` is incremented under an exclusive lock (created with 1 when absent), or only
/// read when `freeze` is set. Any failure yields `(0, Source::Failed)` and a warning message.
pub fn resolve(env_value: Option<&str>, dir: &Path, freeze: bool) -> (u64, Source, Option<String>) {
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
    match next(dir, freeze) {
        Ok(n) => (n, Source::Counter, None),
        Err(error) => (
            0,
            Source::Failed,
            Some(format!("build counter unavailable: {error}")),
        ),
    }
}

/// Increments (or, when frozen, reads) the counter in `<dir>/build-number`.
pub fn next(dir: &Path, freeze: bool) -> std::io::Result<u64> {
    fs::create_dir_all(dir)?;
    let mut file: File = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("build-number"))?;
    file.lock()?;
    let result = update(&mut file, freeze);
    let _ = file.unlock();
    result
}

fn update(file: &mut File, freeze: bool) -> std::io::Result<u64> {
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    let current = match text.trim() {
        "" => 0,
        t => t.parse::<u64>().map_err(|e| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("invalid counter: {e}"),
            )
        })?,
    };
    if freeze {
        return Ok(current);
    }
    let value = current + 1;
    file.seek(SeekFrom::Start(0))?;
    file.set_len(0)?;
    file.write_all(value.to_string().as_bytes())?;
    file.flush()?;
    Ok(value)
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

    #[test]
    fn created_with_one_then_incremented() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(next(dir.path(), false).unwrap(), 1);
        assert_eq!(next(dir.path(), false).unwrap(), 2);
        assert_eq!(next(dir.path(), false).unwrap(), 3);
    }

    #[test]
    fn freeze_reads_without_incrementing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(next(dir.path(), true).unwrap(), 0);
        next(dir.path(), false).unwrap();
        assert_eq!(next(dir.path(), true).unwrap(), 1);
        assert_eq!(next(dir.path(), true).unwrap(), 1);
    }

    #[test]
    fn environment_overrides_and_leaves_the_counter_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (n, source, warning) = resolve(Some("4521"), dir.path(), false);
        assert_eq!((n, source, warning), (4521, Source::Environment, None));
        assert!(!dir.path().join("build-number").exists());
    }

    #[test]
    fn empty_environment_falls_back_to_the_counter() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(resolve(Some("  "), dir.path(), false).0, 1);
        assert_eq!(resolve(None, dir.path(), false).0, 2);
    }

    #[test]
    fn invalid_environment_value_warns_and_uses_zero() {
        let dir = tempfile::tempdir().unwrap();
        let (n, source, warning) = resolve(Some("abc"), dir.path(), false);
        assert_eq!((n, source), (0, Source::Failed));
        assert!(warning.is_some());
    }

    #[test]
    fn unreadable_counter_never_fails_the_build() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("build-number"), "not a number").unwrap();
        let (n, source, warning) = resolve(None, dir.path(), false);
        assert_eq!((n, source), (0, Source::Failed));
        assert!(warning.unwrap().contains("counter"));
        // The directory path is a regular file: it cannot be created as a directory.
        let file = dir.path().join("plain");
        fs::write(&file, "x").unwrap();
        assert_eq!(resolve(None, &file, false).1, Source::Failed);
    }

    #[test]
    fn parallel_threads_never_share_a_number() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_path_buf();
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let path = path.clone();
                std::thread::spawn(move || {
                    (0..10)
                        .map(|_| next(&path, false).unwrap())
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut all: Vec<u64> = handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect();
        all.sort_unstable();
        assert_eq!(all, (1..=80).collect::<Vec<_>>());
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
