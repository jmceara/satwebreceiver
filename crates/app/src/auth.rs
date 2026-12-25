// SPDX-License-Identifier: GPL-3.0-or-later

//! Authentication in the composition root (task 116): the credential store (ADR-015) opened at
//! start-up, the authentication service over it, the authentication-active predicate, the one-time setup code of the first-access flow (task 173, printed in the
//! log), and the `create-admin` command that creates an administrator on the host.
//!
//! The store never stops the application, whose reception goes on; but while the accounts cannot be
//! read the API answers nobody (task 451), because "no administrator" and "an administrator that
//! cannot be read" would otherwise look the same.
//!
//! Sessions (task 118): the expiry comes from the `security` section read at start-up; the
//! service logs the end of every session with its cause (`Security` category, never the token)
//! and purges the ended and expired sessions every [`PURGE_INTERVAL`].

use std::io::BufRead;
use std::path::Path;
use std::time::Duration;

use swr_auth::{
    AuthOptions, Authenticator, HashParams, Password, Role, SessionEnded, SessionPolicy, TokenEvent,
};
use swr_config::ConfigManager;
use swr_core::{
    EventBus, Service, ServiceError, ShutdownSignal, StandardState, Subscription, ThreadManager,
};
use swr_storage::db::{Database, DatabaseEvent, DatabaseOptions};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

/// Capacity of the subscription that carries the store events to the log.
const EVENT_QUEUE: usize = 16;
/// Deadline of the store and hashing threads at shutdown.
const STOP_DEADLINE: Duration = Duration::from_secs(5);
/// Capacity of the subscription that carries the ended sessions to the log.
const SESSION_EVENT_QUEUE: usize = 256;
/// Capacity of the subscription that carries the events of the API tokens to the log.
const TOKEN_EVENT_QUEUE: usize = 256;
/// Interval of the purge of ended and expired sessions.
pub const PURGE_INTERVAL: Duration = Duration::from_mins(15);

/// Opens the credential store of the configuration read at startup: one reader is enough for a
/// handful of users and their sessions.
pub fn open(
    configuration: &ConfigManager,
    data_dir: &Path,
    threads: &ThreadManager,
) -> (Database, Subscription<DatabaseEvent>) {
    let events = EventBus::new();
    let subscription = events.subscribe(EVENT_QUEUE);
    let database = Database::open_credentials(
        &configuration.startup().database,
        data_dir,
        DatabaseOptions {
            read_connections: 1,
            queue_capacity: 32,
            ..crate::database::migration_backup_options()
        },
        threads,
        events,
    );
    (database, subscription)
}

fn log_event(event: &DatabaseEvent) {
    let (warning, text) = crate::database::describe(event);
    let text = text.replacen("database:", "credential store:", 1);
    if warning {
        swr_logging::security!(warn, "{text}");
    } else {
        swr_logging::security!(info, "{text}");
    }
}

/// The accounts as the start found them.
pub struct Accounts {
    /// The service; absent when the store or the hashing threads cannot be used.
    pub auth: Option<Authenticator>,
    /// Whether it is known who the users are. When not, the API answers nobody (task 451): a
    /// station that had an administrator must not look like one that never had.
    pub known: bool,
}

/// Whether a damaged credential store was set aside beside the current one.
fn damaged_store(settings: &swr_config::Database, data_dir: &Path) -> bool {
    let file = swr_storage::db::credential_file(settings, data_dir);
    let (Some(folder), Some(name)) = (file.parent(), file.file_name()) else {
        return false;
    };
    let mark = format!("{}.damaged-", name.to_string_lossy());
    std::fs::read_dir(folder).is_ok_and(|entries| {
        entries
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().starts_with(&mark))
    })
}

/// Starts the service over the store, reads the predicate, and logs the outcome.
pub fn start(
    database: &Database,
    threads: &ThreadManager,
    runtime: &Handle,
    settings: &swr_config::Database,
    data_dir: &Path,
    sessions: SessionPolicy,
) -> Accounts {
    let unknown = |auth| Accounts { auth, known: false };
    if let StandardState::Error(reason) = database.state() {
        swr_logging::security!(
            error,
            code = reason.code(),
            "credential store not available: the users are not known, so the station answers nobody; the reception goes on"
        );
        return unknown(None);
    }
    let options = AuthOptions {
        sessions,
        ..AuthOptions::new(HashParams::DEFAULT)
    };
    let auth = match Authenticator::start_with_options(database.clone(), options, threads) {
        Ok(auth) => auth,
        Err(error) => {
            swr_logging::security!(
                error,
                code = error.code(),
                "authentication service not started, so the station answers nobody: {error}"
            );
            return unknown(None);
        }
    };
    match runtime.block_on(auth.refresh()) {
        Ok(false) if damaged_store(settings, data_dir) => {
            swr_logging::security!(
                error,
                "the credential store was damaged and set aside, and the new one has no administrator: the station answers nobody until one is created on it with the create-admin command and it is restarted"
            );
            return unknown(Some(auth));
        }
        Ok(active) => {
            swr_logging::security!(
                info,
                active,
                "authentication {}",
                if active {
                    "active: an enabled administrator exists"
                } else {
                    "not active: no enabled administrator exists (create one in the web interface, or with the create-admin command)"
                }
            );
            log_setup_code(&auth);
        }
        Err(error) => {
            swr_logging::security!(
                error,
                code = error.code(),
                "the authentication state cannot be read, so the station answers nobody"
            );
            return unknown(Some(auth));
        }
    }
    Accounts {
        auth: Some(auth),
        known: true,
    }
}

/// Issues a setup code when the first-access flow is open and none is usable, and prints it: this
/// is the only place the text exists (task 173). Nothing is printed while a usable code exists, so a
/// code is never logged twice.
fn log_setup_code(auth: &Authenticator) {
    match auth.issue_setup_code() {
        Ok(Some(code)) => swr_logging::security!(
            warn,
            "first access: no administrator exists. From another computer, open the web interface and enter this one-time setup code: {} (valid {} minutes, single use). On this computer no code is needed.",
            code.expose(),
            code.valid_for().as_secs() / 60
        ),
        Ok(None) => {}
        Err(error) => swr_logging::security!(
            error,
            code = error.code(),
            "the setup code could not be issued: {error}"
        ),
    }
}

fn log_session_end(event: &SessionEnded) {
    let cause = event.cause.name();
    if event.cause.is_expiry() {
        swr_logging::security!(
            info,
            session = event.session_id,
            user_id = event.user_id,
            cause,
            "session expired"
        );
    } else {
        swr_logging::security!(
            info,
            session = event.session_id,
            user_id = event.user_id,
            cause,
            "session revoked"
        );
    }
}

/// Writes one event of the life of an API token to the `Security` log (ADR-041 decision 7). The
/// identifier and the name of the token are there, never the token, its hash or its digits; the
/// field is `key_id` because the log drops every field whose name has `token`.
fn log_token_event(event: &TokenEvent) {
    match event {
        TokenEvent::Created {
            id,
            user_id,
            name,
            scopes,
            expires_at,
        } => {
            let expires = expires_at
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs());
            swr_logging::security!(
                info,
                key_id = id,
                key_name = name.as_str(),
                owner_id = user_id,
                scopes = scopes.names().join(","),
                expires_at_unix = expires,
                "API token created"
            );
        }
        TokenEvent::Revoked {
            id,
            user_id,
            name,
            cause,
        } => swr_logging::security!(
            info,
            key_id = id,
            key_name = name.as_str(),
            owner_id = user_id,
            cause = cause.name(),
            "API token revoked"
        ),
        TokenEvent::Expired { id, user_id, name } => swr_logging::security!(
            info,
            key_id = id,
            key_name = name.as_str(),
            owner_id = user_id,
            "API token expired"
        ),
        TokenEvent::FirstUsed {
            id,
            user_id,
            name,
            address,
        } => swr_logging::security!(
            info,
            key_id = id,
            key_name = name.as_str(),
            owner_id = user_id,
            client = address.as_str(),
            "API token used for the first time"
        ),
        TokenEvent::NewAddress {
            id,
            user_id,
            name,
            address,
        } => swr_logging::security!(
            warn,
            key_id = id,
            key_name = name.as_str(),
            owner_id = user_id,
            client = address.as_str(),
            "API token used from another address"
        ),
    }
}

/// Logs the events of the credential store and the ended sessions, purges the sessions
/// periodically, and closes the store, with the hashing threads, at shutdown.
pub struct AuthService {
    database: Database,
    auth: Option<Authenticator>,
    events: Option<Subscription<DatabaseEvent>>,
    sessions: Option<Subscription<SessionEnded>>,
    tokens: Option<Subscription<TokenEvent>>,
    /// Whether the first access may be offered: not while the accounts are not known.
    first_access: bool,
    task: Option<(Handle, JoinHandle<()>)>,
}

impl AuthService {
    /// A service over the store and the accounts found at the start.
    #[must_use]
    pub fn new(
        database: Database,
        Accounts { auth, known }: Accounts,
        events: Subscription<DatabaseEvent>,
    ) -> Self {
        let sessions = auth
            .as_ref()
            .map(|auth| auth.session_events().subscribe(SESSION_EVENT_QUEUE));
        let tokens = auth
            .as_ref()
            .map(|auth| auth.token_events().subscribe(TOKEN_EVENT_QUEUE));
        Self {
            database,
            auth,
            events: Some(events),
            sessions,
            tokens,
            first_access: known,
            task: None,
        }
    }
}

impl Service for AuthService {
    fn name(&self) -> &'static str {
        "authentication"
    }

    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let runtime = Handle::try_current().map_err(|_| {
            ServiceError::new("the authentication service must start inside the runtime")
        })?;
        let events = self
            .events
            .take()
            .ok_or_else(|| ServiceError::new("the authentication service is already started"))?;
        let sessions = self.sessions.take();
        let tokens = self.tokens.take();
        let auth = self.auth.clone();
        let first_access = self.first_access;
        let task = runtime.spawn(async move {
            let mut purge = tokio::time::interval(PURGE_INTERVAL);
            purge.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    biased;
                    () = shutdown.wait() => {
                        while let Some(delivery) = events.try_recv() {
                            log_event(&delivery.event);
                        }
                        while let Some(delivery) = sessions.as_ref().and_then(Subscription::try_recv) {
                            log_session_end(&delivery.event);
                        }
                        while let Some(delivery) = tokens.as_ref().and_then(Subscription::try_recv) {
                            log_token_event(&delivery.event);
                        }
                        return;
                    }
                    delivery = events.recv() => {
                        let Some(delivery) = delivery else { return };
                        log_event(&delivery.event);
                    }
                    Some(delivery) = async {
                        match sessions.as_ref() {
                            Some(sessions) => sessions.recv().await,
                            None => std::future::pending().await,
                        }
                    } => {
                        if delivery.dropped > 0 {
                            swr_logging::security!(
                                warn,
                                dropped = delivery.dropped,
                                "session end events lost to a full queue"
                            );
                        }
                        log_session_end(&delivery.event);
                    }
                    Some(delivery) = async {
                        match tokens.as_ref() {
                            Some(tokens) => tokens.recv().await,
                            None => std::future::pending().await,
                        }
                    } => {
                        if delivery.dropped > 0 {
                            swr_logging::security!(
                                warn,
                                dropped = delivery.dropped,
                                "API token events lost to a full queue"
                            );
                        }
                        log_token_event(&delivery.event);
                    }
                    _ = purge.tick() => {
                        if let Some(auth) = auth.as_ref() {
                            // An expired or withdrawn setup code is replaced (and printed) so a
                            // station without an administrator is never left without a way in.
                            if first_access {
                                log_setup_code(auth);
                            }
                            match auth.purge().await {
                                Ok(report) if report.expired > 0 || report.removed > 0 => {
                                    swr_logging::security!(
                                        debug,
                                        expired = report.expired,
                                        removed = report.removed,
                                        "sessions purged"
                                    );
                                }
                                Ok(_) => {}
                                Err(error) => swr_logging::security!(
                                    warn,
                                    code = error.code(),
                                    "the session purge failed"
                                ),
                            }
                        }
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
        if let Some(auth) = self.auth.take()
            && !auth.shutdown(STOP_DEADLINE)
        {
            swr_logging::security!(warn, "the password hashing threads did not stop in time");
        }
        let clean = self.database.shutdown(STOP_DEADLINE);
        log_event(&DatabaseEvent::Closed { clean });
    }
}

/// Why the `create-admin` command failed.
#[derive(Debug)]
pub enum CreateAdminError {
    /// The password could not be read from standard input.
    Input(String),
    /// The store or the service could not be used.
    Store(String),
    /// The service refused (name form, password policy, existing name…).
    Refused(swr_auth::AuthError),
}

impl std::fmt::Display for CreateAdminError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Input(text) | Self::Store(text) => f.write_str(text),
            Self::Refused(error) => {
                let core: swr_core::Error = error.clone().into();
                write!(f, "{} ({})", core.message(), core.code())?;
                for field in core.fields() {
                    write!(f, " {}: {}", field.field, field.message)?;
                }
                Ok(())
            }
        }
    }
}

/// Reads one line from `input`, without its line ending: the password. Over-long input is not
/// truncated: the policy refuses it.
pub fn read_password(input: &mut impl BufRead) -> Result<Password, CreateAdminError> {
    let mut line = String::new();
    // Bounded read: a password has at most 512 bytes; more than a few KiB is not a password.
    let mut limited = std::io::Read::take(&mut *input, 16 * 1024);
    limited
        .read_line(&mut line)
        .map_err(|e| CreateAdminError::Input(format!("cannot read the password: {e}")))?;
    let text = line.strip_suffix('\n').unwrap_or(&line);
    let text = text.strip_suffix('\r').unwrap_or(text).to_owned();
    line.clear();
    Ok(Password::new(text))
}

/// Creates an enabled administrator in the credential store of `data_dir`, with the password
/// read from `input`. Runs its own runtime and threads; the server should not be running (it reads
/// the predicate at start-up, so a running server needs a restart to listen on a remote address
/// and to require sign-in).
pub fn create_admin(
    configuration: &ConfigManager,
    data_dir: &Path,
    user_name: &str,
    input: &mut impl BufRead,
) -> Result<(), CreateAdminError> {
    let password = read_password(input)?;
    let threads = ThreadManager::new();
    let (database, _events) = open(configuration, data_dir, &threads);
    let outcome = (|| {
        if let StandardState::Error(reason) = database.state() {
            return Err(CreateAdminError::Store(format!(
                "the credential store cannot be used: {} ({})",
                reason.message(),
                reason.code()
            )));
        }
        let auth = Authenticator::start(database.clone(), HashParams::DEFAULT, &threads)
            .map_err(|e| CreateAdminError::Store(e.to_string()))?;
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .map_err(|e| CreateAdminError::Store(format!("cannot start a runtime: {e}")))?;
        let created = runtime.block_on(auth.create_user(user_name, Role::Admin, password));
        let _ = auth.shutdown(STOP_DEADLINE);
        created.map(drop).map_err(CreateAdminError::Refused)
    })();
    let _ = database.shutdown(STOP_DEADLINE);
    let _ = threads.shutdown(STOP_DEADLINE);
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_password_is_the_first_line_without_its_ending() {
        for (input, expected) in [
            ("a long password\n", "a long password"),
            ("a long password\r\n", "a long password"),
            ("no ending", "no ending"),
            ("first\nsecond\n", "first"),
            ("", ""),
        ] {
            let password = read_password(&mut input.as_bytes()).unwrap();
            assert_eq!(password.expose(), expected);
        }
    }

    #[test]
    fn create_admin_makes_authentication_active_and_refuses_a_weak_password() {
        let dir = tempfile::tempdir().unwrap();
        let configuration = ConfigManager::new(swr_config::Settings::default(), EventBus::new());
        let weak = create_admin(
            &configuration,
            dir.path(),
            "admin",
            &mut "short\n".as_bytes(),
        );
        assert!(
            matches!(
                weak,
                Err(CreateAdminError::Refused(
                    swr_auth::AuthError::PasswordPolicy { .. }
                ))
            ),
            "{weak:?}"
        );
        create_admin(
            &configuration,
            dir.path(),
            "admin",
            &mut "a long enough password\n".as_bytes(),
        )
        .unwrap();
        let again = create_admin(
            &configuration,
            dir.path(),
            "ADMIN",
            &mut "a long enough password\n".as_bytes(),
        );
        assert!(matches!(
            again,
            Err(CreateAdminError::Refused(swr_auth::AuthError::UserExists))
        ));

        let threads = ThreadManager::new();
        let (database, _events) = open(&configuration, dir.path(), &threads);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let accounts = start(
            &database,
            &threads,
            runtime.handle(),
            &configuration.startup().database,
            dir.path(),
            SessionPolicy::DEFAULT,
        );
        assert!(accounts.known);
        let auth = accounts.auth.unwrap();
        assert!(auth.is_active());
        let signed = runtime
            .block_on(auth.sign_in(
                "admin",
                Password::new("a long enough password".into()),
                &swr_auth::ClientInfo::default(),
            ))
            .unwrap();
        assert_eq!(signed.principal.role, Role::Admin);
        assert!(auth.shutdown(STOP_DEADLINE));
        assert!(database.shutdown(STOP_DEADLINE));
        let _ = threads.shutdown(STOP_DEADLINE);
    }
}
