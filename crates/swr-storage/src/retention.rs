// SPDX-License-Identifier: GPL-3.0-or-later

//! Retention (task 171): the only deleter of received files. Without an enabled policy nothing is
//! ever deleted.
//!
//! - [`evaluate_blocking`] is the one evaluation function: from the stored-file references it
//!   computes, oldest first, the files a policy selects, with their count and total size. The
//!   preview pages through it; a run takes its first batch, removes it, and evaluates again, so
//!   it never trusts a list it computed earlier (nor one a client sent).
//! - [`Retention`] is the scheduler: one low-priority thread that runs the enabled policies at the
//!   configured interval and the runs asked for on demand, in bounded batches, waiting while the
//!   product store has products queued (writes come first), stopping at the next batch boundary
//!   when the policy is disabled or changed.
//! - The removal of one file: its derived versions first, then its metadata record, the file, the
//!   reference (the index row, metadata, history and tile access go with it in the same
//!   transaction) and the cache files (thumbnails and renditions); then the `product removed`
//!   event for the image index. A file whose removal fails keeps its reference; the failure is
//!   recorded and published.
//! - Every run and every removal is recorded (`retention_runs`, `retention_removals`, migration 7)
//!   and published as a [`RetentionEvent`] (the composition root writes them to the Storage log).
//!
//! The action of a policy is a parameter of the run: the selection is shared and the per-file
//! operation is chosen by [`swr_config::RetentionAction`]: `delete` (task 171) removes the file,
//! `compactLossless` (task 223, [`crate::compaction`]) stores an image original again as a
//! smaller lossless file after verifying that its pixels are identical (task 224 adds its own to
//! the same match). The selection of the compaction adds the eligibility of an image (a PNG of 8
//! bits or fewer, not compacted, not left as received before).

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use swr_config::{RetentionAction, RetentionArea, RetentionCriterion, RetentionPolicy};
use swr_core::{
    Counter, ErrorClass, EventBus, StandardState, StateReason, StopToken, ThreadHandle,
    ThreadManager, ThreadRole, ThreadSpec,
};

pub use crate::compaction::{CompactRefusal, Compacted, Compactor, Reduced};

use crate::db::contract::{PAGE, execute, page_params, query, transaction};
use crate::db::value::{micros_from_time, time_from_micros};
use crate::db::{Database, DbError, DbValue};
use crate::files::{ProductRemoved, checksum_of};
use crate::layout::{Area, RECORD_SUFFIX};
use crate::read::is_plain_relative;

/// A file stored less than this long ago is never a candidate: it may still be completed by the
/// store (its metadata record) or indexed.
pub const IN_FLIGHT_GRACE: Duration = Duration::from_mins(10);
/// Files removed per batch of a run; the policy is evaluated again before each batch.
pub const BATCH: u32 = 50;
/// Most items of a preview page.
pub const MAX_PREVIEW_PAGE: u32 = 200;
/// A run stops with `error` after this many failed removals.
pub const MAX_RUN_ERRORS: u64 = 100;
/// Rows read per query of the evaluation walk.
const WALK_CHUNK: u32 = 1_000;
/// Most derived versions removed with one original.
const MAX_DEPENDANTS: u32 = 1_000;
/// Most runs of the history page.
pub const MAX_RUNS_PAGE: u32 = 200;
/// How often the scheduler thread wakes to look for a request or a due run.
const TICK: Duration = Duration::from_millis(250);
/// The longest a run waits for the product store before the next batch.
const BUSY_PAUSE: Duration = Duration::from_millis(200);

/// The directory of each area (the products directory can be relocated).
pub type Directories = Arc<dyn Fn(Area) -> PathBuf + Send + Sync>;
/// Whether product writes are waiting: a run pauses between batches while it is true.
pub type Busy = Arc<dyn Fn() -> bool + Send + Sync>;
/// The policies in force and the interval of the scheduled evaluation, read at each use.
pub type PolicySource = Arc<dyn Fn() -> PolicySet + Send + Sync>;

/// The policies in force.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PolicySet {
    /// By identifier.
    pub policies: BTreeMap<String, RetentionPolicy>,
    /// Interval of the scheduled evaluation.
    pub interval: Duration,
}

impl PolicySet {
    /// The policies and interval of a `storage` section.
    #[must_use]
    pub fn from_storage(storage: &swr_config::Storage) -> Self {
        Self {
            policies: storage.retention_policies.clone(),
            interval: Duration::from_secs(storage.retention_interval_minutes.saturating_mul(60)),
        }
    }

    fn enabled(&self) -> impl Iterator<Item = (&String, &RetentionPolicy)> {
        self.policies.iter().filter(|(_, policy)| policy.enabled)
    }
}

/// The digest of what a policy selects and does (identifier, action, area, selectors and
/// criterion; not its name or its enabled flag): the preview returns it and enabling or running
/// needs it back, so the operator confirms the preview of this exact policy.
#[must_use]
pub fn policy_digest(id: &str, policy: &RetentionPolicy) -> String {
    // The selectors are sets, written in order (the policy keeps them sorted), so the same files
    // always give the same digest. The schedule is not part of it: how often a policy runs does
    // not change what it selects.
    let statuses: Vec<&str> = policy.statuses.iter().map(|status| status.name()).collect();
    let text = format!(
        "{id}\n{}\n{}\n{}\n{}\n{}\n{}",
        policy.action.name(),
        policy.area.name(),
        policy.satellites.join(","),
        policy.product_types.join(","),
        statuses.join(","),
        policy.criterion.describe()
    );
    // The rule selector (task 249) is part of the digest only when set.
    let text = match &policy.rule {
        Some(rule) => format!("{text}\nrule={rule}"),
        None => text,
    };
    checksum_of(text.as_bytes())[..32].to_owned()
}

/// A file a policy selects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// The identifier of its reference.
    pub id: String,
    /// Its area.
    pub area: Area,
    /// Relative to the directory of the area.
    pub path: String,
    /// The size the reference records, in octets.
    pub size: u64,
    /// The time of the product.
    pub product_time: SystemTime,
    /// Satellite, when known.
    pub satellite: Option<String>,
    /// Product type.
    pub product_type: String,
    /// The derived versions that go with it.
    pub dependants: u64,
    /// The size of the file on disk, `None` when it is missing or cannot be read (filled by
    /// [`stat_candidates`]; never estimated).
    pub on_disk: Option<u64>,
}

/// What a policy selects: the count and total size (from the references) and one page.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Evaluation {
    /// How many files it selects.
    pub count: u64,
    /// Their total size, in octets, from the references.
    pub total_bytes: u64,
    /// The page asked for, oldest first.
    pub items: Vec<Candidate>,
    /// For a compaction, what encoding a few of the files in memory says about the saving of all
    /// of them; only the first page of a preview has it.
    pub estimate: Option<Estimate>,
}

/// An estimate of what a compaction would save, from really encoding a few of the files in
/// memory (nothing is written): the preview labels it "estimate from N samples".
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Estimate {
    /// How many files were encoded.
    pub samples: u32,
    /// Octets of those files before.
    pub sample_bytes_before: u64,
    /// Octets of the same files after (a file that would stay as received counts as before).
    pub sample_bytes_after: u64,
    /// The saving the run would have, extended from the samples to everything selected.
    pub saving_bytes: u64,
}

/// What an image must have to be compacted, on top of what every policy selects: a PNG of 8 bits
/// or fewer, not a derived version, not compacted, not left as received by an earlier look, and
/// not already reduced (task 224).
const COMPACTION_ELIGIBLE: &str = " AND p.media = 'image' AND p.format = 'png' \
     AND p.bit_depth <= 8 AND p.reception_status <> 'reduced' AND s.parent_id IS NULL \
     AND s.compacted_at IS NULL AND s.compaction_skipped_at IS NULL";

/// What an image must have to be reduced (task 224), on top of what every policy selects: a PNG or
/// WebP image that is not being received, not already reduced, not a derived version, not looked at
/// and left as received under the same parameters, and that no derived version made in the last 24
/// hours was made from. The three `?` are the key of the parameters and the instant 24 hours ago.
const REDUCTION_ELIGIBLE: &str = " AND p.media = 'image' AND p.format IN ('png', 'webp') \
     AND p.reception_status NOT IN ('reduced', 'in_progress') AND s.parent_id IS NULL \
     AND s.reduction IS NULL \
     AND (s.reduction_skipped_key IS NULL OR s.reduction_skipped_key <> ?) \
     AND NOT EXISTS (SELECT 1 FROM stored_files d WHERE d.parent_id = s.id AND d.stored_at > ?)";
/// The condition added for the lossless encoding, which holds 8 bits.
const REDUCTION_EIGHT_BITS: &str = " AND p.bit_depth <= 8";

/// A reduction leaves alone an image a derived version was made from this recently.
const RECENT_DERIVED: Duration = Duration::from_hours(24);

/// How much is still to be selected for a size or count criterion.
enum Excess {
    /// Every file before the cutoff.
    Unbounded,
    Files(u64),
    Bytes(u64),
}

fn target(policy: &RetentionPolicy) -> (String, Vec<DbValue>) {
    let mut clauses = vec![match policy.area {
        RetentionArea::Products => "s.area = 'products'".to_owned(),
        RetentionArea::Derived => "s.area = 'derived'".to_owned(),
        RetentionArea::All => "s.area IN ('products', 'derived')".to_owned(),
    }];
    let mut params = Vec::new();
    // A set widens the filter (`IN`), it does not add a second path: empty selects all.
    for (column, values) in [
        ("s.satellite", &policy.satellites),
        ("s.product_type", &policy.product_types),
    ] {
        if !values.is_empty() {
            let marks = vec!["?"; values.len()].join(", ");
            clauses.push(format!("{column} IN ({marks})"));
            params.extend(values.iter().cloned().map(DbValue::text));
        }
    }
    // Task 257: by reception status, as the index records it. A file the index does not know
    // (an EMWIN file, a text) has no status and is never selected by one; a product still in
    // progress is protected below whatever the policy says.
    if !policy.statuses.is_empty() {
        let marks = vec!["?"; policy.statuses.len()].join(", ");
        clauses.push(format!(
            "s.id IN (SELECT i.id FROM product_index i WHERE i.reception_status IN ({marks}))"
        ));
        params.extend(
            policy
                .statuses
                .iter()
                .map(|status| DbValue::text(status.name().to_owned())),
        );
    }
    // Task 249: the derived versions one rule of automatic enhanced products made.
    if let Some(rule) = &policy.rule {
        clauses.push("s.id IN (SELECT r.id FROM product_index r WHERE r.rule = ?)".to_owned());
        params.push(DbValue::text(rule.clone()));
    }
    (clauses.join(" AND "), params)
}

fn single_integer(rows: &crate::db::Rows) -> Result<u64, DbError> {
    rows.rows
        .first()
        .and_then(|row| row.first())
        .map(|value| {
            if matches!(value, DbValue::Null) {
                Some(0)
            } else {
                value.as_i64()
            }
        })
        .and_then(|n| n.and_then(|n| u64::try_from(n).ok()))
        .ok_or(DbError::Failed)
}

/// The files `policy` selects at `now`, oldest first (product time, then identifier), with
/// their count and total size, and the page `offset`/`limit` of them. Protected files are never
/// candidates: a file stored less than [`IN_FLIGHT_GRACE`] ago, a product of a reception in
/// progress or of an image still in reception, and a reference whose path is not a plain relative
/// path (it could name a file outside its area). `failed` are files a run could not remove: they
/// are not selected again, and they count as handled for a size or count criterion, so a failure
/// never makes the run remove a newer file instead. For a dedicated thread.
///
/// # Errors
///
/// The database error.
#[allow(clippy::too_many_lines, clippy::implicit_hasher)] // one walk, kept in one place
pub fn evaluate_blocking(
    database: &Database,
    policy: &RetentionPolicy,
    now: SystemTime,
    failed: &HashSet<String>,
    offset: u64,
    limit: u32,
) -> Result<Evaluation, DbError> {
    let policy = policy.clone();
    let failed = failed.clone();
    database.read_blocking(move |session| {
        let (clause, params) = target(&policy);
        let open: HashSet<String> = query(
            session,
            "SELECT id FROM receptions WHERE end_reason IS NULL",
            &[],
        )?
        .rows
        .iter()
        .filter_map(|row| row.first()?.as_str().map(str::to_owned))
        .collect();
        let mut cutoff = None;
        let mut excess = match policy.criterion {
            RetentionCriterion::MaxAge(period) => {
                cutoff = Some(now.checked_sub(period.duration()).unwrap_or(UNIX_EPOCH));
                Excess::Unbounded
            }
            RetentionCriterion::MaxFiles(limit) => {
                let total = single_integer(&query(
                    session,
                    &format!("SELECT count(*) FROM stored_files s WHERE {clause}"),
                    &params,
                )?)?;
                Excess::Files(total.saturating_sub(limit))
            }
            RetentionCriterion::MaxTotalMib(limit) => {
                let total = single_integer(&query(
                    session,
                    &format!("SELECT sum(s.size_bytes) FROM stored_files s WHERE {clause}"),
                    &params,
                )?)?;
                Excess::Bytes(total.saturating_sub(limit.saturating_mul(1 << 20)))
            }
        };
        let mut evaluation = Evaluation::default();
        if matches!(excess, Excess::Files(0) | Excess::Bytes(0)) {
            return Ok(evaluation);
        }
        let in_flight = micros_from_time(now.checked_sub(IN_FLIGHT_GRACE).unwrap_or(UNIX_EPOCH));
        let mut last: Option<(i64, String)> = None;
        'walk: loop {
            let mut sql = format!(
                "SELECT s.id, s.area, s.path, s.size_bytes, s.product_time, s.stored_at, \
                 s.reception, s.satellite, s.product_type, p.reception_status \
                 FROM stored_files s LEFT JOIN product_index p ON p.id = s.id WHERE {clause}"
            );
            let mut values = params.clone();
            match policy.action {
                RetentionAction::CompactLossless => sql.push_str(COMPACTION_ELIGIBLE),
                RetentionAction::Reduce(reduce) => {
                    sql.push_str(REDUCTION_ELIGIBLE);
                    values.push(DbValue::text(crate::compaction::reduce_key(reduce)));
                    values.push(DbValue::Integer(micros_from_time(
                        now.checked_sub(RECENT_DERIVED).unwrap_or(UNIX_EPOCH),
                    )));
                    if reduce.encoding == swr_config::ReduceEncoding::WebpLossless {
                        sql.push_str(REDUCTION_EIGHT_BITS);
                    }
                }
                RetentionAction::Delete => {}
            }
            if let Some(cutoff) = cutoff {
                sql.push_str(" AND s.product_time < ?");
                values.push(DbValue::from_time(cutoff));
            }
            if let Some((time, id)) = &last {
                sql.push_str(" AND (s.product_time > ? OR (s.product_time = ? AND s.id > ?))");
                values.push(DbValue::Integer(*time));
                values.push(DbValue::Integer(*time));
                values.push(DbValue::text(id.clone()));
            }
            sql.push_str(" ORDER BY s.product_time, s.id");
            sql.push_str(PAGE);
            values.extend(page_params(WALK_CHUNK, 0));
            let rows = query(session, &sql, &values)?.rows;
            if rows.is_empty() {
                break;
            }
            for row in &rows {
                let text = |i: usize| row.get(i).and_then(DbValue::as_str).map(str::to_owned);
                let integer = |i: usize| row.get(i).and_then(DbValue::as_i64);
                let (Some(id), Some(time)) = (text(0), integer(4)) else {
                    return Err(DbError::Failed);
                };
                last = Some((time, id.clone()));
                let size = integer(3).and_then(|n| u64::try_from(n).ok()).unwrap_or(0);
                let consume = |excess: &mut Excess| match excess {
                    Excess::Unbounded => false,
                    Excess::Files(n) => {
                        *n = n.saturating_sub(1);
                        *n == 0
                    }
                    Excess::Bytes(n) => {
                        *n = n.saturating_sub(size);
                        *n == 0
                    }
                };
                if failed.contains(&id) {
                    if consume(&mut excess) {
                        break 'walk;
                    }
                    continue;
                }
                let area = text(1).and_then(|name| Area::from_name(&name));
                let path = text(2).unwrap_or_default();
                let protected = area.is_none_or(|area| area == Area::Cache)
                    || !is_plain_relative(&path)
                    || integer(5).is_none_or(|stored| stored > in_flight)
                    || text(6).is_some_and(|reception| open.contains(&reception))
                    || text(9).as_deref() == Some("in_progress");
                let Some(area) = area.filter(|_| !protected) else {
                    continue;
                };
                if evaluation.count >= offset && evaluation.items.len() < limit as usize {
                    evaluation.items.push(Candidate {
                        id,
                        area,
                        path,
                        size,
                        product_time: time_from_micros(time),
                        satellite: text(7),
                        product_type: text(8).unwrap_or_default(),
                        dependants: 0,
                        on_disk: None,
                    });
                }
                evaluation.count += 1;
                evaluation.total_bytes = evaluation.total_bytes.saturating_add(size);
                if consume(&mut excess) {
                    break 'walk;
                }
            }
            if rows.len() < WALK_CHUNK as usize {
                break;
            }
        }
        for item in &mut evaluation.items {
            item.dependants = single_integer(&query(
                session,
                "SELECT count(*) FROM stored_files WHERE parent_id = ?",
                &[DbValue::text(item.id.clone())],
            )?)?;
        }
        Ok(evaluation)
    })
}

/// Fills [`Candidate::on_disk`] of each candidate from the file system: the size of the regular
/// file at its place, `None` when it is missing, is not a regular file or cannot be read.
pub fn stat_candidates(directories: &Directories, items: &mut [Candidate]) {
    for item in items {
        let path = directories(item.area).join(&item.path);
        item.on_disk = fs::symlink_metadata(path)
            .ok()
            .filter(fs::Metadata::is_file)
            .map(|m| m.len());
    }
}

/// What started a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trigger {
    /// The interval elapsed.
    Scheduled,
    /// The operator asked for it.
    Manual,
}

impl Trigger {
    /// The name recorded.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Scheduled => "scheduled",
            Self::Manual => "manual",
        }
    }
}

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing more was selected.
    Completed,
    /// The policy was disabled or changed, or the application stopped.
    Stopped,
    /// Too many removals failed, or the database failed.
    Error,
    /// The application ended during the run (closed at the next start).
    Interrupted,
}

impl Outcome {
    /// The name recorded.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Stopped => "stopped",
            Self::Error => "error",
            Self::Interrupted => "interrupted",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "completed" => Some(Self::Completed),
            "stopped" => Some(Self::Stopped),
            "error" => Some(Self::Error),
            "interrupted" => Some(Self::Interrupted),
            _ => None,
        }
    }
}

/// One run of the history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunRecord {
    /// Identifier.
    pub id: String,
    /// The policy identifier.
    pub policy_id: String,
    /// Its name when the run started.
    pub policy_name: String,
    /// The action.
    pub action: String,
    /// The criterion, `<key>=<limit>`.
    pub criterion: String,
    /// What started it (`scheduled` or `manual`).
    pub trigger: String,
    /// Start.
    pub started_at: SystemTime,
    /// End; `None` while it runs or when an interrupted run left none.
    pub ended_at: Option<SystemTime>,
    /// `None` while it runs.
    pub outcome: Option<Outcome>,
    /// A safe message for a stopped or failed run.
    pub outcome_detail: Option<String>,
    /// Files removed, or files stored again smaller by a compaction.
    pub files_removed: u64,
    /// Octets released (from the references): the size removed, or the size a compaction saved.
    pub bytes_released: u64,
    /// Failed removals.
    pub errors: u64,
    /// Files a compaction left as received (not smaller by enough, or not an image it takes).
    pub files_skipped: u64,
}

const RUN_COLUMNS: &str = "id, policy_id, policy_name, action, criterion, run_trigger, started_at, \
     ended_at, outcome, outcome_detail, files_removed, bytes_released, errors, files_skipped";

impl RunRecord {
    fn from_row(row: &[DbValue]) -> Option<Self> {
        let text = |i: usize| row.get(i).and_then(DbValue::as_str).map(str::to_owned);
        let integer = |i: usize| row.get(i).and_then(DbValue::as_i64);
        let count = |i: usize| integer(i).and_then(|n| u64::try_from(n).ok());
        Some(Self {
            id: text(0)?,
            policy_id: text(1)?,
            policy_name: text(2)?,
            action: text(3)?,
            criterion: text(4)?,
            trigger: text(5)?,
            started_at: time_from_micros(integer(6)?),
            ended_at: integer(7).map(time_from_micros),
            outcome: text(8).and_then(|name| Outcome::from_name(&name)),
            outcome_detail: text(9),
            files_removed: count(10)?,
            bytes_released: count(11)?,
            errors: count(12)?,
            files_skipped: count(13)?,
        })
    }
}

/// A page of the run history (newest first) and the number of runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunPage {
    /// The runs of the page.
    pub items: Vec<RunRecord>,
    /// How many runs there are.
    pub total: u64,
}

/// The runs, newest first, one page.
///
/// # Errors
///
/// The database error.
pub async fn runs(database: &Database, limit: u32, offset: u64) -> Result<RunPage, DbError> {
    database
        .read(move |session| {
            let total =
                single_integer(&query(session, "SELECT count(*) FROM retention_runs", &[])?)?;
            let rows = query(
                session,
                &format!(
                    "SELECT {RUN_COLUMNS} FROM retention_runs \
                     ORDER BY started_at DESC, id DESC{PAGE}"
                ),
                &page_params(limit.clamp(1, MAX_RUNS_PAGE), offset),
            )?;
            Ok(RunPage {
                items: rows
                    .rows
                    .iter()
                    .filter_map(|row| RunRecord::from_row(row))
                    .collect(),
                total,
            })
        })
        .await
}

/// A product type present in the store (task 257): what the retention form offers to choose from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredType {
    /// The product type.
    pub product_type: String,
    /// How many files of it are stored (products and derived versions).
    pub count: u64,
    /// Their size, from the references, in octets.
    pub bytes: u64,
    /// Whether the index knows a file of this type as an image.
    pub image: bool,
}

/// The product types present in the store with their counts and sizes, by name. Only reads; the
/// protected and in-progress files are counted too (they are in the store).
///
/// # Errors
///
/// The database error.
pub async fn stored_types(database: &Database) -> Result<Vec<StoredType>, DbError> {
    database
        .read(move |session| {
            let rows = query(
                session,
                "SELECT s.product_type, count(*), sum(s.size_bytes), \
                 max(CASE WHEN p.media = 'image' THEN 1 ELSE 0 END) \
                 FROM stored_files s LEFT JOIN product_index p ON p.id = s.id \
                 WHERE s.area IN ('products', 'derived') AND s.product_type <> '' \
                 GROUP BY s.product_type ORDER BY s.product_type",
                &[],
            )?;
            Ok(rows
                .rows
                .iter()
                .filter_map(|row| {
                    let integer = |i: usize| {
                        row.get(i)
                            .and_then(DbValue::as_i64)
                            .and_then(|n| u64::try_from(n).ok())
                    };
                    Some(StoredType {
                        product_type: row.first()?.as_str()?.to_owned(),
                        count: integer(1)?,
                        bytes: integer(2).unwrap_or(0),
                        image: integer(3) == Some(1),
                    })
                })
                .collect())
        })
        .await
}

/// The runs, newest first, for a dedicated thread.
///
/// # Errors
///
/// The database error.
pub fn runs_blocking(database: &Database, limit: u32) -> Result<Vec<RunRecord>, DbError> {
    database.read_blocking(move |session| {
        let rows = query(
            session,
            &format!(
                "SELECT {RUN_COLUMNS} FROM retention_runs ORDER BY started_at DESC, id DESC{PAGE}"
            ),
            &page_params(limit.clamp(1, MAX_RUNS_PAGE), 0),
        )?;
        Ok(rows
            .rows
            .iter()
            .filter_map(|row| RunRecord::from_row(row))
            .collect())
    })
}

/// One recorded removal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovalRecord {
    /// The file reference identifier.
    pub file_id: String,
    /// Area name.
    pub area: String,
    /// Relative path.
    pub path: String,
    /// Size in octets.
    pub size: u64,
    /// The original it went with, for a derived version.
    pub dependant_of: Option<String>,
    /// `removed` or `failed`.
    pub outcome: String,
    /// The kind of the failure.
    pub error: Option<String>,
}

/// The removals of a run in their order, at most `limit`, for a dedicated thread.
///
/// # Errors
///
/// The database error.
pub fn removals_blocking(
    database: &Database,
    run: &str,
    limit: u32,
) -> Result<Vec<RemovalRecord>, DbError> {
    let run = run.to_owned();
    database.read_blocking(move |session| {
        let mut params = vec![DbValue::text(run)];
        params.extend(page_params(limit.clamp(1, 10_000), 0));
        let rows = query(
            session,
            &format!(
                "SELECT file_id, area, path, size_bytes, dependant_of, outcome, error \
                 FROM retention_removals WHERE run_id = ? ORDER BY seq{PAGE}"
            ),
            &params,
        )?;
        Ok(rows
            .rows
            .iter()
            .filter_map(|row| {
                let text = |i: usize| row.get(i).and_then(DbValue::as_str).map(str::to_owned);
                Some(RemovalRecord {
                    file_id: text(0)?,
                    area: text(1)?,
                    path: text(2)?,
                    size: u64::try_from(row.get(3)?.as_i64()?).ok()?,
                    dependant_of: text(4),
                    outcome: text(5)?,
                    error: text(6),
                })
            })
            .collect())
    })
}

/// Closes every run left open (the application ended during it) as `interrupted`. Returns how
/// many. The files it removed are recorded; what it did not reach is evaluated again by the next
/// run, and a reference whose file is already gone is removed then.
///
/// # Errors
///
/// The database error.
pub fn recover_interrupted_blocking(database: &Database) -> Result<u64, DbError> {
    database.write_blocking(|session| {
        execute(
            session,
            "UPDATE retention_runs SET outcome = 'interrupted' WHERE outcome IS NULL",
            &[],
        )
    })
}

/// What the retention publishes; the composition root writes each to the Storage log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RetentionEvent {
    /// A run started.
    RunStarted {
        /// Run identifier.
        run: String,
        /// Policy identifier.
        policy: String,
        /// What started it.
        trigger: Trigger,
    },
    /// A file was removed.
    Removed {
        /// Policy identifier.
        policy: String,
        /// The criterion, `<key>=<limit>`.
        criterion: String,
        /// Area name.
        area: &'static str,
        /// Relative path in the area.
        path: String,
        /// Size from the reference, in octets.
        size: u64,
        /// The original it went with, for a derived version.
        dependant_of: Option<String>,
    },
    /// A file could not be removed: it keeps its reference.
    RemovalFailed {
        /// Policy identifier.
        policy: String,
        /// Area name.
        area: &'static str,
        /// Relative path in the area.
        path: String,
        /// The kind of failure (never a path).
        reason: String,
    },
    /// An original was stored again as a smaller lossless file (task 223).
    Compacted {
        /// Policy identifier.
        policy: String,
        /// Relative path in the products area.
        path: String,
        /// Octets before.
        before: u64,
        /// Octets after.
        after: u64,
    },
    /// A file was left as received and is not tried again (a stable reason).
    CompactionSkipped {
        /// Policy identifier.
        policy: String,
        /// Relative path in the products area.
        path: String,
        /// Why.
        reason: &'static str,
    },
    /// A file could not be compacted: it stays as received (a stable reason, never a path).
    CompactionFailed {
        /// Policy identifier.
        policy: String,
        /// Relative path in the products area.
        path: String,
        /// Why.
        reason: &'static str,
    },
    /// The new file did not decode to the pixels of the original: it was discarded and the
    /// original kept (counted as `compaction.verify_failed`).
    VerifyFailed {
        /// Policy identifier.
        policy: String,
        /// Relative path in the products area.
        path: String,
    },
    /// A compaction a stop had cut was settled at the start.
    CompactionRecovered {
        /// Relative path in the products area.
        path: String,
        /// `completed`, `restored` or `unresolved`.
        action: &'static str,
    },
    /// A run ended.
    RunFinished {
        /// The run as recorded.
        record: RunRecord,
    },
    /// Closed at start: runs the previous process left open.
    Recovered {
        /// How many.
        runs: u64,
    },
}

/// Why a request to the retention is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RetentionError {
    /// No policy has this identifier.
    #[error("there is no retention policy with this identifier")]
    UnknownPolicy,
    /// The policy is disabled: it does not run.
    #[error("the retention policy is disabled")]
    PolicyDisabled,
    /// The digest sent is not the one of the policy in force: the preview is outdated.
    #[error("the preview was made for another version of the policy")]
    PreviewOutdated,
    /// A run is in progress or already asked for.
    #[error("a retention run is already in progress")]
    Busy,
    /// The retention is stopped.
    #[error("the retention is stopped")]
    Stopped,
    /// A parameter of a request is not valid (page, policy body).
    #[error("a parameter of the retention request is not valid")]
    InvalidRequest,
    /// The database failed.
    #[error(transparent)]
    Database(#[from] DbError),
}

impl RetentionError {
    /// Stable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownPolicy => "storage.retention_policy_unknown",
            Self::PolicyDisabled => "storage.retention_policy_disabled",
            Self::PreviewOutdated => "storage.retention_preview_outdated",
            Self::Busy => "storage.retention_busy",
            Self::Stopped => "storage.retention_stopped",
            Self::InvalidRequest => "storage.retention_invalid_request",
            Self::Database(error) => error.code(),
        }
    }

    /// Class.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::UnknownPolicy => ErrorClass::NotFound,
            Self::PolicyDisabled | Self::PreviewOutdated | Self::Busy => ErrorClass::Conflict,
            Self::Stopped => ErrorClass::TemporarilyUnavailable,
            Self::InvalidRequest => ErrorClass::InvalidInput,
            Self::Database(error) => error.class(),
        }
    }

    fn safe_message(&self) -> &'static str {
        match self {
            Self::UnknownPolicy => "There is no retention policy with this identifier.",
            Self::PolicyDisabled => "The retention policy is disabled.",
            Self::PreviewOutdated => {
                "The policy changed since its preview; review the preview again."
            }
            Self::Busy => "A retention run is already in progress.",
            Self::Stopped => "The retention is stopped.",
            Self::InvalidRequest => "A parameter of the request is not valid.",
            Self::Database(error) => error.safe_message(),
        }
    }
}

impl From<RetentionError> for swr_core::Error {
    fn from(error: RetentionError) -> Self {
        swr_core::Error::new("storage", error.code(), error.class(), error.safe_message())
            .with_source(error)
    }
}

/// The policy identifier of the history for the deletion of one image by the operator.
pub const MANUAL_DELETION_POLICY: &str = "manual-deletion";
const MANUAL_DELETION_CRITERION: &str = "manual";

/// What the deletion of one image removed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProductDeletion {
    /// Files removed: the image and its derived versions.
    pub files: u64,
    /// Octets released.
    pub bytes: u64,
}

/// Why an image was not deleted.
#[derive(Debug, thiserror::Error)]
pub enum DeleteProductError {
    /// No stored image has this identifier.
    #[error("there is no stored image with this identifier")]
    NotFound,
    /// A file could not be removed: the image keeps its reference.
    #[error("the image could not be removed completely")]
    NotRemoved,
    /// The database failed.
    #[error(transparent)]
    Database(#[from] DbError),
}

/// State reason of a run that failed.
pub const RETENTION_FAILED: &str = "storage.retention_failed";

/// What the retention needs.
#[derive(Clone)]
pub struct RetentionOptions {
    /// The directory of each area.
    pub directories: Directories,
    /// The policies in force.
    pub policies: PolicySource,
    /// Whether product writes are waiting.
    pub busy: Busy,
    /// Where `product removed` is published (the image index subscribes).
    pub removed: EventBus<ProductRemoved>,
    /// Where the runs and removals are published.
    pub events: EventBus<RetentionEvent>,
    /// What encodes an image original again for the `compactLossless` action (task 223); without
    /// it such a policy cannot run.
    pub compactor: Option<Arc<dyn Compactor>>,
}

/// The current state of the retention, from memory.
#[derive(Clone, Debug, PartialEq)]
pub struct RetentionStatus {
    /// `Stopped` with no enabled policy (or after shutdown), `Running` during a run, `Error` after
    /// a run failed, `Available` otherwise.
    pub state: StandardState,
    /// The policy being run.
    pub running: Option<String>,
    /// When the next scheduled evaluation is due, when a policy is enabled.
    pub next_run: Option<SystemTime>,
    /// New files that did not decode to the pixels of their original since the start
    /// (`compaction.verify_failed`).
    pub compaction_verify_failed: u64,
}

struct Shared {
    database: Database,
    options: RetentionOptions,
    running: Mutex<Option<String>>,
    requested: Mutex<Option<String>>,
    failure: Mutex<Option<String>>,
    next_run: Mutex<Option<SystemTime>>,
    stopped: AtomicBool,
    sequence: AtomicU64,
    verify_failed: Counter,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The retention: the scheduler thread and the operations the Web API uses. Cheap to clone.
#[derive(Clone)]
pub struct Retention {
    shared: Arc<Shared>,
    thread: Arc<Mutex<Option<ThreadHandle>>>,
}

impl Retention {
    /// The retention without its thread (tests and the preview): [`Self::start`] adds it.
    #[must_use]
    pub fn new(database: Database, options: RetentionOptions) -> Self {
        Self {
            shared: Arc::new(Shared {
                database,
                options,
                running: Mutex::new(None),
                requested: Mutex::new(None),
                failure: Mutex::new(None),
                next_run: Mutex::new(None),
                stopped: AtomicBool::new(false),
                sequence: AtomicU64::new(0),
                verify_failed: Counter::default(),
            }),
            thread: Arc::new(Mutex::new(None)),
        }
    }

    /// Closes the runs a previous process left open and starts the scheduler thread
    /// (`swr-retention`, low priority). The first scheduled evaluation is one interval after the
    /// start.
    ///
    /// # Errors
    ///
    /// The text of the error when the thread cannot be created.
    pub fn start(
        database: Database,
        options: RetentionOptions,
        threads: &ThreadManager,
    ) -> Result<Self, String> {
        let retention = Self::new(database, options);
        match recover_interrupted_blocking(&retention.shared.database) {
            Ok(runs) if runs > 0 => retention
                .shared
                .options
                .events
                .publish(RetentionEvent::Recovered { runs }),
            // None, or a database that does not serve yet: the runs stay open until the next start.
            _ => {}
        }
        // A compaction a stop cut is finished or undone before anything runs.
        let products = (retention.shared.options.directories)(Area::Products);
        if let Ok(settled) =
            crate::compaction::recover_blocking(&retention.shared.database, &products)
        {
            for item in settled {
                retention
                    .shared
                    .options
                    .events
                    .publish(RetentionEvent::CompactionRecovered {
                        path: item.path,
                        action: item.action,
                    });
            }
        }
        let shared = Arc::clone(&retention.shared);
        let handle = threads
            .spawn(
                ThreadSpec::new("swr-retention", ThreadRole::LowPriority),
                move |stop| {
                    scheduler(&shared, stop);
                    Ok(())
                },
            )
            .map_err(|error| error.to_string())?;
        *lock(&retention.thread) = Some(handle);
        Ok(retention)
    }

    /// The policies in force.
    #[must_use]
    pub fn policies(&self) -> PolicySet {
        (self.shared.options.policies)()
    }

    /// The directory of each area.
    #[must_use]
    pub fn directories(&self) -> Directories {
        Arc::clone(&self.shared.options.directories)
    }

    /// The database.
    #[must_use]
    pub fn database(&self) -> &Database {
        &self.shared.database
    }

    /// The state, from memory.
    #[must_use]
    pub fn status(&self) -> RetentionStatus {
        let shared = &self.shared;
        let running = lock(&shared.running).clone();
        let any_enabled = self.policies().enabled().next().is_some();
        let state = if shared.stopped.load(Ordering::Acquire) {
            StandardState::Stopped
        } else if running.is_some() {
            StandardState::Running
        } else if let Some(message) = lock(&shared.failure).clone() {
            StandardState::Error(StateReason::new(RETENTION_FAILED, message))
        } else if any_enabled {
            StandardState::Available
        } else {
            StandardState::Stopped
        };
        RetentionStatus {
            state,
            running,
            next_run: if any_enabled {
                *lock(&shared.next_run)
            } else {
                None
            },
            compaction_verify_failed: shared.verify_failed.get(),
        }
    }

    /// The preview of policy `id`: what it selects now, one page, with the size of each file on
    /// disk (`None` when it is missing). Changes nothing. For a dedicated thread.
    ///
    /// # Errors
    ///
    /// Unknown policy, or the database error.
    pub fn preview_blocking(
        &self,
        id: &str,
        offset: u64,
        limit: u32,
    ) -> Result<(String, Evaluation), RetentionError> {
        let set = self.policies();
        let policy = set.policies.get(id).ok_or(RetentionError::UnknownPolicy)?;
        let mut evaluation = evaluate_blocking(
            &self.shared.database,
            policy,
            SystemTime::now(),
            &HashSet::new(),
            offset,
            limit.clamp(1, MAX_PREVIEW_PAGE),
        )?;
        stat_candidates(&self.shared.options.directories, &mut evaluation.items);
        if offset == 0 {
            match policy.action {
                RetentionAction::CompactLossless => {
                    evaluation.estimate = estimate_compaction(&self.shared, &evaluation);
                }
                RetentionAction::Reduce(params) => {
                    evaluation.estimate = estimate_reduction(&self.shared, &evaluation, params);
                }
                RetentionAction::Delete => {}
            }
        }
        Ok((policy_digest(id, policy), evaluation))
    }

    /// Checks that `digest` is the one of policy `id` in force.
    ///
    /// # Errors
    ///
    /// Unknown policy, or an outdated preview.
    pub fn check_digest(&self, id: &str, digest: &str) -> Result<RetentionPolicy, RetentionError> {
        let set = self.policies();
        let policy = set.policies.get(id).ok_or(RetentionError::UnknownPolicy)?;
        if policy_digest(id, policy) != digest {
            return Err(RetentionError::PreviewOutdated);
        }
        Ok(policy.clone())
    }

    /// Asks for a run of the enabled policy `id` whose preview had `digest`; the scheduler thread
    /// starts it within a fraction of a second.
    ///
    /// # Errors
    ///
    /// Unknown, disabled or changed policy; a run in progress or already asked for; stopped.
    pub fn request_run(&self, id: &str, digest: &str) -> Result<(), RetentionError> {
        if self.shared.stopped.load(Ordering::Acquire) || lock(&self.thread).is_none() {
            return Err(RetentionError::Stopped);
        }
        let policy = self.check_digest(id, digest)?;
        if !policy.enabled {
            return Err(RetentionError::PolicyDisabled);
        }
        if lock(&self.shared.running).is_some() {
            return Err(RetentionError::Busy);
        }
        let mut requested = lock(&self.shared.requested);
        if requested.is_some() {
            return Err(RetentionError::Busy);
        }
        *requested = Some(id.to_owned());
        Ok(())
    }

    /// Runs policy `id` now on the calling thread (tests and the scheduler), if it is enabled.
    /// `stop` ends it at the next batch boundary.
    ///
    /// # Errors
    ///
    /// Unknown or disabled policy.
    pub fn run_now_blocking(
        &self,
        id: &str,
        trigger: Trigger,
        stop: &StopToken,
    ) -> Result<RunRecord, RetentionError> {
        let set = self.policies();
        let policy = set.policies.get(id).ok_or(RetentionError::UnknownPolicy)?;
        if !policy.enabled {
            return Err(RetentionError::PolicyDisabled);
        }
        Ok(run_policy(&self.shared, id, policy, trigger, stop))
    }

    /// Deletes one stored image the operator chose, with the derived versions made from it, its
    /// files, its index rows and its caches, and records the deletion in the history as a manual
    /// run of the policy `manual-deletion`. Nothing is selected by a policy: the identifier is the
    /// only input; refusing an image still being received is the caller's rule.
    ///
    /// # Errors
    ///
    /// [`DeleteProductError`]: unknown image, a file that could not be removed
    /// (it keeps its reference) or the database.
    pub fn delete_product_blocking(&self, id: &str) -> Result<ProductDeletion, DeleteProductError> {
        let shared = &self.shared;
        let Some(current) = current_reference(&shared.database, id)? else {
            return Err(DeleteProductError::NotFound);
        };
        let started = SystemTime::now();
        let run_id = format!(
            "{:016x}-{}",
            micros_from_time(started),
            shared.sequence.fetch_add(1, Ordering::Relaxed)
        );
        let mut record = RunRecord {
            id: run_id.clone(),
            policy_id: MANUAL_DELETION_POLICY.to_owned(),
            policy_name: "Manual deletion".to_owned(),
            action: RetentionAction::Delete.name().to_owned(),
            criterion: MANUAL_DELETION_CRITERION.to_owned(),
            trigger: Trigger::Manual.name().to_owned(),
            started_at: started,
            ended_at: None,
            outcome: None,
            outcome_detail: None,
            files_removed: 0,
            bytes_released: 0,
            errors: 0,
            files_skipped: 0,
        };
        // Without its record nothing is removed: the audit comes first.
        open_run(&shared.database, &record)?;
        let mut seq = 0_u64;
        let result = remove_tree(
            shared,
            &run_id,
            &mut seq,
            MANUAL_DELETION_POLICY,
            MANUAL_DELETION_CRITERION,
            &current,
            None,
            0,
        );
        record.ended_at = Some(SystemTime::now());
        let outcome = match result {
            Ok((files, bytes)) => {
                record.files_removed = files;
                record.bytes_released = bytes;
                record.outcome = Some(Outcome::Completed);
                Ok(ProductDeletion { files, bytes })
            }
            Err(errors) => {
                record.errors = errors;
                record.outcome = Some(Outcome::Error);
                record.outcome_detail = Some("a file could not be removed".to_owned());
                Err(DeleteProductError::NotRemoved)
            }
        };
        let _ = close_run(&shared.database, &record);
        outcome
    }

    /// Stops the scheduler thread; a run in progress ends at its next batch boundary.
    #[must_use]
    pub fn shutdown(&self, timeout: Duration) -> bool {
        self.shared.stopped.store(true, Ordering::Release);
        let Some(handle) = lock(&self.thread).take() else {
            return true;
        };
        handle.stop();
        handle.join_timeout(timeout).is_some()
    }
}

fn scheduler(shared: &Arc<Shared>, stop: &StopToken) {
    let retention = Retention {
        shared: Arc::clone(shared),
        thread: Arc::new(Mutex::new(None)),
    };
    let mut timetable = Timetable::default();
    while !stop.is_stopped() && !shared.stopped.load(Ordering::Acquire) {
        if let Some(id) = lock(&shared.requested).take() {
            let _ = retention.run_now_blocking(&id, Trigger::Manual, stop);
        }
        let set = (shared.options.policies)();
        for id in timetable.due(&set, SystemTime::now()) {
            if stop.is_stopped() {
                break;
            }
            let _ = retention.run_now_blocking(&id, Trigger::Scheduled, stop);
            timetable.ran(&id, SystemTime::now());
        }
        *lock(&shared.next_run) = timetable.next(&set);
        if stop.wait_timeout(TICK) {
            break;
        }
    }
}

/// When each enabled policy runs next (task 257): every policy at its own interval, counted from
/// the moment the scheduler first saw it enabled, or from its last scheduled run. A policy that is
/// disabled or removed is forgotten, so enabling it again starts a new count. A policy without a
/// schedule of its own uses the interval of the configuration.
#[derive(Debug, Default)]
struct Timetable {
    /// By policy: the start of the current count.
    anchors: std::collections::HashMap<String, SystemTime>,
}

impl Timetable {
    fn interval(set: &PolicySet, policy: &RetentionPolicy) -> Duration {
        policy.schedule.map_or(set.interval, swr_config::Period::duration)
    }

    /// The enabled policies whose interval elapsed at `now`, in identifier order.
    fn due(&mut self, set: &PolicySet, now: SystemTime) -> Vec<String> {
        self.anchors
            .retain(|id, _| set.policies.get(id).is_some_and(|policy| policy.enabled));
        set.enabled()
            .filter(|(id, policy)| {
                let anchor = *self.anchors.entry((*id).clone()).or_insert(now);
                anchor
                    .checked_add(Self::interval(set, policy))
                    .is_none_or(|due| due <= now)
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// A scheduled run of `id` ended at `at`: the next count starts there.
    fn ran(&mut self, id: &str, at: SystemTime) {
        if let Some(anchor) = self.anchors.get_mut(id) {
            *anchor = at;
        }
    }

    /// The earliest next run of any enabled policy; `None` when none is enabled.
    fn next(&self, set: &PolicySet) -> Option<SystemTime> {
        set.enabled()
            .filter_map(|(id, policy)| {
                self.anchors
                    .get(id)?
                    .checked_add(Self::interval(set, policy))
            })
            .min()
    }
}

#[allow(clippy::too_many_lines)] // the run loop and its endings read together
/// A run: evaluate, remove one batch, record, until nothing is selected, the policy is disabled
/// or changed, the thread stops, or too many removals failed.
fn run_policy(
    shared: &Shared,
    id: &str,
    policy: &RetentionPolicy,
    trigger: Trigger,
    stop: &StopToken,
) -> RunRecord {
    let started = SystemTime::now();
    let run_id = format!(
        "{:016x}-{}",
        micros_from_time(started),
        shared.sequence.fetch_add(1, Ordering::Relaxed)
    );
    let digest = policy_digest(id, policy);
    let mut record = RunRecord {
        id: run_id.clone(),
        policy_id: id.to_owned(),
        policy_name: policy.name.clone(),
        action: policy.action.name().to_owned(),
        criterion: policy.criterion.describe(),
        trigger: trigger.name().to_owned(),
        started_at: started,
        ended_at: None,
        outcome: None,
        outcome_detail: None,
        files_removed: 0,
        bytes_released: 0,
        errors: 0,
        files_skipped: 0,
    };
    *lock(&shared.running) = Some(id.to_owned());
    let finish = |mut record: RunRecord, outcome: Outcome, detail: Option<&str>| {
        record.ended_at = Some(SystemTime::now());
        record.outcome = Some(outcome);
        record.outcome_detail = detail.map(str::to_owned);
        let written = close_run(&shared.database, &record);
        *lock(&shared.failure) = match (outcome, written) {
            (Outcome::Error, _) => detail.map(str::to_owned),
            (_, Err(_)) => Some("the retention history could not be written".to_owned()),
            _ => None,
        };
        *lock(&shared.running) = None;
        shared.options.events.publish(RetentionEvent::RunFinished {
            record: record.clone(),
        });
        record
    };
    if open_run(&shared.database, &record).is_err() {
        // Without its record a run removes nothing: the audit comes first.
        return finish(
            record,
            Outcome::Error,
            Some("the database is not available"),
        );
    }
    shared.options.events.publish(RetentionEvent::RunStarted {
        run: run_id.clone(),
        policy: id.to_owned(),
        trigger,
    });
    if matches!(
        policy.action,
        RetentionAction::CompactLossless | RetentionAction::Reduce(_)
    ) && shared.options.compactor.is_none()
    {
        return finish(
            record,
            Outcome::Error,
            Some("the image re-encoding is not available"),
        );
    }
    let mut failed = HashSet::new();
    let mut seq = 0_u64;
    loop {
        // Writes of products come first.
        while (shared.options.busy)() {
            if stop.wait_timeout(BUSY_PAUSE) {
                break;
            }
        }
        if stop.is_stopped() || shared.stopped.load(Ordering::Acquire) {
            return finish(
                record,
                Outcome::Stopped,
                Some("the application is stopping"),
            );
        }
        // Disabling or changing the policy stops the run at the batch boundary.
        let current = (shared.options.policies)();
        match current.policies.get(id) {
            Some(now) if now.enabled && policy_digest(id, now) == digest => {}
            _ => {
                return finish(
                    record,
                    Outcome::Stopped,
                    Some("the policy was disabled or changed"),
                );
            }
        }
        let batch = match evaluate_blocking(
            &shared.database,
            policy,
            SystemTime::now(),
            &failed,
            0,
            BATCH,
        ) {
            Ok(evaluation) => evaluation.items,
            Err(error) => {
                return finish(record, Outcome::Error, Some(error.safe_message()));
            }
        };
        if batch.is_empty() {
            return finish(record, Outcome::Completed, None);
        }
        for candidate in &batch {
            match policy.action {
                RetentionAction::Delete => {
                    let result = remove(shared, &run_id, &mut seq, id, policy, candidate);
                    match result {
                        Ok(Some((files, bytes))) => {
                            record.files_removed += files;
                            record.bytes_released = record.bytes_released.saturating_add(bytes);
                        }
                        Ok(None) => {}
                        Err(errors) => {
                            failed.insert(candidate.id.clone());
                            record.errors += errors;
                        }
                    }
                }
                RetentionAction::CompactLossless | RetentionAction::Reduce(_) => {
                    seq += 1;
                    compact(
                        shared,
                        &run_id,
                        seq,
                        id,
                        policy.action,
                        candidate,
                        &mut record,
                        &mut failed,
                    );
                }
            }
        }
        let _ = update_run(&shared.database, &record);
        if record.errors >= MAX_RUN_ERRORS {
            return finish(
                record,
                Outcome::Error,
                Some("too many files could not be processed"),
            );
        }
    }
}

/// One file of a compaction run: the outcome goes to the counters, the events and `failed` (a
/// file that was not compacted is not selected again by this run).
#[allow(clippy::too_many_arguments)] // the run state the one file needs, none of it worth a struct
fn compact(
    shared: &Shared,
    run: &str,
    seq: u64,
    policy_id: &str,
    action: RetentionAction,
    candidate: &Candidate,
    record: &mut RunRecord,
    failed: &mut HashSet<String>,
) {
    use crate::compaction::{Failure, Job, Outcome as Done};
    let Some(compactor) = shared.options.compactor.as_ref() else {
        return;
    };
    let products = (shared.options.directories)(Area::Products);
    let job = Job {
        database: &shared.database,
        products: &products,
        compactor: compactor.as_ref(),
        run,
        seq,
        policy: policy_id,
    };
    let events = &shared.options.events;
    let policy = policy_id.to_owned();
    let path = candidate.path.clone();
    let outcome = match action {
        RetentionAction::Reduce(params) => {
            let outcome = crate::compaction::reduce_one(&job, &candidate.id, params);
            if matches!(outcome, Ok(Done::Compacted { .. })) {
                // The renditions were made from the original: they are rebuilt from the reduced
                // file when next asked for.
                let cache = (shared.options.directories)(Area::Cache);
                let _ = crate::cache::remove_renditions(&cache, &candidate.id);
                let _ = crate::cache::remove_thumbnails(&cache, &candidate.id);
            }
            outcome
        }
        _ => crate::compaction::compact_one(&job, &candidate.id),
    };
    match outcome {
        Ok(Done::Compacted { before, after }) => {
            record.files_removed += 1;
            record.bytes_released = record
                .bytes_released
                .saturating_add(before.saturating_sub(after));
            events.publish(RetentionEvent::Compacted {
                policy,
                path,
                before,
                after,
            });
        }
        Ok(Done::Skipped(reason)) => {
            record.files_skipped += 1;
            events.publish(RetentionEvent::CompactionSkipped {
                policy,
                path,
                reason,
            });
        }
        Ok(Done::Ineligible) => {}
        Err(Failure::Verify) => {
            shared.verify_failed.add(1);
            record.errors += 1;
            events.publish(RetentionEvent::VerifyFailed { policy, path });
        }
        Err(Failure::Other(reason)) => {
            record.errors += 1;
            events.publish(RetentionEvent::CompactionFailed {
                policy,
                path,
                reason,
            });
        }
    }
    failed.insert(candidate.id.clone());
}

/// Files the preview encodes to estimate a compaction.
const ESTIMATE_SAMPLES: usize = 5;

/// Encodes up to [`ESTIMATE_SAMPLES`] of the files of the first page in memory, spread over it,
/// and extends their saving to everything the policy selects. Nothing is written. `None` when no
/// compactor is configured or no file could be encoded.
fn estimate_compaction(shared: &Shared, evaluation: &Evaluation) -> Option<Estimate> {
    let compactor = shared.options.compactor.as_ref()?;
    let items = &evaluation.items;
    let wanted = items.len().min(ESTIMATE_SAMPLES);
    let products = (shared.options.directories)(Area::Products);
    let mut estimate = Estimate::default();
    for k in 0..wanted {
        let item = &items[k * items.len() / wanted];
        let Ok(Some(path)) = crate::compaction::checked_file(&products, &item.path) else {
            continue;
        };
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let before = bytes.len() as u64;
        if before > crate::compaction::MAX_FILE_BYTES {
            continue;
        }
        let after = match compactor.compact(bytes) {
            Ok(made) => {
                let after = made.bytes.len() as u64;
                // A file that would not save enough stays as received.
                if after.saturating_mul(100)
                    <= before.saturating_mul(100 - crate::compaction::MIN_SAVING_PERCENT)
                {
                    after
                } else {
                    before
                }
            }
            Err(CompactRefusal::Unsupported(_)) => before,
            Err(_) => continue,
        };
        estimate.samples += 1;
        estimate.sample_bytes_before = estimate.sample_bytes_before.saturating_add(before);
        estimate.sample_bytes_after = estimate.sample_bytes_after.saturating_add(after);
    }
    if estimate.samples == 0 || estimate.sample_bytes_before == 0 {
        return None;
    }
    let saved = estimate.sample_bytes_before - estimate.sample_bytes_after;
    let extended = u128::from(evaluation.total_bytes) * u128::from(saved)
        / u128::from(estimate.sample_bytes_before);
    estimate.saving_bytes = u64::try_from(extended).unwrap_or(u64::MAX);
    Some(estimate)
}

/// Like [`estimate_compaction`] for a reduction: encodes up to [`ESTIMATE_SAMPLES`] of the files of
/// the first page as `params` says, in memory, and extends the saving to everything selected.
fn estimate_reduction(
    shared: &Shared,
    evaluation: &Evaluation,
    params: swr_config::ReduceParams,
) -> Option<Estimate> {
    let compactor = shared.options.compactor.as_ref()?;
    let items = &evaluation.items;
    let wanted = items.len().min(ESTIMATE_SAMPLES);
    let products = (shared.options.directories)(Area::Products);
    let mut estimate = Estimate::default();
    for k in 0..wanted {
        let item = &items[k * items.len() / wanted];
        let Ok(Some(path)) = crate::compaction::checked_file(&products, &item.path) else {
            continue;
        };
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let before = bytes.len() as u64;
        if before > crate::compaction::MAX_FILE_BYTES {
            continue;
        }
        let after = match compactor.reduce(bytes, params) {
            Ok(made) => {
                let after = made.bytes.len() as u64;
                if after.saturating_mul(100)
                    <= before.saturating_mul(100 - crate::compaction::MIN_SAVING_PERCENT)
                {
                    after
                } else {
                    before
                }
            }
            Err(CompactRefusal::Unsupported(_)) => before,
            Err(_) => continue,
        };
        estimate.samples += 1;
        estimate.sample_bytes_before = estimate.sample_bytes_before.saturating_add(before);
        estimate.sample_bytes_after = estimate.sample_bytes_after.saturating_add(after);
    }
    if estimate.samples == 0 || estimate.sample_bytes_before == 0 {
        return None;
    }
    let saved = estimate.sample_bytes_before - estimate.sample_bytes_after;
    let extended = u128::from(evaluation.total_bytes) * u128::from(saved)
        / u128::from(estimate.sample_bytes_before);
    estimate.saving_bytes = u64::try_from(extended).unwrap_or(u64::MAX);
    Some(estimate)
}

fn open_run(database: &Database, record: &RunRecord) -> Result<(), DbError> {
    let record = record.clone();
    database.write_blocking(move |session| {
        execute(
            session,
            "INSERT INTO retention_runs (id, policy_id, policy_name, action, criterion, \
             run_trigger, started_at, files_removed, bytes_released, errors) \
             VALUES (?, ?, ?, ?, ?, ?, ?, 0, 0, 0)",
            &[
                DbValue::text(record.id),
                DbValue::text(record.policy_id),
                DbValue::text(record.policy_name),
                DbValue::text(record.action),
                DbValue::text(record.criterion),
                DbValue::text(record.trigger),
                DbValue::from_time(record.started_at),
            ],
        )
        .map(|_| ())
    })
}

fn counters(record: &RunRecord) -> [DbValue; 4] {
    let clamp = |n: u64| DbValue::Integer(i64::try_from(n).unwrap_or(i64::MAX));
    [
        clamp(record.files_removed),
        clamp(record.bytes_released),
        clamp(record.errors),
        clamp(record.files_skipped),
    ]
}

fn update_run(database: &Database, record: &RunRecord) -> Result<(), DbError> {
    let mut params = counters(record).to_vec();
    params.push(DbValue::text(record.id.clone()));
    database.write_blocking(move |session| {
        execute(
            session,
            "UPDATE retention_runs SET files_removed = ?, bytes_released = ?, errors = ?, \
             files_skipped = ? WHERE id = ?",
            &params,
        )
        .map(|_| ())
    })
}

fn close_run(database: &Database, record: &RunRecord) -> Result<(), DbError> {
    let mut params = counters(record).to_vec();
    params.push(record.ended_at.map_or(DbValue::Null, DbValue::from_time));
    params.push(DbValue::text(record.outcome.map_or("error", Outcome::name)));
    params.push(
        record
            .outcome_detail
            .clone()
            .map_or(DbValue::Null, DbValue::Text),
    );
    params.push(DbValue::text(record.id.clone()));
    database.write_blocking(move |session| {
        execute(
            session,
            "UPDATE retention_runs SET files_removed = ?, bytes_released = ?, errors = ?, \
             files_skipped = ?, ended_at = ?, outcome = ?, outcome_detail = ? WHERE id = ?",
            &params,
        )
        .map(|_| ())
    })
}

/// A reference as the removal reads it again.
struct Current {
    id: String,
    area: Area,
    path: String,
    size: u64,
}

fn current_reference(database: &Database, id: &str) -> Result<Option<Current>, DbError> {
    let id = id.to_owned();
    database.read_blocking(move |session| {
        let rows = query(
            session,
            "SELECT id, area, path, size_bytes FROM stored_files WHERE id = ?",
            &[DbValue::text(id)],
        )?;
        Ok(rows.rows.first().and_then(|row| current_from_row(row)))
    })
}

fn current_from_row(row: &[DbValue]) -> Option<Current> {
    Some(Current {
        id: row.first()?.as_str()?.to_owned(),
        area: Area::from_name(row.get(1)?.as_str()?)?,
        path: row.get(2)?.as_str()?.to_owned(),
        size: u64::try_from(row.get(3)?.as_i64()?).ok()?,
    })
}

fn dependants_of(database: &Database, id: &str) -> Result<Vec<Current>, DbError> {
    let id = id.to_owned();
    database.read_blocking(move |session| {
        let mut params = vec![DbValue::text(id)];
        params.extend(page_params(MAX_DEPENDANTS, 0));
        let rows = query(
            session,
            &format!(
                "SELECT id, area, path, size_bytes FROM stored_files WHERE parent_id = ? \
                 ORDER BY id{PAGE}"
            ),
            &params,
        )?;
        Ok(rows
            .rows
            .iter()
            .filter_map(|row| current_from_row(row))
            .collect())
    })
}

/// Removes the candidate and its dependants. `Ok(Some((files, octets)))` when it was removed,
/// `Ok(None)` when its reference was already gone (removed as the dependant of another candidate
/// of the same batch), `Err(failures)` when it or one of its dependants could not be removed (the
/// candidate keeps its reference).
fn remove(
    shared: &Shared,
    run: &str,
    seq: &mut u64,
    policy_id: &str,
    policy: &RetentionPolicy,
    candidate: &Candidate,
) -> Result<Option<(u64, u64)>, u64> {
    let criterion = policy.criterion.describe();
    let Ok(current) = current_reference(&shared.database, &candidate.id) else {
        return Err(1);
    };
    let Some(current) = current else {
        return Ok(None);
    };
    remove_tree(shared, run, seq, policy_id, &criterion, &current, None, 0).map(Some)
}

#[allow(clippy::too_many_arguments)]
fn remove_tree(
    shared: &Shared,
    run: &str,
    seq: &mut u64,
    policy_id: &str,
    criterion: &str,
    file: &Current,
    dependant_of: Option<&str>,
    depth: u32,
) -> Result<(u64, u64), u64> {
    let mut files = 0;
    let mut bytes = 0_u64;
    let mut failures = 0;
    // Derived versions first: their reference names this one.
    match dependants_of(&shared.database, &file.id) {
        Ok(dependants) if depth < 8 => {
            for dependant in &dependants {
                match remove_tree(
                    shared,
                    run,
                    seq,
                    policy_id,
                    criterion,
                    dependant,
                    Some(&file.id),
                    depth + 1,
                ) {
                    Ok((f, b)) => {
                        files += f;
                        bytes = bytes.saturating_add(b);
                    }
                    Err(n) => failures += n,
                }
            }
        }
        // Too deep a chain, or the database failed: the original stays.
        Ok(_) | Err(_) => failures += 1,
    }
    if failures > 0 {
        record_failure(
            shared,
            run,
            seq,
            policy_id,
            file,
            dependant_of,
            "dependant_failed",
        );
        return Err(failures + 1);
    }
    let directory = (shared.options.directories)(file.area);
    if let Err(reason) = remove_files(&directory, &file.path) {
        record_failure(shared, run, seq, policy_id, file, dependant_of, reason);
        return Err(1);
    }
    *seq += 1;
    if forget(&shared.database, run, *seq, file, dependant_of).is_err() {
        // The file is gone and its reference stays: the next run finds it missing and removes
        // the reference then.
        shared
            .options
            .events
            .publish(RetentionEvent::RemovalFailed {
                policy: policy_id.to_owned(),
                area: file.area.name(),
                path: file.path.clone(),
                reason: "reference_not_removed".to_owned(),
            });
        return Err(1);
    }
    let cache = (shared.options.directories)(Area::Cache);
    let _ = crate::cache::remove_renditions(&cache, &file.id);
    let _ = crate::cache::remove_thumbnails(&cache, &file.id);
    shared.options.events.publish(RetentionEvent::Removed {
        policy: policy_id.to_owned(),
        criterion: criterion.to_owned(),
        area: file.area.name(),
        path: file.path.clone(),
        size: file.size,
        dependant_of: dependant_of.map(str::to_owned),
    });
    shared.options.removed.publish(ProductRemoved {
        id: file.id.clone(),
    });
    Ok((files + 1, bytes.saturating_add(file.size)))
}

fn record_failure(
    shared: &Shared,
    run: &str,
    seq: &mut u64,
    policy_id: &str,
    file: &Current,
    dependant_of: Option<&str>,
    reason: &str,
) {
    *seq += 1;
    let values = vec![
        DbValue::text(run),
        DbValue::Integer(i64::try_from(*seq).unwrap_or(i64::MAX)),
        DbValue::from_time(SystemTime::now()),
        DbValue::text(file.id.clone()),
        DbValue::text(file.area.name()),
        DbValue::text(file.path.clone()),
        DbValue::Integer(i64::try_from(file.size).unwrap_or(i64::MAX)),
        dependant_of.map_or(DbValue::Null, DbValue::text),
        DbValue::text("failed"),
        DbValue::text(reason),
    ];
    let _ = shared.database.write_blocking(move |session| {
        crate::db::contract::insert_many(session, "retention_removals", REMOVAL_COLUMNS, &[values])
    });
    shared
        .options
        .events
        .publish(RetentionEvent::RemovalFailed {
            policy: policy_id.to_owned(),
            area: file.area.name(),
            path: file.path.clone(),
            reason: reason.to_owned(),
        });
}

const REMOVAL_COLUMNS: &[&str] = &[
    "run_id",
    "seq",
    "at",
    "file_id",
    "area",
    "path",
    "size_bytes",
    "dependant_of",
    "outcome",
    "error",
];

/// Deletes the index row and the reference of `file` (its metadata, history and tile access go
/// with it) and records the removal, in one transaction.
fn forget(
    database: &Database,
    run: &str,
    seq: u64,
    file: &Current,
    dependant_of: Option<&str>,
) -> Result<(), DbError> {
    let id = file.id.clone();
    let values = vec![
        DbValue::text(run),
        DbValue::Integer(i64::try_from(seq).unwrap_or(i64::MAX)),
        DbValue::from_time(SystemTime::now()),
        DbValue::text(file.id.clone()),
        DbValue::text(file.area.name()),
        DbValue::text(file.path.clone()),
        DbValue::Integer(i64::try_from(file.size).unwrap_or(i64::MAX)),
        dependant_of.map_or(DbValue::Null, DbValue::text),
        DbValue::text("removed"),
        DbValue::Null,
    ];
    database.write_blocking(move |session| {
        transaction(session, |session| {
            execute(
                session,
                "DELETE FROM product_index WHERE id = ?",
                &[DbValue::text(id.clone())],
            )?;
            execute(
                session,
                "DELETE FROM stored_files WHERE id = ?",
                &[DbValue::text(id)],
            )?;
            crate::db::contract::insert_many(
                session,
                "retention_removals",
                REMOVAL_COLUMNS,
                &[values],
            )
            .map(|_| ())
        })
    })
}

/// Removes the file at `relative` in `directory` and its metadata record. A file already missing
/// is not an error (a run interrupted after the file was removed). Refuses a path that is not
/// plain, a symbolic link, something that is not a regular file and a file whose real location is
/// outside the directory. The error is the kind of failure, never a path.
fn remove_files(directory: &Path, relative: &str) -> Result<(), &'static str> {
    if !is_plain_relative(relative) {
        return Err("outside_data_root");
    }
    let path = directory.join(relative);
    let record = PathBuf::from(format!("{}{RECORD_SUFFIX}", path.display()));
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() => return Err("outside_data_root"),
        Ok(metadata) if !metadata.is_file() => return Err("not_a_file"),
        Ok(_) => {
            let (Ok(root), Some(Ok(parent))) = (
                fs::canonicalize(directory),
                path.parent().map(fs::canonicalize),
            ) else {
                return Err("outside_data_root");
            };
            if !parent.starts_with(&root) {
                return Err("outside_data_root");
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(_) => return Err("unreadable"),
    }
    // The record first: a product never stays without the record it was stored with... unless
    // the product itself cannot be removed, which leaves the product and its reference.
    for file in [&record, &path] {
        if let Err(error) = delete_file(file) {
            return Err(match error.kind() {
                io::ErrorKind::PermissionDenied => "permission_denied",
                _ => "io_error",
            });
        }
    }
    Ok(())
}

/// Deletes one regular file (originals are stored read-only); a missing file is not an error.
fn delete_file(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        Ok(metadata) => {
            let mut permissions = metadata.permissions();
            if permissions.readonly() {
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                // On Windows a read-only file cannot be deleted; elsewhere this is harmless.
                fs::set_permissions(path, permissions)?;
            }
        }
    }
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_digest_depends_on_what_the_policy_selects_not_on_its_name_or_flag() {
        let policy = RetentionPolicy {
            name: "a".to_owned(),
            enabled: false,
            action: RetentionAction::Delete,
            area: RetentionArea::Products,
            satellites: Vec::new(),
            product_types: Vec::new(),
            statuses: Vec::new(),
            rule: None,
            criterion: RetentionCriterion::MaxFiles(10),
            schedule: None,
        };
        let digest = policy_digest("p", &policy);
        assert_eq!(digest.len(), 32);
        let renamed = RetentionPolicy {
            name: "b".to_owned(),
            enabled: true,
            ..policy.clone()
        };
        assert_eq!(policy_digest("p", &renamed), digest);
        let other = RetentionPolicy {
            criterion: RetentionCriterion::MaxFiles(11),
            ..policy.clone()
        };
        assert_ne!(policy_digest("p", &other), digest);
        assert_ne!(policy_digest("q", &policy), digest);
        // The sets and the status are part of what it selects; the schedule is not.
        for changed in [
            RetentionPolicy {
                satellites: vec!["goes-19".to_owned()],
                ..policy.clone()
            },
            RetentionPolicy {
                satellites: vec!["goes-18".to_owned(), "goes-19".to_owned()],
                ..policy.clone()
            },
            RetentionPolicy {
                product_types: vec!["emwin-text".to_owned()],
                ..policy.clone()
            },
            RetentionPolicy {
                statuses: vec![swr_config::RetentionStatus::Incomplete],
                ..policy.clone()
            },
        ] {
            assert_ne!(policy_digest("p", &changed), digest, "{changed:?}");
        }
        let rescheduled = RetentionPolicy {
            schedule: Some(swr_config::Period::new(5, swr_config::PeriodUnit::Minutes)),
            ..policy.clone()
        };
        assert_eq!(policy_digest("p", &rescheduled), digest);
    }

    fn timed_set(entries: &[(&str, bool, Option<swr_config::Period>)], interval: Duration) -> PolicySet {
        let policy = |enabled, schedule| RetentionPolicy {
            name: "p".to_owned(),
            enabled,
            action: RetentionAction::Delete,
            area: RetentionArea::Products,
            satellites: Vec::new(),
            product_types: Vec::new(),
            statuses: Vec::new(),
            rule: None,
            criterion: RetentionCriterion::MaxFiles(10),
            schedule,
        };
        PolicySet {
            policies: entries
                .iter()
                .map(|(id, enabled, schedule)| ((*id).to_owned(), policy(*enabled, *schedule)))
                .collect(),
            interval,
        }
    }

    #[test]
    fn each_policy_runs_at_its_own_interval() {
        use swr_config::{Period, PeriodUnit};
        let hour = Duration::from_secs(3600);
        let set = timed_set(
            &[
                ("default", true, None),
                ("often", true, Some(Period::new(5, PeriodUnit::Minutes))),
                ("daily", true, Some(Period::new(1, PeriodUnit::Days))),
                ("off", false, Some(Period::new(5, PeriodUnit::Minutes))),
            ],
            hour,
        );
        let start = UNIX_EPOCH + Duration::from_secs(1_000_000);
        let mut table = Timetable::default();
        // The first sight starts the count: nothing runs at once.
        assert!(table.due(&set, start).is_empty());
        assert_eq!(table.next(&set), Some(start + Duration::from_secs(300)));
        let minute = |n: u64| start + Duration::from_secs(60 * n);
        assert!(table.due(&set, minute(4)).is_empty());
        assert_eq!(table.due(&set, minute(5)), ["often"]);
        table.ran("often", minute(5));
        assert!(table.due(&set, minute(9)).is_empty());
        assert_eq!(table.due(&set, minute(10)), ["often"]);
        table.ran("often", minute(10));
        // The policy without a schedule follows the interval of the configuration.
        assert_eq!(table.due(&set, minute(60)), ["default", "often"]);
        table.ran("default", minute(60));
        table.ran("often", minute(60));
        // `often` was due at minute 65 and was not recorded as run: still due.
        assert_eq!(table.due(&set, minute(119)), ["often"]);
        assert_eq!(table.due(&set, minute(60 * 24)), ["daily", "default", "often"]);
        // A disabled policy never runs and is forgotten.
        assert!(!table.due(&set, minute(60 * 48)).contains(&"off".to_owned()));
    }

    #[test]
    fn a_policy_enabled_again_starts_a_new_count() {
        use swr_config::{Period, PeriodUnit};
        let on = timed_set(&[("p", true, Some(Period::new(10, PeriodUnit::Minutes)))], Duration::ZERO);
        let off = timed_set(&[("p", false, Some(Period::new(10, PeriodUnit::Minutes)))], Duration::ZERO);
        let start = UNIX_EPOCH + Duration::from_secs(1_000_000);
        let mut table = Timetable::default();
        assert!(table.due(&on, start).is_empty());
        assert!(table.due(&off, start + Duration::from_mins(15)).is_empty());
        assert_eq!(table.next(&off), None);
        // Enabled again long after the first count: it must wait its own interval.
        assert!(table.due(&on, start + Duration::from_mins(20)).is_empty());
        assert_eq!(table.due(&on, start + Duration::from_mins(30)), ["p"]);
    }

    #[test]
    fn a_zero_interval_runs_a_policy_at_every_look() {
        let set = timed_set(&[("p", true, None)], Duration::ZERO);
        let mut table = Timetable::default();
        assert_eq!(table.due(&set, UNIX_EPOCH + Duration::from_secs(5)), ["p"]);
    }

    #[test]
    fn a_hostile_path_is_never_removed() {
        let dir = tempfile::tempdir().unwrap();
        let area = dir.path().join("products");
        fs::create_dir_all(&area).unwrap();
        let outside = dir.path().join("outside.txt");
        fs::write(&outside, b"keep").unwrap();
        for hostile in [
            "../outside.txt",
            "/etc/passwd",
            "a/../../outside.txt",
            "C:\\x",
            "",
        ] {
            assert_eq!(
                remove_files(&area, hostile),
                Err("outside_data_root"),
                "{hostile}"
            );
        }
        assert!(outside.exists());
    }

    #[test]
    fn a_read_only_file_and_its_record_are_removed_and_a_missing_one_is_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a/b.png");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, b"x").unwrap();
        fs::write(dir.path().join("a/b.png.record"), b"r").unwrap();
        let mut permissions = fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&file, permissions).unwrap();
        assert_eq!(remove_files(dir.path(), "a/b.png"), Ok(()));
        assert!(!file.exists());
        assert!(!dir.path().join("a/b.png.record").exists());
        assert_eq!(remove_files(dir.path(), "a/b.png"), Ok(()));
        fs::create_dir_all(dir.path().join("a/d")).unwrap();
        assert_eq!(remove_files(dir.path(), "a/d"), Err("not_a_file"));
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_to_a_file_outside_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let area = dir.path().join("products");
        fs::create_dir_all(area.join("x")).unwrap();
        let outside = dir.path().join("outside.txt");
        fs::write(&outside, b"keep").unwrap();
        std::os::unix::fs::symlink(&outside, area.join("x/link.png")).unwrap();
        assert_eq!(remove_files(&area, "x/link.png"), Err("outside_data_root"));
        std::os::unix::fs::symlink(dir.path(), area.join("up")).unwrap();
        assert_eq!(
            remove_files(&area, "up/outside.txt"),
            Err("outside_data_root")
        );
        assert!(outside.exists());
    }
}
