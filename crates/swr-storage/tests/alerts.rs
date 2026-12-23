// SPDX-License-Identifier: GPL-3.0-or-later

//! The alert history (task 313): the records of an alert make one row, also when the first one was
//! lost; the filters and pages; the acknowledgment, which later records keep; the bounds by count
//! and age, which never remove an active alert; and the alerts a previous run left active.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use swr_core::{EventBus, StandardState, ThreadManager};
use swr_storage::alerts::{
    self, Acknowledgment, AlertPage, AlertQuery, AlertState, AlertUpdate, Bounds, MAX_NAME_BYTES,
    Step,
};
use swr_storage::db::{Database, DatabaseOptions, DbError};

struct Store {
    database: Database,
    runtime: tokio::runtime::Runtime,
    _threads: ThreadManager,
    _dir: tempfile::TempDir,
}

fn store() -> Store {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    assert_eq!(database.state(), StandardState::Running);
    Store {
        database,
        runtime: tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap(),
        _threads: threads,
        _dir: dir,
    }
}

impl Store {
    fn record(&self, updates: &[AlertUpdate], bounds: Bounds, now: u64) -> u64 {
        alerts::record_blocking(&self.database, updates, bounds, at(now)).unwrap()
    }

    fn list(&self, q: &AlertQuery) -> AlertPage {
        self.runtime
            .block_on(alerts::list(&self.database, q))
            .unwrap()
    }

    fn ids(&self, q: &AlertQuery) -> Vec<String> {
        self.list(q).items.into_iter().map(|a| a.id).collect()
    }

    fn acknowledge(&self, id: &str, user: &str, now: u64) -> Result<Acknowledgment, DbError> {
        self.runtime
            .block_on(alerts::acknowledge(&self.database, id, user, at(now)))
    }
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn update(id: &str, raised: u64, step: Step) -> AlertUpdate {
    AlertUpdate {
        id: id.to_owned(),
        rule: "receiver-lost".to_owned(),
        source: "device.disconnected".to_owned(),
        condition: "active".to_owned(),
        threshold: None,
        severity: "critical".to_owned(),
        subjects: vec!["simulated:sn:1".to_owned()],
        subject_count: 1,
        value: None,
        occurrences: 0,
        since: at(raised - 5),
        raised: at(raised),
        step,
    }
}

fn every() -> AlertQuery {
    AlertQuery {
        limit: 100,
        ..AlertQuery::default()
    }
}

#[test]
fn the_records_of_an_alert_make_one_row() {
    let store = store();
    let mut hot = update("1-1", 100, Step::Raised);
    hot.threshold = Some(80.5);
    hot.value = Some(81.0);
    store.record(&[hot.clone()], Bounds::default(), 100);
    let row = store.list(&every()).items.remove(0);
    assert_eq!(
        (row.state, row.since, row.raised, row.threshold, row.value),
        (AlertState::Active, at(95), at(100), Some(80.5), Some(81.0))
    );
    assert_eq!((row.repeats, row.repeated, row.ended), (0, None, None));

    hot.value = Some(90.0);
    hot.step = Step::Repeated(at(200));
    store.record(&[hot.clone()], Bounds::default(), 200);
    hot.step = Step::Repeated(at(300));
    store.record(&[hot.clone()], Bounds::default(), 300);
    hot.step = Step::Ended(AlertState::Resolved, at(350));
    store.record(&[hot], Bounds::default(), 350);
    let page = store.list(&every());
    assert_eq!(page.total, 1);
    let row = &page.items[0];
    assert_eq!(
        (row.state, row.repeats, row.repeated, row.ended, row.value),
        (
            AlertState::Resolved,
            2,
            Some(at(300)),
            Some(at(350)),
            Some(90.0)
        )
    );
}

#[test]
fn a_later_record_makes_the_row_when_the_first_one_was_lost() {
    let store = store();
    store.record(
        &[update(
            "1-1",
            100,
            Step::Ended(AlertState::Withdrawn, at(150)),
        )],
        Bounds::default(),
        150,
    );
    let row = store.list(&every()).items.remove(0);
    assert_eq!(
        (row.state, row.raised, row.ended),
        (AlertState::Withdrawn, at(100), Some(at(150)))
    );
}

#[test]
fn the_history_is_filtered_and_paged_last_raised_first() {
    let store = store();
    let mut other = update("1-2", 200, Step::Raised);
    other.rule = "low-storage".to_owned();
    other.source = "storage.low_space".to_owned();
    other.severity = "warning".to_owned();
    store.record(
        &[
            update("1-1", 100, Step::Ended(AlertState::Resolved, at(110))),
            other,
            update("1-3", 300, Step::Raised),
        ],
        Bounds::default(),
        300,
    );
    store.acknowledge("1-1", "ana", 400).unwrap();
    let q = every;
    assert_eq!(store.ids(&q()), ["1-3", "1-2", "1-1"]);
    let text = |t: &str| Some(t.to_owned());
    for (query, expected) in [
        (
            AlertQuery {
                from: Some(at(200)),
                ..q()
            },
            vec!["1-3", "1-2"],
        ),
        (
            AlertQuery {
                to: Some(at(200)),
                ..q()
            },
            vec!["1-1"],
        ),
        (
            AlertQuery {
                state: Some(AlertState::Active),
                ..q()
            },
            vec!["1-3", "1-2"],
        ),
        (
            AlertQuery {
                severity: text("warning"),
                ..q()
            },
            vec!["1-2"],
        ),
        (
            AlertQuery {
                source: text("device.disconnected"),
                ..q()
            },
            vec!["1-3", "1-1"],
        ),
        (
            AlertQuery {
                rule: text("low-storage"),
                ..q()
            },
            vec!["1-2"],
        ),
        (
            AlertQuery {
                acknowledged: Some(true),
                ..q()
            },
            vec!["1-1"],
        ),
        (
            AlertQuery {
                acknowledged: Some(false),
                ..q()
            },
            vec!["1-3", "1-2"],
        ),
    ] {
        assert_eq!(store.ids(&query), expected, "{query:?}");
    }
    let page = store.list(&AlertQuery {
        limit: 1,
        offset: 1,
        ..q()
    });
    assert_eq!((page.items[0].id.as_str(), page.total), ("1-2", 3));
    assert_eq!(
        store
            .runtime
            .block_on(alerts::active_count(&store.database)),
        Ok(2)
    );
}

#[test]
fn the_first_acknowledgment_stays_and_later_records_keep_it() {
    let store = store();
    store.record(&[update("1-1", 100, Step::Raised)], Bounds::default(), 100);
    let Ok(Acknowledgment::Done(row)) = store.acknowledge("1-1", "ana", 120) else {
        panic!("not acknowledged");
    };
    assert_eq!(
        (row.acknowledged, row.acknowledged_by.as_deref()),
        (Some(at(120)), Some("ana"))
    );
    assert!(matches!(
        store.acknowledge("1-1", "rui", 130),
        Ok(Acknowledgment::Already(row)) if row.acknowledged_by.as_deref() == Some("ana")
    ));
    assert_eq!(
        store.acknowledge("1-9", "ana", 130),
        Ok(Acknowledgment::NotFound)
    );
    assert!(store.acknowledge("1-1", "", 130).is_err());
    store.record(
        &[update(
            "1-1",
            100,
            Step::Ended(AlertState::Resolved, at(200)),
        )],
        Bounds::default(),
        200,
    );
    let row = store
        .runtime
        .block_on(alerts::get(&store.database, "1-1"))
        .unwrap()
        .unwrap();
    assert_eq!(row.acknowledged, Some(at(120)));
    assert_eq!(row.state, AlertState::Resolved);
}

#[test]
fn the_history_stays_within_its_count_and_age_and_never_drops_an_active_alert() {
    let store = store();
    let bounds = Bounds {
        max_alerts: 5,
        max_age: Duration::from_secs(1_000),
    };
    store.record(&[update("active", 10, Step::Raised)], bounds, 10);
    for n in 0..20_u64 {
        let raised = 100 + n;
        let ended = Step::Ended(AlertState::Resolved, at(raised + 1));
        store.record(
            &[update(&format!("n{n:02}"), raised, ended)],
            bounds,
            raised,
        );
        assert!(store.list(&every()).total <= 5);
    }
    assert_eq!(store.ids(&every()), ["n19", "n18", "n17", "n16", "active"]);
    // By age, with no new record: from the end of each alert.
    assert_eq!(store.record(&[], bounds, 1_119), 2);
    assert_eq!(store.ids(&every()), ["n19", "n18", "active"]);
    assert_eq!(store.record(&[], bounds, 9_000), 2);
    assert_eq!(store.ids(&every()), ["active"]);
}

#[test]
fn a_new_run_withdraws_what_the_previous_one_left_active() {
    let store = store();
    store.record(
        &[
            update("1-1", 100, Step::Raised),
            update("1-2", 100, Step::Ended(AlertState::Resolved, at(110))),
        ],
        Bounds::default(),
        110,
    );
    assert_eq!(
        alerts::withdraw_active_blocking(&store.database, at(500)),
        Ok(1)
    );
    let states: Vec<_> = store
        .list(&every())
        .items
        .into_iter()
        .map(|a| (a.id, a.state, a.ended))
        .collect();
    assert_eq!(
        states,
        [
            ("1-2".to_owned(), AlertState::Resolved, Some(at(110))),
            ("1-1".to_owned(), AlertState::Withdrawn, Some(at(500)))
        ]
    );
}

#[test]
fn a_record_outside_the_limits_stores_nothing() {
    let store = store();
    let good = update("1-1", 100, Step::Raised);
    let mut long = update("1-2", 100, Step::Raised);
    long.subjects = vec!["x".repeat(MAX_NAME_BYTES + 1)];
    let ended_active = update("1-3", 100, Step::Ended(AlertState::Active, at(1)));
    for bad in [long, ended_active] {
        assert_eq!(
            alerts::record_blocking(
                &store.database,
                &[good.clone(), bad],
                Bounds::default(),
                at(100)
            ),
            Err(DbError::InvalidRequest("alert"))
        );
    }
    assert_eq!(store.list(&every()).total, 0);
}

#[test]
fn the_security_sources_can_be_left_out_of_a_listing() {
    let store = store();
    let mut security = update("1-2", 200, Step::Raised);
    security.source = "security.lockout".to_owned();
    let others = [
        update("1-1", 100, Step::Raised),
        security,
        update("1-3", 300, Step::Raised),
    ];
    store.record(&others, Bounds::default(), 300);
    assert_eq!(store.ids(&every()), ["1-3", "1-2", "1-1"]);
    let hidden = AlertQuery {
        hide_security: true,
        ..every()
    };
    assert_eq!(store.ids(&hidden), ["1-3", "1-1"]);
    assert_eq!(
        store.list(&hidden).total,
        2,
        "the total leaves them out too"
    );
}
