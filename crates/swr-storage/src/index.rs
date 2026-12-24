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
use crate::db::{Database, DbError, DbValue, Session};
use crate::layout::Area;

/// Most rows one page returns, whatever the caller asks.
pub const MAX_PAGE: u32 = 200;
/// Longest value of a text filter, in bytes.
pub const MAX_FILTER_BYTES: usize = 128;
/// Most values one criterion can hold in a query (task 092).
pub const MAX_FILTER_VALUES: usize = 20;
/// Most distinct values one facet or one grouping returns; more is reported as truncated.
pub const MAX_FACET_VALUES: usize = 200;
/// Microseconds in a minute.
const MINUTE_MICROS: i64 = 60_000_000;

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
    /// The original was replaced by a reduced version (task 224): lower resolution and/or lossy
    /// encoding, irreversible. The parameters and what it was are in the reference.
    Reduced,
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
            Self::Reduced => "reduced",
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
            "reduced" => Some(Self::Reduced),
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
    /// The rule of automatic enhanced products that made this derived version (task 249): each rule
    /// is a product line of its own. `None` for a received product and a version made by hand.
    pub rule: Option<String>,
    /// The name the product is shown under when it has neither a rule nor a channel (task 270): the
    /// ABI level 2 product, the recipe of a composite with its channels, the series of an animation,
    /// the name of a weather graphic. Derived once, when the product is indexed, and for display
    /// only; `None` for a product indexed before the column existed.
    pub title: Option<String>,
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
    /// SHA-256 of the bytes as received, once the file was stored again by the lossless compaction
    /// (task 223); the renditions made from the received bytes stay current.
    pub received_checksum: Option<String>,
    /// The satellite profile of the reception that stored the file (the `satellite` of its file
    /// reference), whose images these are not always: the GOES-19 broadcast relays the imagery of
    /// other satellites (task 243). `None` when the product has no satellite profile.
    pub reception_satellite: Option<String>,
    /// The original this product is a derived version of (task 096: an enhanced version listed
    /// beside its original); `None` for a received product.
    pub parent_id: Option<String>,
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

/// The criterion a listing is grouped by (task 092): the products of a group are together, the groups
/// follow one another in the order of their value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupKey {
    /// The UTC day of the product time.
    Date,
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
    /// The rule of automatic enhanced products that made the version (task 249).
    Rule,
}

impl GroupKey {
    /// Stable name used by the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Date => "date",
            Self::Satellite => "satellite",
            Self::Channel => "channel",
            Self::Region => "region",
            Self::ProductType => "type",
            Self::Format => "format",
            Self::Status => "status",
            Self::Rule => "rule",
        }
    }

    /// The key with this stable name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [
            Self::Date,
            Self::Satellite,
            Self::Channel,
            Self::Region,
            Self::ProductType,
            Self::Format,
            Self::Status,
            Self::Rule,
        ]
        .into_iter()
        .find(|key| key.name() == name)
    }

    /// The expression of the group of a row: the column, or the start of the UTC day in
    /// microseconds (integer arithmetic only, the same on every backend).
    fn expression(self) -> &'static str {
        match self {
            Self::Date => "(i.product_time - (i.product_time % 86400000000))",
            Self::Satellite => "i.satellite",
            Self::Channel => "i.channel",
            Self::Region => "i.region",
            Self::ProductType => "i.product_type",
            Self::Format => "i.format",
            Self::Status => "i.reception_status",
            Self::Rule => "i.rule",
        }
    }
}

mod filter;
pub use filter::{IndexFilter, IndexLeaf};

/// One kind of product a restricted listing may hold (task 274): every field that is set must
/// match. A listing with selectors holds the products that match any of them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selector {
    /// The rule of automatic enhanced products that made it; `None`: made by no rule.
    pub rule: Option<String>,
    /// The channel; `None`: any.
    pub channel: Option<String>,
    /// The title; `None`: any.
    pub title: Option<String>,
    /// Product types the product must not have; empty: any.
    pub not_types: Vec<String>,
    /// The product type the product must have (task 392: an animation); `None`: any.
    pub only_type: Option<String>,
}

/// A query of the index: any combination of the criteria, one sort, one page. A criterion with
/// several values matches a product that has any of them; different criteria all apply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexQuery {
    /// Satellite is one of (empty: any).
    pub satellite: Vec<String>,
    /// Channel is one of.
    pub channel: Vec<String>,
    /// Region is one of.
    pub region: Vec<String>,
    /// Product type is one of.
    pub product_type: Vec<String>,
    /// Format is one of.
    pub format: Vec<String>,
    /// Reception status is one of.
    pub status: Vec<ReceptionStatus>,
    /// Made by one of these rules of automatic enhanced products (task 249).
    pub rule: Vec<String>,
    /// Matches one of these selectors (task 274); empty: no restriction.
    pub selection: Vec<Selector>,
    /// A composite filter, combined with every other criterion by `AND` (task 393).
    pub filter: Option<IndexFilter>,
    /// Media equals.
    pub media: Option<Media>,
    /// Received by this reception (task 170).
    pub reception: Option<String>,
    /// Product time at or after.
    pub from: Option<SystemTime>,
    /// Product time before.
    pub to: Option<SystemTime>,
    /// The time of day (UTC) at or after, in minutes from 00:00 (0 to 1 439).
    pub time_of_day_from: Option<u32>,
    /// The time of day (UTC) up to the end of this minute (0 to 1 439).
    pub time_of_day_to: Option<u32>,
    /// Group by: the groups come first, in the order of their value.
    pub group: Option<GroupKey>,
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
            satellite: Vec::new(),
            channel: Vec::new(),
            region: Vec::new(),
            product_type: Vec::new(),
            format: Vec::new(),
            status: Vec::new(),
            rule: Vec::new(),
            selection: Vec::new(),
            filter: None,
            media: None,
            reception: None,
            from: None,
            to: None,
            time_of_day_from: None,
            time_of_day_to: None,
            group: None,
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
    "rule",
    "title",
];

/// Selected from `product_index i JOIN stored_files s`: the entry, then the file and the satellite of
/// the reception that stored it.
const SELECT: &str = "SELECT i.id, i.satellite, i.channel, i.region, i.product_type, i.format, \
    i.reception_status, i.media, i.product_time, i.time_from_reception, i.width, i.height, \
    i.bit_depth, i.reception, i.indexed_at, i.rule, i.title, s.area, s.path, s.size_bytes, s.checksum, s.plugin, \
    s.received_checksum, s.satellite, s.parent_id FROM product_index i JOIN stored_files s ON s.id = i.id";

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
            optional_text(self.rule.as_ref()),
            optional_text(self.title.as_ref()),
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
            rule: text(15),
            title: text(16),
        })
    }
}

impl IndexedProduct {
    fn from_row(row: &[DbValue]) -> Option<Self> {
        let size = row.get(19).and_then(DbValue::as_i64)?;
        Some(Self {
            entry: IndexEntry::from_row(row)?,
            area: Area::from_name(row.get(17)?.as_str()?)?,
            path: row.get(18)?.as_str()?.to_owned(),
            size: u64::try_from(size).ok()?,
            checksum: row.get(20)?.as_str()?.to_owned(),
            plugin: row.get(21)?.as_str()?.to_owned(),
            received_checksum: row.get(22).and_then(DbValue::as_str).map(str::to_owned),
            reception_satellite: row.get(23).and_then(DbValue::as_str).map(str::to_owned),
            parent_id: row.get(24).and_then(DbValue::as_str).map(str::to_owned),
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
    upsert_detailed_blocking(database, entry).map(|(upsert, _)| upsert)
}

/// [`upsert_blocking`], and the row the write replaced (`None` for a new row), so that the caller
/// can tell what changed (task 093: the history records a change of status).
///
/// # Errors
///
/// The database error; a constraint error when the file has no reference.
pub fn upsert_detailed_blocking(
    database: &Database,
    entry: &IndexEntry,
) -> Result<(Upsert, Option<IndexEntry>), DbError> {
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
                let previous = existing
                    .rows
                    .first()
                    .and_then(|row| IndexEntry::from_row(row));
                if previous.as_ref().is_some_and(|p| entry.same_attributes(p)) {
                    return Ok((Upsert::Unchanged, previous));
                }
                upsert(
                    session,
                    "product_index",
                    ENTRY_COLUMNS,
                    &["id"],
                    &[entry.values()],
                )?;
                let upsert = if previous.is_some() {
                    Upsert::Updated
                } else {
                    Upsert::Inserted
                };
                Ok((upsert, previous))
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
            Ok(rows
                .rows
                .first()
                .and_then(|row| IndexedProduct::from_row(row)))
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
        Ok(rows
            .rows
            .first()
            .and_then(|row| IndexedProduct::from_row(row)))
    })
}

/// The image originals (not a derived version) of one satellite and region whose product time is
/// between `from` and `to`, both included, oldest first, at most `limit` (task 104: the files of one
/// scan). The satellite and the region are compared ignoring case and surrounding blanks. For a
/// dedicated thread; never call it from a runtime worker.
///
/// # Errors
///
/// The database error.
pub fn originals_between_blocking(
    database: &Database,
    satellite: &str,
    region: &str,
    from: SystemTime,
    to: SystemTime,
    limit: u32,
) -> Result<Vec<IndexedProduct>, DbError> {
    let params = vec![
        DbValue::text(satellite.trim().to_ascii_lowercase()),
        DbValue::text(region.trim().to_ascii_lowercase()),
        DbValue::text(Media::Image.name()),
        DbValue::from_time(from),
        DbValue::from_time(to),
        DbValue::Integer(i64::from(limit.clamp(1, MAX_PAGE))),
        DbValue::Integer(0),
    ];
    database.read_blocking(move |session| {
        let rows = query(
            session,
            &format!(
                "{SELECT} WHERE lower(trim(i.satellite)) = ? AND lower(trim(i.region)) = ? \
                 AND i.media = ? AND s.parent_id IS NULL AND i.product_time >= ? \
                 AND i.product_time <= ? ORDER BY i.product_time, i.id{PAGE}"
            ),
            &params,
        )?;
        Ok(rows
            .rows
            .iter()
            .filter_map(|row| IndexedProduct::from_row(row))
            .collect())
    })
}

/// The image originals (not a derived version) received by the reception `reception` whose product
/// time is between `from` and `to`, both included, oldest first, at most `limit` (ADR-037: the
/// channel images of one pass, which have no region). For a dedicated thread; never call it from a
/// runtime worker.
///
/// # Errors
///
/// The database error.
pub fn originals_of_reception_blocking(
    database: &Database,
    reception: &str,
    from: SystemTime,
    to: SystemTime,
    limit: u32,
) -> Result<Vec<IndexedProduct>, DbError> {
    let params = vec![
        DbValue::text(reception.to_owned()),
        DbValue::text(Media::Image.name()),
        DbValue::from_time(from),
        DbValue::from_time(to),
        DbValue::Integer(i64::from(limit.clamp(1, MAX_PAGE))),
        DbValue::Integer(0),
    ];
    database.read_blocking(move |session| {
        let rows = query(
            session,
            &format!(
                "{SELECT} WHERE i.reception = ? AND i.media = ? AND s.parent_id IS NULL \
                 AND i.product_time >= ? AND i.product_time <= ? ORDER BY i.product_time, i.id{PAGE}"
            ),
            &params,
        )?;
        Ok(rows
            .rows
            .iter()
            .filter_map(|row| IndexedProduct::from_row(row))
            .collect())
    })
}

/// The derived versions made by the rule `rule` whose primary parent is `parent_id` (task 249: the
/// outputs a re-run of the rule replaces), in identifier order. For a dedicated thread.
///
/// # Errors
///
/// The database error.
pub fn rule_versions_blocking(
    database: &Database,
    rule: &str,
    parent_id: &str,
) -> Result<Vec<String>, DbError> {
    let params = vec![
        DbValue::text(rule.to_owned()),
        DbValue::text(parent_id.to_owned()),
    ];
    database.read_blocking(move |session| {
        let rows = query(
            session,
            "SELECT i.id FROM product_index i JOIN stored_files s ON s.id = i.id \
             WHERE i.rule = ? AND s.parent_id = ? ORDER BY i.id",
            &params,
        )?;
        Ok(rows
            .rows
            .iter()
            .filter_map(|row| Some(row.first()?.as_str()?.to_owned()))
            .collect())
    })
}

/// The image originals (not a derived version) whose product time is in `[from, to]`, oldest first,
/// after the position `after` (the time and identifier of the last row of the previous page), at
/// most `limit` (task 249: the walk of a back-fill). For a dedicated thread.
///
/// # Errors
///
/// The database error.
pub fn originals_in_range_blocking(
    database: &Database,
    from: SystemTime,
    to: SystemTime,
    after: Option<(SystemTime, String)>,
    limit: u32,
) -> Result<Vec<IndexedProduct>, DbError> {
    let mut clauses = vec![
        "i.media = ?".to_owned(),
        "s.parent_id IS NULL".to_owned(),
        "i.product_time >= ?".to_owned(),
        "i.product_time <= ?".to_owned(),
    ];
    let mut params = vec![
        DbValue::text(Media::Image.name()),
        DbValue::from_time(from),
        DbValue::from_time(to),
    ];
    if let Some((time, id)) = after {
        clauses.push("(i.product_time > ? OR (i.product_time = ? AND i.id > ?))".to_owned());
        params.push(DbValue::from_time(time));
        params.push(DbValue::from_time(time));
        params.push(DbValue::text(id));
    }
    params.extend(page_params(limit.clamp(1, MAX_PAGE), 0));
    let sql = format!(
        "{SELECT} WHERE {} ORDER BY i.product_time, i.id{PAGE}",
        clauses.join(" AND ")
    );
    database.read_blocking(move |session| {
        let rows = query(session, &sql, &params)?;
        Ok(rows
            .rows
            .iter()
            .filter_map(|row| IndexedProduct::from_row(row))
            .collect())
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

/// One of the criteria a facet counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Criterion {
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
    /// The rule of automatic enhanced products (task 249).
    Rule,
}

impl Criterion {
    fn column(self) -> &'static str {
        match self {
            Self::Satellite => "i.satellite",
            Self::Channel => "i.channel",
            Self::Region => "i.region",
            Self::ProductType => "i.product_type",
            Self::Format => "i.format",
            Self::Status => "i.reception_status",
            Self::Rule => "i.rule",
        }
    }
}

/// `column IN (?, ?, ...)` with one placeholder per value (fixed fragments only).
fn any_of(
    column: &str,
    values: Vec<DbValue>,
    clauses: &mut Vec<String>,
    params: &mut Vec<DbValue>,
) {
    if values.is_empty() {
        return;
    }
    clauses.push(format!(
        "{column} IN ({})",
        vec!["?"; values.len()].join(", ")
    ));
    params.extend(values);
}

/// The products that match one of `selection`: one fixed fragment per selector, joined by `OR`.
fn selection_clause(selection: &[Selector], clauses: &mut Vec<String>, params: &mut Vec<DbValue>) {
    let mut any = Vec::with_capacity(selection.len());
    for selector in selection {
        let mut all = Vec::with_capacity(4);
        match &selector.rule {
            Some(rule) => {
                all.push("i.rule = ?");
                params.push(DbValue::text(rule.clone()));
            }
            None => all.push("i.rule IS NULL"),
        }
        if let Some(channel) = &selector.channel {
            all.push("i.channel = ?");
            params.push(DbValue::text(channel.clone()));
        }
        if let Some(title) = &selector.title {
            all.push("i.title = ?");
            params.push(DbValue::text(title.clone()));
        }
        for not_type in &selector.not_types {
            all.push("i.product_type <> ?");
            params.push(DbValue::text(not_type.clone()));
        }
        if let Some(only_type) = &selector.only_type {
            all.push("i.product_type = ?");
            params.push(DbValue::text(only_type.clone()));
        }
        any.push(format!("({})", all.join(" AND ")));
    }
    clauses.push(format!("({})", any.join(" OR ")));
}

/// The `WHERE` clause and the values of `q`, leaving out the criterion `skip` (a facet counts the
/// values of a criterion under every other filter); the clause is made of fixed fragments only.
fn conditions_without(q: &IndexQuery, skip: Option<Criterion>) -> (String, Vec<DbValue>) {
    let mut clauses: Vec<String> = Vec::new();
    let mut params = Vec::new();
    let texts = |values: &[String]| {
        values
            .iter()
            .cloned()
            .map(DbValue::Text)
            .collect::<Vec<_>>()
    };
    let wanted = |criterion| skip != Some(criterion);
    if wanted(Criterion::Satellite) {
        any_of(
            "i.satellite",
            texts(&q.satellite),
            &mut clauses,
            &mut params,
        );
    }
    if wanted(Criterion::Channel) {
        any_of("i.channel", texts(&q.channel), &mut clauses, &mut params);
    }
    if wanted(Criterion::Region) {
        any_of("i.region", texts(&q.region), &mut clauses, &mut params);
    }
    if wanted(Criterion::ProductType) {
        any_of(
            "i.product_type",
            texts(&q.product_type),
            &mut clauses,
            &mut params,
        );
    }
    if wanted(Criterion::Format) {
        any_of("i.format", texts(&q.format), &mut clauses, &mut params);
    }
    if wanted(Criterion::Status) {
        let statuses = q.status.iter().map(|s| DbValue::text(s.name())).collect();
        any_of("i.reception_status", statuses, &mut clauses, &mut params);
    }
    if wanted(Criterion::Rule) {
        any_of("i.rule", texts(&q.rule), &mut clauses, &mut params);
    }
    if !q.selection.is_empty() {
        selection_clause(&q.selection, &mut clauses, &mut params);
    }
    if let Some(filter) = &q.filter {
        clauses.push(filter.render(&mut params));
    }
    if let Some(media) = q.media {
        clauses.push("i.media = ?".to_owned());
        params.push(DbValue::text(media.name()));
    }
    if let Some(reception) = &q.reception {
        clauses.push("i.reception = ?".to_owned());
        params.push(DbValue::text(reception.clone()));
    }
    if let Some(from) = q.from {
        clauses.push("i.product_time >= ?".to_owned());
        params.push(DbValue::from_time(from));
    }
    if let Some(to) = q.to {
        clauses.push("i.product_time < ?".to_owned());
        params.push(DbValue::from_time(to));
    }
    if let Some(minute) = q.time_of_day_from {
        clauses.push("(i.product_time % 86400000000) >= ?".to_owned());
        params.push(DbValue::Integer(i64::from(minute) * MINUTE_MICROS));
    }
    if let Some(minute) = q.time_of_day_to {
        clauses.push("(i.product_time % 86400000000) < ?".to_owned());
        params.push(DbValue::Integer((i64::from(minute) + 1) * MINUTE_MICROS));
    }
    if clauses.is_empty() {
        (String::new(), params)
    } else {
        (format!(" WHERE {}", clauses.join(" AND ")), params)
    }
}

/// The `WHERE` clause and the values of `q`.
fn conditions(q: &IndexQuery) -> (String, Vec<DbValue>) {
    conditions_without(q, None)
}

/// Whether the date groups of `q` come newest first: unless the listing is oldest first.
fn newest_group_first(q: &IndexQuery) -> bool {
    q.sort != SortKey::Time || q.descending
}

/// The `ORDER BY` of `q`: total (the group, the sort, then the time, then the identifier). A
/// nullable column sorts `NULL` last.
fn order_clause(q: &IndexQuery) -> String {
    let direction = if q.descending { "DESC" } else { "ASC" };
    let mut parts: Vec<String> = Vec::new();
    if let Some(group) = q.group {
        let expression = group.expression();
        let group_direction = if group == GroupKey::Date && newest_group_first(q) {
            "DESC"
        } else {
            "ASC"
        };
        parts.push(format!("({expression} IS NULL)"));
        parts.push(format!("{expression} {group_direction}"));
    }
    if q.sort == SortKey::Time {
        parts.push(format!("i.product_time {direction}"));
    } else {
        let column = q.sort.column();
        parts.push(format!("({column} IS NULL)"));
        parts.push(format!("{column} {direction}"));
        parts.push("i.product_time DESC".to_owned());
    }
    parts.push("i.id".to_owned());
    format!(" ORDER BY {}", parts.join(", "))
}

/// A value of a criterion and how many products have it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FacetValue {
    /// The value as the index holds it.
    pub value: String,
    /// How many products have it, under the other filters.
    pub count: u64,
}

/// The values one criterion takes under the other filters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facet {
    /// At most [`MAX_FACET_VALUES`] values, the most frequent first.
    pub values: Vec<FacetValue>,
    /// Whether there are more values than the list holds.
    pub truncated: bool,
}

/// The facets of a query (task 092): the values of each enumerated criterion with their counts,
/// each computed under the other criteria, and the earliest and latest product times.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facets {
    /// Satellites.
    pub satellite: Facet,
    /// Channels.
    pub channel: Facet,
    /// Regions.
    pub region: Facet,
    /// Product types.
    pub product_type: Facet,
    /// Formats.
    pub format: Facet,
    /// Reception statuses.
    pub status: Facet,
    /// Rules of automatic enhanced products (task 249).
    pub rule: Facet,
    /// The earliest product time under the criteria and the media; `None` with no product.
    pub earliest: Option<SystemTime>,
    /// The latest product time.
    pub latest: Option<SystemTime>,
}

fn count_of(value: Option<&DbValue>) -> Option<u64> {
    u64::try_from(value?.as_i64()?).ok()
}

/// The facets of `q`. Each criterion is counted under every filter but its own; the earliest and
/// latest times are those of the products that match the criteria and the media, whatever the date
/// range and the time of day say. Counts are of non-empty values: a product without a value
/// (unknown) is in no facet. Paging, sort and grouping are ignored.
///
/// # Errors
///
/// The database error.
pub async fn facets(database: &Database, q: &IndexQuery) -> Result<Facets, DbError> {
    let q = q.clone();
    database
        .read(move |session| {
            let mut result = Facets::default();
            let slots: [(Criterion, &mut Facet); 7] = [
                (Criterion::Satellite, &mut result.satellite),
                (Criterion::Channel, &mut result.channel),
                (Criterion::Region, &mut result.region),
                (Criterion::ProductType, &mut result.product_type),
                (Criterion::Format, &mut result.format),
                (Criterion::Status, &mut result.status),
                (Criterion::Rule, &mut result.rule),
            ];
            for (criterion, facet) in slots {
                let (clause, mut params) = conditions_without(&q, Some(criterion));
                let column = criterion.column();
                let guard = if clause.is_empty() {
                    format!(" WHERE {column} IS NOT NULL")
                } else {
                    format!("{clause} AND {column} IS NOT NULL")
                };
                params.extend(page_params(
                    u32::try_from(MAX_FACET_VALUES + 1).unwrap_or(u32::MAX),
                    0,
                ));
                let rows = query(
                    session,
                    &format!(
                        "SELECT {column}, count(*) FROM product_index i{guard} GROUP BY {column} \
                         ORDER BY count(*) DESC, {column}{PAGE}"
                    ),
                    &params,
                )?;
                facet.truncated = rows.rows.len() > MAX_FACET_VALUES;
                facet.values = rows
                    .rows
                    .iter()
                    .take(MAX_FACET_VALUES)
                    .filter_map(|row| {
                        Some(FacetValue {
                            value: row.first()?.as_str()?.to_owned(),
                            count: count_of(row.get(1))?,
                        })
                    })
                    .collect();
            }
            // The bounds ignore the date range and the time of day.
            let bounds = IndexQuery {
                from: None,
                to: None,
                time_of_day_from: None,
                time_of_day_to: None,
                ..q
            };
            let (clause, params) = conditions(&bounds);
            let rows = query(
                session,
                &format!(
                    "SELECT min(i.product_time), max(i.product_time) FROM product_index i{clause}"
                ),
                &params,
            )?;
            if let Some(row) = rows.rows.first() {
                result.earliest = row.first().and_then(DbValue::as_i64).map(time_from_micros);
                result.latest = row.get(1).and_then(DbValue::as_i64).map(time_from_micros);
            }
            Ok(result)
        })
        .await
}

/// The number of indexed products of one satellite, product type and channel, and the latest
/// product time among them (task 218). A `None` value is unknown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductCount {
    /// The satellite.
    pub satellite: Option<String>,
    /// The product type.
    pub product_type: Option<String>,
    /// The channel.
    pub channel: Option<String>,
    /// How many products.
    pub count: u64,
    /// The latest product time.
    pub latest: Option<SystemTime>,
}

/// Most rows [`counts`] returns.
pub const MAX_COUNT_ROWS: usize = 5_000;

/// The products per satellite, product type and channel with the latest product time, in one
/// `GROUP BY` over the index (the index of the satellite and of the product type serve it), in a
/// fixed order.
///
/// # Errors
///
/// The database error.
pub async fn counts(database: &Database) -> Result<Vec<ProductCount>, DbError> {
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!(
                    "SELECT i.satellite, i.product_type, i.channel, count(*), max(i.product_time)                      FROM product_index i GROUP BY i.satellite, i.product_type, i.channel                      ORDER BY i.satellite, i.product_type, i.channel{PAGE}"
                ),
                &page_params(u32::try_from(MAX_COUNT_ROWS).unwrap_or(u32::MAX), 0),
            )?;
            Ok(rows
                .rows
                .iter()
                .filter_map(|row| {
                    Some(ProductCount {
                        satellite: row.first()?.as_str().map(str::to_owned),
                        product_type: row.get(1)?.as_str().map(str::to_owned),
                        channel: row.get(2)?.as_str().map(str::to_owned),
                        count: count_of(row.get(3))?,
                        latest: row.get(4).and_then(DbValue::as_i64).map(time_from_micros),
                    })
                })
                .collect())
        })
        .await
}

/// Most rows [`latest_per_product`] returns.
pub const MAX_LATEST_ROWS: u32 = 200;

/// The newest indexed image of every product of one satellite: one row per product type, channel
/// and region (task 220), newest time first among equals by identifier, at most
/// [`MAX_LATEST_ROWS`]. The satellite is compared without regard to case; an unknown channel or
/// region is one value of its own.
///
/// # Errors
///
/// The database error.
pub async fn latest_per_product(
    database: &Database,
    satellite: &str,
) -> Result<Vec<IndexEntry>, DbError> {
    let satellite = satellite.to_ascii_lowercase();
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!(
                    "SELECT n.id, n.satellite, n.channel, n.region, n.product_type, n.format,                      n.reception_status, n.media, n.product_time, n.time_from_reception, n.width,                      n.height, n.bit_depth, n.reception, n.indexed_at, n.rule, n.title FROM (                     SELECT i.*, ROW_NUMBER() OVER (PARTITION BY i.product_type, i.channel, i.region, i.rule, i.title                      ORDER BY i.product_time DESC, i.id DESC) AS rn FROM product_index i                      WHERE lower(i.satellite) = ? AND i.media = ?) n WHERE n.rn = 1                      ORDER BY n.product_type, n.channel, n.region, n.rule, n.title{PAGE}"
                ),
                &{
                    let mut params = vec![
                        DbValue::text(satellite),
                        DbValue::text(Media::Image.name()),
                    ];
                    params.extend(page_params(MAX_LATEST_ROWS, 0));
                    params
                },
            )?;
            Ok(rows
                .rows
                .iter()
                .filter_map(|row| IndexEntry::from_row(row))
                .collect())
        })
        .await
}

/// The product a series follows (task 221): the values that name one product. A `None` channel or
/// region selects the products whose value is not known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SeriesKey {
    /// Satellite, compared without regard to case.
    pub satellite: String,
    /// Product type.
    pub product_type: String,
    /// Channel; `None` for the products with no channel.
    pub channel: Option<String>,
    /// Region; `None` for the products with no region.
    pub region: Option<String>,
    /// The rule of automatic enhanced products (task 249); `None` for the products no rule made.
    pub rule: Option<String>,
}

/// The image products of one series with the product time in `[from, to)`, oldest first (task 221):
/// the same satellite, product type, channel and region. At most `max_frames + 1` rows are returned,
/// the newest ones: the one beyond `max_frames` tells the caller that rows were left out.
///
/// # Errors
///
/// The database error.
pub async fn series(
    database: &Database,
    key: &SeriesKey,
    from: SystemTime,
    to: SystemTime,
    max_frames: u32,
) -> Result<Vec<IndexEntry>, DbError> {
    let (sql, params) = series_query(key, from, to, max_frames);
    let mut entries: Vec<IndexEntry> = database
        .read(move |session| series_rows(session, &sql, &params))
        .await?;
    entries.reverse();
    Ok(entries)
}

/// [`series`] for a dedicated thread (task 392: the automatic animation of a rule looks at the
/// frames and at the animations it made before); never call it from a runtime worker.
///
/// # Errors
///
/// The database error.
pub fn series_blocking(
    database: &Database,
    key: &SeriesKey,
    from: SystemTime,
    to: SystemTime,
    max_frames: u32,
) -> Result<Vec<IndexEntry>, DbError> {
    let (sql, params) = series_query(key, from, to, max_frames);
    let mut entries: Vec<IndexEntry> =
        database.read_blocking(move |session| series_rows(session, &sql, &params))?;
    entries.reverse();
    Ok(entries)
}

/// The rows of a series query, newest first.
fn series_rows(
    session: &mut dyn Session,
    sql: &str,
    params: &[DbValue],
) -> Result<Vec<IndexEntry>, DbError> {
    let rows = query(session, sql, params)?;
    Ok(rows
        .rows
        .iter()
        .filter_map(|row| IndexEntry::from_row(row))
        .collect())
}

/// The statement and the values of a series query.
fn series_query(
    key: &SeriesKey,
    from: SystemTime,
    to: SystemTime,
    max_frames: u32,
) -> (String, Vec<DbValue>) {
    let mut clauses = vec![
        "lower(i.satellite) = ?".to_owned(),
        "i.product_type = ?".to_owned(),
        "i.media = ?".to_owned(),
        "i.product_time >= ?".to_owned(),
        "i.product_time < ?".to_owned(),
    ];
    let mut params = vec![
        DbValue::text(key.satellite.to_ascii_lowercase()),
        DbValue::text(key.product_type.clone()),
        DbValue::text(Media::Image.name()),
        DbValue::from_time(from),
        DbValue::from_time(to),
    ];
    for (column, value) in [
        ("i.channel", &key.channel),
        ("i.region", &key.region),
        ("i.rule", &key.rule),
    ] {
        match value {
            Some(value) => {
                clauses.push(format!("{column} = ?"));
                params.push(DbValue::text(value.clone()));
            }
            None => clauses.push(format!("{column} IS NULL")),
        }
    }
    let limit = max_frames.max(1);
    // One more than asked for tells whether anything was left out.
    params.extend(page_params(limit.saturating_add(1), 0));
    let sql = format!(
        "SELECT i.id, i.satellite, i.channel, i.region, i.product_type, i.format, \
         i.reception_status, i.media, i.product_time, i.time_from_reception, i.width, i.height, \
         i.bit_depth, i.reception, i.indexed_at, i.rule, i.title FROM product_index i WHERE {} \
         ORDER BY i.product_time DESC, i.id DESC{PAGE}",
        clauses.join(" AND ")
    );
    (sql, params)
}

/// A group of a grouped listing and how many products it holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    /// The value of the criterion; `None` for products where it is unknown. For the date, the
    /// start of the UTC day in microseconds since 1970, as a decimal number.
    pub value: Option<String>,
    /// How many products of the listing are in the group.
    pub count: u64,
}

/// The groups of the listing `q` describes, in the order of the listing, at most
/// [`MAX_FACET_VALUES`] (the second item says there are more); `None` when `q` has no grouping.
///
/// # Errors
///
/// The database error.
pub async fn groups(
    database: &Database,
    q: &IndexQuery,
) -> Result<Option<(Vec<Group>, bool)>, DbError> {
    let Some(key) = q.group else {
        return Ok(None);
    };
    let (clause, mut params) = conditions(q);
    let expression = key.expression();
    let direction = if key == GroupKey::Date && newest_group_first(q) {
        "DESC"
    } else {
        "ASC"
    };
    params.extend(page_params(
        u32::try_from(MAX_FACET_VALUES + 1).unwrap_or(u32::MAX),
        0,
    ));
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!(
                    "SELECT {expression}, count(*) FROM product_index i{clause} GROUP BY {expression} \
                     ORDER BY ({expression} IS NULL), {expression} {direction}{PAGE}"
                ),
                &params,
            )?;
            let truncated = rows.rows.len() > MAX_FACET_VALUES;
            let groups = rows
                .rows
                .iter()
                .take(MAX_FACET_VALUES)
                .filter_map(|row| {
                    let value = row.first()?;
                    let value = match value {
                        DbValue::Null => None,
                        other => Some(
                            other
                                .as_str()
                                .map(str::to_owned)
                                .or_else(|| other.as_i64().map(|n| n.to_string()))?,
                        ),
                    };
                    Some(Group {
                        value,
                        count: count_of(row.get(1))?,
                    })
                })
                .collect();
            Ok(Some((groups, truncated)))
        })
        .await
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

/// [`list`] for a dedicated thread that may block (the marking of the public gallery walks the
/// products in the window, task 397).
///
/// # Errors
///
/// The database error.
pub fn list_blocking(database: &Database, q: &IndexQuery) -> Result<IndexPage, DbError> {
    let (clause, params) = conditions(q);
    let order = order_clause(q);
    let limit = q.limit.clamp(1, MAX_PAGE);
    let offset = q.offset;
    database.read_blocking(move |session| {
        let mut all = params.clone();
        all.extend(page_params(limit, offset));
        let rows = query(session, &format!("{SELECT}{clause}{order}{PAGE}"), &all)?;
        Ok(IndexPage {
            total: 0,
            items: rows
                .rows
                .iter()
                .filter_map(|row| IndexedProduct::from_row(row))
                .collect(),
        })
    })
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
            let rows = query(session, &format!("{SELECT}{clause}{order}{PAGE}"), &all)?;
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
