// SPDX-License-Identifier: GPL-3.0-or-later

//! The clock of the alert evaluation (task 313): monotonic time for the intervals, the system time
//! for the records, and the UTC offset of the time zone of the station for the quiet periods.
//!
//! The zone is `antenna.station.timeZone`, an IANA name looked up in the database compiled into the
//! application (`jiff-tzdb`), so the answer is the same on every platform. Without a name, or with
//! one the database does not have, the quiet periods are read in UTC.

use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime};

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// The zone of a station.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneSource {
    /// The one the station names.
    Station,
    /// UTC, because the station names none.
    NotSet,
    /// UTC, because the database does not have the name.
    Unknown,
}

/// The time zone of a name, and where it came from.
#[must_use]
pub fn zone_of(name: Option<&str>) -> (TimeZone, ZoneSource) {
    let Some(name) = name.filter(|name| !name.is_empty()) else {
        return (TimeZone::UTC, ZoneSource::NotSet);
    };
    jiff_tzdb::get(name)
        .and_then(|(name, data)| TimeZone::tzif(name, data).ok())
        .map_or((TimeZone::UTC, ZoneSource::Unknown), |zone| {
            (zone, ZoneSource::Station)
        })
}

/// The seconds to add to UTC in `zone` at `time`, daylight saving included.
#[must_use]
pub fn offset_seconds(zone: &TimeZone, time: SystemTime) -> i32 {
    Timestamp::try_from(time).map_or(0, |time| zone.to_offset(time).seconds())
}

/// The clock given to the evaluator. Cloning shares the zone, which can be changed while it is used.
#[derive(Clone)]
pub struct StationClock {
    origin: Instant,
    zone: Arc<RwLock<TimeZone>>,
}

impl StationClock {
    /// A clock in UTC.
    #[must_use]
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
            zone: Arc::new(RwLock::new(TimeZone::UTC)),
        }
    }

    /// Uses `zone` from now on.
    pub fn set_zone(&self, zone: TimeZone) {
        *self.zone.write().unwrap_or_else(PoisonError::into_inner) = zone;
    }
}

impl swr_alert::Clock for StationClock {
    fn elapsed(&self) -> Duration {
        self.origin.elapsed()
    }

    fn utc(&self) -> SystemTime {
        SystemTime::now()
    }

    fn utc_offset_seconds(&self) -> i32 {
        let zone = self.zone.read().unwrap_or_else(PoisonError::into_inner);
        offset_seconds(&zone, self.utc())
    }
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use swr_alert::Clock as _;

    use super::*;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    /// 2026-01-15 and 2026-07-15, 12:00 UTC.
    const JANUARY: u64 = 1_768_478_400;
    const JULY: u64 = 1_784_116_800;

    #[test]
    fn the_offset_follows_the_zone_and_its_daylight_saving() {
        for (name, january, july) in [
            ("UTC", 0, 0),
            ("America/Sao_Paulo", -3 * 3_600, -3 * 3_600),
            ("Europe/Lisbon", 0, 3_600),
            ("America/New_York", -5 * 3_600, -4 * 3_600),
            ("Asia/Kolkata", 19_800, 19_800),
            ("Australia/Sydney", 11 * 3_600, 10 * 3_600),
            ("Etc/GMT+3", -3 * 3_600, -3 * 3_600),
        ] {
            let (zone, source) = zone_of(Some(name));
            assert_eq!(source, ZoneSource::Station, "{name}");
            assert_eq!(offset_seconds(&zone, at(JANUARY)), january, "{name}");
            assert_eq!(offset_seconds(&zone, at(JULY)), july, "{name}");
        }
    }

    #[test]
    fn without_a_zone_or_with_an_unknown_one_it_is_utc() {
        for (name, expected) in [
            (None, ZoneSource::NotSet),
            (Some(""), ZoneSource::NotSet),
            (Some("Mars/Olympus"), ZoneSource::Unknown),
        ] {
            let (zone, source) = zone_of(name);
            assert_eq!(source, expected);
            assert_eq!(offset_seconds(&zone, at(JULY)), 0);
        }
    }

    #[test]
    fn the_clock_takes_another_zone_while_it_is_used() {
        let clock = StationClock::new();
        let used = clock.clone();
        assert_eq!(used.utc_offset_seconds(), 0);
        clock.set_zone(zone_of(Some("America/Sao_Paulo")).0);
        assert_eq!(used.utc_offset_seconds(), -3 * 3_600);
    }
}
