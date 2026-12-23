// SPDX-License-Identifier: GPL-3.0-or-later

//! The processing history (task 106, tables `processing_history` and `processing_parents`): how every
//! derived version was made. One row per derived version with the chain (the operations with their
//! versions and parameters, as the chain JSON) or the recipe, the time and the software version, and
//! one row per parent so a composition keeps all of its originals.
//!
//! The rows are written by the enhancement framework on every save (a version found again that has
//! no row gets one), read to build the tree of an original, and removed with the derived version.
//! [`delete_derived_blocking`] removes a derived version's file and its rows together and refuses an
//! original: this module has no way to delete anything of the products area.
//!
//! Operations marked `_blocking` are for a dedicated thread, never a runtime worker.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use crate::db::contract::{execute, insert_many, query, transaction};
use crate::db::value::time_from_micros;
use crate::db::{Database, DbError, DbValue};
use crate::layout::{Area, PARTIAL_SUFFIX};
use crate::read::is_plain_relative;

/// Most parents of one derived version.
pub const MAX_PARENTS: usize = 16;
/// Largest chain or recipe text, in octets.
pub const MAX_TEXT_BYTES: usize = 262_144;

const HISTORY_COLUMNS: &[&str] = &[
    "derived_id",
    "kind",
    "chain",
    "recipe",
    "created_at",
    "software_version",
];
const PARENT_COLUMNS: &[&str] = &["derived_id", "position", "parent_id", "role"];
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A processing record to store.
#[derive(Clone, Copy, Debug)]
pub struct NewProcessing<'a> {
    /// The identifier of the derived version.
    pub derived_id: &'a str,
    /// `chain`, `composition`, `composite` or `animation`.
    pub kind: &'a str,
    /// The chain as JSON text (`[]` for a version made by a recipe).
    pub chain: &'a str,
    /// The recipe as JSON text, for a composition or composite.
    pub recipe: Option<&'a str>,
    /// The parents, in order: the role (empty for a chain version) and the identifier.
    pub parents: &'a [(&'a str, &'a str)],
    /// When the version was made.
    pub created_at: SystemTime,
    /// The version of the software that made it.
    pub software_version: &'a str,
}

/// A parent of a derived version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parent {
    /// The role or slot; empty for a chain version.
    pub role: String,
    /// The identifier of the original.
    pub id: String,
}

/// A stored processing record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// The identifier of the derived version.
    pub derived_id: String,
    /// `chain`, `composition` or `composite`.
    pub kind: String,
    /// The chain as JSON text.
    pub chain: String,
    /// The recipe as JSON text.
    pub recipe: Option<String>,
    /// When the version was made.
    pub created_at: SystemTime,
    /// The version of the software that made it.
    pub software_version: String,
    /// The parents, in order.
    pub parents: Vec<Parent>,
}

/// Why a derived version was not deleted.
#[derive(Debug)]
pub enum DeleteError {
    /// The database failed.
    Database(DbError),
    /// The identifier is not a derived version: an original (or a file of the products area) is
    /// never deleted through this path.
    NotDerived,
    /// Another derived version is made from this one.
    HasDependants,
    /// The file could not be removed.
    Io(std::io::ErrorKind),
}

impl From<DbError> for DeleteError {
    fn from(error: DbError) -> Self {
        Self::Database(error)
    }
}

/// Stores the record of a derived version. Writing it twice changes nothing (the first record is
/// kept: it says how the version was first made).
///
/// # Errors
///
/// The database error; `InvalidRequest` for a text over [`MAX_TEXT_BYTES`] or more than
/// [`MAX_PARENTS`] parents; a constraint error when the derived version has no file reference.
pub fn record_blocking(database: &Database, new: &NewProcessing<'_>) -> Result<(), DbError> {
    if new.chain.len() > MAX_TEXT_BYTES
        || new.recipe.is_some_and(|r| r.len() > MAX_TEXT_BYTES)
        || new.parents.len() > MAX_PARENTS
        || new.kind.is_empty()
    {
        return Err(DbError::InvalidRequest("processing record"));
    }
    let history = vec![
        DbValue::text(new.derived_id),
        DbValue::text(new.kind),
        DbValue::text(new.chain),
        new.recipe.map_or(DbValue::Null, DbValue::text),
        DbValue::from_time(new.created_at),
        DbValue::text(new.software_version),
    ];
    let parents: Vec<Vec<DbValue>> = new
        .parents
        .iter()
        .enumerate()
        .map(|(position, (role, id))| {
            vec![
                DbValue::text(new.derived_id),
                DbValue::Integer(i64::try_from(position).unwrap_or(0)),
                DbValue::text(*id),
                DbValue::text(*role),
            ]
        })
        .collect();
    let derived_id = new.derived_id.to_owned();
    database.write_blocking(move |session| {
        transaction(session, |session| {
            let known = query(
                session,
                "SELECT 1 FROM processing_history WHERE derived_id = ?",
                &[DbValue::text(derived_id)],
            )?;
            if !known.rows.is_empty() {
                return Ok(());
            }
            insert_many(session, "processing_history", HISTORY_COLUMNS, &[history])?;
            if !parents.is_empty() {
                insert_many(session, "processing_parents", PARENT_COLUMNS, &parents)?;
            }
            Ok(())
        })
    })
}

fn record_of(row: &[DbValue]) -> Option<Record> {
    Some(Record {
        derived_id: row.first()?.as_str()?.to_owned(),
        kind: row.get(1)?.as_str()?.to_owned(),
        chain: row.get(2)?.as_str()?.to_owned(),
        recipe: row.get(3)?.as_str().map(str::to_owned),
        created_at: time_from_micros(row.get(4)?.as_i64()?),
        software_version: row.get(5)?.as_str()?.to_owned(),
        parents: Vec::new(),
    })
}

const SELECT: &str = "SELECT h.derived_id, h.kind, h.chain, h.recipe, h.created_at, h.software_version \
                      FROM processing_history h";

fn with_parents(
    session: &mut dyn crate::db::contract::Session,
    mut records: Vec<Record>,
) -> Result<Vec<Record>, DbError> {
    for record in &mut records {
        let rows = query(
            session,
            "SELECT parent_id, role FROM processing_parents WHERE derived_id = ? ORDER BY position",
            &[DbValue::text(record.derived_id.clone())],
        )?;
        record.parents = rows
            .rows
            .iter()
            .filter_map(|row| {
                Some(Parent {
                    id: row.first()?.as_str()?.to_owned(),
                    role: row.get(1)?.as_str()?.to_owned(),
                })
            })
            .collect();
    }
    Ok(records)
}

/// The record of the derived version `derived_id`, when it has one.
///
/// # Errors
///
/// The database error.
pub fn get_blocking(database: &Database, derived_id: &str) -> Result<Option<Record>, DbError> {
    let derived_id = derived_id.to_owned();
    database.read_blocking(move |session| {
        let rows = query(
            session,
            &format!("{SELECT} WHERE h.derived_id = ?"),
            &[DbValue::text(derived_id)],
        )?;
        let records: Vec<Record> = rows.rows.iter().filter_map(|r| record_of(r)).collect();
        Ok(with_parents(session, records)?.into_iter().next())
    })
}

/// The records of the derived versions made from the original `original_id` (it is one of their
/// parents), oldest first.
///
/// # Errors
///
/// The database error.
pub fn for_original_blocking(
    database: &Database,
    original_id: &str,
) -> Result<Vec<Record>, DbError> {
    let original_id = original_id.to_owned();
    database.read_blocking(move |session| {
        let rows = query(
            session,
            &format!(
                "{SELECT} WHERE h.derived_id IN \
                 (SELECT derived_id FROM processing_parents WHERE parent_id = ?) \
                 ORDER BY h.created_at, h.derived_id"
            ),
            &[DbValue::text(original_id)],
        )?;
        let records: Vec<Record> = rows.rows.iter().filter_map(|r| record_of(r)).collect();
        with_parents(session, records)
    })
}

/// Deletes the derived version `id`: its file in `directory` (the derived area), its index row, its
/// metadata, history, rendition access and processing rows, together. The file is first moved aside,
/// the rows are deleted in one transaction, and the file is removed only after the transaction is
/// committed; when the transaction fails the file is put back. Returns `false` when there was no
/// such reference.
///
/// # Errors
///
/// [`DeleteError::NotDerived`] for an original or a file of another area;
/// [`DeleteError::HasDependants`] when another version names it as a parent.
pub fn delete_derived_blocking(
    database: &Database,
    directory: &Path,
    id: &str,
) -> Result<bool, DeleteError> {
    let owned = id.to_owned();
    let found = database.read_blocking(move |session| {
        let rows = query(
            session,
            "SELECT area, path, parent_id FROM stored_files WHERE id = ?",
            &[DbValue::text(owned.clone())],
        )?;
        let Some(row) = rows.rows.first() else {
            return Ok(None);
        };
        let dependants = query(
            session,
            "SELECT 1 FROM stored_files WHERE parent_id = ? LIMIT 1",
            &[DbValue::text(owned.clone())],
        )?;
        let composed = query(
            session,
            "SELECT 1 FROM processing_parents WHERE parent_id = ? AND derived_id <> ? LIMIT 1",
            &[DbValue::text(owned.clone()), DbValue::text(owned)],
        )?;
        Ok(Some((
            row.first().and_then(DbValue::as_str).map(str::to_owned),
            row.get(1).and_then(DbValue::as_str).map(str::to_owned),
            row.get(2).and_then(DbValue::as_str).is_some(),
            !dependants.rows.is_empty() || !composed.rows.is_empty(),
        )))
    })?;
    let Some((area, path, has_parent, dependants)) = found else {
        return Ok(false);
    };
    let (Some(area), Some(path)) = (area, path) else {
        return Err(DeleteError::NotDerived);
    };
    if Area::from_name(&area) != Some(Area::Derived) || !has_parent {
        return Err(DeleteError::NotDerived);
    }
    if dependants {
        return Err(DeleteError::HasDependants);
    }
    if !is_plain_relative(&path) {
        return Err(DeleteError::NotDerived);
    }
    // The single confinement helper: no link in the way, inside the area directory.
    let target =
        swr_core::confine::resolve_in(directory, &path).map_err(|_| DeleteError::NotDerived)?;
    let aside = target.with_file_name(format!(
        ".{}-{}-deleted{PARTIAL_SUFFIX}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let moved = match fs::symlink_metadata(&target) {
        Ok(meta) if meta.is_file() => {
            if let Ok(mut permissions) = fs::metadata(&target).map(|m| m.permissions()) {
                // On Windows a read-only file cannot be deleted; elsewhere this is harmless.
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                let _ = fs::set_permissions(&target, permissions);
            }
            fs::rename(&target, &aside).map_err(|e| DeleteError::Io(e.kind()))?;
            true
        }
        Ok(_) => return Err(DeleteError::NotDerived),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
        Err(error) => return Err(DeleteError::Io(error.kind())),
    };
    let owned = id.to_owned();
    let deleted = database.write_blocking(move |session| {
        transaction(session, |session| {
            execute(
                session,
                "DELETE FROM product_index WHERE id = ?",
                &[DbValue::text(owned.clone())],
            )?;
            Ok(execute(
                session,
                "DELETE FROM stored_files WHERE id = ? AND parent_id IS NOT NULL AND area = ?",
                &[DbValue::text(owned), DbValue::text(Area::Derived.name())],
            )? > 0)
        })
    });
    match deleted {
        Ok(existed) => {
            if moved {
                let _ = fs::remove_file(&aside);
            }
            Ok(existed)
        }
        Err(error) => {
            if moved {
                let _ = fs::rename(&aside, &target);
            }
            Err(error.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use swr_core::{EventBus, ThreadManager};

    use super::*;
    use crate::db::DatabaseOptions;
    use crate::derived::{NewDerived, store_blocking};
    use crate::files::{self, FileReference, checksum_of};

    struct Station {
        dir: tempfile::TempDir,
        database: Database,
        _threads: ThreadManager,
        parents: Vec<FileReference>,
    }

    fn original(name: &str) -> FileReference {
        FileReference {
            area: Area::Products,
            path: format!("goes-19/2023/11/14/image-abi/{name}.png"),
            size: 10,
            checksum: checksum_of(name.as_bytes()),
            layout_version: 1,
            satellite: Some("goes-19".to_owned()),
            plugin: "goes-hrit".to_owned(),
            product_type: "image-abi".to_owned(),
            product_time: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
            time_from_reception: false,
            stored_at: SystemTime::UNIX_EPOCH + Duration::from_mins(28_333_335),
            reception: Some("reception-1".to_owned()),
            parent_id: None,
        }
    }

    impl Station {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let threads = ThreadManager::new();
            let database = Database::open_config(
                &swr_config::Database::default(),
                dir.path(),
                DatabaseOptions::default(),
                &threads,
                EventBus::new(),
            );
            let parents = vec![original("a"), original("b")];
            for parent in &parents {
                files::record_blocking(&database, parent).unwrap();
            }
            Self {
                dir,
                database,
                _threads: threads,
                parents,
            }
        }

        fn directory(&self) -> std::path::PathBuf {
            self.dir.path().join("derived")
        }

        fn derive(&self, parent: usize, name: &str) -> String {
            store_blocking(
                &self.database,
                &self.directory(),
                &NewDerived {
                    parent_id: &self.parents[parent].id(),
                    parent: &self.parents[parent],
                    kind: "enhanced",
                    maker: "swr-image-proc",
                    name,
                    bytes: name.as_bytes(),
                    now: SystemTime::UNIX_EPOCH + Duration::from_mins(28_333_350),
                },
            )
            .unwrap()
            .id
        }
    }

    fn new<'a>(id: &'a str, parents: &'a [(&'a str, &'a str)], kind: &'a str) -> NewProcessing<'a> {
        NewProcessing {
            derived_id: id,
            kind,
            chain: "[{\"id\":\"invert\",\"version\":1,\"parameters\":{}}]",
            recipe: None,
            parents,
            created_at: SystemTime::UNIX_EPOCH + Duration::from_mins(28_333_335),
            software_version: "0.1.0",
        }
    }

    #[test]
    fn a_record_keeps_the_chain_the_parents_the_time_and_the_software_version() {
        let station = Station::new();
        let id = station.derive(0, "a_enh-1.png");
        let parent = station.parents[0].id();
        let parents = [("", parent.as_str())];
        record_blocking(&station.database, &new(&id, &parents, "chain")).unwrap();
        let record = get_blocking(&station.database, &id).unwrap().unwrap();
        assert_eq!(record.kind, "chain");
        assert!(record.chain.contains("invert"));
        assert_eq!(record.software_version, "0.1.0");
        assert_eq!(
            record.created_at,
            SystemTime::UNIX_EPOCH + Duration::from_mins(28_333_335)
        );
        assert_eq!(
            record.parents,
            [Parent {
                role: String::new(),
                id: parent.clone()
            }]
        );
        // Writing again keeps the first record.
        let mut again = new(&id, &parents, "chain");
        again.software_version = "9.9.9";
        record_blocking(&station.database, &again).unwrap();
        let record = get_blocking(&station.database, &id).unwrap().unwrap();
        assert_eq!(record.software_version, "0.1.0");
    }

    #[test]
    fn a_composition_is_found_from_each_of_its_parents() {
        let station = Station::new();
        let id = station.derive(0, "c_comp-1.png");
        let (a, b) = (station.parents[0].id(), station.parents[1].id());
        let parents = [
            ("red", a.as_str()),
            ("green", b.as_str()),
            ("blue", b.as_str()),
        ];
        let mut composition = new(&id, &parents, "composition");
        composition.recipe = Some("{\"roles\":{}}");
        record_blocking(&station.database, &composition).unwrap();
        for original in [&a, &b] {
            let found = for_original_blocking(&station.database, original).unwrap();
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].parents.len(), 3);
            assert_eq!(found[0].parents[1].role, "green");
            assert_eq!(found[0].recipe.as_deref(), Some("{\"roles\":{}}"));
        }
        assert!(
            for_original_blocking(&station.database, "none")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn deleting_a_derived_version_removes_its_file_and_rows_and_leaves_the_originals() {
        let station = Station::new();
        let id = station.derive(0, "a_enh-1.png");
        let parent = station.parents[0].id();
        let parents = [("", parent.as_str())];
        record_blocking(&station.database, &new(&id, &parents, "chain")).unwrap();
        let file = std::fs::read_dir(station.directory().join("goes-19/2023/11/14/enhanced"))
            .unwrap()
            .count();
        assert_eq!(file, 1);
        assert!(delete_derived_blocking(&station.database, &station.directory(), &id).unwrap());
        assert!(get_blocking(&station.database, &id).unwrap().is_none());
        assert_eq!(
            std::fs::read_dir(station.directory().join("goes-19/2023/11/14/enhanced"))
                .unwrap()
                .count(),
            0
        );
        assert!(
            files::find_blocking(&station.database, Area::Products, &station.parents[0].path)
                .unwrap()
                .is_some()
        );
        assert!(!delete_derived_blocking(&station.database, &station.directory(), &id).unwrap());
    }

    #[test]
    fn an_original_is_never_deleted_through_this_path() {
        let station = Station::new();
        let id = station.parents[0].id();
        assert!(matches!(
            delete_derived_blocking(&station.database, &station.directory(), &id),
            Err(DeleteError::NotDerived)
        ));
        assert!(
            files::find_blocking(&station.database, Area::Products, &station.parents[0].path)
                .unwrap()
                .is_some()
        );
    }
}
