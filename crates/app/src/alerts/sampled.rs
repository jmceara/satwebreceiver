// SPDX-License-Identifier: GPL-3.0-or-later

//! The sampled sources (task 314): measurements read from the monitor at a bounded rate, and the
//! failed sign-ins counted over the last minute. Nothing here reads from, or waits for, an
//! acquisition or signal thread: it only turns values the monitor already holds into observations.

use std::collections::{BTreeMap, VecDeque};

use swr_alert::{AlertSource, Observation, Reading, STATION_SUBJECT};
use swr_monitor::Value;

use super::sources::Out;

/// Seconds between two readings of the monitor.
pub const SAMPLE_EVERY: u64 = 5;
/// The window of the rates: the increase of a counter and the failed sign-ins are over this.
const WINDOW: u64 = 60;
/// Clients whose failed sign-ins are counted at once. The least recently active is forgotten
/// beyond it, and counted.
pub const MAX_CLIENTS: usize = 64;
/// Volumes the monitor measures.
const VOLUMES: usize = 4;

/// A measurement the monitor holds, by name, with its value when it can be read.
pub type Measured = (&'static str, Option<f64>);

/// The numeric measurements of a snapshot of the monitor.
#[must_use]
pub fn numbers(snapshot: &swr_monitor::Snapshot) -> Vec<Measured> {
    snapshot
        .measurements
        .iter()
        .map(|m| (m.name, m.value.as_ref().and_then(Value::as_f64)))
        .collect()
}

/// How the value of a measurement is read.
#[derive(Clone, Copy)]
enum Way {
    /// The value itself.
    Level,
    /// The increase of a cumulative counter over the window.
    Increase,
}

/// The measurements of the station as a whole, and the source each one feeds.
const STATION: [(&str, AlertSource, Way); 7] = [
    (
        "reception.sample_loss",
        AlertSource::ReceptionSampleLoss,
        Way::Increase,
    ),
    (
        "reception.buffer_overruns",
        AlertSource::ReceptionBufferOverruns,
        Way::Increase,
    ),
    ("pipeline.mer_db", AlertSource::SignalMer, Way::Level),
    (
        "pipeline.channel_error_rate_percent",
        AlertSource::SignalChannelErrorRate,
        Way::Level,
    ),
    (
        "temperature.cpu_celsius",
        AlertSource::SystemTemperature,
        Way::Level,
    ),
    ("cpu.usage_percent", AlertSource::SystemCpu, Way::Level),
    ("memory.used_percent", AlertSource::SystemMemory, Way::Level),
];

/// The names of the used-share measurements of the volumes, by position.
const VOLUME_USED: [&str; VOLUMES] = [
    "storage.volume0_used_percent",
    "storage.volume1_used_percent",
    "storage.volume2_used_percent",
    "storage.volume3_used_percent",
];

/// Readings of a cumulative counter, over the last [`WINDOW`] seconds.
#[derive(Default)]
struct Counter {
    points: VecDeque<(u64, f64)>,
}

impl Counter {
    /// Adds the value read at second `now` and returns the increase over the window. A counter
    /// that went down was restarted: it counts from there.
    fn increase(&mut self, now: u64, value: f64) -> f64 {
        if self.points.back().is_some_and(|&(_, last)| value < last) {
            self.points.clear();
        }
        self.points.push_back((now, value));
        // The first point is the last one at or before the start of the window.
        while self
            .points
            .get(1)
            .is_some_and(|&(at, _)| at + WINDOW <= now)
        {
            self.points.pop_front();
        }
        self.points
            .front()
            .map_or(0.0, |&(_, first)| (value - first).max(0.0))
    }
}

/// Failed sign-ins of one client, by second, over the last [`WINDOW`] seconds.
#[derive(Default)]
struct Failures {
    seconds: VecDeque<(u64, u32)>,
    /// The second of the last failure, to find the least recently active client.
    last: u64,
}

impl Failures {
    fn prune(&mut self, now: u64) {
        while self
            .seconds
            .front()
            .is_some_and(|&(at, _)| at + WINDOW <= now)
        {
            self.seconds.pop_front();
        }
    }

    fn count(&self) -> u32 {
        self.seconds
            .iter()
            .fold(0, |sum, &(_, n)| sum.saturating_add(n))
    }
}

/// The state of the sampled sources.
#[derive(Default)]
pub struct Sampled {
    counters: BTreeMap<&'static str, Counter>,
    clients: BTreeMap<String, Failures>,
    forgotten: u64,
}

fn reading(out: &mut Out<'_>, source: AlertSource, subject: &str, reading: Reading) {
    out(&Observation {
        source,
        subject,
        reading,
    });
}

impl Sampled {
    /// Clients forgotten because too many failed at once.
    #[must_use]
    pub fn forgotten(&self) -> u64 {
        self.forgotten
    }

    /// Observes every measurement of `values`, read at second `now`. A measurement that cannot
    /// be read is unavailable: it neither fires nor clears a rule.
    pub fn measurements(&mut self, now: u64, values: &[Measured], out: &mut Out<'_>) {
        let find = |name: &str| {
            values
                .iter()
                .find(|(n, _)| *n == name)
                .and_then(|(_, v)| *v)
        };
        for (name, source, way) in &STATION {
            let observed = find(name).map(|value| match way {
                Way::Level => value,
                Way::Increase => self.counters.entry(*name).or_default().increase(now, value),
            });
            reading(
                out,
                *source,
                STATION_SUBJECT,
                observed.map_or(Reading::Unavailable, Reading::Value),
            );
        }
        for (index, name) in VOLUME_USED.iter().enumerate() {
            // A volume that is not there has no reading and no subject.
            if let Some(value) = find(name) {
                let subject = format!("volume{index}");
                reading(
                    out,
                    AlertSource::StorageUsed,
                    &subject,
                    Reading::Value(value),
                );
            }
        }
    }

    /// Counts a failed sign-in of `client` at second `now`.
    pub fn sign_in_failed(&mut self, now: u64, client: &str) {
        if !self.clients.contains_key(client) && self.clients.len() >= MAX_CLIENTS {
            let oldest = self
                .clients
                .iter()
                .min_by_key(|(_, failures)| failures.last)
                .map(|(name, _)| name.clone());
            if let Some(oldest) = oldest {
                self.clients.remove(&oldest);
                self.forgotten = self.forgotten.saturating_add(1);
            }
        }
        let failures = self.clients.entry(client.to_owned()).or_default();
        failures.last = now;
        match failures.seconds.back_mut() {
            Some((at, n)) if *at == now => *n = n.saturating_add(1),
            _ => failures.seconds.push_back((now, 1)),
        }
    }

    /// Observes the failed sign-ins of each client over the last minute. A client whose window
    /// is empty is observed once more, at zero, and forgotten.
    pub fn sign_ins(&mut self, now: u64, out: &mut Out<'_>) {
        for (client, failures) in &mut self.clients {
            failures.prune(now);
            reading(
                out,
                AlertSource::SecuritySignInFailed,
                client,
                Reading::Value(f64::from(failures.count())),
            );
        }
        self.clients
            .retain(|_, failures| !failures.seconds.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The observations of a call, as `source subject value`.
    fn seen(call: impl FnOnce(&mut Out<'_>)) -> Vec<String> {
        let mut seen = Vec::new();
        call(&mut |o: &Observation<'_>| {
            let reading = match o.reading {
                Reading::Value(value) => format!("{value}"),
                other => format!("{other:?}"),
            };
            seen.push(format!("{} {} {reading}", o.source.name(), o.subject));
        });
        seen
    }

    fn only(lines: &[String], source: AlertSource) -> String {
        let found: Vec<_> = lines
            .iter()
            .filter(|line| line.starts_with(source.name()))
            .collect();
        assert_eq!(found.len(), 1, "{lines:?}");
        found[0].clone()
    }

    #[test]
    fn the_levels_are_read_as_they_are_and_an_unreadable_one_is_unavailable() {
        let mut sampled = Sampled::default();
        let values = [
            ("pipeline.mer_db", Some(9.5)),
            ("pipeline.channel_error_rate_percent", Some(2.5)),
            ("temperature.cpu_celsius", None),
            ("cpu.usage_percent", Some(81.0)),
            ("memory.used_percent", Some(40.0)),
            ("storage.volume0_used_percent", Some(91.5)),
            ("storage.volume2_used_percent", Some(10.0)),
        ];
        let lines = seen(|out| sampled.measurements(0, &values, out));
        assert_eq!(
            only(&lines, AlertSource::SignalMer),
            "signal.mer station 9.5"
        );
        assert_eq!(
            only(&lines, AlertSource::SignalChannelErrorRate),
            "signal.channel_error_rate station 2.5"
        );
        assert_eq!(
            only(&lines, AlertSource::SystemTemperature),
            "system.temperature station Unavailable"
        );
        assert_eq!(
            only(&lines, AlertSource::SystemCpu),
            "system.cpu station 81"
        );
        assert_eq!(
            only(&lines, AlertSource::SystemMemory),
            "system.memory station 40"
        );
        let volumes: Vec<_> = lines
            .iter()
            .filter(|l| l.starts_with("storage.used"))
            .collect();
        assert_eq!(
            volumes,
            ["storage.used volume0 91.5", "storage.used volume2 10"]
        );
        // Without a pipeline nothing measures the signal: unavailable, not zero.
        let none = seen(|out| sampled.measurements(5, &[], out));
        assert_eq!(
            only(&none, AlertSource::SignalMer),
            "signal.mer station Unavailable"
        );
    }

    #[test]
    fn a_cumulative_counter_is_read_as_its_increase_over_a_minute() {
        let mut sampled = Sampled::default();
        let mut loss = |now: u64, total: f64| {
            let lines = seen(|out| {
                sampled.measurements(now, &[("reception.sample_loss", Some(total))], out);
            });
            only(&lines, AlertSource::ReceptionSampleLoss)
        };
        // Whatever was lost before the first reading is not an increase.
        assert_eq!(loss(0, 1_000.0), "reception.sample_loss station 0");
        assert_eq!(loss(5, 1_000.0), "reception.sample_loss station 0");
        assert_eq!(loss(10, 1_600.0), "reception.sample_loss station 600");
        assert_eq!(loss(55, 1_600.0), "reception.sample_loss station 600");
        // At 70 s the window starts after the 600: the loss left it.
        assert_eq!(loss(70, 1_600.0), "reception.sample_loss station 0");
        // A restart of the counter counts from its new start.
        assert_eq!(loss(75, 40.0), "reception.sample_loss station 0");
        assert_eq!(loss(80, 90.0), "reception.sample_loss station 50");
    }

    #[test]
    fn buffer_overruns_are_read_alike_and_independently() {
        let mut sampled = Sampled::default();
        let both = |loss, overruns| {
            [
                ("reception.sample_loss", Some(loss)),
                ("reception.buffer_overruns", Some(overruns)),
            ]
        };
        let _ = seen(|out| sampled.measurements(0, &both(0.0, 0.0), out));
        let lines = seen(|out| sampled.measurements(5, &both(0.0, 7.0), out));
        assert_eq!(
            only(&lines, AlertSource::ReceptionBufferOverruns),
            "reception.buffer_overruns station 7"
        );
        assert_eq!(
            only(&lines, AlertSource::ReceptionSampleLoss),
            "reception.sample_loss station 0"
        );
    }

    #[test]
    fn failed_sign_ins_are_counted_by_client_over_a_minute_and_then_end_at_zero() {
        let mut sampled = Sampled::default();
        for second in [0, 0, 1, 2] {
            sampled.sign_in_failed(second, "192.0.2.1");
        }
        sampled.sign_in_failed(3, "192.0.2.2");
        assert_eq!(
            seen(|out| sampled.sign_ins(10, out)),
            [
                "security.sign_in_failed 192.0.2.1 4",
                "security.sign_in_failed 192.0.2.2 1"
            ]
        );
        // The failures at second 0 leave the window at 60.
        assert_eq!(
            seen(|out| sampled.sign_ins(60, out)),
            [
                "security.sign_in_failed 192.0.2.1 2",
                "security.sign_in_failed 192.0.2.2 1"
            ]
        );
        assert_eq!(
            seen(|out| sampled.sign_ins(63, out)),
            [
                "security.sign_in_failed 192.0.2.1 0",
                "security.sign_in_failed 192.0.2.2 0"
            ]
        );
        assert!(seen(|out| sampled.sign_ins(64, out)).is_empty());
    }

    #[test]
    fn the_clients_are_bounded_and_the_least_recent_is_forgotten_and_counted() {
        let mut sampled = Sampled::default();
        for n in 0..MAX_CLIENTS {
            sampled.sign_in_failed(n as u64, &format!("c{n}"));
        }
        assert_eq!(sampled.forgotten(), 0);
        sampled.sign_in_failed(100, "new");
        assert_eq!(sampled.forgotten(), 1);
        let lines = seen(|out| sampled.sign_ins(100, out));
        assert_eq!(lines.len(), MAX_CLIENTS);
        assert!(lines.iter().any(|l| l.contains(" new ")));
        assert!(!lines.iter().any(|l| l.contains(" c0 ")));
    }

    /// The evaluator on a clock that the test moves, one second at a time.
    mod evaluated {
        use std::cell::Cell;
        use std::rc::Rc;
        use std::time::{Duration, SystemTime, UNIX_EPOCH};

        use swr_alert::{AlertRecord, Clock, Evaluator, RecordKind};
        use swr_config::{AlertRule, AlertSeverity, Alerts, Real};

        use super::*;

        #[derive(Clone, Default)]
        pub struct Seconds(Rc<Cell<u64>>);

        impl Clock for Seconds {
            fn elapsed(&self) -> Duration {
                Duration::from_secs(self.0.get())
            }
            fn utc(&self) -> SystemTime {
                UNIX_EPOCH + self.elapsed()
            }
            fn utc_offset_seconds(&self) -> i32 {
                0
            }
        }

        pub fn alerts(rules: &[(AlertSource, f64)], grouping_seconds: u32) -> Alerts {
            let mut alerts = Alerts::default();
            alerts.noise.repeat_interval_minutes = 0;
            alerts.noise.grouping_seconds = grouping_seconds;
            alerts.rules = rules
                .iter()
                .map(|(source, threshold)| {
                    let rule = AlertRule {
                        source: *source,
                        condition: source.spec().conditions[0],
                        threshold: Some(Real(*threshold)),
                        for_seconds: 0,
                        severity: AlertSeverity::Warning,
                        enabled: true,
                    };
                    (source.name().to_owned(), rule)
                })
                .collect();
            alerts
        }

        /// Runs `seconds` steps; `each` makes the observations of a second.
        pub fn run(
            alerts: &Alerts,
            seconds: u64,
            mut each: impl FnMut(u64, &mut Out<'_>),
        ) -> Vec<AlertRecord> {
            let clock = Seconds::default();
            let mut evaluator = Evaluator::new(clock.clone(), alerts);
            let mut records = Vec::new();
            for second in 0..=seconds {
                clock.0.set(second);
                each(second, &mut |o: &Observation<'_>| {
                    evaluator.observe(o, &mut records);
                });
                evaluator.tick(&mut records);
            }
            records
        }

        pub fn kinds(records: &[AlertRecord], source: AlertSource) -> Vec<RecordKind> {
            records
                .iter()
                .filter(|r| r.source == source)
                .map(|r| r.kind)
                .collect()
        }
    }

    #[test]
    fn a_rule_on_each_sampled_source_fires_and_resolves_on_a_synthetic_sequence() {
        use evaluated::{alerts, kinds, run};
        use swr_alert::RecordKind::{Raised, Resolved};

        let rules = [
            (AlertSource::ReceptionSampleLoss, 50.0),
            (AlertSource::ReceptionBufferOverruns, 5.0),
            (AlertSource::SignalMer, 5.0),
            (AlertSource::SignalChannelErrorRate, 50.0),
            (AlertSource::StorageUsed, 50.0),
            (AlertSource::SystemTemperature, 50.0),
            (AlertSource::SystemCpu, 50.0),
            (AlertSource::SystemMemory, 50.0),
        ];
        let mut sampled = Sampled::default();
        let records = run(&alerts(&rules, 0), 120, |second, out| {
            if second % SAMPLE_EVERY != 0 {
                return;
            }
            // Between 20 s and 40 s everything is wrong; the counters grow at 25 s and stay.
            let bad = (20..40).contains(&second);
            let (high, low) = if bad { (90.0, 2.0) } else { (10.0, 20.0) };
            let counted = if second >= 25 { 1_000.0 } else { 0.0 };
            let values = [
                ("reception.sample_loss", Some(counted)),
                ("reception.buffer_overruns", Some(counted)),
                ("pipeline.mer_db", Some(low)),
                ("pipeline.channel_error_rate_percent", Some(high)),
                ("storage.volume1_used_percent", Some(high)),
                ("temperature.cpu_celsius", Some(high)),
                ("cpu.usage_percent", Some(high)),
                ("memory.used_percent", Some(high)),
            ];
            sampled.measurements(second, &values, out);
        });
        for (source, _) in rules {
            assert_eq!(
                kinds(&records, source),
                [Raised, Resolved],
                "{}",
                source.name()
            );
        }
        let volume = records
            .iter()
            .find(|r| r.source == AlertSource::StorageUsed)
            .unwrap();
        assert_eq!(&*volume.subjects[0], "volume1");
        assert_eq!(volume.value, Some(90.0));
    }

    #[test]
    fn an_unreadable_measurement_neither_fires_nor_clears() {
        use evaluated::{alerts, kinds, run};
        use swr_alert::RecordKind::Raised;

        let rules = [(AlertSource::SystemTemperature, 50.0)];
        let mut sampled = Sampled::default();
        let records = run(&alerts(&rules, 0), 60, |second, out| {
            if second % SAMPLE_EVERY != 0 {
                return;
            }
            let value = match second {
                10..=19 => Some(80.0),
                _ if second < 10 => Some(20.0),
                // The sensor is gone, as on Windows.
                _ => None,
            };
            sampled.measurements(second, &[("temperature.cpu_celsius", value)], out);
        });
        assert_eq!(kinds(&records, AlertSource::SystemTemperature), [Raised]);
    }

    #[test]
    fn repeated_failed_sign_ins_raise_one_grouped_alert_that_resolves() {
        use evaluated::{alerts, run};
        use swr_alert::RecordKind::{Raised, Resolved};

        let rules = [(AlertSource::SecuritySignInFailed, 5.0)];
        let mut sampled = Sampled::default();
        let records = run(&alerts(&rules, 10), 150, |second, out| {
            // Three clients guess ten times each, over ten seconds.
            if (20..30).contains(&second) {
                for client in ["192.0.2.1", "192.0.2.2", "192.0.2.3"] {
                    sampled.sign_in_failed(second, client);
                }
            }
            sampled.sign_ins(second, out);
        });
        let kinds: Vec<_> = records.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, [Raised, Resolved], "{records:#?}");
        assert_eq!(records[0].subject_count, 3);
        assert_eq!(records[0].value.map(|v| v >= 5.0), Some(true));
        // The record names the clients and nothing else of the attempts.
        let text = format!("{records:?}");
        assert!(!text.contains("password"));
    }

    #[test]
    fn a_lockout_is_an_event_per_client() {
        use evaluated::{alerts, kinds, run};
        use swr_alert::RecordKind::{Raised, Resolved};

        let rules = [(AlertSource::SecurityLockout, 0.0)];
        let mut alerts = alerts(&rules, 0);
        alerts
            .rules
            .values_mut()
            .for_each(|rule| rule.threshold = None);
        let records = run(&alerts, 10, |second, out| {
            if second == 2 {
                super::super::sources::event(out, AlertSource::SecurityLockout, "192.0.2.9");
            }
        });
        let seen = kinds(&records, AlertSource::SecurityLockout);
        assert_eq!(seen.first(), Some(&Raised));
        assert_eq!(seen.last(), Some(&Resolved));
        assert_eq!(&*records[0].subjects[0], "192.0.2.9");
    }
}
