// SPDX-License-Identifier: GPL-3.0-or-later

//! The scan of the temporary files of atomic writes (task 158): a participant names a directory
//! and the pattern of the temporary files its own atomic writes create there; the scan removes the
//! regular files that match, directly in that directory, and nothing else. Received data never
//! matches such a pattern.

use std::fs;
use std::path::Path;

use swr_core::recovery::{FileAction, HandledFile};

/// The name pattern of the temporary files of one atomic writer: a prefix and a suffix, both
/// required to be non-empty together (an empty pattern would match everything).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TemporaryPattern {
    /// Start of the name (`.database-password.`).
    pub prefix: &'static str,
    /// End of the name (`.part`).
    pub suffix: &'static str,
}

impl TemporaryPattern {
    /// Whether `name` is a temporary file of this pattern.
    #[must_use]
    pub fn matches(&self, name: &str) -> bool {
        !(self.prefix.is_empty() && self.suffix.is_empty())
            && name.len() > self.prefix.len() + self.suffix.len()
            && name.starts_with(self.prefix)
            && name.ends_with(self.suffix)
    }
}

/// Removes the temporary files of `pattern` directly in `directory`, `relative` being that
/// directory relative to the data directory (for the report). A missing directory has none.
/// Safe only before the writer starts.
#[must_use]
pub fn remove_temporary(
    participant: &str,
    directory: &Path,
    relative: &str,
    pattern: TemporaryPattern,
) -> Vec<HandledFile> {
    let Ok(entries) = fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut handled = Vec::new();
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let is_file = entry.file_type().is_ok_and(|t| t.is_file());
        if is_file && pattern.matches(&name) && fs::remove_file(entry.path()).is_ok() {
            handled.push(HandledFile {
                participant: participant.to_owned(),
                path: if relative.is_empty() {
                    name
                } else {
                    format!("{relative}/{name}")
                },
                action: FileAction::Removed,
                detail: String::new(),
            });
        }
    }
    handled.sort_by(|a, b| a.path.cmp(&b.path));
    handled
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATTERN: TemporaryPattern = TemporaryPattern {
        prefix: ".secret.",
        suffix: ".part",
    };

    #[test]
    fn only_the_matching_regular_files_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(".secret.42.part"), b"half").unwrap();
        fs::write(dir.path().join("secret"), b"kept").unwrap();
        fs::write(dir.path().join("image.part"), b"kept").unwrap();
        fs::write(dir.path().join(".secret..part"), b"kept: empty middle").unwrap();
        fs::create_dir(dir.path().join(".secret.7.part")).unwrap();
        let handled = remove_temporary("test", dir.path(), "secrets", PATTERN);
        assert_eq!(handled.len(), 1);
        assert_eq!(handled[0].path, "secrets/.secret.42.part");
        assert_eq!(handled[0].action, FileAction::Removed);
        assert!(dir.path().join("secret").is_file());
        assert!(dir.path().join("image.part").is_file());
        assert!(dir.path().join(".secret.7.part").is_dir());
        assert!(remove_temporary("test", &dir.path().join("missing"), "", PATTERN).is_empty());
    }

    #[test]
    fn an_empty_pattern_matches_nothing() {
        let empty = TemporaryPattern {
            prefix: "",
            suffix: "",
        };
        assert!(!empty.matches("anything"));
    }
}
