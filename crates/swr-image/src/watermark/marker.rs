// SPDX-License-Identifier: GPL-3.0-or-later

//! The marking thread (task 397, ADR-043): makes the marked files the public gallery serves.
//!
//! * **One thread, low priority, one product at a time.** It never delays reception: the images wait
//!   in a bounded queue of 64 that drops and counts, and a dropped one is found by the next pass.
//! * **New products.** The thread listens to the events of the index. A published product gets its
//!   marked file as soon as it is indexed. An animation exported under the watermark brings its own
//!   copy (task 395); the thread waits for it a few seconds before it decodes the animation itself.
//! * **Passes.** When the mark changes (another hash), when the scope starts to cover the gallery,
//!   when the administrator asks, and every [`RESCAN`], the thread walks the published products in the
//!   age window, newest first, and makes the missing marked files, at most `per_minute` a minute. A pass keeps nothing on disk: what is missing is what has no file, so it is resumable
//!   after a restart, idempotent and safe to run twice. It can be cancelled; a failure of one product
//!   is counted and the pass goes on.
//! * **Ready set.** The products that have the marked file of the current mark, so a listing asks one
//!   hash set instead of the disk ([`crate::ImageIndex::is_marked`]). Once a pass has walked the window a
//!   product that is not in it is not ready; before that, and when the thread does not run, the disk is
//!   asked. A server still opens the file before it serves it.
//! * **Sweep.** After a pass, and every [`SWEEP`], the files of the marks that are not the current one
//!   and of products that are gone, and the views of both, are deleted.

use std::collections::{HashSet, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use swr_core::{StopToken, Subscription, ThreadRole, ThreadSpec};
use swr_storage::index::{self, IndexEntry, IndexQuery, IndexedProduct, Media, SortKey};
use swr_storage::{Area, cache};

use super::views::{remove_dead_views, remove_view};
use super::{Mark, MarkCache, MarkError, marked_file};
use crate::{ImageIndex, IndexEvent};

/// Products waiting to be marked as they arrive, at most; one more is dropped and counted.
pub const QUEUE_CAPACITY: usize = 64;
/// The most products a pass looks at.
pub const MAX_SCAN: u64 = 100_000;
/// The pace of a pass when nothing sets another: products a minute.
pub const DEFAULT_PER_MINUTE: u32 = 30;
/// How long the thread waits between two looks when it has nothing to do.
const POLL: Duration = Duration::from_millis(250);
/// A pass is made again this often, to find what a full queue dropped and what failed.
const RESCAN: Duration = Duration::from_mins(30);
/// How soon a pass that had failures is made again.
const RETRY: Duration = Duration::from_mins(5);
/// How often the files of old marks are deleted.
const SWEEP: Duration = Duration::from_hours(6);
/// What the thread waits for an animation job to bring its own marked copy, then again.
const ANIMATION_WAITS: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(30)];
/// Rows read from the index at once.
const PAGE: u32 = 200;
/// Index events the thread may have queued before the bus drops (and counts) the next ones.
const EVENT_QUEUE: usize = 64;

/// A test of whether a product is published now (it is of a selector, inside the window, not still
/// being received): the rule of the public gallery, which the server owns.
pub type PublishedTest = Arc<dyn Fn(&IndexEntry, SystemTime) -> bool + Send + Sync>;

/// What the thread has to do.
#[derive(Clone)]
pub struct MarkingPlan {
    /// The mark of the settings.
    pub mark: Arc<Mark>,
    /// The quality of a marked JPEG.
    pub jpeg_quality: u8,
    /// Whether a product is published.
    pub published: PublishedTest,
    /// The earliest product time published.
    pub window_start: SystemTime,
    /// How many products a pass makes in a minute at most (1 or more).
    pub per_minute: u32,
}

impl std::fmt::Debug for MarkingPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MarkingPlan")
            .field("hash", &self.mark.hash())
            .finish_non_exhaustive()
    }
}

/// What the settings ask for, read by the thread at each look.
#[derive(Clone, Debug)]
pub enum Wanted {
    /// The scope does not cover the public gallery, or the gallery is off: nothing is made in advance.
    Off,
    /// It does but the mark cannot be drawn (the logo is missing): nothing can be made, and the
    /// public gallery shows nothing. The reason is a stable text.
    Unavailable(&'static str),
    /// Make the marked files.
    On(MarkingPlan),
}

/// Where the thread reads what it has to do.
pub type MarkingSource = Arc<dyn Fn() -> Wanted + Send + Sync>;

/// What the thread is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkingState {
    /// Nothing is asked for.
    Off,
    /// The mark cannot be drawn.
    Unavailable,
    /// Walking the published products.
    Scanning,
    /// Making the files of the pass.
    Working,
    /// Every published product has its marked file.
    Idle,
    /// A pass was cancelled; the next change or request starts one.
    Cancelled,
}

impl MarkingState {
    /// The stable name shown by the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Unavailable => "unavailable",
            Self::Scanning => "scanning",
            Self::Working => "working",
            Self::Idle => "idle",
            Self::Cancelled => "cancelled",
        }
    }
}

/// What the marking counted (memory only; a restart walks the disk again).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarkingStatus {
    /// What it is doing.
    pub state: MarkingState,
    /// The hash of the mark it works for.
    pub hash: Option<String>,
    /// Why nothing can be made, in words, while it is [`MarkingState::Unavailable`].
    pub reason: Option<String>,
    /// Published products that have the marked file of the current mark.
    pub ready: u64,
    /// Published products that have not: waiting in the pass, or failed.
    pub out_of_date: u64,
    /// Files the thread made since it started.
    pub made: u64,
    /// Products that failed in the last pass (they are tried again).
    pub failed: u64,
    /// Products that cannot be marked (a damaged animation, an image that cannot be decoded).
    pub unmarkable: u64,
    /// Products the queue dropped since the thread started.
    pub dropped: u64,
    /// Files and views the sweeps deleted since the thread started.
    pub cleaned: u64,
    /// The size of the marked files found by the last sweep, in octets.
    pub marked_bytes: u64,
    /// The pace of a pass, products a minute.
    pub per_minute: u32,
    /// The last failure, in words.
    pub last_error: Option<String>,
}

impl Default for MarkingStatus {
    fn default() -> Self {
        Self {
            state: MarkingState::Off,
            hash: None,
            reason: None,
            ready: 0,
            out_of_date: 0,
            made: 0,
            failed: 0,
            unmarkable: 0,
            dropped: 0,
            cleaned: 0,
            marked_bytes: 0,
            per_minute: DEFAULT_PER_MINUTE,
            last_error: None,
        }
    }
}

/// The products known to have the marked file of one mark.
#[derive(Default)]
struct Ready {
    hash: String,
    ids: HashSet<String>,
    /// A pass walked the window: a product that is not in `ids` is not ready.
    complete: bool,
}

/// What the thread and the index share.
#[derive(Default)]
pub(crate) struct Marking {
    source: Mutex<Option<MarkingSource>>,
    ready: Mutex<Ready>,
    status: Mutex<MarkingStatus>,
    /// A pass is to be cancelled (also what an animation being marked polls).
    cancel: Arc<AtomicBool>,
    /// A pass is asked for.
    kick: AtomicBool,
    dropped: AtomicU64,
    pub(crate) marks: MarkCache,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Marking {
    /// A file of `hash` was made for product `id`.
    pub(crate) fn note_ready(&self, hash: &str, id: &str) {
        let mut ready = lock(&self.ready);
        if ready.hash != hash {
            // Another mark than the one the set is for: the set is for the newer of the two once a
            // pass runs; until then start it over.
            hash.clone_into(&mut ready.hash);
            ready.ids.clear();
            ready.complete = false;
        }
        ready.ids.insert(id.to_owned());
    }
}

impl ImageIndex {
    /// Sets where the marking thread reads what it has to do ([`Wanted`]).
    pub fn set_marking_source(&self, source: MarkingSource) {
        *lock(&self.shared.marking.source) = Some(source);
    }

    /// The mark of `settings`, kept while they do not change: for a server that needs it at each
    /// request.
    ///
    /// # Errors
    ///
    /// [`MarkError`] when the mark cannot be made (a logo not uploaded).
    pub fn mark_for(
        &self,
        settings: &swr_config::Watermark,
        station: &str,
        logos: &Path,
    ) -> Result<Arc<Mark>, MarkError> {
        self.shared.marking.marks.get(settings, station, logos)
    }

    /// What the marking counted and is doing.
    #[must_use]
    pub fn marking_status(&self) -> MarkingStatus {
        let mut status = lock(&self.shared.marking.status).clone();
        let ready = lock(&self.shared.marking.ready);
        if status.hash.as_deref() == Some(ready.hash.as_str()) {
            status.ready = ready.ids.len() as u64;
        }
        status.dropped = self.shared.marking.dropped.load(Ordering::Relaxed);
        status
    }

    /// Asks for a pass now, also after a cancel and for what could not be marked before; whether a
    /// plan is active to run it.
    #[must_use = "tells whether a plan is active to run the pass"]
    pub fn regenerate_marks(&self) -> bool {
        let state = lock(&self.shared.marking.status).state;
        self.shared.marking.cancel.store(false, Ordering::Release);
        self.shared.marking.kick.store(true, Ordering::Release);
        !matches!(state, MarkingState::Off | MarkingState::Unavailable)
    }

    /// Asks the pass that runs to stop after the product it is making; whether one was running.
    #[must_use = "tells whether a pass was running"]
    pub fn cancel_marking(&self) -> bool {
        let running = matches!(
            lock(&self.shared.marking.status).state,
            MarkingState::Scanning | MarkingState::Working
        );
        if running {
            self.shared.marking.cancel.store(true, Ordering::Release);
        }
        running
    }

    /// Whether `entry` has the marked file of `mark`. A set answers once a pass has walked the
    /// window; before that the disk does. The caller opens the file before it serves it.
    #[must_use]
    pub fn is_marked(&self, id: &str, mark: &Mark) -> bool {
        {
            let ready = lock(&self.shared.marking.ready);
            if ready.hash == mark.hash() {
                if ready.ids.contains(id) {
                    return true;
                }
                if ready.complete {
                    return false;
                }
            }
        }
        let cache_directory = (self.shared.directories)(Area::Cache);
        marked_file(&cache_directory, id, mark).is_some()
    }

    /// The size of the marked file of `id` for `mark`, in octets.
    #[must_use]
    pub fn marked_size(&self, id: &str, mark: &Mark) -> Option<u64> {
        let cache_directory = (self.shared.directories)(Area::Cache);
        let path = marked_file(&cache_directory, id, mark)?;
        std::fs::metadata(path).ok().map(|m| m.len())
    }

    /// Forgets that `id` has a marked file (its file was not there when it was opened).
    pub fn forget_marked(&self, id: &str) {
        lock(&self.shared.marking.ready).ids.remove(id);
    }

    /// Starts the marking thread; called by [`ImageIndex::start`].
    pub(crate) fn start_marker(&self) -> Result<swr_core::ThreadHandle, String> {
        let runner = Runner::new(self.clone());
        let subscription = self.events().subscribe(EVENT_QUEUE);
        let mut start = Some((runner, subscription));
        self.shared
            .threads
            .spawn(
                ThreadSpec::new("swr-image-marker", ThreadRole::LowPriority),
                move |stop| {
                    if let Some((mut runner, subscription)) = start.take() {
                        runner.run(&subscription, stop);
                    }
                    Ok(())
                },
            )
            .map_err(|e| e.to_string())
    }
}

/// A product to make as soon as its time comes.
struct Fresh {
    id: String,
    not_before: Instant,
    waited: usize,
}

/// What the thread owns.
struct Runner {
    index: ImageIndex,
    shared: Arc<crate::manager::Shared>,
    hash: String,
    fresh: VecDeque<Fresh>,
    todo: VecDeque<String>,
    failed: HashSet<String>,
    unmarkable: HashSet<String>,
    need_pass: bool,
    scanned: bool,
    cancelled: bool,
    next_allowed: Instant,
    rescan_at: Option<Instant>,
    sweep_at: Option<Instant>,
}

impl Runner {
    fn new(index: ImageIndex) -> Self {
        Self {
            shared: Arc::clone(&index.shared),
            index,
            hash: String::new(),
            fresh: VecDeque::new(),
            todo: VecDeque::new(),
            failed: HashSet::new(),
            unmarkable: HashSet::new(),
            need_pass: false,
            scanned: false,
            cancelled: false,
            next_allowed: Instant::now(),
            rescan_at: None,
            sweep_at: None,
        }
    }

    fn marking(&self) -> &Marking {
        &self.shared.marking
    }

    fn status(&self, change: impl FnOnce(&mut MarkingStatus)) {
        change(&mut lock(&self.marking().status));
    }

    fn run(&mut self, subscription: &Subscription<IndexEvent>, stop: &StopToken) {
        loop {
            self.drain(subscription);
            let wanted = lock(&self.marking().source)
                .clone()
                .map_or(Wanted::Off, |source| source());
            let worked = match wanted {
                Wanted::Off => {
                    self.idle(MarkingState::Off, None);
                    false
                }
                Wanted::Unavailable(reason) => {
                    self.idle(MarkingState::Unavailable, Some(reason));
                    false
                }
                Wanted::On(plan) => self.step(&plan, stop),
            };
            if stop.is_stopped() {
                return;
            }
            if !worked && stop.wait_timeout(POLL) {
                return;
            }
        }
    }

    /// Nothing is asked for (or nothing can be made): the queues are forgotten, so a later `On`
    /// starts from the disk.
    fn idle(&mut self, state: MarkingState, reason: Option<&'static str>) {
        self.fresh.clear();
        self.todo.clear();
        if self.hash.is_empty() && state == MarkingState::Off {
            self.status(|s| {
                s.state = state;
                s.reason = None;
            });
            return;
        }
        self.hash.clear();
        self.need_pass = false;
        self.scanned = false;
        {
            let mut ready = lock(&self.marking().ready);
            ready.complete = false;
        }
        self.marking().kick.store(false, Ordering::Release);
        self.status(|s| {
            s.state = state;
            s.hash = None;
            s.reason = reason.map(str::to_owned);
            s.out_of_date = 0;
        });
    }

    fn drain(&mut self, subscription: &Subscription<IndexEvent>) {
        while let Some(delivery) = subscription.try_recv() {
            if delivery.dropped > 0 {
                self.dropped(delivery.dropped);
            }
            match delivery.event {
                IndexEvent::Indexed { id } | IndexEvent::Updated { id } => self.queue(id),
                IndexEvent::Removed { id } => {
                    lock(&self.marking().ready).ids.remove(&id);
                    if !self.hash.is_empty() {
                        let cache_directory = (self.shared.directories)(Area::Cache);
                        remove_view(&cache_directory, &id, &self.hash);
                    }
                }
                _ => {}
            }
        }
    }

    fn dropped(&mut self, count: u64) {
        self.marking().dropped.fetch_add(count, Ordering::Relaxed);
        self.need_pass = true;
        self.scanned = false;
        self.shared
            .events
            .publish(IndexEvent::MarkingDropped { count });
    }

    fn queue(&mut self, id: String) {
        if self.hash.is_empty() || self.fresh.iter().any(|item| item.id == id) {
            return;
        }
        if self.fresh.len() >= QUEUE_CAPACITY {
            self.dropped(1);
            return;
        }
        self.fresh.push_back(Fresh {
            id,
            not_before: Instant::now(),
            waited: 0,
        });
    }

    /// One unit of work; whether there was any.
    fn step(&mut self, plan: &MarkingPlan, stop: &StopToken) -> bool {
        if plan.mark.hash() != self.hash {
            self.reset(plan);
        }
        if self.marking().kick.swap(false, Ordering::AcqRel) {
            self.cancelled = false;
            self.need_pass = true;
            self.scanned = false;
            self.unmarkable.clear();
        }
        if self.marking().cancel.swap(false, Ordering::AcqRel) {
            self.cancelled = true;
            self.need_pass = false;
            self.todo.clear();
            self.status(|s| {
                s.state = MarkingState::Cancelled;
                s.out_of_date = 0;
            });
        }
        if self.work_fresh(plan) {
            return true;
        }
        if let Some(at) = self.rescan_at
            && Instant::now() >= at
            && !self.cancelled
        {
            self.rescan_at = None;
            self.need_pass = true;
            self.scanned = false;
        }
        if !self.need_pass || self.cancelled {
            self.sweep_if_due(plan);
            return false;
        }
        if !self.scanned {
            self.scan(plan, stop);
            return true;
        }
        let Some(id) = self.todo.front().cloned() else {
            self.finish_pass(plan);
            return true;
        };
        if Instant::now() < self.next_allowed {
            return false;
        }
        self.todo.pop_front();
        self.make(plan, &id);
        let pace = Duration::from_secs(60) / plan.per_minute.max(1);
        self.next_allowed = Instant::now() + pace;
        self.status(|s| s.out_of_date = (self.todo.len() + self.failed.len()) as u64);
        true
    }

    /// The mark changed (or this is the first look): everything is asked again from the disk.
    fn reset(&mut self, plan: &MarkingPlan) {
        plan.mark.hash().clone_into(&mut self.hash);
        self.fresh.clear();
        self.todo.clear();
        self.failed.clear();
        self.unmarkable.clear();
        self.need_pass = true;
        self.scanned = false;
        self.cancelled = false;
        self.rescan_at = None;
        self.sweep_at = Some(Instant::now());
        {
            let mut ready = lock(&self.marking().ready);
            if ready.hash != self.hash {
                ready.hash.clone_from(&self.hash);
                ready.ids.clear();
            }
            ready.complete = false;
        }
        self.status(|s| {
            s.hash = Some(self.hash.clone());
            s.reason = None;
            s.state = MarkingState::Scanning;
            s.failed = 0;
            s.unmarkable = 0;
            s.per_minute = plan.per_minute.max(1);
            s.out_of_date = 0;
        });
    }

    /// The product that arrived, if its time has come; whether it did something.
    fn work_fresh(&mut self, plan: &MarkingPlan) -> bool {
        let now = Instant::now();
        let Some(position) = self.fresh.iter().position(|item| item.not_before <= now) else {
            return false;
        };
        let Some(mut item) = self.fresh.remove(position) else {
            return false;
        };
        let Some(product) = index::get_blocking(&self.shared.database, &item.id)
            .ok()
            .flatten()
        else {
            return true;
        };
        if !self.wanted(plan, &product) {
            return true;
        }
        if is_animation(&product.entry) && item.waited < ANIMATION_WAITS.len() {
            // The export job brings the marked copy of its own a moment after the animation is stored.
            if marked_file(
                &(self.shared.directories)(Area::Cache),
                &product.entry.id,
                &plan.mark,
            )
            .is_some()
            {
                self.note_ready(&product);
                return true;
            }
            item.not_before = now + ANIMATION_WAITS[item.waited];
            item.waited += 1;
            self.fresh.push_back(item);
            return true;
        }
        self.make_product(plan, &product);
        true
    }

    fn wanted(&self, plan: &MarkingPlan, product: &IndexedProduct) -> bool {
        product.entry.media == Media::Image
            && !self.unmarkable.contains(&product.entry.id)
            && (plan.published)(&product.entry, SystemTime::now())
    }

    fn note_ready(&self, product: &IndexedProduct) {
        self.marking().note_ready(&self.hash, &product.entry.id);
    }

    fn make(&mut self, plan: &MarkingPlan, id: &str) {
        let Some(product) = index::get_blocking(&self.shared.database, id)
            .ok()
            .flatten()
        else {
            return;
        };
        if self.wanted(plan, &product) {
            self.make_product(plan, &product);
        }
    }

    /// The card of an MP4 animation is its first frame, a still of its own: it is marked too, so
    /// the gallery can draw the card from a marked file. A GIF is its own card.
    fn mark_first_frame(
        &self,
        plan: &MarkingPlan,
        animation: &IndexedProduct,
    ) -> Result<(), MarkError> {
        if animation.entry.format.as_deref() == Some("gif") {
            return Ok(());
        }
        let Some(parent) = animation.parent_id.as_deref() else {
            return Err(MarkError::CannotBeMarked(
                "the animation has no first frame",
            ));
        };
        if marked_file(&(self.shared.directories)(Area::Cache), parent, &plan.mark).is_some() {
            self.shared.marking.note_ready(plan.mark.hash(), parent);
            return Ok(());
        }
        let frame = index::get_blocking(&self.shared.database, parent)
            .ok()
            .flatten()
            .ok_or(MarkError::CannotBeMarked("the first frame is not there"))?;
        self.index
            .mark_product(&frame, &plan.mark, plan.jpeg_quality)
            .map(|_| ())
    }

    fn make_product(&mut self, plan: &MarkingPlan, product: &IndexedProduct) {
        let id = &product.entry.id;
        if marked_file(&(self.shared.directories)(Area::Cache), id, &plan.mark).is_some()
            && (!is_animation(&product.entry) || self.mark_first_frame(plan, product).is_ok())
        {
            self.note_ready(product);
            return;
        }
        let result = if is_animation(&product.entry) {
            self.index
                .mark_animation(product, &plan.mark, &self.marking().cancel)
                .and_then(|path| self.mark_first_frame(plan, product).map(|()| path))
        } else {
            self.index
                .mark_product(product, &plan.mark, plan.jpeg_quality)
        };
        match result {
            Ok(_) => {
                self.failed.remove(id);
                self.status(|s| s.made += 1);
            }
            Err(MarkError::Cancelled) => {
                self.cancelled = true;
                self.need_pass = false;
                self.marking().cancel.store(false, Ordering::Release);
                self.todo.clear();
                self.status(|s| s.state = MarkingState::Cancelled);
            }
            Err(error) => {
                let permanent = matches!(
                    error,
                    MarkError::CannotBeMarked(_)
                        | MarkError::Decode(_)
                        | MarkError::NotAStillImage
                        | MarkError::Settings
                        | MarkError::Watermark(_)
                        | MarkError::TooLarge
                );
                let reason = error.reason();
                if permanent {
                    self.unmarkable.insert(id.clone());
                    self.failed.remove(id);
                } else {
                    self.failed.insert(id.clone());
                }
                self.status(|s| {
                    s.last_error = Some(reason.to_owned());
                    s.unmarkable = self.unmarkable.len() as u64;
                    s.failed = self.failed.len() as u64;
                });
                self.shared.events.publish(IndexEvent::MarkingFailed {
                    id: id.clone(),
                    reason,
                });
            }
        }
    }

    /// Walks the published products of the window, newest first, and lists those without the file.
    fn scan(&mut self, plan: &MarkingPlan, stop: &StopToken) {
        self.status(|s| s.state = MarkingState::Scanning);
        let cache_directory = (self.shared.directories)(Area::Cache);
        let now = SystemTime::now();
        let (mut offset, mut seen) = (0_u32, 0_u64);
        let mut found: HashSet<String> = HashSet::new();
        self.todo.clear();
        loop {
            if stop.is_stopped() || self.marking().cancel.load(Ordering::Acquire) {
                // The cancel is taken by the next step.
                return;
            }
            let query = IndexQuery {
                media: Some(Media::Image),
                from: Some(plan.window_start),
                sort: SortKey::Time,
                descending: true,
                limit: PAGE,
                offset: u64::from(offset),
                ..IndexQuery::default()
            };
            let Ok(page) = index::list_blocking(&self.shared.database, &query) else {
                self.status(|s| s.last_error = Some("the index could not be read".to_owned()));
                self.rescan_at = Some(Instant::now() + RETRY);
                self.need_pass = false;
                return;
            };
            if page.items.is_empty() {
                break;
            }
            offset += u32::try_from(page.items.len()).unwrap_or(PAGE);
            for product in &page.items {
                seen += 1;
                let id = &product.entry.id;
                if !(plan.published)(&product.entry, now) || self.unmarkable.contains(id) {
                    continue;
                }
                let frame_marked = !is_animation(&product.entry)
                    || product.entry.format.as_deref() == Some("gif")
                    || product.parent_id.as_deref().is_some_and(|parent| {
                        marked_file(&cache_directory, parent, &plan.mark).is_some()
                    });
                if marked_file(&cache_directory, id, &plan.mark).is_some() && frame_marked {
                    found.insert(id.clone());
                    if is_animation(&product.entry) {
                        // The first frame behind the card of an MP4 is ready too.
                        found.extend(product.parent_id.clone());
                    }
                } else {
                    self.todo.push_back(id.clone());
                }
            }
            if seen >= MAX_SCAN {
                break;
            }
        }
        {
            let mut ready = lock(&self.marking().ready);
            if ready.hash != self.hash {
                ready.hash.clone_from(&self.hash);
                ready.ids.clear();
            }
            ready.ids.extend(found);
            ready.complete = true;
        }
        self.scanned = true;
        let todo = self.todo.len();
        self.status(|s| {
            s.state = if todo == 0 {
                MarkingState::Idle
            } else {
                MarkingState::Working
            };
            s.out_of_date = todo as u64;
        });
    }

    fn finish_pass(&mut self, plan: &MarkingPlan) {
        self.need_pass = false;
        let failed = self.failed.len();
        self.rescan_at = Some(Instant::now() + if failed > 0 { RETRY } else { RESCAN });
        let made = self.marking_made();
        self.status(|s| {
            s.state = MarkingState::Idle;
            s.out_of_date = failed as u64;
            s.failed = failed as u64;
        });
        self.shared.events.publish(IndexEvent::MarkingPass {
            made,
            failed: failed as u64,
            unmarkable: self.unmarkable.len() as u64,
        });
        self.sweep_at = Some(Instant::now());
        self.sweep_if_due(plan);
    }

    fn marking_made(&self) -> u64 {
        lock(&self.marking().status).made
    }

    /// Deletes what no route can serve any more, when it is time.
    fn sweep_if_due(&mut self, plan: &MarkingPlan) {
        let Some(at) = self.sweep_at else {
            return;
        };
        if Instant::now() < at || !self.scanned {
            return;
        }
        self.sweep_at = Some(Instant::now() + SWEEP);
        let cache_directory = (self.shared.directories)(Area::Cache);
        let database = self.shared.database.clone();
        let exists = move |id: &str| index::get_blocking(&database, id).ok().flatten().is_some();
        let swept = sweep(&cache_directory, plan.mark.hash(), &exists);
        self.status(|s| {
            s.cleaned += swept.removed as u64;
            s.marked_bytes = swept.bytes;
        });
    }
}

fn is_animation(entry: &IndexEntry) -> bool {
    entry.product_type == crate::animation::KIND
}

/// What a sweep did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Swept {
    /// Marked files and views deleted.
    pub removed: usize,
    /// Octets the marked files of the current mark take.
    pub bytes: u64,
}

/// Walks the rendition directories under `cache_directory`: deletes the marked files that are not of
/// the mark `current` and those of products that `exists` no more, then the views of both. Returns
/// what it deleted and the size of what stays.
#[must_use]
pub fn sweep(cache_directory: &Path, current: &str, exists: &dyn Fn(&str) -> bool) -> Swept {
    let mut swept = Swept {
        removed: remove_dead_views(cache_directory, Some(current), exists),
        bytes: 0,
    };
    let root = cache_directory.join(cache::RENDITIONS_DIR);
    let Ok(buckets) = std::fs::read_dir(&root) else {
        return swept;
    };
    let keep = format!("marked-{current}.");
    for bucket in buckets.flatten() {
        let Ok(entries) = std::fs::read_dir(bucket.path()) else {
            continue;
        };
        for product in entries.flatten() {
            let id = product.file_name().to_string_lossy().into_owned();
            if !cache::is_product_id(&id) {
                continue;
            }
            let Ok(files) = std::fs::read_dir(product.path()) else {
                continue;
            };
            let mut marked = Vec::new();
            for file in files.flatten() {
                let name = file.file_name().to_string_lossy().into_owned();
                if name.starts_with("marked-") {
                    marked.push((name, file));
                }
            }
            if marked.is_empty() {
                continue;
            }
            let gone = !exists(&id);
            for (name, file) in marked {
                if gone || !name.starts_with(&keep) {
                    if std::fs::remove_file(file.path()).is_ok() {
                        swept.removed += 1;
                    }
                } else if let Ok(metadata) = file.metadata() {
                    swept.bytes += metadata.len();
                }
            }
        }
    }
    swept
}
