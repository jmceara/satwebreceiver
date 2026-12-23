// SPDX-License-Identifier: GPL-3.0-or-later

//! What happens to a decoded DCS file (task 377): the platform filter, the hand-off of the kept
//! messages to a consumer outside the plugin (the search database of the application), the
//! counters and the table of the platforms heard in the last 48 hours.
//!
//! The filter is a file of one platform address per line (`#` starts a comment, blank lines are
//! allowed, case does not matter), reloaded when its modification time changes. The settings
//! (all platforms or only those of the file, and the path) come from the application through a
//! function read at each file, so a saved change applies to the next file. The design of the
//! filter and of the heard table follows the DCS handler of goestools (Pieter Noordhuis,
//! BSD-2-Clause, with the changes of Carl Reinemann); the code is our own.
//!
//! The data path does at most one `stat` of the filter file per second and one read when it
//! changed (the file is limited to [`MAX_FILTER_BYTES`]); the consumer never waits (it is the
//! bounded buffer of the text index, which drops its oldest record when full and counts it).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, SystemTime};

use swr_plugin::Output;

use crate::dcs::{DcsFile, DcsMessage, NotDcs, parse};
use crate::file_reconstruction::HandlerBuilder;
use crate::lrit::{ProductHandler, ProductKind, ReconstructedFile};
use crate::unhandled::{UnhandledHandler, UnhandledReport};
use crate::selection::{Selection, StoredKind};

/// The largest filter file read, in octets.
pub const MAX_FILTER_BYTES: u64 = 1 << 20;
/// The most addresses a filter holds.
pub const MAX_FILTER_ENTRIES: usize = 100_000;
/// How long a platform stays in the heard table without being heard again.
pub const HEARD_WINDOW: Duration = Duration::from_hours(48);
/// The most platforms the heard table holds; the least recently heard go first.
pub const MAX_HEARD: usize = 50_000;
/// The most addresses listed as the most recent ones in the status.
pub const RECENT_PLATFORMS: usize = 10;
/// The shortest interval between two looks at the modification time of the filter file.
const FILTER_CHECK: Duration = Duration::from_secs(1);
/// The most notices waiting to be logged.
const MAX_NOTICES: usize = 16;

/// The settings of the DCS filter, read by the hub at each file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DcsSettings {
    /// Keep the messages of every platform (the file is not used).
    pub all_platforms: bool,
    /// The filter file; `None` or empty: no file. A relative path is resolved by the application
    /// before it gets here.
    pub filter_file: Option<PathBuf>,
}

impl Default for DcsSettings {
    fn default() -> Self {
        Self {
            all_platforms: true,
            filter_file: None,
        }
    }
}

/// Where the hub reads its settings from.
pub type SettingsSource = Arc<dyn Fn() -> DcsSettings + Send + Sync>;
/// The consumer of the kept messages, called with the message and the time it was received. It
/// must not block.
pub type DcsSink = Arc<dyn Fn(&DcsMessage, SystemTime) + Send + Sync>;
/// The clock of the hub (injected by the tests).
pub type Clock = Arc<dyn Fn() -> SystemTime + Send + Sync>;

/// The counters and the heard platforms.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DcsStatus {
    /// Type-130 files handled.
    pub files: u64,
    /// Files that are not of the `DCSH` format (the old format, garbage).
    pub unparsed: u64,
    /// Messages decoded (block CRC correct).
    pub messages: u64,
    /// Blocks of missed messages.
    pub missed: u64,
    /// Messages kept (passed the filter and offered to the consumer).
    pub kept: u64,
    /// Messages dropped by the platform filter.
    pub skipped_by_filter: u64,
    /// Message blocks whose CRC did not match.
    pub crc_errors: u64,
    /// Files whose header or whole-file CRC did not match (their messages are judged one by one).
    pub file_crc_errors: u64,
    /// Blocks of an unknown identifier or too short for their header.
    pub bad_blocks: u64,
    /// Files cut short or with an impossible block length.
    pub truncated_files: u64,
    /// Time of the last file handled.
    pub last_file: Option<SystemTime>,
    /// Platforms heard in the last 48 hours.
    pub platforms_48h: u64,
    /// The most recently heard platforms, newest first (at most [`RECENT_PLATFORMS`]).
    pub recent_platforms: Vec<String>,
    /// Addresses of the filter file in use.
    pub filter_entries: u64,
    /// Lines of the filter file that were not an address.
    pub filter_invalid_lines: u64,
}

#[derive(Default)]
struct FilterState {
    path: Option<PathBuf>,
    modified: Option<SystemTime>,
    length: u64,
    addresses: HashSet<u32>,
    invalid_lines: u64,
    checked: Option<SystemTime>,
}

struct Inner {
    status: DcsStatus,
    filter: FilterState,
    /// Last time each platform was heard.
    heard: HashMap<u32, SystemTime>,
    notices: Vec<String>,
}

/// The state shared by the handler of the DCS files, the application and the monitor.
pub struct DcsHub {
    inner: Mutex<Inner>,
    sink: RwLock<Option<DcsSink>>,
    settings: RwLock<SettingsSource>,
    clock: Clock,
}

impl Default for DcsHub {
    fn default() -> Self {
        Self::new()
    }
}

/// The addresses of a filter file's text, and the number of lines that were not an address (a
/// line is an address when its first word is exactly eight hexadecimal digits).
#[must_use]
pub fn parse_filter(text: &str) -> (HashSet<u32>, u64) {
    let mut addresses = HashSet::new();
    let mut invalid = 0;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        let Some(word) = line.split_whitespace().next() else {
            continue;
        };
        match (word.len() == 8)
            .then(|| u32::from_str_radix(word, 16).ok())
            .flatten()
        {
            Some(address) if addresses.len() < MAX_FILTER_ENTRIES => {
                addresses.insert(address);
            }
            Some(_) => {}
            None => invalid += 1,
        }
    }
    (addresses, invalid)
}

impl DcsHub {
    /// A hub keeping every platform, with no consumer, on the system clock.
    #[must_use]
    pub fn new() -> Self {
        Self::with_clock(Arc::new(SystemTime::now))
    }

    /// A hub on `clock`.
    #[must_use]
    pub fn with_clock(clock: Clock) -> Self {
        Self {
            inner: Mutex::new(Inner {
                status: DcsStatus::default(),
                filter: FilterState::default(),
                heard: HashMap::new(),
                notices: Vec::new(),
            }),
            sink: RwLock::new(None),
            settings: RwLock::new(Arc::new(DcsSettings::default)),
            clock,
        }
    }

    /// Sets the consumer of the kept messages; it replaces the previous one.
    pub fn set_sink(&self, sink: DcsSink) {
        *self.sink.write().unwrap_or_else(PoisonError::into_inner) = Some(sink);
    }

    /// Sets where the settings are read from.
    pub fn set_settings(&self, source: SettingsSource) {
        *self
            .settings
            .write()
            .unwrap_or_else(PoisonError::into_inner) = source;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The counters and the heard platforms now.
    #[must_use]
    pub fn status(&self) -> DcsStatus {
        let now = (self.clock)();
        let mut inner = self.lock();
        refresh(&mut inner, now);
        inner.status.clone()
    }

    /// The lines worth logging since the last call (each episode once), oldest first.
    #[must_use]
    pub fn take_notices(&self) -> Vec<String> {
        std::mem::take(&mut self.lock().notices)
    }

    /// Handles the data field of one type-130 file received at the time of the hub's clock:
    /// decodes it, counts it, applies the filter and offers the kept messages to the consumer.
    pub fn process(&self, data: &[u8]) {
        let now = (self.clock)();
        let settings = (self.settings.read().unwrap_or_else(PoisonError::into_inner))();
        let sink = self
            .sink
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let parsed = parse(data);
        let mut inner = self.lock();
        inner.status.files += 1;
        inner.status.last_file = Some(now);
        let file = match parsed {
            Ok(file) => file,
            Err(NotDcs::TooShort | NotDcs::WrongType) => {
                inner.status.unparsed += 1;
                return;
            }
        };
        if !settings.all_platforms {
            reload_filter(&mut inner, settings.filter_file.as_deref(), now);
        }
        let kept = apply(&mut inner, &file, &settings, now);
        drop(inner);
        if let Some(sink) = sink {
            for message in kept {
                sink(message, now);
            }
        }
    }
}

/// Counts `file`, records the platforms heard and returns the messages the filter keeps.
fn apply<'a>(
    inner: &mut Inner,
    file: &'a DcsFile,
    settings: &DcsSettings,
    now: SystemTime,
) -> Vec<&'a DcsMessage> {
    let s = &mut inner.status;
    s.messages += file.messages.len() as u64;
    s.missed += file.missed.len() as u64;
    s.crc_errors += u64::from(file.stats.crc_errors);
    s.bad_blocks += u64::from(file.stats.unknown_blocks + file.stats.malformed_blocks);
    s.truncated_files += u64::from(file.stats.truncated);
    s.file_crc_errors += u64::from(!file.header_crc_ok || !file.file_crc_ok);
    let mut kept = Vec::with_capacity(file.messages.len());
    for message in &file.messages {
        inner.heard.insert(message.address, now);
        if settings.all_platforms || inner.filter.addresses.contains(&message.address) {
            kept.push(message);
        } else {
            inner.status.skipped_by_filter += 1;
        }
    }
    inner.status.kept += kept.len() as u64;
    if inner.heard.len() > MAX_HEARD {
        prune_heard(&mut inner.heard, now);
    }
    kept
}

/// Drops the platforms not heard for 48 hours and, when still over the bound, the oldest ones.
fn prune_heard(heard: &mut HashMap<u32, SystemTime>, now: SystemTime) {
    heard.retain(|_, at| now.duration_since(*at).is_ok_and(|age| age <= HEARD_WINDOW));
    if heard.len() > MAX_HEARD {
        let mut times: Vec<SystemTime> = heard.values().copied().collect();
        times.sort_unstable();
        let cut = times[heard.len() - MAX_HEARD];
        heard.retain(|_, at| *at >= cut);
    }
}

/// Brings the platforms heard and the filter figures of the status up to `now`.
fn refresh(inner: &mut Inner, now: SystemTime) {
    prune_heard(&mut inner.heard, now);
    let mut recent: Vec<(SystemTime, u32)> = inner.heard.iter().map(|(a, t)| (*t, *a)).collect();
    recent.sort_unstable_by(|a, b| b.cmp(a));
    inner.status.platforms_48h = inner.heard.len() as u64;
    inner.status.recent_platforms = recent
        .into_iter()
        .take(RECENT_PLATFORMS)
        .map(|(_, a)| format!("{a:08X}"))
        .collect();
    inner.status.filter_entries = inner.filter.addresses.len() as u64;
    inner.status.filter_invalid_lines = inner.filter.invalid_lines;
}

fn push_notice(inner: &mut Inner, text: String) {
    if inner.notices.len() < MAX_NOTICES {
        inner.notices.push(text);
    }
}

/// Reads the filter file again when its path or its modification time changed (looked at most once
/// a second). A missing or unreadable file empties the filter, once noted.
fn reload_filter(inner: &mut Inner, path: Option<&Path>, now: SystemTime) {
    let path = path.filter(|p| !p.as_os_str().is_empty());
    let same_path = inner.filter.path.as_deref() == path;
    if same_path
        && inner
            .filter
            .checked
            .is_some_and(|at| now.duration_since(at).is_ok_and(|d| d < FILTER_CHECK))
    {
        return;
    }
    inner.filter.checked = Some(now);
    let Some(path) = path else {
        if inner.filter.path.take().is_some() || inner.filter.modified.take().is_some() {
            inner.filter.addresses.clear();
            inner.filter.invalid_lines = 0;
        }
        return;
    };
    let meta = std::fs::metadata(path);
    let (modified, length) = match &meta {
        Ok(m) => (m.modified().ok(), m.len()),
        Err(_) => (None, 0),
    };
    if same_path
        && meta.is_ok()
        && inner.filter.modified == modified
        && inner.filter.length == length
    {
        return;
    }
    let was_loaded = inner.filter.path.is_some() && inner.filter.modified.is_some();
    inner.filter.path = Some(path.to_owned());
    inner.filter.modified = modified;
    inner.filter.length = length;
    let text = match meta {
        Err(error) => {
            inner.filter.addresses.clear();
            inner.filter.invalid_lines = 0;
            if !same_path || was_loaded {
                push_notice(
                    inner,
                    format!(
                        "the DCS platform filter file {} cannot be read ({error}): no platform is kept until it exists",
                        path.display()
                    ),
                );
            }
            return;
        }
        Ok(m) if m.len() > MAX_FILTER_BYTES => {
            inner.filter.addresses.clear();
            inner.filter.invalid_lines = 0;
            push_notice(
                inner,
                format!(
                    "the DCS platform filter file {} is larger than {MAX_FILTER_BYTES} octets and is not used",
                    path.display()
                ),
            );
            return;
        }
        Ok(_) => std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()),
    };
    match text {
        Ok(text) => {
            let (addresses, invalid) = parse_filter(&text);
            if invalid > 0 {
                push_notice(
                    inner,
                    format!(
                        "the DCS platform filter file {} has {invalid} line(s) that are not an address of eight hexadecimal digits; they are ignored",
                        path.display()
                    ),
                );
            }
            inner.filter.addresses = addresses;
            inner.filter.invalid_lines = invalid;
        }
        Err(error) => {
            inner.filter.addresses.clear();
            inner.filter.invalid_lines = 0;
            push_notice(
                inner,
                format!(
                    "the DCS platform filter file {} cannot be read ({error})",
                    path.display()
                ),
            );
        }
    }
}

/// The handler of the DCS files: the file is delivered as received with the metadata of its
/// headers, exactly as before ([`UnhandledHandler`], kept or dropped by the storage choices), and
/// its data field is decoded and handed to the [`DcsHub`].
pub struct DcsHandler {
    raw: UnhandledHandler,
    hub: Arc<DcsHub>,
    /// Whether the raw file is delivered (the DCS files are stored); otherwise it is only decoded
    /// (task 386).
    deliver_raw: bool,
}

impl DcsHandler {
    /// A handler delivering into `report` and decoding into `hub`.
    #[must_use]
    pub fn new(report: Arc<UnhandledReport>, hub: Arc<DcsHub>) -> Self {
        Self {
            raw: UnhandledHandler::new(ProductKind::Dcs, report),
            hub,
            deliver_raw: true,
        }
    }

    /// The builder to register with `FileReconstructionFactory::with_handler`.
    #[must_use]
    pub fn builder(report: Arc<UnhandledReport>, hub: Arc<DcsHub>) -> HandlerBuilder {
        Arc::new(move || {
            Box::new(Self::new(Arc::clone(&report), Arc::clone(&hub))) as Box<dyn ProductHandler>
        })
    }
}

impl ProductHandler for DcsHandler {
    fn kind(&self) -> ProductKind {
        ProductKind::Dcs
    }

    fn max_outputs(&self) -> usize {
        self.raw.max_outputs()
    }

    fn set_selection(&mut self, selection: Selection) {
        self.deliver_raw = selection.keeps(StoredKind::Dcs);
    }

    fn handle(&mut self, file: &ReconstructedFile, output: &mut Output) -> usize {
        let written = if self.deliver_raw {
            self.raw.handle(file, output)
        } else {
            0
        };
        self.hub.process(file.data_field());
        written
    }

    fn reset(&mut self) {
        self.raw.reset();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dcs::testing::{Spec, dcp_block, file, missed_block};
    use std::sync::atomic::{AtomicU64, Ordering};

    /// A clock the test moves.
    fn clock() -> (Clock, Arc<AtomicU64>) {
        let secs = Arc::new(AtomicU64::new(1_800_000_000));
        let c = Arc::clone(&secs);
        (
            Arc::new(move || {
                SystemTime::UNIX_EPOCH + Duration::from_secs(c.load(Ordering::SeqCst))
            }),
            secs,
        )
    }

    type Taken = Arc<Mutex<Vec<(u32, String)>>>;

    fn hub() -> (DcsHub, Arc<AtomicU64>, Taken) {
        let (c, secs) = clock();
        let hub = DcsHub::with_clock(c);
        let taken: Taken = Arc::default();
        let t = Arc::clone(&taken);
        hub.set_sink(Arc::new(move |m, _| {
            t.lock().unwrap().push((m.address, m.text()));
        }));
        (hub, secs, taken)
    }

    fn two_platforms() -> Vec<u8> {
        file(
            "f",
            &[
                dcp_block(1, &Spec::new(0xAAAA_0001, "one")),
                dcp_block(2, &Spec::new(0xBBBB_0002, "two")),
                missed_block(3, 0xCCCC_0003, &Spec::new(0, "")),
            ],
        )
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("swr-dcs-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_filter_file_ignores_comments_blanks_and_case() {
        let (set, invalid) = parse_filter(
            "# my platforms\n\nce12ab34   # lower case\n  CE99ZZ00\nAA\n0000000123456\nFFFFFFFF trailing words\n",
        );
        assert_eq!(set, HashSet::from([0xCE12_AB34, 0xFFFF_FFFF]));
        assert_eq!(invalid, 3);
        assert_eq!(parse_filter("").0.len(), 0);
        // CRLF line ends.
        assert_eq!(parse_filter("00000001\r\n00000002\r\n").0.len(), 2);
    }

    #[test]
    fn all_platforms_keeps_everything_and_counts() {
        let (hub, _, taken) = hub();
        hub.process(&two_platforms());
        let s = hub.status();
        assert_eq!(
            (s.files, s.messages, s.missed, s.kept, s.skipped_by_filter),
            (1, 2, 1, 2, 0)
        );
        assert_eq!(taken.lock().unwrap().len(), 2);
        assert_eq!(s.platforms_48h, 2);
        assert!(s.last_file.is_some());
    }

    #[test]
    fn the_filter_keeps_only_its_platforms_and_reloads_when_the_file_changes() {
        let dir = temp_dir("filter");
        let path = dir.join("platforms.txt");
        std::fs::write(&path, "# only one\naaaa0001\nnot-an-address\n").unwrap();
        let (hub, secs, taken) = hub();
        let p = path.clone();
        hub.set_settings(Arc::new(move || DcsSettings {
            all_platforms: false,
            filter_file: Some(p.clone()),
        }));
        hub.process(&two_platforms());
        let s = hub.status();
        assert_eq!((s.kept, s.skipped_by_filter), (1, 1));
        assert_eq!((s.filter_entries, s.filter_invalid_lines), (1, 1));
        assert_eq!(
            taken.lock().unwrap().as_slice(),
            [(0xAAAA_0001, "one".to_owned())]
        );
        // Heard means decoded, kept or not.
        assert_eq!(s.platforms_48h, 2);
        let notices = hub.take_notices();
        assert_eq!(notices.len(), 1);
        assert!(notices[0].contains("1 line(s)"));
        assert!(hub.take_notices().is_empty());

        // The file changes (its modification time moves) and the clock moves past the look interval.
        std::fs::write(&path, "bbbb0002\n").unwrap();
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified + Duration::from_secs(5))
            .unwrap();
        secs.fetch_add(5, Ordering::SeqCst);
        taken.lock().unwrap().clear();
        hub.process(&two_platforms());
        assert_eq!(
            taken.lock().unwrap().as_slice(),
            [(0xBBBB_0002, "two".to_owned())]
        );
        assert_eq!(hub.status().filter_entries, 1);
        // No new notice: the new file is clean.
        assert!(hub.take_notices().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_file_is_not_read_again_while_it_is_unchanged() {
        let dir = temp_dir("unchanged");
        let path = dir.join("p.txt");
        std::fs::write(&path, "aaaa0001\n").unwrap();
        let (hub, secs, _) = hub();
        let p = path.clone();
        hub.set_settings(Arc::new(move || DcsSettings {
            all_platforms: false,
            filter_file: Some(p.clone()),
        }));
        hub.process(&two_platforms());
        // Replace the content without moving the modification time or the length: unnoticed,
        // which is the rule (the modification time decides).
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::fs::write(&path, "bbbb0002\n").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(before)
            .unwrap();
        secs.fetch_add(10, Ordering::SeqCst);
        hub.process(&two_platforms());
        assert_eq!(hub.status().kept, 2); // aaaa0001 twice
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_filter_file_keeps_nothing_and_says_so_once() {
        let dir = temp_dir("missing");
        let path = dir.join("absent.txt");
        let (hub, secs, taken) = hub();
        let p = path.clone();
        hub.set_settings(Arc::new(move || DcsSettings {
            all_platforms: false,
            filter_file: Some(p.clone()),
        }));
        hub.process(&two_platforms());
        secs.fetch_add(5, Ordering::SeqCst);
        hub.process(&two_platforms());
        assert!(taken.lock().unwrap().is_empty());
        assert_eq!(hub.status().skipped_by_filter, 4);
        assert_eq!(hub.take_notices().len(), 1);
        // The file appears: it is used at the next look.
        std::fs::write(&path, "aaaa0001\n").unwrap();
        secs.fetch_add(5, Ordering::SeqCst);
        hub.process(&two_platforms());
        assert_eq!(taken.lock().unwrap().len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn without_a_file_and_without_all_platforms_nothing_is_kept() {
        let (hub, _, taken) = hub();
        hub.set_settings(Arc::new(|| DcsSettings {
            all_platforms: false,
            filter_file: None,
        }));
        hub.process(&two_platforms());
        assert!(taken.lock().unwrap().is_empty());
        assert_eq!(hub.status().skipped_by_filter, 2);
    }

    #[test]
    fn the_all_platforms_option_ignores_the_file() {
        let dir = temp_dir("all");
        let path = dir.join("p.txt");
        std::fs::write(&path, "aaaa0001\n").unwrap();
        let (hub, _, taken) = hub();
        hub.set_settings(Arc::new(move || DcsSettings {
            all_platforms: true,
            filter_file: Some(path.clone()),
        }));
        hub.process(&two_platforms());
        assert_eq!(taken.lock().unwrap().len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_platforms_heard_in_48_hours_use_the_injected_clock() {
        let (hub, secs, _) = hub();
        hub.process(&file("a", &[dcp_block(1, &Spec::new(0x0000_0001, "a"))]));
        secs.fetch_add(3600, Ordering::SeqCst);
        hub.process(&file(
            "b",
            &[
                dcp_block(1, &Spec::new(0x0000_0002, "b")),
                dcp_block(2, &Spec::new(0x0000_0003, "c")),
            ],
        ));
        let s = hub.status();
        assert_eq!(s.platforms_48h, 3);
        assert_eq!(s.recent_platforms.len(), 3);
        assert!(s.recent_platforms[..2].contains(&"00000002".to_owned()));
        assert_eq!(s.recent_platforms[2], "00000001");
        // 47 hours after the first one: still heard. 49: gone, the others stay.
        secs.fetch_add(46 * 3600, Ordering::SeqCst);
        assert_eq!(hub.status().platforms_48h, 3);
        secs.fetch_add(2 * 3600, Ordering::SeqCst);
        let s = hub.status();
        assert_eq!(s.platforms_48h, 2);
        assert!(!s.recent_platforms.contains(&"00000001".to_owned()));
        secs.fetch_add(3600, Ordering::SeqCst);
        assert_eq!(hub.status().platforms_48h, 0);
        assert!(hub.status().recent_platforms.is_empty());
    }

    #[test]
    fn the_recent_list_is_bounded() {
        let (hub, secs, _) = hub();
        for i in 0..30_u32 {
            secs.fetch_add(1, Ordering::SeqCst);
            hub.process(&file("a", &[dcp_block(1, &Spec::new(i + 1, "a"))]));
        }
        let s = hub.status();
        assert_eq!(s.platforms_48h, 30);
        assert_eq!(s.recent_platforms.len(), RECENT_PLATFORMS);
        assert_eq!(s.recent_platforms[0], "0000001E");
    }

    #[test]
    fn damage_is_counted_and_never_loses_the_other_messages() {
        let (hub, _, taken) = hub();
        let mut bad = dcp_block(2, &Spec::new(0xDEAD, "bad"));
        let n = bad.len();
        bad[n - 2] ^= 0xff;
        let f = file(
            "d",
            &[
                dcp_block(1, &Spec::new(1, "ok")),
                bad,
                dcp_block(3, &Spec::new(3, "ok too")),
            ],
        );
        hub.process(&f);
        // The old format and garbage.
        hub.process(&[0; 300]);
        hub.process(&[1, 2, 3]);
        hub.process(&f[..f.len() - 30]);
        let s = hub.status();
        assert_eq!(s.files, 4);
        assert_eq!(s.unparsed, 2);
        assert_eq!(s.crc_errors, 1 + 1);
        assert_eq!(s.truncated_files, 1);
        assert_eq!(s.file_crc_errors, 1); // the cut file; the first one was written whole
        assert_eq!(s.kept, 2 + 1);
        assert_eq!(taken.lock().unwrap().len(), 3);
    }

    #[test]
    fn no_consumer_still_counts() {
        let (c, _) = clock();
        let hub = DcsHub::with_clock(c);
        hub.process(&two_platforms());
        assert_eq!(hub.status().kept, 2);
    }

    #[test]
    fn a_status_before_any_file_is_empty() {
        let hub = DcsHub::new();
        let s = hub.status();
        assert_eq!(s, DcsStatus::default());
        assert!(s.last_file.is_none());
    }
}
