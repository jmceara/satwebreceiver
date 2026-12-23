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
        must_change_password: false,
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
        Some(5),
        "own migration set"
    );
    let rt = runtime();
    let tables = rt.block_on(store.database.read(|s| s.tables())).unwrap();
    for table in ["api_tokens", "secrets", "sessions", "users"] {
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

fn new_session(n: u8, user_id: i64, at: SystemTime) -> NewSession {
    NewSession {
        token_hash: Sensitive::new(token(n)),
        user_id,
        created_at: at,
        client_address: "192.0.2.7".to_owned(),
        user_agent: "Firefox 140 on Linux".to_owned(),
    }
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
    let mut session = new_session(1, 1, SystemTime::now());
    session.token_hash = Sensitive::new("abc".into());
    assert!(matches!(
        rt.block_on(create_session(&store.database, session, 4)),
        Err(DbError::InvalidRequest(_))
    ));
    let mut session = new_session(1, 1, SystemTime::now());
    session.user_agent = "a".repeat(MAX_USER_AGENT_BYTES + 1);
    assert!(matches!(
        rt.block_on(create_session(&store.database, session, 4)),
        Err(DbError::InvalidRequest(_))
    ));
    assert!(matches!(
        rt.block_on(create_session(
            &store.database,
            new_session(1, 1, SystemTime::now()),
            0
        )),
        Err(DbError::InvalidRequest(_))
    ));
    assert!(matches!(
        rt.block_on(revoke_sessions(
            &store.database,
            vec![1],
            SystemTime::now(),
            "Bad Cause"
        )),
        Err(DbError::InvalidRequest(_))
    ));
    assert!(
        rt.block_on(session_by_token_hash(&store.database, "ABC"))
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        rt.block_on(set_role(&store.database, 1, "root")),
        Err(DbError::InvalidRequest(_))
    ));
}

#[test]
fn sessions_resolve_to_their_user_are_revoked_and_purged() {
    let store = open();
    let rt = runtime();
    let db = &store.database;
    let id = rt
        .block_on(create_user(db, user("op", "operator")))
        .unwrap();
    let start = SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000_000);
    let mut ids = Vec::new();
    for n in 1..=3 {
        let at = start + Duration::from_secs(u64::from(n));
        let created = rt
            .block_on(create_session(db, new_session(n, id, at), 8))
            .unwrap();
        assert!(created.revoked.is_empty() && created.removed.is_empty());
        ids.push(created.id);
    }
    assert!(ids.windows(2).all(|w| w[0] < w[1]), "identifiers grow");
    let (session, owner) = rt
        .block_on(session_by_token_hash(db, &token(1)))
        .unwrap()
        .unwrap();
    assert_eq!(owner.id, id);
    assert_eq!(session.id, ids[0]);
    assert_eq!(session.client_address, "192.0.2.7");
    assert_eq!(session.user_agent, "Firefox 140 on Linux");
    assert_eq!(session.created_at, start + Duration::from_secs(1));
    assert_eq!(session.revoked_at, None);

    let later = start + Duration::from_secs(100);
    rt.block_on(touch_session(db, ids[0], later)).unwrap();
    let (session, _) = rt
        .block_on(session_by_token_hash(db, &token(1)))
        .unwrap()
        .unwrap();
    assert_eq!(session.last_used_at, later);

    assert_eq!(
        rt.block_on(revoke_sessions(db, vec![ids[0], 999], later, "sign_out"))
            .unwrap(),
        vec![ids[0]]
    );
    assert!(
        rt.block_on(revoke_sessions(db, vec![ids[0]], later, "sign_out"))
            .unwrap()
            .is_empty(),
        "a revoked session is not revoked again"
    );
    let (session, _) = rt
        .block_on(session_by_token_hash(db, &token(1)))
        .unwrap()
        .unwrap();
    assert_eq!(session.revoked_at, Some(later));
    assert_eq!(session.revoke_cause.as_deref(), Some("sign_out"));

    assert_eq!(
        rt.block_on(revoke_sessions_of(
            db,
            id,
            Some(ids[2]),
            later,
            "password_changed"
        ))
        .unwrap(),
        vec![ids[1]]
    );
    let listed = rt.block_on(list_sessions(db, Some(id))).unwrap();
    assert_eq!(
        listed.iter().map(|s| s.id).collect::<Vec<_>>(),
        vec![ids[2], ids[1], ids[0]],
        "newest first"
    );
    assert_eq!(rt.block_on(list_sessions(db, None)).unwrap().len(), 3);
    assert_eq!(rt.block_on(purge_sessions(db)).unwrap(), 2);
    assert_eq!(rt.block_on(count_sessions(db)).unwrap(), 1);
    assert!(
        rt.block_on(session_by_token_hash(db, &token(1)))
            .unwrap()
            .is_none()
    );

    assert!(rt.block_on(set_role(db, id, "viewer")).unwrap());
    assert_eq!(
        rt.block_on(user_by_id(db, id)).unwrap().unwrap().role,
        "viewer"
    );
    assert!(!rt.block_on(set_role(db, 999, "viewer")).unwrap());
    assert!(rt.block_on(set_enabled(db, id, false)).unwrap());
    assert_eq!(
        rt.block_on(count_sessions(db)).unwrap(),
        1,
        "the service, not the store, ends the sessions of a disabled user"
    );
    assert!(rt.block_on(delete_user(db, id)).unwrap());
    assert_eq!(rt.block_on(count_sessions(db)).unwrap(), 0);
}

#[test]
fn the_sessions_of_a_user_are_bounded_by_revoking_the_oldest() {
    let store = open();
    let rt = runtime();
    let db = &store.database;
    let id = rt
        .block_on(create_user(db, user("op", "operator")))
        .unwrap();
    let start = SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000_000);
    let mut ids = Vec::new();
    for n in 1..=3 {
        let at = start + Duration::from_secs(u64::from(n));
        ids.push(
            rt.block_on(create_session(db, new_session(n, id, at), 3))
                .unwrap()
                .id,
        );
    }
    let created = rt
        .block_on(create_session(
            db,
            new_session(4, id, start + Duration::from_secs(9)),
            3,
        ))
        .unwrap();
    assert_eq!(created.revoked, vec![ids[0]], "the oldest live session");
    let (session, _) = rt
        .block_on(session_by_token_hash(db, &token(1)))
        .unwrap()
        .unwrap();
    assert_eq!(session.revoke_cause.as_deref(), Some("limit"));
}

#[test]
fn the_number_of_sessions_is_bounded_by_removing_revoked_then_oldest() {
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
                    "INSERT INTO sessions (token_hash, user_id, created_at, last_used_at, \
                     client_address, user_agent, revoked_at) VALUES (?, ?, ?, ?, '', '', ?)",
                    &[
                        DbValue::text(format!("{n:064x}")),
                        DbValue::Integer(id),
                        DbValue::Integer(n),
                        DbValue::Integer(n),
                        // One revoked row, in the middle.
                        if n == 500 {
                            DbValue::Integer(n)
                        } else {
                            DbValue::Null
                        },
                    ],
                )?;
            }
            Ok(())
        })
    }))
    .unwrap();
    let created = rt
        .block_on(create_session(db, new_session(0xee, id, start), u32::MAX))
        .unwrap();
    assert!(created.removed.is_empty(), "the revoked row went first");
    assert!(
        rt.block_on(session_by_token_hash(db, &format!("{:064x}", 500)))
            .unwrap()
            .is_none()
    );
    let created = rt
        .block_on(create_session(db, new_session(0xef, id, start), u32::MAX))
        .unwrap();
    assert_eq!(created.removed.len(), 1, "then the oldest live one");
    assert_eq!(created.removed[0].1, id);
    assert_eq!(
        rt.block_on(count_sessions(db)).unwrap(),
        u64::from(MAX_SESSIONS)
    );
    assert!(
        rt.block_on(session_by_token_hash(db, &format!("{:064x}", 0)))
            .unwrap()
            .is_none(),
        "the oldest went"
    );
    assert!(
        rt.block_on(session_by_token_hash(db, &token(0xef)))
            .unwrap()
            .is_some()
    );
}

#[test]
fn a_reset_sets_the_change_flag_and_a_re_hash_keeps_it() {
    let store = open();
    let rt = runtime();
    let id = rt
        .block_on(create_user(&store.database, user("someone", "viewer")))
        .unwrap();
    let flag = |store: &Store| {
        rt.block_on(user_by_id(&store.database, id))
            .unwrap()
            .unwrap()
            .must_change_password
    };
    assert!(!flag(&store));
    let hash = || Sensitive::new("$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$bmV3".to_owned());
    assert!(
        rt.block_on(set_password(&store.database, id, hash(), true))
            .unwrap()
    );
    assert!(flag(&store));
    assert!(
        rt.block_on(set_password_hash(&store.database, id, hash()))
            .unwrap()
    );
    assert!(flag(&store), "a re-hash keeps the flag");
    assert!(
        rt.block_on(set_password(&store.database, id, hash(), false))
            .unwrap()
    );
    assert!(!flag(&store));
    assert!(
        !rt.block_on(set_password(&store.database, id + 99, hash(), false))
            .unwrap()
    );
}

/// Task 318: a secret is replaced, read back, removed, and never in a debug text.
#[test]
fn a_secret_is_stored_replaced_and_removed() {
    use crate::secrets;
    let store = open();
    let db = &store.database;
    let value = |text: &str| Sensitive::new(text.to_owned());
    let set =
        |name: &str, text: &str| secrets::set_blocking(db, name, value(text), SystemTime::now());
    assert!(
        secrets::get_blocking(db, "alerts.webhook")
            .unwrap()
            .is_none()
    );
    assert!(!secrets::is_set_blocking(db, "alerts.webhook").unwrap());
    set("alerts.webhook", "first").unwrap();
    set("alerts.webhook", "second").unwrap();
    set("alerts.other", "third").unwrap();
    let read = secrets::get_blocking(db, "alerts.webhook")
        .unwrap()
        .unwrap();
    assert_eq!(read.expose(), "second");
    assert!(!format!("{read:?}").contains("second"));
    assert!(secrets::is_set_blocking(db, "alerts.webhook").unwrap());
    assert!(secrets::remove_blocking(db, "alerts.webhook").unwrap());
    assert!(!secrets::remove_blocking(db, "alerts.webhook").unwrap());
    assert!(secrets::is_set_blocking(db, "alerts.other").unwrap());
    for (name, text) in [("", "x"), ("a", "")] {
        assert_eq!(set(name, text), Err(DbError::InvalidRequest("secret")));
    }
    let long = "x".repeat(secrets::MAX_SECRET_BYTES + 1);
    assert_eq!(set("a", &long), Err(DbError::InvalidRequest("secret")));
}
