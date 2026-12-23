// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::Arc;
use std::time::Duration;

use swr_core::{EventBus, ThreadManager};

use super::*;
use crate::credentials::{NewSession, NewUser, create_session, create_user, delete_user};
use crate::db::backends::SqliteBackend;
use crate::db::migrations::CREDENTIAL_MIGRATIONS;
use crate::db::{CREDENTIAL_FILE, DatabaseOptions};

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
}

fn options() -> DatabaseOptions {
    DatabaseOptions {
        read_connections: 1,
        ..DatabaseOptions::default()
    }
}

struct Store {
    database: Database,
    threads: ThreadManager,
}

impl Store {
    fn open(dir: &std::path::Path, migrations: &[crate::db::migrations::Migration]) -> Self {
        let threads = ThreadManager::new();
        let database = Database::open_with(
            Arc::new(SqliteBackend::new(dir.join(CREDENTIAL_FILE))),
            options(),
            migrations,
            &threads,
            EventBus::new(),
        );
        Self { database, threads }
    }

    fn close(self) {
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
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

fn now() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000_000)
}

fn hash(n: u8) -> String {
    format!("{n:02x}").repeat(32)
}

fn token(n: u8, user_id: i64, days: u64) -> NewApiToken {
    NewApiToken {
        token_hash: Sensitive::new(hash(n)),
        user_id,
        name: format!("token {n}"),
        prefix: format!("{n:02x}").repeat(4),
        scopes: "status:read,products:read".to_owned(),
        created_at: now(),
        expires_at: now() + Duration::from_secs(days * 86_400),
    }
}

fn created(outcome: CreateApiToken) -> i64 {
    match outcome {
        CreateApiToken::Created(id) => id,
        other => panic!("{other:?}"),
    }
}

#[test]
fn tokens_are_stored_listed_touched_revoked_and_purged() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), CREDENTIAL_MIGRATIONS);
    let rt = runtime();
    let db = &store.database;
    let owner = rt
        .block_on(create_user(db, user("Admin", "admin")))
        .unwrap();
    let one = created(
        rt.block_on(create_api_token(db, token(1, owner, 90), 10, 50, now()))
            .unwrap(),
    );
    let two = created(
        rt.block_on(create_api_token(db, token(2, owner, 1), 10, 50, now()))
            .unwrap(),
    );
    assert_ne!(one, two);

    let list = rt.block_on(list_api_tokens(db, Some(owner))).unwrap();
    assert_eq!(list.iter().map(|t| t.id).collect::<Vec<_>>(), [two, one]);
    assert_eq!(list[1].owner_name, "Admin");
    assert_eq!(list[1].prefix, "01010101");
    assert_eq!(list[1].scopes, "status:read,products:read");
    assert!(list[1].last_used_at.is_none() && list[1].revoked_at.is_none());
    assert!(
        rt.block_on(list_api_tokens(db, Some(owner + 1)))
            .unwrap()
            .is_empty()
    );

    rt.block_on(touch_api_token(
        db,
        one,
        now() + Duration::from_secs(5),
        "192.0.2.9",
    ))
    .unwrap();
    let record = rt.block_on(api_token_by_id(db, one)).unwrap().unwrap();
    assert_eq!(record.last_used_at, Some(now() + Duration::from_secs(5)));
    assert_eq!(record.last_used_address.as_deref(), Some("192.0.2.9"));
    assert_eq!(
        rt.block_on(touch_api_token(db, one, now(), &"x".repeat(65))),
        Err(DbError::InvalidRequest("client address"))
    );

    let loaded = rt.block_on(load_live_api_tokens(db)).unwrap();
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].token_hash.expose(), &hash(1));
    assert_eq!(loaded[0].role, "admin");
    assert!(loaded[0].owner_enabled);

    let at = now() + Duration::from_secs(10);
    assert_eq!(
        rt.block_on(revoke_api_tokens(db, vec![one, 999], at, "revoked"))
            .unwrap(),
        vec![(one, owner)]
    );
    assert!(
        rt.block_on(revoke_api_tokens(db, vec![one], at, "revoked"))
            .unwrap()
            .is_empty(),
        "an ended token is not revoked twice"
    );
    assert_eq!(
        rt.block_on(revoke_api_tokens(db, vec![two], at, "Bad cause")),
        Err(DbError::InvalidRequest("cause"))
    );
    let record = rt.block_on(api_token_by_id(db, one)).unwrap().unwrap();
    assert_eq!(record.revoked_at, Some(at));
    assert_eq!(record.revoke_cause.as_deref(), Some("revoked"));
    assert_eq!(rt.block_on(load_live_api_tokens(db)).unwrap().len(), 1);
    assert_eq!(
        rt.block_on(touch_api_token(db, one, at, "192.0.2.10")),
        Ok(()),
        "a touch of an ended token changes nothing"
    );
    let record = rt.block_on(api_token_by_id(db, one)).unwrap().unwrap();
    assert_eq!(record.last_used_address.as_deref(), Some("192.0.2.9"));

    // Nothing is older than the cut-off yet; then the revoked row and the expired one go.
    assert_eq!(rt.block_on(purge_api_tokens(db, now())).unwrap(), 0);
    let later = now() + Duration::from_hours(40 * 24);
    assert_eq!(rt.block_on(purge_api_tokens(db, later)).unwrap(), 2);
    assert_eq!(rt.block_on(count_api_tokens(db)).unwrap(), 0);
    store.close();
}

#[test]
fn the_limits_count_only_live_tokens_and_refuse_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), CREDENTIAL_MIGRATIONS);
    let rt = runtime();
    let db = &store.database;
    let a = rt.block_on(create_user(db, user("a", "admin"))).unwrap();
    let b = rt.block_on(create_user(db, user("b", "admin"))).unwrap();
    for n in 1..=2 {
        created(
            rt.block_on(create_api_token(db, token(n, a, 30), 2, 3, now()))
                .unwrap(),
        );
    }
    assert_eq!(
        rt.block_on(create_api_token(db, token(3, a, 30), 2, 3, now()))
            .unwrap(),
        CreateApiToken::UserLimit
    );
    let live_b = created(
        rt.block_on(create_api_token(db, token(4, b, 30), 2, 3, now()))
            .unwrap(),
    );
    assert_eq!(
        rt.block_on(create_api_token(db, token(5, b, 30), 2, 3, now()))
            .unwrap(),
        CreateApiToken::TotalLimit
    );
    assert_eq!(
        rt.block_on(count_api_tokens(db)).unwrap(),
        3,
        "a refusal writes nothing"
    );
    // A revoked token and an expired one do not count.
    rt.block_on(revoke_api_tokens(db, vec![live_b], now(), "revoked"))
        .unwrap();
    let after_expiry = now() + Duration::from_hours(31 * 24);
    created(
        rt.block_on(create_api_token(db, token(6, a, 400), 2, 3, after_expiry))
            .unwrap(),
    );
    created(
        rt.block_on(create_api_token(db, token(7, a, 400), 2, 3, after_expiry))
            .unwrap(),
    );
    assert_eq!(
        rt.block_on(create_api_token(db, token(9, a, 400), 2, 3, after_expiry))
            .unwrap(),
        CreateApiToken::UserLimit,
        "the two of the first month expired: two live now"
    );
    for bad in [
        NewApiToken {
            token_hash: Sensitive::new("abc".into()),
            ..token(8, a, 1)
        },
        NewApiToken {
            name: String::new(),
            ..token(8, a, 1)
        },
        NewApiToken {
            prefix: "zz".into(),
            ..token(8, a, 1)
        },
        NewApiToken {
            scopes: String::new(),
            ..token(8, a, 1)
        },
        NewApiToken {
            expires_at: now(),
            ..token(8, a, 1)
        },
    ] {
        assert_eq!(
            rt.block_on(create_api_token(db, bad, 2, 3, now())),
            Err(DbError::InvalidRequest("api token"))
        );
    }
    store.close();
}

#[test]
fn removing_the_owner_removes_its_tokens_and_the_hash_is_unique() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), CREDENTIAL_MIGRATIONS);
    let rt = runtime();
    let db = &store.database;
    let a = rt.block_on(create_user(db, user("a", "admin"))).unwrap();
    let b = rt.block_on(create_user(db, user("b", "admin"))).unwrap();
    created(
        rt.block_on(create_api_token(db, token(1, a, 30), 10, 50, now()))
            .unwrap(),
    );
    created(
        rt.block_on(create_api_token(db, token(2, b, 30), 10, 50, now()))
            .unwrap(),
    );
    assert_eq!(
        rt.block_on(create_api_token(db, token(1, b, 30), 10, 50, now())),
        Err(DbError::Constraint)
    );
    let ids = rt
        .block_on(revoke_api_tokens_of(db, b, now(), "user_disabled"))
        .unwrap();
    assert_eq!(ids.len(), 1);
    assert!(
        rt.block_on(revoke_api_tokens_of(db, b, now(), "user_disabled"))
            .unwrap()
            .is_empty()
    );
    assert!(rt.block_on(delete_user(db, a)).unwrap());
    let rest = rt.block_on(list_api_tokens(db, None)).unwrap();
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0].user_id, b);
    store.close();
}

#[test]
fn the_table_holds_no_more_rows_than_its_bound_and_drops_ended_ones_first() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path(), CREDENTIAL_MIGRATIONS);
    let rt = runtime();
    let db = &store.database;
    let owner = rt.block_on(create_user(db, user("a", "admin"))).unwrap();
    // Fill the table with revoked rows through a small number of live ones.
    let mut revoked = Vec::new();
    for n in 0..MAX_API_TOKEN_ROWS {
        let mut new = token(1, owner, 30);
        new.token_hash = Sensitive::new(format!("{n:064x}"));
        let id = created(rt.block_on(create_api_token(db, new, 5, 5, now())).unwrap());
        rt.block_on(revoke_api_tokens(
            db,
            vec![id],
            now() + Duration::from_secs(u64::from(n)),
            "revoked",
        ))
        .unwrap();
        revoked.push(id);
    }
    assert_eq!(
        rt.block_on(count_api_tokens(db)).unwrap(),
        u64::from(MAX_API_TOKEN_ROWS)
    );
    created(
        rt.block_on(create_api_token(db, token(2, owner, 30), 5, 5, now()))
            .unwrap(),
    );
    assert_eq!(
        rt.block_on(count_api_tokens(db)).unwrap(),
        u64::from(MAX_API_TOKEN_ROWS)
    );
    assert!(
        rt.block_on(api_token_by_id(db, revoked[0]))
            .unwrap()
            .is_none(),
        "the oldest ended row went"
    );
    store.close();
}

/// The store of the previous version (migration 4) keeps its users and sessions when the table
/// of tokens is added, and the new table starts empty.
#[test]
fn the_previous_credential_store_keeps_its_users_and_sessions() {
    let dir = tempfile::tempdir().unwrap();
    let rt = runtime();
    let old = Store::open(dir.path(), &CREDENTIAL_MIGRATIONS[..4]);
    assert_eq!(old.database.info().schema_version, Some(4));
    let owner = rt
        .block_on(create_user(&old.database, user("Admin", "admin")))
        .unwrap();
    rt.block_on(create_session(
        &old.database,
        NewSession {
            token_hash: Sensitive::new(hash(9)),
            user_id: owner,
            created_at: now(),
            client_address: "192.0.2.7".into(),
            user_agent: "agent".into(),
        },
        4,
    ))
    .unwrap();
    old.close();

    let store = Store::open(dir.path(), CREDENTIAL_MIGRATIONS);
    assert_eq!(store.database.info().schema_version, Some(5));
    let db = &store.database;
    assert_eq!(
        rt.block_on(crate::credentials::count_sessions(db)).unwrap(),
        1
    );
    assert!(
        rt.block_on(crate::credentials::find_user(db, "admin"))
            .unwrap()
            .is_some()
    );
    assert!(
        rt.block_on(crate::credentials::session_by_token_hash(db, &hash(9)))
            .unwrap()
            .is_some()
    );
    assert_eq!(rt.block_on(count_api_tokens(db)).unwrap(), 0);
    created(
        rt.block_on(create_api_token(db, token(1, owner, 30), 10, 50, now()))
            .unwrap(),
    );
    store.close();
}
