// SPDX-License-Identifier: GPL-3.0-or-later

//! Recovery after an unexpected shutdown in the composition root (task 158,
//! `docs/operations/recovery.md#unexpected-shutdown`).
//!
//! 1. [`detect`], right after the configuration is loaded and before logging writes to the data
//!    directory: the run marker is taken (a running instance refuses the start) and, when the
//!    previous run left it, the unclean start is counted for the crash-loop protection and the
//!    configuration verification (the routine of task 029 already ran) is recorded.
//! 2. [`verify`], once the database is open and before any module that uses it or writes files
//!    is built: the database check, then the incomplete files of the participants, then the
//!    recorded operating states.
//! 3. [`RecoveryService`], last before the Web API in the start order: asks the participants to
//!    restore their states (when allowed), stores and logs the report and publishes it to the
//!    API with the `Warning` state. It also publishes the reports of earlier starts that are not
//!    acknowledged yet, so a clean start still shows them.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use swr_api::{RecoveryServices, SystemStatus};
use swr_config::{General, Outcome};
use swr_core::recovery::{
    Check, CheckOutcome, CheckSubject, FileAction, HandledFile, IncompleteFiles, OperatingState,
    PreviousRun, RecoveryReport, ResumeDecision, StateRestore, bounded_detail,
};
use swr_core::{Service, ServiceError, ShutdownSignal, StandardState};
use swr_storage::db::Database;
use swr_storage::recovery::{
    self as store, Acquired, MarkerError, RecordedState, StoredReport, TemporaryPattern,
};

/// What the start found about the previous run.
#[derive(Debug)]
pub struct Startup {
    /// The report in progress; `None` after a clean stop.
    pub unclean: Option<RecoveryReport>,
    /// Unexpected shutdowns in the window, this one included, when above the limit.
    pub crash_loop: Option<(u32, Duration)>,
    /// `general.resumeAfterUnexpectedShutdown`.
    pub resume_enabled: bool,
}

impl Startup {
    /// A clean start.
    #[must_use]
    pub fn clean() -> Self {
        Self {
            unclean: None,
            crash_loop: None,
            resume_enabled: false,
        }
    }
}

/// Takes the run marker of `data_dir`.
///
/// # Errors
///
/// A running instance holds it, or it cannot be written.
pub fn take_marker(data_dir: &Path, now: SystemTime) -> Result<Acquired, MarkerError> {
    store::acquire(data_dir, swr_core::APP_VERSION, now)
}

/// The configuration verification of an unclean start: how the loader found the file.
#[must_use]
pub fn configuration_check(outcome: &Outcome) -> Check {
    let (outcome, detail) = match outcome {
        Outcome::Missing => (
            CheckOutcome::Passed,
            "no configuration file: defaults in use".to_owned(),
        ),
        Outcome::Loaded => (CheckOutcome::Passed, "valid".to_owned()),
        Outcome::Migrated { from } => (
            CheckOutcome::Passed,
            format!("valid, migrated from schema version {from}"),
        ),
        Outcome::Recovered(record) => (
            CheckOutcome::Recovered,
            format!(
                "the file was {}; replaced by {}{}",
                record.found.name(),
                record.used.name(),
                record
                    .preserved_file
                    .as_deref()
                    .map(|name| format!(", invalid file kept as {name}"))
                    .unwrap_or_default()
            ),
        ),
    };
    Check {
        subject: CheckSubject::Configuration,
        outcome,
        detail: bounded_detail(&detail),
    }
}

/// `time` without its fraction of a second: the precision the report is stored with.
fn whole_seconds(time: SystemTime) -> SystemTime {
    let seconds = time
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    std::time::UNIX_EPOCH + Duration::from_secs(seconds)
}

/// Logs the detection, counts the unclean start and starts the report. Logging exists.
#[must_use]
pub fn detect(
    previous: Option<PreviousRun>,
    data_dir: &Path,
    general: &General,
    outcome: &Outcome,
    now: SystemTime,
) -> Startup {
    let Some(previous) = previous else {
        return Startup::clean();
    };
    swr_logging::system!(
        warn,
        previous_version = previous.version.as_deref().unwrap_or("unknown"),
        "the previous run ended unexpectedly: verifying the configuration, the database and the files"
    );
    let window = Duration::from_secs(general.crash_loop_window_minutes.saturating_mul(60));
    let count = match store::record_unclean_start(data_dir, now, window) {
        Ok(count) => count,
        Err(error) => {
            swr_logging::system!(warn, %error, "the history of unexpected shutdowns cannot be written");
            1
        }
    };
    let crash_loop = (u64::from(count) > general.crash_loop_limit).then_some((count, window));
    if crash_loop.is_some() {
        swr_logging::system!(
            warn,
            count,
            window_minutes = general.crash_loop_window_minutes,
            "repeated unexpected shutdowns: the operating state is not resumed"
        );
    }
    let mut report = RecoveryReport::new(whole_seconds(now), previous);
    report.checks.push(configuration_check(outcome));
    Startup {
        unclean: Some(report),
        crash_loop,
        resume_enabled: general.resume_after_unexpected_shutdown,
    }
}

/// Whether the database can be used by the sequence.
fn usable(database: &Database) -> bool {
    matches!(
        database.state(),
        StandardState::Running | StandardState::Warning(_)
    )
}

/// The database verification: the integrity check of the opening when it ran (the store checks
/// itself when it was left in use), otherwise a check now.
fn database_check(database: &Database, runtime: &tokio::runtime::Handle) -> Check {
    let check = |outcome, detail: String| Check {
        subject: CheckSubject::Database,
        outcome,
        detail: bounded_detail(&detail),
    };
    let state = database.state();
    if !usable(database) {
        let detail = state.reason().map_or_else(
            || format!("not available ({})", state.name()),
            |reason| format!("not available: {}", reason.code()),
        );
        return check(CheckOutcome::Unavailable, detail);
    }
    let report = match database.info().integrity {
        Some(report) => Ok(report),
        None => runtime.block_on(database.check_integrity()),
    };
    match report {
        Err(error) => check(
            CheckOutcome::Unavailable,
            format!("integrity check not run: {}", error.code()),
        ),
        Ok(report) if !report.ok => check(
            CheckOutcome::Problems,
            format!("integrity check found {} problems", report.findings.len()),
        ),
        Ok(_) => match database.state() {
            StandardState::Warning(reason) if reason.code() == "storage.database_corrupt" => check(
                CheckOutcome::Recovered,
                "the damaged store was kept aside and replaced by a new one".to_owned(),
            ),
            _ => check(CheckOutcome::Passed, "integrity check passed".to_owned()),
        },
    }
}

/// The orphan `*.part` files of the product writes in `<data>/tmp` (task 087), through the store's
/// own function.
struct ProductTemp {
    temp: PathBuf,
}

impl IncompleteFiles for ProductTemp {
    fn name(&self) -> &'static str {
        "products"
    }

    fn recover(&self) -> Result<Vec<HandledFile>, String> {
        let removed = swr_storage::products::remove_orphans(&self.temp);
        Ok(if removed == 0 {
            Vec::new()
        } else {
            vec![HandledFile {
                participant: self.name().to_owned(),
                path: swr_storage::layout::TMP_DIR.to_owned(),
                action: FileAction::Removed,
                detail: format!("{removed} partial product writes"),
            }]
        })
    }
}

/// The compactions a stop cut (task 223), settled from their journal.
struct Compaction {
    database: Database,
    products: PathBuf,
}

impl IncompleteFiles for Compaction {
    fn name(&self) -> &'static str {
        "compaction"
    }

    fn recover(&self) -> Result<Vec<HandledFile>, String> {
        let settled = swr_storage::compaction::recover_blocking(&self.database, &self.products)
            .map_err(|error| error.code().to_owned())?;
        Ok(settled
            .into_iter()
            .map(|item| HandledFile {
                participant: self.name().to_owned(),
                path: item.path,
                action: match item.action {
                    "completed" => FileAction::Completed,
                    "restored" => FileAction::Restored,
                    _ => FileAction::Unresolved,
                },
                detail: "products area".to_owned(),
            })
            .collect())
    }
}

/// A temporary file of an atomic write of the application, by its pattern.
struct Temporary {
    name: &'static str,
    directory: PathBuf,
    relative: &'static str,
    pattern: TemporaryPattern,
}

impl IncompleteFiles for Temporary {
    fn name(&self) -> &'static str {
        self.name
    }

    fn recover(&self) -> Result<Vec<HandledFile>, String> {
        Ok(store::remove_temporary(
            self.name,
            &self.directory,
            self.relative,
            self.pattern,
        ))
    }
}

/// The participants of the incomplete-file contract registered by the composition root.
#[must_use]
pub fn file_participants(
    data_dir: &Path,
    products_dir: &Path,
    database: &Database,
) -> Vec<Box<dyn IncompleteFiles>> {
    let mut participants: Vec<Box<dyn IncompleteFiles>> = vec![
        Box::new(ProductTemp {
            temp: data_dir.join(swr_storage::layout::TMP_DIR),
        }),
        Box::new(Temporary {
            name: "database-password",
            directory: data_dir.join(swr_storage::db::secret::SECRETS_DIR),
            relative: swr_storage::db::secret::SECRETS_DIR,
            pattern: TemporaryPattern {
                prefix: ".database-password.",
                suffix: ".part",
            },
        }),
    ];
    if usable(database) {
        participants.push(Box::new(Compaction {
            database: database.clone(),
            products: products_dir.to_path_buf(),
        }));
    }
    participants
}

/// Runs the participants and records the files check.
pub fn recover_files(report: &mut RecoveryReport, participants: &[Box<dyn IncompleteFiles>]) {
    let mut failed = Vec::new();
    let mut handled = 0_usize;
    for participant in participants {
        match participant.recover() {
            Ok(files) => {
                handled += files.len();
                report.add_files(files);
            }
            Err(reason) => failed.push(format!("{}: {reason}", participant.name())),
        }
    }
    let unresolved = report
        .files
        .iter()
        .any(|f| f.action == FileAction::Unresolved);
    let (outcome, detail) = if !failed.is_empty() {
        (
            CheckOutcome::Problems,
            format!("not completed by {}", failed.join("; ")),
        )
    } else if unresolved {
        (
            CheckOutcome::Problems,
            "some files could not be decided and were left in place".to_owned(),
        )
    } else if handled == 0 {
        (CheckOutcome::Passed, "no incomplete file".to_owned())
    } else {
        (CheckOutcome::Recovered, format!("{handled} handled"))
    };
    report.checks.push(Check {
        subject: CheckSubject::Files,
        outcome,
        detail: bounded_detail(&detail),
    });
}

/// The verified start, waiting for the resumption.
#[derive(Debug)]
pub struct Pending {
    report: RecoveryReport,
    states: Vec<RecordedState>,
}

/// The verification sequence after the database is open (see the module documentation).
#[must_use]
pub fn verify(
    startup: Startup,
    database: &Database,
    runtime: &tokio::runtime::Handle,
    participants: &[Box<dyn IncompleteFiles>],
) -> Option<Pending> {
    let mut report = startup.unclean?;
    report.checks.push(database_check(database, runtime));
    recover_files(&mut report, participants);
    let states = if usable(database) {
        store::states_blocking(database).unwrap_or_else(|error| {
            swr_logging::system!(
                warn,
                code = error.code(),
                "the operating state cannot be read"
            );
            Vec::new()
        })
    } else {
        Vec::new()
    };
    report.resume = if let Some((count, window)) = startup.crash_loop {
        ResumeDecision::CrashLoop { count, window }
    } else if !startup.resume_enabled {
        ResumeDecision::Disabled
    } else if !usable(database) {
        ResumeDecision::Unavailable
    } else {
        ResumeDecision::Resumed
    };
    Some(Pending { report, states })
}

/// Asks the participants to restore the recorded states, or records why they were not.
#[must_use]
pub fn resume(
    decision: ResumeDecision,
    states: &[RecordedState],
    participants: &[Arc<dyn OperatingState>],
) -> Vec<StateRestore> {
    states
        .iter()
        .map(|state| {
            let not_restored = match decision {
                ResumeDecision::Resumed => {
                    match participants.iter().find(|p| p.name() == state.participant) {
                        None => Some("no module of this version restores it".to_owned()),
                        Some(participant) => participant
                            .restore(&state.subject, state.intended)
                            .err()
                            .map(|reason| bounded_detail(&reason)),
                    }
                }
                ResumeDecision::Disabled => Some("resuming is turned off".to_owned()),
                ResumeDecision::CrashLoop { .. } => {
                    Some("repeated unexpected shutdowns".to_owned())
                }
                ResumeDecision::Unavailable => Some("the database is not available".to_owned()),
            };
            StateRestore {
                participant: state.participant.clone(),
                subject: state.subject.clone(),
                intended: state.intended,
                not_restored,
            }
        })
        .collect()
}

/// Writes the report to the log (System category).
pub fn log_report(report: &RecoveryReport) {
    swr_logging::system!(
        warn,
        problems = report.has_problems(),
        files = report.files.len() as u64 + report.files_not_listed,
        resume = report.resume.name(),
        "recovery after an unexpected shutdown completed"
    );
    for check in &report.checks {
        swr_logging::system!(
            warn,
            subject = check.subject.name(),
            outcome = check.outcome.name(),
            "recovery check: {}",
            check.detail
        );
    }
    for file in &report.files {
        swr_logging::system!(
            warn,
            participant = file.participant.as_str(),
            path = file.path.as_str(),
            action = file.action.name(),
            "recovery file: {}",
            file.detail
        );
    }
    for state in &report.states {
        swr_logging::system!(
            warn,
            participant = state.participant.as_str(),
            subject = state.subject.as_str(),
            intended = state.intended.name(),
            restored = state.not_restored.is_none(),
            "recovery state: {}",
            state.not_restored.as_deref().unwrap_or("restored")
        );
    }
}

/// Stores the report when the database can, and returns the open reports with it last.
#[must_use]
pub fn finish(
    report: RecoveryReport,
    database: &Database,
    mut open: Vec<StoredReport>,
) -> Vec<StoredReport> {
    log_report(&report);
    let id = if usable(database) {
        match store::store_report_blocking(database, &report) {
            Ok(id) => id,
            Err(error) => {
                swr_logging::system!(
                    warn,
                    code = error.code(),
                    "the recovery report is not stored: it is shown until the next stop"
                );
                0
            }
        }
    } else {
        0
    };
    // The bound of the stored reports applies to the list shown too.
    while open.len() >= store::MAX_OPEN_REPORTS {
        open.remove(0);
    }
    open.push(StoredReport { id, report });
    open
}

/// The reports of earlier starts not acknowledged yet.
#[must_use]
pub fn open_reports(database: &Database) -> Vec<StoredReport> {
    if !usable(database) {
        return Vec::new();
    }
    store::open_reports_blocking(database).unwrap_or_else(|error| {
        swr_logging::system!(
            warn,
            code = error.code(),
            "the open recovery reports cannot be read"
        );
        Vec::new()
    })
}

/// The resumption, the report and its publication: started after every other service except
/// the Web API (see the module documentation).
pub struct RecoveryService {
    pending: Option<Pending>,
    open: Vec<StoredReport>,
    participants: Vec<Arc<dyn OperatingState>>,
    database: Database,
    holder: RecoveryServices,
    status: SystemStatus,
    runtime: tokio::runtime::Handle,
}

impl RecoveryService {
    /// The service; `open` are the reports of earlier starts, read before the runtime serves.
    #[must_use]
    pub fn new(
        pending: Option<Pending>,
        open: Vec<StoredReport>,
        participants: Vec<Arc<dyn OperatingState>>,
        database: Database,
        holder: RecoveryServices,
        status: SystemStatus,
        runtime: tokio::runtime::Handle,
    ) -> Self {
        Self {
            pending,
            open,
            participants,
            database,
            holder,
            status,
            runtime,
        }
    }
}

impl Service for RecoveryService {
    fn name(&self) -> &'static str {
        "recovery"
    }

    fn start(&mut self, _shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let open = std::mem::take(&mut self.open);
        let Some(Pending { mut report, states }) = self.pending.take() else {
            // A clean start: only the reports not acknowledged yet.
            if !open.is_empty() {
                swr_logging::system!(
                    warn,
                    reports = open.len(),
                    "recovery reports are waiting for an acknowledgement"
                );
            }
            self.holder.publish(open, &self.status, SystemTime::now());
            return Ok(());
        };
        let participants = self.participants.clone();
        let database = self.database.clone();
        let holder = self.holder.clone();
        let status = self.status.clone();
        // Restoring starts the modules again and may wait for a receiver, and storing writes to
        // the database: both off the startup and off the runtime workers, so that reception and
        // the Web API never wait for them (the report is published when they are done).
        drop(self.runtime.spawn_blocking(move || {
            report.states = resume(report.resume, &states, &participants);
            let reports = finish(report, &database, open);
            holder.publish(reports, &status, SystemTime::now());
        }));
        Ok(())
    }

    fn stop(&mut self) {}
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use swr_core::recovery::IntendedState;
    use swr_core::{EventBus, ThreadManager};
    use swr_storage::db::DatabaseOptions;

    use super::*;

    fn open_database(dir: &Path, threads: &ThreadManager) -> Database {
        Database::open_config(
            &swr_config::Database::default(),
            dir,
            DatabaseOptions::default(),
            threads,
            EventBus::new(),
        )
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
    }

    /// A test participant of the incomplete-file contract: received data under `received/` with
    /// an `.incomplete` mark is kept and reported; its own `*.tmp` writes are removed.
    struct TestFiles {
        dir: PathBuf,
    }

    impl IncompleteFiles for TestFiles {
        fn name(&self) -> &'static str {
            "test"
        }

        fn recover(&self) -> Result<Vec<HandledFile>, String> {
            let mut handled = store::remove_temporary(
                "test",
                &self.dir.join("work"),
                "work",
                TemporaryPattern {
                    prefix: "write-",
                    suffix: ".tmp",
                },
            );
            for entry in std::fs::read_dir(self.dir.join("received")).map_err(|e| e.to_string())? {
                let name = entry.map_err(|e| e.to_string())?.file_name();
                let name = name.to_string_lossy();
                if let Some(stem) = name.strip_suffix(".incomplete") {
                    handled.push(HandledFile {
                        participant: "test".to_owned(),
                        path: format!("received/{stem}"),
                        action: FileAction::KeptIncomplete,
                        detail: String::new(),
                    });
                }
            }
            Ok(handled)
        }
    }

    struct Failing;

    impl IncompleteFiles for Failing {
        fn name(&self) -> &'static str {
            "failing"
        }

        fn recover(&self) -> Result<Vec<HandledFile>, String> {
            Err("scan failed".to_owned())
        }
    }

    /// A test participant of the operating-state contract: restores what the configuration still
    /// allows, refuses the rest.
    struct TestStates {
        allowed: Vec<&'static str>,
        restored: Mutex<Vec<String>>,
    }

    impl OperatingState for TestStates {
        fn name(&self) -> &'static str {
            "test"
        }

        fn restore(&self, subject: &str, intended: IntendedState) -> Result<(), String> {
            if !self.allowed.contains(&subject) {
                return Err("no longer in the configuration".to_owned());
            }
            self.restored
                .lock()
                .unwrap()
                .push(format!("{subject}={}", intended.name()));
            Ok(())
        }
    }

    fn previous() -> PreviousRun {
        PreviousRun {
            started_at: None,
            version: Some("0.4.0".to_owned()),
        }
    }

    fn unclean(resume_enabled: bool, crash_loop: Option<(u32, Duration)>) -> Startup {
        let mut report = RecoveryReport::new(whole_seconds(SystemTime::now()), previous());
        report.checks.push(configuration_check(&Outcome::Loaded));
        Startup {
            unclean: Some(report),
            crash_loop,
            resume_enabled,
        }
    }

    #[test]
    fn a_clean_start_verifies_nothing_and_reports_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let threads = ThreadManager::new();
        let database = open_database(dir.path(), &threads);
        let rt = runtime();
        assert!(verify(Startup::clean(), &database, rt.handle(), &[]).is_none());
        assert!(open_reports(&database).is_empty());
        assert!(database.shutdown(Duration::from_secs(5)));
    }

    #[test]
    fn a_marker_left_behind_starts_one_recovery_and_a_clean_stop_none() {
        let dir = tempfile::tempdir().unwrap();
        let general = General::default();
        let now = SystemTime::now();
        // A clean run.
        let first = take_marker(dir.path(), now).unwrap();
        assert!(
            detect(first.previous, dir.path(), &general, &Outcome::Loaded, now)
                .unclean
                .is_none()
        );
        first.marker.release().unwrap();
        // A run that ends without its shutdown (the marker is dropped, not released).
        let second = take_marker(dir.path(), now).unwrap();
        assert!(second.previous.is_none());
        drop(second.marker);
        let third = take_marker(dir.path(), now).unwrap();
        let startup = detect(third.previous, dir.path(), &general, &Outcome::Loaded, now);
        let report = startup.unclean.unwrap();
        assert_eq!(
            report.previous.version.as_deref(),
            Some(swr_core::APP_VERSION)
        );
        assert_eq!(report.checks[0].subject, CheckSubject::Configuration);
        assert!(startup.crash_loop.is_none());
        third.marker.release().unwrap();
        // Recovery ran once: the next start is clean.
        let fourth = take_marker(dir.path(), now).unwrap();
        assert!(fourth.previous.is_none());
        fourth.marker.release().unwrap();
    }

    #[test]
    fn a_live_marker_refuses_the_start() {
        let dir = tempfile::tempdir().unwrap();
        let held = take_marker(dir.path(), SystemTime::now()).unwrap();
        assert!(matches!(
            take_marker(dir.path(), SystemTime::now()),
            Err(MarkerError::SecondInstance)
        ));
        held.marker.release().unwrap();
    }

    #[test]
    fn an_incomplete_file_is_kept_and_a_temporary_file_removed() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("work")).unwrap();
        std::fs::create_dir_all(dir.path().join("received")).unwrap();
        std::fs::write(dir.path().join("work/write-1.tmp"), b"half").unwrap();
        std::fs::write(
            dir.path().join("received/pass.cadu.incomplete"),
            b"half a pass",
        )
        .unwrap();
        let mut report = RecoveryReport::new(SystemTime::now(), previous());
        let participants: Vec<Box<dyn IncompleteFiles>> = vec![Box::new(TestFiles {
            dir: dir.path().to_path_buf(),
        })];
        recover_files(&mut report, &participants);
        assert!(!dir.path().join("work/write-1.tmp").exists());
        assert_eq!(
            std::fs::read(dir.path().join("received/pass.cadu.incomplete")).unwrap(),
            b"half a pass"
        );
        let actions: Vec<_> = report
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.action))
            .collect();
        assert_eq!(
            actions,
            [
                ("work/write-1.tmp", FileAction::Removed),
                ("received/pass.cadu", FileAction::KeptIncomplete)
            ]
        );
        assert_eq!(report.checks[0].outcome, CheckOutcome::Recovered);
        // A participant that fails is reported; the others still run.
        let mut report = RecoveryReport::new(SystemTime::now(), previous());
        let participants: Vec<Box<dyn IncompleteFiles>> = vec![
            Box::new(Failing),
            Box::new(TestFiles {
                dir: dir.path().to_path_buf(),
            }),
        ];
        recover_files(&mut report, &participants);
        assert_eq!(report.checks[0].outcome, CheckOutcome::Problems);
        assert!(report.checks[0].detail.contains("failing: scan failed"));
        assert_eq!(report.files.len(), 1);
    }

    #[test]
    fn the_product_partial_writes_and_the_password_temporary_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let threads = ThreadManager::new();
        let database = open_database(dir.path(), &threads);
        std::fs::create_dir_all(dir.path().join("tmp")).unwrap();
        std::fs::write(dir.path().join("tmp/1-1.part"), b"half").unwrap();
        std::fs::create_dir_all(dir.path().join("secrets")).unwrap();
        std::fs::write(dir.path().join("secrets/.database-password.77.part"), b"x").unwrap();
        std::fs::write(dir.path().join("secrets/database-password"), b"kept").unwrap();
        let participants = file_participants(dir.path(), &dir.path().join("products"), &database);
        let mut report = RecoveryReport::new(SystemTime::now(), previous());
        recover_files(&mut report, &participants);
        assert!(!dir.path().join("tmp/1-1.part").exists());
        assert!(
            !dir.path()
                .join("secrets/.database-password.77.part")
                .exists()
        );
        assert!(dir.path().join("secrets/database-password").is_file());
        assert_eq!(report.files.len(), 2);
        assert!(database.shutdown(Duration::from_secs(5)));
    }

    fn with_states(
        states: &[(&str, &str, IntendedState)],
    ) -> (tempfile::TempDir, ThreadManager, Database) {
        let dir = tempfile::tempdir().unwrap();
        let threads = ThreadManager::new();
        let database = open_database(dir.path(), &threads);
        for (participant, subject, intended) in states {
            store::record_state_blocking(
                &database,
                participant,
                subject,
                *intended,
                SystemTime::now(),
            )
            .unwrap();
        }
        (dir, threads, database)
    }

    fn participant(allowed: Vec<&'static str>) -> Arc<TestStates> {
        Arc::new(TestStates {
            allowed,
            restored: Mutex::new(Vec::new()),
        })
    }

    #[test]
    fn the_operating_state_is_resumed_only_when_allowed() {
        let (_dir, _threads, database) = with_states(&[
            ("test", "a", IntendedState::Running),
            ("test", "gone", IntendedState::Running),
            ("other", "x", IntendedState::Stopped),
        ]);
        let rt = runtime();
        // On: restored; one the configuration no longer has and one without a module are reported
        // and the startup goes on.
        let test = participant(vec!["a"]);
        let pending = verify(unclean(true, None), &database, rt.handle(), &[]).unwrap();
        assert_eq!(pending.report.resume, ResumeDecision::Resumed);
        let states = resume(
            pending.report.resume,
            &pending.states,
            &[test.clone() as Arc<dyn OperatingState>],
        );
        assert_eq!(*test.restored.lock().unwrap(), ["a=running"]);
        let reasons: Vec<_> = states.iter().map(|s| s.not_restored.as_deref()).collect();
        assert_eq!(
            reasons,
            [
                Some("no module of this version restores it"),
                None,
                Some("no longer in the configuration")
            ]
        );
        // Off: nothing restored.
        let test = participant(vec!["a"]);
        let pending = verify(unclean(false, None), &database, rt.handle(), &[]).unwrap();
        assert_eq!(pending.report.resume, ResumeDecision::Disabled);
        let states = resume(
            pending.report.resume,
            &pending.states,
            &[test.clone() as Arc<dyn OperatingState>],
        );
        assert!(test.restored.lock().unwrap().is_empty());
        assert!(states.iter().all(|s| s.not_restored.is_some()));
        // A crash loop: nothing restored even with the option on.
        let pending = verify(
            unclean(true, Some((4, Duration::from_mins(30)))),
            &database,
            rt.handle(),
            &[],
        )
        .unwrap();
        assert!(matches!(
            pending.report.resume,
            ResumeDecision::CrashLoop { count: 4, .. }
        ));
        let states = resume(
            pending.report.resume,
            &pending.states,
            &[test.clone() as Arc<dyn OperatingState>],
        );
        assert!(test.restored.lock().unwrap().is_empty());
        assert!(
            states
                .iter()
                .all(|s| s.not_restored.as_deref() == Some("repeated unexpected shutdowns"))
        );
        assert!(database.shutdown(Duration::from_secs(5)));
    }

    #[test]
    fn repeated_unclean_starts_above_the_limit_are_a_crash_loop() {
        let dir = tempfile::tempdir().unwrap();
        let general = General {
            crash_loop_limit: 2,
            ..General::default()
        };
        let now = SystemTime::now();
        let mut loops = Vec::new();
        for _ in 0..3 {
            let startup = detect(
                Some(previous()),
                dir.path(),
                &general,
                &Outcome::Loaded,
                now,
            );
            loops.push(startup.crash_loop.map(|(count, _)| count));
        }
        assert_eq!(loops, [None, None, Some(3)]);
    }

    #[test]
    fn a_report_is_stored_shown_and_the_state_is_warning() {
        let (_dir, _threads, database) = with_states(&[]);
        let rt = runtime();
        let pending = verify(unclean(true, None), &database, rt.handle(), &[]).unwrap();
        let reports = finish(pending.report, &database, open_reports(&database));
        assert_eq!(reports.len(), 1);
        assert!(reports[0].id > 0);
        assert_eq!(open_reports(&database), reports);
        let status = SystemStatus::new(StandardState::Running, SystemTime::now());
        let holder = RecoveryServices::new(Some(database.clone()));
        holder.publish(reports, &status, SystemTime::now());
        let StandardState::Warning(reason) = status.get().0 else {
            panic!("expected Warning");
        };
        assert_eq!(reason.code(), swr_api::UNEXPECTED_SHUTDOWN);
        assert_eq!(holder.reports().len(), 1);
        assert!(database.shutdown(Duration::from_secs(5)));
    }

    #[test]
    fn a_corrupt_database_on_an_unclean_start_is_in_the_report() {
        let dir = tempfile::tempdir().unwrap();
        let threads = ThreadManager::new();
        // The store of the data directory, damaged: every file it left is overwritten.
        assert!(open_database(dir.path(), &threads).shutdown(Duration::from_secs(5)));
        for entry in std::fs::read_dir(dir.path()).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                std::fs::write(&path, b"this is not a database at all, really").unwrap();
            }
        }
        let database = open_database(dir.path(), &threads);
        let rt = runtime();
        let pending = verify(unclean(true, None), &database, rt.handle(), &[]).unwrap();
        let check = &pending.report.checks[1];
        assert_eq!(check.subject, CheckSubject::Database);
        assert_eq!(check.outcome, CheckOutcome::Recovered, "{}", check.detail);
        let reports = finish(pending.report, &database, Vec::new());
        let status = SystemStatus::new(StandardState::Running, SystemTime::now());
        RecoveryServices::new(Some(database.clone())).publish(reports, &status, SystemTime::now());
        assert!(matches!(status.get().0, StandardState::Warning(_)));
        assert!(database.shutdown(Duration::from_secs(5)));
    }
}
