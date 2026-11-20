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
        self.rt.block_on(self.auth.sign_in(name, pw(password)))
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
        s.rt.block_on(stronger.sign_in("admin", pw(PASSWORD)))
            .unwrap();
    assert!(signed.rehashed);
    let stored =
        s.rt.block_on(swr_storage::credentials::user_by_id(&s.database, before))
            .unwrap()
            .unwrap();
    assert_eq!(stored_params(stored.password_hash.expose()), Some(raised));
    let again =
        s.rt.block_on(stronger.sign_in("admin", pw(PASSWORD)))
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
fn changing_the_password_needs_the_current_one_and_ends_the_other_sessions() {
    let s = station(FAST);
    s.admin("admin");
    let here = s.sign_in("admin", PASSWORD).unwrap().token;
    let elsewhere = s.sign_in("admin", PASSWORD).unwrap().token;
    let change = |current: &str, new: &str| {
        s.rt.block_on(s.auth.change_password(&here, pw(current), pw(new)))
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
    change(PASSWORD, "a brand new password").unwrap();
    assert!(
        s.sign_in("admin", PASSWORD).is_err(),
        "the old password stops working"
    );
    assert!(s.sign_in("admin", "a brand new password").is_ok());
    assert!(s.rt.block_on(s.auth.session(&here)).unwrap().is_some());
    assert!(
        s.rt.block_on(s.auth.session(&elsewhere)).unwrap().is_none(),
        "the other sessions end"
    );
    let unknown = SessionToken::generate().unwrap();
    assert_eq!(
        s.rt.block_on(
            s.auth
                .change_password(&unknown, pw(PASSWORD), pw("another new password"))
        )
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
    let shutdown = s.database.shutdown(Duration::from_secs(5));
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
    let known: Duration = (0..3).map(|_| time("admin")).sum();
    let unknown: Duration = (0..3).map(|_| time("nobody")).sum();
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
