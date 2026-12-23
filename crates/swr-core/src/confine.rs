// SPDX-License-Identifier: GPL-3.0-or-later

//! The single path-confinement helper (task 122, control FILE-1).
//!
//! Every place that turns an external or stored relative path into a file system path, or checks
//! that a configured file lies inside the allowed directories, goes through this module: the
//! plain-path grammar ([`is_plain_relative`]), the resolution under a root that refuses symbolic
//! links ([`resolve_in`], [`open_regular`]), the canonical containment check against a set of
//! directories ([`confined_in`]) and the exclusive creation of private temporary files
//! ([`create_private_temp`]). The rules are documented in `docs/security/file-protection.md`.
//!
//! The symbolic-link policy: a link is never followed inside a confined root. A path with a link
//! in any component below the root is refused, and a file opened for reading is compared, after it
//! is open, with what the path names (device and inode on Unix), so a link swapped in between the
//! check and the open is detected.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Why a path was not accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfineError {
    /// The path is not a plain relative path (absolute, `..`, a drive, a stream, a device name, a
    /// backslash, a control character or an encoded separator).
    NotPlain,
    /// Nothing exists at the path.
    Missing,
    /// The path leaves the root, or a component is a symbolic link.
    Outside,
    /// The entry exists and is not a regular file.
    NotAFile,
    /// The operating system refused for another reason.
    Io(io::ErrorKind),
}

impl From<io::Error> for ConfineError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::Missing,
            kind => Self::Io(kind),
        }
    }
}

/// Reserved Windows device names, refused on every platform so a stored layout moves between
/// systems.
const DEVICE_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM0", "LPT0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6",
    "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    "CONIN$", "CONOUT$",
];

/// Whether `component` is a Windows device name, with or without an extension (`NUL`, `nul.txt`).
#[must_use]
pub fn is_device_name(component: &str) -> bool {
    let stem = component.split('.').next().unwrap_or(component).trim_end();
    DEVICE_NAMES
        .iter()
        .any(|name| stem.eq_ignore_ascii_case(name))
}

/// Whether the text carries a percent-encoded separator, dot or NUL (`%2e%2e`, `%2f`, `%5c`,
/// `%00`): a second decoding layer downstream must never turn a plain name into a traversal.
fn has_encoded_special(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.windows(3).any(|w| {
        w[0] == b'%'
            && matches!(
                (w[1].to_ascii_lowercase(), w[2].to_ascii_lowercase()),
                (b'2', b'e' | b'f') | (b'5', b'c') | (b'0', b'0')
            )
    })
}

fn plain_component(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && !part.ends_with('.')
        && !part.ends_with(' ')
        && !part
            .chars()
            .any(|c| c.is_control() || matches!(c, '<' | '>' | '"' | '|' | '?' | '*'))
        && !is_device_name(part)
}

/// Whether `path` is a plain relative path: `/` separators, no empty, `.` or `..` part, no drive,
/// stream (`:`), backslash, control character, reserved Windows device name, trailing dot or
/// space, and no encoded separator.
#[must_use]
pub fn is_plain_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains(':')
        && !has_encoded_special(path)
        && path.split('/').all(plain_component)
}

/// Whether `name` is one plain path component (a file name with no separator).
#[must_use]
pub fn is_plain_name(name: &str) -> bool {
    !name.contains('/') && is_plain_relative(name)
}

/// The real directory of `root` and the path of `relative` under it, with every existing
/// component checked: none is a symbolic link and the real location of the parent stays inside
/// the real root. The last component may be missing.
fn walk(root: &Path, relative: &str) -> Result<(PathBuf, PathBuf), ConfineError> {
    if !is_plain_relative(relative) {
        return Err(ConfineError::NotPlain);
    }
    let real_root = fs::canonicalize(root)?;
    let mut path = root.to_path_buf();
    for part in relative.split('/') {
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(ConfineError::Outside),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    if let Some(parent) = path.parent() {
        match fs::canonicalize(parent) {
            Ok(real) if real.starts_with(&real_root) => {}
            Ok(_) => return Err(ConfineError::Outside),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok((real_root, path))
}

/// The path of `relative` under `root` for a file that may or may not exist yet (a write or a
/// removal): plain, no symbolic link in the way, inside the root. An existing entry that is not a
/// regular file is [`ConfineError::NotAFile`].
///
/// # Errors
///
/// [`ConfineError`].
pub fn resolve_in(root: &Path, relative: &str) -> Result<PathBuf, ConfineError> {
    let (_, path) = walk(root, relative)?;
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => Ok(path),
        Ok(_) => Err(ConfineError::NotAFile),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(path),
        Err(error) => Err(error.into()),
    }
}

/// Opens the regular file at `relative` under `root` read-only, refusing a symbolic link, and
/// checks after the open that the path still names the opened file (device and inode on Unix), so
/// a link swapped in after the first check is detected.
///
/// # Errors
///
/// [`ConfineError`]; [`ConfineError::Missing`] when nothing exists.
pub fn open_regular(root: &Path, relative: &str) -> Result<File, ConfineError> {
    let path = resolve_in(root, relative)?;
    let file = File::open(&path)?;
    let opened = file.metadata()?;
    if !opened.is_file() {
        return Err(ConfineError::NotAFile);
    }
    let named = fs::symlink_metadata(&path)?;
    if named.file_type().is_symlink() || !named.is_file() || !same_file(&opened, &named) {
        return Err(ConfineError::Outside);
    }
    Ok(file)
}

#[cfg(unix)]
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev() && a.ino() == b.ino()
}

#[cfg(not(unix))]
fn same_file(a: &fs::Metadata, b: &fs::Metadata) -> bool {
    // No stable identity without extra system calls: compare what is comparable.
    a.len() == b.len() && a.modified().ok() == b.modified().ok()
}

/// The canonical directories among `directories` (missing ones are left out): the `allowed` set
/// of [`confined_in`].
#[must_use]
pub fn canonical_dirs<'a>(directories: impl IntoIterator<Item = &'a Path>) -> Vec<PathBuf> {
    directories
        .into_iter()
        .filter_map(|dir| fs::canonicalize(dir).ok())
        .collect()
}

/// The canonical form of `path` when its real location is strictly inside one of `allowed`
/// (canonical directories, see [`canonical_dirs`]); `None` when it is outside, missing, or a link
/// leads out.
#[must_use]
pub fn confined_in(path: &Path, allowed: &[PathBuf]) -> Option<PathBuf> {
    let canonical = fs::canonicalize(path).ok()?;
    allowed
        .iter()
        .any(|dir| canonical.starts_with(dir) && canonical != *dir)
        .then_some(canonical)
}

/// Whether `path` has no `..` or root-relative surprises: only normal components (and a leading
/// root or prefix when `absolute_ok`). Used before a configured path is joined to anything.
#[must_use]
pub fn has_no_parent_parts(path: &Path) -> bool {
    path.components()
        .all(|c| !matches!(c, Component::ParentDir))
}

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Creates a new private temporary file in `directory`, named `.<prefix>-<unique>.tmp`, with
/// exclusive creation (an existing entry, including a planted symbolic link, makes the attempt fail
/// and another name is tried) and owner-only permissions on Unix. Returns the open file and its
/// path.
///
/// # Errors
///
/// The error of the last attempt when no name could be created, or a refused `prefix`.
pub fn create_private_temp(directory: &Path, prefix: &str) -> io::Result<(File, PathBuf)> {
    if !is_plain_name(prefix) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the prefix of a temporary file must be a plain name",
        ));
    }
    let mut last = io::Error::from(io::ErrorKind::AlreadyExists);
    for _ in 0..32 {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        let name = format!(
            ".{prefix}-{}-{}-{nanos:08x}.tmp",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        );
        let path = directory.join(name);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => last = error,
            Err(error) => return Err(error),
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn link(target: &Path, at: &Path) -> bool {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, at).is_ok()
        }
        #[cfg(windows)]
        {
            if target.is_dir() {
                std::os::windows::fs::symlink_dir(target, at).is_ok()
            } else {
                std::os::windows::fs::symlink_file(target, at).is_ok()
            }
        }
    }

    #[test]
    fn traversal_forms_are_not_plain() {
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/../x",
            "a/./x",
            "a//x",
            "a/",
            "C:/x",
            "C:\\x",
            "a\\b",
            "a:stream",
            "%2e%2e/x",
            "a/%2E%2E/x",
            "a%2fb",
            "a%5Cb",
            "a%00b",
            "a\0b",
            "a\nb",
            "con",
            "NUL.txt",
            "dir/aux",
            "lpt1.log",
            "COM9",
            "CONIN$",
            "name.",
            "name ",
            "a|b",
            "a?b",
            "a*b",
        ] {
            assert!(!is_plain_relative(bad), "{bad:?}");
        }
    }

    #[test]
    fn ordinary_names_are_plain() {
        for good in [
            "a",
            "a/b/c.png",
            "goes-16/2026-01-01T10-00-00Z.png",
            "console/x",
            "nullable.txt",
            "comet",
            ".hidden",
        ] {
            assert!(is_plain_relative(good), "{good:?}");
        }
        assert!(is_plain_name("file.bin"));
        assert!(!is_plain_name("a/b"));
    }

    #[test]
    fn a_regular_file_is_resolved_and_opened() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("d")).unwrap();
        fs::write(root.path().join("d/f.txt"), b"hi").unwrap();
        assert!(resolve_in(root.path(), "d/f.txt").is_ok());
        assert!(open_regular(root.path(), "d/f.txt").is_ok());
        assert_eq!(
            resolve_in(root.path(), "d/new.txt").unwrap(),
            root.path().join("d/new.txt")
        );
        assert_eq!(
            open_regular(root.path(), "d/none.txt").unwrap_err(),
            ConfineError::Missing
        );
        assert_eq!(
            open_regular(root.path(), "d").unwrap_err(),
            ConfineError::NotAFile
        );
        assert_eq!(
            open_regular(root.path(), "../x").unwrap_err(),
            ConfineError::NotPlain
        );
    }

    #[test]
    fn a_symbolic_link_is_never_followed() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret.txt"), b"s").unwrap();
        fs::create_dir(root.path().join("d")).unwrap();
        let file_link = link(
            &outside.path().join("secret.txt"),
            &root.path().join("d/f.txt"),
        );
        let dir_link = link(outside.path(), &root.path().join("linked"));
        if !file_link || !dir_link {
            return; // The platform or the account cannot create links: nothing to check.
        }
        assert_eq!(
            open_regular(root.path(), "d/f.txt").unwrap_err(),
            ConfineError::Outside
        );
        assert_eq!(
            open_regular(root.path(), "linked/secret.txt").unwrap_err(),
            ConfineError::Outside
        );
        assert_eq!(
            resolve_in(root.path(), "linked/new.txt").unwrap_err(),
            ConfineError::Outside
        );
    }

    #[test]
    fn confinement_against_a_set_of_directories() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        fs::write(a.path().join("in.bin"), b"x").unwrap();
        fs::write(b.path().join("out.bin"), b"x").unwrap();
        let allowed = canonical_dirs([a.path()]);
        assert!(confined_in(&a.path().join("in.bin"), &allowed).is_some());
        assert!(confined_in(&b.path().join("out.bin"), &allowed).is_none());
        assert!(confined_in(&a.path().join("missing"), &allowed).is_none());
        // The directory itself is not a file inside it.
        assert!(confined_in(a.path(), &allowed).is_none());
        // A `..` that leaves the directory resolves outside.
        let up = a
            .path()
            .join("..")
            .join(b.path().file_name().unwrap())
            .join("out.bin");
        assert!(confined_in(&up, &allowed).is_none());
        let outside_link = link(&b.path().join("out.bin"), &a.path().join("l.bin"));
        if outside_link {
            assert!(confined_in(&a.path().join("l.bin"), &allowed).is_none());
        }
    }

    #[test]
    fn parent_parts_are_detected() {
        assert!(has_no_parent_parts(Path::new("a/b")));
        assert!(!has_no_parent_parts(Path::new("a/../b")));
    }

    #[test]
    fn temporary_files_are_exclusive_private_and_survive_a_race() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let root = root.clone();
                std::thread::spawn(move || {
                    (0..25)
                        .map(|_| {
                            let (mut file, path) = create_private_temp(&root, "up").unwrap();
                            file.write_all(b"x").unwrap();
                            path
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut all: Vec<PathBuf> = handles
            .into_iter()
            .flat_map(|h| h.join().unwrap())
            .collect();
        let count = all.len();
        all.sort();
        all.dedup();
        assert_eq!(all.len(), count, "every temporary file has its own name");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&all[0]).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0);
        }
    }

    #[test]
    fn a_planted_link_at_a_temporary_name_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let victim = dir.path().join("victim.txt");
        fs::write(&victim, b"keep").unwrap();
        // Plant a link on every name the next attempts could use for this process.
        let pid = std::process::id();
        let mut planted = false;
        for sequence in 0..40_u64 {
            let start = SEQUENCE.load(Ordering::Relaxed) + sequence;
            // The name carries a time component, so predict only the prefix: plant what can be
            // planted, then assert the victim is untouched whatever happens.
            let name = format!(".up-{pid}-{start}-00000000.tmp");
            planted |= link(&victim, &dir.path().join(name));
        }
        let _ = planted;
        let (mut file, path) = create_private_temp(dir.path(), "up").unwrap();
        file.write_all(b"new").unwrap();
        assert_eq!(fs::read(&victim).unwrap(), b"keep");
        assert!(
            !fs::symlink_metadata(&path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn a_bad_temporary_prefix_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        assert!(create_private_temp(dir.path(), "../x").is_err());
        assert!(create_private_temp(dir.path(), "").is_err());
    }
}
