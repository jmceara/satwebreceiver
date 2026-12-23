// SPDX-License-Identifier: GPL-3.0-or-later

//! The bridge between the bulletin parser and the bulletin store (task 212, ADR-019): turns a
//! parsed EMWIN text bulletin into the plain record `swr_storage::bulletins` keeps, resolving the
//! day-of-month times of the bulletin (the heading `DDHHMM`, the UGC expiry) against the time of
//! reception. The parser (`swr-plugin-goes-hrit`) and the store (`swr-storage`) do not depend on
//! each other; this module is the only place that knows both.
//!
//! The replay test of the 847 real bulletins is `ext_replaying_the_847_real_bulletins` (external
//! data, run with `--ignored`).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use swr_plugin_goes_hrit::bulletin::{UgcKind, parse};
use swr_storage::bulletins::{AlertEvent, BulletinInput};

const DAY_SECS: u64 = 86_400;
const DAY_SECS_SIGNED: i64 = 86_400;

/// Days since 1970-01-01 of a civil date (proleptic Gregorian).
fn days_from_civil(year: i64, month: u8, day: u8) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date (year, month, day) of a number of days since the epoch.
fn civil_from_days(days: i64) -> (i64, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = u8::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let month = u8::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

fn days_in_month(year: i64, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        _ => 28,
    }
}

fn at(days: i64, hour: u8, minute: u8) -> Option<SystemTime> {
    let secs =
        u64::try_from(days).ok()? * DAY_SECS + u64::from(hour) * 3600 + u64::from(minute) * 60;
    Some(UNIX_EPOCH + Duration::from_secs(secs))
}

/// The time of a `DD HH MM` that is the latest one not after `limit` (a heading time is never in
/// the future of its reception, within a day of clock skew): the month is the latest of the last
/// twelve in which the day exists.
fn latest_not_after(day: u8, hour: u8, minute: u8, limit: SystemTime) -> Option<SystemTime> {
    if !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    let secs = i64::try_from(limit.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    let (mut year, mut month, _) = civil_from_days(secs.div_euclid(DAY_SECS_SIGNED));
    for _ in 0..12 {
        if day <= days_in_month(year, month) {
            let t = at(days_from_civil(year, month, day), hour, minute)?;
            if t <= limit {
                return Some(t);
            }
        }
        if month == 1 {
            month = 12;
            year -= 1;
        } else {
            month -= 1;
        }
    }
    None
}

/// The time of a `DD HH MM` that is the earliest one not before `from`.
fn earliest_not_before(day: u8, hour: u8, minute: u8, from: SystemTime) -> Option<SystemTime> {
    if !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    let secs = i64::try_from(from.duration_since(UNIX_EPOCH).ok()?.as_secs()).ok()?;
    let (mut year, mut month, _) = civil_from_days(secs.div_euclid(DAY_SECS_SIGNED));
    for _ in 0..12 {
        if day <= days_in_month(year, month) {
            let t = at(days_from_civil(year, month, day), hour, minute)?;
            if t >= from {
                return Some(t);
            }
        }
        if month == 12 {
            month = 1;
            year += 1;
        } else {
            month += 1;
        }
    }
    None
}

fn vtec_time(t: swr_plugin_goes_hrit::bulletin::VtecTime) -> Option<SystemTime> {
    at(
        days_from_civil(i64::from(t.year), t.month, t.day),
        t.hour,
        t.minute,
    )
}

/// The record of the store for the EMWIN text product `name` with `bytes`, received at
/// `received_at`.
#[must_use]
pub fn input_from(name: &str, bytes: &[u8], received_at: SystemTime) -> BulletinInput {
    let b = parse(bytes);
    let limit = received_at + Duration::from_secs(DAY_SECS);
    let issue_time = b
        .heading
        .as_ref()
        .and_then(|h| {
            let t = h.yygggg.as_bytes();
            let n = |i: usize| {
                std::str::from_utf8(t.get(i..i + 2)?)
                    .ok()?
                    .parse::<u8>()
                    .ok()
            };
            latest_not_after(n(0)?, n(2)?, n(4)?, limit)
        })
        .unwrap_or(received_at);
    let events = b
        .vtec()
        .filter(|v| matches!(v.product_class, 'O' | 'E' | 'X'))
        .map(|v| AlertEvent {
            key: v.event_key(),
            end: v.end.and_then(vtec_time),
        })
        .collect();
    let ugc_expiry = b
        .ugc()
        .filter_map(|u| {
            earliest_not_before(u.expiry.day, u.expiry.hour, u.expiry.minute, issue_time)
        })
        .max();
    let mut areas: Vec<String> = Vec::new();
    for group in b.ugc().flat_map(|u| &u.groups) {
        let kind = match group.kind {
            UgcKind::County => 'C',
            UgcKind::Zone => 'Z',
        };
        for number in group.numbers() {
            let area = format!("{}{kind}{number:03}", group.state);
            if areas.last() != Some(&area) {
                areas.push(area);
            }
        }
    }
    areas.sort();
    areas.dedup();
    BulletinInput {
        name: name.to_owned(),
        bytes: bytes.to_vec(),
        class: b.class.name().to_owned(),
        office: b
            .heading
            .as_ref()
            .map(|h| h.cccc.clone())
            .unwrap_or_default(),
        wmo_header: b
            .heading
            .as_ref()
            .map(|h| h.ttaaii.clone())
            .unwrap_or_default(),
        station: b
            .retention_keys
            .iter()
            .find_map(|k| {
                k.strip_prefix("station:")
                    .or_else(|| k.strip_prefix("airport:"))
            })
            .unwrap_or_default()
            .to_owned(),
        product: b.awips.as_ref().map(|a| a.text.clone()).unwrap_or_default(),
        issue_time,
        received_at,
        retention_keys: b.retention_keys.clone(),
        events,
        ugc_expiry,
        areas,
        index_only: false,
    }
}

#[cfg(test)]
mod tests;
