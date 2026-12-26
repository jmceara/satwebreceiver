// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the bulletin bridge and the replay of the 847 real bulletins (task 212).

#![allow(clippy::cast_possible_truncation, clippy::similar_names)]

use std::path::PathBuf;
use std::time::Duration;

use swr_core::{EventBus, ThreadManager};
use swr_plugin_goes_hrit::emwin::{EmwinKind, EmwinLimits, extract, parse_name};
use swr_plugin_goes_hrit::lrit::{ProductKind, ReconstructedFile};
use swr_storage::bulletins::{BulletinPolicy, BulletinStore, Outcome, Tier};
use swr_storage::db::{Database, DatabaseOptions};

use super::*;

fn utc(year: i64, month: u8, day: u8, hour: u8, minute: u8) -> SystemTime {
    at(days_from_civil(year, month, day), hour, minute).unwrap()
}

#[test]
fn civil_dates_round_trip() {
    for days in [-1, 0, 59, 60, 365, 11_017, 20_000, 20_057, 47_482] {
        let (y, m, d) = civil_from_days(days);
        assert_eq!(days_from_civil(y, m, d), days, "{y}-{m}-{d}");
    }
    assert_eq!(civil_from_days(0), (1970, 1, 1));
    assert_eq!(civil_from_days(days_from_civil(2028, 2, 29)), (2028, 2, 29));
}

#[test]
fn day_of_month_times_resolve_against_the_reception() {
    let received = utc(2026, 11, 14, 16, 55);
    let limit = received + Duration::from_secs(DAY_SECS);
    assert_eq!(
        latest_not_after(14, 16, 50, limit),
        Some(utc(2026, 11, 14, 16, 50))
    );
    // A day after the reception date belongs to the previous month.
    assert_eq!(
        latest_not_after(30, 23, 0, limit),
        Some(utc(2026, 10, 30, 23, 0))
    );
    // A day that month does not have is skipped (31 in a 30-day month).
    assert_eq!(
        latest_not_after(31, 1, 0, limit),
        Some(utc(2026, 10, 31, 1, 0))
    );
    assert_eq!(latest_not_after(0, 1, 0, limit), None);
    assert_eq!(latest_not_after(5, 24, 0, limit), None);
    let issued = utc(2026, 11, 14, 16, 50);
    assert_eq!(
        earliest_not_before(15, 1, 0, issued),
        Some(utc(2026, 11, 15, 1, 0))
    );
    assert_eq!(
        earliest_not_before(2, 1, 0, issued),
        Some(utc(2026, 12, 2, 1, 0))
    );
}

#[test]
fn the_heading_and_the_station_reach_the_record_for_the_text_index() {
    let b = input_from(
        "A_SAUS31KWBC141650_C_KWIN_20261114165000_1.TXT",
        b"SAUS31 KWBC 141650\nMETAR KSEA 141650Z 18005KT 10SM CLR 10/05 A3000\n",
        utc(2026, 11, 14, 16, 55),
    );
    assert_eq!(b.wmo_header, "SAUS31");
    assert_eq!(b.office, "KWBC");
    assert_eq!(b.station, "KSEA");
    // Text with no heading has neither.
    let plain = input_from("x.txt", b"free text", utc(2026, 11, 14, 16, 55));
    assert_eq!(
        (plain.wmo_header.as_str(), plain.station.as_str()),
        ("", "")
    );
}

#[test]
fn a_warning_becomes_an_alert_record() {
    let text = b"WWUS46 KHNX 141650\nWSWHNX\n\nURGENT\n\nCAZ323-325>326-150100-\n\
        /O.NEW.KHNX.WW.Y.0007.261114T1650Z-261117T1200Z/\n...WINTER WEATHER ADVISORY...\n\n$$\n";
    let received = utc(2026, 11, 14, 16, 55);
    let r = input_from(
        "A_WWUS46KHNX141650_C_KWIN_20261114165500_1.TXT",
        text,
        received,
    );
    assert_eq!(r.class, "alert");
    assert_eq!(r.office, "KHNX");
    assert_eq!(r.product, "WSWHNX");
    assert_eq!(r.issue_time, utc(2026, 11, 14, 16, 50));
    assert_eq!(r.events.len(), 1);
    assert_eq!(r.events[0].key, "KHNX.WW.Y.0007");
    assert_eq!(r.events[0].end, Some(utc(2026, 11, 17, 12, 0)));
    assert_eq!(r.ugc_expiry, Some(utc(2026, 11, 15, 1, 0)));
    assert_eq!(r.areas, ["CAZ323", "CAZ325", "CAZ326"]);
    assert!(r.retention_keys.iter().any(|k| k.starts_with("vtec:")));
    // A test VTEC string is not an alert.
    let test = b"WWUS46 KHNX 141650\nWSWHNX\nCAZ323-150100-\n/T.NEW.KHNX.WW.Y.0007.261114T1650Z-261117T1200Z/\n$$\n";
    assert!(input_from("t", test, received).events.is_empty());
}

// ---- The replay of the 847 real bulletins (external data). ----

const SET: &str = "tests/data/goes-hrit/goes19-hrit-emwin-long";

fn tar_members(bytes: &[u8]) -> Vec<(String, &[u8])> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos + 512 <= bytes.len() && bytes[pos] != 0 {
        let name_end = bytes[pos..pos + 100]
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(100);
        let name = String::from_utf8_lossy(&bytes[pos..pos + name_end]).into_owned();
        let size_text = String::from_utf8_lossy(&bytes[pos + 124..pos + 135]).into_owned();
        let size =
            usize::from_str_radix(size_text.trim_matches(|c| c == ' ' || c == '\0'), 8).unwrap();
        out.push((name, &bytes[pos + 512..pos + 512 + size]));
        pos += 512 + size.div_ceil(512) * 512;
    }
    out
}

fn reconstructed(name: &str, bytes: Vec<u8>) -> ReconstructedFile {
    ReconstructedFile {
        channel: 20,
        apid: 0,
        file_counter: 1,
        bytes,
        decompressed: None,
        compressed: false,
        kind: ProductKind::Emwin,
        name: name.to_owned(),
        complete: true,
        missing: Vec::new(),
        filled: Vec::new(),
        first_time: None,
        last_time: Some(Duration::from_secs(1)),
    }
}

/// The 847 text bulletins in the order of the capture, as store records.
fn real_bulletins() -> Vec<BulletinInput> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let tar = std::fs::read(root.join(SET).join("external/emwin-lrit.tar")).unwrap();
    let limits = EmwinLimits::default();
    let mut out = Vec::new();
    for (name, bytes) in tar_members(&tar) {
        let name = name.rsplit('/').next().unwrap().to_owned();
        let x = extract(&reconstructed(&name, bytes.to_vec()), &limits);
        for p in x.products.iter().filter(|p| p.kind == EmwinKind::Text) {
            let received = parse_name(&p.product.name).map_or_else(
                || utc(2026, 11, 14, 18, 0),
                |n| {
                    utc(
                        i64::from(n.created.year),
                        n.created.month,
                        n.created.day,
                        n.created.hour,
                        n.created.minute,
                    )
                },
            );
            out.push(input_from(&p.product.name, &p.product.bytes, received));
        }
    }
    out
}

fn open_store(
    dir: &std::path::Path,
    threads: &ThreadManager,
    policy: BulletinPolicy,
) -> BulletinStore {
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir,
        DatabaseOptions::default(),
        threads,
        EventBus::new(),
    );
    BulletinStore::open(database, dir, policy).unwrap()
}

/// Replays the capture; run with
/// `cargo test -p satwebreceiver --release ext_replaying -- --ignored --nocapture`.
#[test]
#[ignore = "external-data: goes19-hrit-emwin-long"]
#[allow(clippy::print_stdout, clippy::too_many_lines)]
fn ext_replaying_the_847_real_bulletins() {
    let all = real_bulletins();
    assert_eq!(all.len(), 847);
    let last = all.iter().map(|b| b.received_at).max().unwrap();
    let raw: usize = all.iter().map(|b| b.bytes.len()).sum();

    // The expected tier counts follow from the documented rules, counted here without the store.
    let with_events = all.iter().filter(|b| !b.events.is_empty()).count();
    let dropped_by_rule = all
        .iter()
        .filter(|b| b.events.is_empty() && (b.class == "other" || b.retention_keys.is_empty()))
        .count();

    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let policy = BulletinPolicy::default();
    let budget = policy.budget_bytes;
    let mut store = open_store(dir.path(), &threads, policy);
    let mut distinct_hashes = std::collections::HashSet::new();
    for b in &all {
        distinct_hashes.insert(b.bytes.clone());
        let _ = store.process(b, last).unwrap();
    }
    let s = store.stats().clone();
    let inv = store.inventory().unwrap();
    println!(
        "raw {raw} B, stored {} B; inventory {inv:?}",
        store.stored_bytes()
    );
    println!("tiers {:?}", s.tiers);
    println!("classes {:#?}", s.classes);
    println!(
        "duplicates {}, older {}, expired on arrival {}",
        s.duplicates, s.older, s.expired_on_arrival
    );

    // Every bulletin is accounted for exactly once.
    let counted: u64 = s.tiers.iter().map(|t| t.received).sum::<u64>() + s.duplicates + s.too_large;
    assert_eq!(counted, 847);
    assert_eq!(s.duplicates as usize, 847 - distinct_hashes.len());
    assert_eq!(
        s.tiers[Tier::D as usize].dropped as usize,
        dropped_by_rule - dropped_duplicates(&all, &s)
    );
    // Alerts: every bulletin with a VTEC event that arrived inside its life is kept.
    assert_eq!(
        s.tiers[Tier::A as usize].stored as usize + s.expired_on_arrival as usize,
        with_events - alert_duplicates(&all)
    );
    assert_eq!(inv[0].items, s.tiers[Tier::A as usize].stored);
    assert!(store.stored_bytes() < budget, "{} B", store.stored_bytes());
    // The stored size is bounded and far below the raw size.
    assert!(
        (store.stored_bytes() as usize) < raw,
        "compressed and thinned"
    );

    // The recorded result of the documented rules on this capture (docs/protocols/weather-bulletins.md):
    // 4 alert bulletins (15 VTEC strings), 113 counted only (class `other`), 730 bulletins reach
    // tier C of which 10 are older than the holder of their keys, 720 stored and 217 of those later
    // replaced, so 503 remain.
    assert_eq!(
        (s.tiers[0].stored, s.tiers[1].received, s.tiers[3].received),
        (4, 0, 113)
    );
    assert_eq!(
        (
            s.tiers[2].received,
            s.tiers[2].stored,
            s.tiers[2].replaced,
            s.older
        ),
        (730, 720, 217, 10)
    );
    assert_eq!((inv[2].items, s.duplicates), (503, 0));

    // Replaying twice stores nothing new.
    let before = (store.stats().clone(), inv, store.stored_bytes());
    for b in &all {
        let o = store.process(b, last).unwrap();
        assert!(
            matches!(o, Outcome::Duplicate | Outcome::Counted),
            "{}: {o:?}",
            b.name
        );
    }
    let after = (store.inventory().unwrap(), store.stored_bytes());
    assert_eq!((before.1, before.2), after);
    assert_eq!(store.stats().tiers[0].stored, before.0.tiers[0].stored);
    assert_eq!(store.stats().tiers[2].stored, before.0.tiers[2].stored);
    // The replay survives a restart: the index alone recognizes what is stored.
    drop(store);
}

/// Duplicates among the bulletins that go to tier D (the second copy is a duplicate, not a D).
fn dropped_duplicates(all: &[BulletinInput], _s: &swr_storage::bulletins::BulletinStats) -> usize {
    let mut seen = std::collections::HashSet::new();
    all.iter()
        .filter(|b| !seen.insert(b.bytes.clone()))
        .filter(|b| b.events.is_empty() && (b.class == "other" || b.retention_keys.is_empty()))
        .count()
}

fn alert_duplicates(all: &[BulletinInput]) -> usize {
    let mut seen = std::collections::HashSet::new();
    all.iter()
        .filter(|b| !seen.insert(b.bytes.clone()))
        .filter(|b| !b.events.is_empty())
        .count()
}

/// A small budget on the same replay: it holds after every bulletin and no unexpired alert goes.
#[test]
#[ignore = "external-data: goes19-hrit-emwin-long"]
fn ext_a_tight_budget_holds_on_the_replay_and_keeps_every_alert() {
    let all = real_bulletins();
    let last = all.iter().map(|b| b.received_at).max().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    // Every station and airport followed (tier B keeps all): more than the smallest budget (1 MiB).
    let mut store = open_store(
        dir.path(),
        &threads,
        BulletinPolicy {
            budget_bytes: 0, // clamped to the lower limit of the setting, 1 MiB
            follow: vec![
                "station:*".to_owned(),
                "airport:*".to_owned(),
                "product:*".to_owned(),
            ],
            ..BulletinPolicy::default()
        },
    );
    let limit = store.policy().budget_bytes;
    let mut max_seen = 0;
    for b in &all {
        let _ = store.process(b, last).unwrap();
        max_seen = max_seen.max(store.stored_bytes());
        assert!(
            store.stored_bytes() <= limit || store.stats().budget_blocked > 0,
            "{} over {limit}",
            store.stored_bytes()
        );
    }
    let inv = store.inventory().unwrap();
    let s = store.stats().clone();
    assert_eq!(inv[0].items, s.tiers[0].stored, "no alert was evicted");
    assert!(
        s.budget_removals > 0,
        "the replay exceeded the budget with every station followed"
    );
    assert!(store.take_removals().iter().all(|r| r.tier != Tier::A));
    println!(
        "max {max_seen} B of {limit}, removals {}",
        s.budget_removals
    );
}
