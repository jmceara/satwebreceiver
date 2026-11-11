// SPDX-License-Identifier: GPL-3.0-or-later

//! Atomic replacement of a file: a temporary file in the same directory, flushed to stable
//! storage, renamed over the target, then the rename made durable.
//!
//! At every instant the target is either the complete old content or the complete new content.
//! A temporary file left by a crash has a fixed prefix and is removed at the next start
//! ([`remove_leftovers`]).

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use super::names::FileNames;

/// A step of the write sequence, where a test may inject a failure
/// ([`ConfigStore::inject_fault`](super::ConfigStore::inject_fault)).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteStep {
    /// The content is in the temporary file, not yet flushed to disk.
    BeforeFlush,
    /// The temporary file is durable; the current file is not yet copied to the previous good
    /// copy.
    BeforePreviousCopy,
    /// The previous good copy is in place; the temporary file is not yet renamed.
    BeforeRename,
    /// The temporary file replaced the main file; the directory entry is not yet flushed.
    AfterRename,
}

/// Failure of [`replace`].
#[derive(Debug)]
pub(crate) struct WriteFailure {
    /// File whose step failed.
    pub path: PathBuf,
    /// Cause.
    pub source: io::Error,
    /// Whether the target already holds the new content (the failure came after the rename).
    pub replaced: bool,
}

/// Called before each step; an error stops the sequence there.
pub(crate) type Hook<'a> = &'a mut dyn FnMut(WriteStep) -> io::Result<()>;

/// A copy written before the rename of the main file: the previous good copy or the
/// pre-migration copy.
pub(crate) struct Copy<'a> {
    /// Destination.
    pub path: &'a Path,
    /// Content.
    pub bytes: &'a [u8],
}

static TEMPORARY_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn temporary_path(names: &FileNames) -> PathBuf {
    let sequence = TEMPORARY_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    names.dir().join(format!(
        "{}{}-{sequence}",
        names.temporary_prefix(),
        std::process::id()
    ))
}

/// Replaces `target` (a file in `names.dir()`) with `bytes`. The `copies` are written, each
/// atomically, after the new content is durable and before the rename.
pub(crate) fn replace(
    names: &FileNames,
    target: &Path,
    bytes: &[u8],
    copies: &[Copy<'_>],
    hook: Hook<'_>,
) -> Result<(), WriteFailure> {
    let temporary = temporary_path(names);
    let fail = |path: &Path, source| WriteFailure {
        path: path.to_path_buf(),
        source,
        replaced: false,
    };
    let result = (|| {
        let mut file = create_restricted(&temporary).map_err(|e| fail(&temporary, e))?;
        file.write_all(bytes).map_err(|e| fail(&temporary, e))?;
        hook(WriteStep::BeforeFlush).map_err(|e| fail(&temporary, e))?;
        file.sync_all().map_err(|e| fail(&temporary, e))?;
        drop(file);
        hook(WriteStep::BeforePreviousCopy).map_err(|e| fail(target, e))?;
        for copy in copies {
            // The main file is untouched whatever step of the copy failed.
            replace(names, copy.path, copy.bytes, &[], &mut |_| Ok(())).map_err(|failure| {
                WriteFailure {
                    replaced: false,
                    ..failure
                }
            })?;
        }
        hook(WriteStep::BeforeRename).map_err(|e| fail(target, e))?;
        fs::rename(&temporary, target).map_err(|e| fail(target, e))
    })();
    if let Err(failure) = result {
        // Best effort: a temporary file that cannot be removed now is removed at the next start.
        let _ = fs::remove_file(&temporary);
        return Err(failure);
    }
    let replaced = |source| WriteFailure {
        path: target.to_path_buf(),
        source,
        replaced: true,
    };
    hook(WriteStep::AfterRename).map_err(replaced)?;
    make_rename_durable(names.dir(), target).map_err(replaced)
}

/// Creates a new file readable and writable by the owner only (Unix mode `0600`). On Windows the
/// file inherits the access list of its directory (`docs/security/hardening.md`).
fn create_restricted(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Flushes the directory entry so that the rename survives a power cut.
#[cfg(unix)]
fn make_rename_durable(dir: &Path, _target: &Path) -> io::Result<()> {
    File::open(dir)?.sync_all()
}

/// Windows: the standard library renames with the replace-existing semantics of the platform
/// (`MoveFileExW` with `MOVEFILE_REPLACE_EXISTING`, or the POSIX-semantics rename where
/// available). A directory cannot be flushed through the standard library, so the renamed file
/// is opened and flushed (`FlushFileBuffers`), which commits its metadata, the new name
/// included, to the NTFS journal.
#[cfg(not(unix))]
fn make_rename_durable(_dir: &Path, target: &Path) -> io::Result<()> {
    OpenOptions::new().write(true).open(target)?.sync_all()
}

/// Removes the temporary files left by an interrupted save. Returns the names removed and the
/// names that could not be removed, with the cause.
pub(crate) fn remove_leftovers(names: &FileNames) -> (Vec<String>, Vec<(String, io::Error)>) {
    let mut removed = Vec::new();
    let mut failed = Vec::new();
    let Ok(entries) = fs::read_dir(names.dir()) else {
        // A directory that does not exist (first start) has no leftovers.
        return (removed, failed);
    };
    let prefix = names.temporary_prefix();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with(&prefix) || !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        match fs::remove_file(entry.path()) {
            Ok(()) => removed.push(name),
            Err(error) => failed.push((name, error)),
        }
    }
    removed.sort();
    (removed, failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(dir: &Path) -> FileNames {
        FileNames::new(&dir.join("satwebreceiver.json"))
    }

    #[allow(clippy::unnecessary_wraps)] // the signature of a hook
    fn noop(_: WriteStep) -> io::Result<()> {
        Ok(())
    }

    #[test]
    fn replace_writes_the_content_and_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let names = names(dir.path());
        replace(&names, names.main(), b"first", &[], &mut noop).unwrap();
        replace(&names, names.main(), b"second", &[], &mut noop).unwrap();
        assert_eq!(fs::read(names.main()).unwrap(), b"second");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_failure_before_the_rename_keeps_the_old_file_and_removes_the_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let names = names(dir.path());
        replace(&names, names.main(), b"old", &[], &mut noop).unwrap();
        for step in [
            WriteStep::BeforeFlush,
            WriteStep::BeforePreviousCopy,
            WriteStep::BeforeRename,
        ] {
            let failure = replace(&names, names.main(), b"new", &[], &mut |s| {
                if s == step {
                    Err(io::Error::other("injected"))
                } else {
                    Ok(())
                }
            })
            .unwrap_err();
            assert!(!failure.replaced, "{step:?}");
            assert_eq!(fs::read(names.main()).unwrap(), b"old", "{step:?}");
            assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1, "{step:?}");
        }
    }

    #[test]
    fn leftovers_are_removed_and_other_files_kept() {
        let dir = tempfile::tempdir().unwrap();
        let names = names(dir.path());
        fs::write(dir.path().join(".satwebreceiver.json.tmp-1-0"), b"partial").unwrap();
        fs::write(dir.path().join("other.json"), b"{}").unwrap();
        let (removed, failed) = remove_leftovers(&names);
        assert_eq!(removed, [".satwebreceiver.json.tmp-1-0"]);
        assert_eq!(failed.len(), 0);
        assert!(dir.path().join("other.json").exists());
        let missing = FileNames::new(&dir.path().join("absent").join("x.json"));
        assert_eq!(remove_leftovers(&missing).0.len(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn written_files_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let names = names(dir.path());
        replace(&names, names.main(), b"x", &[], &mut noop).unwrap();
        let mode = fs::metadata(names.main()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
