// SPDX-License-Identifier: GPL-3.0-or-later

//! Retention and storage of the classified weather bulletins (task 212, ADR-019).
//!
//! The reception hands each classified bulletin to a bounded queue ([`queue`]); a dedicated thread
//! feeds a [`BulletinStore`], which drops duplicates, assigns a retention tier and keeps what the
//! tier says, inside a total storage budget:
//!
//! | Tier | What | Kept |
//! |---|---|---|
//! | A | an alert (the bulletin carries a VTEC event) | until the expiry of the event plus the grace days; never evicted before its expiry |
//! | B | a product the operator follows | the follow days |
//! | C | any other bulletin with a retention key | the latest one per key: a newer bulletin replaces the older |
//! | D | the classes the policy drops, and a bulletin with no key | not stored, only counted |
//!
//! The metadata is in SQLite (migration 22, `bulletins` and `bulletin_keys`); the text is one zlib
//! file per bulletin, named by its SHA-256, under `<data>/bulletins/`. Statistics are kept per
//! tier and per class ([`BulletinStats`]). The rules and the defaults are documented in
//! `docs/protocols/weather-bulletins.md#retention-tiers` and `docs/modules/swr-storage.md`.
//!
//! The module is independent of the parser: the caller turns a parsed bulletin into a
//! [`BulletinInput`] (the application does it, because this crate does not depend on the plugin).
//! Reception never waits for storage: the queue refuses an entry when it is full and counts it.
//! Every operation of the store is blocking, for a dedicated thread.

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use miniz_oxide::deflate::compress_to_vec_zlib;
use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;
use sha2::{Digest, Sha256};
use swr_core::confine;

use crate::db::contract::{execute, query, transaction, upsert};
use crate::db::{Database, DbError, DbValue};
use crate::text_index::{BulletinRecord, TextIndex};

/// The directory of the compressed bulletins, under the data directory.
pub const BULLETINS_DIR: &str = "bulletins";

/// Limits of the settings of the policy (the settings are clamped to them).
pub mod limits {
    /// Days an alert is kept after its expiry.
    pub const GRACE_DAYS: (u32, u32) = (0, 90);
    /// Longest life of an alert event, in days (the VTEC key has no year: this bounds its age).
    pub const EVENT_DAYS: (u32, u32) = (1, 60);
    /// Days a followed product is kept.
    pub const FOLLOW_DAYS: (u32, u32) = (1, 365);
    /// Entries of the follow list.
    pub const FOLLOW_ENTRIES: usize = 64;
    /// Longest entry of the follow list, in characters.
    pub const FOLLOW_ENTRY_CHARS: usize = 80;
    /// Entries of the list of dropped classes.
    pub const DROP_ENTRIES: usize = 16;
    /// The storage budget, in octets (compressed files).
    pub const BUDGET_BYTES: (u64, u64) = (1 << 20, 64 << 30);
    /// The largest bulletin accepted, in octets.
    pub const BULLETIN_BYTES: (usize, usize) = (4 << 10, 8 << 20);
    /// The capacity of the intake queue.
    pub const QUEUE: (usize, usize) = (16, 65_536);
}

/// Bulletins whose hash was seen recently: a replay or a double broadcast stores nothing again.
const SEEN_CAPACITY: usize = 16_384;
/// Digests of the index-only bulletins remembered to avoid offering a repeat to the index.
const INDEXED_SEEN_CAPACITY: usize = 4_096;
/// Longest text of the `areas` column, in octets.
const AREAS_MAX: usize = 4_096;
/// Longest text of the `event_keys` column, in octets.
const EVENT_KEYS_MAX: usize = 1_024;
/// Removals kept for the caller to log, at most.
const REMOVALS_MAX: usize = 1_024;
/// The compression level of the stored text.
const LEVEL: u8 = 6;

const DAY: Duration = Duration::from_hours(24);

/// The retention tier of a bulletin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    /// Alerts: a VTEC event.
    A,
    /// Products the operator follows.
    B,
    /// The latest bulletin per retention key.
    C,
    /// Counted, not stored.
    D,
}

impl Tier {
    /// Every tier, in order.
    pub const ALL: [Self; 4] = [Self::A, Self::B, Self::C, Self::D];

    /// The letter (`A` to `D`).
    #[must_use]
    pub fn letter(self) -> char {
        match self {
            Self::A => 'A',
            Self::B => 'B',
            Self::C => 'C',
            Self::D => 'D',
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// The settings of the retention policy. Every number has limits ([`limits`]); [`Self::clamped`]
/// brings a value inside them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BulletinPolicy {
    /// Days an alert is kept after its expiry (default 3).
    pub alert_grace_days: u32,
    /// Longest life of an alert event, in days, whatever its VTEC end says (default 14).
    pub max_event_days: u32,
    /// Days a followed product is kept (default 30).
    pub follow_days: u32,
    /// The products followed (tier B): a retention key (`station:KSEA`, `airport:KSEA`,
    /// `product:KHNX:WSWHNX`, `heading:SAUS31:KWBC`) matched exactly, or by prefix when the entry
    /// ends in `*`.
    pub follow: Vec<String>,
    /// Classes (`BulletinClass::name`) that go to tier D (default: `other`).
    pub drop_classes: Vec<String>,
    /// The total size of the stored files, in octets (default 256 MiB).
    pub budget_bytes: u64,
    /// The largest bulletin accepted, in octets (default 1 MiB).
    pub max_bulletin_bytes: usize,
    /// The capacity of the intake queue (default 1024).
    pub queue_capacity: usize,
}

impl Default for BulletinPolicy {
    fn default() -> Self {
        Self {
            alert_grace_days: 3,
            max_event_days: 14,
            follow_days: 30,
            follow: Vec::new(),
            drop_classes: vec!["other".to_owned()],
            budget_bytes: 256 << 20,
            max_bulletin_bytes: 1 << 20,
            queue_capacity: 1024,
        }
    }
}

impl BulletinPolicy {
    /// The policy with every number inside its limits and the lists bounded: entries that are
    /// empty, too long or beyond the count are removed.
    #[must_use]
    pub fn clamped(mut self) -> Self {
        let clamp = |v: u32, (lo, hi): (u32, u32)| v.clamp(lo, hi);
        self.alert_grace_days = clamp(self.alert_grace_days, limits::GRACE_DAYS);
        self.max_event_days = clamp(self.max_event_days, limits::EVENT_DAYS);
        self.follow_days = clamp(self.follow_days, limits::FOLLOW_DAYS);
        self.budget_bytes = self
            .budget_bytes
            .clamp(limits::BUDGET_BYTES.0, limits::BUDGET_BYTES.1);
        self.max_bulletin_bytes = self
            .max_bulletin_bytes
            .clamp(limits::BULLETIN_BYTES.0, limits::BULLETIN_BYTES.1);
        self.queue_capacity = self.queue_capacity.clamp(limits::QUEUE.0, limits::QUEUE.1);
        let keep = |list: &mut Vec<String>, max: usize| {
            list.retain(|e| !e.is_empty() && e.chars().count() <= limits::FOLLOW_ENTRY_CHARS);
            list.truncate(max);
        };
        keep(&mut self.follow, limits::FOLLOW_ENTRIES);
        keep(&mut self.drop_classes, limits::DROP_ENTRIES);
        self
    }

    /// Whether every value is inside its limits (a settings validator reports this).
    #[must_use]
    pub fn is_valid(&self) -> bool {
        *self == self.clone().clamped()
    }

    fn follows(&self, keys: &[String]) -> bool {
        self.follow.iter().any(|f| {
            keys.iter().any(|k| match f.strip_suffix('*') {
                Some(prefix) => k.starts_with(prefix),
                None => k == f,
            })
        })
    }
}

/// A VTEC event named by a bulletin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AlertEvent {
    /// The event key (`KPAH.SV.W.0370`); it has no year.
    pub key: String,
    /// The end of the event; `None` when the bulletin does not say.
    pub end: Option<SystemTime>,
}

/// One classified bulletin, as the parser and the reception describe it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BulletinInput {
    /// The EMWIN file name.
    pub name: String,
    /// The bytes of the bulletin.
    pub bytes: Vec<u8>,
    /// The class name (`alert`, `forecast`, `observation`…).
    pub class: String,
    /// The issuing office (the CCCC), empty when unknown.
    pub office: String,
    /// `T1T2A1A2ii` of the WMO heading, empty when there is none (kept in the text index).
    pub wmo_header: String,
    /// The station or airport the bulletin reports, empty when none (kept in the text index).
    pub station: String,
    /// The AWIPS product identifier, empty when there is none.
    pub product: String,
    /// The issue time.
    pub issue_time: SystemTime,
    /// The time of reception.
    pub received_at: SystemTime,
    /// What a newer bulletin replaces: `kind:value` keys.
    pub retention_keys: Vec<String>,
    /// The VTEC events (operational and experimental only: a test string is not an alert).
    pub events: Vec<AlertEvent>,
    /// The expiry the UGC string states, when it parsed.
    pub ugc_expiry: Option<SystemTime>,
    /// The UGC area codes the bulletin names (`CAZ323`).
    pub areas: Vec<String>,
    /// Task 386: the raw bulletin is not stored. It is recorded in the search database only: no
    /// file, no tier counter, no replacement and no budget are touched.
    pub index_only: bool,
}

/// What became of one bulletin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Stored in this tier; `replaced` older tier C bulletins left because of it.
    Stored {
        /// The tier.
        tier: Tier,
        /// How many older bulletins it replaced.
        replaced: u32,
    },
    /// Tier D: counted, not stored.
    Counted,
    /// The same content was seen before.
    Duplicate,
    /// Every key it would hold is held by a newer bulletin.
    Older,
    /// An alert that had already expired (past the grace days) when it arrived.
    Expired,
    /// Larger than the policy accepts.
    TooLarge,
    /// An index-only bulletin (task 386), offered to the search database with the tier it would
    /// have had; nothing was stored.
    IndexedOnly {
        /// The tier the policy gives it.
        tier: Tier,
    },
}

/// Why a stored bulletin left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RemovalReason {
    /// Replaced by a newer bulletin of the same key (tier C).
    Replaced,
    /// Past its retention (tier A: expiry plus grace; tier B: follow days).
    Expired,
    /// Removed to bring the storage inside the budget.
    Budget,
}

impl RemovalReason {
    /// Stable name for logs.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Replaced => "replaced",
            Self::Expired => "expired",
            Self::Budget => "budget",
        }
    }
}

/// One removal, for the caller to log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Removal {
    /// The identifier (SHA-256) of the bulletin.
    pub id: String,
    /// Its tier.
    pub tier: Tier,
    /// Its class.
    pub class: String,
    /// Its stored size.
    pub size: u64,
    /// Why it left.
    pub reason: RemovalReason,
}

/// Counters of one tier or one class.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Bulletins received (every bulletin that reached the store).
    pub received: u64,
    /// Bulletins stored.
    pub stored: u64,
    /// Stored bulletins replaced by a newer one.
    pub replaced: u64,
    /// Bulletins dropped: duplicates, older, expired, too large, counted-only (tier D).
    pub dropped: u64,
    /// Stored bulletins removed after their retention or by the budget.
    pub removed: u64,
}

/// The statistics of the store, published like the other module statuses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BulletinStats {
    /// Per tier (order of [`Tier::ALL`]); a bulletin dropped before it had a tier (duplicate,
    /// too large) is in no tier.
    pub tiers: [Counts; 4],
    /// Per class name.
    pub classes: BTreeMap<String, Counts>,
    /// Duplicates dropped.
    pub duplicates: u64,
    /// Bulletins dropped as older than the one that holds their keys.
    pub older: u64,
    /// Alerts dropped because they had expired on arrival.
    pub expired_on_arrival: u64,
    /// Bulletins refused for their size.
    pub too_large: u64,
    /// Bulletins the intake queue dropped because it was full.
    pub queue_dropped: u64,
    /// Removals to keep the budget, and the bytes they freed.
    pub budget_removals: u64,
    /// Bytes freed by budget removals.
    pub budget_freed: u64,
    /// Times the storage was over budget with nothing that may be removed.
    pub budget_blocked: u64,
    /// Failures to store (file or database).
    pub failures: u64,
    /// Bulletins offered to the search database without being stored (task 386).
    pub indexed_only: u64,
}

/// What the store holds now, per tier.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inventory {
    /// Bulletins in the tier.
    pub items: u64,
    /// Stored (compressed) octets.
    pub bytes: u64,
}

/// A failure of the store.
#[derive(Debug, thiserror::Error)]
pub enum BulletinError {
    /// The database failed.
    #[error("the bulletin index failed: {0}")]
    Database(#[from] DbError),
    /// A file could not be written, read or removed.
    #[error("a bulletin file failed: {0}")]
    Io(String),
}

fn io(error: &impl std::fmt::Debug) -> BulletinError {
    BulletinError::Io(format!("{error:?}"))
}

// ---- Intake queue. ----

/// The producer side of the bounded intake queue: never blocks.
#[derive(Clone)]
pub struct BulletinSender {
    tx: async_channel::Sender<BulletinInput>,
    dropped: Arc<AtomicU64>,
}

/// The consumer side of the intake queue.
pub struct BulletinReceiver {
    rx: async_channel::Receiver<BulletinInput>,
    dropped: Arc<AtomicU64>,
}

/// A bounded intake queue of `capacity` bulletins.
#[must_use]
pub fn queue(capacity: usize) -> (BulletinSender, BulletinReceiver) {
    let capacity = capacity.clamp(limits::QUEUE.0, limits::QUEUE.1);
    let (tx, rx) = async_channel::bounded(capacity);
    let dropped = Arc::new(AtomicU64::new(0));
    (
        BulletinSender {
            tx,
            dropped: Arc::clone(&dropped),
        },
        BulletinReceiver { rx, dropped },
    )
}

impl BulletinSender {
    /// Hands a bulletin to the queue without waiting. Returns whether it was accepted; when the
    /// queue is full (or closed) the bulletin is dropped and counted.
    #[allow(
        clippy::must_use_candidate,
        reason = "the count of drops is the record; the result is informative"
    )]
    pub fn try_submit(&self, input: BulletinInput) -> bool {
        if self.tx.try_send(input).is_ok() {
            true
        } else {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            false
        }
    }

    /// Bulletins dropped because the queue was full.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

impl BulletinReceiver {
    /// The next bulletin, without waiting.
    #[must_use]
    pub fn try_next(&self) -> Option<BulletinInput> {
        self.rx.try_recv().ok()
    }

    /// The next bulletin, waiting for it; `None` once every sender is gone and the queue is empty.
    #[must_use]
    pub fn next_blocking(&self) -> Option<BulletinInput> {
        self.rx.recv_blocking().ok()
    }

    /// Bulletins dropped because the queue was full.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Bulletins waiting.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rx.len()
    }

    /// Whether nothing waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rx.is_empty()
    }
}

// ---- The store. ----

/// What a database transaction decided about one bulletin.
enum Decision {
    Stored { replaced: Vec<Removal> },
    Duplicate,
    Older,
}

/// The bulletin store: the policy, the index and the files. For one dedicated thread.
pub struct BulletinStore {
    database: Database,
    root: PathBuf,
    policy: BulletinPolicy,
    seen: HashSet<[u8; 32]>,
    seen_order: VecDeque<[u8; 32]>,
    /// Digests of the bulletins offered to the index only (task 386), bounded.
    indexed_seen: HashSet<[u8; 32]>,
    indexed_seen_order: VecDeque<[u8; 32]>,
    total_bytes: u64,
    stats: BulletinStats,
    removals: Vec<Removal>,
    /// The search database of the received text (task 376), when it is on.
    text_index: Option<TextIndex>,
    /// SHA-256 of the bulletin of the last `process_inner` that got as far as hashing it.
    last_digest: Option<[u8; 32]>,
}

fn hex(digest: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn relative(id: &str) -> String {
    format!("{}/{id}.z", &id[..2])
}

fn truncated(parts: &[String], max: usize) -> String {
    let mut out = String::new();
    for part in parts {
        if out.len() + part.len() + 1 > max {
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(part);
    }
    out
}

fn plus(time: SystemTime, days: u32) -> SystemTime {
    time + DAY * days
}

fn bulletin_clock(time: SystemTime) -> i64 {
    crate::db::value::micros_from_time(time)
}

impl BulletinStore {
    /// Opens the store under `data_dir` (the files go in `<data_dir>/bulletins`), reads the size
    /// of what is stored and removes the files no row refers to (a write that did not finish).
    ///
    /// # Errors
    ///
    /// The database or file error.
    pub fn open(
        database: Database,
        data_dir: &Path,
        policy: BulletinPolicy,
    ) -> Result<Self, BulletinError> {
        let root = data_dir.join(BULLETINS_DIR);
        swr_core::permissions::create_data_dirs(&root).map_err(|e| io(&e))?;
        let total_bytes = database.read_blocking(|session| {
            let rows = query(
                session,
                "SELECT COALESCE(SUM(size_stored), 0) FROM bulletins",
                &[],
            )?;
            Ok(rows
                .rows
                .first()
                .and_then(|r| r.first())
                .and_then(DbValue::as_i64)
                .and_then(|n| u64::try_from(n).ok())
                .unwrap_or(0))
        })?;
        let mut store = Self {
            database,
            root,
            policy: policy.clamped(),
            seen: HashSet::new(),
            seen_order: VecDeque::new(),
            total_bytes,
            stats: BulletinStats::default(),
            removals: Vec::new(),
            indexed_seen: HashSet::new(),
            indexed_seen_order: VecDeque::new(),
            text_index: None,
            last_digest: None,
        };
        store.remove_orphans()?;
        Ok(store)
    }

    /// Connects the search database of the received text (task 376): every bulletin that reaches
    /// the store is also offered to it (never waiting), and a bulletin file that leaves is
    /// released there.
    pub fn set_text_index(&mut self, index: TextIndex) {
        self.text_index = Some(index);
    }

    /// The policy in force.
    #[must_use]
    pub fn policy(&self) -> &BulletinPolicy {
        &self.policy
    }

    /// Replaces the policy (clamped); it applies to the next bulletin and the next sweep.
    pub fn set_policy(&mut self, policy: BulletinPolicy) {
        self.policy = policy.clamped();
    }

    /// Octets stored now (compressed files).
    #[must_use]
    pub fn stored_bytes(&self) -> u64 {
        self.total_bytes
    }

    /// The statistics so far.
    #[must_use]
    pub fn stats(&self) -> &BulletinStats {
        &self.stats
    }

    /// Adds the queue drops of `receiver` to the statistics and returns them.
    pub fn stats_with_queue(&mut self, receiver: &BulletinReceiver) -> &BulletinStats {
        self.stats.queue_dropped = receiver.dropped();
        &self.stats
    }

    /// The removals since the last call, for the caller to log (at most 1024 are kept; the
    /// counters in the statistics are complete).
    pub fn take_removals(&mut self) -> Vec<Removal> {
        std::mem::take(&mut self.removals)
    }

    fn remember(&mut self, hash: [u8; 32]) {
        if self.seen.insert(hash) {
            self.seen_order.push_back(hash);
            if self.seen_order.len() > SEEN_CAPACITY
                && let Some(old) = self.seen_order.pop_front()
            {
                self.seen.remove(&old);
            }
        }
    }

    fn record_removal(&mut self, removal: Removal) {
        let tier = &mut self.stats.tiers[removal.tier.index()];
        match removal.reason {
            RemovalReason::Replaced => tier.replaced += 1,
            RemovalReason::Expired | RemovalReason::Budget => tier.removed += 1,
        }
        let class = self.stats.classes.entry(removal.class.clone()).or_default();
        match removal.reason {
            RemovalReason::Replaced => class.replaced += 1,
            RemovalReason::Expired | RemovalReason::Budget => class.removed += 1,
        }
        self.total_bytes = self.total_bytes.saturating_sub(removal.size);
        // The file is gone: the row of the search database loses its reference (or goes with it).
        if let Some(index) = &self.text_index {
            index.release_files(std::slice::from_ref(&removal.id));
        }
        if self.removals.len() < REMOVALS_MAX {
            self.removals.push(removal);
        }
    }

    fn drop_counted(&mut self, tier: Option<Tier>, class: &str) {
        if let Some(t) = tier {
            let c = &mut self.stats.tiers[t.index()];
            c.received += 1;
            c.dropped += 1;
        }
        let c = self.stats.classes.entry(class.to_owned()).or_default();
        c.received += 1;
        c.dropped += 1;
    }

    /// The tier of a bulletin (before duplicates are considered) and, for tiers A and B, the
    /// moment its retention ends (tier A: the event expiry; the grace days are added when it is
    /// swept).
    fn tier_of(&self, input: &BulletinInput) -> (Tier, Option<SystemTime>) {
        if !input.events.is_empty() {
            return (Tier::A, Some(self.event_expiry(input)));
        }
        if self.policy.follows(&input.retention_keys) {
            return (
                Tier::B,
                Some(plus(input.received_at, self.policy.follow_days)),
            );
        }
        if self.policy.drop_classes.contains(&input.class) || input.retention_keys.is_empty() {
            return (Tier::D, None);
        }
        (Tier::C, None)
    }

    /// The expiry of an alert: the latest end its events state (or the UGC expiry when none does),
    /// never later than the issue time plus the longest event life: a tracking number reused in a
    /// later year (the VTEC key has no year, BULL-OPEN-02) cannot keep an old bulletin alive.
    fn event_expiry(&self, input: &BulletinInput) -> SystemTime {
        let bound = plus(input.issue_time, self.policy.max_event_days);
        let stated = input
            .events
            .iter()
            .filter_map(|e| e.end)
            .max()
            .or(input.ugc_expiry);
        stated.map_or(bound, |end| end.min(bound))
    }

    /// Processes one bulletin at time `now`: duplicate removal, tier, storage, replacement and the
    /// budget.
    ///
    /// # Errors
    ///
    /// The database or file error; the bulletin is then not stored and `failures` counts it.
    pub fn process(
        &mut self,
        input: &BulletinInput,
        now: SystemTime,
    ) -> Result<Outcome, BulletinError> {
        self.last_digest = None;
        if input.index_only {
            let outcome = self.index_only(input);
            self.offer_to_index(input, outcome);
            return Ok(outcome);
        }
        let result = self.process_inner(input, now);
        if result.is_err() {
            self.stats.failures += 1;
        }
        if let Ok(outcome) = &result {
            self.offer_to_index(input, *outcome);
        }
        result
    }

    /// Records the bulletin in the search database: those that were stored with their file, and
    /// unless the index follows the retention tiers also those the policy only counts, replaces
    /// or finds expired. Duplicates and refused bulletins are not recorded.
    fn offer_to_index(&self, input: &BulletinInput, outcome: Outcome) {
        let (Some(index), Some(digest)) = (&self.text_index, self.last_digest) else {
            return;
        };
        let (tier, filed) = match outcome {
            Outcome::Stored { tier, .. } => (tier, true),
            Outcome::Counted => (Tier::D, false),
            Outcome::Older => (Tier::C, false),
            Outcome::Expired => (Tier::A, false),
            Outcome::IndexedOnly { tier } => (tier, false),
            Outcome::Duplicate | Outcome::TooLarge => return,
        };
        if !filed && !index.config().records_unfiled_bulletins() {
            return;
        }
        let id = hex(&digest);
        let millis = |t: SystemTime| {
            t.duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        };
        let record = BulletinRecord {
            received_at: millis(input.received_at),
            issued_at: millis(input.issue_time),
            satellite: String::new(),
            station: input.station.clone(),
            wmo_header: input.wmo_header.clone(),
            office: input.office.clone(),
            product: input.product.clone(),
            class: input.class.clone(),
            tier: tier.letter(),
            name: input.name.clone(),
            checksum: id.clone(),
            file_id: filed.then_some(id),
        };
        // Never waits: a full buffer drops its oldest record and counts it.
        let _ = index.push_bulletin(record, &input.bytes);
    }

    /// A bulletin that is not stored (task 386): only its digest and its tier are computed, for
    /// the record of the search database. Repeats are recognised by a bounded set of digests.
    fn index_only(&mut self, input: &BulletinInput) -> Outcome {
        if input.bytes.len() > self.policy.max_bulletin_bytes {
            return Outcome::TooLarge;
        }
        let digest: [u8; 32] = Sha256::digest(&input.bytes).into();
        if !self.indexed_seen.insert(digest) {
            return Outcome::Duplicate;
        }
        self.indexed_seen_order.push_back(digest);
        if self.indexed_seen_order.len() > INDEXED_SEEN_CAPACITY
            && let Some(old) = self.indexed_seen_order.pop_front()
        {
            self.indexed_seen.remove(&old);
        }
        self.last_digest = Some(digest);
        self.stats.indexed_only += 1;
        Outcome::IndexedOnly {
            tier: self.tier_of(input).0,
        }
    }

    fn process_inner(
        &mut self,
        input: &BulletinInput,
        now: SystemTime,
    ) -> Result<Outcome, BulletinError> {
        if input.bytes.len() > self.policy.max_bulletin_bytes {
            self.stats.too_large += 1;
            self.drop_counted(None, &input.class);
            return Ok(Outcome::TooLarge);
        }
        let digest: [u8; 32] = Sha256::digest(&input.bytes).into();
        self.last_digest = Some(digest);
        if self.seen.contains(&digest) {
            self.stats.duplicates += 1;
            self.drop_counted(None, &input.class);
            return Ok(Outcome::Duplicate);
        }
        let id = hex(&digest);
        let (tier, expires) = self.tier_of(input);
        if tier == Tier::D {
            self.remember(digest);
            self.drop_counted(Some(Tier::D), &input.class);
            return Ok(Outcome::Counted);
        }
        if tier == Tier::A
            && let Some(end) = expires
            && now > plus(end, self.policy.alert_grace_days)
        {
            self.remember(digest);
            self.stats.expired_on_arrival += 1;
            self.drop_counted(Some(Tier::A), &input.class);
            return Ok(Outcome::Expired);
        }
        let stored_size = self.write_file(&id, &input.bytes)?;
        let decision = self.index(&id, input, tier, expires, stored_size);
        let decision = match decision {
            Ok(d) => d,
            Err(error) => {
                let _ = self.remove_file(&id);
                return Err(error.into());
            }
        };
        self.remember(digest);
        match decision {
            Decision::Duplicate => {
                // Present in the index (a restart forgot the ring): the file is the same.
                self.stats.duplicates += 1;
                self.drop_counted(None, &input.class);
                Ok(Outcome::Duplicate)
            }
            Decision::Older => {
                self.remove_file(&id)?;
                self.stats.older += 1;
                self.drop_counted(Some(tier), &input.class);
                Ok(Outcome::Older)
            }
            Decision::Stored { replaced } => {
                let count = u32::try_from(replaced.len()).unwrap_or(u32::MAX);
                self.total_bytes += stored_size;
                for removal in replaced {
                    let _ = self.remove_file(&removal.id);
                    self.record_removal(removal);
                }
                let t = &mut self.stats.tiers[tier.index()];
                t.received += 1;
                t.stored += 1;
                let c = self.stats.classes.entry(input.class.clone()).or_default();
                c.received += 1;
                c.stored += 1;
                self.enforce_budget(now)?;
                Ok(Outcome::Stored {
                    tier,
                    replaced: count,
                })
            }
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one transaction: check, claim keys, insert, replace"
    )]
    /// The transaction: duplicate check, tier C key ownership, insert, replacements.
    fn index(
        &self,
        id: &str,
        input: &BulletinInput,
        tier: Tier,
        expires: Option<SystemTime>,
        stored_size: u64,
    ) -> Result<Decision, DbError> {
        let id = id.to_owned();
        let input = input.clone();
        let expires_at = match tier {
            Tier::A | Tier::B => expires.map(bulletin_clock),
            _ => None,
        };
        let event_keys: Vec<String> = input.events.iter().map(|e| e.key.clone()).collect();
        let areas = truncated(&input.areas, AREAS_MAX);
        let event_keys = truncated(&event_keys, EVENT_KEYS_MAX);
        let size_raw = i64::try_from(input.bytes.len()).unwrap_or(i64::MAX);
        let size_stored = i64::try_from(stored_size).unwrap_or(i64::MAX);
        self.database.write_blocking(move |session| {
            transaction(session, |session| {
                let known = query(
                    session,
                    "SELECT 1 FROM bulletins WHERE id = ?",
                    &[DbValue::text(id.clone())],
                )?;
                if !known.rows.is_empty() {
                    return Ok(Decision::Duplicate);
                }
                let issue = bulletin_clock(input.issue_time);
                // Tier C: the keys this bulletin wins, and who held them.
                let mut winning = Vec::new();
                let mut previous: Vec<String> = Vec::new();
                if tier == Tier::C {
                    for key in &input.retention_keys {
                        let owner = query(
                            session,
                            "SELECT k.bulletin_id, b.issue_time FROM bulletin_keys k \
                             JOIN bulletins b ON b.id = k.bulletin_id WHERE k.key = ?",
                            &[DbValue::text(key.clone())],
                        )?;
                        match owner.rows.first() {
                            None => winning.push(key.clone()),
                            Some(row) => {
                                let held = row.get(1).and_then(DbValue::as_i64).unwrap_or(i64::MIN);
                                if held <= issue {
                                    winning.push(key.clone());
                                    if let Some(old) = row.first().and_then(DbValue::as_str)
                                        && !previous.iter().any(|p| p == old)
                                    {
                                        previous.push(old.to_owned());
                                    }
                                }
                            }
                        }
                    }
                    if winning.is_empty() {
                        return Ok(Decision::Older);
                    }
                }
                execute(
                    session,
                    "INSERT INTO bulletins (id, name, tier, class, office, product, issue_time, \
                     received_at, expires_at, areas, event_keys, size_raw, size_stored) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    &[
                        DbValue::text(id.clone()),
                        DbValue::text(input.name.clone()),
                        DbValue::text(tier.letter().to_string()),
                        DbValue::text(input.class.clone()),
                        DbValue::text(input.office.clone()),
                        DbValue::text(input.product.clone()),
                        DbValue::Integer(issue),
                        DbValue::from_time(input.received_at),
                        expires_at.map_or(DbValue::Null, DbValue::Integer),
                        DbValue::text(areas),
                        DbValue::text(event_keys),
                        DbValue::Integer(size_raw),
                        DbValue::Integer(size_stored),
                    ],
                )?;
                let mut replaced = Vec::new();
                if tier == Tier::C {
                    let rows: Vec<Vec<DbValue>> = winning
                        .iter()
                        .map(|k| vec![DbValue::text(k.clone()), DbValue::text(id.clone())])
                        .collect();
                    upsert(
                        session,
                        "bulletin_keys",
                        &["key", "bulletin_id"],
                        &["key"],
                        &rows,
                    )?;
                    for old in previous {
                        let left = query(
                            session,
                            "SELECT count(*) FROM bulletin_keys WHERE bulletin_id = ?",
                            &[DbValue::text(old.clone())],
                        )?;
                        let left = left
                            .rows
                            .first()
                            .and_then(|r| r.first())
                            .and_then(DbValue::as_i64)
                            .unwrap_or(1);
                        if left == 0
                            && let Some(removal) =
                                delete_row(session, &old, RemovalReason::Replaced)?
                        {
                            replaced.push(removal);
                        }
                    }
                }
                Ok(Decision::Stored { replaced })
            })
        })
    }

    /// Removes what is past its retention at `now`: tier A past expiry plus grace, tier B past its
    /// follow days. Returns the removals.
    ///
    /// # Errors
    ///
    /// The database error.
    pub fn sweep(&mut self, now: SystemTime) -> Result<usize, BulletinError> {
        let grace_cut = bulletin_clock(now - DAY * self.policy.alert_grace_days);
        let now_micros = bulletin_clock(now);
        let removals = self.database.write_blocking(move |session| {
            transaction(session, |session| {
                let due = query(
                    session,
                    "SELECT id FROM bulletins WHERE (tier = 'A' AND expires_at < ?) \
                     OR (tier = 'B' AND expires_at < ?) ORDER BY id",
                    &[DbValue::Integer(grace_cut), DbValue::Integer(now_micros)],
                )?;
                let mut out = Vec::new();
                for row in &due.rows {
                    if let Some(id) = row.first().and_then(DbValue::as_str)
                        && let Some(r) = delete_row(session, id, RemovalReason::Expired)?
                    {
                        out.push(r);
                    }
                }
                Ok(out)
            })
        })?;
        let count = removals.len();
        for removal in removals {
            let _ = self.remove_file(&removal.id);
            self.record_removal(removal);
        }
        Ok(count)
    }

    /// Brings the storage inside the budget: the oldest tier B first, then the oldest tier A that
    /// has already expired, then (as a last resort) the oldest tier C; never an unexpired tier A.
    /// When nothing more may be removed the shortfall is counted in `budget_blocked`.
    ///
    /// # Errors
    ///
    /// The database error.
    pub fn enforce_budget(&mut self, now: SystemTime) -> Result<(), BulletinError> {
        if self.total_bytes <= self.policy.budget_bytes {
            return Ok(());
        }
        let excess = self.total_bytes - self.policy.budget_bytes;
        let now_micros = bulletin_clock(now);
        let (removals, short) = self.database.write_blocking(move |session| {
            transaction(session, |session| {
                let mut freed = 0_u64;
                let mut out = Vec::new();
                let steps: [(&str, Vec<DbValue>); 3] = [
                    (
                        "SELECT id, size_stored FROM bulletins WHERE tier = 'B' \
                         ORDER BY issue_time, id",
                        vec![],
                    ),
                    (
                        "SELECT id, size_stored FROM bulletins WHERE tier = 'A' AND expires_at <= ? \
                         ORDER BY expires_at, id",
                        vec![DbValue::Integer(now_micros)],
                    ),
                    (
                        "SELECT id, size_stored FROM bulletins WHERE tier = 'C' \
                         ORDER BY issue_time, id",
                        vec![],
                    ),
                ];
                for (sql, params) in steps {
                    if freed >= excess {
                        break;
                    }
                    let rows = query(session, sql, &params)?;
                    for row in &rows.rows {
                        if freed >= excess {
                            break;
                        }
                        if let Some(id) = row.first().and_then(DbValue::as_str)
                            && let Some(r) = delete_row(session, id, RemovalReason::Budget)?
                        {
                            freed += r.size;
                            out.push(r);
                        }
                    }
                }
                Ok((out, freed < excess))
            })
        })?;
        for removal in removals {
            self.stats.budget_removals += 1;
            self.stats.budget_freed += removal.size;
            let _ = self.remove_file(&removal.id);
            self.record_removal(removal);
        }
        if short {
            self.stats.budget_blocked += 1;
        }
        Ok(())
    }

    /// Processes up to `max` bulletins waiting in `receiver`; returns how many.
    pub fn drain(&mut self, receiver: &BulletinReceiver, max: usize, now: SystemTime) -> usize {
        let mut done = 0;
        while done < max {
            let Some(input) = receiver.try_next() else {
                break;
            };
            // A failure is counted in `failures`; the next bulletin is still processed.
            let _ = self.process(&input, now);
            done += 1;
        }
        self.stats.queue_dropped = receiver.dropped();
        done
    }

    /// What the store holds now, per tier A, B and C.
    ///
    /// # Errors
    ///
    /// The database error.
    pub fn inventory(&self) -> Result<[Inventory; 3], BulletinError> {
        let rows = self.database.read_blocking(|session| {
            query(
                session,
                "SELECT tier, count(*), COALESCE(SUM(size_stored), 0) FROM bulletins GROUP BY tier",
                &[],
            )
        })?;
        let mut out = [Inventory::default(); 3];
        for row in &rows.rows {
            let slot = match row.first().and_then(DbValue::as_str) {
                Some("A") => 0,
                Some("B") => 1,
                Some("C") => 2,
                _ => continue,
            };
            let n = |i: usize| {
                row.get(i)
                    .and_then(DbValue::as_i64)
                    .and_then(|v| u64::try_from(v).ok())
                    .unwrap_or(0)
            };
            out[slot] = Inventory {
                items: n(1),
                bytes: n(2),
            };
        }
        Ok(out)
    }

    /// The text of a stored bulletin.
    ///
    /// # Errors
    ///
    /// The file error (not found, damaged) or an identifier that is not a hash.
    pub fn read_text(&self, id: &str) -> Result<Vec<u8>, BulletinError> {
        if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(BulletinError::Io("not a bulletin identifier".to_owned()));
        }
        let path = confine::resolve_in(&self.root, &relative(id)).map_err(|e| io(&e))?;
        let packed = fs::read(path).map_err(|e| io(&e))?;
        decompress_to_vec_zlib_with_limit(&packed, self.policy.max_bulletin_bytes)
            .map_err(|_| BulletinError::Io("the bulletin file is damaged".to_owned()))
    }

    // ---- Files. ----

    fn write_file(&self, id: &str, bytes: &[u8]) -> Result<u64, BulletinError> {
        let packed = compress_to_vec_zlib(bytes, LEVEL);
        let directory = self.root.join(&id[..2]);
        swr_core::permissions::create_data_dirs(&directory).map_err(|e| io(&e))?;
        let target = confine::resolve_in(&self.root, &relative(id)).map_err(|e| io(&e))?;
        let (mut file, temp) =
            confine::create_private_temp(&directory, "bulletin").map_err(|e| io(&e))?;
        let written = file.write_all(&packed).and_then(|()| file.sync_all());
        drop(file);
        if let Err(error) = written.and_then(|()| fs::rename(&temp, &target)) {
            let _ = fs::remove_file(&temp);
            return Err(io(&error));
        }
        Ok(packed.len() as u64)
    }

    fn remove_file(&self, id: &str) -> Result<(), BulletinError> {
        let path = confine::resolve_in(&self.root, &relative(id)).map_err(|e| io(&e))?;
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(io(&e)),
        }
    }

    /// Removes the files no row refers to (and stray temporary files).
    fn remove_orphans(&mut self) -> Result<(), BulletinError> {
        let rows = self
            .database
            .read_blocking(|session| query(session, "SELECT id FROM bulletins", &[]))?;
        let known: HashSet<String> = rows
            .rows
            .iter()
            .filter_map(|r| r.first().and_then(DbValue::as_str).map(str::to_owned))
            .collect();
        let Ok(shards) = fs::read_dir(&self.root) else {
            return Ok(());
        };
        for shard in shards.flatten() {
            if !shard.path().is_dir() {
                continue;
            }
            let Ok(files) = fs::read_dir(shard.path()) else {
                continue;
            };
            for file in files.flatten() {
                let name = file.file_name().to_string_lossy().into_owned();
                let orphan = match name.strip_suffix(".z") {
                    Some(id) => !known.contains(id),
                    None => std::path::Path::new(&name)
                        .extension()
                        .is_some_and(|e| e == "tmp"),
                };
                if orphan {
                    let _ = fs::remove_file(file.path());
                }
            }
        }
        Ok(())
    }
}

/// Deletes one bulletin row (its keys go with it) and describes it; `None` when it is gone.
fn delete_row(
    session: &mut dyn crate::db::contract::Session,
    id: &str,
    reason: RemovalReason,
) -> Result<Option<Removal>, DbError> {
    let row = query(
        session,
        "SELECT tier, class, size_stored FROM bulletins WHERE id = ?",
        &[DbValue::text(id)],
    )?;
    let Some(row) = row.rows.first() else {
        return Ok(None);
    };
    let tier = match row.first().and_then(DbValue::as_str) {
        Some("A") => Tier::A,
        Some("B") => Tier::B,
        _ => Tier::C,
    };
    let class = row
        .get(1)
        .and_then(DbValue::as_str)
        .unwrap_or_default()
        .to_owned();
    let size = row
        .get(2)
        .and_then(DbValue::as_i64)
        .and_then(|v| u64::try_from(v).ok())
        .unwrap_or(0);
    execute(
        session,
        "DELETE FROM bulletins WHERE id = ?",
        &[DbValue::text(id)],
    )?;
    Ok(Some(Removal {
        id: id.to_owned(),
        tier,
        class,
        size,
        reason,
    }))
}

#[cfg(test)]
mod tests;
