// SPDX-License-Identifier: GPL-3.0-or-later

//! The password of a database server (ADR-024, owner decision of 2026-11-15): typed in the
//! interface, written by the server to an owner-only file of the data directory, never to the
//! configuration JSON, a log or an API answer. The interface only learns whether it is set; the
//! write-only field and its endpoint come with the selection screen (task 237).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use swr_core::Sensitive;

use super::error::DbError;

/// Directory of the secret files, inside the data directory.
pub const SECRETS_DIR: &str = "secrets";
/// File of the database password, inside [`SECRETS_DIR`].
pub const PASSWORD_FILE: &str = "database-password";
/// Longest password accepted, in bytes.
pub const MAX_PASSWORD_BYTES: usize = 1024;

/// Path of the password file of a data directory.
#[must_use]
pub fn password_path(data_dir: &Path) -> PathBuf {
    data_dir.join(SECRETS_DIR).join(PASSWORD_FILE)
}

/// Stores the password: written to a temporary owner-only file, synchronized, then renamed over
/// the previous one. The directory is created owner-only.
pub fn store_password(data_dir: &Path, password: &Sensitive<String>) -> Result<(), DbError> {
    let text = password.expose();
    if text.is_empty() || text.len() > MAX_PASSWORD_BYTES || text.contains(['\0', '\n', '\r']) {
        return Err(DbError::InvalidRequest("password"));
    }
    let dir = data_dir.join(SECRETS_DIR);
    create_owner_only_dir(&dir)?;
    let target = dir.join(PASSWORD_FILE);
    let partial = dir.join(format!(".{PASSWORD_FILE}.{}.part", std::process::id()));
    let _ = fs::remove_file(&partial);
    let result = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&partial)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&partial, &target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&partial);
    }
    result.map_err(DbError::from)
}

fn create_owner_only_dir(dir: &Path) -> Result<(), DbError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        match fs::DirBuilder::new().mode(0o700).create(dir) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(dir).map_err(DbError::from)
    }
}

/// Whether a password is stored.
#[must_use]
pub fn password_is_set(data_dir: &Path) -> bool {
    password_path(data_dir).is_file()
}

/// Removes the stored password (nothing when none is stored).
pub fn remove_password(data_dir: &Path) -> Result<(), DbError> {
    match fs::remove_file(password_path(data_dir)) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// The stored password, for a server backend when it connects. [`DbError::PasswordMissing`] when
/// none is stored; on Linux, [`DbError::PasswordUnsafe`] when others than the owner can read it.
pub fn read_password(data_dir: &Path) -> Result<Sensitive<String>, DbError> {
    let path = password_path(data_dir);
    let metadata = match fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(DbError::PasswordMissing),
        Err(e) => return Err(e.into()),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err(DbError::PasswordUnsafe);
        }
    }
    if metadata.len() > MAX_PASSWORD_BYTES as u64 {
        return Err(DbError::InvalidRequest("password"));
    }
    let text = fs::read_to_string(&path)?;
    let text = text.trim_end_matches(['\n', '\r']).to_owned();
    if text.is_empty() {
        return Err(DbError::PasswordMissing);
    }
    Ok(Sensitive::new(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_password_is_read_back_replaced_and_removed_and_never_printed() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!password_is_set(dir.path()));
        assert_eq!(
            read_password(dir.path()).unwrap_err(),
            DbError::PasswordMissing
        );
        store_password(dir.path(), &Sensitive::new("first-s3cret".to_owned())).unwrap();
        store_password(dir.path(), &Sensitive::new("second-s3cret".to_owned())).unwrap();
        assert!(password_is_set(dir.path()));
        let read = read_password(dir.path()).unwrap();
        assert_eq!(read.expose(), "second-s3cret");
        assert!(!format!("{read:?} {read}").contains("s3cret"));
        // Only the password file is left in the directory.
        let names: Vec<String> = fs::read_dir(dir.path().join(SECRETS_DIR))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, [PASSWORD_FILE]);
        remove_password(dir.path()).unwrap();
        remove_password(dir.path()).unwrap();
        assert!(!password_is_set(dir.path()));
    }

    #[test]
    fn empty_oversized_and_multi_line_passwords_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        for bad in [
            String::new(),
            "a".repeat(MAX_PASSWORD_BYTES + 1),
            "a\nb".to_owned(),
        ] {
            assert_eq!(
                store_password(dir.path(), &Sensitive::new(bad)).unwrap_err(),
                DbError::InvalidRequest("password")
            );
        }
        assert!(!password_is_set(dir.path()));
    }

    #[cfg(unix)]
    #[test]
    fn the_password_file_is_owner_only_and_a_readable_one_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        store_password(dir.path(), &Sensitive::new("pw".to_owned())).unwrap();
        let path = password_path(dir.path());
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let secrets = dir.path().join(SECRETS_DIR);
        assert_eq!(
            fs::metadata(&secrets).unwrap().permissions().mode() & 0o777,
            0o700
        );
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(
            read_password(dir.path()).unwrap_err(),
            DbError::PasswordUnsafe
        );
    }
}
