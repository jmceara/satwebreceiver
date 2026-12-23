// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::{Duration, Instant};

use swr_core::{EventBus, ThreadManager};
use swr_storage::db::{Database, DatabaseOptions};

use super::*;
use crate::password::stored_params;

/// Small parameters, so the tests stay fast; every rule is the same.
const FAST: HashParams = HashParams {
    memory_kib: 64,
    iterations: 1,
    parallelism: 1,
};

const PASSWORD: &str = "correct horse battery";

struct Station {
    auth: Authenticator,
    database: Database,
    threads: ThreadManager,
    dir: tempfile::TempDir,
    rt: tokio::runtime::Runtime,
}

impl Drop for Station {
    fn drop(&mut self) {
        let _ = self.auth.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

fn open_store(dir: &std::path::Path, threads: &ThreadManager) -> Database {
    Database::open_credentials(
        &swr_config::Database::default(),
        dir,
        DatabaseOptions {
            read_connections: 1,
            ..DatabaseOptions::default()
        },
        threads,
        EventBus::new(),
    )
}

fn station(params: HashParams) -> Station {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_store(dir.path(), &threads);
    let auth = Authenticator::start(database.clone(), params, &threads).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    Station {
        auth,
        database,
        threads,
        dir,
        rt,
    }
}

fn client() -> ClientInfo {
    ClientInfo::new("192.0.2.10", Some("Test agent"))
}

fn pw(text: &str) -> Password {
    Password::new(text.to_owned())
}

impl Station {
    fn admin(&self, name: &str) -> User {
        self.rt
            .block_on(self.auth.create_user(name, Role::Admin, pw(PASSWORD)))
            .unwrap()
    }

    fn sign_in(&self, name: &str, password: &str) -> Result<SignedIn, AuthError> {
        self.rt
            .block_on(self.auth.sign_in(name, pw(password), &client()))
    }
}

#[test]
fn the_predicate_needs_an_enabled_administrator() {
    let s = station(FAST);
    assert!(
        !s.rt.block_on(s.auth.refresh()).unwrap(),
        "no user: inactive"
    );
    assert!(!s.auth.is_active());
    s.rt.block_on(s.auth.create_user("viewer1", Role::Viewer, pw(PASSWORD)))
        .unwrap();
    assert!(!s.auth.is_active(), "a viewer does not activate it");
    let admin = s.admin("admin");
    assert!(s.auth.is_active());
    assert_eq!(
        s.rt.block_on(s.auth.set_enabled(admin.id, false)),
        Err(AuthError::LastAdministrator)
    );
    assert_eq!(
        s.rt.block_on(s.auth.delete_user(admin.id)),
        Err(AuthError::LastAdministrator)
    );
    let second = s.admin("admin2");
    s.rt.block_on(s.auth.set_enabled(admin.id, false)).unwrap();
    assert!(s.auth.is_active());
    s.rt.block_on(s.auth.delete_user(admin.id)).unwrap();
    assert_eq!(
        s.rt.block_on(s.auth.delete_user(second.id)),
        Err(AuthError::LastAdministrator)
    );
    assert!(s.rt.block_on(s.auth.refresh()).unwrap());
}

#[test]
fn sign_in_failures_are_identical_for_unknown_wrong_and_disabled() {
    let s = station(FAST);
    let admin = s.admin("Admin");
    s.rt.block_on(s.auth.create_user("viewer1", Role::Viewer, pw(PASSWORD)))
        .unwrap();
    let ok = s.sign_in("ADMIN", PASSWORD).unwrap();
    assert_eq!(
        ok.principal.name, "Admin",
        "the stored name, found without case"
    );
    assert_eq!(ok.principal.role, Role::Admin);

    let viewer =
        s.rt.block_on(s.auth.list_users())
            .unwrap()
            .into_iter()
            .find(|u| u.name == "viewer1")
            .unwrap();
    s.rt.block_on(s.auth.set_enabled(viewer.id, false)).unwrap();
    let failures = [
        s.sign_in("Admin", "wrong password here").unwrap_err(),
        s.sign_in("nobody", PASSWORD).unwrap_err(),
        s.sign_in("viewer1", PASSWORD).unwrap_err(),
    ];
    let public: Vec<swr_core::Error> = failures.iter().cloned().map(Into::into).collect();
    for error in &public {
        assert_eq!(error.code(), "auth.sign_in_failed");
        assert_eq!(error.class(), swr_core::ErrorClass::NotAuthenticated);
        assert_eq!(error.message(), public[0].message());
        assert_eq!(error.fields(), []);
    }
    assert_eq!(
        failures[1],
        AuthError::SignInFailed { known_user: None },
        "an unknown name is never echoed"
    );
    assert_eq!(
        failures[0],
        AuthError::SignInFailed {
            known_user: Some("Admin".into())
        }
    );
    assert!(admin.enabled);
}

#[test]
fn security_events_carry_the_client_and_never_a_secret() {
    let s = station(FAST);
    s.admin("admin");
    let events = s.auth.security_events().subscribe(8);
    s.sign_in("admin", "wrong password here").unwrap_err();
    s.sign_in("nobody", "another wrong password").unwrap_err();
    s.auth.report_lockout("192.0.2.1");
    let seen: Vec<SecurityEvent> =
        std::iter::from_fn(|| events.try_recv().map(|d| d.event)).collect();
    let address = client().address;
    assert_eq!(
        seen,
        [
            SecurityEvent::SignInFailed {
                client: address.clone(),
                user: Some("admin".into())
            },
            SecurityEvent::SignInFailed {
                client: address,
                user: None
            },
            SecurityEvent::Lockout {
                client: "192.0.2.1".into()
            },
        ]
    );
    let text = format!("{seen:?}");
    for secret in [
        "wrong password here",
        "another wrong password",
        "nobody",
        PASSWORD,
    ] {
        assert!(!text.contains(secret), "{secret}");
    }
}

#[test]
fn over_long_input_is_refused_before_any_hashing() {
    let s = station(FAST);
    s.admin("admin");
    // With the hashing threads stopped, anything that reached them would answer `Unavailable`.
    assert!(s.auth.shutdown(Duration::from_secs(5)));
    let cases = [
        ("", PASSWORD, ("userName", "auth.required")),
        (&*"a".repeat(65), PASSWORD, ("userName", "auth.too_long")),
        ("admin", "", ("password", "auth.required")),
        ("admin", &*"p".repeat(129), ("password", "auth.too_long")),
        ("admin", &*"é".repeat(129), ("password", "auth.too_long")),
    ];
    for (name, password, field) in cases {
        assert_eq!(
            s.sign_in(name, password).unwrap_err(),
            AuthError::InvalidRequest {
                fields: vec![field]
            },
            "{name:?}"
        );
    }
    assert_eq!(
        s.sign_in("admin", PASSWORD).unwrap_err(),
        AuthError::Unavailable
    );
}

#[test]
fn raised_parameters_rehash_the_password_at_the_next_sign_in() {
    let s = station(FAST);
    s.admin("admin");
    let before = s.rt.block_on(s.auth.list_users()).unwrap()[0].id;
    let raised = HashParams {
        memory_kib: 128,
        iterations: 2,
        parallelism: 1,
    };
    let stronger = Authenticator::start(s.database.clone(), raised, &s.threads).unwrap();
    let signed =
        s.rt.block_on(stronger.sign_in("admin", pw(PASSWORD), &client()))
            .unwrap();
    assert!(signed.rehashed);
    let stored =
        s.rt.block_on(swr_storage::credentials::user_by_id(&s.database, before))
            .unwrap()
            .unwrap();
    assert_eq!(stored_params(stored.password_hash.expose()), Some(raised));
    let again =
        s.rt.block_on(stronger.sign_in("admin", pw(PASSWORD), &client()))
            .unwrap();
    assert!(!again.rehashed, "already at the current parameters");
    // The old service, with the old parameters, still verifies the new hash.
    assert!(s.sign_in("admin", PASSWORD).is_ok());
    assert!(stronger.shutdown(Duration::from_secs(5)));
}

#[test]
fn sign_out_ends_the_session_on_the_server() {
    let s = station(FAST);
    s.admin("admin");
    let signed = s.sign_in("admin", PASSWORD).unwrap();
    let token = signed.token.clone();
    assert!(s.rt.block_on(s.auth.session(&token)).unwrap().is_some());
    // Another service over the same store (no in-memory map) sees it too.
    let other = Authenticator::start(s.database.clone(), FAST, &s.threads).unwrap();
    assert!(s.rt.block_on(other.session(&token)).unwrap().is_some());
    let who = s.rt.block_on(s.auth.sign_out(&token)).unwrap();
    assert_eq!(who.map(|p| p.name).as_deref(), Some("admin"));
    assert!(s.rt.block_on(s.auth.session(&token)).unwrap().is_none());
    let fresh = Authenticator::start(s.database.clone(), FAST, &s.threads).unwrap();
    assert!(s.rt.block_on(fresh.session(&token)).unwrap().is_none());
    assert!(s.rt.block_on(s.auth.sign_out(&token)).unwrap().is_none());
    assert!(other.shutdown(Duration::from_secs(5)));
    assert!(fresh.shutdown(Duration::from_secs(5)));
}

#[test]
fn every_sign_in_issues_a_new_token() {
    let s = station(FAST);
    s.admin("admin");
    let a = s.sign_in("admin", PASSWORD).unwrap().token;
    let b = s.sign_in("admin", PASSWORD).unwrap().token;
    assert_ne!(a, b);
}

#[test]
fn changing_the_password_needs_the_current_one_and_renews_the_sessions() {
    let s = station(FAST);
    s.admin("admin");
    let here = s.sign_in("admin", PASSWORD).unwrap().token;
    let elsewhere = s.sign_in("admin", PASSWORD).unwrap().token;
    let change = |current: &str, new: &str| {
        s.rt.block_on(
            s.auth
                .change_password(&here, pw(current), pw(new), &client()),
        )
    };
    assert_eq!(
        change("not the password", "a brand new password").unwrap_err(),
        AuthError::CurrentPasswordIncorrect
    );
    assert_eq!(
        change(PASSWORD, "short").unwrap_err(),
        AuthError::PasswordPolicy {
            field: "newPassword",
            code: "auth.password_too_short"
        }
    );
    assert_eq!(
        change("", "a brand new password").unwrap_err(),
        AuthError::InvalidRequest {
            fields: vec![("currentPassword", "auth.required")]
        }
    );
    let renewed = change(PASSWORD, "a brand new password").unwrap();
    assert_ne!(renewed.token, here, "a new identifier after the change");
    assert!(
        s.sign_in("admin", PASSWORD).is_err(),
        "the old password stops working"
    );
    assert!(s.sign_in("admin", "a brand new password").is_ok());
    assert_eq!(
        s.rt.block_on(s.auth.validate(&here)).unwrap(),
        SessionCheck::Revoked(EndCause::Renewed),
        "the previous identifier is refused"
    );
    assert!(
        s.rt.block_on(s.auth.session(&renewed.token))
            .unwrap()
            .is_some()
    );
    assert_eq!(
        s.rt.block_on(s.auth.validate(&elsewhere)).unwrap(),
        SessionCheck::Revoked(EndCause::PasswordChanged),
        "the other sessions end"
    );
    let unknown = SessionToken::generate().unwrap();
    assert_eq!(
        s.rt.block_on(s.auth.change_password(
            &unknown,
            pw(PASSWORD),
            pw("another new password"),
            &client()
        ))
        .unwrap_err(),
        AuthError::NotAuthenticated
    );
}

#[test]
fn user_creation_follows_the_rules() {
    let s = station(FAST);
    let create = |name: &str, password: &str| {
        s.rt.block_on(s.auth.create_user(name, Role::Operator, pw(password)))
    };
    assert_eq!(
        create("x", PASSWORD).unwrap_err(),
        AuthError::InvalidUserName
    );
    assert_eq!(
        create("operator12345", "Operator12345").unwrap_err(),
        AuthError::PasswordPolicy {
            field: "password",
            code: "auth.password_same_as_user_name"
        }
    );
    create("Op1", PASSWORD).unwrap();
    assert_eq!(create("OP1", PASSWORD).unwrap_err(), AuthError::UserExists);
}

#[test]
fn no_secret_appears_in_debug_output_or_the_store_in_clear() {
    let s = station(FAST);
    s.admin("admin");
    let signed = s.sign_in("admin", PASSWORD).unwrap();
    let users = s.rt.block_on(s.auth.list_users()).unwrap();
    let text = format!("{signed:?} {users:?} {:?}", s.auth);
    assert!(!text.contains(PASSWORD));
    assert!(!text.contains(signed.token.expose()));
    assert!(!text.contains("argon2"));
    // The store file holds the hash and the token hash, never the password or the token.
    let shutdown = s.database.shutdown(Duration::from_secs(30));
    assert!(shutdown);
    let mut bytes = Vec::new();
    for entry in std::fs::read_dir(s.dir.path()).unwrap() {
        bytes.extend(std::fs::read(entry.unwrap().path()).unwrap());
    }
    let haystack = String::from_utf8_lossy(&bytes);
    assert!(!haystack.contains(PASSWORD));
    assert!(!haystack.contains(signed.token.expose()));
    assert!(haystack.contains(&signed.token.hash()));
    assert!(haystack.contains("$argon2id$v=19$m=64,t=1,p=1$"));
}

/// An unknown user costs a verification like a known one: the time of a failed sign-in does not
/// tell whether the user exists. Measured with the real parameters; the bound is loose so that
/// a loaded machine does not fail it, but a skipped verification (microseconds) would.
#[test]
fn an_unknown_user_takes_comparable_time() {
    let s = station(HashParams::DEFAULT);
    s.admin("admin");
    let time = |name: &str| {
        let started = Instant::now();
        let _ = s.sign_in(name, "wrong password here");
        started.elapsed()
    };
    let _ = time("admin");
    // The median of several runs: one preempted run on a loaded machine does not decide.
    let median = |name: &str| {
        let mut runs: Vec<Duration> = (0..7).map(|_| time(name)).collect();
        runs.sort();
        runs[runs.len() / 2]
    };
    let known = median("admin");
    let unknown = median("nobody");
    assert!(
        unknown * 3 >= known && known * 3 >= unknown,
        "known {known:?}, unknown {unknown:?}"
    );
}

/// The time of one hash with the parameters of `authentication.md` on this machine (run with
/// `--ignored --nocapture` on the target; recorded in `docs/security/authentication.md`).
#[test]
#[ignore = "measurement: run on the target platform, release profile"]
#[allow(clippy::print_stdout)] // the measurement is read from the output
fn measure_the_hash_time_with_the_default_parameters() {
    let password = pw(PASSWORD);
    let runs = 10;
    let started = Instant::now();
    for _ in 0..runs {
        let hash = hash_password(&password, HashParams::DEFAULT).unwrap();
        assert!(verify_password(&password, &hash));
    }
    let each = started.elapsed() / (2 * runs);
    println!("argon2id m=19456 t=2 p=1: {each:?} per hash or verification");
}

/// The same measurement on a Raspberry Pi 3 (requires real hardware; never run in CI).
#[test]
#[ignore = "requires real hardware: Raspberry Pi 3"]
fn hw_measure_the_hash_time_on_a_raspberry_pi_3() {
    measure_the_hash_time_with_the_default_parameters();
}

// ---- Session life cycle (task 118), time controlled by an injected clock ----

/// Wall and monotonic clocks moved by the test.
struct ManualClock {
    state: Mutex<(std::time::SystemTime, Instant)>,
}

impl ManualClock {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new((
                std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000_000),
                Instant::now(),
            )),
        })
    }

    /// Time passes: both clocks move.
    fn advance(&self, by: Duration) {
        let mut state = lock(&self.state);
        state.0 += by;
        state.1 += by;
    }

    /// The wall clock is set: only it moves.
    fn jump_wall(&self, forward: bool, by: Duration) {
        let mut state = lock(&self.state);
        if forward {
            state.0 += by;
        } else {
            state.0 -= by;
        }
    }
}

impl Clock for ManualClock {
    fn wall(&self) -> std::time::SystemTime {
        lock(&self.state).0
    }

    fn monotonic(&self) -> Instant {
        lock(&self.state).1
    }
}

const IDLE: Duration = Duration::from_mins(15);
const LIFETIME: Duration = Duration::from_secs(3_600);

const POLICY: SessionPolicy = SessionPolicy {
    idle: IDLE,
    lifetime: LIFETIME,
    max_per_user: 3,
};

fn options(clock: &Arc<ManualClock>) -> AuthOptions {
    AuthOptions {
        sessions: POLICY,
        clock: clock.clone(),
        ..AuthOptions::new(FAST)
    }
}

fn timed_station() -> (Station, Arc<ManualClock>) {
    let clock = ManualClock::new();
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_store(dir.path(), &threads);
    let auth =
        Authenticator::start_with_options(database.clone(), options(&clock), &threads).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    (
        Station {
            auth,
            database,
            threads,
            dir,
            rt,
        },
        clock,
    )
}

impl Station {
    fn check(&self, token: &SessionToken) -> SessionCheck {
        self.rt.block_on(self.auth.validate(token)).unwrap()
    }

    fn user(&self, name: &str, role: Role) -> User {
        self.rt
            .block_on(self.auth.create_user(name, role, pw(PASSWORD)))
            .unwrap()
    }

    /// A second service over the same store: what a restart sees.
    fn restarted(&self, clock: &Arc<ManualClock>) -> Authenticator {
        Authenticator::start_with_options(self.database.clone(), options(clock), &self.threads)
            .unwrap()
    }
}

fn drain(events: &swr_core::Subscription<SessionEnded>) -> Vec<(i64, EndCause)> {
    std::iter::from_fn(|| events.try_recv())
        .map(|delivery| (delivery.event.session_id, delivery.event.cause))
        .collect()
}

fn is_valid(check: &SessionCheck) -> bool {
    matches!(check, SessionCheck::Valid(_))
}

#[test]
fn inactivity_expires_at_its_boundary_and_activity_extends_only_it() {
    let (s, clock) = timed_station();
    s.admin("admin");
    let events = s.auth.session_events().subscribe(16);
    let one = s.sign_in("admin", PASSWORD).unwrap();
    clock.advance(IDLE.checked_sub(Duration::from_secs(1)).unwrap());
    assert!(
        is_valid(&s.check(&one.token)),
        "one second before the timeout"
    );
    // Each use restarts the inactivity window, but never the absolute one.
    let mut used = IDLE.checked_sub(Duration::from_secs(1)).unwrap();
    while (used + IDLE).checked_sub(Duration::from_secs(1)).unwrap() < LIFETIME {
        clock.advance(IDLE.checked_sub(Duration::from_secs(1)).unwrap());
        used += IDLE.checked_sub(Duration::from_secs(1)).unwrap();
        assert!(is_valid(&s.check(&one.token)), "used at {used:?}");
    }
    clock.advance(LIFETIME.checked_sub(used + Duration::from_secs(1)).unwrap());
    assert!(
        is_valid(&s.check(&one.token)),
        "one second before the lifetime"
    );
    clock.advance(Duration::from_secs(1));
    assert_eq!(
        s.check(&one.token),
        SessionCheck::Expired(EndCause::Lifetime)
    );
    assert_eq!(
        s.check(&one.token),
        SessionCheck::Expired(EndCause::Lifetime),
        "stays expired, now from the store"
    );

    let two = s.sign_in("admin", PASSWORD).unwrap();
    clock.advance(IDLE);
    assert_eq!(
        s.check(&two.token),
        SessionCheck::Expired(EndCause::IdleTimeout),
        "exactly at the timeout"
    );
    assert_eq!(
        drain(&events),
        vec![
            (one.principal.session_id, EndCause::Lifetime),
            (two.principal.session_id, EndCause::IdleTimeout)
        ],
        "each expiry is reported once"
    );
}

#[test]
fn activity_reaches_the_store_at_a_bounded_rate() {
    let (s, clock) = timed_station();
    s.admin("admin");
    let signed = s.sign_in("admin", PASSWORD).unwrap();
    let stored = |s: &Station| s.rt.block_on(s.auth.list_sessions(None)).unwrap()[0].last_used_at;
    let created = stored(&s);
    for _ in 0..50 {
        clock.advance(Duration::from_secs(1));
        assert!(is_valid(&s.check(&signed.token)));
    }
    assert_eq!(stored(&s), created, "50 requests in 50 s: no write");
    clock.advance(Duration::from_secs(10));
    assert!(is_valid(&s.check(&signed.token)));
    assert_eq!(stored(&s), created + Duration::from_secs(60));
}

#[test]
fn each_invalidation_ends_exactly_its_sessions_and_reports_them() {
    let (s, _clock) = timed_station();
    s.admin("admin");
    let op = s.user("operator1", Role::Operator);
    let viewer = s.user("viewer1", Role::Viewer);
    let events = s.auth.session_events().subscribe(64);
    let sign = |name: &str| s.sign_in(name, PASSWORD).unwrap();
    let admin_session = sign("admin");

    // Sign-out: that session only.
    let op1 = sign("operator1");
    let op2 = sign("operator1");
    s.rt.block_on(s.auth.sign_out(&op1.token)).unwrap();
    assert_eq!(
        drain(&events),
        vec![(op1.principal.session_id, EndCause::SignOut)]
    );
    assert_eq!(
        s.check(&op1.token),
        SessionCheck::Revoked(EndCause::SignOut)
    );
    assert!(is_valid(&s.check(&op2.token)));

    // Sign out everywhere: every session of the user, this one included.
    let op3 = sign("operator1");
    let (who, count) =
        s.rt.block_on(s.auth.sign_out_everywhere(&op3.token))
            .unwrap();
    assert_eq!((who.user_id, count), (op.id, 2));
    let mut ended = drain(&events);
    ended.sort_unstable();
    assert_eq!(
        ended,
        vec![
            (op2.principal.session_id, EndCause::SignOutEverywhere),
            (op3.principal.session_id, EndCause::SignOutEverywhere)
        ]
    );

    // Role change: every session of that user, nobody else's.
    let op4 = sign("operator1");
    let viewer1 = sign("viewer1");
    s.rt.block_on(s.auth.set_role(op.id, Role::Viewer)).unwrap();
    assert_eq!(
        drain(&events),
        vec![(op4.principal.session_id, EndCause::RoleChanged)]
    );
    s.rt.block_on(s.auth.set_role(op.id, Role::Viewer)).unwrap();
    assert!(drain(&events).is_empty(), "the same role changes nothing");
    assert!(is_valid(&s.check(&viewer1.token)));

    // Administrative revoke of one session, then of every session of a user.
    let op5 = sign("operator1");
    let op6 = sign("operator1");
    s.rt.block_on(s.auth.revoke_session(op5.principal.session_id))
        .unwrap();
    assert_eq!(
        s.rt.block_on(s.auth.revoke_session(op5.principal.session_id)),
        Err(AuthError::SessionNotFound)
    );
    assert_eq!(
        s.rt.block_on(s.auth.revoke_user_sessions(op.id)).unwrap(),
        1
    );
    assert_eq!(
        drain(&events),
        vec![
            (op5.principal.session_id, EndCause::Revoked),
            (op6.principal.session_id, EndCause::Revoked)
        ]
    );

    // Disabling and removing.
    s.rt.block_on(s.auth.set_enabled(viewer.id, false)).unwrap();
    assert_eq!(
        drain(&events),
        vec![(viewer1.principal.session_id, EndCause::UserDisabled)]
    );
    let op7 = sign("operator1");
    s.rt.block_on(s.auth.delete_user(op.id)).unwrap();
    assert_eq!(
        drain(&events),
        vec![(op7.principal.session_id, EndCause::UserDeleted)]
    );
    assert_eq!(
        s.check(&op7.token),
        SessionCheck::Missing,
        "removed with the user"
    );

    assert!(
        is_valid(&s.check(&admin_session.token)),
        "untouched throughout"
    );
    assert!(drain(&events).is_empty());
}

#[test]
fn the_sessions_of_a_user_are_bounded() {
    let (s, _clock) = timed_station();
    s.admin("admin");
    let events = s.auth.session_events().subscribe(16);
    let first = s.sign_in("admin", PASSWORD).unwrap();
    let others: Vec<SignedIn> = (0..POLICY.max_per_user)
        .map(|_| s.sign_in("admin", PASSWORD).unwrap())
        .collect();
    assert_eq!(
        s.check(&first.token),
        SessionCheck::Revoked(EndCause::Limit)
    );
    assert_eq!(
        drain(&events),
        vec![(first.principal.session_id, EndCause::Limit)]
    );
    assert!(others.iter().all(|o| is_valid(&s.check(&o.token))));
}

#[test]
fn sessions_survive_a_restart_with_their_ages() {
    let (s, clock) = timed_station();
    s.admin("admin");
    let signed = s.sign_in("admin", PASSWORD).unwrap();
    clock.advance(Duration::from_secs(120));
    assert!(is_valid(&s.check(&signed.token)));
    let restarted = s.restarted(&clock);
    assert!(is_valid(
        &s.rt.block_on(restarted.validate(&signed.token)).unwrap()
    ));
    // The age read from the store still counts toward the lifetime.
    clock.advance(LIFETIME.checked_sub(Duration::from_secs(120)).unwrap());
    let again = s.restarted(&clock);
    assert_eq!(
        s.rt.block_on(again.validate(&signed.token)).unwrap(),
        SessionCheck::Expired(EndCause::Lifetime)
    );
    assert!(restarted.shutdown(Duration::from_secs(5)));
    assert!(again.shutdown(Duration::from_secs(5)));
}

#[test]
fn a_wall_clock_jump_neither_ends_nor_extends_a_session_within_a_run() {
    let (s, clock) = timed_station();
    s.admin("admin");
    let signed = s.sign_in("admin", PASSWORD).unwrap();
    clock.jump_wall(true, Duration::from_hours(720));
    clock.advance(Duration::from_secs(1));
    assert!(is_valid(&s.check(&signed.token)), "forward jump");
    clock.jump_wall(false, Duration::from_hours(1440));
    clock.advance(Duration::from_secs(1));
    assert!(is_valid(&s.check(&signed.token)), "backward jump");
    // The monotonic ages still end it on time.
    clock.advance(IDLE);
    assert_eq!(
        s.check(&signed.token),
        SessionCheck::Expired(EndCause::IdleTimeout)
    );
}

#[test]
fn a_session_read_after_a_backward_jump_fails_safe() {
    let (s, clock) = timed_station();
    s.admin("admin");
    let signed = s.sign_in("admin", PASSWORD).unwrap();
    clock.jump_wall(false, Duration::from_hours(24));
    let restarted = s.restarted(&clock);
    assert_eq!(
        s.rt.block_on(restarted.validate(&signed.token)).unwrap(),
        SessionCheck::Expired(EndCause::Lifetime),
        "created in the future: the clock went back, so the age is unknown"
    );
    let small = s.sign_in("admin", PASSWORD).unwrap();
    clock.jump_wall(false, Duration::from_secs(60));
    let again = s.restarted(&clock);
    assert!(
        is_valid(&s.rt.block_on(again.validate(&small.token)).unwrap()),
        "a small correction is tolerated"
    );
    assert!(restarted.shutdown(Duration::from_secs(5)));
    assert!(again.shutdown(Duration::from_secs(5)));
}

#[test]
fn the_memory_sweep_ends_due_sessions_only_and_records_no_activity() {
    let (s, clock) = timed_station();
    s.admin("admin");
    let events = s.auth.session_events().subscribe(16);
    let idle = s.sign_in("admin", PASSWORD).unwrap();
    let used = s.sign_in("admin", PASSWORD).unwrap();
    assert!(s.auth.is_live(idle.principal.session_id));
    clock.advance(IDLE.checked_sub(Duration::from_secs(1)).unwrap());
    assert!(is_valid(&s.check(&used.token)));
    assert_eq!(
        s.rt.block_on(s.auth.expire_due()).unwrap(),
        0,
        "nothing is due yet"
    );
    assert!(
        s.auth.is_live(idle.principal.session_id),
        "asking records no activity"
    );
    clock.advance(Duration::from_secs(1));
    assert!(
        !s.auth.is_live(idle.principal.session_id),
        "past its idle time"
    );
    assert_eq!(s.rt.block_on(s.auth.expire_due()).unwrap(), 1);
    assert_eq!(
        drain(&events),
        vec![(idle.principal.session_id, EndCause::IdleTimeout)],
        "the expiry is published once"
    );
    assert_eq!(s.rt.block_on(s.auth.expire_due()).unwrap(), 0);
    assert!(s.auth.is_live(used.principal.session_id));
    s.rt.block_on(s.auth.sign_out(&used.token)).unwrap();
    assert!(
        !s.auth.is_live(used.principal.session_id),
        "an ended session is not live"
    );
}

#[test]
fn the_purge_ends_unseen_expired_sessions_and_removes_ended_ones() {
    let (s, clock) = timed_station();
    s.admin("admin");
    let events = s.auth.session_events().subscribe(16);
    let used = s.sign_in("admin", PASSWORD).unwrap();
    let idle = s.sign_in("admin", PASSWORD).unwrap();
    let out = s.sign_in("admin", PASSWORD).unwrap();
    s.rt.block_on(s.auth.sign_out(&out.token)).unwrap();
    // A session only the store knows (signed in before a restart, never used since).
    let restarted = s.restarted(&clock);
    let stored_only =
        s.rt.block_on(restarted.sign_in("admin", pw(PASSWORD), &client()))
            .unwrap();
    assert!(restarted.shutdown(Duration::from_secs(5)));
    drain(&events);
    clock.advance(IDLE.checked_sub(Duration::from_secs(1)).unwrap());
    assert!(is_valid(&s.check(&used.token)));
    clock.advance(Duration::from_secs(1));
    let report = s.rt.block_on(s.auth.purge()).unwrap();
    assert_eq!(
        report.expired, 2,
        "the idle one and the one only the store knew"
    );
    let mut ended = drain(&events);
    ended.sort_unstable();
    let mut expected = vec![
        (idle.principal.session_id, EndCause::IdleTimeout),
        (stored_only.principal.session_id, EndCause::IdleTimeout),
    ];
    expected.sort_unstable();
    assert_eq!(ended, expected);
    let listed = s.rt.block_on(s.auth.list_sessions(None)).unwrap();
    assert_eq!(
        listed.iter().map(|i| i.id).collect::<Vec<_>>(),
        vec![used.principal.session_id],
        "only the live one stays"
    );
    assert_eq!(listed[0].client_address, "192.0.2.10");
    assert_eq!(listed[0].user_agent, "Test agent");
    assert_eq!(listed[0].expires_at, listed[0].created_at + LIFETIME);
    assert_eq!(listed[0].ended, None);
    assert!(!format!("{listed:?}").contains(&used.token.hash()));
    assert_eq!(s.check(&idle.token), SessionCheck::Missing, "purged");
}

// ---- First access and administration (task 173) ----

fn setup_request(name: &str, code: Option<&str>, local: bool) -> SetupRequest {
    SetupRequest {
        user_name: name.to_owned(),
        password: pw(PASSWORD),
        code: code.map(str::to_owned),
        local,
    }
}

impl Station {
    fn setup(&self, request: SetupRequest) -> Result<SignedIn, AuthError> {
        self.rt
            .block_on(self.auth.complete_setup(request, &client()))
    }
}

#[test]
fn setup_from_the_machine_needs_no_code_and_signs_the_administrator_in() {
    let s = station(FAST);
    s.rt.block_on(s.auth.refresh()).unwrap();
    assert!(s.auth.setup_open());
    let signed = s.setup(setup_request("owner", None, true)).unwrap();
    assert_eq!(signed.principal.role, Role::Admin);
    assert!(!signed.principal.must_change_password);
    assert!(s.auth.is_active());
    assert!(!s.auth.setup_open());
    assert!(is_valid(&s.check(&signed.token)));
    assert_eq!(
        s.setup(setup_request("second", None, true)).unwrap_err(),
        AuthError::SetupClosed,
        "setup is over once an administrator exists"
    );
}

#[test]
fn setup_from_elsewhere_needs_the_code_and_uses_it_up() {
    let s = station(FAST);
    let code = s.auth.issue_setup_code().unwrap().unwrap();
    assert!(
        s.auth.issue_setup_code().unwrap().is_none(),
        "a usable code is not replaced"
    );
    assert_eq!(
        s.setup(setup_request("owner", None, false)).unwrap_err(),
        AuthError::SetupCodeInvalid
    );
    assert_eq!(
        s.setup(setup_request(
            "owner",
            Some("AAAAA-AAAAA-AAAAA-AAAAA-AAAAA"),
            false
        ))
        .unwrap_err(),
        AuthError::SetupCodeInvalid
    );
    assert!(!s.auth.is_active());
    // An input the policy refuses does not use the code up.
    let mut weak = setup_request("owner", Some(code.expose()), false);
    weak.password = pw("short");
    assert!(matches!(
        s.setup(weak).unwrap_err(),
        AuthError::PasswordPolicy { .. }
    ));
    let signed = s
        .setup(setup_request(
            "owner",
            Some(&code.expose().to_lowercase()),
            false,
        ))
        .unwrap();
    assert_eq!(signed.principal.role, Role::Admin);
    assert!(s.auth.is_active());
    assert_eq!(
        s.setup(setup_request("again", Some(code.expose()), false))
            .unwrap_err(),
        AuthError::SetupClosed
    );
    assert!(
        s.auth.issue_setup_code().unwrap().is_none(),
        "no code once the flow is closed"
    );
}

#[test]
fn the_setup_code_expires_and_is_replaced() {
    let (s, clock) = timed_station();
    let code = s.auth.issue_setup_code().unwrap().unwrap();
    clock.advance(
        crate::setup::SETUP_CODE_VALIDITY
            .checked_sub(Duration::from_secs(1))
            .unwrap(),
    );
    assert!(s.auth.issue_setup_code().unwrap().is_none());
    clock.advance(Duration::from_secs(1));
    assert_eq!(
        s.setup(setup_request("owner", Some(code.expose()), false))
            .unwrap_err(),
        AuthError::SetupCodeInvalid,
        "expired"
    );
    let fresh = s.auth.issue_setup_code().unwrap().unwrap();
    assert_ne!(fresh.expose(), code.expose());
    s.setup(setup_request("owner", Some(fresh.expose()), false))
        .unwrap();
}

#[test]
fn five_wrong_codes_withdraw_the_code() {
    let s = station(FAST);
    let code = s.auth.issue_setup_code().unwrap().unwrap();
    for _ in 0..crate::setup::MAX_CODE_FAILURES {
        assert_eq!(
            s.setup(setup_request("owner", Some("ZZZZZ"), false))
                .unwrap_err(),
            AuthError::SetupCodeInvalid
        );
    }
    assert_eq!(
        s.setup(setup_request("owner", Some(code.expose()), false))
            .unwrap_err(),
        AuthError::SetupCodeInvalid,
        "withdrawn: even the right code is refused"
    );
    let fresh = s.auth.issue_setup_code().unwrap().unwrap();
    s.setup(setup_request("owner", Some(fresh.expose()), false))
        .unwrap();
}

#[test]
fn the_setup_code_is_never_stored() {
    let s = station(FAST);
    let code = s.auth.issue_setup_code().unwrap().unwrap();
    let file = std::fs::read(s.dir.path().join(swr_storage::db::CREDENTIAL_FILE)).unwrap();
    let text = String::from_utf8_lossy(&file);
    assert!(!text.contains(code.expose()));
    assert!(!text.contains(&code.expose().replace('-', "")));
    assert!(!format!("{:?} {:?}", s.auth, code).contains(code.expose()));
}

#[test]
fn a_reset_forces_a_new_password_and_ends_the_sessions() {
    let s = station(FAST);
    s.admin("admin");
    let user = s.user("worker1", Role::Operator);
    let first = s.sign_in("worker1", PASSWORD).unwrap();
    let new = "another long password";
    s.rt.block_on(s.auth.reset_password(user.id, pw(new)))
        .unwrap();
    assert_eq!(
        s.rt.block_on(s.auth.validate(&first.token)).unwrap(),
        SessionCheck::Revoked(EndCause::PasswordChanged)
    );
    assert!(
        s.sign_in("worker1", PASSWORD).is_err(),
        "the old password is gone"
    );
    let again = s.sign_in("worker1", new).unwrap();
    assert!(again.principal.must_change_password);
    let changed =
        s.rt.block_on(s.auth.change_password(
            &again.token,
            pw(new),
            pw("a third long password"),
            &client(),
        ))
        .unwrap();
    assert!(!changed.principal.must_change_password);
    assert!(
        !s.sign_in("worker1", "a third long password")
            .unwrap()
            .principal
            .must_change_password
    );
    assert_eq!(
        s.rt.block_on(s.auth.reset_password(user.id, pw("short")))
            .unwrap_err(),
        AuthError::PasswordPolicy {
            field: "password",
            code: "auth.password_too_short"
        }
    );
    assert_eq!(
        s.rt.block_on(s.auth.reset_password(user.id + 99, pw(new)))
            .unwrap_err(),
        AuthError::UserNotFound
    );
}

#[test]
fn a_user_created_with_the_flag_must_change_the_password() {
    let s = station(FAST);
    s.admin("admin");
    let user =
        s.rt.block_on(
            s.auth
                .create_user_with("fresh1", Role::Viewer, pw(PASSWORD), true),
        )
        .unwrap();
    assert!(user.must_change_password);
    assert!(
        s.sign_in("fresh1", PASSWORD)
            .unwrap()
            .principal
            .must_change_password
    );
    let listed = s.rt.block_on(s.auth.list_users()).unwrap();
    assert!(
        listed
            .iter()
            .any(|u| u.name == "fresh1" && u.must_change_password)
    );
    assert!(
        listed
            .iter()
            .any(|u| u.name == "admin" && !u.must_change_password)
    );
}

#[test]
fn revoking_every_session_keeps_only_the_given_one() {
    let s = station(FAST);
    s.admin("admin");
    s.user("worker1", Role::Viewer);
    let mine = s.sign_in("admin", PASSWORD).unwrap();
    let other_admin = s.sign_in("admin", PASSWORD).unwrap();
    let worker = s.sign_in("worker1", PASSWORD).unwrap();
    let ended =
        s.rt.block_on(
            s.auth
                .revoke_all_sessions_except(Some(mine.principal.session_id)),
        )
        .unwrap();
    assert_eq!(ended, 2);
    assert!(is_valid(&s.check(&mine.token)));
    assert_eq!(
        s.check(&other_admin.token),
        SessionCheck::Revoked(EndCause::Revoked)
    );
    assert_eq!(
        s.check(&worker.token),
        SessionCheck::Revoked(EndCause::Revoked)
    );
    assert_eq!(
        s.rt.block_on(s.auth.revoke_all_sessions_except(None))
            .unwrap(),
        1
    );
}

mod api_tokens;
