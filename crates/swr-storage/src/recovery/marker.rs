// SPDX-License-Identifier: GPL-3.0-or-later

//! The run marker (task 158): `<data>/recovery/run.marker`, created at startup and removed as the
//! last step of the clean shutdown. Found at startup, it means the previous run ended
//! unexpectedly.
//!
//! The marker is held under an exclusive lock of the operating system for the whole run. The lock
//! goes with the process, whatever ends it, so a marker whose lock is held belongs to a running
//! instance (a second start is refused), and a marker that can be locked was left by a run that
//! did not end cleanly. A process identifier alone would be reused after a reboot. The content
//! (start time, version, process) is written in place after the lock is taken: what makes a run
//! unclean is the presence of the file, so a content torn by a power cut is still detected (it is
//! reported as unknown).
//!
//! The history of unclean starts (`unclean-starts.json`, a bounded list of times written through a
//! temporary file and a rename) does not depend on the database, so the crash-loop protection
//! works even when the database does not.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use swr_core::recovery::PreviousRun;

/// Directory of the recovery files, inside the data directory.
pub const RECOVERY_DIR: &str = "recovery";
/// The run marker, inside [`RECOVERY_DIR`].
pub const MARKER_FILE: &str = "run.marker";
/// The history of unclean starts, inside [`RECOVERY_DIR`].
pub const UNCLEAN_FILE: &str = "unclean-starts.json";
/// Most unclean starts kept in the history.
pub const MAX_UNCLEAN_KEPT: usize = 64;
/// Longest marker read, in bytes; a longer file is reported as unknown.
const MAX_MARKER_BYTES: u64 = 4096;

/// Why the marker could not be taken.
#[derive(Debug, thiserror::Error)]
pub enum MarkerError {
    /// Another instance holds the marker of this data directory.
    #[error("another instance of the application is running with this data directory")]
    SecondInstance,
    /// The file system refused.
    #[error("the run marker cannot be written: {0}")]
    Io(#[from] io::Error),
}

/// The marker of this run, held until [`RunMarker::release`].
#[derive(Debug)]
pub struct RunMarker {
    file: File,
    path: PathBuf,
}

/// The marker taken at startup, and what the previous run left.
#[derive(Debug)]
pub struct Acquired {
    /// The marker of this run.
    pub marker: RunMarker,
    /// `Some` when the previous run ended unexpectedly.
    pub previous: Option<PreviousRun>,
}

fn recovery_dir(data_dir: &Path) -> io::Result<PathBuf> {
    let dir = data_dir.join(RECOVERY_DIR);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
    }
    #[cfg(not(unix))]
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn parse_marker(text: &str) -> PreviousRun {
    let value: Option<serde_json::Value> = serde_json::from_str(text).ok();
    let field = |name: &str| value.as_ref().and_then(|v| v.get(name));
    PreviousRun {
        started_at: field("startedAt")
            .and_then(serde_json::Value::as_u64)
            .map(|s| UNIX_EPOCH + Duration::from_secs(s)),
        version: field("version")
            .and_then(serde_json::Value::as_str)
            .map(|v| v.chars().take(64).collect()),
    }
}

/// Takes the marker of `data_dir` for this run and writes its content.
///
/// # Errors
///
/// [`MarkerError::SecondInstance`] when a running process holds it; [`MarkerError::Io`] when it
/// cannot be created or written.
pub fn acquire(data_dir: &Path, version: &str, now: SystemTime) -> Result<Acquired, MarkerError> {
    let path = recovery_dir(data_dir)?.join(MARKER_FILE);
    let existed = path.exists();
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Err(MarkerError::SecondInstance),
        Err(TryLockError::Error(error)) => return Err(MarkerError::Io(error)),
    }
    let previous = if existed {
        let mut text = String::new();
        let read = if file.metadata()?.len() <= MAX_MARKER_BYTES {
            file.read_to_string(&mut text).is_ok()
        } else {
            false
        };
        Some(if read {
            parse_marker(&text)
        } else {
            PreviousRun {
                started_at: None,
                version: None,
            }
        })
    } else {
        None
    };
    let content = serde_json::json!({
        "startedAt": seconds(now),
        "version": version,
        "pid": std::process::id(),
    })
    .to_string();
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(content.as_bytes())?;
    file.sync_all()?;
    Ok(Acquired {
        marker: RunMarker { file, path },
        previous,
    })
}

impl RunMarker {
    /// Removes the marker: the last step of a clean shutdown.
    ///
    /// # Errors
    ///
    /// The file system error; the next start then reports an unexpected shutdown.
    pub fn release(self) -> io::Result<()> {
        let Self { file, path } = self;
        let _ = file.unlock();
        drop(file);
        fs::remove_file(&path)?;
        if let Some(dir) = path.parent() {
            sync_dir(dir);
        }
        Ok(())
    }
}

#[cfg(unix)]
fn sync_dir(dir: &Path) {
    if let Ok(handle) = File::open(dir) {
        let _ = handle.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) {}

/// Records an unclean start at `now` in the history of `data_dir` and returns how many unclean
/// starts fall within `window` before `now`, this one included. The history keeps at most
/// [`MAX_UNCLEAN_KEPT`] entries.
///
/// # Errors
///
/// The file system error (the history is then not updated).
pub fn record_unclean_start(data_dir: &Path, now: SystemTime, window: Duration) -> io::Result<u32> {
    let dir = recovery_dir(data_dir)?;
    let path = dir.join(UNCLEAN_FILE);
    let mut times: Vec<u64> = fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Vec<u64>>(&bytes).ok())
        .unwrap_or_default();
    let now_s = seconds(now);
    times.push(now_s);
    times.sort_unstable();
    if times.len() > MAX_UNCLEAN_KEPT {
        times.drain(..times.len() - MAX_UNCLEAN_KEPT);
    }
    let since = now_s.saturating_sub(window.as_secs());
    let count = times.iter().filter(|&&t| t >= since && t <= now_s).count();
    let temporary = dir.join(format!("{UNCLEAN_FILE}.tmp"));
    {
        let mut file = File::create(&temporary)?;
        file.write_all(serde_json::Value::from(times).to_string().as_bytes())?;
        file.sync_all()?;
    }
    fs::rename(&temporary, &path)?;
    Ok(u32::try_from(count).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Duration = Duration::from_hours(500_000);

    #[test]
    fn a_first_start_finds_no_previous_run_and_a_released_marker_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let acquired = acquire(dir.path(), "1.2.3", UNIX_EPOCH + NOW).unwrap();
        assert!(acquired.previous.is_none());
        acquired.marker.release().unwrap();
        assert!(!dir.path().join(RECOVERY_DIR).join(MARKER_FILE).exists());
        let again = acquire(dir.path(), "1.2.3", UNIX_EPOCH + NOW).unwrap();
        assert!(again.previous.is_none());
        again.marker.release().unwrap();
    }

    #[test]
    fn a_marker_left_behind_is_the_previous_run() {
        let dir = tempfile::tempdir().unwrap();
        let first = acquire(dir.path(), "1.2.3", UNIX_EPOCH + NOW).unwrap();
        // A crash: the lock goes with the handle, the file stays.
        drop(first.marker);
        let second = acquire(
            dir.path(),
            "1.2.4",
            UNIX_EPOCH + NOW + Duration::from_secs(9),
        )
        .unwrap();
        assert_eq!(
            second.previous,
            Some(PreviousRun {
                started_at: Some(UNIX_EPOCH + NOW),
                version: Some("1.2.3".to_owned())
            })
        );
        second.marker.release().unwrap();
    }

    #[test]
    fn a_torn_marker_is_still_an_unexpected_shutdown() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join(RECOVERY_DIR)).unwrap();
        fs::write(
            dir.path().join(RECOVERY_DIR).join(MARKER_FILE),
            b"{\"startedAt\": 17",
        )
        .unwrap();
        let acquired = acquire(dir.path(), "1", UNIX_EPOCH + NOW).unwrap();
        assert_eq!(
            acquired.previous,
            Some(PreviousRun {
                started_at: None,
                version: None
            })
        );
        acquired.marker.release().unwrap();
    }

    #[test]
    fn a_held_marker_refuses_a_second_instance() {
        let dir = tempfile::tempdir().unwrap();
        let first = acquire(dir.path(), "1", UNIX_EPOCH + NOW).unwrap();
        assert!(matches!(
            acquire(dir.path(), "1", UNIX_EPOCH + NOW),
            Err(MarkerError::SecondInstance)
        ));
        first.marker.release().unwrap();
    }

    #[test]
    fn unclean_starts_are_counted_in_the_window_and_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let window = Duration::from_secs(600);
        let at = |s: u64| UNIX_EPOCH + NOW + Duration::from_secs(s);
        assert_eq!(record_unclean_start(dir.path(), at(0), window).unwrap(), 1);
        assert_eq!(
            record_unclean_start(dir.path(), at(100), window).unwrap(),
            2
        );
        assert_eq!(
            record_unclean_start(dir.path(), at(650), window).unwrap(),
            2
        );
        assert_eq!(
            record_unclean_start(dir.path(), at(5000), window).unwrap(),
            1
        );
        for s in 0..100 {
            record_unclean_start(dir.path(), at(6000 + s), window).unwrap();
        }
        let kept: Vec<u64> = serde_json::from_slice(
            &fs::read(dir.path().join(RECOVERY_DIR).join(UNCLEAN_FILE)).unwrap(),
        )
        .unwrap();
        assert_eq!(kept.len(), MAX_UNCLEAN_KEPT);
        assert!(
            !dir.path()
                .join(RECOVERY_DIR)
                .join(format!("{UNCLEAN_FILE}.tmp"))
                .exists()
        );
    }
}
