// SPDX-License-Identifier: GPL-3.0-or-later

//! The noise settings as the evaluation reads them.

use std::time::Duration;

use swr_config::{
    ALERT_DAYS, AlertNoise, AlertQuietPeriod, AlertSeverity, MAX_ALERT_QUIET_PERIODS,
};

use crate::clock::LocalMinute;

/// `alerts.noise` with its texts parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Noise {
    /// Least time between two notices about one subject of a rule; `None` for no repeats.
    pub interval: Option<Duration>,
    /// Window in which the alerts of one rule are joined.
    pub grouping: Duration,
    quiet: Vec<Window>,
    passes: AlertSeverity,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Window {
    from: u16,
    to: u16,
    /// Whether the window starts on each day, Monday first.
    days: [bool; 7],
}

impl Noise {
    pub fn new(settings: &AlertNoise) -> Self {
        let minutes = u64::from(settings.repeat_interval_minutes);
        Self {
            interval: (minutes > 0).then(|| Duration::from_secs(minutes * 60)),
            grouping: Duration::from_secs(u64::from(settings.grouping_seconds)),
            quiet: settings
                .quiet_periods
                .iter()
                .take(MAX_ALERT_QUIET_PERIODS)
                .filter_map(Window::new)
                .collect(),
            passes: settings.quiet_minimum_severity,
        }
    }

    /// Whether an alert of this severity is held back at this minute.
    pub fn holds(&self, severity: AlertSeverity, now: LocalMinute) -> bool {
        severity < self.passes && self.quiet.iter().any(|w| w.contains(now))
    }
}

impl Window {
    /// `None` for a time the validation of the document refuses.
    fn new(period: &AlertQuietPeriod) -> Option<Self> {
        Some(Self {
            from: minute_of_day(&period.from)?,
            to: minute_of_day(&period.to)?,
            days: ALERT_DAYS.map(|day| period.days.iter().any(|d| d == day)),
        })
    }

    fn contains(&self, now: LocalMinute) -> bool {
        let today = self.days[now.day];
        if self.from <= self.to {
            return today && (self.from..self.to).contains(&now.minute);
        }
        let yesterday = self.days[(now.day + 6) % 7];
        (today && now.minute >= self.from) || (yesterday && now.minute < self.to)
    }
}

fn minute_of_day(text: &str) -> Option<u16> {
    if !swr_config::is_time_of_day(text) {
        return None;
    }
    let (hours, minutes) = text.split_once(':')?;
    Some(hours.parse::<u16>().ok()? * 60 + minutes.parse::<u16>().ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: usize, hour: u16, minute: u16) -> LocalMinute {
        LocalMinute {
            day,
            minute: hour * 60 + minute,
        }
    }

    fn quiet(from: &str, to: &str, days: &[&str]) -> Noise {
        Noise::new(&AlertNoise {
            quiet_periods: vec![AlertQuietPeriod {
                from: from.into(),
                to: to.into(),
                days: days.iter().map(|d| (*d).to_owned()).collect(),
            }],
            ..AlertNoise::default()
        })
    }

    #[test]
    fn a_window_across_midnight_belongs_to_the_day_it_starts_on() {
        let noise = quiet("22:00", "07:00", &["sun"]);
        let held = |now| noise.holds(AlertSeverity::Warning, now);
        assert!(!held(at(6, 21, 59)));
        assert!(held(at(6, 22, 0)));
        assert!(held(at(0, 6, 59)));
        assert!(!held(at(0, 7, 0)));
        assert!(!held(at(0, 22, 0)), "Monday night is not in the list");
        assert!(!held(at(6, 3, 0)), "Saturday night is not in the list");
        assert!(!noise.holds(AlertSeverity::Critical, at(6, 23, 0)));
    }

    #[test]
    fn a_window_within_a_day_excludes_its_end() {
        let noise = quiet("12:00", "13:30", &["mon"]);
        let held = |now| noise.holds(AlertSeverity::Information, now);
        assert!(held(at(0, 12, 0)) && held(at(0, 13, 29)));
        assert!(!held(at(0, 13, 30)) && !held(at(1, 12, 30)));
    }
}
