// SPDX-License-Identifier: GPL-3.0-or-later

//! The tile sweep (task 219): the zoom tiles of a product are deleted when nobody asked for them
//! for `images.tilesKeepDays` days. Previews and thumbnails are never swept. A deleted pyramid is
//! rebuilt on the next request.
//!
//! The time of the last request is kept in memory per product ([`Access`], bounded) and written to
//! the table `rendition_access` at most once per hour per product, by the rendition worker when it
//! is idle: a request only touches the memory, never the database.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use swr_storage::db::{Database, DbError};
use swr_storage::{cache, renditions};

/// Products whose last tile request is remembered, at most (the one asked for longest ago is
/// forgotten first; its time in the database stays).
pub const MAX_TRACKED: usize = 4_096;
/// Shortest time between two writes of the access time of one product.
pub const WRITE_INTERVAL: Duration = Duration::from_hours(1);
/// Time between two sweeps.
pub const SWEEP_INTERVAL: Duration = Duration::from_hours(24);
/// Products examined by one database read of a sweep.
const PAGE: u32 = 200;

#[derive(Clone, Copy)]
struct Entry {
    last: SystemTime,
    /// The time written to the database, if any.
    written: Option<SystemTime>,
}

/// The last tile request of each product, in memory.
#[derive(Default)]
pub struct Access {
    entries: Mutex<HashMap<String, Entry>>,
}

impl Access {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Entry>> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes that the tiles of `id` were asked for at `now`.
    pub fn touch(&self, id: &str, now: SystemTime) {
        let mut entries = self.lock();
        if let Some(entry) = entries.get_mut(id) {
            entry.last = entry.last.max(now);
            return;
        }
        if entries.len() >= MAX_TRACKED
            && let Some(oldest) = entries
                .iter()
                .min_by_key(|(_, entry)| entry.last)
                .map(|(id, _)| id.clone())
        {
            entries.remove(&oldest);
        }
        entries.insert(
            id.to_owned(),
            Entry {
                last: now,
                written: None,
            },
        );
    }

    /// The last request of `id` this process saw.
    #[must_use]
    pub fn last(&self, id: &str) -> Option<SystemTime> {
        self.lock().get(id).map(|entry| entry.last)
    }

    /// Forgets `id` (its tiles or the product were removed).
    pub fn forget(&self, id: &str) {
        self.lock().remove(id);
    }

    /// How many products are remembered.
    #[must_use]
    pub fn tracked(&self) -> usize {
        self.lock().len()
    }

    /// The accesses to write now: those never written, and those whose written time is at least
    /// [`WRITE_INTERVAL`] older than the last request; with `all`, every one that differs from what
    /// was written (the sweep needs the database up to date).
    #[must_use]
    pub fn due(&self, all: bool) -> Vec<(String, SystemTime)> {
        self.lock()
            .iter()
            .filter(|(_, entry)| match entry.written {
                None => true,
                Some(written) if all => entry.last > written,
                Some(written) => entry
                    .last
                    .duration_since(written)
                    .is_ok_and(|elapsed| elapsed >= WRITE_INTERVAL),
            })
            .map(|(id, entry)| (id.clone(), entry.last))
            .collect()
    }

    /// Notes that `accesses` were written to the database.
    pub fn written(&self, accesses: &[(String, SystemTime)]) {
        let mut entries = self.lock();
        for (id, time) in accesses {
            if let Some(entry) = entries.get_mut(id) {
                entry.written = Some(*time);
            }
        }
    }

    /// Writes the due accesses to the database. A product without a file reference (it was removed
    /// meanwhile) is forgotten instead. Returns how many were written.
    ///
    /// # Errors
    ///
    /// The database error; the accesses stay due.
    pub fn flush(&self, database: &Database, all: bool) -> Result<usize, DbError> {
        let due = self.due(all);
        if due.is_empty() {
            return Ok(0);
        }
        match renditions::touch_blocking(database, &due) {
            Ok(()) => {
                self.written(&due);
                Ok(due.len())
            }
            Err(DbError::Constraint) => {
                // One of them has no reference any more: write them one by one.
                let mut count = 0;
                for access in due {
                    match renditions::touch_blocking(database, std::slice::from_ref(&access)) {
                        Ok(()) => {
                            self.written(std::slice::from_ref(&access));
                            count += 1;
                        }
                        Err(DbError::Constraint) => self.forget(&access.0),
                        Err(error) => return Err(error),
                    }
                }
                Ok(count)
            }
            Err(error) => Err(error),
        }
    }
}

/// What a sweep did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SweepReport {
    /// Products whose last tile request was older than the limit.
    pub examined: u64,
    /// Tile pyramids deleted.
    pub deleted: u64,
    /// Pyramids that could not be deleted (they are tried again by the next sweep).
    pub failed: u64,
}

/// Deletes the tile pyramids last asked for more than `keep_days` days before `now`. Only the
/// `tiles` directory of a product is removed: its preview and its thumbnail stay.
///
/// # Errors
///
/// The database error; what was deleted before it stays deleted.
pub fn sweep(
    database: &Database,
    cache_directory: &std::path::Path,
    access: &Access,
    keep_days: u32,
    now: SystemTime,
) -> Result<SweepReport, DbError> {
    // The database first learns every request this process saw.
    access.flush(database, true)?;
    let keep = Duration::from_hours(u64::from(keep_days.max(1)) * 24);
    let Some(before) = now.checked_sub(keep) else {
        return Ok(SweepReport::default());
    };
    let mut report = SweepReport::default();
    loop {
        let old = renditions::older_than_blocking(database, before, PAGE)?;
        let mut progress = false;
        for (id, _) in &old {
            report.examined += 1;
            // A request that arrived since the flush keeps the pyramid.
            if access.last(id).is_some_and(|last| last >= before) {
                continue;
            }
            match cache::remove_tiles(cache_directory, id) {
                Ok(existed) => {
                    renditions::forget_blocking(database, id)?;
                    access.forget(id);
                    progress = true;
                    if existed {
                        report.deleted += 1;
                    }
                }
                Err(_) => report.failed += 1,
            }
        }
        // A page that removed nothing would be read again unchanged.
        if !progress || old.len() < PAGE as usize {
            return Ok(report);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: u64 = 1_700_000_000;

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(T0 + seconds)
    }

    #[test]
    fn an_access_is_written_at_once_and_then_at_most_once_per_hour() {
        let access = Access::default();
        let id = "ab".repeat(16);
        access.touch(&id, at(0));
        assert_eq!(access.due(false), [(id.clone(), at(0))]);
        access.written(&[(id.clone(), at(0))]);
        assert_eq!(access.due(false), []);
        // Requests within the hour move the memory only.
        access.touch(&id, at(1_800));
        assert_eq!(access.last(&id), Some(at(1_800)));
        assert_eq!(access.due(false), []);
        // The sweep asks for everything that changed.
        assert_eq!(access.due(true), [(id.clone(), at(1_800))]);
        // An hour after the written time it is due again.
        access.touch(&id, at(3_600));
        assert_eq!(access.due(false), [(id.clone(), at(3_600))]);
        // An older time never moves the last access back.
        access.touch(&id, at(10));
        assert_eq!(access.last(&id), Some(at(3_600)));
        access.forget(&id);
        assert_eq!(access.last(&id), None);
    }

    #[test]
    fn the_memory_is_bounded_and_forgets_the_oldest_request() {
        let access = Access::default();
        for n in 0..MAX_TRACKED + 10 {
            access.touch(&format!("{n:032x}"), at(u64::try_from(n).unwrap()));
        }
        assert_eq!(access.tracked(), MAX_TRACKED);
        assert_eq!(access.last(&format!("{:032x}", 0)), None);
        assert_eq!(access.last(&format!("{:032x}", 9)), None);
        assert!(access.last(&format!("{:032x}", 10)).is_some());
        assert!(access.last(&format!("{:032x}", MAX_TRACKED + 9)).is_some());
    }
}
