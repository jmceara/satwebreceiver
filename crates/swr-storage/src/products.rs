// SPDX-License-Identifier: GPL-3.0-or-later

//! The minimal product store (task 168, `docs/modules/swr-storage.md#product-store`): products
//! received by a pipeline are written to the data directory, each beside its metadata record, by
//! one writer thread behind a bounded queue. The Storage Manager proper (SQLite index, retention)
//! comes with tasks 087, 171 and 088; the records written here let them index what was received
//! before they exist.
//!
//! Rules: a path is built only from validated components and never leaves the products directory;
//! a file is written under a temporary name and published only when complete; an existing file is
//! never overwritten (a second product of the same name gets a numbered name); nothing is deleted.
//! A write that fails is retried, so the queue fills and the producer is refused: the failure
//! becomes backpressure and a counted condition, never a lost product while the store runs.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use swr_core::{
    EventBus, OverflowPolicy, PopTimeoutError, Pushed, Receiver, Sender, StopToken, ThreadHandle,
    ThreadManager, ThreadRole, ThreadSpec, bounded,
};

use crate::error::StorageError;

/// Directory of the products, inside the data directory.
pub const PRODUCTS_DIR: &str = "products";
/// Suffix of the metadata record written beside each product.
pub const RECORD_SUFFIX: &str = ".record";
/// Suffix of a file being written; such a file is never a product.
pub const PARTIAL_SUFFIX: &str = ".part";
/// Directory name used when a product has no satellite profile.
pub const NO_SATELLITE: &str = "unknown-satellite";
/// Longest product name, in bytes (the record name stays within 255).
pub const MAX_NAME_BYTES: usize = 240;
/// Longest plugin, satellite or kind component, in bytes.
pub const MAX_COMPONENT_BYTES: usize = 64;
/// Highest number tried for a product whose name is taken.
pub const MAX_DUPLICATES: u32 = 9_999;
/// Default wait between two attempts to write a product whose write failed.
pub const DEFAULT_RETRY_DELAY: Duration = Duration::from_secs(1);
/// Default byte budget of the queue (ADR-022): two of the largest images (file units of 32 MiB).
pub const DEFAULT_MAX_QUEUED_OCTETS: usize = 64 << 20;

/// How long the writer waits for a product before it checks its stop request again.
const IDLE_POLL: Duration = Duration::from_millis(100);

/// One product to store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredProduct {
    /// Identifier of the plugin that produced it.
    pub plugin: String,
    /// Satellite profile identifier, when the pipeline serves one.
    pub satellite: Option<String>,
    /// Product type (`emwin-text`, `lrit-dcs`, …).
    pub kind: String,
    /// File name of the product.
    pub name: String,
    /// The product's bytes.
    pub bytes: Vec<u8>,
    /// The text of its metadata record.
    pub record: String,
    /// When it was received (the date directory comes from it, in UTC).
    pub received: SystemTime,
}

/// Why a product cannot be stored at all (it is counted and dropped; retrying cannot help).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    /// A path component (plugin, satellite, kind or name) is not a safe file name.
    UnsafeName,
    /// Every numbered name of the product is taken.
    TooManyDuplicates,
}

impl Rejection {
    /// Stable code.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::UnsafeName => "storage.unsafe_product_name",
            Self::TooManyDuplicates => "storage.too_many_duplicates",
        }
    }
}

/// A change of the store worth a log entry. Published on transitions only, never per product.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreEvent {
    /// A write failed; the store keeps trying. `kind` is the system's error kind, never a path.
    Failing {
        /// The error kind, as text.
        kind: String,
    },
    /// A write succeeded after failures.
    Recovered {
        /// Attempts that failed since the store was last healthy.
        failed_attempts: u64,
    },
    /// A product was refused for good.
    Rejected(Rejection),
    /// Products left unwritten when the store stopped while failing.
    Abandoned {
        /// How many.
        products: u64,
    },
}

/// Counters of the store, readable at any time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreStatus {
    /// Products written with their record.
    pub written: u64,
    /// Octets of the products written (records excluded).
    pub bytes: u64,
    /// Products refused for good ([`Rejection`]).
    pub rejected: u64,
    /// Write attempts that failed.
    pub failed_attempts: u64,
    /// The last attempt failed and the store is retrying.
    pub failing: bool,
    /// Products left unwritten at shutdown.
    pub abandoned: u64,
    /// Products the producer was refused because the queue was full, over its byte budget, or
    /// closed.
    pub refused: u64,
    /// Of `refused`, the products refused because the queue would have passed its byte budget.
    pub over_budget: u64,
    /// Products waiting in the queue.
    pub queued: usize,
    /// Capacity of the queue.
    pub capacity: usize,
    /// Octets (product and record) queued or being written.
    pub queued_octets: u64,
    /// Byte budget of the queue.
    pub max_queued_octets: usize,
    /// When the last product was written.
    pub last_written: Option<SystemTime>,
}

/// A hook called before each write attempt (tests: a slow or failing medium).
pub type WriteHook = Arc<dyn Fn(&Path) -> io::Result<()> + Send + Sync>;

/// Options of a store.
#[derive(Clone)]
pub struct StoreOptions {
    /// Products the queue holds.
    pub capacity: usize,
    /// Octets (product and record) the queue holds, the product being written included; a product
    /// that would pass it is refused, unless the queue is empty (ADR-022).
    pub max_queued_octets: usize,
    /// Wait between two attempts of a failing write.
    pub retry_delay: Duration,
    /// Called with the destination before each attempt; an error fails the attempt.
    pub before_write: Option<WriteHook>,
}

impl StoreOptions {
    /// Options with `capacity` and the defaults.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            max_queued_octets: DEFAULT_MAX_QUEUED_OCTETS,
            retry_delay: DEFAULT_RETRY_DELAY,
            before_write: None,
        }
    }
}

#[derive(Default)]
struct Counters {
    written: AtomicU64,
    bytes: AtomicU64,
    rejected: AtomicU64,
    failed_attempts: AtomicU64,
    failing: AtomicBool,
    abandoned: AtomicU64,
    refused: AtomicU64,
    over_budget: AtomicU64,
    /// Octets queued or being written.
    queued_octets: AtomicU64,
    /// Milliseconds since the epoch, 0 when nothing was written.
    last_written_ms: AtomicU64,
}

struct Shared {
    root: Arc<Mutex<PathBuf>>,
    sender: Mutex<Sender<StoredProduct>>,
    counters: Arc<Counters>,
    events: EventBus<StoreEvent>,
    thread: Mutex<Option<ThreadHandle>>,
    max_queued_octets: usize,
}

/// Octets a product holds while it is queued: its bytes and its record.
fn octets(product: &StoredProduct) -> u64 {
    (product.bytes.len() + product.record.len()) as u64
}

/// The product store. Cloning shares it.
#[derive(Clone)]
pub struct ProductStore {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for ProductStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProductStore")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ProductStore {
    /// Starts a store writing under `data_dir/products`, its writer thread created through
    /// `threads`. The directory is created when the first product is written.
    ///
    /// # Errors
    ///
    /// [`StorageError::InvalidCapacity`] for a capacity of 0; [`StorageError::Thread`] when the
    /// system refuses the writer thread.
    pub fn start(
        data_dir: &Path,
        options: StoreOptions,
        threads: &ThreadManager,
    ) -> Result<Self, StorageError> {
        Self::start_at(data_dir.join(PRODUCTS_DIR), options, threads)
    }

    /// Starts a store writing under `root` (the products directory resolved from the
    /// configuration, `storage.productsDir`). Every path of a product stays inside it
    /// ([`relative_directory`]). The directory is created when the first product is written.
    ///
    /// # Errors
    ///
    /// As [`ProductStore::start`].
    pub fn start_at(
        root: PathBuf,
        options: StoreOptions,
        threads: &ThreadManager,
    ) -> Result<Self, StorageError> {
        let (sender, receiver) = bounded(options.capacity, OverflowPolicy::Reject)
            .map_err(|_| StorageError::InvalidCapacity)?;
        let root = Arc::new(Mutex::new(root));
        let counters = Arc::new(Counters::default());
        let events = EventBus::new();
        let mut writer = Writer {
            root: Arc::clone(&root),
            receiver,
            counters: Arc::clone(&counters),
            events: events.clone(),
            retry_delay: options.retry_delay,
            before_write: options.before_write,
            sequence: 0,
        };
        let thread = threads
            .spawn(
                ThreadSpec::new("swr-products", ThreadRole::Storage),
                move |stop| {
                    writer.run(stop);
                    Ok(())
                },
            )
            .map_err(|e| StorageError::Thread(e.to_string()))?;
        Ok(Self {
            shared: Arc::new(Shared {
                root,
                sender: Mutex::new(sender),
                counters,
                events,
                thread: Mutex::new(Some(thread)),
                max_queued_octets: options.max_queued_octets,
            }),
        })
    }

    /// The products directory.
    #[must_use]
    pub fn directory(&self) -> PathBuf {
        lock(&self.shared.root).clone()
    }

    /// Makes `directory` the products directory of the products offered from now on. Nothing is
    /// moved: what was written stays where it is. Refused (`false`) while products are queued or
    /// being written, so that no product is written to a directory other than the one in force
    /// when it was offered; the caller tries again later. The caller also makes sure no producer
    /// is offering products meanwhile.
    #[must_use = "tells whether the directory changed"]
    pub fn set_directory(&self, directory: PathBuf) -> bool {
        if self.shared.counters.queued_octets.load(Ordering::Relaxed) > 0 {
            return false;
        }
        *lock(&self.shared.root) = directory;
        true
    }

    /// The bus of the store's events (the log subscribes).
    #[must_use]
    pub fn events(&self) -> EventBus<StoreEvent> {
        self.shared.events.clone()
    }

    /// Offers a product; never blocks and never touches the disk.
    ///
    /// # Errors
    ///
    /// The product, handed back, when the queue is full (the writer is slow or failing) or the
    /// store is stopped.
    #[allow(
        clippy::result_large_err,
        reason = "the product is handed back by value: a refusal allocates nothing"
    )]
    pub fn offer(&self, product: StoredProduct) -> Result<(), StoredProduct> {
        let c = &self.shared.counters;
        let size = octets(&product);
        // Under the sender's lock: two offers never pass the budget together; the writer only
        // lowers the count.
        let mut sender = lock(&self.shared.sender);
        let queued = c.queued_octets.load(Ordering::Relaxed);
        let budget = self.shared.max_queued_octets as u64;
        if queued > 0 && queued.saturating_add(size) > budget {
            c.refused.fetch_add(1, Ordering::Relaxed);
            c.over_budget.fetch_add(1, Ordering::Relaxed);
            return Err(product);
        }
        match sender.push(product) {
            Pushed::Rejected(product) | Pushed::Closed(product) => {
                c.refused.fetch_add(1, Ordering::Relaxed);
                Err(product)
            }
            _ => {
                c.queued_octets.fetch_add(size, Ordering::Relaxed);
                Ok(())
            }
        }
    }

    /// The counters.
    #[must_use]
    pub fn status(&self) -> StoreStatus {
        let c = &self.shared.counters;
        let queue = lock(&self.shared.sender).stats();
        let last = c.last_written_ms.load(Ordering::Relaxed);
        StoreStatus {
            written: c.written.load(Ordering::Relaxed),
            bytes: c.bytes.load(Ordering::Relaxed),
            rejected: c.rejected.load(Ordering::Relaxed),
            failed_attempts: c.failed_attempts.load(Ordering::Relaxed),
            failing: c.failing.load(Ordering::Relaxed),
            abandoned: c.abandoned.load(Ordering::Relaxed),
            refused: c.refused.load(Ordering::Relaxed),
            over_budget: c.over_budget.load(Ordering::Relaxed),
            queued: queue.len,
            capacity: queue.capacity,
            queued_octets: c.queued_octets.load(Ordering::Relaxed),
            max_queued_octets: self.shared.max_queued_octets,
            last_written: (last > 0).then(|| UNIX_EPOCH + Duration::from_millis(last)),
        }
    }

    /// Stops the store: no product is accepted any more, the queued ones are written, and the
    /// writer ends, within `deadline`. Products still unwritten because the medium fails are
    /// counted as abandoned. Returns whether the writer ended in time.
    #[must_use = "tells whether the writer ended in time"]
    pub fn shutdown(&self, deadline: Duration) -> bool {
        lock(&self.shared.sender).close();
        let Some(thread) = lock(&self.shared.thread).take() else {
            return true;
        };
        if thread.join_timeout(deadline).is_some() {
            return true;
        }
        thread.stop();
        thread.join_timeout(Duration::from_secs(1)).is_some()
    }
}

/// Whether `text` is a safe single path component: letters, digits, `.`, `_`, `-`, starting with
/// a letter or a digit, not ending with a dot, at most `max` bytes, and not a reserved device
/// name of Windows.
#[must_use]
pub fn is_safe_component(text: &str, max: usize) -> bool {
    let bytes = text.as_bytes();
    if bytes.is_empty() || bytes.len() > max {
        return false;
    }
    if !bytes[0].is_ascii_alphanumeric() || bytes[bytes.len() - 1] == b'.' {
        return false;
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return false;
    }
    let stem = text.split('.').next().unwrap_or("").to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    !device
}

/// Whether `name` is a safe product name: a safe component that cannot be taken for a record or
/// a partial file.
#[must_use]
pub fn is_safe_product_name(name: &str) -> bool {
    is_safe_component(name, MAX_NAME_BYTES)
        && !name.ends_with(RECORD_SUFFIX)
        && !name.ends_with(PARTIAL_SUFFIX)
}

/// The civil date (UTC) of `time`, `YYYY-MM-DD`; the epoch for a time before it.
#[must_use]
pub fn utc_date(time: SystemTime) -> String {
    let seconds = time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let days = i64::try_from(seconds / 86_400).unwrap_or(0);
    // Days to civil date (proleptic Gregorian calendar), era of 400 years.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// `time` as an RFC 3339 time stamp in UTC, to the second (`2026-11-13T12:00:00Z`).
#[must_use]
pub fn utc_timestamp(time: SystemTime) -> String {
    let seconds = time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) % 86_400;
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        utc_date(time),
        seconds / 3_600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// The directory of a product, relative to the products directory:
/// `<plugin>/<satellite>/<date>/<kind>`.
///
/// # Errors
///
/// [`Rejection::UnsafeName`] when a component is not safe.
pub fn relative_directory(product: &StoredProduct) -> Result<PathBuf, Rejection> {
    let satellite = product.satellite.as_deref().unwrap_or(NO_SATELLITE);
    let safe = is_safe_component(&product.plugin, MAX_COMPONENT_BYTES)
        && is_safe_component(satellite, MAX_COMPONENT_BYTES)
        && is_safe_component(&product.kind, MAX_COMPONENT_BYTES)
        && is_safe_product_name(&product.name);
    if !safe {
        return Err(Rejection::UnsafeName);
    }
    Ok([
        product.plugin.as_str(),
        satellite,
        utc_date(product.received).as_str(),
        product.kind.as_str(),
    ]
    .iter()
    .collect())
}

/// The `n`-th name of a product: the name itself, then `<stem>~<n><.extension>`.
fn numbered(name: &str, n: u32) -> String {
    if n == 0 {
        return name.to_owned();
    }
    match name.rfind('.') {
        Some(dot) if dot > 0 => format!("{}~{n}{}", &name[..dot], &name[dot..]),
        _ => format!("{name}~{n}"),
    }
}

enum WriteError {
    Rejected(Rejection),
    Io(io::Error),
}

impl From<io::Error> for WriteError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

struct Writer {
    root: Arc<Mutex<PathBuf>>,
    receiver: Receiver<StoredProduct>,
    counters: Arc<Counters>,
    events: EventBus<StoreEvent>,
    retry_delay: Duration,
    before_write: Option<WriteHook>,
    /// Number of the next temporary file.
    sequence: u64,
}

impl Writer {
    fn run(&mut self, stop: &StopToken) {
        loop {
            match self.receiver.pop_timeout(IDLE_POLL) {
                Ok(received) => {
                    self.store(&received.item, stop);
                    self.release(&received.item);
                }
                Err(PopTimeoutError::Closed) => return,
                Err(PopTimeoutError::Timeout) => {
                    if stop.is_stopped() {
                        return;
                    }
                }
            }
        }
    }

    /// Writes one product, retrying while the medium fails. Gives up only when the store is
    /// stopping: the product and everything still queued are then counted as abandoned.
    fn store(&mut self, product: &StoredProduct, stop: &StopToken) {
        let mut failed: u64 = 0;
        loop {
            match self.write(product) {
                Ok(()) => {
                    let c = &self.counters;
                    c.written.fetch_add(1, Ordering::Relaxed);
                    c.bytes
                        .fetch_add(product.bytes.len() as u64, Ordering::Relaxed);
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(1, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
                    c.last_written_ms.store(now.max(1), Ordering::Relaxed);
                    if c.failing.swap(false, Ordering::Relaxed) {
                        self.events.publish(StoreEvent::Recovered {
                            failed_attempts: failed,
                        });
                    }
                    return;
                }
                Err(WriteError::Rejected(rejection)) => {
                    self.counters.rejected.fetch_add(1, Ordering::Relaxed);
                    self.events.publish(StoreEvent::Rejected(rejection));
                    return;
                }
                Err(WriteError::Io(error)) => {
                    failed += 1;
                    self.counters
                        .failed_attempts
                        .fetch_add(1, Ordering::Relaxed);
                    if !self.counters.failing.swap(true, Ordering::Relaxed) {
                        self.events.publish(StoreEvent::Failing {
                            kind: error.kind().to_string(),
                        });
                    }
                    if stop.is_stopped() || self.receiver.is_closed() {
                        self.abandon(1);
                        return;
                    }
                    self.pause(stop);
                }
            }
        }
    }

    /// The octets of a product the writer is done with leave the byte budget.
    fn release(&self, product: &StoredProduct) {
        self.counters
            .queued_octets
            .fetch_sub(octets(product), Ordering::Relaxed);
    }

    /// Counts `first` products plus everything still queued as abandoned.
    fn abandon(&mut self, first: u64) {
        let mut products = first;
        while let Ok(received) = self.receiver.try_pop() {
            self.release(&received.item);
            products += 1;
        }
        self.counters
            .abandoned
            .fetch_add(products, Ordering::Relaxed);
        self.events.publish(StoreEvent::Abandoned { products });
    }

    /// Waits the retry delay, in short steps so that a stop is seen.
    fn pause(&self, stop: &StopToken) {
        let slice = Duration::from_millis(20);
        let mut waited = Duration::ZERO;
        while waited < self.retry_delay && !stop.is_stopped() && !self.receiver.is_closed() {
            let nap = slice.min(self.retry_delay.saturating_sub(waited));
            std::thread::sleep(nap);
            waited += nap;
        }
    }

    fn temporary(&mut self, directory: &Path, name: &str) -> PathBuf {
        self.sequence += 1;
        // A leading dot: never a product name (a safe name starts with a letter or a digit).
        directory.join(format!(
            ".{name}.{}-{}{PARTIAL_SUFFIX}",
            std::process::id(),
            self.sequence
        ))
    }

    fn write(&mut self, product: &StoredProduct) -> Result<(), WriteError> {
        let relative = relative_directory(product).map_err(WriteError::Rejected)?;
        let directory = lock(&self.root).join(relative);
        if let Some(hook) = &self.before_write {
            hook(&directory)?;
        }
        fs::create_dir_all(&directory)?;
        // The first numbered name with neither a product nor a record.
        let name = (0..=MAX_DUPLICATES)
            .map(|n| numbered(&product.name, n))
            .find(|name| {
                !directory.join(name).exists()
                    && !directory.join(format!("{name}{RECORD_SUFFIX}")).exists()
            })
            .ok_or(WriteError::Rejected(Rejection::TooManyDuplicates))?;
        let record_name = format!("{name}{RECORD_SUFFIX}");
        let product_part = self.temporary(&directory, &name);
        let record_part = self.temporary(&directory, &record_name);
        let result = write_file(&product_part, &product.bytes)
            .and_then(|()| write_file(&record_part, product.record.as_bytes()))
            .and_then(|()| publish(&product_part, &directory.join(&name)))
            .and_then(|()| publish(&record_part, &directory.join(&record_name)));
        if result.is_err() {
            // Only this attempt's own partial files; a published file is never removed.
            let _ = fs::remove_file(&product_part);
            let _ = fs::remove_file(&record_part);
        }
        result.map_err(WriteError::Io)
    }
}

fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Gives the complete file `partial` its final name without ever replacing an existing file: a
/// hard link fails when the name exists; where the file system has no hard links, the name is
/// checked and the file renamed (the writer is the only one that creates files here).
fn publish(partial: &Path, target: &Path) -> io::Result<()> {
    match fs::hard_link(partial, target) {
        Ok(()) => {
            let _ = fs::remove_file(partial);
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(error),
        Err(_) => {
            if target.exists() {
                return Err(io::Error::from(io::ErrorKind::AlreadyExists));
            }
            fs::rename(partial, target)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_civil_utc_dates() {
        let at = |seconds: u64| utc_date(UNIX_EPOCH + Duration::from_secs(seconds));
        assert_eq!(at(0), "1970-01-01");
        assert_eq!(at(951_782_400), "2000-02-29");
        assert_eq!(at(1_794_614_399), "2026-11-13");
        assert_eq!(at(1_794_614_400), "2026-11-14");
        assert_eq!(at(4_102_444_800), "2100-01-01");
        assert_eq!(
            utc_timestamp(UNIX_EPOCH + Duration::from_secs(1_794_571_200 + 3_723)),
            "2026-11-13T13:02:03Z"
        );
    }

    #[test]
    fn only_plain_file_names_are_safe() {
        for good in [
            "a",
            "A_FNUS55.TXT",
            "pH-26315233952-A.lrit",
            "x-1_2.b.c",
            "0",
        ] {
            assert!(is_safe_product_name(good), "{good}");
        }
        for bad in [
            "", ".", "..", ".hidden", "a/b", "a\\b", "c:x", "a b", "a\n", "x.", "é", "NUL",
            "nul.txt", "COM1", "lpt9.bin", "a.record", "a.part", "-x", "_x", "a\0",
        ] {
            assert!(!is_safe_product_name(bad), "{bad:?}");
        }
        assert!(is_safe_product_name(&"a".repeat(MAX_NAME_BYTES)));
        assert!(!is_safe_product_name(&"a".repeat(MAX_NAME_BYTES + 1)));
        // Not device names.
        assert!(is_safe_product_name("COM10") && is_safe_product_name("CONSOLE"));
    }

    #[test]
    fn a_taken_name_is_numbered_before_its_extension() {
        assert_eq!(numbered("a.TXT", 0), "a.TXT");
        assert_eq!(numbered("a.b.TXT", 2), "a.b~2.TXT");
        assert_eq!(numbered("plain", 3), "plain~3");
    }
}
