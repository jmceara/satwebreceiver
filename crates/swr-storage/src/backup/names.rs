// SPDX-License-Identifier: GPL-3.0-or-later

//! Identifiers of the backups: `backup-<YYYYMMDD>T<HHMMSS>Z-<kind>[-<n>]`, the creation time in
//! UTC and the kind, with a sequence number from 2 to 99 when two backups of a kind share a
//! second. An identifier is checked character by character before it names a file, so a request
//! can never reach another path.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::BackupKind;

const PREFIX: &str = "backup-";

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year.rem_euclid(400);
    let month = i64::from(month);
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a day count since 1970-01-01.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The time without its fraction of a second.
pub(crate) fn truncate_to_second(time: SystemTime) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds(time))
}

fn parts(time: SystemTime) -> (i64, u32, u32, u64, u64, u64) {
    let secs = seconds(time);
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let (year, month, day) = civil_from_days(days);
    let rest = secs % 86_400;
    (year, month, day, rest / 3600, rest % 3600 / 60, rest % 60)
}

/// RFC 3339 text of a time, UTC, to the second.
pub(crate) fn rfc3339(time: SystemTime) -> String {
    let (y, mo, d, h, mi, s) = parts(time);
    format!("{y:04}-{mo:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// The identifier of a backup of `kind` made at `time`; `n` above 1 adds a sequence number.
pub(crate) fn backup_id(time: SystemTime, kind: BackupKind, sequence: u32) -> String {
    let (year, month, day, hour, minute, second) = parts(time);
    let suffix = if sequence > 1 {
        format!("-{sequence}")
    } else {
        String::new()
    };
    format!(
        "{PREFIX}{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}Z-{}{suffix}",
        kind.name()
    )
}

fn number(text: &str) -> Option<u32> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// The creation time and the kind of a backup identifier; `None` for anything else.
#[must_use]
pub fn parse_id(id: &str) -> Option<(SystemTime, BackupKind)> {
    let rest = id.strip_prefix(PREFIX)?;
    if !rest.is_ascii() || rest.len() < 17 {
        return None;
    }
    let (stamp, tail) = rest.split_at(16);
    let tail = tail.strip_prefix('-')?;
    let bytes = stamp.as_bytes();
    if bytes[8] != b'T' || bytes[15] != b'Z' {
        return None;
    }
    let year = i64::from(number(&stamp[0..4])?);
    let month = number(&stamp[4..6])?;
    let day = number(&stamp[6..8])?;
    let hour = u64::from(number(&stamp[9..11])?);
    let minute = u64::from(number(&stamp[11..13])?);
    let second = u64::from(number(&stamp[13..15])?);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let (kind, sequence) = match tail.split_once('-') {
        Some((kind, n)) => (kind, Some(n)),
        None => (tail, None),
    };
    let kind = BackupKind::from_name(kind)?;
    if let Some(n) = sequence {
        let n = number(n)?;
        if !(2..=99).contains(&n) || n.to_string().len() != sequence.map_or(0, str::len) {
            return None;
        }
    }
    let days = days_from_civil(year, month, day);
    if civil_from_days(days) != (year, month, day) {
        return None;
    }
    let secs = u64::try_from(days).ok()? * 86_400 + hour * 3600 + minute * 60 + second;
    Some((UNIX_EPOCH + Duration::from_secs(secs), kind))
}

/// Whether `id` is a backup identifier.
#[must_use]
pub fn is_backup_id(id: &str) -> bool {
    parse_id(id).is_some()
}

#[cfg(test)]
#[allow(clippy::duration_suboptimal_units)] // instants written as seconds since the epoch
mod tests {
    use super::*;

    #[test]
    fn identifiers_carry_the_time_and_the_kind_and_read_back() {
        let time = UNIX_EPOCH + Duration::from_secs(1_795_617_000); // 2026-11-25T14:30:00Z
        let id = backup_id(time, BackupKind::Manual, 1);
        assert_eq!(id, "backup-20261125T143000Z-manual");
        assert_eq!(parse_id(&id), Some((time, BackupKind::Manual)));
        assert_eq!(rfc3339(time), "2026-11-25T14:30:00Z");
        let second = backup_id(time, BackupKind::Safety, 2);
        assert_eq!(second, "backup-20261125T143000Z-safety-2");
        assert_eq!(parse_id(&second), Some((time, BackupKind::Safety)));
        let leap = UNIX_EPOCH + Duration::from_secs(951_782_400); // 2000-02-29
        assert_eq!(
            parse_id(&backup_id(leap, BackupKind::Automatic, 1)).map(|p| p.0),
            Some(leap)
        );
    }

    #[test]
    fn anything_else_is_not_an_identifier() {
        for bad in [
            "",
            "backup-",
            "../backup-20261125T143000Z-manual",
            "backup-20261125T135000Z-manual/../x",
            "backup-20261125T135000Z-other",
            "backup-20261125T135000Z-manual-1",
            "backup-20261125T135000Z-manual-02",
            "backup-20261125T135000Z-manual-100",
            "backup-20261131T135000Z-manual",
            "backup-20261125T245000Z-manual",
            "backup-20261125X135000Z-manual",
            "backup-2026112ST135000Z-manual",
            "backup-20261125T135000Z-manual.swrbak",
            "backup-20261125T135000Z-mánual",
        ] {
            assert!(!is_backup_id(bad), "{bad}");
        }
    }
}
