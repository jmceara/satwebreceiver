// SPDX-License-Identifier: GPL-3.0-or-later

//! Animation export (task 222): the Image Manager's side of the export of an image animation as an
//! **animated GIF** (always available) or an **MP4** video (when an external `ffmpeg` program is
//! configured), made by a **background job** and stored as a derived product.
//!
//! Jobs run one at a time on **one** low-priority thread (`swr-image-animation`) behind a bounded
//! queue ([`MAX_QUEUED`] waiting; one more is refused with [`SubmitError::Busy`]); a job can be
//! cancelled, queued or running, and ends in `done`, `failed` or `cancelled`. The frames are the
//! **previews** of the products ([`frames`]), decoded and reduced one at a time, so the memory is
//! that of one frame and of the frame that is held back to give the last frame its hold. The
//! pure parts (palette, GIF writer, limits) are in `swr_image_proc::animation`; the MP4 encoder is
//! an external process ([`mp4`]).
//!
//! The result is written to a hidden partial file in the derived area and moved into place by
//! [`swr_storage::derived::store_file_blocking`], so a half-written file is never listed, and is
//! indexed as a product of type `animation` whose parent is its first frame. Jobs live in memory:
//! after a restart the stored products remain and the job list is empty.

mod compose;
mod job;
mod marked;

pub mod frames;
pub mod mp4;
pub mod remark;

pub use marked::Watermarking;

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use swr_core::{EventBus, StopToken};
use swr_image_proc::animation::job::MAX_QUEUED_JOBS;
use swr_image_proc::animation::layout::{MAX_PANELS, SCAN_TOLERANCE};
use swr_image_proc::animation::transition::{
    MAX_HOLD_MS, MAX_OUTPUT_FRAMES, TRANSITION_MS, frame_total,
};
use swr_image_proc::animation::{Format, Layout, Output, OutputError, Style, Timing};

use crate::ImageIndex;

/// Jobs waiting for the worker, at most; one more is refused.
pub const MAX_QUEUED: usize = MAX_QUEUED_JOBS;
/// Finished jobs the station remembers (the oldest are forgotten).
pub const MAX_FINISHED: usize = 32;
/// The default longest side of a composed picture: that of a computer; a station with less memory
/// lowers it (`app`, task 250).
pub const DEFAULT_COMPOSITION_MAX_SIDE: u32 = 1536;
/// The default largest exported file, in octets (200 MiB).
pub const DEFAULT_MAX_EXPORT_BYTES: u64 = 200 * 1024 * 1024;
/// How long a job waits for the preview of one frame to be made.
pub const PREVIEW_WAIT: Duration = Duration::from_secs(60);
/// The product type of an exported animation: what a client is told, and the folder.
pub const KIND: &str = "animation";
/// The product type of a contact sheet (task 250).
pub const SHEET_KIND: &str = "contact-sheet";
/// The tolerance with which the frames of several product lines are matched by scan time.
pub const MATCH_TOLERANCE: Duration = SCAN_TOLERANCE;
/// What made the file: the `plugin` of its reference.
pub const MAKER: &str = "swr-image";
/// The name and version of the GIF encoding, recorded with the product.
pub const GIF_ENCODER: &str = "gif 0.14.2";
const POLL: Duration = Duration::from_millis(250);

/// What the export reads from the configuration (`images` section), at each request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The absolute path of the `ffmpeg` program; empty when none is configured.
    pub ffmpeg_path: String,
    /// The largest exported file, in octets.
    pub max_export_bytes: u64,
    /// The longest side of a preview (`images.previewMaxSide`), the upper limit of a frame side.
    pub preview_max_side: u32,
    /// The longest side of a multi-panel picture, a transition or a contact sheet (task 250): the
    /// hardware profile of the station caps it, because such a picture is made of several frames at
    /// once.
    pub composition_max_side: u32,
    /// The watermark of the animations (task 395): whether the job also makes the marked copy.
    pub watermark: Watermarking,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ffmpeg_path: String::new(),
            max_export_bytes: DEFAULT_MAX_EXPORT_BYTES,
            preview_max_side: 2048,
            composition_max_side: DEFAULT_COMPOSITION_MAX_SIDE,
            watermark: Watermarking::Off,
        }
    }
}

/// The settings, read each time a job is asked for or runs.
pub type SettingsSource = Arc<dyn Fn() -> Settings + Send + Sync>;

/// The series an animation shows, as the request said it (kept with the product).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Series {
    /// Satellite.
    pub satellite: String,
    /// Product type.
    pub product_type: String,
    /// Channel; `None` for the products that have none.
    pub channel: Option<String>,
    /// Region; `None` for the products that have none.
    pub region: Option<String>,
    /// The rule of automatic enhanced products whose outputs form the series.
    pub rule: Option<String>,
    /// Start of the range, inclusive.
    pub from: SystemTime,
    /// End of the range, exclusive.
    pub to: SystemTime,
}

/// An export asked for: the frames (identifiers of image products, oldest first) and how to make
/// the animation of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// The series the frames come from.
    pub series: Series,
    /// The frames, oldest first.
    pub frames: Vec<String>,
    /// Format, speed and size.
    pub output: Output,
    /// Whether a rule of automatic products made the request (task 392): the product is then
    /// listed under the rule (`rule`), which is how the public gallery tells it from an export a
    /// person asked for. Only an automatic animation has a rule on its row.
    pub automatic: bool,
    /// Writes the time of each picture on its frame; `Some` carries the minutes east of UTC of the
    /// local time written beside it (0 writes UTC only).
    pub stamp: Option<i16>,
}

/// What identifies a product line: the criteria of a series without the range (task 250).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineFacts {
    /// Satellite.
    pub satellite: String,
    /// Product type.
    pub product_type: String,
    /// Channel; `None` for the products that have none.
    pub channel: Option<String>,
    /// Region; `None` for the products that have none.
    pub region: Option<String>,
    /// The rule of automatic enhanced products whose outputs form the line.
    pub rule: Option<String>,
}

/// A frame of a product line: the product and its scan time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameRef {
    /// The product identifier.
    pub id: String,
    /// The product (scan) time.
    pub time: SystemTime,
}

/// A product line of a composition: its facts, an optional label of the operator's, and its frames
/// in the range, oldest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// What the line is.
    pub facts: LineFacts,
    /// The text of the label of its panel; by default made from the facts.
    pub label: Option<String>,
    /// Its frames, oldest first.
    pub frames: Vec<FrameRef>,
}

/// A multi-panel animation: several product lines over the same range, the frames matched by scan
/// time (task 250). The first line sets the frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Panels {
    /// Start of the range, inclusive.
    pub from: SystemTime,
    /// End of the range, exclusive.
    pub to: SystemTime,
    /// How the panels are arranged.
    pub layout: Layout,
    /// The product lines, one per panel, the reference first.
    pub lines: Vec<Line>,
    /// Format, speed and size.
    pub output: Output,
}

/// A transition animation: two renditions of the same scans, changed from the first to the second
/// once for each scan (task 250).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transition {
    /// Start of the range, inclusive.
    pub from: SystemTime,
    /// End of the range, exclusive.
    pub to: SystemTime,
    /// Cross-fade or wipe.
    pub style: Style,
    /// The hold and the duration of the change.
    pub timing: Timing,
    /// The two product lines, the first shown first; it also sets the scans.
    pub lines: Vec<Line>,
    /// Format, speed and size; the speed is `timing.fps`.
    pub output: Output,
}

/// A picture of a contact sheet: a product and its label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetPanel {
    /// The product identifier.
    pub id: String,
    /// The text of its label; by default made from the product.
    pub label: Option<String>,
}

/// A contact sheet: one still picture of several renditions of one scan, labelled (task 250).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sheet {
    /// The renditions, in the order they are laid out.
    pub panels: Vec<SheetPanel>,
    /// `png` or `jpeg`.
    pub format: Format,
    /// The longest side of the picture.
    pub max_side: u32,
}

/// What a job makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Work {
    /// The animation of one series (task 222).
    Series(Request),
    /// A multi-panel animation (task 250).
    Panels(Panels),
    /// A transition animation (task 250).
    Transition(Transition),
    /// A contact sheet (task 250).
    Sheet(Sheet),
}

impl Work {
    /// The format of the file it makes.
    #[must_use]
    pub fn format(&self) -> Format {
        match self {
            Self::Series(request) => request.output.format,
            Self::Panels(panels) => panels.output.format,
            Self::Transition(transition) => transition.output.format,
            Self::Sheet(sheet) => sheet.format,
        }
    }

    /// How many frames (pictures for a sheet) it has at most; a transition knows its scans only
    /// when the lines are matched, and corrects the figure then.
    fn frames_total(&self) -> usize {
        match self {
            Self::Series(request) => request.frames.len(),
            Self::Panels(panels) => panels.lines.first().map_or(0, |line| line.frames.len()),
            Self::Transition(transition) => frame_total(
                transition.lines.first().map_or(0, |line| line.frames.len()),
                transition.timing,
            ),
            Self::Sheet(sheet) => sheet.panels.len(),
        }
    }

    /// The reason a work is not valid, before anything is queued.
    fn check(&self, settings: &Settings) -> Result<(), SubmitError> {
        let composed_side = settings.preview_max_side.min(settings.composition_max_side);
        let bad = |field: &'static str, reason: &'static str| {
            Err(SubmitError::Output(OutputError { field, reason }))
        };
        match self {
            Self::Series(request) => {
                request
                    .output
                    .validate(settings.preview_max_side)
                    .map_err(SubmitError::Output)?;
                if request.frames.is_empty() {
                    return Err(SubmitError::NoFrames);
                }
                if !request.output.format.is_animation() {
                    return bad("format", "an animation is a gif or an mp4");
                }
            }
            Self::Panels(panels) => {
                panels
                    .output
                    .validate(composed_side)
                    .map_err(SubmitError::Output)?;
                if !panels.output.format.is_animation() {
                    return bad("format", "an animation is a gif or an mp4");
                }
                if !panels.layout.fits(panels.lines.len()) {
                    return bad("lines", "the layout does not have this many panels");
                }
                if panels
                    .lines
                    .first()
                    .is_none_or(|line| line.frames.is_empty())
                {
                    return Err(SubmitError::NoFrames);
                }
            }
            Self::Transition(transition) => {
                transition
                    .output
                    .validate(composed_side)
                    .map_err(SubmitError::Output)?;
                if !transition.output.format.is_animation() {
                    return bad("format", "an animation is a gif or an mp4");
                }
                if transition.lines.len() != 2 {
                    return bad(
                        "lines",
                        "a transition changes one rendition to another: two lines",
                    );
                }
                if transition.timing.hold_ms > MAX_HOLD_MS {
                    return bad("holdMs", "the hold must be from 0 to 5000 milliseconds");
                }
                if !TRANSITION_MS.contains(&transition.timing.transition_ms) {
                    return bad(
                        "transitionMs",
                        "the transition must last from 100 to 5000 milliseconds",
                    );
                }
                if transition.timing.fps != transition.output.fps {
                    return bad(
                        "fps",
                        "the speed of the transition is the speed of the animation",
                    );
                }
                let scans = transition.lines[0].frames.len();
                if scans == 0 {
                    return Err(SubmitError::NoFrames);
                }
                if frame_total(scans, transition.timing) > MAX_OUTPUT_FRAMES {
                    return bad(
                        "frames",
                        "too many frames: use fewer scans, a shorter hold or transition, or a lower speed",
                    );
                }
            }
            Self::Sheet(sheet) => {
                Output::validate_side(sheet.max_side, composed_side)
                    .map_err(SubmitError::Output)?;
                if !matches!(sheet.format, Format::Png | Format::Jpeg) {
                    return bad("format", "a contact sheet is a png or a jpeg");
                }
                if sheet.panels.len() < 2 || sheet.panels.len() > MAX_PANELS {
                    return bad("productIds", "a contact sheet has from 2 to 9 pictures");
                }
            }
        }
        Ok(())
    }
}

/// Where a job is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Waiting for the worker.
    Queued,
    /// Being made.
    Running,
    /// Made and stored.
    Done,
    /// Ended in an error.
    Failed,
    /// Cancelled before it ended.
    Cancelled,
}

impl State {
    /// The stable name an API tells.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    /// Whether the job is over.
    #[must_use]
    pub fn is_final(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Cancelled)
    }
}

/// What is known of a job: a snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JobView {
    /// The job identifier (a decimal number, valid until the station restarts).
    pub id: String,
    /// Where it is.
    pub state: State,
    /// The container asked for.
    pub format: Format,
    /// Frames handled so far (made or skipped).
    pub frames_done: u32,
    /// Frames asked for.
    pub frames_total: u32,
    /// Frames left out because they could not be read; never replaced by another frame.
    pub frames_skipped: u32,
    /// The product made (`done`).
    pub product_id: Option<String>,
    /// The stable error code (`failed`).
    pub code: Option<&'static str>,
    /// Why it failed, in words (`failed`).
    pub reason: Option<String>,
    /// When it was asked for.
    pub queued_at: SystemTime,
    /// The second output of the job, the copy with the watermark (task 395).
    pub marked: Marked,
}

/// The second output of a job: the copy with the watermark (task 395).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Marked {
    /// The scope of the watermark does not cover the job: one output.
    NotAsked,
    /// The copy is being made (the second stage).
    Encoding,
    /// The copy is stored.
    Made,
    /// There is no copy, and why; the original is stored.
    Failed(String),
}

impl Marked {
    /// The stable name an API tells.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::NotAsked => "notAsked",
            Self::Encoding => "encoding",
            Self::Made => "made",
            Self::Failed(_) => "failed",
        }
    }
}

/// Why a job was not accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubmitError {
    /// One job is running and the waiting queue is full.
    Busy,
    /// The index is stopped.
    Stopped,
    /// The request has no frame.
    NoFrames,
    /// MP4 was asked for and cannot be made: the reason.
    Unsupported(String),
    /// A member of the output is out of range.
    Output(OutputError),
}

/// What asking to cancel a job did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CancelOutcome {
    /// A waiting job was removed from the queue.
    Cancelled,
    /// A running job was told to stop; it ends at its next frame.
    Requested,
    /// The job had ended already, in this state.
    Finished(State),
}

/// Whether MP4 can be made, and with what.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mp4Support {
    /// Whether a working program is configured.
    pub available: bool,
    /// Why not, in words; `None` when available.
    pub reason: Option<String>,
    /// The first line the program printed for `-version`; `None` when not available.
    pub encoder: Option<String>,
}

/// What exports can be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capabilities {
    /// GIF is always available.
    pub gif: bool,
    /// MP4 needs the configured program.
    pub mp4: Mp4Support,
}

struct Job {
    work: Work,
    view: JobView,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct Inner {
    next: u64,
    queue: VecDeque<u64>,
    jobs: BTreeMap<u64, Job>,
}

/// The queue, the jobs and the probe of the encoder.
pub(crate) struct Exports {
    inner: Mutex<Inner>,
    wake: Condvar,
    stopped: AtomicBool,
    settings: Mutex<Option<SettingsSource>>,
    probed: Mutex<Option<(String, Mp4Support)>>,
    events: EventBus<JobView>,
}

impl Default for Exports {
    fn default() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            wake: Condvar::new(),
            stopped: AtomicBool::new(false),
            settings: Mutex::new(None),
            probed: Mutex::new(None),
            events: EventBus::new(),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Exports {
    pub(crate) fn settings(&self) -> Settings {
        lock(&self.settings)
            .as_ref()
            .map_or_else(Settings::default, |source| source())
    }

    /// Ends the worker's wait, cancels the running job and drops the waiting ones.
    pub(crate) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        let mut inner = lock(&self.inner);
        let waiting: Vec<u64> = inner.queue.drain(..).collect();
        for id in waiting {
            if let Some(job) = inner.jobs.get_mut(&id) {
                job.view.state = State::Cancelled;
            }
        }
        for job in inner.jobs.values() {
            job.cancel.store(true, Ordering::Release);
        }
        drop(inner);
        self.wake.notify_all();
    }

    /// The next job, waiting up to [`POLL`] for one: it is marked running.
    fn next(&self) -> Option<(u64, Work, Arc<AtomicBool>)> {
        let mut inner = lock(&self.inner);
        if inner.queue.is_empty() && !self.stopped.load(Ordering::Acquire) {
            inner = self
                .wake
                .wait_timeout(inner, POLL)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        let id = inner.queue.pop_front()?;
        let job = inner.jobs.get_mut(&id)?;
        job.view.state = State::Running;
        let view = job.view.clone();
        let taken = (id, job.work.clone(), Arc::clone(&job.cancel));
        drop(inner);
        self.events.publish(view);
        Some(taken)
    }

    /// Changes a job and tells the subscribers.
    fn update(&self, id: u64, change: impl FnOnce(&mut JobView)) {
        let view = {
            let mut inner = lock(&self.inner);
            let Some(job) = inner.jobs.get_mut(&id) else {
                return;
            };
            change(&mut job.view);
            let view = job.view.clone();
            forget_old(&mut inner);
            view
        };
        self.events.publish(view);
    }
}

/// Forgets the oldest finished jobs beyond [`MAX_FINISHED`].
fn forget_old(inner: &mut Inner) {
    let finished: Vec<u64> = inner
        .jobs
        .iter()
        .filter(|(_, job)| job.view.state.is_final())
        .map(|(id, _)| *id)
        .collect();
    for id in finished
        .iter()
        .take(finished.len().saturating_sub(MAX_FINISHED))
    {
        inner.jobs.remove(id);
    }
}

/// The worker loop: runs the jobs one after the other until the index stops.
pub(crate) fn run(index: &ImageIndex, stop: &StopToken) {
    let exports = &index.shared.animations;
    loop {
        if stop.is_stopped() || exports.stopped.load(Ordering::Acquire) {
            return;
        }
        if let Some((id, work, cancel)) = exports.next() {
            job::run_one(index, id, &work, &cancel);
        }
    }
}

impl ImageIndex {
    /// Tells the export where its settings are: read at each request, so a change of the
    /// configuration applies to the next one.
    pub fn set_animation_settings(&self, source: SettingsSource) {
        *lock(&self.shared.animations.settings) = Some(source);
    }

    /// The settings as they are now.
    #[must_use]
    pub fn animation_settings(&self) -> Settings {
        self.shared.animations.settings()
    }

    /// What can be exported. The program of MP4 is probed (`-version`, 5 seconds at most) the first
    /// time and again when its path changed: meant for a thread that may block.
    #[must_use]
    pub fn animation_capabilities(&self) -> Capabilities {
        self.capabilities(false)
    }

    /// [`animation_capabilities`](Self::animation_capabilities) after probing the program again.
    #[must_use]
    pub fn animation_refresh_capabilities(&self) -> Capabilities {
        self.capabilities(true)
    }

    fn capabilities(&self, force: bool) -> Capabilities {
        let path = self.shared.animations.settings().ffmpeg_path;
        let mut probed = lock(&self.shared.animations.probed);
        let cached = probed
            .as_ref()
            .filter(|(known, _)| known == &path && !force)
            .map(|(_, support)| support.clone());
        let mp4 = cached.unwrap_or_else(|| {
            let support = match mp4::check_path(&path)
                .and_then(|program| mp4::probe(&program, mp4::PROBE_TIMEOUT))
            {
                Ok(line) => Mp4Support {
                    available: true,
                    reason: None,
                    encoder: Some(line),
                },
                Err(reason) => Mp4Support {
                    available: false,
                    reason: Some(reason),
                    encoder: None,
                },
            };
            *probed = Some((path, support.clone()));
            support
        });
        Capabilities { gif: true, mp4 }
    }

    /// Queues the export of one series. The output is checked against the limits, an MP4 against
    /// the program, and the queue against its bound.
    ///
    /// # Errors
    ///
    /// [`SubmitError`].
    pub fn animation_submit(&self, request: Request) -> Result<JobView, SubmitError> {
        self.animation_submit_work(Work::Series(request))
    }

    /// Queues a job of any kind (task 250: a multi-panel animation, a transition, a contact sheet,
    /// or the animation of one series). The work is checked against its limits, an MP4 against the
    /// program, and the queue against its bound.
    ///
    /// # Errors
    ///
    /// [`SubmitError`].
    pub fn animation_submit_work(&self, work: Work) -> Result<JobView, SubmitError> {
        let settings = self.shared.animations.settings();
        work.check(&settings)?;
        if work.format() == Format::Mp4 {
            let support = self.animation_capabilities().mp4;
            if !support.available {
                return Err(SubmitError::Unsupported(
                    support
                        .reason
                        .unwrap_or_else(|| "MP4 is not available".to_owned()),
                ));
            }
        }
        let exports = &self.shared.animations;
        let mut inner = lock(&exports.inner);
        if exports.stopped.load(Ordering::Acquire) {
            return Err(SubmitError::Stopped);
        }
        if inner.queue.len() >= MAX_QUEUED {
            return Err(SubmitError::Busy);
        }
        inner.next += 1;
        let id = inner.next;
        let view = JobView {
            id: id.to_string(),
            state: State::Queued,
            format: work.format(),
            frames_done: 0,
            frames_total: u32::try_from(work.frames_total()).unwrap_or(u32::MAX),
            frames_skipped: 0,
            product_id: None,
            code: None,
            reason: None,
            queued_at: SystemTime::now(),
            marked: Marked::NotAsked,
        };
        inner.jobs.insert(
            id,
            Job {
                work,
                view: view.clone(),
                cancel: Arc::new(AtomicBool::new(false)),
            },
        );
        inner.queue.push_back(id);
        forget_old(&mut inner);
        drop(inner);
        exports.events.publish(view.clone());
        exports.wake.notify_one();
        Ok(view)
    }

    /// A job, by identifier.
    #[must_use]
    pub fn animation_job(&self, id: &str) -> Option<JobView> {
        let id: u64 = id.parse().ok()?;
        lock(&self.shared.animations.inner)
            .jobs
            .get(&id)
            .map(|job| job.view.clone())
    }

    /// Asks a job to stop. `None` when there is no such job.
    #[must_use]
    pub fn animation_cancel(&self, id: &str) -> Option<CancelOutcome> {
        let id: u64 = id.parse().ok()?;
        let exports = &self.shared.animations;
        let mut inner = lock(&exports.inner);
        let state = inner.jobs.get(&id)?.view.state;
        match state {
            State::Queued => {
                inner.queue.retain(|queued| *queued != id);
                let job = inner.jobs.get_mut(&id)?;
                job.view.state = State::Cancelled;
                let view = job.view.clone();
                drop(inner);
                exports.events.publish(view);
                Some(CancelOutcome::Cancelled)
            }
            State::Running => {
                inner.jobs.get(&id)?.cancel.store(true, Ordering::Release);
                Some(CancelOutcome::Requested)
            }
            finished => Some(CancelOutcome::Finished(finished)),
        }
    }

    /// The progress events of the jobs: every change of state and, while a job runs, the frames
    /// done. Lossy and bounded per subscriber.
    #[must_use]
    pub fn animation_events(&self) -> EventBus<JobView> {
        self.shared.animations.events.clone()
    }
}
