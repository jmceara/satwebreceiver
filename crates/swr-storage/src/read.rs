// SPDX-License-Identifier: GPL-3.0-or-later

//! Read access to a stored file by its reference (task 095): the file is opened read-only from the
//! directory of its area, by the relative path the database holds, and read in fixed-size chunks
//! over a window of bytes. Nothing here writes, renames or removes anything, and a path that is
//! not a plain relative path (absolute, with `..`, a drive, a backslash) is refused before any file
//! is touched.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use swr_core::confine::ConfineError;

/// Size of the buffer a stored file is read with: the most memory one read holds.
pub const CHUNK_BYTES: usize = 64 * 1024;

/// Why a stored file was not opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadError {
    /// The reference has no file on disk.
    Missing,
    /// The path is not a plain relative path, or the entry is not a regular file.
    Invalid,
    /// The file exists and cannot be read.
    Unreadable,
}

pub use swr_core::confine::is_plain_relative;

/// A stored file opened for reading.
#[derive(Debug)]
pub struct StoredFile {
    file: File,
    size: u64,
}

impl StoredFile {
    /// Opens the file at `relative` inside `directory`, read-only.
    ///
    /// # Errors
    ///
    /// [`ReadError`].
    pub fn open(directory: &Path, relative: &str) -> Result<Self, ReadError> {
        // The single confinement helper: plain path, no symbolic link, and the opened file is
        // the one the path names (task 122).
        let file =
            swr_core::confine::open_regular(directory, relative).map_err(|error| match error {
                ConfineError::Missing => ReadError::Missing,
                ConfineError::NotPlain | ConfineError::Outside | ConfineError::NotAFile => {
                    ReadError::Invalid
                }
                ConfineError::Io(_) => ReadError::Unreadable,
            })?;
        let metadata = file.metadata().map_err(|_| ReadError::Unreadable)?;
        if !metadata.is_file() {
            return Err(ReadError::Invalid);
        }
        Ok(Self {
            file,
            size: metadata.len(),
        })
    }

    /// The size of the file when it was opened, in octets.
    #[must_use]
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The first octets of the file (at most `count`), without moving the read position.
    ///
    /// # Errors
    ///
    /// The I/O error.
    pub fn head(&mut self, count: usize) -> io::Result<Vec<u8>> {
        self.file.seek(SeekFrom::Start(0))?;
        let mut bytes = Vec::with_capacity(count);
        (&mut self.file)
            .take(count as u64)
            .read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    /// The SHA-256 of the whole file, read in chunks.
    ///
    /// # Errors
    ///
    /// The I/O error.
    pub fn checksum(&mut self) -> io::Result<String> {
        self.file.seek(SeekFrom::Start(0))?;
        crate::files::checksum_of_reader(&mut self.file)
    }

    /// Starts a read of `length` octets from `start`.
    ///
    /// # Errors
    ///
    /// The I/O error of the seek.
    pub fn window(mut self, start: u64, length: u64) -> io::Result<Window> {
        self.file.seek(SeekFrom::Start(start))?;
        Ok(Window {
            file: self.file,
            remaining: length,
        })
    }
}

/// A read of a fixed number of octets, in chunks of at most [`CHUNK_BYTES`].
#[derive(Debug)]
pub struct Window {
    file: File,
    remaining: u64,
}

impl Window {
    /// Octets still to be read.
    #[must_use]
    pub fn remaining(&self) -> u64 {
        self.remaining
    }

    /// The next chunk, or `None` once the window is read. A file that ended early (it shrank
    /// after it was opened) is an error: the answer must not be taken for complete.
    ///
    /// # Errors
    ///
    /// The I/O error.
    pub fn next_chunk(&mut self) -> io::Result<Option<Vec<u8>>> {
        if self.remaining == 0 {
            return Ok(None);
        }
        let want = usize::try_from(self.remaining).map_or(CHUNK_BYTES, |n| n.min(CHUNK_BYTES));
        let mut buffer = vec![0_u8; want];
        let mut filled = 0;
        while filled < want {
            match self.file.read(&mut buffer[filled..]) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(n) => filled += n,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        self.remaining -= want as u64;
        Ok(Some(buffer))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_relative_paths_are_opened() {
        for path in ["a/b.png", "x.bin", "a/b/c/d.png"] {
            assert!(is_plain_relative(path), "{path}");
        }
        for path in [
            "",
            "/etc/passwd",
            "../x",
            "a/../x",
            "a//b",
            "./a",
            "a\\b",
            "C:/x",
            "a/./b",
            "a\0b",
        ] {
            assert!(!is_plain_relative(path), "{path:?}");
        }
    }

    #[test]
    fn windows_device_names_encoded_traversal_and_links_are_refused() {
        for path in [
            "con",
            "dir/NUL.txt",
            "a%2e%2e/b",
            "%2e%2e/x",
            "a%2Fb",
            "name.",
        ] {
            assert!(!is_plain_relative(path), "{path:?}");
        }
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.bin"), b"s").unwrap();
        std::fs::write(dir.path().join("ok.bin"), b"ok").unwrap();
        assert!(StoredFile::open(dir.path(), "ok.bin").is_ok());
        assert_eq!(
            StoredFile::open(dir.path(), "nul").unwrap_err(),
            ReadError::Invalid
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(outside.path().join("secret.bin"), dir.path().join("l.bin"))
                .unwrap();
            std::os::unix::fs::symlink(outside.path(), dir.path().join("d")).unwrap();
            assert_eq!(
                StoredFile::open(dir.path(), "l.bin").unwrap_err(),
                ReadError::Invalid
            );
            assert_eq!(
                StoredFile::open(dir.path(), "d/secret.bin").unwrap_err(),
                ReadError::Invalid
            );
        }
    }

    #[test]
    fn a_window_reads_exactly_its_octets_in_chunks() {
        let dir = tempfile::tempdir().unwrap();
        let bytes: Vec<u8> = (0..200_000_u32).map(|n| (n % 251) as u8).collect();
        std::fs::write(dir.path().join("f.bin"), &bytes).unwrap();
        let file = StoredFile::open(dir.path(), "f.bin").unwrap();
        assert_eq!(file.size(), 200_000);
        let mut window = file.window(1_000, 150_000).unwrap();
        let mut got = Vec::new();
        while let Some(chunk) = window.next_chunk().unwrap() {
            assert!(chunk.len() <= CHUNK_BYTES);
            got.extend(chunk);
        }
        assert_eq!(got, bytes[1_000..151_000]);
        assert_eq!(window.remaining(), 0);
    }

    #[test]
    fn a_missing_file_a_directory_and_a_hostile_path_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("d")).unwrap();
        assert_eq!(
            StoredFile::open(dir.path(), "none.png").unwrap_err(),
            ReadError::Missing
        );
        assert_eq!(
            StoredFile::open(dir.path(), "d").unwrap_err(),
            ReadError::Invalid
        );
        assert_eq!(
            StoredFile::open(dir.path(), "../x").unwrap_err(),
            ReadError::Invalid
        );
    }

    #[test]
    fn a_file_that_shrinks_is_an_error_not_a_short_answer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.bin");
        std::fs::write(&path, vec![1_u8; 100]).unwrap();
        let file = StoredFile::open(dir.path(), "f.bin").unwrap();
        let mut window = file.window(0, 100).unwrap();
        std::fs::write(&path, vec![1_u8; 10]).unwrap();
        assert!(window.next_chunk().is_err());
    }

    #[test]
    fn the_checksum_and_the_head_do_not_depend_on_the_position() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("f.bin"), b"hello world").unwrap();
        let mut file = StoredFile::open(dir.path(), "f.bin").unwrap();
        assert_eq!(file.head(5).unwrap(), b"hello");
        assert_eq!(
            file.checksum().unwrap(),
            crate::files::checksum_of(b"hello world")
        );
        assert_eq!(file.head(3).unwrap(), b"hel");
    }
}
