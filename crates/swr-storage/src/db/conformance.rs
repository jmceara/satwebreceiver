// SPDX-License-Identifier: GPL-3.0-or-later

//! The backend-conformance suite (task 154): one set of behavioral checks of the portable data
//! model ([`super::contract`]) that every backend must pass. It runs here on SQLite; tasks 235 and
//! 236 run it against real PostgreSQL and MariaDB servers with [`run`] and their own [`schema`].
//!
//! Each rule works on a writer and a reader connection of a store that holds the two test tables
//! of [`schema`], emptied before the rule.

use std::time::UNIX_EPOCH;

use super::contract::{
    Backend, BackendKind, PAGE, Purpose, Session, execute, insert_many, like_prefix, page_params,
    query, transaction, upsert,
};
use super::error::DbError;
use super::value::{DbValue, micros_from_time, time_from_micros};

/// The test tables, in the dialect of each backend (the same columns and rules everywhere).
pub(crate) fn schema(kind: BackendKind) -> Option<&'static str> {
    match kind {
        BackendKind::Sqlite => Some(
            "CREATE TABLE conformance_items (\
                 id INTEGER NOT NULL PRIMARY KEY, \
                 name TEXT NOT NULL UNIQUE, \
                 note TEXT, \
                 at INTEGER NOT NULL, \
                 flag INTEGER NOT NULL, \
                 ratio REAL, \
                 data BLOB); \
             CREATE TABLE conformance_kv (k TEXT NOT NULL PRIMARY KEY, v TEXT NOT NULL);",
        ),
        BackendKind::Postgresql | BackendKind::Mariadb => None,
    }
}

/// A writer and a reader of one store.
type Pair = (Box<dyn Session>, Box<dyn Session>);

type Rule = fn(&mut dyn Session, &mut dyn Session) -> Result<(), String>;

/// Every rule, by name.
pub(crate) const RULES: &[(&str, Rule)] = &[
    ("values round-trip", values_round_trip),
    ("time in UTC microseconds", time_round_trip),
    ("non-portable values refused", non_portable_values_refused),
    (
        "text equality is case-sensitive",
        equality_is_case_sensitive,
    ),
    ("text sorts by code point", text_sorts_by_code_point),
    (
        "nullable columns sort with IS NULL first",
        nulls_sort_by_rule,
    ),
    (
        "LIKE is case-sensitive and escaped",
        like_is_case_sensitive_and_escaped,
    ),
    ("upsert inserts or updates", upsert_inserts_or_updates),
    ("pagination with LIMIT and OFFSET", pagination),
    ("bulk insert is all or nothing", bulk_insert_is_atomic),
    (
        "readers see only committed data",
        readers_see_only_committed_data,
    ),
    ("rollback undoes everything", rollback_undoes_everything),
    (
        "constraint violations are typed",
        constraint_violations_are_typed,
    ),
    ("identifiers are checked", identifiers_are_checked),
];

/// Runs every rule on a new store of `backend`; returns the failures (empty when it conforms).
pub(crate) fn run(backend: &dyn Backend) -> Vec<String> {
    let setup = || -> Result<Pair, String> {
        backend.prepare().map_err(|e| e.to_string())?;
        let mut writer = backend.connect(Purpose::Write).map_err(|e| e.to_string())?;
        let script = schema(backend.kind()).ok_or("no conformance schema for this backend")?;
        writer.execute_script(script).map_err(|e| e.to_string())?;
        let reader = backend.connect(Purpose::Read).map_err(|e| e.to_string())?;
        Ok((writer, reader))
    };
    let (mut writer, mut reader) = match setup() {
        Ok(pair) => pair,
        Err(error) => return vec![format!("setup: {error}")],
    };
    let mut failures = Vec::new();
    for (name, rule) in RULES {
        let cleared = execute(writer.as_mut(), "DELETE FROM conformance_items", &[])
            .and_then(|_| execute(writer.as_mut(), "DELETE FROM conformance_kv", &[]));
        if let Err(error) = cleared {
            failures.push(format!("{name}: cannot empty the tables: {error}"));
            continue;
        }
        if let Err(problem) = rule(writer.as_mut(), reader.as_mut()) {
            failures.push(format!("{name}: {problem}"));
        }
    }
    failures
}

const COLUMNS: [&str; 7] = ["id", "name", "note", "at", "flag", "ratio", "data"];

fn item(id: i64, name: &str) -> Vec<DbValue> {
    vec![
        DbValue::Integer(id),
        DbValue::text(name),
        DbValue::Null,
        DbValue::Integer(0),
        DbValue::from_bool(false),
        DbValue::Null,
        DbValue::Null,
    ]
}

fn fail(error: &DbError) -> String {
    format!("unexpected error {}", error.code())
}

fn insert(session: &mut dyn Session, rows: &[Vec<DbValue>]) -> Result<(), String> {
    transaction(session, |s| {
        insert_many(s, "conformance_items", &COLUMNS, rows)
    })
    .map(drop)
    .map_err(|e| fail(&e))
}

fn names(session: &mut dyn Session, sql: &str, params: &[DbValue]) -> Result<Vec<String>, String> {
    let rows = query(session, sql, params).map_err(|e| fail(&e))?;
    Ok(rows
        .rows
        .iter()
        .map(|r| {
            r.first()
                .and_then(DbValue::as_str)
                .unwrap_or_default()
                .to_owned()
        })
        .collect())
}

fn count(session: &mut dyn Session) -> Result<i64, String> {
    let rows =
        query(session, "SELECT count(*) FROM conformance_items", &[]).map_err(|e| fail(&e))?;
    rows.rows
        .first()
        .and_then(|r| r.first())
        .and_then(DbValue::as_i64)
        .ok_or_else(|| "no count".to_owned())
}

#[allow(clippy::needless_pass_by_value)] // called with temporaries
fn expect<T: PartialEq + std::fmt::Debug>(found: T, expected: T) -> Result<(), String> {
    if found == expected {
        Ok(())
    } else {
        Err(format!("found {found:?}, expected {expected:?}"))
    }
}

fn values_round_trip(w: &mut dyn Session, r: &mut dyn Session) -> Result<(), String> {
    let rows = [
        vec![
            DbValue::Integer(i64::MIN),
            DbValue::text("é ç ü \u{1F6F0} 日本"),
            DbValue::text("{\"json\": [1, 2]}"),
            DbValue::Integer(i64::MAX),
            DbValue::from_bool(true),
            DbValue::Real(-1.5e-300),
            DbValue::Blob((0..=255).collect()),
        ],
        vec![
            DbValue::Integer(i64::MAX),
            DbValue::text(""),
            DbValue::Null,
            DbValue::Integer(0),
            DbValue::from_bool(false),
            DbValue::Real(1.0),
            DbValue::Blob(Vec::new()),
        ],
    ];
    insert(w, &rows)?;
    let read = query(
        r,
        "SELECT id, name, note, at, flag, ratio, data FROM conformance_items ORDER BY id",
        &[],
    )
    .map_err(|e| fail(&e))?;
    expect(read.columns, COLUMNS.map(str::to_owned).to_vec())?;
    expect(read.rows, rows.to_vec())
}

fn time_round_trip(w: &mut dyn Session, r: &mut dyn Session) -> Result<(), String> {
    let times = [-86_400_000_000_i64, 0, 1, 1_731_667_200_123_456];
    let rows: Vec<Vec<DbValue>> = times
        .iter()
        .enumerate()
        .map(|(i, at)| {
            let mut row = item(i64::try_from(i).unwrap_or(0), &format!("t{i}"));
            row[3] = DbValue::from_time(time_from_micros(*at));
            row
        })
        .collect();
    insert(w, &rows)?;
    let read =
        query(r, "SELECT at FROM conformance_items ORDER BY at", &[]).map_err(|e| fail(&e))?;
    let found: Vec<i64> = read.rows.iter().filter_map(|row| row[0].as_i64()).collect();
    expect(found, times.to_vec())?;
    expect(micros_from_time(UNIX_EPOCH), 0)
}

fn non_portable_values_refused(w: &mut dyn Session, _: &mut dyn Session) -> Result<(), String> {
    let mut nan = item(1, "nan");
    nan[5] = DbValue::Real(f64::NAN);
    let mut nul = item(2, "a\0b");
    nul[2] = DbValue::Null;
    for row in [nan, nul] {
        match transaction(w, |s| {
            insert_many(s, "conformance_items", &COLUMNS, std::slice::from_ref(&row))
        }) {
            Err(DbError::InvalidRequest(_)) => {}
            other => return Err(format!("accepted a non-portable value: {other:?}")),
        }
    }
    expect(count(w)?, 0)
}

fn equality_is_case_sensitive(w: &mut dyn Session, r: &mut dyn Session) -> Result<(), String> {
    insert(w, &[item(1, "Alpha"), item(2, "alpha"), item(3, "ALPHA")])?;
    let found = names(
        r,
        "SELECT name FROM conformance_items WHERE name = ?",
        &[DbValue::text("alpha")],
    )?;
    expect(found, vec!["alpha".to_owned()])
}

fn text_sorts_by_code_point(w: &mut dyn Session, r: &mut dyn Session) -> Result<(), String> {
    let mut words = ["b", "B", "a", "é", "Z", "_", "aa", "a b", "\u{1F6F0}", "1"];
    let rows: Vec<Vec<DbValue>> = words
        .iter()
        .enumerate()
        .map(|(i, w)| item(i64::try_from(i).unwrap_or(0), w))
        .collect();
    insert(w, &rows)?;
    let found = names(r, "SELECT name FROM conformance_items ORDER BY name", &[])?;
    words.sort_unstable();
    expect(found, words.map(str::to_owned).to_vec())
}

fn nulls_sort_by_rule(w: &mut dyn Session, r: &mut dyn Session) -> Result<(), String> {
    let notes = [Some("b"), None, Some("a"), None, Some("c")];
    let rows: Vec<Vec<DbValue>> = notes
        .iter()
        .enumerate()
        .map(|(i, note)| {
            let mut row = item(i64::try_from(i).unwrap_or(0), &format!("n{i}"));
            row[2] = note.map_or(DbValue::Null, DbValue::text);
            row
        })
        .collect();
    insert(w, &rows)?;
    let read = query(
        r,
        "SELECT note FROM conformance_items ORDER BY (note IS NULL), note, id",
        &[],
    )
    .map_err(|e| fail(&e))?;
    let found: Vec<Option<String>> = read
        .rows
        .iter()
        .map(|row| row[0].as_str().map(str::to_owned))
        .collect();
    expect(
        found,
        vec![
            Some("a".into()),
            Some("b".into()),
            Some("c".into()),
            None,
            None,
        ],
    )
}

fn like_is_case_sensitive_and_escaped(
    w: &mut dyn Session,
    r: &mut dyn Session,
) -> Result<(), String> {
    insert(
        w,
        &[
            item(1, "ab%c"),
            item(2, "abXc"),
            item(3, "AB%c"),
            item(4, "ab!x"),
            item(5, "ab_c"),
        ],
    )?;
    let sql = "SELECT name FROM conformance_items WHERE name LIKE ? ESCAPE '!' ORDER BY name";
    expect(
        names(r, sql, &[DbValue::Text(like_prefix("ab%"))])?,
        vec!["ab%c".to_owned()],
    )?;
    expect(
        names(r, sql, &[DbValue::Text(like_prefix("ab!"))])?,
        vec!["ab!x".to_owned()],
    )?;
    expect(
        names(r, sql, &[DbValue::Text(like_prefix("ab_"))])?,
        vec!["ab_c".to_owned()],
    )?;
    expect(
        names(r, sql, &[DbValue::Text(like_prefix("AB"))])?,
        vec!["AB%c".to_owned()],
    )
}

fn upsert_inserts_or_updates(w: &mut dyn Session, r: &mut dyn Session) -> Result<(), String> {
    let row = |k: &str, v: &str| vec![DbValue::text(k), DbValue::text(v)];
    transaction(w, |s| {
        upsert(
            s,
            "conformance_kv",
            &["k", "v"],
            &["k"],
            &[row("a", "1"), row("b", "2")],
        )?;
        upsert(
            s,
            "conformance_kv",
            &["k", "v"],
            &["k"],
            &[row("a", "3"), row("c", "4")],
        )
    })
    .map_err(|e| fail(&e))?;
    let read = query(r, "SELECT k, v FROM conformance_kv ORDER BY k", &[]).map_err(|e| fail(&e))?;
    expect(read.rows, vec![row("a", "3"), row("b", "2"), row("c", "4")])
}

fn pagination(w: &mut dyn Session, r: &mut dyn Session) -> Result<(), String> {
    let rows: Vec<Vec<DbValue>> = (1..=25).map(|i| item(i, &format!("p{i:02}"))).collect();
    insert(w, &rows)?;
    let sql = format!("SELECT id FROM conformance_items ORDER BY id{PAGE}");
    let read = query(r, &sql, &page_params(10, 20)).map_err(|e| fail(&e))?;
    let ids: Vec<i64> = read.rows.iter().filter_map(|row| row[0].as_i64()).collect();
    expect(ids, (21..=25).collect())?;
    let read = query(r, &sql, &page_params(10, 30)).map_err(|e| fail(&e))?;
    expect(read.rows.len(), 0)
}

fn bulk_insert_is_atomic(w: &mut dyn Session, r: &mut dyn Session) -> Result<(), String> {
    let rows = [item(1, "x"), item(2, "y"), item(3, "x")];
    match transaction(w, |s| insert_many(s, "conformance_items", &COLUMNS, &rows)) {
        Err(DbError::Constraint) => {}
        other => return Err(format!("a duplicate in the batch gave {other:?}")),
    }
    expect(count(r)?, 0)
}

fn readers_see_only_committed_data(w: &mut dyn Session, r: &mut dyn Session) -> Result<(), String> {
    insert(w, &[item(1, "committed")])?;
    w.begin().map_err(|e| fail(&e))?;
    let pending = insert_many(w, "conformance_items", &COLUMNS, &[item(2, "pending")]);
    let before = count(r);
    let committed = w.commit();
    pending.map_err(|e| fail(&e))?;
    committed.map_err(|e| fail(&e))?;
    expect(before?, 1)?;
    expect(count(r)?, 2)
}

fn rollback_undoes_everything(w: &mut dyn Session, r: &mut dyn Session) -> Result<(), String> {
    let result: Result<(), DbError> = transaction(w, |s| {
        insert_many(s, "conformance_items", &COLUMNS, &[item(1, "gone")])?;
        upsert(
            s,
            "conformance_kv",
            &["k", "v"],
            &["k"],
            &[vec![DbValue::text("k"), DbValue::text("v")]],
        )?;
        Err(DbError::Failed)
    });
    expect(result, Err(DbError::Failed))?;
    expect(count(r)?, 0)?;
    expect(
        query(r, "SELECT k FROM conformance_kv", &[])
            .map_err(|e| fail(&e))?
            .rows
            .len(),
        0,
    )
}

fn constraint_violations_are_typed(w: &mut dyn Session, _: &mut dyn Session) -> Result<(), String> {
    insert(w, &[item(1, "one")])?;
    let duplicate_key = execute(
        w,
        "INSERT INTO conformance_items (id, name, at, flag) VALUES (?, ?, 0, 0)",
        &[DbValue::Integer(1), DbValue::text("two")],
    );
    expect(duplicate_key, Err(DbError::Constraint))?;
    let missing = execute(
        w,
        "INSERT INTO conformance_items (id, name, at, flag) VALUES (?, ?, 0, 0)",
        &[DbValue::Integer(9), DbValue::Null],
    );
    expect(missing, Err(DbError::Constraint))
}

fn identifiers_are_checked(w: &mut dyn Session, _: &mut dyn Session) -> Result<(), String> {
    let bad = upsert(w, "conformance_kv; drop", &["k"], &["k"], &[]);
    expect(bad, Err(DbError::InvalidRequest("identifier")))?;
    let keys = upsert(w, "conformance_kv", &["k", "v"], &["x"], &[]);
    expect(keys, Err(DbError::InvalidRequest("upsert keys")))
}
