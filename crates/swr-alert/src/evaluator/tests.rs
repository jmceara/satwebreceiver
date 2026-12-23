// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use proptest::prelude::*;
use swr_config::{AlertCondition, AlertQuietPeriod, AlertRule, AlertSeverity, AlertSource, Real};

use super::*;
use crate::record::{Reading, RecordKind};
use RecordKind::{Raised, Repeated, Resolved, Withdrawn};

/// 2026-12-21, a Monday, 12:00 UTC.
const NOON: Duration = Duration::from_hours(499_404);

#[derive(Debug, Clone, Default)]
struct TestClock {
    seconds: Rc<Cell<u64>>,
    offset: i32,
}

impl Clock for TestClock {
    fn elapsed(&self) -> Duration {
        Duration::from_secs(self.seconds.get())
    }
    fn utc(&self) -> SystemTime {
        at(self.seconds.get())
    }
    fn utc_offset_seconds(&self) -> i32 {
        self.offset
    }
}

/// The time so many seconds after the start of the test.
fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + NOON + Duration::from_secs(seconds)
}

fn rule(source: AlertSource, threshold: Option<f64>, for_seconds: u32) -> AlertRule {
    AlertRule {
        source,
        condition: source.spec().conditions[0],
        threshold: threshold.map(Real),
        for_seconds,
        severity: AlertSeverity::Warning,
        enabled: true,
    }
}

fn hot(for_seconds: u32) -> AlertRule {
    rule(AlertSource::SystemTemperature, Some(80.0), for_seconds)
}

/// The rules, a repeat interval of 10 minutes and no grouping.
fn alerts(rules: &[(&str, AlertRule)]) -> Alerts {
    let mut alerts = Alerts {
        rules: rules
            .iter()
            .map(|(id, rule)| ((*id).to_owned(), rule.clone()))
            .collect(),
        ..Alerts::default()
    };
    alerts.noise.repeat_interval_minutes = 10;
    alerts.noise.grouping_seconds = 0;
    alerts
}

fn quiet(alerts: &mut Alerts, from: &str, to: &str) {
    alerts.noise.quiet_periods = vec![AlertQuietPeriod {
        from: from.into(),
        to: to.into(),
        days: swr_config::ALERT_DAYS.map(str::to_owned).to_vec(),
    }];
}

struct Bench {
    clock: TestClock,
    evaluator: Evaluator<TestClock>,
    out: Vec<AlertRecord>,
}

impl Bench {
    fn new(alerts: &Alerts) -> Self {
        Self::with_offset(alerts, 0)
    }

    fn with_offset(alerts: &Alerts, offset: i32) -> Self {
        let clock = TestClock {
            offset,
            ..TestClock::default()
        };
        Self {
            evaluator: Evaluator::new(clock.clone(), alerts),
            clock,
            out: Vec::new(),
        }
    }

    fn read(&mut self, source: AlertSource, subject: &str, reading: Reading) {
        let observation = Observation {
            source,
            subject,
            reading,
        };
        self.evaluator.observe(&observation, &mut self.out);
    }

    fn temperature(&mut self, celsius: f64) {
        self.read(
            AlertSource::SystemTemperature,
            STATION_SUBJECT,
            Reading::Value(celsius),
        );
    }

    /// Ticks each second until so many seconds after the start.
    fn until(&mut self, seconds: u64) {
        while self.clock.seconds.get() < seconds {
            self.clock.seconds.set(self.clock.seconds.get() + 1);
            self.evaluator.tick(&mut self.out);
        }
    }

    /// The records made since the last call, with their second.
    fn taken(&mut self) -> Vec<(RecordKind, u64)> {
        self.take()
            .iter()
            .map(|r| (r.kind, r.at.duration_since(at(0)).unwrap().as_secs()))
            .collect()
    }

    fn take(&mut self) -> Vec<AlertRecord> {
        std::mem::take(&mut self.out)
    }
}

#[test]
fn a_threshold_without_duration_fires_at_once_and_resolves_the_same_alert() {
    let mut bench = Bench::new(&alerts(&[("hot", hot(0))]));
    bench.temperature(80.0);
    assert_eq!(bench.taken(), [], "the threshold itself is not above it");
    bench.temperature(81.0);
    bench.until(20);
    bench.temperature(79.0);
    let records = bench.take();
    let [raised, resolved] = records.as_slice() else {
        panic!("{records:?}");
    };
    assert_eq!((raised.kind, raised.value), (Raised, Some(81.0)));
    assert_eq!((&*raised.rule, raised.subject_count), ("hot", 1));
    assert_eq!((resolved.kind, resolved.value), (Resolved, Some(79.0)));
    assert_eq!(resolved.alert, raised.alert);
    assert_eq!(resolved.raised, at(0));
    assert_eq!(resolved.resolved, Some(at(20)));
    assert_eq!(bench.evaluator.active_alerts(), 0);
}

#[test]
fn a_threshold_with_duration_fires_only_when_a_reading_confirms_it() {
    let mut bench = Bench::new(&alerts(&[("hot", hot(60))]));
    bench.temperature(90.0);
    bench.until(59);
    bench.temperature(90.0);
    bench.until(75);
    assert_eq!(bench.taken(), []);
    bench.temperature(90.0);
    let records = bench.take();
    assert_eq!(records.len(), 1);
    assert_eq!((records[0].since, records[0].raised), (at(0), at(75)));
}

#[test]
fn below_a_threshold_fires_and_resolves() {
    let mer = rule(AlertSource::SignalMer, Some(4.0), 0);
    let mut bench = Bench::new(&alerts(&[("mer", mer)]));
    for value in [5.0, 3.0, 4.0] {
        bench.read(AlertSource::SignalMer, "s", Reading::Value(value));
    }
    assert_eq!(bench.taken(), [(Raised, 0), (Resolved, 0)]);
}

#[test]
fn flapping_shorter_than_the_duration_never_fires() {
    let mut bench = Bench::new(&alerts(&[("hot", hot(60))]));
    for step in 1..=100 {
        bench.until(step * 30);
        bench.temperature(if step % 2 == 0 { 79.0 } else { 90.0 });
    }
    assert_eq!(bench.taken(), []);
    assert_eq!(bench.evaluator.counters().suppressed, 0);
}

#[test]
fn flapping_without_duration_raises_once_per_interval() {
    let mut bench = Bench::new(&alerts(&[("hot", hot(0))]));
    for step in 0..120 {
        bench.until(step * 10);
        bench.temperature(if step % 2 == 0 { 90.0 } else { 79.0 });
    }
    assert_eq!(
        bench.taken(),
        [(Raised, 0), (Resolved, 10), (Raised, 600), (Resolved, 610)]
    );
    assert_eq!(bench.evaluator.counters().suppressed, 58);
    bench.until(1_300);
    assert_eq!(bench.evaluator.followed_subjects(), 0);
}

#[test]
fn a_state_fires_by_time_alone_and_repeats_until_it_ends() {
    let lost = rule(AlertSource::DeviceDisconnected, None, 60);
    let mut bench = Bench::new(&alerts(&[("lost", lost)]));
    bench.read(AlertSource::DeviceDisconnected, "sdr", Reading::State(true));
    bench.until(1_300);
    bench.read(
        AlertSource::DeviceDisconnected,
        "other",
        Reading::State(false),
    );
    bench.read(
        AlertSource::DeviceDisconnected,
        "sdr",
        Reading::State(false),
    );
    let records = bench.take();
    assert!(records.iter().all(|r| r.alert == records[0].alert));
    assert!(records.iter().all(|r| &*r.subjects[0] == "sdr"));
    bench.out = records;
    assert_eq!(
        bench.taken(),
        [
            (Raised, 60),
            (Repeated, 660),
            (Repeated, 1_260),
            (Resolved, 1_300)
        ]
    );
}

#[test]
fn an_interval_of_zero_never_repeats() {
    let mut settings = alerts(&[
        ("hot", hot(0)),
        ("backup", rule(AlertSource::BackupFailed, None, 0)),
    ]);
    settings.noise.repeat_interval_minutes = 0;
    let mut bench = Bench::new(&settings);
    bench.temperature(90.0);
    bench.until(100_000);
    assert_eq!(bench.taken(), [(Raised, 0)]);
    bench.read(AlertSource::BackupFailed, "full", Reading::Event);
    bench.read(AlertSource::BackupFailed, "full", Reading::Event);
    let now = 100_000;
    assert_eq!(
        bench.taken(),
        [
            (Raised, now),
            (Resolved, now),
            (Raised, now),
            (Resolved, now)
        ]
    );
}

#[test]
fn an_event_that_happens_again_repeats_its_alert_and_ends_after_a_calm_interval() {
    let backup = rule(AlertSource::BackupFailed, None, 0);
    let mut bench = Bench::new(&alerts(&[("backup", backup)]));
    bench.read(AlertSource::BackupFailed, "full", Reading::Event);
    bench.until(100);
    bench.read(AlertSource::BackupFailed, "full", Reading::Unavailable);
    bench.read(AlertSource::BackupFailed, "full", Reading::Event);
    bench.read(AlertSource::BackupFailed, "full", Reading::Event);
    bench.until(2_000);
    let records = bench.take();
    let counts: Vec<u32> = records.iter().map(|r| r.occurrences).collect();
    assert_eq!(counts, [1, 3, 3]);
    bench.out = records;
    assert_eq!(
        bench.taken(),
        [(Raised, 0), (Repeated, 600), (Resolved, 1_200)]
    );
}

#[test]
fn absence_fires_after_the_interval_and_an_arrival_resolves_it() {
    let none = rule(AlertSource::ProductsReceived, Some(2.0), 0);
    let mut bench = Bench::new(&alerts(&[("none", none)]));
    let source = AlertSource::ProductsReceived;
    bench.until(100);
    bench.read(source, "reception-1", Reading::Event);
    bench.until(219);
    assert_eq!(bench.taken(), []);
    bench.until(900);
    bench.read(source, "reception-2", Reading::Event);
    assert_eq!(
        bench.taken(),
        [(Raised, 220), (Repeated, 820), (Resolved, 900)]
    );
    // While the source cannot be read the time does not count, also after an alert.
    for _ in 0..20 {
        bench.until(bench.clock.seconds.get() + 60);
        bench.read(source, STATION_SUBJECT, Reading::Unavailable);
    }
    assert_eq!(bench.taken(), []);
    bench.until(2_220);
    assert_eq!(bench.taken(), [(Raised, 2_220)]);
}

#[test]
fn an_unavailable_reading_neither_fires_nor_clears() {
    let mut bench = Bench::new(&alerts(&[("hot", hot(60))]));
    bench.temperature(90.0);
    bench.until(50);
    bench.temperature(f64::NAN);
    bench.until(70);
    bench.temperature(90.0);
    assert_eq!(bench.taken(), [], "the duration starts again");
    bench.until(130);
    bench.temperature(90.0);
    assert_eq!(bench.taken(), [(Raised, 130)]);
    bench.temperature(f64::NAN);
    bench.until(2_000);
    assert_eq!(bench.taken(), [], "no repeat of what is not known");
    bench.temperature(90.0);
    bench.temperature(20.0);
    assert_eq!(bench.taken(), [(Repeated, 2_000), (Resolved, 2_000)]);
}

#[test]
fn alerts_of_one_rule_in_the_window_are_joined() {
    let used = rule(AlertSource::StorageUsed, Some(90.0), 0);
    let mut settings = alerts(&[("used", used), ("hot", hot(0))]);
    settings.noise.grouping_seconds = 30;
    let mut bench = Bench::new(&settings);
    let source = AlertSource::StorageUsed;
    bench.read(source, "a", Reading::Value(95.0));
    bench.temperature(90.0);
    bench.until(10);
    bench.read(source, "b", Reading::Value(96.0));
    bench.read(source, "gone", Reading::Value(97.0));
    bench.read(source, "gone", Reading::Value(1.0));
    bench.until(40);
    let records = bench.take();
    assert_eq!(records.len(), 2, "one alert for each rule");
    let used = records.iter().find(|r| &*r.rule == "used").unwrap();
    assert_eq!(used.at, at(30));
    assert_eq!(used.subjects, ["a".into(), "b".into()]);
    assert_eq!(bench.evaluator.counters().suppressed, 1);

    bench.read(source, "a", Reading::Value(1.0));
    assert_eq!(bench.taken(), [], "one subject is still active");
    bench.until(630);
    let repeated = bench.take();
    let used = repeated.iter().find(|r| &*r.rule == "used").unwrap();
    assert_eq!((used.kind, used.subject_count), (Repeated, 1));
    assert_eq!(used.subjects, ["b".into()]);
    bench.read(source, "b", Reading::Value(1.0));
    let resolved = bench.take();
    assert_eq!((resolved[0].kind, resolved[0].subject_count), (Resolved, 2));
}

#[test]
fn a_quiet_period_across_midnight_holds_alerts_until_it_ends() {
    let mut critical = hot(0);
    critical.severity = AlertSeverity::Critical;
    let used = rule(AlertSource::StorageUsed, Some(90.0), 0);
    let backup = rule(AlertSource::BackupFailed, None, 0);
    let mer = rule(AlertSource::SignalMer, Some(4.0), 0);
    let mut settings = alerts(&[
        ("backup", backup),
        ("hot", critical),
        ("mer", mer),
        ("used", used),
    ]);
    quiet(&mut settings, "22:00", "07:00");
    // Noon UTC is 09:00 at the station: the period goes from 13 h to 22 h after the start.
    let mut bench = Bench::with_offset(&settings, -3 * 3_600);
    let (start, end) = (13 * 3_600, 22 * 3_600);
    let used = AlertSource::StorageUsed;
    bench.until(start - 60);
    bench.read(used, "old", Reading::Value(95.0));
    assert_eq!(bench.taken(), [(Raised, start - 60)]);

    bench.until(start);
    bench.read(used, "old", Reading::Value(50.0));
    bench.read(used, "new", Reading::Value(95.0));
    bench.read(AlertSource::BackupFailed, "full", Reading::Event);
    bench.read(AlertSource::SignalMer, "s", Reading::Value(1.0));
    assert_eq!(bench.taken(), []);
    bench.temperature(90.0);
    bench.temperature(20.0);
    assert_eq!(bench.taken(), [(Raised, start), (Resolved, start)]);
    bench.read(AlertSource::SignalMer, "s", Reading::Value(9.0));
    assert_eq!(bench.evaluator.counters().suppressed, 1);

    bench.until(end - 1);
    assert_eq!(bench.taken(), []);
    bench.until(end);
    let records = bench.take();
    let kinds: Vec<_> = records.iter().map(|r| (&*r.rule, r.kind)).collect();
    assert_eq!(
        kinds,
        [("backup", Raised), ("used", Resolved), ("used", Raised)]
    );
    assert_eq!(records[1].resolved, Some(at(start)));
    assert_eq!(records[2].since, at(start));
}

#[test]
fn a_quiet_period_holds_repeats() {
    let mut settings = alerts(&[("hot", hot(0))]);
    quiet(&mut settings, "12:05", "13:00");
    let mut bench = Bench::new(&settings);
    bench.temperature(90.0);
    bench.until(3_700);
    assert_eq!(bench.taken(), [(Raised, 0), (Repeated, 3_600)]);
}

#[test]
fn at_the_bound_the_oldest_alert_is_dropped_and_counted_within_its_rule() {
    let used = rule(AlertSource::StorageUsed, Some(90.0), 0);
    let mut bench = Bench::new(&alerts(&[("hot", hot(0)), ("used", used)]));
    bench.temperature(90.0);
    for volume in 0..=MAX_SUBJECTS {
        let volume = format!("v{volume}");
        bench.read(AlertSource::StorageUsed, &volume, Reading::Value(95.0));
    }
    let records = bench.take();
    let withdrawn: Vec<_> = records.iter().filter(|r| r.kind == Withdrawn).collect();
    assert_eq!(withdrawn.len(), 1);
    assert_eq!(&*withdrawn[0].subjects[0], "v0");
    assert_eq!(bench.evaluator.active_alerts(), MAX_SUBJECTS + 1);
    let counters = bench.evaluator.counters();
    assert_eq!((counters.dropped_subjects, counters.dropped_alerts), (1, 1));
    bench.temperature(20.0);
    assert_eq!(bench.taken(), [(Resolved, 0)], "the other rule is intact");
}

#[test]
fn a_record_lists_a_bounded_number_of_subjects() {
    let used = rule(AlertSource::StorageUsed, Some(90.0), 0);
    let mut settings = alerts(&[("used", used)]);
    settings.noise.grouping_seconds = 1;
    let mut bench = Bench::new(&settings);
    for volume in 0..20 {
        // A long name is cut within its bound, between characters.
        let volume = format!("{volume:02}{}", "é".repeat(MAX_SUBJECT_BYTES));
        bench.read(AlertSource::StorageUsed, &volume, Reading::Value(95.0));
    }
    bench.until(1);
    let records = bench.take();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].subject_count, 20);
    assert_eq!(records[0].subjects.len(), MAX_LISTED_SUBJECTS);
    assert!(records[0].subjects[0].len() <= MAX_SUBJECT_BYTES);
}

#[test]
fn a_reload_keeps_unchanged_rules_and_withdraws_the_others() {
    let used = rule(AlertSource::StorageUsed, Some(90.0), 0);
    let mut settings = alerts(&[("changed", hot(0)), ("off", hot(0)), ("used", used)]);
    let mut bench = Bench::new(&settings);
    bench.temperature(90.0);
    bench.read(AlertSource::StorageUsed, "v", Reading::Value(95.0));
    let kept = bench.take().pop().unwrap().alert;

    bench.until(100);
    settings.rules.get_mut("changed").unwrap().threshold = Some(Real(85.0));
    settings.rules.get_mut("off").unwrap().enabled = false;
    settings.rules.insert("new".into(), hot(0));
    settings.noise.repeat_interval_minutes = 5;
    bench.evaluator.reload(&settings, &mut bench.out);
    let mut withdrawn: Vec<_> = bench
        .take()
        .iter()
        .map(|r| (r.kind, r.rule.to_string()))
        .collect();
    withdrawn.sort_by(|a, b| a.1.cmp(&b.1));
    assert_eq!(
        withdrawn,
        [(Withdrawn, "changed".into()), (Withdrawn, "off".into())]
    );

    bench.temperature(90.0);
    let raised: Vec<_> = bench.take().iter().map(|r| r.rule.to_string()).collect();
    assert_eq!(raised, ["changed", "new"]);
    bench.until(300);
    let repeated = bench.take();
    assert_eq!(repeated.len(), 1, "the new interval applies");
    assert_eq!((repeated[0].kind, repeated[0].alert), (Repeated, kept));
    bench.read(AlertSource::StorageUsed, "v", Reading::Value(1.0));
    assert_eq!(bench.take()[0].alert, kept);
}

#[test]
fn a_reload_reports_a_resolution_a_quiet_period_held() {
    let mut settings = alerts(&[("hot", hot(0))]);
    quiet(&mut settings, "12:01", "13:00");
    let mut bench = Bench::new(&settings);
    bench.temperature(90.0);
    bench.until(60);
    bench.temperature(20.0);
    settings.rules.clear();
    bench.evaluator.reload(&settings, &mut bench.out);
    assert_eq!(bench.taken(), [(Raised, 0), (Resolved, 60)]);
}

fn all_kinds() -> Alerts {
    let mut settings = alerts(&[
        ("absent", rule(AlertSource::ProductsReceived, Some(1.0), 0)),
        ("event", rule(AlertSource::BackupFailed, None, 0)),
        ("state", rule(AlertSource::DeviceDisconnected, None, 5)),
        ("value", rule(AlertSource::StorageUsed, Some(50.0), 0)),
    ]);
    quiet(&mut settings, "12:10", "12:40");
    settings.noise.repeat_interval_minutes = 1;
    settings
}

proptest! {
    /// Whatever is observed, the state stays within its bounds and each alert has a coherent
    /// life: raised once, first; finished at most once, last.
    #[test]
    fn no_sequence_of_observations_exceeds_the_bounds(
        grouping in 0_u32..20,
        steps in prop::collection::vec((0_usize..4, 0_u32..200, 0_u8..6, 0_u64..40), 1..1_500),
    ) {
        let mut settings = all_kinds();
        settings.noise.grouping_seconds = grouping;
        let sources = [
            AlertSource::ProductsReceived,
            AlertSource::BackupFailed,
            AlertSource::DeviceDisconnected,
            AlertSource::StorageUsed,
        ];
        let mut bench = Bench::new(&settings);
        for (source, subject, reading, pause) in steps {
            let reading = match reading {
                0 => Reading::State(false),
                1 => Reading::State(true),
                2 => Reading::Value(10.0),
                3 => Reading::Value(90.0),
                4 => Reading::Event,
                _ => Reading::Unavailable,
            };
            // Most steps follow at once, so that the bounds are reached.
            bench.clock.seconds.set(bench.clock.seconds.get() + pause.saturating_sub(35));
            bench.read(sources[source], &format!("s{subject}"), reading);
            bench.evaluator.tick(&mut bench.out);
            for state in &bench.evaluator.rules {
                prop_assert!(state.subject_count() <= MAX_SUBJECTS);
                prop_assert!(state.alert_count() <= MAX_SUBJECTS);
            }
        }
        let mut open = std::collections::BTreeSet::new();
        let mut last = 0;
        for record in &bench.out {
            prop_assert!(record.subjects.len() <= MAX_LISTED_SUBJECTS);
            prop_assert!(record.subject_count >= record.subjects.len().max(1));
            match record.kind {
                Raised => {
                    prop_assert!(record.alert > last);
                    last = record.alert;
                    open.insert(record.alert);
                }
                Repeated => prop_assert!(open.contains(&record.alert)),
                Resolved | Withdrawn => prop_assert!(open.remove(&record.alert)),
            }
        }
        prop_assert_eq!(open.len(), bench.evaluator.active_alerts());
    }
}

#[test]
fn a_reading_the_condition_does_not_use_is_ignored() {
    let mut bench = Bench::new(&all_kinds());
    bench.read(AlertSource::StorageUsed, "v", Reading::State(true));
    bench.read(AlertSource::DeviceDisconnected, "d", Reading::Event);
    bench.read(AlertSource::BackupFailed, "b", Reading::Value(1.0));
    assert_eq!(bench.evaluator.followed_subjects(), 0);
    assert_eq!(bench.take(), []);
    assert_eq!(
        AlertCondition::ALL.len(),
        5,
        "a new condition needs its evaluation tested here"
    );
}
