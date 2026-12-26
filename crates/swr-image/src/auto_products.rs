// SPDX-License-Identifier: GPL-3.0-or-later

//! Automatic enhanced products (task 249; it absorbs the easy mode of task 252): the station runs the
//! enabled **rules** ([`crate::rules`]) on the originals as they arrive, the way Goestools' `goesproc`
//! does, and on the originals of a time range when the operator asks for a **back-fill**.
//!
//! * **Trigger.** An event, not polling: the runner subscribes to the events of the index
//!   ([`IndexEvent::Indexed`] and [`IndexEvent::Updated`], the latter because an image that completes
//!   is an update of its row) and looks at the product only when the master switch is on. Only a
//!   complete original counts: a derived version, an incomplete image and a product that is not an
//!   image never trigger anything.
//! * **A chain rule** (a gradient, a colour table, with the map overlay and the legend of the rule)
//!   is stored at once with [`ImageIndex::enhance_save_as`].
//! * **A rule of several channels** (the false colour, a composite) looks for the other channels of
//!   the scan with the rules of task 104. When one is missing the scan **waits** (a table of at most
//!   [`MAX_WAITING`] scans, each with the deadline of its rule); the arrival of the channel is another
//!   event and finds the scan complete. A scan whose channel does not come within the wait is **given
//!   up**, with the channel and the wait, never half made.
//! * **Idempotent.** The same rule on the same sources is the same version (its name is a digest of
//!   the work and of the sources): a repeated event ends in "already stored". When the rule changed
//!   (another gradient, another overlay) the new output **replaces** the one the rule made before
//!   from the same source, which is deleted with its rows ([`ImageIndex::processing_delete`]).
//! * **Never in the way.** The work goes through the bounded low-priority enhancement queue of task
//!   096: a full queue **drops the job and counts it** ([`ProductStatus::dropped`]). The runner has a
//!   thread of its own and a bounded subscription, so reception, storage and the interface never wait
//!   for it, and the images are made one at a time. A back-fill does one product between two looks
//!   at the live events, so the arriving images keep their place.
//! * **A rule that cannot run** (an unknown operation or recipe, a parameter out of its limits) is
//!   reported once, with the member at fault, and never run.
//! * **Animation (task 392).** A rule with `animationFrames` of 2 or more also makes, after a new
//!   output, the animated GIF of the newest outputs of that product line, through the bounded
//!   low-priority export queue of task 222 (a busy queue skips it, never waiting). At most one per
//!   line every [`ANIMATION_INTERVAL`]; the ones made before are deleted, so a line holds its
//!   newest animation (and the one still being made). The animation is listed under the rule, which
//!   is how the public gallery tells it from an export a person asked for.
//! * **Products.** Each output is a derived version listed with its rule (its own product line), its
//!   product kind and its sources. A colour product is a **visual enhancement, not a calibrated
//!   measurement**, and the originals are never changed.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use swr_core::{
    EventBus, StopToken, Subscription, ThreadHandle, ThreadManager, ThreadRole, ThreadSpec,
};
use swr_image_proc::compose::{
    MismatchReason, ROLES, Recipe, Role, SCAN_TOLERANCE_SECONDS, same_channel,
};
use swr_storage::index::{self, IndexedProduct, Media, ReceptionStatus, SeriesKey};

use crate::enhance::Output;
use crate::enhance::compose::{CompositionError, Resolution, Sources};
use crate::enhance::composite::{CompositeSources, MixError};
use crate::enhance::{EnhanceError, KIND};
use crate::rules::{Attributes, Prepared, Rule, RuleError, Work};
use crate::{ImageIndex, IndexEvent};

/// Scans waiting for their other channels, at most; one more is dropped and counted.
pub const MAX_WAITING: usize = 32;
/// The longest range a back-fill covers.
pub const MAX_BACKFILL_RANGE: Duration = Duration::from_hours(31 * 24);
/// The most originals a back-fill (and its count) looks at.
pub const MAX_BACKFILL_SCAN: u64 = 20_000;
/// Index events the runner may have queued before the bus drops (and counts) the next ones.
const EVENT_QUEUE: usize = 64;
/// How often the runner looks at the deadlines of the waiting scans.
const POLL: Duration = Duration::from_millis(250);
/// The most the thread waits for at stop.
const JOIN_DEADLINE: Duration = Duration::from_secs(5);
/// Originals read from the index at once by a back-fill.
const BACKFILL_PAGE: u32 = 100;
/// The shortest time between two automatic animations of one product line of a rule.
pub const ANIMATION_INTERVAL: Duration = Duration::from_mins(15);
/// Most animations of one line looked at when the older ones are deleted.
const ANIMATIONS_LOOKED_AT: u32 = 32;
/// Longest side of an automatic animation, in pixels (the preview side when that is smaller).
const ANIMATION_SIDE: u32 = 768;
/// How long the last frame of an automatic animation is held, in milliseconds.
const ANIMATION_DWELL_MS: u32 = 500;

/// What the runner does now; read each time an image arrives, so a change applies at once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProductSettings {
    /// The master switch.
    pub enabled: bool,
    /// The rules (enabled or not), in identifier order.
    pub rules: Vec<Rule>,
}

/// Where the runner reads its settings.
pub type ProductSettingsSource = Arc<dyn Fn() -> ProductSettings + Send + Sync>;

/// What the runner counted since it started (memory only).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProductStatus {
    /// Scans waiting for their other channels now.
    pub waiting: u64,
    /// Products stored.
    pub done: u64,
    /// Jobs that found their product already stored.
    pub skipped: u64,
    /// Scans given up: a channel did not complete within the wait.
    pub given_up: u64,
    /// Jobs that ended in an error.
    pub failed: u64,
    /// Jobs and waiting scans dropped because a queue was full (or the events were lost), never
    /// delaying anything else.
    pub dropped: u64,
}

/// What one rule did since the runner started (memory only).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RuleStatus {
    /// Products stored.
    pub done: u64,
    /// Products already stored.
    pub skipped: u64,
    /// Jobs that failed.
    pub failed: u64,
    /// Scans given up.
    pub given_up: u64,
    /// Outputs of an earlier version of the rule that were replaced.
    pub replaced: u64,
    /// The last failure, in words.
    pub last_error: Option<String>,
    /// When it last stored a product.
    pub last_made: Option<SystemTime>,
}

/// A back-fill: one rule over the originals of a time range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackfillStatus {
    /// The rule.
    pub rule: String,
    /// The start of the range.
    pub from: SystemTime,
    /// The end of the range.
    pub to: SystemTime,
    /// Originals the rule selects in the range (counted when it started).
    pub total: u64,
    /// Originals worked on so far.
    pub processed: u64,
    /// Products stored.
    pub made: u64,
    /// Products already stored, or scans that lack a channel.
    pub skipped: u64,
    /// Jobs that failed.
    pub failed: u64,
    /// Whether it is still running.
    pub running: bool,
    /// Whether it was cancelled.
    pub cancelled: bool,
}

/// Why a back-fill was not started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackfillRefused {
    /// Another back-fill is running.
    Running,
    /// No rule has this identifier.
    UnknownRule,
    /// The rule cannot run.
    Invalid(RuleError),
    /// The range is empty, reversed or longer than [`MAX_BACKFILL_RANGE`].
    Range,
    /// The database did not answer.
    Database,
    /// The runner is stopped.
    Stopped,
}

/// The count of a back-fill before it starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackfillCount {
    /// Originals the rule selects in the range.
    pub count: u64,
    /// Whether the walk stopped at [`MAX_BACKFILL_SCAN`] originals, so there may be more.
    pub truncated: bool,
}

/// What the runner did, for the log (never a path).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProductEvent {
    /// A product was stored.
    Made {
        /// The rule.
        rule: String,
        /// The identifier of the version.
        id: String,
    },
    /// The product was already stored: nothing was written.
    AlreadyStored {
        /// The rule.
        rule: String,
    },
    /// Outputs of an earlier version of the rule were replaced.
    Replaced {
        /// The rule.
        rule: String,
        /// How many were deleted.
        count: usize,
    },
    /// A scan was given up.
    GivenUp {
        /// The rule.
        rule: String,
        /// The channel that did not complete.
        missing: String,
        /// Why, in words.
        reason: String,
    },
    /// A job or a scan was dropped.
    Dropped {
        /// Why, in words.
        reason: String,
    },
    /// A job failed.
    Failed {
        /// The rule.
        rule: String,
        /// Why, in words.
        reason: String,
    },
    /// A scan could not be combined (another satellite, a scan too far apart).
    NotCombined {
        /// The rule.
        rule: String,
        /// Why, in words.
        reason: String,
    },
    /// A rule cannot run: reported once per version of the rule.
    Invalid {
        /// The rule.
        rule: String,
        /// The member at fault and why.
        reason: String,
    },
    /// A back-fill ended.
    BackfillEnded {
        /// What it did.
        status: BackfillStatus,
    },
}

#[derive(Default)]
struct Counters {
    waiting: AtomicU64,
    done: AtomicU64,
    skipped: AtomicU64,
    given_up: AtomicU64,
    failed: AtomicU64,
    dropped: AtomicU64,
    /// Index notices the thread has taken from its queue and handled (those lost to a full queue
    /// included): the runner is caught up with the index when this reaches what the index published.
    taken: AtomicU64,
}

/// What the thread and the handles share.
#[derive(Default)]
struct State {
    counters: Counters,
    rules: Mutex<BTreeMap<String, RuleStatus>>,
    backfill: Mutex<Option<BackfillStatus>>,
    /// A back-fill asked for and not yet taken by the thread.
    request: Mutex<Option<(Prepared, SystemTime, SystemTime, u64)>>,
    cancel: AtomicBool,
    stopped: AtomicBool,
    /// No wait expires while a test offers the channels of a scan, however long that takes.
    #[cfg(test)]
    hold_expiry: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A scan waiting for the other channels of a rule.
pub(crate) struct Waiting {
    rule: String,
    satellite: String,
    region: String,
    time_ms: i64,
    /// The original that started the wait.
    product: String,
    missing: String,
    wait: Duration,
    deadline: Instant,
}

impl Waiting {
    /// Whether this is the wait of `rule` for the scan of `product`.
    fn is_scan_of(&self, rule: &str, product: &IndexedProduct) -> bool {
        let same = |a: &str, b: Option<&String>| a.eq_ignore_ascii_case(b.map_or("", |b| b));
        self.rule == rule
            && same(&self.satellite, product.entry.satellite.as_ref())
            && same(&self.region, product.entry.region.as_ref())
            && (self.time_ms - unix_ms(product)).abs()
                <= SCAN_TOLERANCE_SECONDS.saturating_mul(1_000)
    }
}

/// The runner: its thread, its counters and its events. Cloning shares it.
#[derive(Clone)]
pub struct AutoProducts {
    state: Arc<State>,
    index: ImageIndex,
    settings: ProductSettingsSource,
    events: EventBus<ProductEvent>,
    handle: Arc<Mutex<Option<ThreadHandle>>>,
}

impl std::fmt::Debug for AutoProducts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AutoProducts")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

impl AutoProducts {
    /// Starts the runner over `index`: one low-priority thread that reads `settings` at each event.
    ///
    /// # Errors
    ///
    /// The text of the error when the thread cannot be created.
    pub fn start(
        index: &ImageIndex,
        settings: ProductSettingsSource,
        threads: &ThreadManager,
    ) -> Result<Self, String> {
        let runner = Self {
            state: Arc::new(State::default()),
            index: index.clone(),
            settings: Arc::clone(&settings),
            events: EventBus::new(),
            handle: Arc::new(Mutex::new(None)),
        };
        let subscription = index.events().subscribe(EVENT_QUEUE);
        let worker = Runner {
            index: index.clone(),
            settings,
            state: Arc::clone(&runner.state),
            events: runner.events.clone(),
            waiting: Vec::new(),
            prepared: BTreeMap::new(),
            backfill: None,
            animated: BTreeMap::new(),
        };
        let mut start = Some((worker, subscription));
        let handle = threads
            .spawn(
                ThreadSpec::new("swr-image-rules", ThreadRole::LowPriority),
                move |stop| {
                    if let Some((mut worker, subscription)) = start.take() {
                        worker.run(&subscription, stop);
                    }
                    Ok(())
                },
            )
            .map_err(|e| e.to_string())?;
        *lock(&runner.handle) = Some(handle);
        Ok(runner)
    }

    /// What the runner counted.
    #[must_use]
    pub fn status(&self) -> ProductStatus {
        let c = &self.state.counters;
        ProductStatus {
            waiting: c.waiting.load(Ordering::Relaxed),
            done: c.done.load(Ordering::Relaxed),
            skipped: c.skipped.load(Ordering::Relaxed),
            given_up: c.given_up.load(Ordering::Relaxed),
            failed: c.failed.load(Ordering::Relaxed),
            dropped: c.dropped.load(Ordering::Relaxed),
        }
    }

    /// Index notices the runner has taken and handled, those it lost to a full queue included. When
    /// it reaches `ImageIndex::events().published()` the runner has seen everything the index
    /// announced, so "nothing was made" is a finding and not a race (the tests wait on it, never on
    /// a time).
    #[must_use]
    pub fn events_taken(&self) -> u64 {
        self.state.counters.taken.load(Ordering::Acquire)
    }

    #[cfg(test)]
    pub(crate) fn hold_expiry(&self, held: bool) {
        self.state.hold_expiry.store(held, Ordering::Release);
    }

    /// What each rule did, by identifier.
    #[must_use]
    pub fn rule_status(&self) -> BTreeMap<String, RuleStatus> {
        lock(&self.state.rules).clone()
    }

    /// The back-fill running now, or the last one.
    #[must_use]
    pub fn backfill(&self) -> Option<BackfillStatus> {
        lock(&self.state.backfill).clone()
    }

    /// The bus of what the runner did (the log subscribes).
    #[must_use]
    pub fn events(&self) -> EventBus<ProductEvent> {
        self.events.clone()
    }

    fn prepared_rule(&self, id: &str) -> Result<Prepared, BackfillRefused> {
        let settings = (self.settings)();
        let rule = settings
            .rules
            .into_iter()
            .find(|rule| rule.id == id)
            .ok_or(BackfillRefused::UnknownRule)?;
        rule.prepare().map_err(BackfillRefused::Invalid)
    }

    /// How many originals of `[from, to]` the rule `id` would work on. Reads the database: for a
    /// thread that may block.
    ///
    /// # Errors
    ///
    /// [`BackfillRefused`].
    pub fn backfill_count(
        &self,
        id: &str,
        from: SystemTime,
        to: SystemTime,
    ) -> Result<BackfillCount, BackfillRefused> {
        check_range(from, to)?;
        let prepared = self.prepared_rule(id)?;
        count_selected(&self.index, &prepared, from, to)
    }

    /// Starts a back-fill of the rule `id` over the originals of `[from, to]` (whether the rule is
    /// enabled or not, and whatever the master switch says: the operator asked for it). It never
    /// starts by itself, not even at an upgrade. Reads the database to count.
    ///
    /// # Errors
    ///
    /// [`BackfillRefused`].
    pub fn start_backfill(
        &self,
        id: &str,
        from: SystemTime,
        to: SystemTime,
    ) -> Result<BackfillStatus, BackfillRefused> {
        if self.state.stopped.load(Ordering::Acquire) {
            return Err(BackfillRefused::Stopped);
        }
        check_range(from, to)?;
        if lock(&self.state.backfill)
            .as_ref()
            .is_some_and(|b| b.running)
            || lock(&self.state.request).is_some()
        {
            return Err(BackfillRefused::Running);
        }
        let prepared = self.prepared_rule(id)?;
        let counted = count_selected(&self.index, &prepared, from, to)?;
        let status = BackfillStatus {
            rule: id.to_owned(),
            from,
            to,
            total: counted.count,
            processed: 0,
            made: 0,
            skipped: 0,
            failed: 0,
            running: true,
            cancelled: false,
        };
        self.state.cancel.store(false, Ordering::Release);
        *lock(&self.state.backfill) = Some(status.clone());
        *lock(&self.state.request) = Some((prepared, from, to, counted.count));
        Ok(status)
    }

    /// Asks the running back-fill to stop after the product it is working on; whether one was
    /// running.
    #[must_use = "tells whether a back-fill was running"]
    pub fn cancel_backfill(&self) -> bool {
        let running = lock(&self.state.backfill)
            .as_ref()
            .is_some_and(|b| b.running);
        if running {
            self.state.cancel.store(true, Ordering::Release);
        }
        running
    }

    /// Stops the thread and waits up to a deadline; whether it ended.
    #[must_use = "tells whether the thread ended in time"]
    pub fn shutdown(&self) -> bool {
        self.shutdown_within(JOIN_DEADLINE)
    }

    /// [`AutoProducts::shutdown`] with the wait bounded by `deadline` (the tests bound a hang with
    /// a long one: the thread ends when the job it is in the middle of does).
    #[must_use = "tells whether the thread ended in time"]
    pub fn shutdown_within(&self, deadline: Duration) -> bool {
        self.state.stopped.store(true, Ordering::Release);
        self.state.cancel.store(true, Ordering::Release);
        let handle = lock(&self.handle).take();
        handle.is_none_or(|handle| {
            handle.stop();
            handle.join_timeout(deadline).is_some()
        })
    }
}

fn check_range(from: SystemTime, to: SystemTime) -> Result<(), BackfillRefused> {
    match to.duration_since(from) {
        Ok(span) if !span.is_zero() && span <= MAX_BACKFILL_RANGE => Ok(()),
        _ => Err(BackfillRefused::Range),
    }
}

/// Whether `product` is a complete original image.
fn is_complete_original(product: &IndexedProduct) -> bool {
    product.parent_id.is_none()
        && product.entry.product_type != KIND
        && product.entry.media == Media::Image
        && product.entry.status == ReceptionStatus::Complete
}

/// The originals of `[from, to]` a back-fill of `prepared` works on: for a rule of several channels
/// only the originals of its first channel (each scan once).
fn backfill_selects(index: &ImageIndex, prepared: &Prepared, product: &IndexedProduct) -> bool {
    if !is_complete_original(product) {
        return false;
    }
    let channels = prepared.channels();
    if let Some(first) = channels.first()
        && !product
            .entry
            .channel
            .as_deref()
            .is_some_and(|channel| same_channel(first, channel))
    {
        return false;
    }
    let code = if prepared.rule.products.is_empty() {
        None
    } else {
        index.product_code(product)
    };
    prepared
        .rule
        .selects(&attributes(product, code.as_deref()), &channels)
}

fn count_selected(
    index: &ImageIndex,
    prepared: &Prepared,
    from: SystemTime,
    to: SystemTime,
) -> Result<BackfillCount, BackfillRefused> {
    let mut after = None;
    let mut seen = 0_u64;
    let mut count = 0_u64;
    loop {
        let page = index
            .originals_in_range(from, to, after.clone(), BACKFILL_PAGE)
            .map_err(|_| BackfillRefused::Database)?;
        let Some(last) = page.last() else {
            return Ok(BackfillCount {
                count,
                truncated: false,
            });
        };
        after = Some((last.entry.product_time, last.entry.id.clone()));
        for product in &page {
            seen += 1;
            if backfill_selects(index, prepared, product) {
                count += 1;
            }
            if seen >= MAX_BACKFILL_SCAN {
                return Ok(BackfillCount {
                    count,
                    truncated: true,
                });
            }
        }
    }
}

fn attributes<'a>(product: &'a IndexedProduct, code: Option<&'a str>) -> Attributes<'a> {
    let entry = &product.entry;
    let some = |value: &'a Option<String>| value.as_deref().filter(|v| !v.trim().is_empty());
    Attributes {
        satellite: some(&entry.satellite),
        region: some(&entry.region),
        channel: some(&entry.channel),
        product: code,
    }
}

fn unix_ms(product: &IndexedProduct) -> i64 {
    match product
        .entry
        .product_time
        .duration_since(std::time::UNIX_EPOCH)
    {
        Ok(after) => i64::try_from(after.as_millis()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_millis()).unwrap_or(i64::MAX),
    }
}

/// How a job ended, for the counters of a back-fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    Made,
    Skipped,
    Failed,
    Waiting,
    Dropped,
}

/// A back-fill being worked on.
struct Backfill {
    prepared: Prepared,
    from: SystemTime,
    to: SystemTime,
    after: Option<(SystemTime, String)>,
    page: Vec<IndexedProduct>,
    seen: u64,
    done: bool,
}

/// What the thread owns.
struct Runner {
    index: ImageIndex,
    settings: ProductSettingsSource,
    state: Arc<State>,
    events: EventBus<ProductEvent>,
    waiting: Vec<Waiting>,
    /// The prepared rules, by identifier, with the rule they were prepared from.
    prepared: BTreeMap<String, (Rule, Result<Prepared, RuleError>)>,
    backfill: Option<Backfill>,
    /// When the animation of each product line (rule, satellite, region, channel) was last asked
    /// for (task 392); memory only.
    animated: BTreeMap<String, Instant>,
}

impl Runner {
    fn run(&mut self, subscription: &Subscription<IndexEvent>, stop: &StopToken) {
        loop {
            let mut worked = false;
            while let Some(delivery) = subscription.try_recv() {
                worked = true;
                if delivery.dropped > 0 {
                    self.state
                        .counters
                        .dropped
                        .fetch_add(delivery.dropped, Ordering::Relaxed);
                    self.events.publish(ProductEvent::Dropped {
                        reason: format!(
                            "{} product notices were not received by the enhanced products runner",
                            delivery.dropped
                        ),
                    });
                }
                if let IndexEvent::Indexed { id } | IndexEvent::Updated { id } = &delivery.event {
                    self.on_product(id);
                }
                // After the work, so that a reader who sees the count also sees its effects.
                self.state
                    .counters
                    .taken
                    .fetch_add(1 + delivery.dropped, Ordering::Release);
                if stop.is_stopped() {
                    return;
                }
            }
            self.expire();
            if self.backfill_step() {
                worked = true;
            }
            if stop.is_stopped() {
                return;
            }
            if !worked && stop.wait_timeout(POLL) {
                return;
            }
        }
    }

    fn publish_waiting(&self) {
        self.state
            .counters
            .waiting
            .store(self.waiting.len() as u64, Ordering::Relaxed);
    }

    fn rule_stat(&self, rule: &str, change: impl FnOnce(&mut RuleStatus)) {
        let mut rules = lock(&self.state.rules);
        change(rules.entry(rule.to_owned()).or_default());
    }

    /// The enabled rules of the settings, prepared (a rule is prepared again only when it changed).
    /// A rule that cannot run is reported once per version.
    fn enabled_rules(&mut self) -> Vec<Prepared> {
        let settings = (self.settings)();
        if !settings.enabled {
            return Vec::new();
        }
        let mut out = Vec::new();
        for rule in settings.rules.into_iter().filter(|rule| rule.enabled) {
            let current = self
                .prepared
                .get(&rule.id)
                .is_some_and(|(known, _)| *known == rule);
            if !current {
                let prepared = rule.prepare();
                if let Err(error) = &prepared {
                    let reason = error.to_string();
                    self.rule_stat(&rule.id, |s| s.last_error = Some(reason.clone()));
                    self.events.publish(ProductEvent::Invalid {
                        rule: rule.id.clone(),
                        reason,
                    });
                }
                self.prepared
                    .insert(rule.id.clone(), (rule.clone(), prepared));
            }
            if let Some((_, Ok(prepared))) = self.prepared.get(&rule.id) {
                out.push(prepared.clone());
            }
        }
        out
    }

    /// Gives up the scans whose wait is over; a scan whose rule is no longer enabled is forgotten.
    fn expire(&mut self) {
        #[cfg(test)]
        if self.state.hold_expiry.load(Ordering::Acquire) {
            return;
        }
        if self.waiting.is_empty() {
            return;
        }
        let settings = (self.settings)();
        let enabled: Vec<&str> = if settings.enabled {
            settings
                .rules
                .iter()
                .filter(|rule| rule.enabled)
                .map(|rule| rule.id.as_str())
                .collect()
        } else {
            Vec::new()
        };
        let now = Instant::now();
        let (over, kept): (Vec<Waiting>, Vec<Waiting>) = std::mem::take(&mut self.waiting)
            .into_iter()
            .filter(|scan| enabled.contains(&scan.rule.as_str()))
            .partition(|scan| scan.deadline <= now);
        self.waiting = kept;
        for scan in over {
            if self.neighbour_of(&scan).is_none() {
                self.state.counters.given_up.fetch_add(1, Ordering::Relaxed);
                let reason = format!(
                    "channel {} of the {} scan of {} did not complete within {} minutes",
                    scan.missing,
                    scan.region,
                    scan.satellite,
                    scan.wait.as_secs().div_ceil(60)
                );
                self.rule_stat(&scan.rule, |s| {
                    s.given_up += 1;
                    s.last_error = Some(reason.clone());
                });
                self.events.publish(ProductEvent::GivenUp {
                    rule: scan.rule.clone(),
                    missing: scan.missing.clone(),
                    reason,
                });
            }
        }
        self.publish_waiting();
    }

    /// Task 446: the wait of `scan` is over; when its rule accepts the neighbouring scan, the version is made
    /// with it. `None`: there is nothing to make it with, so the scan is given up.
    fn neighbour_of(&mut self, scan: &Waiting) -> Option<Outcome> {
        let prepared = match self.prepared.get(&scan.rule) {
            Some((_, Ok(prepared))) if prepared.rule.neighbour.is_some() => prepared.clone(),
            _ => return None,
        };
        let product = self.index.indexed_product(&scan.product)?;
        self.combine_neighbours(&prepared, &product, true)
    }

    /// Makes the version of the red source at or next to `product` with the closest scan of the other
    /// channels. `live`: a red source that already has a version of the rule, or that still waits for
    /// its own scan, is left alone, so there is one version per red source and the exact scan is preferred.
    fn combine_neighbours(
        &mut self,
        prepared: &Prepared,
        product: &IndexedProduct,
        live: bool,
    ) -> Option<Outcome> {
        let tolerance = prepared.rule.neighbour?;
        let Work::Composition(recipe) = &prepared.work else {
            return None;
        };
        let rule = &prepared.rule.id;
        let sources = match self.index.resolve_neighbours(recipe, product, tolerance) {
            Ok(sources) => sources?,
            Err(error) => {
                return Some(self.failed(rule, format!("the database did not answer ({error:?})")));
            }
        };
        let primary = sources.red.clone();
        if live
            && (self.waits(rule, &primary)
                || !self.index.rule_versions(rule, &primary.entry.id).is_empty())
        {
            return Some(Outcome::Skipped);
        }
        let output = Output {
            neighbour: Some(tolerance),
            ..prepared.output.clone()
        };
        Some(self.compose(prepared, recipe, &sources, &output))
    }

    /// Stores the version of `sources` and counts how it ended.
    fn compose(
        &mut self,
        prepared: &Prepared,
        recipe: &Recipe,
        sources: &Sources,
        output: &Output,
    ) -> Outcome {
        match self.index.compose_save_with(sources, recipe, output) {
            Ok(saved) if saved.version.created => {
                self.made(prepared, &sources.red, saved.version.id)
            }
            Ok(_) => self.already(&prepared.rule.id),
            Err(CompositionError::Enhance(error)) => self.enhance_error(&prepared.rule.id, &error),
            Err(other) => self.failed(&prepared.rule.id, format!("{other:?}")),
        }
    }

    fn on_product(&mut self, id: &str) {
        let rules = self.enabled_rules();
        if rules.is_empty() {
            return;
        }
        let Some(product) = self.index.indexed_product(id) else {
            return;
        };
        if !is_complete_original(&product) {
            return;
        }
        let code = if rules.iter().any(|p| !p.rule.products.is_empty()) {
            self.index.product_code(&product)
        } else {
            None
        };
        let found = attributes(&product, code.as_deref());
        for prepared in rules {
            let channels = prepared.channels();
            if prepared.rule.selects(&found, &channels) {
                let _ = self.run_rule(&prepared, &product, true);
            }
        }
    }

    /// Runs `prepared` on `product`. `live`: a scan that lacks a channel waits (a back-fill skips it).
    fn run_rule(&mut self, prepared: &Prepared, product: &IndexedProduct, live: bool) -> Outcome {
        match &prepared.work {
            Work::Chain(chain) => {
                let tag = prepared.tag();
                let result = self.index.enhance_save_as(product, chain, Some(&tag));
                match result {
                    Ok(saved) if saved.created => self.made(prepared, product, saved.id),
                    Ok(_) => self.already(&prepared.rule.id),
                    Err(error) => self.enhance_error(&prepared.rule.id, &error),
                }
            }
            Work::Composition(recipe) => {
                let resolved = match self.index.resolve_recipe(recipe, product) {
                    Ok(resolved) => resolved,
                    Err(error) => {
                        return self.failed(
                            &prepared.rule.id,
                            format!("the database did not answer ({error:?})"),
                        );
                    }
                };
                let mut found: [Option<IndexedProduct>; 3] = [None, None, None];
                for item in &resolved {
                    match &item.resolution {
                        Resolution::Found { product, .. } => {
                            found[role_index(item.role)] = Some(product.clone());
                        }
                        Resolution::Missing => {
                            return self.wait_for(prepared, product, &item.channel, live);
                        }
                        Resolution::Refused(mismatch)
                            if mismatch.reason == MismatchReason::Incomplete =>
                        {
                            return self.wait_for(prepared, product, &item.channel, live);
                        }
                        Resolution::Refused(mismatch) => {
                            return self.not_combined(&prepared.rule.id, mismatch.reason);
                        }
                    }
                }
                let [Some(red), Some(green), Some(blue)] = found else {
                    return Outcome::Skipped;
                };
                self.forget(&prepared.rule.id, product);
                let sources = Sources { red, green, blue };
                self.compose(prepared, recipe, &sources, &prepared.output)
            }
            Work::Composite(recipe) => {
                let resolved = match self.index.resolve_composite(recipe, product) {
                    Ok(resolved) => resolved,
                    Err(error) => {
                        return self.failed(
                            &prepared.rule.id,
                            format!("the database did not answer ({error:?})"),
                        );
                    }
                };
                let mut parts = Vec::with_capacity(resolved.len());
                for item in resolved {
                    if let Some(refusal) = &item.refusal
                        && refusal.reason != MismatchReason::Incomplete
                    {
                        return self.not_combined(&prepared.rule.id, refusal.reason);
                    }
                    match item.resolution {
                        Resolution::Found { product: found, .. } => parts.push((item.slot, found)),
                        _ => return self.wait_for(prepared, product, &item.slot.channel, live),
                    }
                }
                self.forget(&prepared.rule.id, product);
                let Some(primary) = parts.first().map(|(_, p)| p.clone()) else {
                    return Outcome::Skipped;
                };
                let sources = CompositeSources::new(parts);
                match self
                    .index
                    .composite_save_with(&sources, recipe, &prepared.output)
                {
                    Ok(saved) if saved.version.created => {
                        self.made(prepared, &primary, saved.version.id)
                    }
                    Ok(_) => self.already(&prepared.rule.id),
                    Err(MixError::Enhance(error)) => self.enhance_error(&prepared.rule.id, &error),
                    Err(other) => self.failed(&prepared.rule.id, format!("{other:?}")),
                }
            }
        }
    }

    /// The scan of `product` lacks `channel` for the rule: it waits, unless it already does. A
    /// back-fill does not wait: the scan is skipped, or made with the neighbouring one when the rule accepts it.
    fn wait_for(
        &mut self,
        prepared: &Prepared,
        product: &IndexedProduct,
        channel: &str,
        live: bool,
    ) -> Outcome {
        if !live {
            return self
                .combine_neighbours(prepared, product, false)
                .unwrap_or(Outcome::Skipped);
        }
        let rule = &prepared.rule;
        if self.waits(&rule.id, product) {
            return Outcome::Waiting;
        }
        let satellite = product.entry.satellite.clone().unwrap_or_default();
        let region = product.entry.region.clone().unwrap_or_default();
        let time_ms = unix_ms(product);
        if self.waiting.len() >= MAX_WAITING {
            self.state.counters.dropped.fetch_add(1, Ordering::Relaxed);
            self.events.publish(ProductEvent::Dropped {
                reason: format!(
                    "{MAX_WAITING} scans are already waiting: the {region} scan of {satellite} was dropped for the rule {}",
                    rule.id
                ),
            });
            return Outcome::Dropped;
        }
        self.waiting.push(Waiting {
            rule: rule.id.clone(),
            satellite,
            region,
            time_ms,
            product: product.entry.id.clone(),
            missing: channel.to_owned(),
            wait: rule.wait,
            deadline: Instant::now() + rule.wait,
        });
        self.publish_waiting();
        Outcome::Waiting
    }

    /// Whether the scan of `product` waits for a channel for `rule`.
    fn waits(&self, rule: &str, product: &IndexedProduct) -> bool {
        self.waiting.iter().any(|w| w.is_scan_of(rule, product))
    }

    /// The scan of `product` is complete for `rule`: it no longer waits.
    fn forget(&mut self, rule: &str, product: &IndexedProduct) {
        self.waiting.retain(|w| !w.is_scan_of(rule, product));
        self.publish_waiting();
    }

    /// A version was stored: the outputs the rule made before from the same primary source are
    /// replaced (deleted with their rows).
    fn made(&mut self, prepared: &Prepared, primary: &IndexedProduct, id: String) -> Outcome {
        let rule = &prepared.rule.id;
        let older: Vec<String> = self
            .index
            .rule_versions(rule, &primary.entry.id)
            .into_iter()
            .filter(|other| *other != id)
            .collect();
        let mut removed = 0;
        for other in &older {
            if matches!(self.index.processing_delete(other), Ok(true)) {
                removed += 1;
            }
        }
        self.state.counters.done.fetch_add(1, Ordering::Relaxed);
        self.rule_stat(rule, |s| {
            s.done += 1;
            s.replaced += removed as u64;
            s.last_made = Some(SystemTime::now());
        });
        if removed > 0 {
            self.events.publish(ProductEvent::Replaced {
                rule: rule.clone(),
                count: removed,
            });
        }
        self.animate(prepared, &id);
        self.events.publish(ProductEvent::Made {
            rule: rule.clone(),
            id,
        });
        Outcome::Made
    }

    /// Task 392: asks for the animation of the newest outputs of the line of `output_id`, when the
    /// rule has one, the line has not been animated in [`ANIMATION_INTERVAL`] and at least two
    /// frames exist. The queue of the exports is bounded: when it is full nothing waits.
    fn animate(&mut self, prepared: &Prepared, output_id: &str) {
        let Some(spec) = prepared.rule.animation else {
            return;
        };
        let Some(output) = self.index.indexed_product(output_id) else {
            return;
        };
        let entry = &output.entry;
        let Some(satellite) = entry.satellite.clone() else {
            return;
        };
        let rule = prepared.rule.id.clone();
        let line = SeriesKey {
            satellite,
            product_type: entry.product_type.clone(),
            channel: entry.channel.clone(),
            region: entry.region.clone(),
            rule: Some(rule.clone()),
        };
        let name = format!(
            "{rule}|{}|{}|{}",
            line.satellite.to_ascii_lowercase(),
            line.region.as_deref().unwrap_or(""),
            line.channel.as_deref().unwrap_or("")
        );
        let now = Instant::now();
        if self
            .animated
            .get(&name)
            .is_some_and(|at| now.duration_since(*at) < ANIMATION_INTERVAL)
        {
            return;
        }
        let end = entry.product_time + Duration::from_secs(1);
        let frames: Vec<String> = self
            .index
            .series_entries(&line, SystemTime::UNIX_EPOCH, end, spec.frames)
            .into_iter()
            .map(|frame| frame.id)
            .collect();
        if frames.len() < 2 {
            return;
        }
        let settings = self.index.animation_settings();
        let output = swr_image_proc::animation::Output {
            format: swr_image_proc::animation::Format::Gif,
            fps: (1000 / spec.frame_ms).clamp(1, 20),
            max_side: ANIMATION_SIDE.min(settings.preview_max_side).max(256),
            dwell_last_ms: ANIMATION_DWELL_MS,
        };
        let series = crate::animation::Series {
            satellite: line.satellite.clone(),
            product_type: line.product_type.clone(),
            channel: line.channel.clone(),
            region: line.region.clone(),
            rule: Some(rule.clone()),
            from: SystemTime::UNIX_EPOCH,
            to: end,
        };
        // The animations made before leave when a new one is asked for, the newest staying until
        // the new one is stored.
        let animation_line = SeriesKey {
            product_type: crate::animation::KIND.to_owned(),
            ..line
        };
        let older = self.index.series_entries(
            &animation_line,
            SystemTime::UNIX_EPOCH,
            SystemTime::now() + Duration::from_hours(24),
            ANIMATIONS_LOOKED_AT,
        );
        let request = crate::animation::Request {
            series,
            frames,
            output,
            automatic: true,
            stamp: None,
        };
        if self.index.animation_submit(request).is_ok() {
            self.animated.insert(name, now);
            for old in older.iter().rev().skip(1) {
                let _ = self.index.processing_delete(&old.id);
            }
        }
    }

    fn already(&self, rule: &str) -> Outcome {
        self.state.counters.skipped.fetch_add(1, Ordering::Relaxed);
        self.rule_stat(rule, |s| s.skipped += 1);
        self.events.publish(ProductEvent::AlreadyStored {
            rule: rule.to_owned(),
        });
        Outcome::Skipped
    }

    fn failed(&self, rule: &str, reason: String) -> Outcome {
        self.state.counters.failed.fetch_add(1, Ordering::Relaxed);
        self.rule_stat(rule, |s| {
            s.failed += 1;
            s.last_error = Some(reason.clone());
        });
        self.events.publish(ProductEvent::Failed {
            rule: rule.to_owned(),
            reason,
        });
        Outcome::Failed
    }

    fn not_combined(&self, rule: &str, reason: MismatchReason) -> Outcome {
        self.events.publish(ProductEvent::NotCombined {
            rule: rule.to_owned(),
            reason: format!("the scan cannot be combined ({reason:?})"),
        });
        Outcome::Skipped
    }

    fn enhance_error(&self, rule: &str, error: &EnhanceError) -> Outcome {
        match error {
            EnhanceError::Busy => {
                self.state.counters.dropped.fetch_add(1, Ordering::Relaxed);
                self.events.publish(ProductEvent::Dropped {
                    reason: format!(
                        "the enhancement queue is full: the job of the rule {rule} was dropped"
                    ),
                });
                Outcome::Dropped
            }
            EnhanceError::Stopped => Outcome::Skipped,
            other => self.failed(rule, format!("{other:?}")),
        }
    }

    /// Works on one product of the back-fill; whether there was something to do.
    fn backfill_step(&mut self) -> bool {
        if self.backfill.is_none() {
            let Some((prepared, from, to, _)) = lock(&self.state.request).take() else {
                return false;
            };
            self.backfill = Some(Backfill {
                prepared,
                from,
                to,
                after: None,
                page: Vec::new(),
                seen: 0,
                done: false,
            });
        }
        let cancelled = self.state.cancel.load(Ordering::Acquire);
        let Some(mut job) = self.backfill.take() else {
            return false;
        };
        if cancelled || job.done {
            self.end_backfill(cancelled);
            return true;
        }
        if job.page.is_empty() {
            if job.seen >= MAX_BACKFILL_SCAN {
                self.end_backfill(false);
                return true;
            }
            match self
                .index
                .originals_in_range(job.from, job.to, job.after.clone(), BACKFILL_PAGE)
            {
                Ok(page) if page.is_empty() => {
                    self.end_backfill(false);
                    return true;
                }
                Ok(mut page) => {
                    if let Some(last) = page.last() {
                        job.after = Some((last.entry.product_time, last.entry.id.clone()));
                    }
                    page.reverse();
                    job.page = page;
                }
                Err(_) => {
                    self.failed(
                        &job.prepared.rule.id,
                        "the database did not answer".to_owned(),
                    );
                    self.end_backfill(false);
                    return true;
                }
            }
        }
        if let Some(product) = job.page.pop() {
            job.seen += 1;
            if backfill_selects(&self.index, &job.prepared, &product) {
                let prepared = job.prepared.clone();
                let outcome = self.run_rule(&prepared, &product, false);
                let mut status = lock(&self.state.backfill);
                if let Some(status) = status.as_mut() {
                    status.processed += 1;
                    match outcome {
                        Outcome::Made => status.made += 1,
                        Outcome::Failed | Outcome::Dropped => status.failed += 1,
                        Outcome::Skipped | Outcome::Waiting => status.skipped += 1,
                    }
                }
            }
        }
        self.backfill = Some(job);
        true
    }

    fn end_backfill(&mut self, cancelled: bool) {
        self.backfill = None;
        let ended = {
            let mut status = lock(&self.state.backfill);
            if let Some(status) = status.as_mut() {
                status.running = false;
                status.cancelled = cancelled;
            }
            status.clone()
        };
        self.state.cancel.store(false, Ordering::Release);
        if let Some(status) = ended {
            self.events.publish(ProductEvent::BackfillEnded { status });
        }
    }
}

fn role_index(role: Role) -> usize {
    ROLES.iter().position(|r| *r == role).unwrap_or(0)
}

impl ImageIndex {
    /// The Level 2+ product code of `product` (`image.product` of its record, such as `ACHT`), when
    /// its record has one. Reads the record: for a thread that may block.
    #[must_use]
    pub fn product_code(&self, product: &IndexedProduct) -> Option<String> {
        let file = (self.shared.directories)(product.area).join(&product.path);
        let (record, _) = crate::manager::load_record(&file);
        record?
            .get("image.product")
            .map(str::trim)
            .filter(|code| !code.is_empty())
            .map(str::to_owned)
    }

    /// The derived versions the rule `rule` made from the primary source `parent`. Reads the
    /// database.
    #[must_use]
    pub fn rule_versions(&self, rule: &str, parent: &str) -> Vec<String> {
        index::rule_versions_blocking(&self.shared.database, rule, parent).unwrap_or_default()
    }

    /// The image products of one series with the product time in `[from, to)`, oldest first and at
    /// most `limit` of the newest (task 392). Reads the database; empty when it fails.
    #[must_use]
    pub fn series_entries(
        &self,
        key: &SeriesKey,
        from: SystemTime,
        to: SystemTime,
        limit: u32,
    ) -> Vec<index::IndexEntry> {
        let mut rows =
            index::series_blocking(&self.shared.database, key, from, to, limit).unwrap_or_default();
        let extra = rows.len().saturating_sub(limit as usize);
        rows.drain(..extra);
        rows
    }

    /// One page of the image originals of `[from, to]`, oldest first, after `after`. Reads the
    /// database.
    ///
    /// # Errors
    ///
    /// The database error.
    pub fn originals_in_range(
        &self,
        from: SystemTime,
        to: SystemTime,
        after: Option<(SystemTime, String)>,
        limit: u32,
    ) -> Result<Vec<IndexedProduct>, swr_storage::db::DbError> {
        index::originals_in_range_blocking(&self.shared.database, from, to, after, limit)
    }
}
