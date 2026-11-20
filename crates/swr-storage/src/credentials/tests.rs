// SPDX-License-Identifier: GPL-3.0-or-later

use std::time::{Duration, SystemTime};

use swr_core::{EventBus, Sensitive, ThreadManager};

use super::*;
use crate::db::{CREDENTIAL_FILE, DatabaseOptions, credential_file};

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

struct Store {
    database: Database,
    threads: ThreadManager,
    dir: tempfile::TempDir,
}

impl Drop for Store {
    fn drop(&mut self) {
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

fn open() -> Store {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_credentials(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions {
            read_connections: 1,
            ..DatabaseOptions::default()
        },
        &threads,
        EventBus::new(),
    );
    Store {
        database,
        threads,
        dir,
    }
}

fn user(name: &str, role: &str) -> NewUser {
    NewUser {
        name: name.to_owned(),
        name_key: name.to_ascii_lowercase(),
        role: role.to_owned(),
        enabled: true,
        password_hash: Sensitive::new("$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA".to_owned()),
        created_at: SystemTime::now(),
    }
}

fn token(n: u8) -> String {
    format!("{n:02x}").repeat(32)
}

#[test]
fn the_credential_store_is_a_separate_owner_only_file() {
    let store = open();
    let path = credential_file(&swr_config::Database::default(), store.dir.path());
    assert_eq!(path.file_name().unwrap(), CREDENTIAL_FILE);
    assert!(path.exists());
    assert_eq!(
        store.database.info().schema_version,
        Some(1),
        "own migration set"
    );
    let rt = runtime();
    let tables = rt.block_on(store.database.read(|s| s.tables())).unwrap();
    for table in ["sessions", "users"] {
        assert!(tables.iter().any(|t| t == table), "{table}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}

#[test]
fn users_are_created_found_listed_changed_and_removed() {
    let store = open();
    let rt = runtime();
    let db = &store.database;
    let id = rt
        .block_on(create_user(db, user("Admin", "admin")))
        .unwrap();
    assert_eq!(
        rt.block_on(create_user(db, user("ADMIN", "viewer")))
            .unwrap_err(),
        DbError::Constraint,
        "the name key is unique"
    );
    let found = rt.block_on(find_user(db, "admin")).unwrap().unwrap();
    assert_eq!((found.id, found.name.as_str()), (id, "Admin"));
    assert!(found.enabled);
    assert!(found.last_sign_in_at.is_none());
    assert!(
        !format!("{found:?}").contains("argon2"),
        "hash not in debug"
    );
    assert_eq!(rt.block_on(count_enabled_admins(db)).unwrap(), 1);

    rt.block_on(record_sign_in(db, id, SystemTime::now()))
        .unwrap();
    assert!(
        rt.block_on(user_by_id(db, id))
            .unwrap()
            .unwrap()
            .last_sign_in_at
            .is_some()
    );
    assert!(
        rt.block_on(set_password_hash(
            db,
            id,
            Sensitive::new("$x$new".to_owned())
        ))
        .unwrap()
    );
    assert_eq!(
        rt.block_on(find_user(db, "admin"))
            .unwrap()
            .unwrap()
            .password_hash
            .expose(),
        "$x$new"
    );
    assert!(rt.block_on(set_enabled(db, id, false)).unwrap());
    assert_eq!(rt.block_on(count_enabled_admins(db)).unwrap(), 0);
    rt.block_on(create_user(db, user("viewer1", "viewer")))
        .unwrap();
    let names: Vec<String> = rt
        .block_on(list_users(db))
        .unwrap()
        .into_iter()
        .map(|u| u.name)
        .collect();
    assert_eq!(names, ["Admin", "viewer1"]);
    assert!(rt.block_on(delete_user(db, id)).unwrap());
    assert!(!rt.block_on(delete_user(db, id)).unwrap());
    assert!(rt.block_on(find_user(db, "admin")).unwrap().is_none());
}

#[test]
fn invalid_texts_are_refused_before_the_store() {
    let store = open();
    let rt = runtime();
    let mut bad = user("x", "root");
    assert!(matches!(
        rt.block_on(create_user(&store.database, bad.clone())),
        Err(DbError::InvalidRequest(_))
    ));
    bad.role = "admin".into();
    bad.password_hash = Sensitive::new(String::new());
    assert!(matches!(
        rt.block_on(create_user(&store.database, bad)),
        Err(DbError::InvalidRequest(_))
    ));
    assert!(matches!(
        rt.block_on(create_session(
            &store.database,
            "abc".into(),
            1,
            SystemTime::now()
        )),
        Err(DbError::InvalidRequest(_))
    ));
    assert!(
        rt.block_on(session_user(&store.database, "ABC"))
            .unwrap()
            .is_none()
    );
}

#[test]
fn sessions_resolve_to_their_user_and_end() {
    let store = open();
    let rt = runtime();
    let db = &store.database;
    let id = rt
        .block_on(create_user(db, user("op", "operator")))
        .unwrap();
    for n in 1..=3 {
        rt.block_on(create_session(db, token(n), id, SystemTime::now()))
            .unwrap();
    }
    assert_eq!(
        rt.block_on(session_user(db, &token(1)))
            .unwrap()
            .unwrap()
            .id,
        id
    );
    assert!(rt.block_on(delete_session(db, &token(1))).unwrap());
    assert!(rt.block_on(session_user(db, &token(1))).unwrap().is_none());
    assert_eq!(
        rt.block_on(delete_sessions_of(db, id, Some(token(2))))
            .unwrap(),
        1
    );
    assert!(rt.block_on(session_user(db, &token(2))).unwrap().is_some());
    assert!(rt.block_on(set_enabled(db, id, false)).unwrap());
    assert_eq!(
        rt.block_on(count_sessions(db)).unwrap(),
        0,
        "disabling ends the sessions"
    );
}

#[test]
fn the_number_of_sessions_is_bounded_by_removing_the_oldest() {
    let store = open();
    let rt = runtime();
    let db = &store.database;
    let id = rt
        .block_on(create_user(db, user("op", "operator")))
        .unwrap();
    let start = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);
    rt.block_on(db.write(move |session| {
        transaction(session, |session| {
            for n in 0..i64::from(MAX_SESSIONS) {
                execute(
                    session,
                    "INSERT INTO sessions (token_hash, user_id, created_at, last_used_at) \
                     VALUES (?, ?, ?, ?)",
                    &[
                        DbValue::text(format!("{n:064x}")),
                        DbValue::Integer(id),
                        DbValue::Integer(n),
                        DbValue::Integer(n),
                    ],
                )?;
            }
            Ok(())
        })
    }))
    .unwrap();
    rt.block_on(create_session(db, token(0xee), id, start))
        .unwrap();
    assert_eq!(
        rt.block_on(count_sessions(db)).unwrap(),
        u64::from(MAX_SESSIONS)
    );
    assert!(
        rt.block_on(session_user(db, &format!("{:064x}", 0)))
            .unwrap()
            .is_none(),
        "the oldest went"
    );
    assert!(
        rt.block_on(session_user(db, &token(0xee)))
            .unwrap()
            .is_some()
    );
}
