// SPDX-License-Identifier: GPL-3.0-or-later

//! The saved filters of the text search (task 378; migration 24, table `text_search_filters`):
//! what a user saved under a name for one source. Every operation is scoped by the owner, so a
//! user reaches only their own rows (another owner's row is "not found", never "forbidden"). The
//! definition is JSON text that the API validated against the fields catalogue; this module only
//! bounds its size and the number of rows of an owner. Writes run on the writer thread in one
//! transaction, so the limit and the unique name cannot be raced.

use std::time::SystemTime;

use crate::db::contract::{execute, query, transaction};
use crate::db::value::{micros_from_time, time_from_micros};
use crate::db::{Database, DbError, DbValue};

/// Most saved filters of one owner.
pub const MAX_FILTERS_PER_OWNER: u64 = 50;
/// Largest definition, in octets.
pub const MAX_DEFINITION_BYTES: usize = 64 * 1024;
/// Longest name, in characters.
pub const MAX_NAME_CHARS: usize = 80;

/// One saved filter.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedFilter {
    /// The identifier.
    pub id: i64,
    /// The name, unique for the owner.
    pub name: String,
    /// The source key (`bulletins` or `dcs`).
    pub source: String,
    /// The definition, JSON text.
    pub definition: String,
    /// When it was created.
    pub created_at: SystemTime,
    /// When it was last replaced.
    pub updated_at: SystemTime,
}

/// What a write did.
#[derive(Clone, Debug, PartialEq)]
pub enum Saved {
    /// The filter as stored.
    Stored(SavedFilter),
    /// The owner already has a filter with this name.
    NameTaken,
    /// The owner has [`MAX_FILTERS_PER_OWNER`] filters already.
    LimitReached,
    /// The owner has no filter with this identifier.
    NotFound,
}

const COLUMNS: &str = "id, name, source, definition, created_at, updated_at";

fn filter_of(row: &[DbValue]) -> Option<SavedFilter> {
    let text = |i: usize| match row.get(i) {
        Some(DbValue::Text(t)) => Some(t.clone()),
        _ => None,
    };
    let int = |i: usize| match row.get(i) {
        Some(DbValue::Integer(v)) => Some(*v),
        _ => None,
    };
    Some(SavedFilter {
        id: int(0)?,
        name: text(1)?,
        source: text(2)?,
        definition: text(3)?,
        created_at: time_from_micros(int(4)?),
        updated_at: time_from_micros(int(5)?),
    })
}

fn check(name: &str, definition: &str) -> Result<(), DbError> {
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || definition.len() > MAX_DEFINITION_BYTES
    {
        return Err(DbError::InvalidRequest("saved filter"));
    }
    Ok(())
}

/// The filters of `owner`, by name.
///
/// # Errors
///
/// The database error.
pub async fn list(database: &Database, owner: i64) -> Result<Vec<SavedFilter>, DbError> {
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!(
                    "SELECT {COLUMNS} FROM text_search_filters WHERE owner = ? \
                     ORDER BY name COLLATE NOCASE, id"
                ),
                &[DbValue::Integer(owner)],
            )?;
            Ok(rows.rows.iter().filter_map(|r| filter_of(r)).collect())
        })
        .await
}

/// One filter of `owner`.
///
/// # Errors
///
/// The database error.
pub async fn get(database: &Database, owner: i64, id: i64) -> Result<Option<SavedFilter>, DbError> {
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!("SELECT {COLUMNS} FROM text_search_filters WHERE owner = ? AND id = ?"),
                &[DbValue::Integer(owner), DbValue::Integer(id)],
            )?;
            Ok(rows.rows.first().and_then(|r| filter_of(r)))
        })
        .await
}

/// Saves a new filter.
///
/// # Errors
///
/// The database error, or [`DbError::InvalidRequest`] for a name or definition out of bounds.
pub async fn create(
    database: &Database,
    owner: i64,
    name: &str,
    source: &str,
    definition: &str,
) -> Result<Saved, DbError> {
    check(name, definition)?;
    let (name, source, definition) = (name.to_owned(), source.to_owned(), definition.to_owned());
    database
        .write(move |session| {
            transaction(session, |session| {
                let counted = query(
                    session,
                    "SELECT count(*) FROM text_search_filters WHERE owner = ?",
                    &[DbValue::Integer(owner)],
                )?;
                let held = match counted.rows.first().and_then(|r| r.first()) {
                    Some(DbValue::Integer(n)) => u64::try_from(*n).unwrap_or(0),
                    _ => 0,
                };
                if held >= MAX_FILTERS_PER_OWNER {
                    return Ok(Saved::LimitReached);
                }
                let taken = query(
                    session,
                    "SELECT id FROM text_search_filters WHERE owner = ? AND name = ?",
                    &[DbValue::Integer(owner), DbValue::Text(name.clone())],
                )?;
                if !taken.rows.is_empty() {
                    return Ok(Saved::NameTaken);
                }
                let now = DbValue::Integer(micros_from_time(SystemTime::now()));
                execute(
                    session,
                    "INSERT INTO text_search_filters \
                     (owner, name, source, definition, created_at, updated_at) \
                     VALUES (?, ?, ?, ?, ?, ?)",
                    &[
                        DbValue::Integer(owner),
                        DbValue::Text(name.clone()),
                        DbValue::Text(source),
                        DbValue::Text(definition),
                        now.clone(),
                        now,
                    ],
                )?;
                let row = query(
                    session,
                    &format!(
                        "SELECT {COLUMNS} FROM text_search_filters WHERE owner = ? AND name = ?"
                    ),
                    &[DbValue::Integer(owner), DbValue::Text(name)],
                )?;
                Ok(row
                    .rows
                    .first()
                    .and_then(|r| filter_of(r))
                    .map_or(Saved::NotFound, Saved::Stored))
            })
        })
        .await
}

/// Replaces a filter of `owner`: name, source and definition.
///
/// # Errors
///
/// The database error, or [`DbError::InvalidRequest`] for a name or definition out of bounds.
pub async fn replace(
    database: &Database,
    owner: i64,
    id: i64,
    name: &str,
    source: &str,
    definition: &str,
) -> Result<Saved, DbError> {
    check(name, definition)?;
    let (name, source, definition) = (name.to_owned(), source.to_owned(), definition.to_owned());
    database
        .write(move |session| {
            transaction(session, |session| {
                let clash = query(
                    session,
                    "SELECT id FROM text_search_filters WHERE owner = ? AND name = ? AND id <> ?",
                    &[
                        DbValue::Integer(owner),
                        DbValue::Text(name.clone()),
                        DbValue::Integer(id),
                    ],
                )?;
                if !clash.rows.is_empty() {
                    return Ok(Saved::NameTaken);
                }
                let changed = execute(
                    session,
                    "UPDATE text_search_filters SET name = ?, source = ?, definition = ?, \
                     updated_at = ? WHERE owner = ? AND id = ?",
                    &[
                        DbValue::Text(name),
                        DbValue::Text(source),
                        DbValue::Text(definition),
                        DbValue::Integer(micros_from_time(SystemTime::now())),
                        DbValue::Integer(owner),
                        DbValue::Integer(id),
                    ],
                )?;
                if changed == 0 {
                    return Ok(Saved::NotFound);
                }
                let row = query(
                    session,
                    &format!("SELECT {COLUMNS} FROM text_search_filters WHERE id = ?"),
                    &[DbValue::Integer(id)],
                )?;
                Ok(row
                    .rows
                    .first()
                    .and_then(|r| filter_of(r))
                    .map_or(Saved::NotFound, Saved::Stored))
            })
        })
        .await
}

/// Deletes a filter of `owner`; whether there was one.
///
/// # Errors
///
/// The database error.
pub async fn delete(database: &Database, owner: i64, id: i64) -> Result<bool, DbError> {
    database
        .write(move |session| {
            let changed = execute(
                session,
                "DELETE FROM text_search_filters WHERE owner = ? AND id = ?",
                &[DbValue::Integer(owner), DbValue::Integer(id)],
            )?;
            Ok(changed > 0)
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::DatabaseOptions;
    use swr_core::{EventBus, ThreadManager};

    fn open() -> (tempfile::TempDir, ThreadManager, Database) {
        let dir = tempfile::tempdir().unwrap();
        let threads = ThreadManager::new();
        let database = Database::open_config(
            &swr_config::Database::default(),
            dir.path(),
            DatabaseOptions::default(),
            &threads,
            EventBus::new(),
        );
        (dir, threads, database)
    }

    fn stored(saved: Saved) -> SavedFilter {
        match saved {
            Saved::Stored(f) => f,
            other => panic!("not stored: {other:?}"),
        }
    }

    #[tokio::test]
    async fn an_owner_sees_only_their_own_filters_and_names_are_unique_for_each() {
        let (_dir, _threads, db) = open();
        let a = stored(create(&db, 1, "metars", "bulletins", "{}").await.unwrap());
        assert_eq!(
            create(&db, 1, "metars", "dcs", "{}").await.unwrap(),
            Saved::NameTaken
        );
        // The same name for another owner is a different filter.
        let b = stored(
            create(&db, 2, "metars", "bulletins", "{\"x\":1}")
                .await
                .unwrap(),
        );
        assert_ne!(a.id, b.id);
        assert_eq!(list(&db, 1).await.unwrap(), vec![a.clone()]);
        assert_eq!(get(&db, 1, a.id).await.unwrap(), Some(a.clone()));
        // Another owner's identifier is "not found" for every operation.
        assert_eq!(get(&db, 2, a.id).await.unwrap(), None);
        assert_eq!(
            replace(&db, 2, a.id, "mine", "dcs", "{}").await.unwrap(),
            Saved::NotFound
        );
        assert!(!delete(&db, 2, a.id).await.unwrap());
        assert_eq!(get(&db, 1, a.id).await.unwrap(), Some(a.clone()));
        assert!(delete(&db, 1, a.id).await.unwrap());
        assert!(list(&db, 1).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn replace_keeps_the_identifier_and_refuses_a_name_of_another_filter() {
        let (_dir, _threads, db) = open();
        let a = stored(create(&db, 1, "a", "bulletins", "{}").await.unwrap());
        let b = stored(create(&db, 1, "b", "bulletins", "{}").await.unwrap());
        assert_eq!(
            replace(&db, 1, b.id, "a", "bulletins", "{}").await.unwrap(),
            Saved::NameTaken
        );
        let again = stored(
            replace(&db, 1, a.id, "a", "dcs", "{\"v\":2}")
                .await
                .unwrap(),
        );
        assert_eq!((again.id, again.source.as_str()), (a.id, "dcs"));
        assert_eq!(again.definition, "{\"v\":2}");
        assert_eq!(again.created_at, a.created_at);
    }

    #[tokio::test]
    async fn the_limits_hold() {
        let (_dir, _threads, db) = open();
        for i in 0..MAX_FILTERS_PER_OWNER {
            stored(create(&db, 1, &format!("f{i}"), "dcs", "{}").await.unwrap());
        }
        assert_eq!(
            create(&db, 1, "one more", "dcs", "{}").await.unwrap(),
            Saved::LimitReached
        );
        // Another owner has their own allowance.
        stored(create(&db, 2, "f0", "dcs", "{}").await.unwrap());
        assert!(create(&db, 3, "", "dcs", "{}").await.is_err());
        assert!(
            create(&db, 3, &"n".repeat(MAX_NAME_CHARS + 1), "dcs", "{}")
                .await
                .is_err()
        );
        let big = "x".repeat(MAX_DEFINITION_BYTES + 1);
        assert!(create(&db, 3, "big", "dcs", &big).await.is_err());
        // A name with SQL text stays a name.
        let odd = "x'; DROP TABLE text_search_filters; --";
        stored(create(&db, 3, odd, "dcs", "{}").await.unwrap());
        assert_eq!(list(&db, 3).await.unwrap()[0].name, odd);
        // A source outside the catalogue is refused by the table itself.
        assert!(create(&db, 3, "x", "other", "{}").await.is_err());
    }
}
