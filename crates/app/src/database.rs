// SPDX-License-Identifier: GPL-3.0-or-later

//! The database of the station in the composition root (task 154, ADR-024): opened at startup from
//! the `database` section with the sizes of the performance profile, its events written to the log
//! (Storage category), its information given to monitoring, and closed in the shutdown sequence.
//! Opening never stops the application: a store that cannot be used is reported with its state,
//! and reception goes on without it (`docs/architecture/data-flow.md`).

use std::path::Path;
use std::time::Duration;

use swr_config::ConfigManager;
use swr_core::{
    EventBus, Parameter, PerformanceProfile, Service, ServiceError, ShutdownSignal, StandardState,
    Subscription, ThreadManager,
};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};
use swr_storage::db::{Database, DatabaseEvent, DatabaseOptions};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

/// Capacity of the subscription that carries the store events to the log.
const EVENT_QUEUE: usize = 32;
/// Deadline of the database threads at shutdown.
const STOP_DEADLINE: Duration = Duration::from_secs(5);

/// Standard state of the store.
pub const STATE: &str = "database.state";
/// The engine, by the name of the `database` section.
pub const BACKEND: &str = "database.backend";
/// Engine and version.
pub const ENGINE: &str = "database.engine_version";
/// Schema version of the store.
pub const SCHEMA_VERSION: &str = "database.schema_version";
/// Result of the last integrity check (`ok` or `failed`).
pub const INTEGRITY: &str = "database.integrity";
/// Size of the store.
pub const SIZE: &str = "database.size";
/// Connections (`connected`, `reconnecting`, …).
pub const CONNECTION: &str = "database.connection";
/// Time of the last connection to a server.
pub const LATENCY: &str = "database.latency_ms";

/// Opens the store of the configuration read at startup, with the subscription of its events
/// taken first so the events of the opening reach the log.
pub fn open(
    configuration: &ConfigManager,
    data_dir: &Path,
    profile: &PerformanceProfile,
    threads: &ThreadManager,
) -> (Database, Subscription<DatabaseEvent>) {
    let events = EventBus::new();
    let subscription = events.subscribe(EVENT_QUEUE);
    let options = DatabaseOptions {
        read_connections: profile.count(Parameter::DatabaseReadConnections),
        queue_capacity: profile.count(Parameter::DatabaseQueueCapacity),
        ..migration_backup_options()
    };
    let database = Database::open_config(
        &configuration.startup().database,
        data_dir,
        options,
        threads,
        events,
    );
    (database, subscription)
}

/// Environment variable: pre-migration backups kept per database (default 3, at least 1).
pub const BACKUPS_KEPT_ENV: &str = "SWR_MIGRATION_BACKUPS_KEPT";
/// Environment variable: `off` skips the pre-migration backup (the owner's explicit choice).
pub const BACKUP_SWITCH_ENV: &str = "SWR_MIGRATION_BACKUP";

/// The defaults of the store with the pre-migration backup settings of the environment and the
/// free-space measurement of the volumes.
#[must_use]
pub fn migration_backup_options() -> DatabaseOptions {
    migration_backup_settings(
        std::env::var(BACKUPS_KEPT_ENV).ok().as_deref(),
        std::env::var(BACKUP_SWITCH_ENV).ok().as_deref(),
    )
}

fn migration_backup_settings(kept: Option<&str>, switch: Option<&str>) -> DatabaseOptions {
    let defaults = DatabaseOptions::default();
    DatabaseOptions {
        migration_backups_kept: kept
            .and_then(|v| v.trim().parse::<usize>().ok())
            .map_or(defaults.migration_backups_kept, |n| n.clamp(1, 100)),
        migration_backup: !switch.is_some_and(|v| v.trim().eq_ignore_ascii_case("off")),
        free_space: Some(crate::recording::free_space()),
        ..defaults
    }
}

/// The log entry of a store event: whether it is a warning, and its text (never a path, a host or
/// a secret).
#[must_use]
pub fn describe(event: &DatabaseEvent) -> (bool, String) {
    match event {
        DatabaseEvent::Opened {
            backend,
            schema_version,
            created,
        } => (
            false,
            format!(
                "database: {} store {} at schema version {schema_version}",
                backend.name(),
                if *created { "created" } else { "opened" }
            ),
        ),
        DatabaseEvent::Migrated { from, to } => (
            false,
            format!("database: schema upgraded from version {from} to {to}"),
        ),
        DatabaseEvent::MigrationBackup {
            from,
            to,
            file,
            bytes,
        } => (
            false,
            format!(
                "database: backup {file} ({bytes} bytes, schema {from}, before the upgrade to {to}) verified"
            ),
        ),
        DatabaseEvent::MigrationWithoutBackup { from, to } => (
            true,
            format!(
                "database: schema upgraded from {from} to {to} WITHOUT a backup (SWR_MIGRATION_BACKUP=off); a rollback to the older program is not possible"
            ),
        ),
        DatabaseEvent::MigrationFailed { number, kept_copy } => (
            true,
            format!(
                "database: migration {number} failed and was rolled back; the store keeps its previous version{}",
                kept_copy
                    .as_deref()
                    .map(|name| format!(", copy kept as {name}"))
                    .unwrap_or_default()
            ),
        ),
        DatabaseEvent::Refused { code } => (true, format!("database: not opened ({code})")),
        DatabaseEvent::DamagedPreserved { preserved_as } => (
            true,
            format!(
                "database: the store was damaged; kept as {preserved_as} and replaced by a new one (restore histories from a backup)"
            ),
        ),
        DatabaseEvent::IntegrityChecked {
            ok,
            findings,
            at_open,
        } => (
            !ok,
            format!(
                "database: integrity check{} {}",
                if *at_open { " at open" } else { "" },
                if *ok {
                    "passed".to_owned()
                } else {
                    format!("found {findings} problems")
                }
            ),
        ),
        DatabaseEvent::Unreachable { attempt, retry_in } => (
            true,
            format!(
                "database: server not reachable (attempt {attempt}); next attempt in {} s",
                retry_in.as_secs()
            ),
        ),
        DatabaseEvent::Reconnected => (false, "database: connected to the server".to_owned()),
        DatabaseEvent::Closed { clean } => (
            !clean,
            if *clean {
                "database: closed".to_owned()
            } else {
                "database: closed with threads that did not stop in time".to_owned()
            },
        ),
    }
}

fn log_event(event: &DatabaseEvent) {
    let (warning, text) = describe(event);
    if warning {
        swr_logging::storage!(warn, "{text}");
    } else {
        swr_logging::storage!(info, "{text}");
    }
}

/// Logs the events of the store and closes it at shutdown. Placed first in the service list, so
/// that it stops last.
pub struct DatabaseService {
    database: Database,
    events: Option<Subscription<DatabaseEvent>>,
    task: Option<(Handle, JoinHandle<()>)>,
}

impl DatabaseService {
    /// A service over `database`, whose events come from `events` (taken by [`open`]).
    #[must_use]
    pub fn new(database: Database, events: Subscription<DatabaseEvent>) -> Self {
        Self {
            database,
            events: Some(events),
            task: None,
        }
    }
}

impl Service for DatabaseService {
    fn name(&self) -> &'static str {
        "database"
    }

    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let runtime = Handle::try_current()
            .map_err(|_| ServiceError::new("the database service must start inside the runtime"))?;
        let events = self
            .events
            .take()
            .ok_or_else(|| ServiceError::new("the database service is already started"))?;
        let state = self.database.state();
        match &state {
            StandardState::Error(reason) | StandardState::Warning(reason) => swr_logging::storage!(
                warn,
                state = state.name(),
                code = reason.code(),
                "database: {}",
                reason.message()
            ),
            _ => swr_logging::storage!(info, state = state.name(), "database ready"),
        }
        let task = runtime.spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = shutdown.wait() => {
                        while let Some(delivery) = events.try_recv() {
                            log_event(&delivery.event);
                        }
                        return;
                    }
                    delivery = events.recv() => {
                        let Some(delivery) = delivery else { return };
                        log_event(&delivery.event);
                    }
                }
            }
        });
        self.task = Some((runtime, task));
        Ok(())
    }

    fn stop(&mut self) {
        if let Some((runtime, task)) = self.task.take() {
            runtime.block_on(async {
                let _ = task.await;
            });
        }
        let clean = self.database.shutdown(STOP_DEADLINE);
        log_event(&DatabaseEvent::Closed { clean });
    }
}

/// The store as monitoring measurements, read from its information in memory (no database call
/// on the monitoring side).
pub struct DatabaseSource {
    database: Database,
}

impl DatabaseSource {
    /// A source over `database`.
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self { database }
    }
}

impl MeasurementSource for DatabaseSource {
    fn id(&self) -> &'static str {
        "database"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Slow
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![
            MeasurementSpec::new(STATE, "state", false),
            MeasurementSpec::new(BACKEND, "name", false),
            MeasurementSpec::new(ENGINE, "text", false),
            MeasurementSpec::new(SCHEMA_VERSION, "version", false),
            MeasurementSpec::new(INTEGRITY, "result", false),
            MeasurementSpec::new(SIZE, "bytes", true),
            MeasurementSpec::new(CONNECTION, "state", false),
            MeasurementSpec::new(LATENCY, "ms", true),
        ]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let info = self.database.info();
        let text = |name, value: Option<String>| {
            value.map_or_else(
                || Reading::unavailable(name),
                |v| Reading::measured(name, Value::Text(v)),
            )
        };
        Ok(vec![
            Reading::measured(STATE, Value::Text(info.state.name().to_owned())),
            Reading::measured(BACKEND, Value::Text(info.backend.name().to_owned())),
            text(ENGINE, info.engine_version),
            info.schema_version.map_or_else(
                || Reading::unavailable(SCHEMA_VERSION),
                |v| Reading::measured(SCHEMA_VERSION, Value::Integer(u64::from(v))),
            ),
            text(
                INTEGRITY,
                info.integrity
                    .map(|r| if r.ok { "ok" } else { "failed" }.to_owned()),
            ),
            info.size_bytes.map_or_else(
                || Reading::unavailable(SIZE),
                |v| Reading::measured(SIZE, Value::Integer(v)),
            ),
            Reading::measured(CONNECTION, Value::Text(info.connection.name().to_owned())),
            info.latency.map_or_else(
                || Reading::unavailable(LATENCY),
                |v| Reading::measured(LATENCY, Value::Number(v.as_secs_f64() * 1000.0)),
            ),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swr_storage::db::BackendKind;

    #[test]
    fn the_backup_settings_come_from_the_environment_with_safe_bounds() {
        let default = migration_backup_settings(None, None);
        assert_eq!(default.migration_backups_kept, 3);
        assert!(default.migration_backup);
        assert!(default.free_space.is_some());
        let set = migration_backup_settings(Some(" 5 "), Some("OFF"));
        assert_eq!(set.migration_backups_kept, 5);
        assert!(!set.migration_backup);
        assert_eq!(
            migration_backup_settings(Some("0"), None).migration_backups_kept,
            1
        );
        assert_eq!(
            migration_backup_settings(Some("x"), Some("on")).migration_backups_kept,
            3
        );
        assert!(migration_backup_settings(None, Some("on")).migration_backup);
    }

    #[test]
    fn every_event_has_a_text_without_secrets_and_problems_are_warnings() {
        let events = [
            DatabaseEvent::Opened {
                backend: BackendKind::from_config(swr_config::Database::default().backend),
                schema_version: 1,
                created: true,
            },
            DatabaseEvent::Migrated { from: 0, to: 1 },
            DatabaseEvent::MigrationBackup {
                from: 0,
                to: 1,
                file: "store.before-v0-to-v1-20260101T000000Z".into(),
                bytes: 4096,
            },
            DatabaseEvent::MigrationWithoutBackup { from: 0, to: 1 },
            DatabaseEvent::MigrationFailed {
                number: 2,
                kept_copy: Some("store.before-v1".into()),
            },
            DatabaseEvent::Refused {
                code: "storage.database_newer",
            },
            DatabaseEvent::DamagedPreserved {
                preserved_as: "x.damaged-1".into(),
            },
            DatabaseEvent::IntegrityChecked {
                ok: false,
                findings: 3,
                at_open: true,
            },
            DatabaseEvent::Unreachable {
                attempt: 2,
                retry_in: Duration::from_secs(4),
            },
            DatabaseEvent::Reconnected,
            DatabaseEvent::Closed { clean: true },
        ];
        let warnings: Vec<bool> = events.iter().map(|e| describe(e).0).collect();
        assert_eq!(
            warnings,
            [
                false, false, false, true, true, true, true, true, true, false, false
            ]
        );
        for event in &events {
            assert!(describe(event).1.starts_with("database: "));
        }
    }

    #[test]
    fn the_source_reads_the_information_of_a_store_that_is_not_open() {
        let threads = ThreadManager::new();
        let settings = swr_config::Database {
            // A server engine: not implemented in this version.
            backend: swr_config::DatabaseBackend::ALL
                .into_iter()
                .find(|b| b.is_server())
                .unwrap(),
            ..swr_config::Database::default()
        };
        let dir = std::env::temp_dir();
        let database = Database::open_config(
            &settings,
            &dir,
            DatabaseOptions::default(),
            &threads,
            EventBus::new(),
        );
        let mut source = DatabaseSource::new(database);
        let readings = source.sample().unwrap();
        assert_eq!(readings.len(), source.specs().len());
        assert_eq!(
            readings[0],
            Reading::measured(STATE, Value::Text("Error".into()))
        );
        assert_eq!(readings[3], Reading::unavailable(SCHEMA_VERSION));
    }
}
