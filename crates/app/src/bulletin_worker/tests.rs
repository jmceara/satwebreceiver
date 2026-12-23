// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the bulletin retention at run time (task 212): the settings that feed the policy, the
//! sink that never waits, and the worker thread over a real database.

use std::time::Duration;

use swr_core::{EventBus, ThreadManager};
use swr_plugin_goes_hrit::emwin::BulletinTap;
use swr_storage::bulletins::limits;
use swr_storage::db::{Database, DatabaseOptions};

use super::*;

const FORECAST: &[u8] = b"FPUS56 KSEW 141650\nZFPSEW\n\nZone forecast\n\n$$\n";
const OBSERVATION: &[u8] = b"SAUS31 KWBC 141650\nMETAR KSEA 141650Z 18005KT 10SM CLR 10/05 A3000\n";

#[test]
fn the_default_settings_give_the_default_policy() {
    assert_eq!(policy_from(&Storage::default()), BulletinPolicy::default());
}

#[test]
fn the_settings_feed_the_policy_and_its_limits_match_the_store() {
    let storage = Storage {
        bulletin_budget_mib: 10,
        bulletin_alert_grace_days: 5,
        bulletin_follow_days: 7,
        bulletin_max_event_days: 9,
        bulletin_follow: "station:KSEA, product:KHNX:WSW*".to_owned(),
        bulletin_drop_classes: "other, forecast".to_owned(),
        ..Storage::default()
    };
    let policy = policy_from(&storage);
    assert_eq!(policy.budget_bytes, 10 << 20);
    assert_eq!(
        (
            policy.alert_grace_days,
            policy.follow_days,
            policy.max_event_days
        ),
        (5, 7, 9)
    );
    assert_eq!(policy.follow, ["station:KSEA", "product:KHNX:WSW*"]);
    assert_eq!(policy.drop_classes, ["other", "forecast"]);
    assert!(policy.is_valid());
    // The limits of the settings are the limits of the store, so a valid setting is never clamped.
    let (grace, event, follow) = (limits::GRACE_DAYS, limits::EVENT_DAYS, limits::FOLLOW_DAYS);
    assert_eq!(
        swr_config::BULLETIN_ALERT_GRACE_DAYS,
        (u64::from(grace.0), u64::from(grace.1))
    );
    assert_eq!(
        swr_config::BULLETIN_MAX_EVENT_DAYS,
        (u64::from(event.0), u64::from(event.1))
    );
    assert_eq!(
        swr_config::BULLETIN_FOLLOW_DAYS,
        (u64::from(follow.0), u64::from(follow.1))
    );
    assert_eq!(
        swr_config::BULLETIN_BUDGET_MIB,
        (limits::BUDGET_BYTES.0 >> 20, limits::BUDGET_BYTES.1 >> 20)
    );
    assert_eq!(
        swr_config::MAX_BULLETIN_FOLLOW_ENTRIES,
        limits::FOLLOW_ENTRIES
    );
    assert_eq!(swr_config::MAX_BULLETIN_DROP_ENTRIES, limits::DROP_ENTRIES);
    assert_eq!(
        swr_config::MAX_BULLETIN_ENTRY_CHARS,
        limits::FOLLOW_ENTRY_CHARS
    );
}

/// The stage-level guarantee: with nobody reading the queue, offering far more bulletins than it
/// holds through the tap the stage calls returns every time, and each refusal is counted.
#[test]
fn a_full_queue_never_blocks_the_stage_and_is_counted() {
    let (sender, receiver) = queue(limits::QUEUE.0);
    let tap = BulletinTap::new();
    tap.set(sink(sender));
    let offered = limits::QUEUE.0 * 4;
    let started = Instant::now();
    for _ in 0..offered {
        tap.offer(
            "A_SAUS31KWBC141650_C_KWIN_20261114165000_1.TXT",
            OBSERVATION,
        );
    }
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the offers waited"
    );
    assert_eq!(receiver.len(), limits::QUEUE.0);
    assert_eq!(receiver.dropped(), (offered - limits::QUEUE.0) as u64);
}

fn open_database(dir: &std::path::Path, threads: &ThreadManager) -> Database {
    Database::open_config(
        &swr_config::Database::default(),
        dir,
        DatabaseOptions::default(),
        threads,
        EventBus::new(),
    )
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn the_worker_stores_what_the_stage_offers_and_publishes_the_statistics() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_database(dir.path(), &threads);
    let policy = BulletinPolicy::default();
    let mut store = BulletinStore::open(database, dir.path(), policy.clone()).unwrap();
    let (sender, receiver) = queue(policy.queue_capacity);
    let tap = BulletinTap::new();
    tap.set(sink(sender));
    let status = Status::default();
    let worker_status = status.clone();
    let revision = Arc::new(std::sync::atomic::AtomicU64::new(1));
    let policy_revision = Arc::clone(&revision);
    let worker = threads
        .spawn(
            ThreadSpec::new("swr-bull-test", ThreadRole::LowPriority),
            move |stop| {
                let settings = || {
                    let sequence = policy_revision.load(std::sync::atomic::Ordering::Relaxed);
                    let mut policy = BulletinPolicy::default();
                    if sequence > 1 {
                        policy.follow = vec!["station:KSEA".to_owned()];
                    }
                    (sequence, policy)
                };
                run(&mut store, &receiver, &worker_status, &settings, stop);
                Ok(())
            },
        )
        .unwrap();

    tap.offer("A_FPUS56KSEW141650_C_KWIN_20261114165000_1.TXT", FORECAST);
    tap.offer(
        "A_SAUS31KWBC141650_C_KWIN_20261114165000_2.TXT",
        OBSERVATION,
    );
    // The same bytes again: a duplicate.
    tap.offer(
        "A_SAUS31KWBC141650_C_KWIN_20261114165000_3.TXT",
        OBSERVATION,
    );
    wait_until("the bulletins to be processed", || {
        let s = status.get();
        s.running
            && s.stats.duplicates == 1
            && s.inventory.iter().map(|i| i.items).sum::<u64>() >= 1
    });
    let snapshot = status.get();
    let values = readings(&snapshot);
    assert_eq!(values.len(), NAMES.len());
    assert!(
        values
            .iter()
            .any(|r| r.name == DUPLICATES && matches!(r.value, Some(Value::Integer(1))))
    );
    // A new revision of the settings is applied without a restart: the station is now followed,
    // so its next observation is kept in tier B instead of replacing the latest one.
    revision.store(2, std::sync::atomic::Ordering::Relaxed);
    let later = b"SAUS31 KWBC 141750\nMETAR KSEA 141750Z 18006KT 10SM CLR 10/05 A3001\n";
    tap.offer("A_SAUS31KWBC141750_C_KWIN_20261114175000_4.TXT", later);
    wait_until("the followed observation", || {
        status.get().inventory[1].items == 1
    });
    worker.stop();
    assert!(worker.join_timeout(Duration::from_secs(10)).is_some());
    assert!(!status.get().running);
    assert!(readings(&status.get()).iter().all(|r| r.value.is_none()));
}

#[test]
fn the_readings_are_unavailable_until_the_worker_runs() {
    let values = readings(&Snapshot::default());
    assert_eq!(values.len(), NAMES.len());
    assert!(values.iter().all(|r| r.value.is_none()));
}
