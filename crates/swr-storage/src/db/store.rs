// SPDX-License-Identifier: GPL-3.0-or-later

//! The database store (task 154): opens a backend, upgrades it, and serves requests on dedicated
//! database threads — one writer and a fixed number of readers — fed by bounded queues behind an
//! asynchronous facade. A full queue answers [`DbError::Busy`] at once; nothing here ever blocks
//! the caller, so an asynchronous runtime worker or a reception thread never waits on the database
//! (`docs/modules/swr-storage.md#database`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use async_channel::{Receiver, Sender, TrySendError};
use swr_core::{
    EventBus, StandardState, StateReason, StopToken, ThreadHandle, ThreadManager, ThreadRole,
    ThreadSpec,
};

use super::backends::sqlite::SqliteBackend;
use super::contract::{
    Backend, BackendKind, IntegrityReport, Purpose, Session, query, transaction,
};
use super::error::DbError;
use super::export::{self, ExportSummary};
use super::migrations::{self, Migration};
use super::value::DbValue;

/// Default number of read connections, when no profile gives one.
pub const DEFAULT_READ_CONNECTIONS: usize = 2;
/// Default capacity of each request queue, when no profile gives one.
pub const DEFAULT_QUEUE_CAPACITY: usize = 64;
/// Most read connections.
pub const MAX_READ_CONNECTIONS: usize = 16;
/// First wait before connecting again to a server that cannot be reached.
pub const DEFAULT_RECONNECT_INITIAL: Duration = Duration::from_secs(1);
/// Longest wait between two connection attempts.
pub const DEFAULT_RECONNECT_MAX: Duration = Duration::from_secs(60);
/// Shortest interval between two refreshes of the size in the information.
const SIZE_REFRESH: Duration = Duration::from_secs(1);

/// File name of the SQLite credential store, in the directory of the metadata file.
pub const CREDENTIAL_FILE: &str = "auth.sqlite";

/// Path of the SQLite credential store: [`CREDENTIAL_FILE`] beside the metadata file.
#[must_use]
pub fn credential_file(settings: &swr_config::Database, data_dir: &Path) -> PathBuf {
    let metadata = settings.resolved_sqlite_file(data_dir);
    metadata.parent().map_or_else(
        || data_dir.join(CREDENTIAL_FILE),
        |dir| dir.join(CREDENTIAL_FILE),
    )
}

/// File name of the SQLite text index store (task 376), in the directory of the metadata file.
pub const TEXT_INDEX_FILE: &str = "text-index.sqlite";

/// Path of the SQLite text index store: [`TEXT_INDEX_FILE`] beside the metadata file.
#[must_use]
pub fn text_index_file(settings: &swr_config::Database, data_dir: &Path) -> PathBuf {
    let metadata = settings.resolved_sqlite_file(data_dir);
    metadata.parent().map_or_else(
        || data_dir.join(TEXT_INDEX_FILE),
        |dir| dir.join(TEXT_INDEX_FILE),
    )
}

/// Companion file name suffixes of the database file, the empty one being the file itself.
const FILE_SUFFIXES: &[&str] = &["", "-wal", "-shm", "-journal"];

/// Every file the local database can hold on disk: the metadata file and its companions.
#[must_use]
pub fn database_files(settings: &swr_config::Database, data_dir: &Path) -> Vec<PathBuf> {
    let file = settings.resolved_sqlite_file(data_dir);
    FILE_SUFFIXES
        .iter()
        .map(|suffix| {
            let mut name = file.as_os_str().to_os_string();
            name.push(suffix);
            PathBuf::from(name)
        })
        .collect()
}

/// A local store written by a newer version of the application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewerStore {
    /// File name.
    pub file: String,
    /// Schema version of the store.
    pub found: u32,
    /// Newest schema version this program knows.
    pub supported: u32,
}

/// The local stores (metadata, credentials, text index) a newer version of the application wrote,
/// for the decision to start (task 141). Read-only; a missing store, a server backend and a store
/// that cannot be read answer nothing here: opening them reports their own errors.
#[must_use]
pub fn newer_stores(settings: &swr_config::Database, data_dir: &Path) -> Vec<NewerStore> {
    if BackendKind::from_config(settings.backend) != BackendKind::Sqlite {
        return Vec::new();
    }
    [
        (
            settings.resolved_sqlite_file(data_dir),
            migrations::MIGRATIONS,
        ),
        (
            credential_file(settings, data_dir),
            migrations::CREDENTIAL_MIGRATIONS,
        ),
        (
            text_index_file(settings, data_dir),
            migrations::TEXT_INDEX_MIGRATIONS,
        ),
    ]
    .into_iter()
    .filter(|(file, _)| file.is_file())
    .filter_map(|(file, known)| {
        let mut probe = SqliteBackend::new(&file).connect(Purpose::Read).ok()?;
        let applied = migrations::applied(probe.as_mut()).ok()?;
        match migrations::verify(&applied, known, BackendKind::Sqlite) {
            Err(DbError::Newer { found, supported }) => Some(NewerStore {
                file: file.file_name()?.to_string_lossy().into_owned(),
                found,
                supported,
            }),
            _ => None,
        }
    })
    .collect()
}

/// Pre-migration backups kept per store by default.
pub const DEFAULT_MIGRATION_BACKUPS_KEPT: usize = 3;

/// How the store is opened.
#[derive(Clone)]
pub struct DatabaseOptions {
    /// Read connections, each on its own thread (`databaseReadConnections` of the profile).
    pub read_connections: usize,
    /// Capacity of each request queue (`databaseQueueCapacity` of the profile).
    pub queue_capacity: usize,
    /// Checks the integrity at open even after a clean shutdown (task 158 asks for it after an
    /// unexpected one; the store also checks by itself when it was not closed cleanly).
    pub check_integrity: bool,
    /// Application version recorded in the store.
    pub app_version: String,
    /// Backups taken before a schema migration that are kept per store (at least one).
    pub migration_backups_kept: usize,
    /// Takes the backup before a migration; `false` only by the owner's explicit setting, and the
    /// migration then runs without a way back (the log says so).
    pub migration_backup: bool,
    /// Free space of a volume, to refuse a backup that does not fit; `None` skips the check.
    pub free_space: Option<crate::guard::FreeSpace>,
    /// First wait before connecting again to an unreachable server.
    pub reconnect_initial: Duration,
    /// Longest wait between two attempts.
    pub reconnect_max: Duration,
}

impl std::fmt::Debug for DatabaseOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DatabaseOptions")
            .field("read_connections", &self.read_connections)
            .field("queue_capacity", &self.queue_capacity)
            .field("check_integrity", &self.check_integrity)
            .field("app_version", &self.app_version)
            .field("migration_backups_kept", &self.migration_backups_kept)
            .field("migration_backup", &self.migration_backup)
            .field("free_space", &self.free_space.as_ref().map(|_| "fn"))
            .finish_non_exhaustive()
    }
}

impl Default for DatabaseOptions {
    fn default() -> Self {
        Self {
            read_connections: DEFAULT_READ_CONNECTIONS,
            queue_capacity: DEFAULT_QUEUE_CAPACITY,
            check_integrity: false,
            app_version: swr_core::APP_VERSION.to_owned(),
            migration_backups_kept: DEFAULT_MIGRATION_BACKUPS_KEPT,
            migration_backup: true,
            free_space: None,
            reconnect_initial: DEFAULT_RECONNECT_INITIAL,
            reconnect_max: DEFAULT_RECONNECT_MAX,
        }
    }
}

/// Whether the store holds connections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    /// Not connected yet.
    Connecting,
    /// Serving requests.
    Connected,
    /// The connection was lost; connecting again.
    Reconnecting,
    /// Not serving: refused (see the state) or shut down.
    Closed,
}

impl ConnectionState {
    /// Stable name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::Connected => "connected",
            Self::Reconnecting => "reconnecting",
            Self::Closed => "closed",
        }
    }
}

/// What the store tells monitoring. Never a path, a host or a credential.
#[derive(Debug, Clone, PartialEq)]
pub struct DatabaseInfo {
    /// The engine.
    pub backend: BackendKind,
    /// Standard state of the store.
    pub state: StandardState,
    /// Connections.
    pub connection: ConnectionState,
    /// Engine and version (`SQLite 3.54.1`).
    pub engine_version: Option<String>,
    /// Schema version of the store, once read.
    pub schema_version: Option<u32>,
    /// Newest schema version this application knows.
    pub latest_schema_version: u32,
    /// The last integrity check.
    pub integrity: Option<IntegrityReport>,
    /// Size in bytes (file, or what the server reports).
    pub size_bytes: Option<u64>,
    /// Time of the last connection to a server (none for an embedded engine).
    pub latency: Option<Duration>,
}

/// Something the composition root logs (Storage category). Never a path, a host or a secret.
#[derive(Debug, Clone, PartialEq)]
pub enum DatabaseEvent {
    /// The store is open and serving.
    Opened {
        /// The engine.
        backend: BackendKind,
        /// Its schema version.
        schema_version: u32,
        /// Whether it was created now.
        created: bool,
    },
    /// Migrations were applied.
    Migrated {
        /// Version before.
        from: u32,
        /// Version after.
        to: u32,
    },
    /// A migration failed and was rolled back; the store keeps its previous version.
    MigrationFailed {
        /// The migration.
        number: u32,
        /// The copy kept from before the migrations, by file name.
        kept_copy: Option<String>,
    },
    /// The store was not opened; the code says why (newer, altered, not implemented, I/O…).
    Refused {
        /// Error code.
        code: &'static str,
    },
    /// A verified backup was taken before a migration.
    MigrationBackup {
        /// Version before.
        from: u32,
        /// Version the migration leads to.
        to: u32,
        /// File name of the backup (in the `backups` folder).
        file: String,
        /// Size in bytes.
        bytes: u64,
    },
    /// The owner turned the pre-migration backup off and a migration ran without one.
    MigrationWithoutBackup {
        /// Version before.
        from: u32,
        /// Version after.
        to: u32,
    },
    /// A damaged store was kept under a new name and a new one created.
    DamagedPreserved {
        /// File name it was kept under.
        preserved_as: String,
    },
    /// An integrity check ran.
    IntegrityChecked {
        /// Whether nothing is wrong.
        ok: bool,
        /// Number of findings.
        findings: usize,
        /// Whether it ran at open.
        at_open: bool,
    },
    /// The server cannot be reached; next attempt after the wait.
    Unreachable {
        /// Attempts so far.
        attempt: u32,
        /// Wait before the next one.
        retry_in: Duration,
    },
    /// The connection to the server is back.
    Reconnected,
    /// The store was closed.
    Closed {
        /// Whether every thread stopped within the deadline.
        clean: bool,
    },
}

/// A request to a database thread. Returns whether the connection was lost.
type Job = Box<dyn FnOnce(&mut dyn Session) -> bool + Send>;

struct Queues {
    write: Sender<Job>,
    read: Sender<Job>,
}

/// State shared with the database threads.
struct Shared {
    backend: Option<Arc<dyn Backend>>,
    kind: BackendKind,
    options: DatabaseOptions,
    migrations: Vec<Migration>,
    info: Mutex<DatabaseInfo>,
    events: EventBus<DatabaseEvent>,
    /// Requests are refused while a connection is being re-established.
    serving: AtomicBool,
}

struct Inner {
    shared: Arc<Shared>,
    queues: Mutex<Option<Queues>>,
    handles: Mutex<Vec<ThreadHandle>>,
    threads: ThreadManager,
}

/// Handle on the store; clones share it.
#[derive(Clone)]
pub struct Database {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Database")
            .field("backend", &self.inner.shared.kind)
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn reason(error: &DbError) -> StateReason {
    StateReason::new(error.code(), error.safe_message())
}

impl Shared {
    fn set_state(&self, state: StandardState, connection: ConnectionState) {
        let mut info = lock(&self.info);
        info.state = state;
        info.connection = connection;
    }

    fn refuse(&self, error: &DbError) {
        self.serving.store(false, Ordering::Release);
        self.set_state(StandardState::Error(reason(error)), ConnectionState::Closed);
        self.events
            .publish(DatabaseEvent::Refused { code: error.code() });
    }
}

/// What a successful open hands to the threads.
struct Opened {
    writer: Box<dyn Session>,
    readers: Vec<Box<dyn Session>>,
    version: u32,
    created: bool,
}

impl Database {
    /// Opens the store the `database` section names: SQLite in the data directory; a server
    /// backend is `Not Implemented` in this version (tasks 235, 236) and the store answers
    /// [`DbError::Unavailable`] with the state `Error` — never a silent fallback to SQLite.
    #[must_use]
    pub fn open_config(
        settings: &swr_config::Database,
        data_dir: &Path,
        options: DatabaseOptions,
        threads: &ThreadManager,
        events: EventBus<DatabaseEvent>,
    ) -> Self {
        let kind = BackendKind::from_config(settings.backend);
        match kind {
            BackendKind::Sqlite => Self::open(
                Arc::new(SqliteBackend::new(settings.resolved_sqlite_file(data_dir))),
                options,
                threads,
                events,
            ),
            BackendKind::Postgresql | BackendKind::Mariadb => {
                let database =
                    Self::build(None, kind, options, migrations::MIGRATIONS, threads, events);
                database.inner.shared.refuse(&DbError::NotImplemented);
                database
            }
        }
    }

    /// Opens the credential store (task 116, ADR-015 as amended by ADR-024): for SQLite the file
    /// [`CREDENTIAL_FILE`] beside the metadata file, created owner-only, with its own migration
    /// set ([`migrations::CREDENTIAL_MIGRATIONS`]). A server backend is `Not Implemented` in this
    /// version, like the metadata store, and the store answers [`DbError::Unavailable`].
    #[must_use]
    pub fn open_credentials(
        settings: &swr_config::Database,
        data_dir: &Path,
        options: DatabaseOptions,
        threads: &ThreadManager,
        events: EventBus<DatabaseEvent>,
    ) -> Self {
        let kind = BackendKind::from_config(settings.backend);
        match kind {
            BackendKind::Sqlite => Self::open_with(
                Arc::new(SqliteBackend::new(credential_file(settings, data_dir))),
                options,
                migrations::CREDENTIAL_MIGRATIONS,
                threads,
                events,
            ),
            BackendKind::Postgresql | BackendKind::Mariadb => {
                let database = Self::build(
                    None,
                    kind,
                    options,
                    migrations::CREDENTIAL_MIGRATIONS,
                    threads,
                    events,
                );
                database.inner.shared.refuse(&DbError::NotImplemented);
                database
            }
        }
    }

    /// Opens the text index store (task 376): for SQLite the file [`TEXT_INDEX_FILE`] beside the
    /// metadata file, with its own migration set ([`migrations::TEXT_INDEX_MIGRATIONS`]). A server
    /// backend is `Not Implemented` in this version and the store answers [`DbError::Unavailable`].
    #[must_use]
    pub fn open_text_index(
        settings: &swr_config::Database,
        data_dir: &Path,
        options: DatabaseOptions,
        threads: &ThreadManager,
        events: EventBus<DatabaseEvent>,
    ) -> Self {
        let kind = BackendKind::from_config(settings.backend);
        match kind {
            BackendKind::Sqlite => Self::open_with(
                Arc::new(SqliteBackend::new(text_index_file(settings, data_dir))),
                options,
                migrations::TEXT_INDEX_MIGRATIONS,
                threads,
                events,
            ),
            BackendKind::Postgresql | BackendKind::Mariadb => {
                let database = Self::build(
                    None,
                    kind,
                    options,
                    migrations::TEXT_INDEX_MIGRATIONS,
                    threads,
                    events,
                );
                database.inner.shared.refuse(&DbError::NotImplemented);
                database
            }
        }
    }

    /// Opens `backend` with the migrations of this version.
    #[must_use]
    pub fn open(
        backend: Arc<dyn Backend>,
        options: DatabaseOptions,
        threads: &ThreadManager,
        events: EventBus<DatabaseEvent>,
    ) -> Self {
        Self::open_with(backend, options, migrations::MIGRATIONS, threads, events)
    }

    /// Opens `backend` with a given migration set (tests of the runner use their own).
    #[must_use]
    pub(crate) fn open_with(
        backend: Arc<dyn Backend>,
        options: DatabaseOptions,
        migrations: &[Migration],
        threads: &ThreadManager,
        events: EventBus<DatabaseEvent>,
    ) -> Self {
        let kind = backend.kind();
        let database = Self::build(Some(backend), kind, options, migrations, threads, events);
        match database.attempt() {
            Ok(opened) => database.serve(opened),
            Err(DbError::Unavailable) if kind != BackendKind::Sqlite => {
                database.keep_connecting();
            }
            Err(error) => database.inner.shared.refuse(&error),
        }
        database
    }

    fn build(
        backend: Option<Arc<dyn Backend>>,
        kind: BackendKind,
        mut options: DatabaseOptions,
        migrations: &[Migration],
        threads: &ThreadManager,
        events: EventBus<DatabaseEvent>,
    ) -> Self {
        options.read_connections = options.read_connections.clamp(1, MAX_READ_CONNECTIONS);
        options.queue_capacity = options.queue_capacity.max(1);
        let latest = migrations.last().map_or(0, |m| m.number);
        let shared = Arc::new(Shared {
            backend,
            kind,
            options,
            migrations: migrations.to_vec(),
            info: Mutex::new(DatabaseInfo {
                backend: kind,
                state: StandardState::Initializing,
                connection: ConnectionState::Connecting,
                engine_version: None,
                schema_version: None,
                latest_schema_version: latest,
                integrity: None,
                size_bytes: None,
                latency: None,
            }),
            events,
            serving: AtomicBool::new(false),
        });
        Self {
            inner: Arc::new(Inner {
                shared,
                queues: Mutex::new(None),
                handles: Mutex::new(Vec::new()),
                threads: threads.clone(),
            }),
        }
    }

    /// One attempt to open: check, upgrade and connect. A damaged embedded store is kept under a
    /// new name and replaced once.
    fn attempt(&self) -> Result<Opened, DbError> {
        match self.attempt_once() {
            Err(DbError::Corrupt) => {
                let shared = &self.inner.shared;
                let backend = shared.backend.as_ref().ok_or(DbError::Unavailable)?;
                // A server is never altered: the default `preserve_damaged` refuses.
                let preserved_as = backend.preserve_damaged()?;
                shared
                    .events
                    .publish(DatabaseEvent::DamagedPreserved { preserved_as });
                let opened = self.attempt_once()?;
                lock(&shared.info).state = StandardState::Warning(reason(&DbError::Corrupt));
                Ok(opened)
            }
            other => other,
        }
    }

    fn attempt_once(&self) -> Result<Opened, DbError> {
        let shared = &self.inner.shared;
        let backend = shared.backend.as_ref().ok_or(DbError::Unavailable)?;
        let started = Instant::now();
        let created = backend.prepare()?;
        // Read first, on a read-only connection: a newer or altered store is never modified.
        let mut probe = backend.connect(Purpose::Read)?;
        if shared.kind != BackendKind::Sqlite {
            lock(&shared.info).latency = Some(started.elapsed());
        }
        let applied = migrations::applied(probe.as_mut())?;
        let version = migrations::verify(&applied, &shared.migrations, shared.kind)?;
        let unclean = version >= 1 && was_in_use(probe.as_mut())?;
        if unclean || shared.options.check_integrity {
            let findings = backend.integrity(probe.as_mut())?;
            let report = IntegrityReport::from_findings(findings);
            shared.events.publish(DatabaseEvent::IntegrityChecked {
                ok: report.ok,
                findings: report.findings.len(),
                at_open: true,
            });
            let ok = report.ok;
            lock(&shared.info).integrity = Some(report);
            if !ok {
                return Err(DbError::Corrupt);
            }
        }
        let mut writer = backend.connect(Purpose::Write)?;
        let latest = shared.migrations.last().map_or(0, |m| m.number);
        let mut reached = version;
        if version < latest {
            reached = self.migrate(backend.as_ref(), probe.as_mut(), writer.as_mut(), version)?;
        }
        drop(probe);
        mark_open(writer.as_mut(), &shared.options.app_version)?;
        let mut readers = Vec::with_capacity(shared.options.read_connections);
        for _ in 0..shared.options.read_connections {
            readers.push(backend.connect(Purpose::Read)?);
        }
        let engine = backend.engine_version(writer.as_mut()).ok();
        let mut info = lock(&shared.info);
        info.engine_version = engine;
        info.schema_version = Some(reached);
        info.size_bytes = backend.size();
        drop(info);
        Ok(Opened {
            writer,
            readers,
            version: reached,
            created,
        })
    }

    /// Applies the pending migrations; an embedded store is copied first and the copy kept until
    /// they succeed.
    fn migrate(
        &self,
        backend: &dyn Backend,
        probe: &mut dyn Session,
        writer: &mut dyn Session,
        from: u32,
    ) -> Result<u32, DbError> {
        let shared = &self.inner.shared;
        let target = shared.migrations.last().map_or(from, |m| m.number);
        let copy = if from >= 1 && backend.can_copy() {
            if shared.options.migration_backup {
                Some(self.back_up(backend, probe, from, target)?)
            } else {
                shared
                    .events
                    .publish(DatabaseEvent::MigrationWithoutBackup { from, to: target });
                None
            }
        } else {
            None
        };
        match migrations::apply(
            writer,
            &shared.migrations,
            from,
            &shared.options.app_version,
        ) {
            Ok(to) => {
                if copy.is_some() {
                    backend.prune_pre_migration_copies(shared.options.migration_backups_kept);
                }
                shared.events.publish(DatabaseEvent::Migrated { from, to });
                Ok(to)
            }
            Err(error) => {
                let number = match error {
                    DbError::MigrationFailed { number } => number,
                    _ => from + 1,
                };
                shared.events.publish(DatabaseEvent::MigrationFailed {
                    number,
                    kept_copy: copy.as_deref().and_then(file_name),
                });
                if let Ok(applied) = migrations::applied(writer) {
                    lock(&shared.info).schema_version = applied.last().map(|a| a.number);
                }
                Err(error)
            }
        }
    }

    /// Takes the verified backup that makes a rollback to the older program possible. Any failure
    /// (no folder, not enough space, copy or verification) stops the migration.
    fn back_up(
        &self,
        backend: &dyn Backend,
        probe: &mut dyn Session,
        from: u32,
        to: u32,
    ) -> Result<PathBuf, DbError> {
        let shared = &self.inner.shared;
        let path = backend
            .pre_migration_copy_path(from, to)
            .ok_or_else(|| DbError::Io("BackupFolder".into()))?;
        if let (Some(free), Some(size), Some(folder)) =
            (&shared.options.free_space, backend.size(), path.parent())
        {
            // A copy is never larger than the store; the same again is kept as margin.
            if free(folder).is_some_and(|available| available < size.saturating_mul(2)) {
                return Err(DbError::Io("BackupNoSpace".into()));
            }
        }
        let made = backend
            .copy_to(probe, &path)
            .and_then(|()| backend.verify_copy(&path, from));
        if let Err(error) = made {
            let _ = std::fs::remove_file(&path);
            return Err(error);
        }
        let bytes = std::fs::metadata(&path).map_or(0, |m| m.len());
        shared.events.publish(DatabaseEvent::MigrationBackup {
            from,
            to,
            file: file_name(&path).unwrap_or_default(),
            bytes,
        });
        Ok(path)
    }

    /// Starts the threads over the connections of a successful open.
    fn serve(&self, opened: Opened) {
        let shared = Arc::clone(&self.inner.shared);
        let capacity = shared.options.queue_capacity;
        let (write_tx, write_rx) = async_channel::bounded::<Job>(capacity);
        let (read_tx, read_rx) = async_channel::bounded::<Job>(capacity);
        let mut handles = Vec::new();
        let mut spawned = true;
        let writer = WorkerSpec {
            name: "swr-db-write".to_owned(),
            role: ThreadRole::Storage,
            purpose: Purpose::Write,
        };
        match spawn_worker(
            &self.inner.threads,
            writer,
            opened.writer,
            write_rx,
            Arc::clone(&shared),
        ) {
            Ok(handle) => handles.push(handle),
            Err(()) => spawned = false,
        }
        for (index, session) in opened.readers.into_iter().enumerate() {
            let reader = WorkerSpec {
                name: format!("swr-db-read-{index}"),
                role: ThreadRole::Service,
                purpose: Purpose::Read,
            };
            match spawn_worker(
                &self.inner.threads,
                reader,
                session,
                read_rx.clone(),
                Arc::clone(&shared),
            ) {
                Ok(handle) => handles.push(handle),
                Err(()) => spawned = false,
            }
        }
        lock(&self.inner.handles).extend(handles);
        if !spawned {
            write_tx.close();
            read_tx.close();
            shared.refuse(&DbError::Io("ThreadUnavailable".into()));
            return;
        }
        *lock(&self.inner.queues) = Some(Queues {
            write: write_tx,
            read: read_tx,
        });
        {
            let mut info = lock(&shared.info);
            if !matches!(info.state, StandardState::Warning(_)) {
                info.state = StandardState::Running;
            }
            info.connection = ConnectionState::Connected;
        }
        shared.serving.store(true, Ordering::Release);
        shared.events.publish(DatabaseEvent::Opened {
            backend: shared.kind,
            schema_version: opened.version,
            created: opened.created,
        });
    }

    /// For a server that cannot be reached at start: the state is `Error` and a thread tries again
    /// with a bounded back-off until it connects or the store is shut down.
    fn keep_connecting(&self) {
        let shared = &self.inner.shared;
        shared.set_state(
            StandardState::Error(reason(&DbError::Unavailable)),
            ConnectionState::Connecting,
        );
        let database = self.clone();
        let spec = ThreadSpec::new("swr-db-connect", ThreadRole::Service);
        let mut attempt = 0u32;
        let spawned = self.inner.threads.spawn(spec, move |stop: &StopToken| {
            let shared = Arc::clone(&database.inner.shared);
            loop {
                attempt = attempt.saturating_add(1);
                let wait = backoff(&shared.options, attempt);
                shared.events.publish(DatabaseEvent::Unreachable {
                    attempt,
                    retry_in: wait,
                });
                if stop.wait_timeout(wait) {
                    return Ok(());
                }
                match database.attempt() {
                    Ok(opened) => {
                        database.serve(opened);
                        shared.events.publish(DatabaseEvent::Reconnected);
                        return Ok(());
                    }
                    Err(DbError::Unavailable) => {}
                    Err(error) => {
                        shared.refuse(&error);
                        return Ok(());
                    }
                }
            }
        });
        match spawned {
            Ok(handle) => lock(&self.inner.handles).push(handle),
            Err(_) => shared.refuse(&DbError::Io("ThreadUnavailable".into())),
        }
    }

    /// The backend of this store.
    #[must_use]
    pub fn backend(&self) -> BackendKind {
        self.inner.shared.kind
    }

    /// Standard state of the store.
    #[must_use]
    pub fn state(&self) -> StandardState {
        lock(&self.inner.shared.info).state.clone()
    }

    /// Information for monitoring (read from memory; no database call).
    #[must_use]
    pub fn info(&self) -> DatabaseInfo {
        lock(&self.inner.shared.info).clone()
    }

    fn submit(&self, write: bool, job: Job) -> Result<(), DbError> {
        if !self.inner.shared.serving.load(Ordering::Acquire) {
            return Err(DbError::Unavailable);
        }
        let queues = lock(&self.inner.queues);
        let queues = queues.as_ref().ok_or(DbError::Unavailable)?;
        let sender = if write { &queues.write } else { &queues.read };
        match sender.try_send(job) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err(DbError::Busy),
            Err(TrySendError::Closed(_)) => Err(DbError::Unavailable),
        }
    }

    fn job<T, F>(work: F) -> (Job, Receiver<Result<T, DbError>>)
    where
        F: FnOnce(&mut dyn Session) -> Result<T, DbError> + Send + 'static,
        T: Send + 'static,
    {
        let (reply, answer) = async_channel::bounded(1);
        let job: Job = Box::new(move |session| {
            let result = work(session);
            let lost = matches!(result, Err(DbError::Unavailable));
            // The caller may have gone; the result is then dropped.
            let _ = reply.try_send(result);
            lost
        });
        (job, answer)
    }

    /// Runs `work` on the writer thread and awaits its result without blocking the caller's
    /// thread. [`DbError::Busy`] when the write queue is full.
    pub(crate) async fn write<T, F>(&self, work: F) -> Result<T, DbError>
    where
        F: FnOnce(&mut dyn Session) -> Result<T, DbError> + Send + 'static,
        T: Send + 'static,
    {
        let (job, answer) = Self::job(work);
        self.submit(true, job)?;
        answer.recv().await.map_err(|_| DbError::Unavailable)?
    }

    /// Runs `work` on the writer thread and waits for its result, for a caller that is itself a
    /// dedicated thread (the product writer, task 087). Never call it from a runtime worker.
    /// [`DbError::Busy`] when the write queue is full: the request is not queued.
    pub(crate) fn write_blocking<T, F>(&self, work: F) -> Result<T, DbError>
    where
        F: FnOnce(&mut dyn Session) -> Result<T, DbError> + Send + 'static,
        T: Send + 'static,
    {
        let (job, answer) = Self::job(work);
        self.submit(true, job)?;
        answer.recv_blocking().map_err(|_| DbError::Unavailable)?
    }

    /// Runs `work` on a reader thread and waits for its result, for a dedicated thread (the image
    /// index, task 088). Never call it from a runtime worker.
    pub(crate) fn read_blocking<T, F>(&self, work: F) -> Result<T, DbError>
    where
        F: FnOnce(&mut dyn Session) -> Result<T, DbError> + Send + 'static,
        T: Send + 'static,
    {
        let (job, answer) = Self::job(work);
        self.submit(false, job)?;
        answer.recv_blocking().map_err(|_| DbError::Unavailable)?
    }

    /// Runs `work` on a reader thread (see [`Database::write`]).
    pub(crate) async fn read<T, F>(&self, work: F) -> Result<T, DbError>
    where
        F: FnOnce(&mut dyn Session) -> Result<T, DbError> + Send + 'static,
        T: Send + 'static,
    {
        let (job, answer) = Self::job(work);
        self.submit(false, job)?;
        answer.recv().await.map_err(|_| DbError::Unavailable)?
    }

    /// Checks the integrity of the store (the engine's check and the migration checksums) on the
    /// writer thread, and records the result in the information.
    pub async fn check_integrity(&self) -> Result<IntegrityReport, DbError> {
        let shared = Arc::clone(&self.inner.shared);
        let backend = shared.backend.clone().ok_or(DbError::Unavailable)?;
        let known = shared.migrations.clone();
        let report = self
            .write(move |session| {
                let mut findings = backend.integrity(session)?;
                let applied = migrations::applied(session)?;
                if let Err(error) = migrations::verify(&applied, &known, session.kind()) {
                    findings.push(error.to_string());
                }
                Ok(IntegrityReport::from_findings(findings))
            })
            .await?;
        shared.events.publish(DatabaseEvent::IntegrityChecked {
            ok: report.ok,
            findings: report.findings.len(),
            at_open: false,
        });
        let mut info = lock(&shared.info);
        if !report.ok && matches!(info.state, StandardState::Running) {
            info.state = StandardState::Warning(reason(&DbError::Corrupt));
        }
        info.integrity = Some(report.clone());
        Ok(report)
    }

    /// Writes a consistent snapshot of the store to `destination` (which must not exist), taken
    /// on a reader while the store is in use (task 030). [`SnapshotForm::Logical`] works on every
    /// backend and can be restored into another; [`SnapshotForm::File`] is a copy of the SQLite
    /// file.
    pub async fn snapshot(
        &self,
        form: SnapshotForm,
        destination: PathBuf,
    ) -> Result<ExportSummary, DbError> {
        let shared = Arc::clone(&self.inner.shared);
        let backend = shared.backend.clone().ok_or(DbError::Unavailable)?;
        let app_version = shared.options.app_version.clone();
        let known = shared.migrations.clone();
        self.read(move |session| match form {
            SnapshotForm::Logical => {
                export::export_to_file(session, &known, &destination, &app_version)
            }
            SnapshotForm::File => {
                backend.copy_to(session, &destination)?;
                let version = migrations::applied(session)?.last().map_or(0, |a| a.number);
                Ok(ExportSummary {
                    schema_version: version,
                    tables: 0,
                    rows: 0,
                })
            }
        })
        .await
    }

    /// Restores a logical snapshot into this store, which must hold no record yet (task 237
    /// transfers between backends with it). All or nothing.
    pub async fn import(&self, source: PathBuf) -> Result<ExportSummary, DbError> {
        let known = self.inner.shared.migrations.clone();
        self.write(move |session| export::import_from_file(session, &known, &source))
            .await
    }

    /// Replaces every record of this store by those of a logical snapshot at the same schema
    /// version (a restore, task 030), in one transaction on the writer thread: all or nothing.
    /// For a dedicated thread; never call it from a runtime worker.
    pub(crate) fn replace_blocking(&self, source: PathBuf) -> Result<ExportSummary, DbError> {
        let known = self.inner.shared.migrations.clone();
        self.write_blocking(move |session| {
            let mut input = std::io::BufReader::new(std::fs::File::open(&source)?);
            export::replace(session, &known, &mut input)
        })
    }

    /// [`Database::snapshot`] in its logical form, for a dedicated thread.
    pub(crate) fn export_blocking(&self, destination: PathBuf) -> Result<ExportSummary, DbError> {
        let shared = Arc::clone(&self.inner.shared);
        self.read_blocking(move |session| {
            export::export_to_file(
                session,
                &shared.migrations,
                &destination,
                &shared.options.app_version,
            )
        })
    }

    /// The integrity check of [`Database::check_integrity`], for a dedicated thread; the result
    /// is not recorded in the information.
    pub(crate) fn integrity_blocking(&self) -> Result<IntegrityReport, DbError> {
        let shared = Arc::clone(&self.inner.shared);
        let backend = shared.backend.clone().ok_or(DbError::Unavailable)?;
        let known = shared.migrations.clone();
        self.write_blocking(move |session| {
            let mut findings = backend.integrity(session)?;
            let applied = migrations::applied(session)?;
            if let Err(error) = migrations::verify(&applied, &known, session.kind()) {
                findings.push(error.to_string());
            }
            Ok(IntegrityReport::from_findings(findings))
        })
    }

    /// The migrations this store knows.
    pub(crate) fn migrations(&self) -> Vec<Migration> {
        self.inner.shared.migrations.clone()
    }

    /// Stops the threads: the queued requests are served, the store is marked closed cleanly, and
    /// the threads are joined within `deadline`. Returns whether all of them stopped.
    #[must_use = "false names threads that did not stop"]
    pub fn shutdown(&self, deadline: Duration) -> bool {
        let shared = &self.inner.shared;
        shared.serving.store(false, Ordering::Release);
        if let Some(queues) = lock(&self.inner.queues).take() {
            queues.write.close();
            queues.read.close();
        }
        let handles: Vec<ThreadHandle> = std::mem::take(&mut *lock(&self.inner.handles));
        for handle in &handles {
            handle.stop();
        }
        let end = Instant::now() + deadline;
        let mut clean = true;
        for handle in &handles {
            let left = end.saturating_duration_since(Instant::now());
            clean &= handle.join_timeout(left).is_some();
        }
        {
            let mut info = lock(&shared.info);
            if !matches!(info.state, StandardState::Error(_)) {
                info.state = StandardState::Stopped;
            }
            info.connection = ConnectionState::Closed;
        }
        shared.events.publish(DatabaseEvent::Closed { clean });
        clean
    }
}

/// The two forms of a snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotForm {
    /// Every row of every table in the portable export format (any backend).
    Logical,
    /// A copy of the database file (SQLite only).
    File,
}

fn file_name(path: &Path) -> Option<String> {
    path.file_name().map(|n| n.to_string_lossy().into_owned())
}

/// The wait before attempt `attempt` (1-based): the initial wait doubled each time, bounded.
fn backoff(options: &DatabaseOptions, attempt: u32) -> Duration {
    options
        .reconnect_initial
        .saturating_mul(1u32 << attempt.saturating_sub(1).min(16))
        .min(options.reconnect_max)
}

/// Whether the store was left in use by a process that did not close it (store information).
fn was_in_use(session: &mut dyn Session) -> Result<bool, DbError> {
    if !session.tables()?.iter().any(|t| t == "store_info") {
        return Ok(false);
    }
    let rows = query(session, "SELECT in_use FROM store_info WHERE id = 1", &[])?;
    Ok(rows
        .rows
        .first()
        .and_then(|row| row.first())
        .and_then(DbValue::as_bool)
        .unwrap_or(false))
}

/// Records the opening in the store information (created on the first one).
fn mark_open(session: &mut dyn Session, app_version: &str) -> Result<(), DbError> {
    let now = DbValue::from_time(SystemTime::now());
    transaction(session, |session| {
        let rows = query(session, "SELECT id FROM store_info WHERE id = 1", &[])?;
        if rows.rows.is_empty() {
            session.execute(
                "INSERT INTO store_info (id, created_at, created_by, opened_at, opened_by, in_use) \
                 VALUES (1, ?, ?, ?, ?, 1)",
                &[
                    now.clone(),
                    DbValue::text(app_version),
                    now.clone(),
                    DbValue::text(app_version),
                ],
            )?;
        } else {
            session.execute(
                "UPDATE store_info SET opened_at = ?, opened_by = ?, in_use = 1 WHERE id = 1",
                &[now.clone(), DbValue::text(app_version)],
            )?;
        }
        Ok(())
    })
}

/// Records a clean close.
fn mark_closed(session: &mut dyn Session) -> Result<(), DbError> {
    session
        .execute("UPDATE store_info SET in_use = 0 WHERE id = 1", &[])
        .map(drop)
}

struct WorkerSpec {
    name: String,
    role: ThreadRole,
    purpose: Purpose,
}

/// One database thread: serves its queue until it is closed and empty.
fn spawn_worker(
    threads: &ThreadManager,
    spec: WorkerSpec,
    session: Box<dyn Session>,
    queue: Receiver<Job>,
    shared: Arc<Shared>,
) -> Result<ThreadHandle, ()> {
    let mut session = Some(session);
    let purpose = spec.purpose;
    threads
        .spawn(
            ThreadSpec::new(spec.name, spec.role),
            move |stop: &StopToken| {
                let Some(mut current) = session.take() else {
                    return Ok(());
                };
                let mut refreshed = Instant::now();
                while let Ok(job) = queue.recv_blocking() {
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        job(current.as_mut())
                    }));
                    match outcome {
                        Ok(false) => {}
                        Ok(true) => match reconnect(&shared, purpose, stop) {
                            Some(fresh) => current = fresh,
                            None => return Ok(()),
                        },
                        Err(_) => {
                            // A request panicked: undo what it left open and keep serving.
                            let _ = current.rollback();
                        }
                    }
                    if purpose == Purpose::Write && refreshed.elapsed() >= SIZE_REFRESH {
                        refreshed = Instant::now();
                        if let Some(backend) = &shared.backend {
                            lock(&shared.info).size_bytes = backend.size();
                        }
                    }
                }
                if purpose == Purpose::Write {
                    // Closed after serving every request: the next open needs no integrity check.
                    let _ = mark_closed(current.as_mut());
                }
                Ok(())
            },
        )
        .map_err(drop)
}

/// After a lost connection: requests are refused, the state is `Warning`, and the connection is
/// tried again with the bounded back-off until it works or the store stops.
fn reconnect(shared: &Shared, purpose: Purpose, stop: &StopToken) -> Option<Box<dyn Session>> {
    let backend = shared.backend.as_ref()?;
    shared.serving.store(false, Ordering::Release);
    shared.set_state(
        StandardState::Warning(reason(&DbError::Unavailable)),
        ConnectionState::Reconnecting,
    );
    let mut attempt = 0u32;
    loop {
        attempt = attempt.saturating_add(1);
        let started = Instant::now();
        if let Ok(session) = backend.connect(purpose) {
            let mut info = lock(&shared.info);
            info.latency = Some(started.elapsed());
            info.state = StandardState::Running;
            info.connection = ConnectionState::Connected;
            drop(info);
            shared.serving.store(true, Ordering::Release);
            shared.events.publish(DatabaseEvent::Reconnected);
            return Some(session);
        }
        let wait = backoff(&shared.options, attempt);
        shared.events.publish(DatabaseEvent::Unreachable {
            attempt,
            retry_in: wait,
        });
        if stop.wait_timeout(wait) {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_back_off_doubles_and_is_bounded() {
        let options = DatabaseOptions {
            reconnect_initial: Duration::from_millis(100),
            reconnect_max: Duration::from_millis(500),
            ..DatabaseOptions::default()
        };
        let waits: Vec<u128> = (1..=6).map(|a| backoff(&options, a).as_millis()).collect();
        assert_eq!(waits, [100, 200, 400, 500, 500, 500]);
        assert_eq!(backoff(&options, u32::MAX), Duration::from_millis(500));
    }
}
