// SPDX-License-Identifier: GPL-3.0-or-later

//! The reference of a stored file in the database (task 087, table `stored_files`): one row per
//! file the product store writes, written after the file is complete and renamed. The file is
//! the source of truth; the row is an index of it. A file without a row is recovered by
//! re-indexing (task 088); a row never exists without its file.
//!
//! The operations use only the portable data model (ADR-024), so they run unchanged on every
//! backend that implements the store contract.

use std::fmt::Write as _;
use std::path::Path;
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use crate::db::contract::{insert_many, query, transaction};
use crate::db::value::time_from_micros;
use crate::db::{Database, DbError, DbValue};
use crate::layout::Area;

/// The algorithm of every checksum of this version, recorded beside each one.
pub const CHECKSUM_ALGORITHM: &str = "sha256";

const COLUMNS: &[&str] = &[
    "id",
    "area",
    "path",
    "size_bytes",
    "checksum",
    "checksum_algorithm",
    "layout_version",
    "satellite",
    "plugin",
    "product_type",
    "product_time",
    "product_time_from_reception",
    "stored_at",
    "reception",
    "parent_id",
];

/// One stored file, as the database holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileReference {
    /// Area of the file.
    pub area: Area,
    /// Path relative to the directory of the area, with `/` as separator.
    pub path: String,
    /// Size of the file in octets.
    pub size: u64,
    /// Lowercase hexadecimal [`CHECKSUM_ALGORITHM`] digest of the content.
    pub checksum: String,
    /// Version of the layout the file was written under.
    pub layout_version: u32,
    /// Satellite profile identifier, when the reception had one.
    pub satellite: Option<String>,
    /// Plugin that produced the product.
    pub plugin: String,
    /// Product type.
    pub product_type: String,
    /// The time of the product, or of its reception when the product carries none.
    pub product_time: SystemTime,
    /// Whether `product_time` is the reception time because the product has none.
    pub time_from_reception: bool,
    /// When the file was stored.
    pub stored_at: SystemTime,
    /// The reception (pipeline instance) that received it, when known.
    pub reception: Option<String>,
    /// The original a derived version comes from.
    pub parent_id: Option<String>,
}

impl FileReference {
    /// The identifier: derived from the area and the path, so the same file always has the same
    /// one and re-indexing cannot create a second reference.
    #[must_use]
    pub fn id(&self) -> String {
        file_id(self.area, &self.path)
    }

    fn values(&self) -> Vec<DbValue> {
        vec![
            DbValue::text(self.id()),
            DbValue::text(self.area.name()),
            DbValue::text(self.path.clone()),
            DbValue::Integer(i64::try_from(self.size).unwrap_or(i64::MAX)),
            DbValue::text(self.checksum.clone()),
            DbValue::text(CHECKSUM_ALGORITHM),
            DbValue::Integer(i64::from(self.layout_version)),
            self.satellite.clone().map_or(DbValue::Null, DbValue::Text),
            DbValue::text(self.plugin.clone()),
            DbValue::text(self.product_type.clone()),
            DbValue::from_time(self.product_time),
            DbValue::from_bool(self.time_from_reception),
            DbValue::from_time(self.stored_at),
            self.reception.clone().map_or(DbValue::Null, DbValue::Text),
            self.parent_id.clone().map_or(DbValue::Null, DbValue::Text),
        ]
    }

    fn from_row(row: &[DbValue]) -> Option<Self> {
        let text = |i: usize| row.get(i).and_then(DbValue::as_str).map(str::to_owned);
        let integer = |i: usize| row.get(i).and_then(DbValue::as_i64);
        Some(Self {
            area: Area::from_name(&text(1)?)?,
            path: text(2)?,
            size: u64::try_from(integer(3)?).ok()?,
            checksum: text(4)?,
            layout_version: u32::try_from(integer(6)?).ok()?,
            satellite: text(7),
            plugin: text(8)?,
            product_type: text(9)?,
            product_time: time_from_micros(integer(10)?),
            time_from_reception: row.get(11).and_then(DbValue::as_bool)?,
            stored_at: time_from_micros(integer(12)?),
            reception: text(13),
            parent_id: text(14),
        })
    }
}

/// The identifier of the file at `path` (relative, `/` separated) in `area`: the first 32
/// hexadecimal characters of the SHA-256 of `<area>/<path>`.
#[must_use]
pub fn file_id(area: Area, path: &str) -> String {
    let digest = Sha256::digest(format!("{}/{path}", area.name()).as_bytes());
    hex(&digest[..16])
}

/// Lowercase hexadecimal text of `bytes`.
#[must_use]
pub fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// The checksum of `bytes`.
#[must_use]
pub fn checksum_of(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// The checksum of the file at `path`, read in blocks.
///
/// # Errors
///
/// The error of opening or reading the file.
pub fn checksum_of_file(path: &Path) -> std::io::Result<String> {
    checksum_of_reader(&mut std::fs::File::open(path)?)
}

/// The checksum of everything `reader` yields, read in blocks.
///
/// # Errors
///
/// The error of reading.
pub fn checksum_of_reader(reader: &mut impl std::io::Read) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut block = vec![0_u8; 64 * 1024];
    loop {
        let read = reader.read(&mut block)?;
        if read == 0 {
            return Ok(hex(&hasher.finalize()));
        }
        hasher.update(&block[..read]);
    }
}

/// Records `reference` unless the file already has one, on the writer thread of the database,
/// waiting for the answer: for a dedicated thread, never a runtime worker. Returns whether a row
/// was added. A busy queue is tried again a few times (the product writer is not on a hot path).
///
/// # Errors
///
/// The database error: unavailable (the store does not serve), busy, or a failure.
pub fn record_blocking(database: &Database, reference: &FileReference) -> Result<bool, DbError> {
    let mut attempts = 0;
    loop {
        let reference = reference.clone();
        match database.write_blocking(move |session| {
            transaction(session, |session| {
                let existing = query(
                    session,
                    "SELECT id FROM stored_files WHERE area = ? AND path = ?",
                    &[
                        DbValue::text(reference.area.name()),
                        DbValue::text(reference.path.clone()),
                    ],
                )?;
                if !existing.rows.is_empty() {
                    return Ok(false);
                }
                insert_many(session, "stored_files", COLUMNS, &[reference.values()])?;
                Ok(true)
            })
        }) {
            Err(DbError::Busy) if attempts < 3 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            other => return other,
        }
    }
}

/// The reference of the file at `path` in `area`, if there is one.
///
/// # Errors
///
/// The database error.
pub async fn find(
    database: &Database,
    area: Area,
    path: &str,
) -> Result<Option<FileReference>, DbError> {
    let path = path.to_owned();
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!(
                    "SELECT {} FROM stored_files WHERE area = ? AND path = ?",
                    COLUMNS.join(", ")
                ),
                &[DbValue::text(area.name()), DbValue::text(path)],
            )?;
            Ok(rows
                .rows
                .first()
                .and_then(|row| FileReference::from_row(row)))
        })
        .await
}

/// The reference of the file at `path` in `area`, for a dedicated thread (the image index, task
/// 088). Never call it from a runtime worker.
///
/// # Errors
///
/// The database error.
pub fn find_blocking(
    database: &Database,
    area: Area,
    path: &str,
) -> Result<Option<FileReference>, DbError> {
    let path = path.to_owned();
    database.read_blocking(move |session| {
        let rows = query(
            session,
            &format!(
                "SELECT {} FROM stored_files WHERE area = ? AND path = ?",
                COLUMNS.join(", ")
            ),
            &[DbValue::text(area.name()), DbValue::text(path)],
        )?;
        Ok(rows
            .rows
            .first()
            .and_then(|row| FileReference::from_row(row)))
    })
}

/// Most derived versions [`derived_of`] returns.
pub const MAX_DERIVED: u32 = 100;

/// The derived files whose parent is the file `id` (task 093), oldest first, at most
/// [`MAX_DERIVED`], with their identifiers.
///
/// # Errors
///
/// The database error.
pub async fn derived_of(
    database: &Database,
    id: &str,
) -> Result<Vec<(String, FileReference)>, DbError> {
    let id = id.to_owned();
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!(
                    "SELECT {} FROM stored_files WHERE parent_id = ? ORDER BY stored_at, id{}",
                    COLUMNS.join(", "),
                    crate::db::contract::PAGE
                ),
                &[
                    DbValue::text(id),
                    DbValue::Integer(i64::from(MAX_DERIVED)),
                    DbValue::Integer(0),
                ],
            )?;
            Ok(rows
                .rows
                .iter()
                .filter_map(|row| {
                    Some((
                        row.first()?.as_str()?.to_owned(),
                        FileReference::from_row(row)?,
                    ))
                })
                .collect())
        })
        .await
}

/// The derived files (area `derived`) that have a metadata field called one of `names` whose value
/// is `value`, oldest first, at most [`MAX_DERIVED`], with their identifiers (task 104: a composition
/// has one primary parent in `parent_id` and names its other parents in its metadata; this finds the
/// compositions made from the file `value`). The walk starts from the derived files, so its cost
/// follows their number, not the number of products.
///
/// # Errors
///
/// The database error.
pub async fn derived_named_in_metadata(
    database: &Database,
    names: &[&str],
    value: &str,
) -> Result<Vec<(String, FileReference)>, DbError> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let mut params: Vec<DbValue> = vec![DbValue::text(Area::Derived.name()), DbValue::text(value)];
    params.extend(names.iter().map(|name| DbValue::text(*name)));
    params.push(DbValue::Integer(i64::from(MAX_DERIVED)));
    params.push(DbValue::Integer(0));
    let columns: Vec<String> = COLUMNS.iter().map(|c| format!("s.{c}")).collect();
    let statement = format!(
        "SELECT DISTINCT {} FROM stored_files s JOIN product_metadata m ON m.file_id = s.id \
         WHERE s.area = ? AND m.value = ? AND m.name IN ({}) ORDER BY s.stored_at, s.id{}",
        columns.join(", "),
        vec!["?"; names.len()].join(", "),
        crate::db::contract::PAGE
    );
    database
        .read(move |session| {
            let rows = query(session, &statement, &params)?;
            Ok(rows
                .rows
                .iter()
                .filter_map(|row| {
                    Some((
                        row.first()?.as_str()?.to_owned(),
                        FileReference::from_row(row)?,
                    ))
                })
                .collect())
        })
        .await
}

/// A product the retention removed (task 171): the image index deletes its row. Published by the
/// retention when it exists; nothing in this version removes a product.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductRemoved {
    /// The identifier of the reference of the removed file.
    pub id: String,
}

/// How many files the database references.
///
/// # Errors
///
/// The database error.
pub async fn count(database: &Database) -> Result<u64, DbError> {
    database
        .read(|session| {
            let rows = query(session, "SELECT count(*) FROM stored_files", &[])?;
            rows.rows
                .first()
                .and_then(|row| row.first())
                .and_then(DbValue::as_i64)
                .and_then(|n| u64::try_from(n).ok())
                .ok_or(DbError::Failed)
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_identifier_depends_on_the_area_and_the_path_only() {
        let a = file_id(Area::Products, "sat-a/2026/11/13/emwin-text/a.txt");
        assert_eq!(a.len(), 32);
        assert!(a.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(
            a,
            file_id(Area::Products, "sat-a/2026/11/13/emwin-text/a.txt")
        );
        assert_ne!(
            a,
            file_id(Area::Derived, "sat-a/2026/11/13/emwin-text/a.txt")
        );
        assert_ne!(
            a,
            file_id(Area::Products, "sat-a/2026/11/13/emwin-text/b.txt")
        );
    }

    #[test]
    fn checksums_are_sha256_in_lowercase_hexadecimal() {
        assert_eq!(
            checksum_of(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        std::fs::write(&path, b"abc").unwrap();
        assert_eq!(checksum_of_file(&path).unwrap(), checksum_of(b"abc"));
        // More than one block.
        let big = vec![7_u8; 200_000];
        std::fs::write(&path, &big).unwrap();
        assert_eq!(checksum_of_file(&path).unwrap(), checksum_of(&big));
    }
}
