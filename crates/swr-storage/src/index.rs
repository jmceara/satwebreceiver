// SPDX-License-Identifier: GPL-3.0-or-later

//! The product index in the database (task 088, table `product_index`): one row per stored
//! product with the attributes the image manager organizes by, linked to the reference of the file
//! ([`crate::files`]). The file is the source of truth; the row is an index of it and is rebuilt by
//! re-indexing, so nothing here is the only copy of anything.
//!
//! The repository holds the queries and the tables; `swr-image` decides what the attributes are
//! (extraction) and when to index. Only the portable data model of the store contract is used
//! (ADR-024): bound values, fixed statement fragments, a total order on every sort.

use std::time::SystemTime;

use crate::db::contract::{PAGE, execute, page_params, query, transaction, upsert};
use crate::db::value::time_from_micros;
use crate::db::{Database, DbError, DbValue};
use crate::layout::Area;

/// Most rows one page returns, whatever the caller asks.
pub const MAX_PAGE: u32 = 200;
/// Longest value of a text filter, in bytes.
pub const MAX_FILTER_BYTES: usize = 128;

/// Reception status of a product. The set is open: a later protocol adds values without a schema
/// break (the column holds the stable name).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceptionStatus {
    /// Every part of the product was received.
    Complete,
    /// Part of the product is missing or was filled.
    Incomplete,
    /// The product is still being received; it changes status through an update of its row.
    InProgress,
    /// The product does not say.
    Unknown,
}

impl ReceptionStatus {
    /// Stable name stored in the database and used by the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Incomplete => "incomplete",
            Self::InProgress => "in_progress",
            Self::Unknown => "unknown",
        }
    }

    /// The status with this stable name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "complete" => Some(Self::Complete),
            "incomplete" => Some(Self::Incomplete),
            "in_progress" => Some(Self::InProgress),
            "unknown" => Some(Self::Unknown),
            _ => None,
        }
    }
}

/// How the gallery shows a product.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Media {
    /// A picture.
    Image,
    /// Any other product (text, file, message).
    Other,
}

impl Media {
    /// Stable name stored in the database and used by the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Other => "other",
        }
    }

    /// The media with this stable name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "image" => Some(Self::Image),
            "other" => Some(Self::Other),
            _ => None,
        }
    }
}

/// One row of the index.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexEntry {
    /// The identifier of the stored file reference (the product).
    pub id: String,
    /// Satellite; `None` when unknown.
    pub satellite: Option<String>,
    /// Channel; `None` when unknown.
    pub channel: Option<String>,
    /// Region; `None` when unknown.
    pub region: Option<String>,
    /// Product type.
    pub product_type: String,
    /// File format (`png`, `txt`, …); `None` when unknown.
    pub format: Option<String>,
    /// Reception status.
    pub status: ReceptionStatus,
    /// How the gallery shows it.
    pub media: Media,
    /// The time of the product (UTC), or of its reception when it carries none.
    pub product_time: SystemTime,
    /// Whether `product_time` is the reception time.
    pub time_from_reception: bool,
    /// Width in pixels, when known.
    pub width: Option<u32>,
    /// Height in pixels, when known.
    pub height: Option<u32>,
    /// Bits per sample, when known.
    pub bit_depth: Option<u32>,
    /// The reception (pipeline instance) that received it, when known.
    pub reception: Option<String>,
    /// When the row was written.
    pub indexed_at: SystemTime,
}

/// An index row with the file it describes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedProduct {
    /// The row.
    pub entry: IndexEntry,
    /// Area of the file.
    pub area: Area,
    /// Path of the file inside its area (never sent to a client).
    pub path: String,
    /// Size in octets.
    pub size: u64,
    /// SHA-256 of the content, lowercase hexadecimal.
    pub checksum: String,
    /// Plugin that produced the product.
    pub plugin: String,
}

/// What an upsert did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Upsert {
    /// A new row.
    Inserted,
    /// An existing row whose attributes changed.
    Updated,
    /// An existing row with the same attributes: nothing was written.
    Unchanged,
}

/// The attribute a list is ordered by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    /// Date and time of the product.
    Time,
    /// Satellite.
    Satellite,
    /// Channel.
    Channel,
    /// Region.
    Region,
    /// Product type.
    ProductType,
    /// Format.
    Format,
    /// Reception status.
    Status,
}

impl SortKey {
    /// Stable name used by the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Time => "time",
            Self::Satellite => "satellite",
            Self::Channel => "channel",
            Self::Region => "region",
            Self::ProductType => "type",
            Self::Format => "format",
            Self::Status => "status",
        }
    }

    /// The key with this stable name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [
            Self::Time,
            Self::Satellite,
            Self::Channel,
            Self::Region,
            Self::ProductType,
            Self::Format,
            Self::Status,
        ]
        .into_iter()
        .find(|key| key.name() == name)
    }

    fn column(self) -> &'static str {
        match self {
            Self::Time => "i.product_time",
            Self::Satellite => "i.satellite",
            Self::Channel => "i.channel",
            Self::Region => "i.region",
            Self::ProductType => "i.product_type",
            Self::Format => "i.format",
            Self::Status => "i.reception_status",
        }
    }
}

/// A query of the index: any combination of the criteria, one sort, one page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexQuery {
    /// Satellite equals.
    pub satellite: Option<String>,
    /// Channel equals.
    pub channel: Option<String>,
    /// Region equals.
    pub region: Option<String>,
    /// Product type equals.
    pub product_type: Option<String>,
    /// Format equals.
    pub format: Option<String>,
    /// Reception status equals.
    pub status: Option<ReceptionStatus>,
    /// Media equals.
    pub media: Option<Media>,
    /// Product time at or after.
    pub from: Option<SystemTime>,
    /// Product time before.
    pub to: Option<SystemTime>,
    /// Order by.
    pub sort: SortKey,
    /// Descending order (newest first for the time).
    pub descending: bool,
    /// Rows per page (1 to [`MAX_PAGE`]).
    pub limit: u32,
    /// Rows to skip.
    pub offset: u64,
}

impl Default for IndexQuery {
    fn default() -> Self {
        Self {
            satellite: None,
            channel: None,
            region: None,
            product_type: None,
            format: None,
            status: None,
            media: None,
            from: None,
            to: None,
            sort: SortKey::Time,
            descending: true,
            limit: 50,
            offset: 0,
        }
    }
}

/// One page of a query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexPage {
    /// Rows that match, over every page.
    pub total: u64,
    /// The rows of this page.
    pub items: Vec<IndexedProduct>,
}

const ENTRY_COLUMNS: &[&str] = &[
    "id",
    "satellite",
    "channel",
    "region",
    "product_type",
    "format",
    "reception_status",
    "media",
    "product_time",
    "time_from_reception",
    "width",
    "height",
    "bit_depth",
    "reception",
    "indexed_at",
];

/// Selected from `product_index i JOIN stored_files s`: the entry, then the file.
const SELECT: &str = "SELECT i.id, i.satellite, i.channel, i.region, i.product_type, i.format, \
    i.reception_status, i.media, i.product_time, i.time_from_reception, i.width, i.height, \
    i.bit_depth, i.reception, i.indexed_at, s.area, s.path, s.size_bytes, s.checksum, s.plugin \
    FROM product_index i JOIN stored_files s ON s.id = i.id";

fn optional_text(value: Option<&String>) -> DbValue {
    value.cloned().map_or(DbValue::Null, DbValue::Text)
}

fn optional_number(value: Option<u32>) -> DbValue {
    value.map_or(DbValue::Null, |n| DbValue::Integer(i64::from(n)))
}

impl IndexEntry {
    fn values(&self) -> Vec<DbValue> {
        vec![
            DbValue::text(self.id.clone()),
            optional_text(self.satellite.as_ref()),
            optional_text(self.channel.as_ref()),
            optional_text(self.region.as_ref()),
            DbValue::text(self.product_type.clone()),
            optional_text(self.format.as_ref()),
            DbValue::text(self.status.name()),
            DbValue::text(self.media.name()),
            DbValue::from_time(self.product_time),
            DbValue::from_bool(self.time_from_reception),
            optional_number(self.width),
            optional_number(self.height),
            optional_number(self.bit_depth),
            optional_text(self.reception.as_ref()),
            DbValue::from_time(self.indexed_at),
        ]
    }

    /// Whether `other` has the same attributes (the time of indexing is not an attribute).
    fn same_attributes(&self, other: &Self) -> bool {
        Self {
            indexed_at: other.indexed_at,
            ..self.clone()
        } == *other
    }

    fn from_row(row: &[DbValue]) -> Option<Self> {
        let text = |i: usize| row.get(i).and_then(DbValue::as_str).map(str::to_owned);
        let integer = |i: usize| row.get(i).and_then(DbValue::as_i64);
        let number = |i: usize| integer(i).and_then(|n| u32::try_from(n).ok());
        Some(Self {
            id: text(0)?,
            satellite: text(1),
            channel: text(2),
            region: text(3),
            product_type: text(4)?,
            format: text(5),
            status: ReceptionStatus::from_name(&text(6)?).unwrap_or(ReceptionStatus::Unknown),
            media: Media::from_name(&text(7)?).unwrap_or(Media::Other),
            product_time: time_from_micros(integer(8)?),
            time_from_reception: row.get(9).and_then(DbValue::as_bool)?,
            width: number(10),
            height: number(11),
            bit_depth: number(12),
            reception: text(13),
            indexed_at: time_from_micros(integer(14)?),
        })
    }
}

impl IndexedProduct {
    fn from_row(row: &[DbValue]) -> Option<Self> {
        let size = row.get(17).and_then(DbValue::as_i64)?;
        Some(Self {
            entry: IndexEntry::from_row(row)?,
            area: Area::from_name(row.get(15)?.as_str()?)?,
            path: row.get(16)?.as_str()?.to_owned(),
            size: u64::try_from(size).ok()?,
            checksum: row.get(18)?.as_str()?.to_owned(),
            plugin: row.get(19)?.as_str()?.to_owned(),
        })
    }
}

/// Writes `entry`, inserting or updating the row of its identifier, on the writer thread of the
/// database, waiting for the answer: for a dedicated thread, never a runtime worker. A row with the
/// same attributes is left alone (`Unchanged`), so a second run of re-indexing changes nothing.
///
/// # Errors
///
/// The database error; a constraint error when the file has no reference.
pub fn upsert_blocking(database: &Database, entry: &IndexEntry) -> Result<Upsert, DbError> {
    let mut attempts = 0;
    loop {
        let entry = entry.clone();
        match database.write_blocking(move |session| {
            transaction(session, |session| {
                let existing = query(
                    session,
                    &format!(
                        "SELECT {} FROM product_index WHERE id = ?",
                        ENTRY_COLUMNS.join(", ")
                    ),
                    &[DbValue::text(entry.id.clone())],
                )?;
                let previous = existing.rows.first().and_then(|row| IndexEntry::from_row(row));
                if previous.as_ref().is_some_and(|p| entry.same_attributes(p)) {
                    return Ok(Upsert::Unchanged);
                }
                upsert(
                    session,
                    "product_index",
                    ENTRY_COLUMNS,
                    &["id"],
                    &[entry.values()],
                )?;
                Ok(if previous.is_some() {
                    Upsert::Updated
                } else {
                    Upsert::Inserted
                })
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

/// Changes the reception status of a row (the file is never touched). Returns whether the row
/// exists.
///
/// # Errors
///
/// The database error.
pub fn set_status_blocking(
    database: &Database,
    id: &str,
    status: ReceptionStatus,
) -> Result<bool, DbError> {
    let id = id.to_owned();
    database.write_blocking(move |session| {
        let changed = execute(
            session,
            "UPDATE product_index SET reception_status = ? WHERE id = ? AND reception_status <> ?",
            &[
                DbValue::text(status.name()),
                DbValue::text(id.clone()),
                DbValue::text(status.name()),
            ],
        )?;
        if changed > 0 {
            return Ok(true);
        }
        let rows = query(
            session,
            "SELECT id FROM product_index WHERE id = ?",
            &[DbValue::text(id)],
        )?;
        Ok(!rows.rows.is_empty())
    })
}

/// Deletes the row of `id` from the index; the file and its reference are not touched. Returns
/// whether a row existed.
///
/// # Errors
///
/// The database error.
pub fn remove_blocking(database: &Database, id: &str) -> Result<bool, DbError> {
    let id = id.to_owned();
    database.write_blocking(move |session| {
        Ok(execute(
            session,
            "DELETE FROM product_index WHERE id = ?",
            &[DbValue::text(id)],
        )? > 0)
    })
}

/// Deletes the index row and the file reference of `id`, for a file that no longer exists
/// (re-indexing). No file is touched. Returns whether a reference existed.
///
/// # Errors
///
/// The database error; a constraint error when a derived version still points at the reference.
pub fn forget_blocking(database: &Database, id: &str) -> Result<bool, DbError> {
    let id = id.to_owned();
    database.write_blocking(move |session| {
        transaction(session, |session| {
            execute(
                session,
                "DELETE FROM product_index WHERE id = ?",
                &[DbValue::text(id.clone())],
            )?;
            Ok(execute(
                session,
                "DELETE FROM stored_files WHERE id = ?",
                &[DbValue::text(id)],
            )? > 0)
        })
    })
}

/// The references of the database after `after` (exclusive, by identifier), in identifier order:
/// the identifier, the area and the path. For the walk of re-indexing.
///
/// # Errors
///
/// The database error.
pub fn references_after_blocking(
    database: &Database,
    after: &str,
    limit: u32,
) -> Result<Vec<(String, Area, String)>, DbError> {
    let after = after.to_owned();
    database.read_blocking(move |session| {
        let mut params = vec![DbValue::text(after)];
        params.extend(page_params(limit.clamp(1, 1_000), 0));
        let rows = query(
            session,
            &format!("SELECT id, area, path FROM stored_files WHERE id > ? ORDER BY id{PAGE}"),
            &params,
        )?;
        Ok(rows
            .rows
            .iter()
            .filter_map(|row| {
                Some((
                    row.first()?.as_str()?.to_owned(),
                    Area::from_name(row.get(1)?.as_str()?)?,
                    row.get(2)?.as_str()?.to_owned(),
                ))
            })
            .collect())
    })
}

/// The product with this identifier.
///
/// # Errors
///
/// The database error.
pub async fn get(database: &Database, id: &str) -> Result<Option<IndexedProduct>, DbError> {
    let id = id.to_owned();
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!("{SELECT} WHERE i.id = ?"),
                &[DbValue::text(id)],
            )?;
            Ok(rows.rows.first().and_then(|row| IndexedProduct::from_row(row)))
        })
        .await
}

/// The product with this identifier, for a dedicated thread. Never call it from a runtime worker.
///
/// # Errors
///
/// The database error.
pub fn get_blocking(database: &Database, id: &str) -> Result<Option<IndexedProduct>, DbError> {
    let id = id.to_owned();
    database.read_blocking(move |session| {
        let rows = query(
            session,
            &format!("{SELECT} WHERE i.id = ?"),
            &[DbValue::text(id)],
        )?;
        Ok(rows.rows.first().and_then(|row| IndexedProduct::from_row(row)))
    })
}

/// How many rows the index holds.
///
/// # Errors
///
/// The database error.
pub async fn count(database: &Database) -> Result<u64, DbError> {
    database
        .read(|session| {
            let rows = query(session, "SELECT count(*) FROM product_index", &[])?;
            rows.rows
                .first()
                .and_then(|row| row.first())
                .and_then(DbValue::as_i64)
                .and_then(|n| u64::try_from(n).ok())
                .ok_or(DbError::Failed)
        })
        .await
}

/// The `WHERE` clause and the values of `q`; the clause is made of fixed fragments only.
fn conditions(q: &IndexQuery) -> (String, Vec<DbValue>) {
    let mut clauses: Vec<&'static str> = Vec::new();
    let mut params = Vec::new();
    let mut text = |clause: &'static str, value: &Option<String>| {
        if let Some(value) = value {
            clauses.push(clause);
            params.push(DbValue::text(value.clone()));
        }
    };
    text("i.satellite = ?", &q.satellite);
    text("i.channel = ?", &q.channel);
    text("i.region = ?", &q.region);
    text("i.product_type = ?", &q.product_type);
    text("i.format = ?", &q.format);
    if let Some(status) = q.status {
        clauses.push("i.reception_status = ?");
        params.push(DbValue::text(status.name()));
    }
    if let Some(media) = q.media {
        clauses.push("i.media = ?");
        params.push(DbValue::text(media.name()));
    }
    if let Some(from) = q.from {
        clauses.push("i.product_time >= ?");
        params.push(DbValue::from_time(from));
    }
    if let Some(to) = q.to {
        clauses.push("i.product_time < ?");
        params.push(DbValue::from_time(to));
    }
    if clauses.is_empty() {
        (String::new(), params)
    } else {
        (format!(" WHERE {}", clauses.join(" AND ")), params)
    }
}

/// The `ORDER BY` of `q`: total (the sort, then the time, then the identifier).
fn order_clause(q: &IndexQuery) -> String {
    let direction = if q.descending { "DESC" } else { "ASC" };
    if q.sort == SortKey::Time {
        format!(" ORDER BY i.product_time {direction}, i.id")
    } else {
        format!(
            " ORDER BY (i.{n} IS NULL), {col} {direction}, i.product_time DESC, i.id",
            n = q.sort.column().trim_start_matches("i."),
            col = q.sort.column()
        )
    }
}

/// Where a product stands in a listing: the products before and after it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Neighbors {
    /// The product before it in the order of the listing.
    pub previous: Option<String>,
    /// The product after it in the order of the listing.
    pub next: Option<String>,
    /// Its place in the listing, starting at 1.
    pub position: u64,
    /// How many products the listing holds.
    pub total: u64,
}

/// The neighbors of product `id` in the listing `q` describes (the page and offset of `q` are
/// ignored), in the very order of [`list`]. `None` when the product is not part of the listing
/// (it does not exist or does not match the criteria).
///
/// # Errors
///
/// The database error.
pub async fn neighbors(
    database: &Database,
    q: &IndexQuery,
    id: &str,
) -> Result<Option<Neighbors>, DbError> {
    let (clause, mut params) = conditions(q);
    let order = order_clause(q);
    params.push(DbValue::text(id.to_owned()));
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!(
                    "SELECT n.id, n.previous_id, n.next_id, n.position, n.total FROM (                     SELECT i.id AS id, LAG(i.id) OVER ({order}) AS previous_id,                      LEAD(i.id) OVER ({order}) AS next_id,                      ROW_NUMBER() OVER ({order}) AS position,                      COUNT(*) OVER () AS total FROM product_index i{clause}) n WHERE n.id = ?"
                ),
                &params,
            )?;
            Ok(rows.rows.first().and_then(|row| {
                let text = |i: usize| row.get(i).and_then(DbValue::as_str).map(str::to_owned);
                let number = |i: usize| {
                    row.get(i)
                        .and_then(DbValue::as_i64)
                        .and_then(|n| u64::try_from(n).ok())
                };
                Some(Neighbors {
                    previous: text(1),
                    next: text(2),
                    position: number(3)?,
                    total: number(4)?,
                })
            }))
        })
        .await
}

/// One page of the products that match `q`, with the total over every page. The order is total
/// (the sort, then the time, then the identifier), so paging never repeats or skips a row.
///
/// # Errors
///
/// The database error.
pub async fn list(database: &Database, q: &IndexQuery) -> Result<IndexPage, DbError> {
    let (clause, params) = conditions(q);
    let order = order_clause(q);
    let limit = q.limit.clamp(1, MAX_PAGE);
    let offset = q.offset;
    database
        .read(move |session| {
            let total = query(
                session,
                &format!("SELECT count(*) FROM product_index i{clause}"),
                &params,
            )?
            .rows
            .first()
            .and_then(|row| row.first())
            .and_then(DbValue::as_i64)
            .and_then(|n| u64::try_from(n).ok())
            .ok_or(DbError::Failed)?;
            let mut all = params.clone();
            all.extend(page_params(limit, offset));
            let rows = query(
                session,
                &format!("{SELECT}{clause}{order}{PAGE}"),
                &all,
            )?;
            Ok(IndexPage {
                total,
                items: rows
                    .rows
                    .iter()
                    .filter_map(|row| IndexedProduct::from_row(row))
                    .collect(),
            })
        })
        .await
}
