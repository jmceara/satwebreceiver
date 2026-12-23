// SPDX-License-Identifier: GPL-3.0-or-later

//! Backup and restore of the station (task 030): the configuration document and a consistent
//! logical snapshot of the database in one archive ([`archive`], [`manifest`]), made on demand or
//! on a schedule, verified without being applied, and restored all or nothing
//! (`docs/modules/swr-storage.md#backup-and-restore`, `docs/operations/backup.md`).
//!
//! Every operation is a job run by one low-priority thread (`swr-backup`), one at a time: a
//! request while a job is queued or running is refused ([`BackupError::Busy`]), so the scheduled
//! backup never runs during a restore. The backups are files `<data>/backups/<id>.swrbak` written
//! by this module only; the work files live in `<data>/tmp/backup-staging/` and an upload in
//! `<data>/tmp/backup-upload/`, both emptied before and after each job. IQ recordings, images and
//! products are never part of a backup, nor is the credential store.

pub mod archive;
pub mod manifest;
mod names;
mod restore;
mod verify;

#[cfg(test)]
mod tests;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use swr_config::ConfigManager;
use swr_core::{
    ErrorClass, EventBus, StopToken, ThreadHandle, ThreadManager, ThreadRole, ThreadSpec,
};

use crate::db::{Database, DbError};
use crate::files::checksum_of_file;
use crate::layout::TMP_DIR;
use archive::{ArchiveError, CONFIGURATION_ENTRY, DATABASE_ENTRY, Entry, Limits};
use manifest::Manifest;
pub use names::{is_backup_id, parse_id};
pub use restore::RestoreReport;
pub use verify::VerifyReport;

/// Directory of the backups, in the data directory.
pub const BACKUP_DIR: &str = "backups";
/// Extension of a backup file.
pub const EXTENSION: &str = "swrbak";
/// Media type of a backup file (download and upload).
pub const MEDIA_TYPE: &str = "application/vnd.satwebreceiver.backup";
/// Directory of the work files, in `<data>/tmp`.
pub const STAGING_DIR: &str = "backup-staging";
/// Directory of an upload, in `<data>/tmp`.
pub const UPLOAD_DIR: &str = "backup-upload";
/// Safety backups kept (the one taken before each restore).
pub const SAFETY_KEPT: usize = 3;
/// Wait before the first automatic backup of a station that has none.
pub const FIRST_AUTOMATIC_DELAY: Duration = Duration::from_mins(10);
/// Period of the scheduler's checks.
const TICK: Duration = Duration::from_millis(500);

/// Who made a backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BackupKind {
    /// Made on demand.
    Manual,
    /// Made by the schedule; the oldest beyond `storage.backupKeep` are removed.
    Automatic,
    /// Made before a restore; the newest [`SAFETY_KEPT`] are kept.
    Safety,
}

impl BackupKind {
    /// Name in identifiers, the manifest and the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Manual => "manual",
            Self::Automatic => "automatic",
            Self::Safety => "safety",
        }
    }

    /// The kind of a name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Manual, Self::Automatic, Self::Safety]
            .into_iter()
            .find(|k| k.name() == name)
    }
}

/// A stored backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupInfo {
    /// Identifier: the file name without its extension.
    pub id: String,
    /// Who made it.
    pub kind: BackupKind,
    /// When it was made (UTC, to the second).
    pub created_at: SystemTime,
    /// Length of the file, in bytes.
    pub size: u64,
}

/// The operations run as jobs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    /// A backup is made.
    Create,
    /// An archive is verified.
    Verify,
    /// An archive is restored.
    Restore,
    /// A file is being uploaded (reserved until it is verified or restored).
    Upload,
}

impl JobKind {
    /// Name in the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Verify => "verify",
            Self::Restore => "restore",
            Self::Upload => "upload",
        }
    }
}

/// The archive a job reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A stored backup, by identifier.
    Stored(String),
    /// The uploaded file.
    Upload,
}

impl Source {
    /// Name in reports: the identifier, or `upload`.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Stored(id) => id,
            Self::Upload => "upload",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Job {
    Create(BackupKind),
    Verify(Source),
    Restore(Source),
}

impl Job {
    fn kind(&self) -> JobKind {
        match self {
            Self::Create(_) => JobKind::Create,
            Self::Verify(_) => JobKind::Verify,
            Self::Restore(_) => JobKind::Restore,
        }
    }
}

/// How a job ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobReport {
    /// The operation.
    pub kind: JobKind,
    /// The archive read (verify, restore) or written (create).
    pub source: Option<String>,
    /// When it started.
    pub started_at: SystemTime,
    /// When it ended.
    pub finished_at: SystemTime,
    /// The refusal or failure: its code and detail; `None` when it succeeded.
    pub error: Option<(&'static str, String)>,
    /// The backup made.
    pub created: Option<BackupInfo>,
    /// What the verification found (also set by a restore that passed it).
    pub verified: Option<VerifyReport>,
    /// What the restore did.
    pub restored: Option<RestoreReport>,
}

/// State of the backups.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BackupStatus {
    /// The job running.
    pub running: Option<JobKind>,
    /// The job waiting for the thread (or the upload in progress).
    pub queued: Option<JobKind>,
    /// The last job that ended.
    pub last: Option<JobReport>,
    /// When the next automatic backup is due; `None` when they are off.
    pub next_automatic: Option<SystemTime>,
    /// Whether the due automatic backup waits for the product writes to end.
    pub postponed: bool,
}

/// Events of the backups (log, Storage category).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackupEvent {
    /// A backup was made.
    Created {
        /// Identifier.
        id: String,
        /// Kind.
        kind: BackupKind,
        /// Length in bytes.
        size: u64,
    },
    /// A backup could not be made.
    CreateFailed {
        /// Kind.
        kind: BackupKind,
        /// Error code.
        code: &'static str,
    },
    /// The due automatic backup waits: the station is busy writing products.
    Postponed,
    /// A backup file was removed (by the operator or by the kept count).
    Removed {
        /// Identifier.
        id: String,
        /// Whether the kept count removed it.
        pruned: bool,
    },
    /// An archive was verified.
    Verified {
        /// The archive.
        source: String,
        /// The refusal code, `None` when it passed.
        code: Option<&'static str>,
    },
    /// A restore starts: the station is about to change.
    RestoreStarting {
        /// The archive.
        source: String,
    },
    /// A restore ended and was applied.
    Restored {
        /// The archive.
        source: String,
        /// The safety backup taken before.
        safety: String,
        /// Options that take effect after a restart.
        restart_required: Vec<String>,
    },
    /// A restore was refused or failed; the station is in its previous state.
    RestoreFailed {
        /// The archive.
        source: String,
        /// Error code.
        code: &'static str,
        /// Whether a change had been made and was undone.
        rolled_back: bool,
    },
}

/// Why a backup request or job failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BackupError {
    /// No backup has this identifier.
    #[error("there is no backup with this identifier")]
    NotFound,
    /// A job is running or waiting.
    #[error("a backup operation is already in progress")]
    Busy,
    /// A restore needs an explicit confirmation.
    #[error("a restore needs an explicit confirmation")]
    ConfirmationRequired,
    /// The backups are stopped.
    #[error("the backups are stopped")]
    Stopped,
    /// The archive is not a valid backup (structure, limits, checksums, manifest).
    #[error("the archive is not a valid backup: {0}")]
    Invalid(String),
    /// The archive comes from a newer version.
    #[error("the backup was made by a newer version ({0})")]
    Newer(String),
    /// The configuration document of the archive does not pass the validation.
    #[error("the configuration in the backup is not valid: {0}")]
    ConfigurationInvalid(String),
    /// The database export of the archive cannot be restored.
    #[error("the database in the backup is not valid: {0}")]
    DatabaseInvalid(String),
    /// Applying the restore failed; the previous state was put back.
    #[error("the restore failed and the previous state was put back: {0}")]
    RestoreFailed(String),
    /// Applying the restore failed and putting the previous state back failed too.
    #[error("the restore failed and the previous state could not be fully put back: {0}")]
    RollbackFailed(String),
    /// The database store failed.
    #[error(transparent)]
    Database(#[from] DbError),
    /// A file could not be read or written.
    #[error("a backup file could not be read or written: {0}")]
    Io(String),
}

impl From<io::Error> for BackupError {
    fn from(error: io::Error) -> Self {
        Self::Io(format!("{:?}", error.kind()))
    }
}

impl From<ArchiveError> for BackupError {
    fn from(error: ArchiveError) -> Self {
        match error {
            ArchiveError::NewerFormat(version) => Self::Newer(format!("archive format {version}")),
            ArchiveError::Io(kind) => Self::Io(kind),
            other => Self::Invalid(archive_detail(&other).to_owned()),
        }
    }
}

/// The detail of an archive refusal, as reports name it.
#[must_use]
pub fn archive_detail(error: &ArchiveError) -> &'static str {
    match error {
        ArchiveError::WrongType => "wrong_type",
        ArchiveError::NewerFormat(_) => "newer_format",
        ArchiveError::TooLarge => "too_large",
        ArchiveError::Truncated => "truncated",
        ArchiveError::EntryNotAllowed => "entry_not_allowed",
        ArchiveError::MissingEntry => "missing_entry",
        ArchiveError::Checksum => "checksum",
        ArchiveError::Corrupt => "corrupt",
        ArchiveError::Io(_) => "io",
    }
}

impl BackupError {
    /// Stable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound => "storage.backup_not_found",
            Self::Busy => "storage.backup_busy",
            Self::ConfirmationRequired => "storage.backup_confirmation_required",
            Self::Stopped => "storage.backup_stopped",
            Self::Invalid(_) => "storage.backup_invalid",
            Self::Newer(_) => "storage.backup_newer",
            Self::ConfigurationInvalid(_) => "storage.backup_configuration_invalid",
            Self::DatabaseInvalid(_) => "storage.backup_database_invalid",
            Self::RestoreFailed(_) => "storage.backup_restore_failed",
            Self::RollbackFailed(_) => "storage.backup_rollback_failed",
            Self::Database(error) => error.code(),
            Self::Io(_) => "storage.backup_io",
        }
    }

    /// Class.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::NotFound => ErrorClass::NotFound,
            Self::Busy => ErrorClass::Conflict,
            Self::ConfirmationRequired
            | Self::Invalid(_)
            | Self::Newer(_)
            | Self::ConfigurationInvalid(_)
            | Self::DatabaseInvalid(_) => ErrorClass::InvalidInput,
            Self::Stopped => ErrorClass::TemporarilyUnavailable,
            Self::RestoreFailed(_) | Self::RollbackFailed(_) | Self::Io(_) => ErrorClass::Internal,
            Self::Database(error) => error.class(),
        }
    }

    /// The detail a report shows: the text after the code, never a path or a secret.
    #[must_use]
    pub fn detail(&self) -> String {
        match self {
            Self::Invalid(d)
            | Self::Newer(d)
            | Self::ConfigurationInvalid(d)
            | Self::DatabaseInvalid(d)
            | Self::RestoreFailed(d)
            | Self::RollbackFailed(d)
            | Self::Io(d) => d.clone(),
            Self::Database(error) => error.code().to_owned(),
            _ => String::new(),
        }
    }

    fn safe_message(&self) -> &'static str {
        match self {
            Self::NotFound => "There is no backup with this identifier.",
            Self::Busy => "A backup operation is already in progress.",
            Self::ConfirmationRequired => "A restore needs an explicit confirmation.",
            Self::Stopped => "The backups are stopped.",
            Self::Invalid(_) => "The file is not a valid backup.",
            Self::Newer(_) => "The backup was made by a newer version of the application.",
            Self::ConfigurationInvalid(_) => "The configuration in the backup is not valid.",
            Self::DatabaseInvalid(_) => "The database in the backup is not valid.",
            Self::RestoreFailed(_) => "The restore failed; the previous state was put back.",
            Self::RollbackFailed(_) => {
                "The restore failed and the previous state could not be fully put back."
            }
            Self::Database(error) => error.safe_message(),
            Self::Io(_) => "A backup file could not be read or written.",
        }
    }
}

impl From<BackupError> for swr_core::Error {
    fn from(error: BackupError) -> Self {
        swr_core::Error::new("storage", error.code(), error.class(), error.safe_message())
            .with_source(error)
    }
}

/// How the backups run.
#[derive(Clone)]
pub struct BackupOptions {
    /// The data directory.
    pub data_dir: PathBuf,
    /// Version of the application, written in the manifest.
    pub app_version: String,
    /// Limits of an archive read (and of an upload).
    pub limits: Limits,
    /// Whether the station is too busy for the automatic backup now (product writes queued):
    /// it is then postponed, never run.
    pub busy: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Where the events go.
    pub events: EventBus<BackupEvent>,
}

impl std::fmt::Debug for BackupOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackupOptions")
            .field("app_version", &self.app_version)
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
struct State {
    queued: Option<Job>,
    uploading: bool,
    running: Option<JobKind>,
    last: Option<JobReport>,
    last_automatic: Option<SystemTime>,
    next_automatic: Option<SystemTime>,
    postponed: bool,
}

/// A point of the restore where the tests inject a failure (see `restore::apply`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) enum FaultPoint {
    /// After the configuration was applied.
    Configuration,
    /// After the database records were replaced.
    Database,
}

struct Shared {
    database: Database,
    config: Arc<ConfigManager>,
    options: BackupOptions,
    state: Mutex<State>,
    stopped: AtomicBool,
    started: SystemTime,
    #[cfg(test)]
    fault: Mutex<Option<FaultPoint>>,
}

/// The backups: requests from the Web API and the scheduler thread.
#[derive(Clone)]
pub struct Backups {
    shared: Arc<Shared>,
    thread: Arc<Mutex<Option<ThreadHandle>>>,
}

impl std::fmt::Debug for Backups {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Backups").finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Creates `path` for writing, failing when it exists; readable and writable by its owner only
/// on Linux (on Windows it takes the access rules of the data directory).
pub(crate) fn owner_only_file(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Creates the file of an upload at [`UploadSlot::path`] (owner-only on Linux).
///
/// # Errors
/// [`BackupError::Io`] when it cannot be created.
pub fn create_upload_file(path: &Path) -> Result<fs::File, BackupError> {
    Ok(owner_only_file(path)?)
}

/// Creates a directory (and its parents) owner-only on Linux.
fn private_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

/// Removes a work directory and everything in it; a missing one is fine.
fn clear_dir(path: &Path) {
    let _ = fs::remove_dir_all(path);
}

impl Backups {
    /// The backups of the station, without the scheduler thread (see [`Backups::start`]). The
    /// work directories left by a stopped process are emptied.
    #[must_use]
    pub fn new(database: Database, config: Arc<ConfigManager>, options: BackupOptions) -> Self {
        let backups = Self {
            shared: Arc::new(Shared {
                database,
                config,
                options,
                state: Mutex::new(State::default()),
                stopped: AtomicBool::new(false),
                started: SystemTime::now(),
                #[cfg(test)]
                fault: Mutex::new(None),
            }),
            thread: Arc::new(Mutex::new(None)),
        };
        clear_dir(&backups.staging_root());
        clear_dir(&backups.upload_dir());
        let last = backups.list().ok().and_then(|list| {
            list.into_iter()
                .find(|b| b.kind == BackupKind::Automatic)
                .map(|b| b.created_at)
        });
        lock(&backups.shared.state).last_automatic = last;
        backups
    }

    /// [`Backups::new`] and the scheduler thread (`swr-backup`, low priority), which runs the
    /// requested jobs and the automatic backups.
    ///
    /// # Errors
    /// The text of the error when the thread cannot be created.
    pub fn start(
        database: Database,
        config: Arc<ConfigManager>,
        options: BackupOptions,
        threads: &ThreadManager,
    ) -> Result<Self, String> {
        let backups = Self::new(database, config, options);
        let runner = backups.clone();
        let handle = threads
            .spawn(
                ThreadSpec::new("swr-backup", ThreadRole::LowPriority),
                move |stop| {
                    runner.scheduler(stop);
                    Ok(())
                },
            )
            .map_err(|error| error.to_string())?;
        *lock(&backups.thread) = Some(handle);
        Ok(backups)
    }

    /// Stops the scheduler thread; a job in progress ends first.
    #[must_use]
    pub fn shutdown(&self, timeout: Duration) -> bool {
        self.shared.stopped.store(true, Ordering::Release);
        let Some(handle) = lock(&self.thread).take() else {
            return true;
        };
        handle.stop();
        handle.join_timeout(timeout).is_some()
    }

    /// The directory of the backups.
    #[must_use]
    pub fn directory(&self) -> PathBuf {
        self.shared.options.data_dir.join(BACKUP_DIR)
    }

    fn staging_root(&self) -> PathBuf {
        self.shared.options.data_dir.join(TMP_DIR).join(STAGING_DIR)
    }

    fn upload_dir(&self) -> PathBuf {
        self.shared.options.data_dir.join(TMP_DIR).join(UPLOAD_DIR)
    }

    /// The limits of an archive and of an upload.
    #[must_use]
    pub fn limits(&self) -> Limits {
        self.shared.options.limits
    }

    /// The stored backups, newest first. Only files named like a backup are listed.
    ///
    /// # Errors
    /// [`BackupError::Io`] when the directory cannot be read.
    pub fn list(&self) -> Result<Vec<BackupInfo>, BackupError> {
        let entries = match fs::read_dir(self.directory()) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut list = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(id) = name
                .to_str()
                .and_then(|n| n.strip_suffix(&format!(".{EXTENSION}")))
            else {
                continue;
            };
            let Some((created_at, kind)) = parse_id(id) else {
                continue;
            };
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.is_file() {
                list.push(BackupInfo {
                    id: id.to_owned(),
                    kind,
                    created_at,
                    size: metadata.len(),
                });
            }
        }
        list.sort_by(|a, b| b.created_at.cmp(&a.created_at).then(b.id.cmp(&a.id)));
        Ok(list)
    }

    /// The file of a stored backup.
    ///
    /// # Errors
    /// [`BackupError::NotFound`] for an identifier that is not a backup's or names no file.
    pub fn path_of(&self, id: &str) -> Result<PathBuf, BackupError> {
        if parse_id(id).is_none() {
            return Err(BackupError::NotFound);
        }
        // The single confinement helper: a symbolic link in the directory is not a backup.
        let path = swr_core::confine::resolve_in(&self.directory(), &format!("{id}.{EXTENSION}"))
            .map_err(|_| BackupError::NotFound)?;
        if path.is_file() {
            Ok(path)
        } else {
            Err(BackupError::NotFound)
        }
    }

    /// Removes a stored backup. Refused while a job runs or waits.
    ///
    /// # Errors
    /// [`BackupError::NotFound`], [`BackupError::Busy`], [`BackupError::Io`].
    pub fn delete(&self, id: &str) -> Result<(), BackupError> {
        let state = lock(&self.shared.state);
        if state.running.is_some() || state.queued.is_some() || state.uploading {
            return Err(BackupError::Busy);
        }
        let path = self.path_of(id)?;
        fs::remove_file(path)?;
        drop(state);
        self.publish(BackupEvent::Removed {
            id: id.to_owned(),
            pruned: false,
        });
        Ok(())
    }

    /// The state of the backups.
    #[must_use]
    pub fn status(&self) -> BackupStatus {
        let state = lock(&self.shared.state);
        BackupStatus {
            running: state.running,
            queued: if state.uploading {
                Some(JobKind::Upload)
            } else {
                state.queued.as_ref().map(Job::kind)
            },
            last: state.last.clone(),
            next_automatic: state.next_automatic,
            postponed: state.postponed,
        }
    }

    fn request(&self, job: Job) -> Result<(), BackupError> {
        if self.shared.stopped.load(Ordering::Acquire) {
            return Err(BackupError::Stopped);
        }
        let mut state = lock(&self.shared.state);
        if state.running.is_some() || state.queued.is_some() || state.uploading {
            return Err(BackupError::Busy);
        }
        state.queued = Some(job);
        Ok(())
    }

    /// Asks for a manual backup.
    ///
    /// # Errors
    /// [`BackupError::Busy`] or [`BackupError::Stopped`].
    pub fn request_create(&self) -> Result<(), BackupError> {
        self.request(Job::Create(BackupKind::Manual))
    }

    /// Asks for the verification of a stored backup.
    ///
    /// # Errors
    /// [`BackupError::NotFound`], [`BackupError::Busy`] or [`BackupError::Stopped`].
    pub fn request_verify(&self, id: &str) -> Result<(), BackupError> {
        self.path_of(id)?;
        self.request(Job::Verify(Source::Stored(id.to_owned())))
    }

    /// Asks for the restore of a stored backup; `confirm` must be `true`.
    ///
    /// # Errors
    /// [`BackupError::ConfirmationRequired`], [`BackupError::NotFound`], [`BackupError::Busy`]
    /// or [`BackupError::Stopped`].
    pub fn request_restore(&self, id: &str, confirm: bool) -> Result<(), BackupError> {
        if !confirm {
            return Err(BackupError::ConfirmationRequired);
        }
        self.path_of(id)?;
        self.request(Job::Restore(Source::Stored(id.to_owned())))
    }

    /// Reserves the upload: no other job starts until the slot is submitted or dropped. The
    /// caller writes the file at [`UploadSlot::path`], never past [`Limits::max_archive_bytes`].
    ///
    /// # Errors
    /// [`BackupError::Busy`], [`BackupError::Stopped`] or [`BackupError::Io`].
    pub fn begin_upload(&self) -> Result<UploadSlot, BackupError> {
        if self.shared.stopped.load(Ordering::Acquire) {
            return Err(BackupError::Stopped);
        }
        {
            let mut state = lock(&self.shared.state);
            if state.running.is_some() || state.queued.is_some() || state.uploading {
                return Err(BackupError::Busy);
            }
            state.uploading = true;
        }
        let slot = UploadSlot {
            backups: self.clone(),
            path: self.upload_dir().join(format!("upload.{EXTENSION}")),
            submitted: false,
        };
        clear_dir(&self.upload_dir());
        private_dir(&self.upload_dir())?;
        Ok(slot)
    }

    fn publish(&self, event: BackupEvent) {
        self.shared.options.events.publish(event);
    }

    /// Runs the job waiting, if any, on the calling thread (a dedicated thread; the scheduler
    /// does it). Returns whether one ran.
    #[must_use = "false: no job was waiting"]
    pub fn run_queued_blocking(&self) -> bool {
        let job = {
            let mut state = lock(&self.shared.state);
            let Some(job) = state.queued.take() else {
                return false;
            };
            state.running = Some(job.kind());
            job
        };
        let started_at = SystemTime::now();
        let mut report = JobReport {
            kind: job.kind(),
            source: None,
            started_at,
            finished_at: started_at,
            error: None,
            created: None,
            verified: None,
            restored: None,
        };
        match &job {
            Job::Create(kind) => match self.create_blocking(*kind) {
                Ok(info) => {
                    report.source = Some(info.id.clone());
                    report.created = Some(info);
                }
                Err(error) => report.error = Some((error.code(), error.detail())),
            },
            Job::Verify(source) => {
                report.source = Some(source.name().to_owned());
                match self.verify_blocking(source) {
                    Ok(verified) => report.verified = Some(verified),
                    Err(error) => report.error = Some((error.code(), error.detail())),
                }
            }
            Job::Restore(source) => {
                report.source = Some(source.name().to_owned());
                match self.restore_blocking(source) {
                    Ok((verified, restored)) => {
                        report.verified = Some(verified);
                        report.restored = Some(restored);
                    }
                    Err(error) => report.error = Some((error.code(), error.detail())),
                }
            }
        }
        if matches!(
            job,
            Job::Verify(Source::Upload) | Job::Restore(Source::Upload)
        ) {
            clear_dir(&self.upload_dir());
        }
        report.finished_at = SystemTime::now();
        let mut state = lock(&self.shared.state);
        state.running = None;
        state.last = Some(report);
        true
    }

    fn scheduler(&self, stop: &StopToken) {
        let mut announced = false;
        while !stop.is_stopped() && !self.shared.stopped.load(Ordering::Acquire) {
            if self.run_queued_blocking() {
                continue;
            }
            let now = SystemTime::now();
            if self.automatic_due(now) {
                if (self.shared.options.busy)() {
                    lock(&self.shared.state).postponed = true;
                    if !announced {
                        self.publish(BackupEvent::Postponed);
                        announced = true;
                    }
                } else if self.request(Job::Create(BackupKind::Automatic)).is_ok() {
                    announced = false;
                    lock(&self.shared.state).postponed = false;
                    let _ = self.run_queued_blocking();
                    // A failed automatic backup waits for the next interval, not the next tick.
                    let mut state = lock(&self.shared.state);
                    state.last_automatic = Some(SystemTime::now());
                    continue;
                }
            }
            if stop.wait_timeout(TICK) {
                break;
            }
        }
    }

    /// Whether the automatic backup is due at `now`; records when it will be.
    fn automatic_due(&self, now: SystemTime) -> bool {
        let interval_hours = self
            .shared
            .config
            .snapshot()
            .settings()
            .storage
            .backup_interval_hours;
        let mut state = lock(&self.shared.state);
        if interval_hours == 0 {
            state.next_automatic = None;
            state.postponed = false;
            return false;
        }
        let interval = Duration::from_secs(interval_hours.saturating_mul(3600));
        let next = match state.last_automatic {
            Some(last) => last.checked_add(interval),
            None => self.shared.started.checked_add(FIRST_AUTOMATIC_DELAY),
        };
        state.next_automatic = next;
        next.is_some_and(|due| due <= now)
    }

    /// Makes a backup now, on the calling thread: the configuration document and a logical
    /// snapshot of the database, written to `<data>/backups/<id>.swrbak` through a temporary file.
    /// An automatic or safety backup then removes the oldest of its kind beyond the kept count.
    fn create_blocking(&self, kind: BackupKind) -> Result<BackupInfo, BackupError> {
        let result = self.create_inner(kind);
        match &result {
            Ok(info) => {
                self.publish(BackupEvent::Created {
                    id: info.id.clone(),
                    kind,
                    size: info.size,
                });
                self.prune(kind);
            }
            Err(error) => self.publish(BackupEvent::CreateFailed {
                kind,
                code: error.code(),
            }),
        }
        result
    }

    fn create_inner(&self, kind: BackupKind) -> Result<BackupInfo, BackupError> {
        let staging = self.staging_root().join("create");
        clear_dir(&staging);
        private_dir(&staging)?;
        let result = self.write_backup(kind, &staging);
        clear_dir(&staging);
        result
    }

    fn write_backup(&self, kind: BackupKind, staging: &Path) -> Result<BackupInfo, BackupError> {
        let shared = &self.shared;
        let document = swr_config::backup::backup_document(shared.config.snapshot().settings())
            .map_err(|_| BackupError::Io("configuration".into()))?;
        let configuration = staging.join(CONFIGURATION_ENTRY);
        {
            use std::io::Write;
            let mut file = owner_only_file(&configuration)?;
            file.write_all(&serde_json::to_vec_pretty(&document).unwrap_or_default())?;
            file.sync_all()?;
        }
        let database = staging.join(DATABASE_ENTRY);
        let summary = shared.database.export_blocking(database.clone())?;
        let created = SystemTime::now();
        let entries = [
            (CONFIGURATION_ENTRY, &configuration),
            (DATABASE_ENTRY, &database),
        ]
        .into_iter()
        .map(|(name, path)| {
            Ok(Entry {
                name,
                size: fs::metadata(path)?.len(),
                sha256: checksum_of_file(path)?,
            })
        })
        .collect::<Result<Vec<_>, io::Error>>()?;
        let manifest = Manifest {
            kind,
            application: shared.options.app_version.clone(),
            created_at: names::rfc3339(created),
            configuration_schema_version: swr_config::SCHEMA_VERSION,
            database_schema_version: summary.schema_version,
            database_engine: shared.database.backend().name().to_owned(),
            entries,
        };
        let directory = self.directory();
        private_dir(&directory)?;
        let (id, path) = (1..=99)
            .map(|n| {
                let id = names::backup_id(created, kind, n);
                let path = directory.join(format!("{id}.{EXTENSION}"));
                (id, path)
            })
            .find(|(_, path)| !path.exists())
            .ok_or(BackupError::Io("AlreadyExists".into()))?;
        let size = archive::write(&path, &manifest.to_bytes(), &configuration, &database)?;
        Ok(BackupInfo {
            id,
            kind,
            created_at: names::truncate_to_second(created),
            size,
        })
    }

    /// Removes the oldest backups of `kind` beyond its kept count (manual backups are kept).
    fn prune(&self, kind: BackupKind) {
        let keep = match kind {
            BackupKind::Manual => return,
            BackupKind::Safety => SAFETY_KEPT,
            BackupKind::Automatic => usize::try_from(
                self.shared
                    .config
                    .snapshot()
                    .settings()
                    .storage
                    .backup_keep
                    .max(1),
            )
            .unwrap_or(usize::MAX),
        };
        let Ok(list) = self.list() else {
            return;
        };
        for old in list.into_iter().filter(|b| b.kind == kind).skip(keep) {
            if let Ok(path) = self.path_of(&old.id)
                && fs::remove_file(path).is_ok()
            {
                self.publish(BackupEvent::Removed {
                    id: old.id,
                    pruned: true,
                });
            }
        }
    }

    fn archive_path(&self, source: &Source) -> Result<PathBuf, BackupError> {
        match source {
            Source::Stored(id) => self.path_of(id),
            Source::Upload => Ok(self.upload_dir().join(format!("upload.{EXTENSION}"))),
        }
    }

    fn verify_blocking(&self, source: &Source) -> Result<VerifyReport, BackupError> {
        let staging = self.staging_root().join("verify");
        clear_dir(&staging);
        private_dir(&staging)?;
        let result = self
            .archive_path(source)
            .and_then(|path| verify::prepare(self, &path, &staging))
            .map(|prepared| prepared.report);
        clear_dir(&staging);
        self.publish(BackupEvent::Verified {
            source: source.name().to_owned(),
            code: result.as_ref().err().map(BackupError::code),
        });
        result
    }

    fn restore_blocking(
        &self,
        source: &Source,
    ) -> Result<(VerifyReport, RestoreReport), BackupError> {
        let name = source.name().to_owned();
        self.publish(BackupEvent::RestoreStarting {
            source: name.clone(),
        });
        let staging = self.staging_root().join("restore");
        clear_dir(&staging);
        private_dir(&staging)?;
        let result = self
            .archive_path(source)
            .and_then(|path| verify::prepare(self, &path, &staging))
            .and_then(|prepared| {
                let report = prepared.report.clone();
                restore::apply(self, &prepared, &staging).map(|restored| (report, restored))
            });
        clear_dir(&staging);
        match &result {
            Ok((_, restored)) => self.publish(BackupEvent::Restored {
                source: name,
                safety: restored.safety_backup.clone(),
                restart_required: restored.restart_required.clone(),
            }),
            Err(error) => self.publish(BackupEvent::RestoreFailed {
                source: name,
                code: error.code(),
                rolled_back: matches!(error, BackupError::RestoreFailed(_)),
            }),
        }
        result
    }
}

/// An upload in progress (see [`Backups::begin_upload`]). Dropped without being submitted, it
/// frees the reservation and removes the file.
#[derive(Debug)]
pub struct UploadSlot {
    backups: Backups,
    path: PathBuf,
    submitted: bool,
}

impl UploadSlot {
    /// Where the upload is written: a file of this module's choosing in `<data>/tmp`.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The largest upload accepted, in bytes.
    #[must_use]
    pub fn max_bytes(&self) -> u64 {
        self.backups.limits().max_archive_bytes
    }

    /// Hands the uploaded file to a verification, or to a restore when `restore` (which needs
    /// `confirm`).
    ///
    /// # Errors
    /// [`BackupError::ConfirmationRequired`] (the upload is dropped).
    pub fn submit(mut self, restore: bool, confirm: bool) -> Result<(), BackupError> {
        if restore && !confirm {
            return Err(BackupError::ConfirmationRequired);
        }
        let job = if restore {
            Job::Restore(Source::Upload)
        } else {
            Job::Verify(Source::Upload)
        };
        let mut state = lock(&self.backups.shared.state);
        state.uploading = false;
        state.queued = Some(job);
        self.submitted = true;
        Ok(())
    }
}

impl Drop for UploadSlot {
    fn drop(&mut self) {
        if !self.submitted {
            lock(&self.backups.shared.state).uploading = false;
            clear_dir(&self.backups.upload_dir());
        }
    }
}
