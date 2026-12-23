// SPDX-License-Identifier: GPL-3.0-or-later

//! Lossless compaction of an image original (task 223, ADR-021 item 3): the file-level replacement
//! the retention runs for the `compactLossless` action. `swr-storage` is the only module that
//! changes stored files; the encoding itself is a [`Compactor`] the composition root supplies
//! (`swr_image::compaction::ImageCompactor`), because the image code depends on this crate.
//!
//! The original is never lost on a failure. The order of one file:
//!
//! 1. the file is read and its checksum must be the one the reference records;
//! 2. the [`Compactor`] encodes it and has already decoded its own output and compared every pixel;
//!    a result that is not at least 2 % smaller is discarded and the file is marked as not worth
//!    compacting (it is not tried again);
//! 3. a `pending` row of the journal (`retention_compactions`) is written, then the new file is
//!    written beside the original under a hidden name and synchronized, **read back** and checked
//!    again (its checksum, and its decoded pixels against the pixel checksum of the original);
//! 4. the original is renamed to a hidden backup name, the new file takes its place, and **one
//!    transaction** updates the reference (size, checksum, `received_checksum`, `pixel_checksum`,
//!    `compacted_at`), the index format and the product history, and keeps the journal row;
//! 5. the backup is removed and the journal row is closed.
//!
//! The path and the identifier of the file do not change (the identifier derives from the path, and
//! the metadata record and the renditions are named by it); the content is WebP and the index
//! format says so. A crash at any point is settled by [`recover_blocking`] at the next start from
//! the journal: before the transaction the original is restored, after it the backup is removed.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use swr_config::{ReduceEncoding, ReduceParams};

use crate::db::contract::{execute, insert_many, query, transaction};
use crate::db::value::micros_from_time;
use crate::db::{Database, DbError, DbValue};
use crate::files::{checksum_of, checksum_of_file};
use crate::read::is_plain_relative;

/// The least a compacted file must save, per cent: a file that saves less stays as received.
pub const MIN_SAVING_PERCENT: u64 = 2;
/// The largest file the compaction reads, in octets.
pub const MAX_FILE_BYTES: u64 = 96 * 1024 * 1024;
/// The format the index records for a compacted file.
pub const COMPACTED_FORMAT: &str = "webp";

/// Why a compactor did not give a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompactRefusal {
    /// A file the compaction does not take (a reason, stable): left as received, not tried again.
    Unsupported(&'static str),
    /// The new file did not decode to the pixels of the original.
    VerifyFailed,
    /// A failure that may not repeat (a reason, stable).
    Failed(&'static str),
}

/// What a compactor made of one original.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compacted {
    /// The new file, already checked against the original by the compactor.
    pub bytes: Vec<u8>,
    /// The checksum of the decoded pixels, the same for the original and the new file.
    pub pixel_checksum: String,
    /// Bits of each sample of the original.
    pub depth: u8,
    /// The format of the new file (`webp`).
    pub format: &'static str,
}

/// Encodes an image original again, losslessly, and checks it. Supplied by the composition root.
pub trait Compactor: Send + Sync {
    /// The original as a smaller lossless file, after decoding it again and comparing the pixels.
    ///
    /// # Errors
    ///
    /// [`CompactRefusal`].
    fn compact(&self, original: Vec<u8>) -> Result<Compacted, CompactRefusal>;

    /// The checksum of the decoded pixels of the stored file `stored` (either format) for an image
    /// of `depth` bits.
    ///
    /// # Errors
    ///
    /// [`CompactRefusal`].
    fn pixel_checksum(&self, stored: Vec<u8>, depth: u8) -> Result<String, CompactRefusal>;

    /// The original as a reduced version (task 224): downscaled by `params.scale_divisor` and
    /// encoded as `params.encoding` says, and decoded once to check it is readable. Lossy by
    /// design: the pixels are not compared. A compactor without a reducer refuses.
    ///
    /// # Errors
    ///
    /// [`CompactRefusal`].
    fn reduce(&self, original: Vec<u8>, params: ReduceParams) -> Result<Reduced, CompactRefusal> {
        let _ = (original, params);
        Err(CompactRefusal::Unsupported("reduction_unavailable"))
    }
}

/// What a compactor made of one original by reducing it (task 224).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reduced {
    /// The new file, already decoded once by the compactor.
    pub bytes: Vec<u8>,
    /// The format of the new file: `jpeg` or `webp`.
    pub format: &'static str,
    /// Width of the new image.
    pub width: u32,
    /// Height of the new image.
    pub height: u32,
    /// Width of the original.
    pub previous_width: u32,
    /// Height of the original.
    pub previous_height: u32,
    /// Bits per sample of the original.
    pub depth: u8,
    /// Whether the samples went through the display mapping (an original of more than 8 bits).
    pub tone_mapped: bool,
}

/// A file as the compaction reads its reference again before it touches anything.
#[derive(Clone, Debug)]
pub(crate) struct Current {
    pub(crate) id: String,
    pub(crate) path: String,
    pub(crate) size: u64,
    pub(crate) checksum: String,
    pub(crate) format: Option<String>,
    pub(crate) bit_depth: Option<u8>,
    pub(crate) compacted: bool,
    pub(crate) skipped: bool,
    pub(crate) status: String,
    pub(crate) reduced: bool,
    /// The key of the parameters a reduction was left as received under, with its reason.
    pub(crate) reduction_skipped_key: Option<String>,
}

/// The reference of `id` with the format and bit depth of its index row.
pub(crate) fn current_blocking(database: &Database, id: &str) -> Result<Option<Current>, DbError> {
    let id = id.to_owned();
    database.read_blocking(move |session| {
        let rows = query(
            session,
            "SELECT s.id, s.area, s.path, s.size_bytes, s.checksum, s.compacted_at, \
             s.compaction_skipped_at, p.format, p.bit_depth, p.media, p.reception_status, \
             s.reduction, s.reduction_skipped_key \
             FROM stored_files s LEFT JOIN product_index p ON p.id = s.id WHERE s.id = ?",
            &[DbValue::text(id)],
        )?;
        Ok(rows.rows.first().and_then(|row| {
            let text = |i: usize| row.get(i).and_then(DbValue::as_str).map(str::to_owned);
            let integer = |i: usize| row.get(i).and_then(DbValue::as_i64);
            // Only an image of the products area that is not being received.
            if text(1).as_deref() != Some("products")
                || text(9).as_deref() != Some("image")
                || text(10).as_deref() == Some("in_progress")
                || text(10).as_deref() == Some("reduced")
            {
                return None;
            }
            Some(Current {
                id: text(0)?,
                path: text(2)?,
                size: u64::try_from(integer(3)?).ok()?,
                checksum: text(4)?,
                format: text(7),
                bit_depth: integer(8).and_then(|n| u8::try_from(n).ok()),
                compacted: integer(5).is_some(),
                skipped: integer(6).is_some(),
                status: text(10)?,
                reduced: text(11).is_some(),
                reduction_skipped_key: text(12),
            })
        }))
    })
}

/// The hidden name of the new file and of the backup of the original, beside the file.
fn sibling(path: &Path, suffix: &str) -> Option<PathBuf> {
    let name = path.file_name()?.to_str()?;
    Some(path.with_file_name(format!(".{name}{suffix}")))
}

/// The hidden file the new content is written to.
pub const NEW_SUFFIX: &str = ".compacting";
/// The hidden file the original waits in while the reference is updated.
pub const BACKUP_SUFFIX: &str = ".original";

/// Checks that `relative` names a regular file inside `directory` and returns where it is: not a
/// path that leaves the area, not a symbolic link, and not a file whose parent resolves outside.
pub(crate) fn checked_file(
    directory: &Path,
    relative: &str,
) -> Result<Option<PathBuf>, &'static str> {
    if !is_plain_relative(relative) {
        return Err("outside_data_root");
    }
    let path = directory.join(relative);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err("outside_data_root"),
        Ok(metadata) if !metadata.is_file() => Err("not_a_file"),
        Ok(_) => {
            let (Ok(root), Some(Ok(parent))) = (
                fs::canonicalize(directory),
                path.parent().map(fs::canonicalize),
            ) else {
                return Err("outside_data_root");
            };
            if parent.starts_with(&root) {
                Ok(Some(path))
            } else {
                Err("outside_data_root")
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(_) => Err("unreadable"),
    }
}

/// What came of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Stored again, smaller.
    Compacted {
        /// Octets before.
        before: u64,
        /// Octets after.
        after: u64,
    },
    /// Left as received (a stable reason), not tried again.
    Skipped(&'static str),
    /// Left as received because the file is not eligible any more (changed since the evaluation).
    Ineligible,
}

/// Why a file was not compacted although it should have been; it stays as received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// The new file did not verify.
    Verify,
    /// Another failure (a stable reason, never a path).
    Other(&'static str),
}

impl Failure {
    /// The reason recorded.
    #[must_use]
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Verify => "verify_failed",
            Self::Other(reason) => reason,
        }
    }
}

/// What one run passes to [`compact_one`].
pub(crate) struct Job<'a> {
    pub(crate) database: &'a Database,
    pub(crate) products: &'a Path,
    pub(crate) compactor: &'a dyn Compactor,
    pub(crate) run: &'a str,
    pub(crate) seq: u64,
    pub(crate) policy: &'a str,
}

/// Compacts the file `id` (the order of the module documentation). The original is never removed
/// before the new file is in place and the reference says so.
#[allow(clippy::too_many_lines)] // the steps of one replacement read together, in order
pub(crate) fn compact_one(job: &Job<'_>, id: &str) -> Result<Outcome, Failure> {
    let db = |_: DbError| Failure::Other("database_error");
    let Some(current) = current_blocking(job.database, id).map_err(db)? else {
        return Ok(Outcome::Ineligible);
    };
    if current.compacted
        || current.skipped
        || current.format.as_deref() != Some("png")
        || current.bit_depth.is_none_or(|depth| depth > 8)
    {
        return Ok(Outcome::Ineligible);
    }
    let depth = current.bit_depth.unwrap_or(8);
    let Some(path) = checked_file(job.products, &current.path).map_err(Failure::Other)? else {
        return Err(Failure::Other("file_missing"));
    };
    let (Some(temp), Some(backup)) = (sibling(&path, NEW_SUFFIX), sibling(&path, BACKUP_SUFFIX))
    else {
        return Err(Failure::Other("invalid_name"));
    };
    let metadata = fs::metadata(&path).map_err(|_| Failure::Other("unreadable"))?;
    if metadata.len() != current.size {
        return Err(Failure::Other("size_mismatch"));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return skip(job, &current, "too_large").map_err(db);
    }
    let original = fs::read(&path).map_err(|_| Failure::Other("unreadable"))?;
    // What is compacted is exactly what was received: a file that no longer matches its checksum
    // is damaged or was changed, and is left alone.
    if checksum_of(&original) != current.checksum {
        return Err(Failure::Other("checksum_mismatch"));
    }
    let before = current.size;
    let made = match job.compactor.compact(original) {
        Ok(made) => made,
        Err(CompactRefusal::Unsupported(reason)) => return skip(job, &current, reason).map_err(db),
        Err(CompactRefusal::VerifyFailed) => {
            let _ = skip(job, &current, "verify_failed");
            return Err(Failure::Verify);
        }
        Err(CompactRefusal::Failed(reason)) => return Err(Failure::Other(reason)),
    };
    let after = made.bytes.len() as u64;
    // At least MIN_SAVING_PERCENT smaller, or it stays as received.
    if after.saturating_mul(100) > before.saturating_mul(100 - MIN_SAVING_PERCENT) {
        return skip(job, &current, "not_smaller").map_err(db);
    }
    let files = Files {
        path: &path,
        temp: &temp,
        backup: &backup,
    };
    install(
        job,
        &current,
        &files,
        &made.bytes,
        Change::Compact {
            pixel_checksum: made.pixel_checksum,
            depth,
        },
    )
}

/// The three names of one replacement: the file, the hidden new file and the hidden backup.
struct Files<'a> {
    path: &'a Path,
    temp: &'a Path,
    backup: &'a Path,
}

/// What a replacement changes besides the bytes.
enum Change {
    /// The lossless compaction: the pixels are the same, verified.
    Compact { pixel_checksum: String, depth: u8 },
    /// The reduction (task 224): lossy, only readable is verified.
    Reduce(Box<ReductionRecord>),
}

/// What the reference keeps of a reduction (the `reduction` column, as JSON).
struct ReductionRecord {
    params: ReduceParams,
    reduced: Reduced,
    previous_bytes: u64,
    previous_checksum: String,
    previous_status: String,
    previous_format: Option<String>,
}

/// Writes `bytes` beside the original, checks what was written, swaps it in and updates the
/// reference in one transaction; the original comes back on any failure (the order of the module
/// documentation, steps 3 to 5).
fn install(
    job: &Job<'_>,
    current: &Current,
    files: &Files<'_>,
    bytes: &[u8],
    change: Change,
) -> Result<Outcome, Failure> {
    let (path, temp, backup) = (files.path, files.temp, files.backup);
    let before = current.size;
    let after = bytes.len() as u64;
    let after_checksum = checksum_of(bytes);
    journal_open(job, current, after, &after_checksum)
        .map_err(|_: DbError| Failure::Other("database_error"))?;
    let fail = |reason: &'static str| {
        let _ = journal_close(job, "failed", reason);
        Failure::Other(reason)
    };
    if backup.exists() || temp.exists() {
        // Left by something this journal does not know: do not write over it.
        return Err(fail("leftover_file"));
    }
    if write_new(temp, bytes).is_err() {
        let _ = fs::remove_file(temp);
        return Err(fail("write_failed"));
    }
    // Read back what was written and check it again (a compaction as pixels).
    let read_back = fs::read(temp)
        .ok()
        .filter(|written| checksum_of(written) == after_checksum);
    match (&change, read_back) {
        (_, None) => {
            let _ = fs::remove_file(temp);
            return Err(fail("write_failed"));
        }
        (
            Change::Compact {
                pixel_checksum,
                depth,
            },
            Some(written),
        ) => match job.compactor.pixel_checksum(written, *depth) {
            Ok(checksum) if checksum == *pixel_checksum => {}
            Err(CompactRefusal::Failed(reason)) => {
                let _ = fs::remove_file(temp);
                return Err(fail(reason));
            }
            _ => {
                let _ = fs::remove_file(temp);
                fail_verified(job, &current.id);
                return Err(Failure::Verify);
            }
        },
        (Change::Reduce(_), Some(_)) => {}
    }
    // The swap: the original waits in its hidden backup until the reference says otherwise.
    if fs::rename(path, backup).is_err() {
        let _ = fs::remove_file(temp);
        return Err(fail("swap_failed"));
    }
    if fs::rename(temp, path).is_err() {
        let _ = fs::rename(backup, path);
        let _ = fs::remove_file(temp);
        return Err(fail("swap_failed"));
    }
    let update = Update {
        id: current.id.clone(),
        before,
        after,
        checksum_before: current.checksum.clone(),
        checksum_after: after_checksum,
        change,
    };
    if commit(job, &update, current).is_err() {
        // The reference did not change: the original comes back.
        let _ = delete_file(path);
        let _ = fs::rename(backup, path);
        return Err(fail("reference_not_updated"));
    }
    mark_read_only(path);
    // The original bytes are no longer needed; a failure here leaves the backup for the next
    // start (the journal row is still `pending`).
    if delete_file(backup).is_ok() {
        let _ = journal_close(job, "compacted", "");
    }
    Ok(Outcome::Compacted { before, after })
}

/// The key of the parameters of a reduction, for the mark of a file left as received.
pub(crate) fn reduce_key(params: ReduceParams) -> String {
    match params.encoding {
        ReduceEncoding::Jpeg(quality) => format!("{}|jpeg|{quality}", params.scale_divisor),
        ReduceEncoding::WebpLossless => format!("{}|webpLossless", params.scale_divisor),
    }
}

/// Whether the reference `current` is one a reduction takes: an image stored as PNG or WebP, not
/// reduced, not looked at before under these parameters, and (with the lossless encoding) of 8 bits
/// or fewer.
fn reduce_eligible(current: &Current, params: ReduceParams) -> bool {
    !current.reduced
        && matches!(current.format.as_deref(), Some("png" | "webp"))
        && current.reduction_skipped_key.as_deref() != Some(reduce_key(params).as_str())
        && !(params.encoding == ReduceEncoding::WebpLossless
            && current.bit_depth.is_none_or(|depth| depth > 8))
}

/// Reduces the file `id` as `params` says (task 224), by the same replacement as a compaction: the
/// original is never removed before the new file is in place and the reference says so. What
/// was replaced is recorded in the reference (`reduction`).
pub(crate) fn reduce_one(
    job: &Job<'_>,
    id: &str,
    params: ReduceParams,
) -> Result<Outcome, Failure> {
    let db = |_: DbError| Failure::Other("database_error");
    let Some(current) = current_blocking(job.database, id).map_err(db)? else {
        return Ok(Outcome::Ineligible);
    };
    if !reduce_eligible(&current, params) {
        return Ok(Outcome::Ineligible);
    }
    let Some(path) = checked_file(job.products, &current.path).map_err(Failure::Other)? else {
        return Err(Failure::Other("file_missing"));
    };
    let (Some(temp), Some(backup)) = (sibling(&path, NEW_SUFFIX), sibling(&path, BACKUP_SUFFIX))
    else {
        return Err(Failure::Other("invalid_name"));
    };
    let metadata = fs::metadata(&path).map_err(|_| Failure::Other("unreadable"))?;
    if metadata.len() != current.size {
        return Err(Failure::Other("size_mismatch"));
    }
    if metadata.len() > MAX_FILE_BYTES {
        return skip_reduction(job, &current, params, "too_large").map_err(db);
    }
    let original = fs::read(&path).map_err(|_| Failure::Other("unreadable"))?;
    if checksum_of(&original) != current.checksum {
        return Err(Failure::Other("checksum_mismatch"));
    }
    let before = current.size;
    let made = match job.compactor.reduce(original, params) {
        Ok(made) => made,
        Err(CompactRefusal::Unsupported(reason)) => {
            return skip_reduction(job, &current, params, reason).map_err(db);
        }
        Err(CompactRefusal::VerifyFailed) => {
            let _ = skip_reduction(job, &current, params, "unreadable_result");
            return Err(Failure::Verify);
        }
        Err(CompactRefusal::Failed(reason)) => return Err(Failure::Other(reason)),
    };
    let after = made.bytes.len() as u64;
    // A reduced version that does not save at least MIN_SAVING_PERCENT is not worth the loss.
    if after.saturating_mul(100) > before.saturating_mul(100 - MIN_SAVING_PERCENT) {
        return skip_reduction(job, &current, params, "not_smaller").map_err(db);
    }
    let files = Files {
        path: &path,
        temp: &temp,
        backup: &backup,
    };
    let bytes = made.bytes.clone();
    let record = ReductionRecord {
        params,
        reduced: made,
        previous_bytes: before,
        previous_checksum: current.checksum.clone(),
        previous_status: current.status.clone(),
        previous_format: current.format.clone(),
    };
    install(
        job,
        &current,
        &files,
        &bytes,
        Change::Reduce(Box::new(record)),
    )
}

/// Records a file a reduction left as received under these parameters.
fn skip_reduction(
    job: &Job<'_>,
    current: &Current,
    params: ReduceParams,
    reason: &'static str,
) -> Result<Outcome, DbError> {
    let values = vec![
        DbValue::text(job.run),
        count(job.seq),
        DbValue::from_time(SystemTime::now()),
        DbValue::text(current.id.clone()),
        DbValue::text("products"),
        DbValue::text(current.path.clone()),
        count(current.size),
        DbValue::Null,
        DbValue::text(current.checksum.clone()),
        DbValue::Null,
        DbValue::text("skipped"),
        DbValue::text(reason),
    ];
    let (id, now, key) = (
        current.id.clone(),
        micros_from_time(SystemTime::now()),
        reduce_key(params),
    );
    job.database.write_blocking(move |session| {
        transaction(session, |session| {
            execute(
                session,
                "UPDATE stored_files SET reduction_skipped_at = ?, reduction_skipped = ?, \
                 reduction_skipped_key = ? WHERE id = ?",
                &[
                    DbValue::Integer(now),
                    DbValue::text(reason),
                    DbValue::text(key),
                    DbValue::text(id),
                ],
            )?;
            insert_many(session, "retention_compactions", JOURNAL_COLUMNS, &[values]).map(|_| ())
        })
    })?;
    Ok(Outcome::Skipped(reason))
}

fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Read-only, as every original (best effort: the file is complete and in place).
fn mark_read_only(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        let mut permissions = meta.permissions();
        permissions.set_readonly(true);
        let _ = fs::set_permissions(path, permissions);
    }
}

/// Deletes one regular file, clearing its read-only flag first; a missing file is not an error.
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
                fs::set_permissions(path, permissions)?;
            }
        }
    }
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

const JOURNAL_COLUMNS: &[&str] = &[
    "run_id",
    "seq",
    "at",
    "file_id",
    "area",
    "path",
    "size_before",
    "size_after",
    "checksum_before",
    "checksum_after",
    "outcome",
    "detail",
];

fn count(n: u64) -> DbValue {
    DbValue::Integer(i64::try_from(n).unwrap_or(i64::MAX))
}

/// Records a file left as received, not to be tried again.
fn skip(job: &Job<'_>, current: &Current, reason: &'static str) -> Result<Outcome, DbError> {
    let values = vec![
        DbValue::text(job.run),
        count(job.seq),
        DbValue::from_time(SystemTime::now()),
        DbValue::text(current.id.clone()),
        DbValue::text("products"),
        DbValue::text(current.path.clone()),
        count(current.size),
        DbValue::Null,
        DbValue::text(current.checksum.clone()),
        DbValue::Null,
        DbValue::text("skipped"),
        DbValue::text(reason),
    ];
    let (id, now) = (current.id.clone(), micros_from_time(SystemTime::now()));
    job.database.write_blocking(move |session| {
        transaction(session, |session| {
            mark_skipped(session, &id, now, reason)?;
            insert_many(session, "retention_compactions", JOURNAL_COLUMNS, &[values]).map(|_| ())
        })
    })?;
    Ok(Outcome::Skipped(reason))
}

/// Marks the file as looked at and left as received, so it is not tried again.
fn mark_skipped(
    session: &mut dyn crate::db::Session,
    id: &str,
    at: i64,
    reason: &str,
) -> Result<(), DbError> {
    execute(
        session,
        "UPDATE stored_files SET compaction_skipped_at = ?, compaction_skipped = ? WHERE id = ?",
        &[
            DbValue::Integer(at),
            DbValue::text(reason),
            DbValue::text(id),
        ],
    )
    .map(|_| ())
}

/// Closes the journal row and marks the file, for a new file that did not verify.
fn fail_verified(job: &Job<'_>, id: &str) {
    let (id, now) = (id.to_owned(), micros_from_time(SystemTime::now()));
    let _ = job
        .database
        .write_blocking(move |session| mark_skipped(session, &id, now, "verify_failed"));
    let _ = journal_close(job, "failed", "verify_failed");
}

fn journal_open(
    job: &Job<'_>,
    current: &Current,
    size_after: u64,
    checksum_after: &str,
) -> Result<(), DbError> {
    let values = vec![
        DbValue::text(job.run),
        count(job.seq),
        DbValue::from_time(SystemTime::now()),
        DbValue::text(current.id.clone()),
        DbValue::text("products"),
        DbValue::text(current.path.clone()),
        count(current.size),
        count(size_after),
        DbValue::text(current.checksum.clone()),
        DbValue::text(checksum_after),
        DbValue::text("pending"),
        DbValue::Null,
    ];
    job.database.write_blocking(move |session| {
        insert_many(session, "retention_compactions", JOURNAL_COLUMNS, &[values]).map(|_| ())
    })
}

fn journal_close(job: &Job<'_>, outcome: &'static str, detail: &str) -> Result<(), DbError> {
    let (run, seq, detail) = (job.run.to_owned(), job.seq, detail.to_owned());
    job.database.write_blocking(move |session| {
        execute(
            session,
            "UPDATE retention_compactions SET outcome = ?, detail = ? WHERE run_id = ? AND seq = ?",
            &[
                DbValue::text(outcome),
                if detail.is_empty() {
                    DbValue::Null
                } else {
                    DbValue::Text(detail)
                },
                DbValue::text(run),
                count(seq),
            ],
        )
        .map(|_| ())
    })
}

struct Update {
    id: String,
    before: u64,
    after: u64,
    checksum_before: String,
    checksum_after: String,
    change: Change,
}

/// The policy identifier filtered to what an identifier holds.
fn clean_policy(policy: &str) -> String {
    policy
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect()
}

/// The `compacted` or `reduced` entry of the product history: fixed keys, numbers and plain text.
fn history_detail(policy: &str, update: &Update) -> String {
    let policy = clean_policy(policy);
    match &update.change {
        Change::Compact { pixel_checksum, .. } => format!(
            "{{\"action\":\"compactLossless\",\"policy\":\"{policy}\",\"bytesBefore\":{},\"bytesAfter\":{},\"pixelChecksum\":\"{pixel_checksum}\"}}",
            update.before, update.after
        ),
        Change::Reduce(record) => format!(
            "{{\"action\":\"reduce\",\"policy\":\"{policy}\",\"bytesBefore\":{},\"bytesAfter\":{},{}}}",
            update.before,
            update.after,
            reduce_parameters(record)
        ),
    }
}

/// The parameters of a reduction as the members of a JSON object.
fn reduce_parameters(record: &ReductionRecord) -> String {
    let quality = match record.params.encoding {
        ReduceEncoding::Jpeg(quality) => format!(",\"quality\":{quality}"),
        ReduceEncoding::WebpLossless => String::new(),
    };
    format!(
        "\"scaleDivisor\":{},\"encoding\":\"{}\"{quality},\"toneMapped\":{}",
        record.params.scale_divisor,
        record.params.encoding_name(),
        record.reduced.tone_mapped
    )
}

/// The `reduction` column: the parameters, the new dimensions and what the original was.
fn reduction_json(record: &ReductionRecord, at_seconds: i64, original: &Current) -> String {
    let format = record.previous_format.as_deref().unwrap_or("unknown");
    let status: String = record
        .previous_status
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    let format: String = format.chars().filter(char::is_ascii_alphanumeric).collect();
    let depth = original
        .bit_depth
        .map_or_else(|| "null".to_owned(), |depth| depth.to_string());
    format!(
        "{{\"action\":{{{}}},\"width\":{},\"height\":{},\"format\":\"{}\",\"at\":{at_seconds},\"previous\":{{\"bytes\":{},\"width\":{},\"height\":{},\"checksum\":\"{}\",\"status\":\"{status}\",\"format\":\"{format}\",\"bitDepth\":{depth}}}}}",
        reduce_parameters(record),
        record.reduced.width,
        record.reduced.height,
        record.reduced.format,
        record.previous_bytes,
        record.reduced.previous_width,
        record.reduced.previous_height,
        record.previous_checksum
    )
}

/// The one transaction: the reference, the index row and the product history. It changes
/// nothing unless the reference still has the checksum the original had.
fn commit(job: &Job<'_>, update: &Update, original: &Current) -> Result<(), DbError> {
    let at = micros_from_time(SystemTime::now());
    let detail = history_detail(job.policy, update);
    let (id, before, after) = (
        update.id.clone(),
        update.checksum_before.clone(),
        update.checksum_after.clone(),
    );
    let size = update.after;
    let reference_sql = match &update.change {
        Change::Compact { .. } => {
            "UPDATE stored_files SET size_bytes = ?, checksum = ?, received_checksum = ?, \
             pixel_checksum = ?, compacted_at = ? WHERE id = ? AND checksum = ?"
        }
        Change::Reduce(_) => {
            "UPDATE stored_files SET size_bytes = ?, checksum = ?, received_checksum = NULL, \
             pixel_checksum = NULL, reduction = ? WHERE id = ? AND checksum = ?"
        }
    };
    let (reference_values, index_sql, index_values, kind): (_, &str, Vec<DbValue>, &str) =
        match &update.change {
            Change::Compact { pixel_checksum, .. } => (
                vec![
                    count(size),
                    DbValue::text(after),
                    DbValue::text(before.clone()),
                    DbValue::text(pixel_checksum.clone()),
                    DbValue::Integer(at),
                    DbValue::text(id.clone()),
                    DbValue::text(before),
                ],
                "UPDATE product_index SET format = ? WHERE id = ?",
                vec![DbValue::text(COMPACTED_FORMAT), DbValue::text(id.clone())],
                crate::history::KIND_COMPACTED,
            ),
            Change::Reduce(record) => (
                vec![
                    count(size),
                    DbValue::text(after),
                    DbValue::text(reduction_json(record, at / 1_000_000, original)),
                    DbValue::text(id.clone()),
                    DbValue::text(before),
                ],
                "UPDATE product_index SET format = ?, reception_status = 'reduced', width = ?, \
                 height = ?, bit_depth = 8 WHERE id = ?",
                vec![
                    DbValue::text(record.reduced.format),
                    DbValue::Integer(i64::from(record.reduced.width)),
                    DbValue::Integer(i64::from(record.reduced.height)),
                    DbValue::text(id.clone()),
                ],
                crate::history::KIND_REDUCED,
            ),
        };
    job.database.write_blocking(move |session| {
        transaction(session, |session| {
            let changed = execute(session, reference_sql, &reference_values)?;
            if changed != 1 {
                return Err(DbError::Failed);
            }
            execute(session, index_sql, &index_values)?;
            let last = query(
                session,
                "SELECT MAX(seq) FROM product_history WHERE file_id = ?",
                &[DbValue::text(id.clone())],
            )?;
            let next = last
                .rows
                .first()
                .and_then(|row| row.first())
                .and_then(DbValue::as_i64)
                .unwrap_or(0)
                + 1;
            insert_many(
                session,
                "product_history",
                &["file_id", "seq", "at", "kind", "detail"],
                &[vec![
                    DbValue::text(id),
                    DbValue::Integer(next),
                    DbValue::Integer(at),
                    DbValue::text(kind),
                    DbValue::text(detail),
                ]],
            )
            .map(|_| ())
        })
    })
}

/// What a reduction replaced and how, as the reference records it (task 224).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReductionInfo {
    /// Width and height were divided by this.
    pub scale_divisor: u8,
    /// `jpeg` or `webpLossless`.
    pub encoding: String,
    /// The JPEG quality; absent for the lossless encoding.
    pub quality: Option<u8>,
    /// Whether the samples went through the display mapping (an original of more than 8 bits).
    pub tone_mapped: bool,
    /// Width of the reduced image.
    pub width: u32,
    /// Height of the reduced image.
    pub height: u32,
    /// Format of the reduced file.
    pub format: String,
    /// When it was reduced, in seconds since the epoch (UTC).
    pub at_seconds: i64,
    /// What the original was.
    pub previous: ReductionPrevious,
}

/// What a reduced original was before the reduction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReductionPrevious {
    /// Size in octets.
    pub bytes: u64,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// SHA-256 of its bytes.
    pub checksum: String,
    /// Reception status (`complete`, `incomplete`, ...).
    pub status: String,
    /// File format.
    pub format: String,
    /// Bits per sample, when the index knew it.
    pub bit_depth: Option<u32>,
}

impl ReductionInfo {
    /// Reads the `reduction` column.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        let action = value.get("action")?;
        let previous = value.get("previous")?;
        let number = |v: &serde_json::Value, key: &str| v.get(key)?.as_u64();
        let word = |v: &serde_json::Value, key: &str| v.get(key)?.as_str().map(str::to_owned);
        Some(Self {
            scale_divisor: u8::try_from(number(action, "scaleDivisor")?).ok()?,
            encoding: word(action, "encoding")?,
            quality: number(action, "quality").and_then(|n| u8::try_from(n).ok()),
            tone_mapped: action.get("toneMapped")?.as_bool()?,
            width: u32::try_from(number(&value, "width")?).ok()?,
            height: u32::try_from(number(&value, "height")?).ok()?,
            format: word(&value, "format")?,
            at_seconds: value.get("at")?.as_i64()?,
            previous: ReductionPrevious {
                bytes: number(previous, "bytes")?,
                width: u32::try_from(number(previous, "width")?).ok()?,
                height: u32::try_from(number(previous, "height")?).ok()?,
                checksum: word(previous, "checksum")?,
                status: word(previous, "status")?,
                format: word(previous, "format")?,
                bit_depth: number(previous, "bitDepth").and_then(|n| u32::try_from(n).ok()),
            },
        })
    }
}

fn reduction_select() -> &'static str {
    "SELECT reduction FROM stored_files WHERE id = ? AND reduction IS NOT NULL"
}

/// What the reference `id` records of its reduction; `None` for a file that was never reduced.
///
/// # Errors
///
/// The database error.
pub async fn reduction(database: &Database, id: &str) -> Result<Option<ReductionInfo>, DbError> {
    let id = id.to_owned();
    database
        .read(move |session| {
            let rows = query(session, reduction_select(), &[DbValue::text(id)])?;
            Ok(rows
                .rows
                .first()
                .and_then(|row| row.first())
                .and_then(DbValue::as_str)
                .and_then(ReductionInfo::parse))
        })
        .await
}

/// [`reduction`] for a dedicated thread.
///
/// # Errors
///
/// The database error.
pub fn reduction_blocking(database: &Database, id: &str) -> Result<Option<ReductionInfo>, DbError> {
    let id = id.to_owned();
    database.read_blocking(move |session| {
        let rows = query(session, reduction_select(), &[DbValue::text(id)])?;
        Ok(rows
            .rows
            .first()
            .and_then(|row| row.first())
            .and_then(DbValue::as_str)
            .and_then(ReductionInfo::parse))
    })
}

/// What the reference of a file says about its compaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// The size of the file now, in octets.
    pub size: u64,
    /// The checksum of the bytes now stored.
    pub checksum: String,
    /// The checksum of the bytes as received, once the file was compacted.
    pub received_checksum: Option<String>,
    /// The checksum of the decoded pixels, once the file was compacted.
    pub pixel_checksum: Option<String>,
    /// When the file was compacted.
    pub compacted_at: Option<SystemTime>,
    /// Why the file was left as received, when it was looked at and not compacted.
    pub skipped: Option<String>,
    /// The format the index records.
    pub format: Option<String>,
}

/// The compaction state of the reference `id`.
///
/// # Errors
///
/// The database error.
pub fn state_blocking(database: &Database, id: &str) -> Result<Option<State>, DbError> {
    let id = id.to_owned();
    database.read_blocking(move |session| {
        let rows = query(
            session,
            "SELECT s.size_bytes, s.checksum, s.received_checksum, s.pixel_checksum,              s.compacted_at, s.compaction_skipped, p.format              FROM stored_files s LEFT JOIN product_index p ON p.id = s.id WHERE s.id = ?",
            &[DbValue::text(id)],
        )?;
        Ok(rows.rows.first().and_then(|row| {
            let text = |i: usize| row.get(i).and_then(DbValue::as_str).map(str::to_owned);
            Some(State {
                size: u64::try_from(row.first()?.as_i64()?).ok()?,
                checksum: text(1)?,
                received_checksum: text(2),
                pixel_checksum: text(3),
                compacted_at: row
                    .get(4)
                    .and_then(DbValue::as_i64)
                    .map(crate::db::value::time_from_micros),
                skipped: text(5),
                format: text(6),
            })
        }))
    })
}

/// One row of the journal of the compactions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JournalEntry {
    /// The run.
    pub run: String,
    /// The position in the run.
    pub seq: u64,
    /// The reference identifier.
    pub file_id: String,
    /// Octets before.
    pub size_before: u64,
    /// Octets after, when the new file was made.
    pub size_after: Option<u64>,
    /// `pending`, `compacted`, `skipped` or `failed`.
    pub outcome: String,
    /// The reason of a skip or a failure.
    pub detail: Option<String>,
}

/// The journal of the compactions of `run`, in order, at most 10 000 rows.
///
/// # Errors
///
/// The database error.
pub fn journal_blocking(database: &Database, run: &str) -> Result<Vec<JournalEntry>, DbError> {
    let mut params = vec![DbValue::text(run)];
    params.extend(crate::db::contract::page_params(10_000, 0));
    database.read_blocking(move |session| {
        let rows = query(
            session,
            &format!(
                "SELECT run_id, seq, file_id, size_before, size_after, outcome, detail                  FROM retention_compactions WHERE run_id = ? ORDER BY seq{}",
                crate::db::contract::PAGE
            ),
            &params,
        )?;
        Ok(rows
            .rows
            .iter()
            .filter_map(|row| {
                let text = |i: usize| row.get(i).and_then(DbValue::as_str).map(str::to_owned);
                Some(JournalEntry {
                    run: text(0)?,
                    seq: u64::try_from(row.get(1)?.as_i64()?).ok()?,
                    file_id: text(2)?,
                    size_before: u64::try_from(row.get(3)?.as_i64()?).ok()?,
                    size_after: row
                        .get(4)
                        .and_then(DbValue::as_i64)
                        .and_then(|n| u64::try_from(n).ok()),
                    outcome: text(5)?,
                    detail: text(6),
                })
            })
            .collect())
    })
}

/// What [`recover_blocking`] did with one cut compaction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovered {
    /// The reference identifier.
    pub file_id: String,
    /// Path in the products area.
    pub path: String,
    /// `completed` (the reference was updated: the backup was removed), `restored` (it was not:
    /// the original is back in place), `unresolved` (neither state is certain: nothing was
    /// removed).
    pub action: &'static str,
}

/// Settles every compaction a stop left `pending`, from the journal. For a dedicated thread; the
/// retention calls it at its start, before any run.
///
/// # Errors
///
/// The database error.
pub fn recover_blocking(database: &Database, products: &Path) -> Result<Vec<Recovered>, DbError> {
    let pending = database.read_blocking(|session| {
        let rows = query(
            session,
            "SELECT run_id, seq, file_id, path, checksum_before, checksum_after \
             FROM retention_compactions WHERE outcome = 'pending'",
            &[],
        )?;
        Ok(rows
            .rows
            .iter()
            .filter_map(|row| {
                let text = |i: usize| row.get(i).and_then(DbValue::as_str).map(str::to_owned);
                Some((
                    text(0)?,
                    u64::try_from(row.get(1)?.as_i64()?).ok()?,
                    text(2)?,
                    text(3)?,
                    text(4)?,
                    text(5)?,
                ))
            })
            .collect::<Vec<_>>())
    })?;
    let mut done = Vec::new();
    for (run, seq, file_id, relative, before, after) in pending {
        let current = database.read_blocking({
            let id = file_id.clone();
            move |session| {
                let rows = query(
                    session,
                    "SELECT checksum, (compacted_at IS NOT NULL OR reduction IS NOT NULL) \
                     FROM stored_files WHERE id = ?",
                    &[DbValue::text(id)],
                )?;
                Ok(rows.rows.first().map(|row| {
                    (
                        row.first().and_then(DbValue::as_str).map(str::to_owned),
                        row.get(1).and_then(DbValue::as_i64) == Some(1),
                    )
                }))
            }
        })?;
        let action = settle(products, &relative, current.as_ref(), &before, &after);
        let (outcome, detail) = match action {
            "completed" => ("compacted", ""),
            "restored" => ("failed", "recovered"),
            _ => ("pending", ""),
        };
        if outcome != "pending" {
            database.write_blocking(move |session| {
                execute(
                    session,
                    "UPDATE retention_compactions SET outcome = ?, detail = ? \
                     WHERE run_id = ? AND seq = ?",
                    &[
                        DbValue::text(outcome),
                        if detail.is_empty() {
                            DbValue::Null
                        } else {
                            DbValue::text(detail)
                        },
                        DbValue::text(run),
                        count(seq),
                    ],
                )
                .map(|_| ())
            })?;
        }
        done.push(Recovered {
            file_id,
            path: relative,
            action,
        });
    }
    Ok(done)
}

/// The files of one cut compaction after a stop. `current` is the checksum of the reference and
/// whether it says compacted (`None`: the reference is gone).
fn settle(
    products: &Path,
    relative: &str,
    current: Option<&(Option<String>, bool)>,
    before: &str,
    after: &str,
) -> &'static str {
    let Ok(path) = checked_path(products, relative) else {
        return "unresolved";
    };
    let (Some(temp), Some(backup)) = (sibling(&path, NEW_SUFFIX), sibling(&path, BACKUP_SUFFIX))
    else {
        return "unresolved";
    };
    let Some((checksum, compacted)) = current else {
        // The reference is gone (removed by another means): nothing to settle against.
        return "unresolved";
    };
    let hash = |p: &Path| checksum_of_file(p).ok();
    if *compacted && checksum.as_deref() == Some(after) {
        // The reference was updated: the file in place must be the new one; the rest is waste.
        if hash(&path).as_deref() == Some(after) {
            let _ = delete_file(&temp);
            return if delete_file(&backup).is_ok() {
                "completed"
            } else {
                "unresolved"
            };
        }
        return "unresolved";
    }
    // The reference still describes the original.
    if checksum.as_deref() != Some(before) {
        return "unresolved";
    }
    if backup.exists() {
        // The swap began: put the original back.
        if hash(&backup).as_deref() != Some(before) {
            return "unresolved";
        }
        if path.exists() {
            if hash(&path).as_deref() == Some(before) {
                // Both are the original: the backup is the extra one.
                let _ = delete_file(&temp);
                return if delete_file(&backup).is_ok() {
                    "restored"
                } else {
                    "unresolved"
                };
            }
            if delete_file(&path).is_err() {
                return "unresolved";
            }
        }
        if fs::rename(&backup, &path).is_err() {
            return "unresolved";
        }
        let _ = delete_file(&temp);
        return "restored";
    }
    // No backup: the original was never moved.
    if hash(&path).as_deref() == Some(before) {
        let _ = delete_file(&temp);
        return "restored";
    }
    "unresolved"
}

/// [`checked_file`] for recovery: the path even when the file does not exist.
fn checked_path(directory: &Path, relative: &str) -> Result<PathBuf, &'static str> {
    if !is_plain_relative(relative) {
        return Err("outside_data_root");
    }
    let path = directory.join(relative);
    match fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.file_type().is_symlink() => Err("outside_data_root"),
        _ => Ok(path),
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use swr_core::{EventBus, ThreadManager};

    use super::*;
    use crate::db::DatabaseOptions;
    use crate::files::{FileReference, record_blocking};
    use crate::index::{IndexEntry, Media, ReceptionStatus, upsert_blocking};
    use crate::layout::Area;

    const RELATIVE: &str = "goes-19/2026/11/01/image-abi/a.png";

    struct Station {
        _dir: tempfile::TempDir,
        products: PathBuf,
        database: Database,
        _threads: ThreadManager,
        id: String,
        original: Vec<u8>,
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
            let products = dir.path().join("products");
            let path = products.join(RELATIVE);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let original: Vec<u8> = (0..3000_u32)
                .map(|i| u8::try_from((i * 7) % 251).unwrap())
                .collect();
            fs::write(&path, &original).unwrap();
            mark_read_only(&path);
            let now = SystemTime::now();
            let reference = FileReference {
                area: Area::Products,
                path: RELATIVE.to_owned(),
                size: original.len() as u64,
                checksum: checksum_of(&original),
                layout_version: 1,
                satellite: Some("goes-19".to_owned()),
                plugin: "goes-hrit".to_owned(),
                product_type: "image-abi".to_owned(),
                product_time: now - Duration::from_hours(960),
                time_from_reception: false,
                stored_at: now - Duration::from_hours(24),
                reception: None,
                parent_id: None,
            };
            record_blocking(&database, &reference).unwrap();
            let id = reference.id();
            upsert_blocking(
                &database,
                &IndexEntry {
                    id: id.clone(),
                    satellite: Some("goes-19".to_owned()),
                    channel: None,
                    region: None,
                    product_type: "image-abi".to_owned(),
                    format: Some("png".to_owned()),
                    status: ReceptionStatus::Complete,
                    media: Media::Image,
                    product_time: now,
                    time_from_reception: false,
                    width: Some(10),
                    height: Some(10),
                    bit_depth: Some(8),
                    reception: None,
                    indexed_at: now,
                    rule: None,
                    title: None,
                },
            )
            .unwrap();
            database
                .write_blocking(|session| {
                    execute(
                        session,
                        "INSERT INTO retention_runs (id, policy_id, policy_name, action, criterion, \
                         run_trigger, started_at, files_removed, bytes_released, errors) \
                         VALUES ('run', 'c', 'c', 'compactLossless', 'maxAgeDays=30', 'manual', 1, 0, 0, 0)",
                        &[],
                    )
                    .map(|_| ())
                })
                .unwrap();
            Self {
                _dir: dir,
                products,
                database,
                _threads: threads,
                id,
                original,
            }
        }

        fn path(&self) -> PathBuf {
            self.products.join(RELATIVE)
        }

        fn hidden(&self, suffix: &str) -> PathBuf {
            sibling(&self.path(), suffix).unwrap()
        }

        fn job<'a>(&'a self, compactor: &'a dyn Compactor) -> Job<'a> {
            Job {
                database: &self.database,
                products: &self.products,
                compactor,
                run: "run",
                seq: 1,
                policy: "c",
            }
        }

        /// The journal row a stop would have left `pending` for a compaction of this file to
        /// `new`.
        fn pending(&self, new: &[u8]) {
            let (id, before, after) = (
                self.id.clone(),
                checksum_of(&self.original),
                checksum_of(new),
            );
            self.database
                .write_blocking(move |session| {
                    execute(
                        session,
                        "INSERT INTO retention_compactions (run_id, seq, at, file_id, area, path, \
                         size_before, size_after, checksum_before, checksum_after, outcome) \
                         VALUES ('run', 1, 1, ?, 'products', ?, 3000, 16, ?, ?, 'pending')",
                        &[
                            DbValue::text(id),
                            DbValue::text(RELATIVE),
                            DbValue::text(before),
                            DbValue::text(after),
                        ],
                    )
                    .map(|_| ())
                })
                .unwrap();
        }

        fn settle(&self) -> Vec<&'static str> {
            recover_blocking(&self.database, &self.products)
                .unwrap()
                .into_iter()
                .map(|r| r.action)
                .collect()
        }

        fn journal(&self) -> Vec<JournalEntry> {
            journal_blocking(&self.database, "run").unwrap()
        }

        #[allow(clippy::unused_self)]
        fn unlock(&self, path: &Path) {
            let mut permissions = fs::metadata(path).unwrap().permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            fs::set_permissions(path, permissions).unwrap();
        }

        /// The original is in place, intact, nothing else is beside it, the reference is as it
        /// was and the journal row is closed as failed.
        fn assert_original_restored(&self) {
            assert_eq!(fs::read(self.path()).unwrap(), self.original);
            assert!(!self.hidden(NEW_SUFFIX).exists());
            assert!(!self.hidden(BACKUP_SUFFIX).exists());
            let state = state_blocking(&self.database, &self.id).unwrap().unwrap();
            assert_eq!(state.checksum, checksum_of(&self.original));
            assert_eq!(state.compacted_at, None);
            assert_eq!(state.format.as_deref(), Some("png"));
            assert_eq!(self.journal()[0].outcome, "failed");
        }
    }

    impl Drop for Station {
        fn drop(&mut self) {
            let _ = self.database.shutdown(Duration::from_secs(5));
        }
    }

    /// A compactor that halves a file and, when asked, changes the reference while the new file
    /// is verified.
    struct Halver {
        database: Database,
        tamper: bool,
        pixels: String,
    }

    impl Compactor for Halver {
        fn compact(&self, original: Vec<u8>) -> Result<Compacted, CompactRefusal> {
            let mut bytes = b"WEBP".to_vec();
            bytes.extend_from_slice(&original[..original.len() / 2 - 4]);
            Ok(Compacted {
                bytes,
                pixel_checksum: self.pixels.clone(),
                depth: 8,
                format: "webp",
            })
        }

        fn pixel_checksum(&self, _: Vec<u8>, _: u8) -> Result<String, CompactRefusal> {
            if self.tamper {
                self.database
                    .write_blocking(|session| {
                        execute(
                            session,
                            "UPDATE stored_files SET checksum = 'changed elsewhere'",
                            &[],
                        )
                        .map(|_| ())
                    })
                    .unwrap();
            }
            Ok(self.pixels.clone())
        }
    }

    fn halver(station: &Station, tamper: bool) -> Halver {
        Halver {
            database: station.database.clone(),
            tamper,
            pixels: "pixels".to_owned(),
        }
    }

    #[test]
    fn the_names_of_the_hidden_files_are_not_product_names() {
        let path = Path::new("/p/goes-19/a.png");
        for suffix in [NEW_SUFFIX, BACKUP_SUFFIX] {
            let name = sibling(path, suffix).unwrap();
            assert!(name.file_name().unwrap().to_str().unwrap().starts_with('.'));
        }
    }

    #[test]
    fn a_path_that_leaves_the_area_or_is_not_a_file_is_refused() {
        let station = Station::new();
        for bad in ["../x", "/etc/passwd", "a/../../x", "C:\\x", ""] {
            assert_eq!(
                checked_file(&station.products, bad),
                Err("outside_data_root"),
                "{bad}"
            );
        }
        fs::create_dir_all(station.products.join("dir")).unwrap();
        assert_eq!(checked_file(&station.products, "dir"), Err("not_a_file"));
        assert_eq!(checked_file(&station.products, "missing.png"), Ok(None));
        assert!(checked_file(&station.products, RELATIVE).unwrap().is_some());
    }

    #[test]
    fn a_reference_that_changed_during_the_verification_puts_the_original_back() {
        let station = Station::new();
        let compactor = halver(&station, true);
        let result = compact_one(&station.job(&compactor), &station.id);
        assert_eq!(result, Err(Failure::Other("reference_not_updated")));
        assert_eq!(fs::read(station.path()).unwrap(), station.original);
        assert!(!station.hidden(NEW_SUFFIX).exists());
        assert!(!station.hidden(BACKUP_SUFFIX).exists());
        let journal = station.journal();
        assert_eq!(journal[0].outcome, "failed");
        assert_eq!(journal[0].detail.as_deref(), Some("reference_not_updated"));
    }

    #[test]
    fn a_leftover_hidden_file_is_never_written_over() {
        let station = Station::new();
        fs::write(station.hidden(NEW_SUFFIX), b"left by another").unwrap();
        let compactor = halver(&station, false);
        assert_eq!(
            compact_one(&station.job(&compactor), &station.id),
            Err(Failure::Other("leftover_file"))
        );
        assert_eq!(
            fs::read(station.hidden(NEW_SUFFIX)).unwrap(),
            b"left by another"
        );
        assert_eq!(fs::read(station.path()).unwrap(), station.original);
    }

    #[test]
    fn a_stop_before_anything_was_written_only_closes_the_journal() {
        let station = Station::new();
        station.pending(b"WEBP-new-content");
        assert_eq!(station.settle(), ["restored"]);
        station.assert_original_restored();
    }

    #[test]
    fn a_stop_while_the_new_file_was_written_removes_it_and_keeps_the_original() {
        let station = Station::new();
        station.pending(b"WEBP-new-content");
        fs::write(station.hidden(NEW_SUFFIX), b"WEBP-half-writt").unwrap();
        assert_eq!(station.settle(), ["restored"]);
        station.assert_original_restored();
    }

    #[test]
    fn a_stop_after_the_original_was_moved_aside_puts_it_back() {
        let station = Station::new();
        station.pending(b"WEBP-new-content");
        fs::write(station.hidden(NEW_SUFFIX), b"WEBP-new-content").unwrap();
        station.unlock(&station.path());
        fs::rename(station.path(), station.hidden(BACKUP_SUFFIX)).unwrap();
        assert!(!station.path().exists());
        assert_eq!(station.settle(), ["restored"]);
        station.assert_original_restored();
    }

    #[test]
    fn a_stop_after_the_new_file_took_its_place_but_before_the_reference_changed_undoes_it() {
        let station = Station::new();
        station.pending(b"WEBP-new-content");
        station.unlock(&station.path());
        fs::rename(station.path(), station.hidden(BACKUP_SUFFIX)).unwrap();
        fs::write(station.path(), b"WEBP-new-content").unwrap();
        assert_eq!(station.settle(), ["restored"]);
        station.assert_original_restored();
    }

    #[test]
    fn a_stop_after_the_reference_changed_removes_the_backup_and_keeps_the_new_file() {
        let station = Station::new();
        let compactor = halver(&station, false);
        let done = compact_one(&station.job(&compactor), &station.id).unwrap();
        assert_eq!(
            done,
            Outcome::Compacted {
                before: 3000,
                after: 1500
            }
        );
        let compacted = fs::read(station.path()).unwrap();
        // The stop came before the backup was removed and before the journal was closed.
        fs::write(station.hidden(BACKUP_SUFFIX), &station.original).unwrap();
        station
            .database
            .write_blocking(|session| {
                execute(
                    session,
                    "UPDATE retention_compactions SET outcome = 'pending'",
                    &[],
                )
                .map(|_| ())
            })
            .unwrap();
        assert_eq!(station.settle(), ["completed"]);
        assert!(!station.hidden(BACKUP_SUFFIX).exists());
        assert_eq!(fs::read(station.path()).unwrap(), compacted);
        let state = state_blocking(&station.database, &station.id)
            .unwrap()
            .unwrap();
        assert_eq!(state.format.as_deref(), Some("webp"));
        assert_eq!(
            state.received_checksum,
            Some(checksum_of(&station.original))
        );
        assert_eq!(station.journal()[0].outcome, "compacted");
    }

    #[test]
    fn what_cannot_be_settled_is_left_exactly_as_found_and_looked_at_again() {
        let station = Station::new();
        station.pending(b"WEBP-new-content");
        // A backup that is not the original, and a file in place that is not either.
        fs::write(station.hidden(BACKUP_SUFFIX), b"unknown backup").unwrap();
        station.unlock(&station.path());
        fs::write(station.path(), b"unknown file").unwrap();
        assert_eq!(station.settle(), ["unresolved"]);
        assert_eq!(
            fs::read(station.hidden(BACKUP_SUFFIX)).unwrap(),
            b"unknown backup"
        );
        assert_eq!(fs::read(station.path()).unwrap(), b"unknown file");
        assert_eq!(station.journal()[0].outcome, "pending");
    }

    /// A reducer that keeps the first third of a file as "the reduced image".
    struct Third;

    impl Compactor for Third {
        fn compact(&self, _: Vec<u8>) -> Result<Compacted, CompactRefusal> {
            Err(CompactRefusal::Unsupported("not_used"))
        }

        fn pixel_checksum(&self, _: Vec<u8>, _: u8) -> Result<String, CompactRefusal> {
            Err(CompactRefusal::Unsupported("not_used"))
        }

        fn reduce(&self, original: Vec<u8>, _: ReduceParams) -> Result<Reduced, CompactRefusal> {
            let mut bytes = vec![0xFF, 0xD8, 0xFF];
            bytes.extend_from_slice(&original[..original.len() / 3]);
            Ok(Reduced {
                bytes,
                format: "jpeg",
                width: 5,
                height: 5,
                previous_width: 10,
                previous_height: 10,
                depth: 8,
                tone_mapped: false,
            })
        }
    }

    const REDUCE: ReduceParams = ReduceParams {
        scale_divisor: 2,
        encoding: ReduceEncoding::Jpeg(85),
    };

    #[test]
    fn a_reduction_records_what_it_replaced_and_marks_the_index() {
        let station = Station::new();
        let done = reduce_one(&station.job(&Third), &station.id, REDUCE).unwrap();
        assert_eq!(
            done,
            Outcome::Compacted {
                before: 3000,
                after: 1003
            }
        );
        let info = reduction_blocking(&station.database, &station.id)
            .unwrap()
            .unwrap();
        assert_eq!((info.scale_divisor, info.encoding.as_str(), info.quality), (2, "jpeg", Some(85)));
        assert_eq!((info.width, info.height, info.format.as_str()), (5, 5, "jpeg"));
        assert_eq!(
            (info.previous.bytes, info.previous.width, info.previous.height),
            (3000, 10, 10)
        );
        assert_eq!(info.previous.checksum, checksum_of(&station.original));
        assert_eq!(
            (info.previous.status.as_str(), info.previous.format.as_str()),
            ("complete", "png")
        );
        assert_eq!(info.previous.bit_depth, Some(8));
        let (status, format, width, depth) = station
            .database
            .read_blocking(|session| {
                let rows = query(
                    session,
                    "SELECT reception_status, format, width, bit_depth FROM product_index",
                    &[],
                )?;
                let row = &rows.rows[0];
                Ok((
                    row[0].as_str().unwrap().to_owned(),
                    row[1].as_str().unwrap().to_owned(),
                    row[2].as_i64().unwrap(),
                    row[3].as_i64().unwrap(),
                ))
            })
            .unwrap();
        assert_eq!((status.as_str(), format.as_str(), width, depth), ("reduced", "jpeg", 5, 8));
        let history = crate::history::list_blocking(&station.database, &station.id, 10).unwrap();
        assert!(history.iter().any(|entry| entry.kind == crate::history::KIND_REDUCED));
        // A reduced file is never reduced again, and is not a compaction candidate.
        assert_eq!(
            reduce_one(&station.job(&Third), &station.id, REDUCE).unwrap(),
            Outcome::Ineligible
        );
        assert_eq!(
            compact_one(&station.job(&halver(&station, false)), &station.id).unwrap(),
            Outcome::Ineligible
        );
        assert_eq!(station.journal()[0].outcome, "compacted");
    }

    #[test]
    fn a_stop_after_the_reference_of_a_reduction_changed_removes_the_backup() {
        let station = Station::new();
        reduce_one(&station.job(&Third), &station.id, REDUCE).unwrap();
        let reduced = fs::read(station.path()).unwrap();
        fs::write(station.hidden(BACKUP_SUFFIX), &station.original).unwrap();
        station
            .database
            .write_blocking(|session| {
                execute(session, "UPDATE retention_compactions SET outcome = 'pending'", &[])
                    .map(|_| ())
            })
            .unwrap();
        assert_eq!(station.settle(), ["completed"]);
        assert!(!station.hidden(BACKUP_SUFFIX).exists());
        assert_eq!(fs::read(station.path()).unwrap(), reduced);
        assert_eq!(station.journal()[0].outcome, "compacted");
    }

    #[test]
    fn a_stop_after_the_swap_of_a_reduction_but_before_the_reference_puts_the_original_back() {
        let station = Station::new();
        let mut new = vec![0xFF, 0xD8, 0xFF];
        new.extend_from_slice(b"reduced");
        station.pending(&new);
        // The original is in its backup, the new file is in place, the reference is untouched.
        station.unlock(&station.path());
        fs::rename(station.path(), station.hidden(BACKUP_SUFFIX)).unwrap();
        fs::write(station.path(), &new).unwrap();
        assert_eq!(station.settle(), ["restored"]);
        assert_eq!(fs::read(station.path()).unwrap(), station.original);
        assert!(!station.hidden(BACKUP_SUFFIX).exists());
        assert!(
            reduction_blocking(&station.database, &station.id)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn a_reduction_that_saves_too_little_or_is_refused_is_marked_for_these_parameters_only() {
        struct Same;
        impl Compactor for Same {
            fn compact(&self, _: Vec<u8>) -> Result<Compacted, CompactRefusal> {
                Err(CompactRefusal::Unsupported("not_used"))
            }
            fn pixel_checksum(&self, _: Vec<u8>, _: u8) -> Result<String, CompactRefusal> {
                Err(CompactRefusal::Unsupported("not_used"))
            }
            fn reduce(&self, original: Vec<u8>, _: ReduceParams) -> Result<Reduced, CompactRefusal> {
                Ok(Reduced {
                    bytes: original,
                    format: "jpeg",
                    width: 10,
                    height: 10,
                    previous_width: 10,
                    previous_height: 10,
                    depth: 8,
                    tone_mapped: false,
                })
            }
        }
        let station = Station::new();
        assert_eq!(
            reduce_one(&station.job(&Same), &station.id, REDUCE).unwrap(),
            Outcome::Skipped("not_smaller")
        );
        assert_eq!(fs::read(station.path()).unwrap(), station.original);
        // Looked at under these parameters: not tried again; other parameters try it again.
        assert_eq!(
            reduce_one(&station.job(&Same), &station.id, REDUCE).unwrap(),
            Outcome::Ineligible
        );
        let other = ReduceParams {
            scale_divisor: 4,
            encoding: ReduceEncoding::Jpeg(85),
        };
        let mut second = station.job(&Same);
        second.seq = 2;
        assert_eq!(
            reduce_one(&second, &station.id, other).unwrap(),
            Outcome::Skipped("not_smaller")
        );
        // The mark of a reduction does not stop a lossless compaction.
        assert!(
            current_blocking(&station.database, &station.id)
                .unwrap()
                .is_some_and(|current| !current.skipped)
        );
    }
}
