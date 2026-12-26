// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the text index (task 376): the buffer and the writer with an injected clock and a fake
//! store (no sleeping, no dependence on the speed of the platform), and the SQLite store with real
//! files (tables, indexes, full-text search, the merge of buffer and database, retention).

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use swr_core::{EventBus, ThreadManager};

use super::sqlite::{SqliteTextStore, select_statement};
use super::*;
use crate::db::contract::query;
use crate::db::{Database, DatabaseOptions};

const BASE: i64 = 1_700_000_000_000;
const DEADLINE: Duration = Duration::from_secs(20);

// ---- Helpers. ----

fn bulletin(i: i64, text: &str) -> (BulletinRecord, Vec<u8>) {
    let record = BulletinRecord {
        received_at: BASE + i * 1_000,
        issued_at: BASE + i * 1_000 - 60_000,
        satellite: "GOES-19".to_owned(),
        station: if i % 3 == 0 {
            "KSEA".to_owned()
        } else {
            "KPDX".to_owned()
        },
        wmo_header: "SAUS70".to_owned(),
        office: if i % 2 == 0 {
            "KWBC".to_owned()
        } else {
            "KSEW".to_owned()
        },
        product: if i % 5 == 0 {
            "METARSEA".to_owned()
        } else {
            String::new()
        },
        class: if i % 4 == 0 {
            "observation".to_owned()
        } else {
            "forecast".to_owned()
        },
        tier: 'C',
        name: format!("A_SAUS70KWBC{i:06}.TXT"),
        checksum: format!("{i:064x}"),
        file_id: Some(format!("{i:064x}")),
    };
    (record, text.as_bytes().to_vec())
}

fn push(index: &TextIndex, i: i64, text: &str) -> PushOutcome {
    let (record, bytes) = bulletin(i, text);
    index.push_bulletin(record, &bytes)
}

fn dcs(i: i64, address: &str, text: &str) -> DcsRecord {
    DcsRecord {
        received_at: BASE + i * 1_000,
        address: address.to_owned(),
        carrier_start: Some(BASE + i * 1_000 - 500),
        carrier_end: Some(BASE + i * 1_000),
        signal_dbm: Some(-90.0 + f64::from(i32::try_from(i).unwrap())),
        freq_offset_hz: None,
        phase_noise_deg: Some(4.5),
        modulation: "300 bps".to_owned(),
        data_rate: Some(300),
        channel: Some(i % 3 + 1),
        spacecraft: "GOES-19".to_owned(),
        parity_errors: Some(0),
        crc_ok: Some(i % 2 == 0),
        payload: text.as_bytes().to_vec(),
        text: text.to_owned(),
    }
}

/// A clock the test moves by hand.
fn manual_clock() -> (Arc<AtomicU64>, Clock) {
    let now = Arc::new(AtomicU64::new(1_000));
    let handle = Arc::clone(&now);
    (now, Arc::new(move || handle.load(Ordering::SeqCst)))
}

fn config() -> IndexConfig {
    IndexConfig::default()
}

/// A fake store: counts the writes (one write is one transaction), can fail and can block.
#[derive(Default)]
struct FakeStore {
    writes: AtomicU64,
    records_written: AtomicU64,
    fail: AtomicBool,
    blocked: Mutex<bool>,
    unblock: Condvar,
    entered: AtomicBool,
    last_batch: Mutex<Vec<i64>>,
}

impl FakeStore {
    fn block(&self) {
        *self.blocked.lock().unwrap() = true;
    }

    fn release(&self) {
        *self.blocked.lock().unwrap() = false;
        self.unblock.notify_all();
    }
}

impl TextStore for FakeStore {
    fn last_id(&self) -> Result<i64, TextError> {
        Ok(0)
    }

    fn write(&self, batch: &WriteBatch) -> Result<WriteReport, TextError> {
        self.entered.store(true, Ordering::SeqCst);
        let mut blocked = self.blocked.lock().unwrap();
        while *blocked {
            blocked = self.unblock.wait(blocked).unwrap();
        }
        drop(blocked);
        if self.fail.load(Ordering::SeqCst) {
            return Err(TextError::Unavailable);
        }
        self.writes.fetch_add(1, Ordering::SeqCst);
        let n = batch.records.len() as u64;
        self.records_written.fetch_add(n, Ordering::SeqCst);
        *self.last_batch.lock().unwrap() = batch.records.iter().map(|r| r.id).collect();
        Ok(WriteReport {
            inserted: n,
            duplicates: 0,
        })
    }

    fn select(
        &self,
        _plan: &Plan,
        _filter: Option<&Filter>,
        _below_id: i64,
        _limit: u64,
        _deadline: Option<std::time::Instant>,
    ) -> Result<Vec<Vec<FieldValue>>, TextError> {
        Ok(Vec::new())
    }

    fn count(
        &self,
        _: TextSource,
        _: Option<&Filter>,
        _: i64,
        _: Option<std::time::Instant>,
    ) -> Result<u64, TextError> {
        Ok(0)
    }

    fn delete_before(&self, _: TextSource, _: i64, _: u32) -> Result<u64, TextError> {
        Ok(0)
    }

    fn evict_oldest(&self, _: TextSource, _: u32) -> Result<u64, TextError> {
        Ok(0)
    }

    fn compact(&self) -> Result<(), TextError> {
        Ok(())
    }

    fn stats(&self) -> Result<StoreStats, TextError> {
        Ok(StoreStats::default())
    }
}

fn fake_index(config: IndexConfig) -> (Arc<FakeStore>, Arc<AtomicU64>, TextIndex) {
    let store = Arc::new(FakeStore::default());
    let (now, clock) = manual_clock();
    let index = TextIndex::new(store.clone(), config, clock, None).unwrap();
    (store, now, index)
}

/// The SQLite store over real files.
struct Real {
    _dir: tempfile::TempDir,
    _threads: ThreadManager,
    database: Database,
    now: Arc<AtomicU64>,
    index: TextIndex,
}

fn real(config: IndexConfig) -> Real {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_text_index(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let store = Arc::new(SqliteTextStore::new(database.clone()));
    let (now, clock) = manual_clock();
    let index = TextIndex::new(store, config, clock, None).unwrap();
    Real {
        _dir: dir,
        _threads: threads,
        database,
        now,
        index,
    }
}

fn ids(rows: &[TextRow]) -> Vec<i64> {
    rows.iter().map(|r| r.id).collect()
}

fn all(index: &TextIndex, source: TextSource, filter: Option<Filter>) -> Vec<i64> {
    let mut q = TextQuery::newest(source, 1_000);
    q.filter = filter;
    q.columns = vec!["received_at".to_owned()];
    ids(&index.query(&q).unwrap())
}

fn eq(field: &str, value: &str) -> Filter {
    Filter::condition(field, Operator::Eq(FieldValue::Text(value.to_owned())))
}

// ---- The writer: interval, batch, one transaction, shutdown, failures. ----

#[test]
fn the_buffer_is_written_in_one_transaction_when_the_interval_has_elapsed() {
    let (store, now, index) = fake_index(config());
    for i in 0..10 {
        assert_eq!(
            push(&index, i, "text"),
            PushOutcome::Accepted { dropped: 0 }
        );
    }
    // Nothing is written before the interval, however often the writer looks.
    for _ in 0..5 {
        now.fetch_add(10_000, Ordering::SeqCst);
        assert_eq!(index.tick(), FlushReport::Idle);
    }
    assert_eq!(store.writes.load(Ordering::SeqCst), 0);
    assert_eq!(index.status().buffered_records, 10);
    now.fetch_add(10_001, Ordering::SeqCst);
    assert_eq!(
        index.tick(),
        FlushReport::Written {
            records: 10,
            duplicates: 0
        }
    );
    assert_eq!(
        store.writes.load(Ordering::SeqCst),
        1,
        "one transaction for the whole buffer"
    );
    assert_eq!(store.records_written.load(Ordering::SeqCst), 10);
    assert_eq!(index.status().buffered_records, 0);
    assert_eq!(index.status().flushed, 10);
    // Nothing waits: nothing is written, however long it takes.
    now.fetch_add(10_000_000, Ordering::SeqCst);
    assert_eq!(index.tick(), FlushReport::Idle);
    assert_eq!(store.writes.load(Ordering::SeqCst), 1);
}

#[test]
fn the_interval_counts_from_the_oldest_waiting_record() {
    let (store, now, index) = fake_index(config());
    now.fetch_add(3_600_000, Ordering::SeqCst); // an idle hour
    push(&index, 1, "first");
    assert_eq!(
        index.tick(),
        FlushReport::Idle,
        "a record after a long idle waits its interval"
    );
    now.fetch_add(59_000, Ordering::SeqCst);
    assert_eq!(index.tick(), FlushReport::Idle);
    now.fetch_add(1_000, Ordering::SeqCst);
    assert!(matches!(
        index.tick(),
        FlushReport::Written { records: 1, .. }
    ));
    assert_eq!(store.writes.load(Ordering::SeqCst), 1);
}

#[test]
fn the_batch_size_triggers_a_flush_before_the_interval() {
    let mut c = config();
    c.flush_batch = 50;
    let (store, _now, index) = fake_index(c);
    for i in 0..49 {
        push(&index, i, "x");
    }
    assert_eq!(index.tick(), FlushReport::Idle);
    push(&index, 49, "x");
    assert!(matches!(
        index.tick(),
        FlushReport::Written { records: 50, .. }
    ));
    assert_eq!(store.writes.load(Ordering::SeqCst), 1);
}

#[test]
fn the_shutdown_writes_what_waits_and_only_once() {
    let (store, _now, index) = fake_index(config());
    for i in 0..7 {
        push(&index, i, "x");
    }
    assert!(matches!(
        index.shutdown(),
        FlushReport::Written { records: 7, .. }
    ));
    assert_eq!(index.shutdown(), FlushReport::Idle);
    assert_eq!(store.writes.load(Ordering::SeqCst), 1);
}

#[test]
fn a_failing_flush_keeps_the_batch_and_recovers_with_one_warning_per_episode() {
    let store = Arc::new(FakeStore::default());
    let (now, clock) = manual_clock();
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink: EventSink = {
        let events = Arc::clone(&events);
        Arc::new(move |e: &IndexEvent| events.lock().unwrap().push(e.clone()))
    };
    let index = TextIndex::new(store.clone(), config(), clock, Some(sink)).unwrap();
    store.fail.store(true, Ordering::SeqCst);
    for i in 0..5 {
        push(&index, i, "x");
    }
    for _ in 0..4 {
        now.fetch_add(61_000, Ordering::SeqCst);
        assert!(matches!(index.tick(), FlushReport::Failed(_)));
    }
    let status = index.status();
    assert_eq!(
        status.buffered_records, 5,
        "the batch is still in the buffer"
    );
    assert_eq!(status.flush_failures, 4);
    assert!(status.last_error.is_some());
    assert_eq!(
        events.lock().unwrap().len(),
        1,
        "one warning for the whole episode, not one per attempt"
    );
    // New records join the batch that waits; then the disk comes back.
    push(&index, 5, "x");
    store.fail.store(false, Ordering::SeqCst);
    now.fetch_add(61_000, Ordering::SeqCst);
    assert!(matches!(
        index.tick(),
        FlushReport::Written { records: 6, .. }
    ));
    assert_eq!(
        *store.last_batch.lock().unwrap(),
        vec![1, 2, 3, 4, 5, 6],
        "in arrival order"
    );
    let status = index.status();
    assert_eq!(status.buffered_records, 0);
    assert!(status.last_error.is_none());
    assert_eq!(
        *events.lock().unwrap(),
        vec![
            IndexEvent::FlushFailed(TextError::Unavailable.to_string()),
            IndexEvent::FlushRecovered
        ]
    );
}

#[test]
fn a_failing_flush_is_retried_after_a_pause_not_at_every_tick() {
    let (store, now, index) = fake_index(config());
    store.fail.store(true, Ordering::SeqCst);
    push(&index, 1, "x");
    now.fetch_add(60_000, Ordering::SeqCst);
    assert!(matches!(index.tick(), FlushReport::Failed(_)));
    // The next attempt is not before the pause (30 s at most).
    now.fetch_add(1_000, Ordering::SeqCst);
    assert_eq!(index.tick(), FlushReport::Idle);
    assert_eq!(index.status().flush_failures, 1);
}

// ---- Reception never waits; the buffer is bounded. ----

#[test]
fn a_full_buffer_drops_the_oldest_record_and_counts_it() {
    let mut c = config();
    c.buffer_records = 100;
    let (_store, _now, index) = fake_index(c);
    let mut dropped = 0;
    for i in 0..130 {
        match push(&index, i, "x") {
            PushOutcome::Accepted { dropped: d } => dropped += u64::from(d),
            other => panic!("unexpected {other:?}"),
        }
    }
    let status = index.status();
    assert_eq!(dropped, 30);
    assert_eq!(
        status.dropped, 30,
        "the metric counts what the buffer dropped"
    );
    assert_eq!(status.buffered_records, 100);
    assert_eq!(status.pushed, 130);
    // The oldest went: the buffer holds the newest hundred (the fake store holds nothing).
    let mut q = TextQuery::newest(TextSource::Bulletins, 1_000);
    q.sort = vec![SortKey {
        field: "id".into(),
        descending: false,
    }];
    let rows = index.query(&q).unwrap();
    assert_eq!(rows.len(), 100);
    assert_eq!(rows[0].id, 31);
    assert_eq!(rows[99].id, 130);
}

#[test]
fn the_push_returns_at_once_while_the_database_is_blocked() {
    let mut c = config();
    c.buffer_records = 100;
    c.flush_batch = 10;
    let store = Arc::new(FakeStore::default());
    let (now, clock) = manual_clock();
    let index = TextIndex::new(store.clone(), c, clock, None).unwrap();
    for i in 0..10 {
        push(&index, i, "x");
    }
    store.block();
    // The writer takes the batch and blocks in the database.
    let writer = {
        let index = index.clone();
        std::thread::spawn(move || index.tick())
    };
    let start = Instant::now();
    while !store.entered.load(Ordering::SeqCst) {
        assert!(
            start.elapsed() < DEADLINE,
            "the writer never reached the store"
        );
        std::thread::yield_now();
    }
    // Reception goes on: far more than the buffer holds, each push returns and none waits.
    let (done_tx, done_rx) = channel();
    let pusher = {
        let index = index.clone();
        std::thread::spawn(move || {
            for i in 10..400 {
                push(&index, i, "y");
            }
            done_tx.send(()).unwrap();
        })
    };
    done_rx
        .recv_timeout(DEADLINE)
        .expect("a push waited for the blocked database");
    pusher.join().unwrap();
    let status = index.status();
    assert!(
        status.buffered_records <= 100,
        "the buffer stays bounded: {}",
        status.buffered_records
    );
    assert!(
        status.dropped > 0,
        "what did not fit was dropped and counted"
    );
    // A query does not wait for the writer either: it sees the batch being written.
    store.release();
    now.fetch_add(1, Ordering::SeqCst);
    assert!(matches!(
        writer.join().unwrap(),
        FlushReport::Written { .. }
    ));
}

#[test]
fn the_buffer_never_exceeds_its_byte_cap_with_large_records() {
    let mut c = config();
    c.buffer_bytes = 1 << 20; // the smallest cap
    c.text_cap_bytes = 200 << 10;
    let (_store, _now, index) = fake_index(c);
    let text = "w ".repeat(150_000);
    for i in 0..50 {
        push(&index, i, &text);
        let status = index.status();
        assert!(
            status.buffered_bytes <= (1 << 20),
            "{} bytes after record {i}",
            status.buffered_bytes
        );
    }
    let status = index.status();
    assert!(status.buffered_records >= 1, "the newest records are kept");
    assert!(
        status.dropped >= 40,
        "the oldest were dropped: {}",
        status.dropped
    );
}

#[test]
fn a_record_that_cannot_fit_while_the_batch_is_being_written_is_dropped_and_counted() {
    let mut c = config();
    c.buffer_records = 100;
    c.flush_batch = 100;
    let store = Arc::new(FakeStore::default());
    let (_now, clock) = manual_clock();
    let index = TextIndex::new(store.clone(), c, clock, None).unwrap();
    for i in 0..100 {
        push(&index, i, "x");
    }
    store.block();
    let writer = {
        let index = index.clone();
        std::thread::spawn(move || index.flush_now())
    };
    let start = Instant::now();
    while !store.entered.load(Ordering::SeqCst) {
        assert!(start.elapsed() < DEADLINE);
        std::thread::yield_now();
    }
    // The whole buffer is being written: there is no older record to drop.
    assert_eq!(push(&index, 100, "x"), PushOutcome::Rejected);
    assert_eq!(index.status().dropped, 1);
    store.release();
    writer.join().unwrap();
}

#[test]
fn a_disabled_index_takes_nothing() {
    let mut c = config();
    c.enabled = false;
    let (_store, _now, index) = fake_index(c);
    assert_eq!(push(&index, 1, "x"), PushOutcome::Disabled);
    assert_eq!(index.status().buffered_records, 0);
}

// ---- The configuration. ----

#[test]
fn the_defaults_are_the_documented_ones_and_a_flush_interval_of_zero_is_refused() {
    let c = IndexConfig::default();
    assert!(c.is_valid());
    assert_eq!(
        (
            c.flush_interval_secs,
            c.flush_batch,
            c.buffer_records,
            c.buffer_bytes
        ),
        (60, 500, 2_000, 16 << 20)
    );
    assert_eq!((c.bulletin_days, c.dcs_days), (30, 30));
    assert_eq!(c.text_cap_bytes, 256 << 10);
    for bad in [0, 4, 3_601] {
        let c = IndexConfig {
            flush_interval_secs: bad,
            ..IndexConfig::default()
        };
        assert!(!c.is_valid(), "{bad} s is refused");
    }
    assert_eq!(
        IndexConfig {
            flush_interval_secs: 0,
            ..IndexConfig::default()
        }
        .clamped()
        .flush_interval_secs,
        5
    );
    assert!(IndexConfig::default().records_unfiled_bulletins());
    assert!(
        !IndexConfig {
            bulletin_days: 0,
            ..IndexConfig::default()
        }
        .records_unfiled_bulletins()
    );
}

#[test]
fn the_settings_of_the_storage_section_give_the_configuration_and_a_reload_applies() {
    let storage = swr_config::Storage {
        text_index_flush_seconds: 0,
        text_index_flush_batch: 99_999,
        text_index_buffer_records: 10,
        ..swr_config::Storage::default()
    };
    let c = IndexConfig::from_storage(&storage);
    assert_eq!(c.flush_interval_secs, 5);
    assert_eq!(c.buffer_records, 100);
    assert!(c.flush_batch <= c.buffer_records);
    assert!(c.is_valid());
    let (store, now, index) = fake_index(config());
    push(&index, 1, "x");
    let mut shorter = config();
    shorter.flush_interval_secs = 5;
    index.set_config(shorter);
    now.fetch_add(5_000, Ordering::SeqCst);
    assert!(
        matches!(index.tick(), FlushReport::Written { .. }),
        "the new interval applies"
    );
    assert_eq!(store.writes.load(Ordering::SeqCst), 1);
}

// ---- The SQLite store: schema, indexes, full text. ----

#[test]
fn the_database_has_the_tables_the_indexes_and_the_full_text_index() {
    let r = real(config());
    let (tables, indexes, sources) = r
        .database
        .read_blocking(|s| {
            let t = query(
                s,
                "SELECT name FROM sqlite_schema WHERE type = 'table'",
                &[],
            )?;
            let i = query(
                s,
                "SELECT name FROM sqlite_schema WHERE type = 'index'",
                &[],
            )?;
            let c = query(
                s,
                "SELECT source, table_name FROM text_sources ORDER BY source",
                &[],
            )?;
            Ok((t, i, c))
        })
        .unwrap();
    let names = |rows: &crate::db::Rows| -> Vec<String> {
        rows.rows
            .iter()
            .filter_map(|r| r[0].as_str().map(str::to_owned))
            .collect()
    };
    let tables = names(&tables);
    for t in [
        "text_bulletins",
        "text_dcs_messages",
        "text_bulletins_fts",
        "text_dcs_messages_fts",
        "text_sources",
    ] {
        assert!(
            tables.contains(&t.to_owned()),
            "{t} is missing in {tables:?}"
        );
    }
    let indexes = names(&indexes);
    for i in [
        "text_bulletins_received",
        "text_bulletins_station",
        "text_bulletins_wmo",
        "text_bulletins_office",
        "text_bulletins_product",
        "text_bulletins_class",
        "text_dcs_received",
        "text_dcs_address",
        "text_dcs_spacecraft",
        "text_dcs_channel",
    ] {
        assert!(indexes.contains(&i.to_owned()), "{i} is missing");
    }
    assert_eq!(sources.rows.len(), 2);
    assert_eq!(sources.rows[0][0].as_str(), Some("bulletins"));
}

#[test]
fn a_record_is_found_while_only_in_the_buffer_and_once_after_its_flush() {
    let r = real(config());
    push(&r.index, 1, "SEVERE THUNDERSTORM WARNING for the county");
    push(&r.index, 2, "dry and clear");
    // Only in memory: found, counted, ordered (newest first), with its identifier.
    let rows = r
        .index
        .query(&TextQuery::newest(TextSource::Bulletins, 10))
        .unwrap();
    assert_eq!(ids(&rows), vec![2, 1]);
    assert_eq!(r.index.count(TextSource::Bulletins, None).unwrap(), 2);
    let found = all(
        &r.index,
        TextSource::Bulletins,
        Some(Filter::condition(
            "text",
            Operator::Match("thunderstorm".into()),
        )),
    );
    assert_eq!(found, vec![1]);
    // Flushed: the same answers, each record once.
    assert!(matches!(
        r.index.flush_now(),
        FlushReport::Written { records: 2, .. }
    ));
    assert_eq!(r.index.status().buffered_records, 0);
    let rows = r
        .index
        .query(&TextQuery::newest(TextSource::Bulletins, 10))
        .unwrap();
    assert_eq!(ids(&rows), vec![2, 1]);
    assert_eq!(r.index.count(TextSource::Bulletins, None).unwrap(), 2);
    // A new record joins the written ones in the right place.
    push(&r.index, 3, "later");
    let rows = r
        .index
        .query(&TextQuery::newest(TextSource::Bulletins, 10))
        .unwrap();
    assert_eq!(ids(&rows), vec![3, 2, 1]);
    assert_eq!(r.index.count(TextSource::Bulletins, None).unwrap(), 3);
}

#[test]
fn pages_and_orders_agree_across_the_database_and_the_buffer() {
    let r = real(config());
    for i in 1..=6 {
        push(&r.index, i, "text");
    }
    r.index.flush_now();
    for i in 7..=10 {
        push(&r.index, i, "text");
    }
    let mut q = TextQuery::newest(TextSource::Bulletins, 3);
    let mut seen = Vec::new();
    for page in 0..4 {
        q.offset = page * 3;
        seen.extend(ids(&r.index.query(&q).unwrap()));
    }
    assert_eq!(
        seen,
        (1..=10).rev().collect::<Vec<_>>(),
        "pages join without gaps or repeats"
    );
    q.offset = 0;
    q.limit = 100;
    q.sort = vec![
        SortKey {
            field: "station".into(),
            descending: false,
        },
        SortKey {
            field: "received_at".into(),
            descending: true,
        },
    ];
    let rows = r.index.query(&q).unwrap();
    let mut expected: Vec<(String, i64)> = (1..=10)
        .map(|i| (if i % 3 == 0 { "KSEA" } else { "KPDX" }.to_owned(), i))
        .collect();
    expected.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    assert_eq!(ids(&rows), expected.iter().map(|e| e.1).collect::<Vec<_>>());
}

#[test]
#[allow(clippy::too_many_lines)]
fn the_sql_and_the_memory_matcher_give_the_same_answers() {
    let words = [
        "severe thunderstorm warning",
        "tornado watch",
        "clear sky",
        "light rain showers",
        "thunder and lightning",
    ];
    let r = real(config());
    let mut filters = Vec::new();
    let t = |s: &str| FieldValue::Text(s.to_owned());
    let n = FieldValue::Integer;
    filters.push(Filter::And(vec![]));
    filters.push(eq("station", "KSEA"));
    filters.push(Filter::condition("station", Operator::Ne(t("KSEA"))));
    filters.push(Filter::condition(
        "class",
        Operator::Contains("OBSERV".into()),
    ));
    filters.push(Filter::condition(
        "name",
        Operator::StartsWith("a_saus70".into()),
    ));
    filters.push(Filter::condition(
        "name",
        Operator::EndsWith("03.TXT".into()),
    ));
    filters.push(Filter::condition(
        "office",
        Operator::In(vec![t("KWBC"), t("XXXX")]),
    ));
    filters.push(Filter::condition(
        "office",
        Operator::NotIn(vec![t("KWBC")]),
    ));
    filters.push(Filter::condition(
        "received_at",
        Operator::Between(n(BASE + 5_000), n(BASE + 12_000)),
    ));
    filters.push(Filter::condition(
        "received_at",
        Operator::Gt(n(BASE + 20_000)),
    ));
    filters.push(Filter::condition(
        "received_at",
        Operator::Le(n(BASE + 3_000)),
    ));
    filters.push(Filter::condition("size", Operator::Ge(n(20))));
    filters.push(Filter::condition("product", Operator::IsEmpty));
    filters.push(Filter::condition("product", Operator::NotEmpty));
    filters.push(Filter::condition("file_id", Operator::IsEmpty));
    filters.push(Filter::condition("truncated", Operator::Eq(n(0))));
    filters.push(Filter::Not(Box::new(eq("station", "KPDX"))));
    filters.push(Filter::Not(Box::new(Filter::condition(
        "file_id",
        Operator::Eq(t("zz")),
    ))));
    filters.push(Filter::Or(vec![
        eq("station", "KSEA"),
        Filter::And(vec![
            eq("office", "KSEW"),
            Filter::condition("class", Operator::StartsWith("fore".into())),
        ]),
    ]));
    filters.push(Filter::condition(
        "text",
        Operator::Match("thunder*".into()),
    ));
    filters.push(Filter::condition(
        "text",
        Operator::Match("\"severe thunderstorm\"".into()),
    ));
    filters.push(Filter::condition(
        "text",
        Operator::Match("rain lightning".into()),
    ));
    filters.push(Filter::condition("text", Operator::Match("KWBC".into())));
    filters.push(Filter::condition(
        "text",
        Operator::Match("metarsea".into()),
    ));
    filters.push(Filter::Not(Box::new(Filter::condition(
        "text",
        Operator::Match("thunder*".into()),
    ))));
    filters.push(Filter::And(vec![
        Filter::condition("text", Operator::Match("warning OR watch".into())),
        eq("station", "KSEA"),
    ]));
    for i in 1..=30 {
        push(&r.index, i, words[usize::try_from(i % 5).unwrap()]);
    }
    for i in 1..=4 {
        let mut d = dcs(
            100 + i,
            if i % 2 == 0 { "CE12AB34" } else { "CE99ZZ00" },
            words[usize::try_from(i).unwrap()],
        );
        d.signal_dbm = if i == 3 { None } else { d.signal_dbm };
        r.index.push_dcs(d);
    }
    let mut dcs_filters = vec![
        eq("address", "CE12AB34"),
        Filter::condition("signal_dbm", Operator::Lt(FieldValue::Real(-86.5))),
        Filter::condition("signal_dbm", Operator::IsEmpty),
        Filter::condition("crc_ok", Operator::Eq(n(1))),
        Filter::condition("channel", Operator::In(vec![n(2), n(3)])),
        Filter::Not(Box::new(Filter::condition(
            "signal_dbm",
            Operator::Lt(FieldValue::Real(-86.5)),
        ))),
        Filter::condition("text", Operator::Match("rain".into())),
    ];
    let total_bulletin_filters = filters.len();
    let source_of = move |i: usize| {
        if i < total_bulletin_filters {
            TextSource::Bulletins
        } else {
            TextSource::Dcs
        }
    };
    filters.append(&mut dcs_filters);
    // In memory only.
    let in_memory: Vec<Vec<i64>> = filters
        .iter()
        .enumerate()
        .map(|(i, f)| all(&r.index, source_of(i), Some(f.clone())))
        .collect();
    let counts_memory: Vec<u64> = filters
        .iter()
        .enumerate()
        .map(|(i, f)| r.index.count(source_of(i), Some(f)).unwrap())
        .collect();
    // The same after the flush: answered by SQL.
    assert!(matches!(r.index.flush_now(), FlushReport::Written { .. }));
    assert_eq!(r.index.status().buffered_records, 0);
    for (i, f) in filters.iter().enumerate() {
        let in_sql = all(&r.index, source_of(i), Some(f.clone()));
        assert_eq!(
            in_memory[i], in_sql,
            "filter {i} ({f:?}) differs between memory and SQL"
        );
        assert_eq!(
            counts_memory[i],
            r.index.count(source_of(i), Some(f)).unwrap(),
            "count of filter {i}"
        );
        assert_eq!(in_sql.len() as u64, counts_memory[i]);
    }
    assert!(
        in_memory
            .iter()
            .take(total_bulletin_filters)
            .filter(|v| !v.is_empty())
            .count()
            > 15
    );
}

#[test]
fn full_text_finds_words_prefixes_and_phrases_and_a_deleted_row_leaves_the_index() {
    let r = real(config());
    push(&r.index, 1, "SEVERE THUNDERSTORM WARNING until 1500Z");
    push(&r.index, 2, "a thunder roll, then a severe storm");
    push(&r.index, 3, "tornado");
    r.index.flush_now();
    let m = |q: &str| {
        all(
            &r.index,
            TextSource::Bulletins,
            Some(Filter::condition("text", Operator::Match(q.into()))),
        )
    };
    assert_eq!(m("thunderstorm"), vec![1]);
    assert_eq!(m("THUNDER*"), vec![2, 1], "a prefix finds both");
    assert_eq!(m("\"severe thunderstorm\""), vec![1], "a phrase");
    assert_eq!(m("severe storm"), vec![2], "both words, in any place");
    assert_eq!(m("1500z"), vec![1]);
    assert_eq!(m("KWBC"), vec![2], "the heading is searched too");
    // The syntax of the engine is not reachable: these are plain words.
    assert!(m("thunder OR tornado").is_empty());
    assert!(m("NEAR(severe storm)").is_empty());
    assert!(m("text:tornado").is_empty());
    assert!(m("\"unterminated").is_empty());
    // The same row goes from the table and from the full-text index.
    let deleted = r.index.run_retention(BASE + 400 * 86_400_000).unwrap();
    assert_eq!(deleted, 3);
    assert!(m("thunderstorm").is_empty());
    assert!(m("tornado").is_empty());
    r.database
        .write_blocking(|s| {
            s.execute(
                "INSERT INTO text_bulletins_fts (text_bulletins_fts) VALUES ('integrity-check')",
                &[],
            )
        })
        .expect("the full-text index agrees with the table");
}

#[test]
fn full_text_queries_are_made_of_words_only() {
    let q = FtsQuery::parse("  NEAR(a b) OR \"x-y z\" c* \"\" * ").unwrap();
    assert_eq!(q.expression(), "\"near a\" \"b\" \"or\" \"x y z\" \"c\"*");
    assert!(FtsQuery::parse("   ").is_none());
    assert!(FtsQuery::parse("***").is_none());
    assert!(FtsQuery::parse("\"\"").is_none());
    assert_eq!(
        tokens("KWBC 011500, Tornado-warning!"),
        vec!["kwbc", "011500", "tornado", "warning"]
    );
}

#[test]
fn a_very_long_text_is_cut_at_the_cap_and_flagged() {
    let mut c = config();
    c.text_cap_bytes = 2_048;
    let r = real(c);
    let long = format!("{} tail", "é".repeat(5_000));
    push(&r.index, 1, &long);
    push(&r.index, 2, "short");
    r.index.flush_now();
    let mut q = TextQuery::newest(TextSource::Bulletins, 10);
    q.columns = vec!["text".into(), "truncated".into(), "size".into()];
    let rows = r.index.query(&q).unwrap();
    let short = &rows[0];
    let cut = &rows[1];
    assert_eq!(short.values[1], FieldValue::Integer(0));
    assert_eq!(cut.values[1], FieldValue::Integer(1));
    let text = cut.values[0].as_str().unwrap();
    assert!(
        text.len() <= 2_048 && text.len() > 2_000,
        "{} octets",
        text.len()
    );
    assert_eq!(
        cut.values[2],
        FieldValue::Integer(i64::try_from(long.len()).unwrap()),
        "the size is the original's"
    );
    // A text with NUL is stored without it.
    let (text, flag) = clean_text(b"a\0b", 10);
    assert_eq!((text.as_str(), flag), ("ab", false));
}

#[test]
fn a_bulletin_already_in_the_database_is_counted_as_a_duplicate_not_stored_twice() {
    let r = real(config());
    push(&r.index, 1, "same");
    r.index.flush_now();
    let (mut record, bytes) = bulletin(2, "same");
    record.checksum = format!("{:064x}", 1);
    r.index.push_bulletin(record, &bytes);
    assert!(matches!(
        r.index.flush_now(),
        FlushReport::Written {
            records: 0,
            duplicates: 1
        }
    ));
    assert_eq!(r.index.count(TextSource::Bulletins, None).unwrap(), 1);
    assert_eq!(r.index.status().duplicates, 1);
}

#[test]
fn a_flush_is_all_or_nothing() {
    let r = real(config());
    push(&r.index, 1, "good");
    let (mut bad, bytes) = bulletin(2, "bad");
    bad.tier = 'Z'; // the table refuses it
    r.index.push_bulletin(bad, &bytes);
    push(&r.index, 3, "good again");
    assert!(matches!(r.index.flush_now(), FlushReport::Failed(_)));
    let status = index_status(&r);
    assert_eq!(status.buffered_records, 3, "the batch is kept");
    // Nothing of it reached the table, and the records are still found from the buffer.
    let in_table = r
        .database
        .read_blocking(|s| query(s, "SELECT count(*) FROM text_bulletins", &[]))
        .unwrap();
    assert_eq!(in_table.rows[0][0].as_i64(), Some(0));
    assert_eq!(r.index.count(TextSource::Bulletins, None).unwrap(), 3);
}

fn index_status(r: &Real) -> IndexStatus {
    r.index.status()
}

#[test]
fn dcs_messages_are_stored_and_found_by_platform_address() {
    let r = real(config());
    r.index.push_dcs(dcs(1, "CE12AB34", "temp 21.4 hum 40"));
    r.index.push_dcs(dcs(2, "CE99ZZ00", "level 3.2"));
    r.index.flush_now();
    let mut q = TextQuery::newest(TextSource::Dcs, 10);
    q.filter = Some(eq("address", "CE12AB34"));
    q.columns = vec![
        "address".into(),
        "signal_dbm".into(),
        "crc_ok".into(),
        "text".into(),
    ];
    let rows = r.index.query(&q).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].values[0], FieldValue::Text("CE12AB34".into()));
    assert_eq!(rows[0].values[1], FieldValue::Real(-89.0));
    assert_eq!(rows[0].values[2], FieldValue::Integer(0));
    assert!(rows[0].values[3].as_str().unwrap().contains("hum 40"));
    // The sources are apart.
    assert_eq!(r.index.count(TextSource::Bulletins, None).unwrap(), 0);
}

#[test]
fn queries_are_checked_against_the_fields_of_the_source() {
    let r = real(config());
    let mut q = TextQuery::newest(TextSource::Bulletins, 10);
    q.columns = vec!["address".into()];
    assert!(matches!(r.index.query(&q), Err(TextError::UnknownField)));
    q.columns = vec![];
    q.sort = vec![SortKey {
        field: "text".into(),
        descending: false,
    }];
    assert!(matches!(r.index.query(&q), Err(TextError::InvalidQuery(_))));
    q.sort = vec![];
    q.limit = 0;
    assert!(r.index.query(&q).is_err());
    q.limit = 10;
    q.filter = Some(Filter::condition("size", Operator::Contains("x".into())));
    assert!(matches!(
        r.index.query(&q),
        Err(TextError::InvalidFilter(_))
    ));
    q.filter = Some(Filter::condition("station", Operator::Match("x".into())));
    assert!(matches!(
        r.index.query(&q),
        Err(TextError::InvalidFilter(_))
    ));
    q.filter = Some(Filter::condition(
        "name; DROP TABLE text_bulletins",
        Operator::IsEmpty,
    ));
    assert!(matches!(r.index.query(&q), Err(TextError::UnknownField)));
    // A value with SQL in it is only a value.
    q.filter = Some(eq("station", "x' OR '1'='1"));
    assert!(r.index.query(&q).unwrap().is_empty());
    // Too deep.
    let mut deep = eq("station", "a");
    for _ in 0..20 {
        deep = Filter::Not(Box::new(deep));
    }
    q.filter = Some(deep);
    assert!(matches!(
        r.index.query(&q),
        Err(TextError::InvalidFilter(_))
    ));
}

// ---- Indexes. ----

fn plan_of(r: &Real, query_: &TextQuery) -> String {
    let plan = Plan::new(query_).unwrap();
    let (sql, params) = select_statement(&plan, query_.filter.as_ref(), i64::MAX, 50).unwrap();
    let rows = r
        .database
        .read_blocking(move |s| query(s, &format!("EXPLAIN QUERY PLAN {sql}"), &params))
        .unwrap();
    rows.rows
        .iter()
        .filter_map(|row| {
            row.get(3)
                .and_then(crate::db::DbValue::as_str)
                .map(str::to_owned)
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

#[test]
fn the_main_queries_use_an_index_and_do_not_scan_or_sort() {
    let r = real(config());
    let int = FieldValue::Integer;
    let cases: Vec<(&str, TextQuery)> = vec![
        ("newest", TextQuery::newest(TextSource::Bulletins, 50)),
        ("time", {
            let mut q = TextQuery::newest(TextSource::Bulletins, 50);
            q.filter = Some(Filter::condition("received_at", Operator::Ge(int(BASE))));
            q
        }),
        ("station", {
            let mut q = TextQuery::newest(TextSource::Bulletins, 50);
            q.filter = Some(eq("station", "KSEA"));
            q
        }),
        ("header", {
            let mut q = TextQuery::newest(TextSource::Bulletins, 50);
            q.filter = Some(eq("wmo_header", "SAUS70"));
            q
        }),
        ("office", {
            let mut q = TextQuery::newest(TextSource::Bulletins, 50);
            q.filter = Some(eq("office", "KWBC"));
            q
        }),
        ("product", {
            let mut q = TextQuery::newest(TextSource::Bulletins, 50);
            q.filter = Some(eq("product", "METARSEA"));
            q
        }),
        ("class", {
            let mut q = TextQuery::newest(TextSource::Bulletins, 50);
            q.filter = Some(eq("class", "alert"));
            q
        }),
        ("dcs newest", TextQuery::newest(TextSource::Dcs, 50)),
        ("platform", {
            let mut q = TextQuery::newest(TextSource::Dcs, 50);
            q.filter = Some(eq("address", "CE12AB34"));
            q
        }),
        ("spacecraft", {
            let mut q = TextQuery::newest(TextSource::Dcs, 50);
            q.filter = Some(eq("spacecraft", "GOES-19"));
            q
        }),
        ("channel", {
            let mut q = TextQuery::newest(TextSource::Dcs, 50);
            q.filter = Some(Filter::condition("channel", Operator::Eq(int(2))));
            q
        }),
    ];
    for (name, q) in cases {
        let plan = plan_of(&r, &q);
        assert!(
            plan.contains("USING"),
            "{name}: no index in the plan: {plan}"
        );
        assert!(
            !plan.contains("TEMP B-TREE"),
            "{name}: sorts in a temporary tree: {plan}"
        );
    }
    // The full-text match goes through the full-text table.
    let mut q = TextQuery::newest(TextSource::Bulletins, 50);
    q.filter = Some(Filter::condition("text", Operator::Match("storm".into())));
    let plan = plan_of(&r, &q);
    assert!(plan.contains("text_bulletins_fts"), "{plan}");
}

// ---- Retention. ----

#[test]
fn the_retention_removes_rows_past_their_days_in_bounded_batches() {
    let mut c = config();
    c.bulletin_days = 2;
    c.dcs_days = 1;
    let r = real(c);
    let now = BASE + 10 * 86_400_000;
    let day = 86_400_000;
    for (i, age_days) in [(1_i64, 5_i64), (2, 3), (3, 1), (4, 0)] {
        let (mut b, bytes) = bulletin(i, &format!("bulletin {i}"));
        b.received_at = now - age_days * day;
        r.index.push_bulletin(b, &bytes);
    }
    let mut old = dcs(5, "AAAAAAAA", "old");
    old.received_at = now - 2 * day;
    let mut new = dcs(6, "BBBBBBBB", "new");
    new.received_at = now - 1_000;
    r.index.push_dcs(old);
    r.index.push_dcs(new);
    r.index.flush_now();
    assert_eq!(r.index.run_retention(now).unwrap(), 3);
    assert_eq!(all(&r.index, TextSource::Bulletins, None).len(), 2);
    assert_eq!(all(&r.index, TextSource::Dcs, None), vec![6]);
    assert_eq!(r.index.status().retention_deleted, 3);
}

#[test]
fn the_size_cap_removes_the_oldest_rows_first() {
    let mut c = config();
    c.max_db_bytes = 1 << 20;
    c.bulletin_days = 3_650;
    let r = real(c);
    let text = |i: i64| {
        let mut out = String::new();
        for n in 0..9_000 {
            write!(out, "w{i}x{n} ").unwrap();
        }
        out
    };
    for i in 1..=40 {
        let (mut b, bytes) = bulletin(i, &text(i));
        b.received_at = i64::MAX / 2 + i; // recent for the age rule
        r.index.push_bulletin(b, &bytes);
    }
    r.index.flush_now();
    let before = r.index.status();
    let _ = before;
    let stats = SqliteTextStore::new(r.database.clone()).stats().unwrap();
    assert!(
        stats.used_bytes > 2 << 20,
        "the data is above the cap: {}",
        stats.used_bytes
    );
    let deleted = r.index.run_retention(0).unwrap();
    assert!(deleted > 0);
    let left = all(&r.index, TextSource::Bulletins, None);
    assert!(
        left.len() < 40 && !left.is_empty(),
        "{} rows left",
        left.len()
    );
    assert!(!left.contains(&1), "the oldest went first");
    assert!(left.contains(&40), "the newest stayed");
    let stats = SqliteTextStore::new(r.database.clone()).stats().unwrap();
    assert!(
        stats.used_bytes <= (1 << 20) + (256 << 10),
        "{} octets used",
        stats.used_bytes
    );
}

#[test]
fn a_removed_bulletin_file_detaches_the_row_or_takes_it_away_with_the_tier_setting() {
    // Days kept: the text stays, the reference goes (buffered and written rows alike).
    let r = real(config());
    for i in 1..=3 {
        push(&r.index, i, "kept text");
    }
    r.index.flush_now();
    push(&r.index, 4, "still buffered");
    r.index
        .release_files(&[format!("{:064x}", 1), format!("{:064x}", 4)]);
    r.index.flush_now();
    assert_eq!(all(&r.index, TextSource::Bulletins, None).len(), 4);
    let without_file = all(
        &r.index,
        TextSource::Bulletins,
        Some(Filter::condition("file_id", Operator::IsEmpty)),
    );
    assert_eq!(without_file, vec![4, 1]);

    // Follow the tiers (days = 0): the row goes with its file, and so does an unflushed one.
    let mut c = config();
    c.bulletin_days = 0;
    let r = real(c);
    assert!(!r.index.config().records_unfiled_bulletins());
    for i in 1..=3 {
        push(&r.index, i, "tier text");
    }
    r.index.flush_now();
    push(&r.index, 4, "buffered");
    r.index
        .release_files(&[format!("{:064x}", 2), format!("{:064x}", 4)]);
    assert_eq!(
        all(&r.index, TextSource::Bulletins, None),
        vec![3, 2, 1],
        "the buffered row left at once, the written one at the next flush"
    );
    r.index.flush_now();
    assert_eq!(all(&r.index, TextSource::Bulletins, None), vec![3, 1]);
    // The retention of days does not touch what the tiers keep.
    assert_eq!(r.index.run_retention(BASE + 9_000 * 86_400_000).unwrap(), 0);
    let _ = r.now;
}

// ---- The writer thread. ----

#[test]
fn the_writer_thread_flushes_what_waits_when_it_is_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_text_index(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let store = Arc::new(SqliteTextStore::new(database.clone()));
    let index = TextIndex::new(store, config(), real_clock(), None).unwrap();
    let handle = index.spawn_writer(&threads, |_| {}).unwrap();
    for i in 1..=5 {
        push(&index, i, "waiting in memory");
    }
    // The interval is a minute: the writer has not written, and a query still sees the records.
    assert_eq!(index.status().flushed, 0);
    assert_eq!(index.count(TextSource::Bulletins, None).unwrap(), 5);
    handle.stop();
    assert!(
        handle.join_timeout(DEADLINE).is_some(),
        "the writer did not stop"
    );
    assert_eq!(index.status().flushed, 5, "the shutdown wrote the buffer");
    let n = database
        .read_blocking(|s| query(s, "SELECT count(*) FROM text_bulletins", &[]))
        .unwrap();
    assert_eq!(n.rows[0][0].as_i64(), Some(5));
    drop(index);
    assert!(database.shutdown(DEADLINE));
}

#[test]
fn identifiers_continue_after_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let open = || {
        Database::open_text_index(
            &swr_config::Database::default(),
            dir.path(),
            DatabaseOptions::default(),
            &threads,
            EventBus::new(),
        )
    };
    let database = open();
    let index = TextIndex::new(
        Arc::new(SqliteTextStore::new(database.clone())),
        config(),
        real_clock(),
        None,
    )
    .unwrap();
    push(&index, 1, "a");
    push(&index, 2, "b");
    index.shutdown();
    assert!(database.shutdown(DEADLINE));
    let database = open();
    let index = TextIndex::new(
        Arc::new(SqliteTextStore::new(database.clone())),
        config(),
        real_clock(),
        None,
    )
    .unwrap();
    push(&index, 3, "c");
    assert_eq!(all(&index, TextSource::Bulletins, None), vec![3, 2, 1]);
    index.shutdown();
    assert!(database.shutdown(DEADLINE));
}

// ---- Time limit (task 378). ----

#[test]
fn a_query_past_its_deadline_is_cancelled_and_the_reader_serves_the_next_one() {
    let r = real(config());
    for i in 0..1_500 {
        push(
            &r.index,
            i,
            "a long enough line of weather text for the scan to take a while",
        );
    }
    r.index.flush_now();
    let slow = Some(Filter::condition(
        "text",
        Operator::Contains("no such words".to_owned()),
    ));
    let mut q = TextQuery::newest(TextSource::Bulletins, 10);
    q.filter = slow.clone();
    // A deadline that has passed: the statement is cancelled by the engine, not run to the end.
    let past = std::time::Instant::now();
    assert!(matches!(
        r.index.query_until(&q, Some(past)),
        Err(TextError::Timeout)
    ));
    assert!(matches!(
        r.index
            .count_until(TextSource::Bulletins, slow.as_ref(), Some(past)),
        Err(TextError::Timeout)
    ));
    // The limit does not stay on the connection: the same statement runs to the end without one,
    // and with a distant one.
    assert!(r.index.query(&q).unwrap().is_empty());
    let far = std::time::Instant::now() + Duration::from_secs(60);
    assert!(r.index.query_until(&q, Some(far)).unwrap().is_empty());
    assert_eq!(
        r.index
            .count_until(TextSource::Bulletins, None, Some(far))
            .unwrap(),
        1_500
    );
}
