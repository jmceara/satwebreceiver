// SPDX-License-Identifier: GPL-3.0-or-later

//! Detection of a change made to the configuration file outside the application: the content
//! hash taken when the file was last loaded or written is compared with the file on disk before
//! a save.

use std::collections::hash_map::DefaultHasher;
use std::fs::File;
use std::hash::{Hash, Hasher};
use std::io::{self, Read};
use std::path::Path;

use crate::loader::MAX_FILE_BYTES;

/// Content hash of a file. The standard library hasher is enough: it detects changes made by an
/// operator or a tool, not by an adversary who can already write the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ContentHash(u64);

impl ContentHash {
    /// Hash of `bytes`.
    pub(crate) fn of(bytes: &[u8]) -> Self {
        let mut hasher = DefaultHasher::new();
        bytes.hash(&mut hasher);
        Self(hasher.finish())
    }
}

/// The file on disk now: its content (at most one byte beyond the accepted limit, which is
/// enough to tell it changed) and hash, or `None` when it does not exist.
pub(crate) fn on_disk(path: &Path) -> io::Result<Option<(Vec<u8>, ContentHash)>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes)?;
    let hash = ContentHash::of(&bytes);
    Ok(Some((bytes, hash)))
}

/// Whether the file on disk is the one last loaded or written: both absent, or both present
/// with the same hash.
pub(crate) fn unchanged(known: Option<ContentHash>, disk: Option<ContentHash>) -> bool {
    known == disk
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_follows_the_content() {
        assert_eq!(ContentHash::of(b"{}"), ContentHash::of(b"{}"));
        assert_ne!(ContentHash::of(b"{}"), ContentHash::of(b"{ }"));
    }

    #[test]
    fn presence_and_content_are_compared() {
        let a = Some(ContentHash::of(b"a"));
        let b = Some(ContentHash::of(b"b"));
        assert!(unchanged(None, None));
        assert!(unchanged(a, a));
        assert!(!unchanged(a, b));
        assert!(!unchanged(None, a));
        assert!(!unchanged(a, None));
    }

    #[test]
    fn a_missing_file_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert!(on_disk(&dir.path().join("absent.json")).unwrap().is_none());
        std::fs::write(dir.path().join("x.json"), b"{}").unwrap();
        let (bytes, hash) = on_disk(&dir.path().join("x.json")).unwrap().unwrap();
        assert_eq!(bytes, b"{}");
        assert_eq!(hash, ContentHash::of(b"{}"));
    }
}
