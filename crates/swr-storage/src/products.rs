// SPDX-License-Identifier: GPL-3.0-or-later

//! The product store (tasks 168 and 087, `docs/modules/swr-storage.md#product-store`): products
//! received by a pipeline are written into the documented layout ([`crate::layout`]), each beside
//! its metadata record and with one reference in the database ([`crate::files`]), by one writer
//! thread behind a bounded queue and a disk-space guard ([`crate::guard`]).
//!
//! Rules: a path is built only from sanitized components and never leaves the products directory;
//! a file is written to the temporary area, synchronized, and published under its final name only
//! when complete, then made read-only; an existing file is never overwritten (the same content is
//! an idempotent no-op, other content takes a numbered name); nothing is deleted. The reference
//! comes after the file: a file without one is recovered by re-indexing, a reference never exists
//! without its file. A write that fails is retried, so the queue fills and the producer is
//! refused: the failure becomes backpressure and a counted condition, never a lost product while
//! the store runs. A product refused by the space guard is the one deliberate loss: it is counted
//! and reported, reception continues, and nothing is deleted to make room.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use swr_core::{
    EventBus, OverflowPolicy, PopTimeoutError, Pushed, Receiver, Sender, StandardState,
    StateReason, StopToken, ThreadHandle, ThreadManager, ThreadRole, ThreadSpec, bounded,
};

use crate::db::Database;
use crate::error::StorageError;
use crate::files::{self, FileReference};
use crate::guard::{DEFAULT_CHECK_INTERVAL, FreeSpace, SpaceGuard, SpaceLevel, SpaceShared};
use crate::layout::{
    Area, LAYOUT_VERSION, TMP_DIR, civil, numbered, portable_path, product_directory,
    sanitize_component, sanitize_name,
};
pub use crate::layout::{
    MAX_COMPONENT_BYTES, MAX_NAME_BYTES, NO_SATELLITE, PARTIAL_SUFFIX, PRODUCTS_DIR, RECORD_SUFFIX,
    utc_date, utc_timestamp,
};

/// Highest number tried for a product whose name is taken.
pub const MAX_DUPLICATES: u32 = 9_999;
/// Default wait between two attempts to write a product whose write failed.
pub const DEFAULT_RETRY_DELAY: Duration = Duration::from_secs(1);
/// Default byte budget of the queue (ADR-022): two of the largest images (file units of 32 MiB).
pub const DEFAULT_MAX_QUEUED_OCTETS: usize = 64 << 20;
/// State reason: the free space is near the minimum.
pub const CODE_LOW_SPACE: &str = "storage.low_space";
/// State reason: writes fail and are retried.
pub const CODE_WRITE_FAILING: &str = "storage.write_failing";
/// State reason: files are written but their database reference is not.
pub const CODE_REFERENCE_FAILING: &str = "storage.reference_failing";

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
    /// File name of the product, as the plugin gave it: it is sanitized before it is used.
    pub name: String,
    /// The product's bytes.
    pub bytes: Vec<u8>,
    /// The text of its metadata record.
    pub record: String,
    /// When it was received.
    pub received: SystemTime,
    /// The time the product carries (an image's observation time), in UTC. The date directory
    /// comes from it; without one the reception date is used and the reference says so.
    pub product_time: Option<SystemTime>,
    /// The reception (pipeline instance) that received it, when known.
    pub reception: Option<String>,
}

/// Why a product cannot be stored (it is counted and dropped; retrying cannot help).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    /// Every numbered name of the product is taken.
    TooManyDuplicates,
    /// The free space would fall below the minimum.
    InsufficientSpace,
}

impl Rejection {
    /// Stable code.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::TooManyDuplicates => "storage.too_many_duplicates",
            Self::InsufficientSpace => "storage.insufficient_space",
        }
    }
}

/// A change of the store worth a log entry. Published on transitions and rare conditions only,
/// never per product.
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
    /// A product found its name taken by a file with other content and was stored under a
    /// numbered name.
    NameTaken {
        /// The number added to the name.
        number: u32,
    },
    /// The free space is within twice the minimum.
    SpaceLow {
        /// Octets free.
        free: u64,
        /// The minimum.
        minimum: u64,
    },
    /// The free space is below the minimum: new products are not stored.
    SpaceExhausted {
        /// Octets free.
        free: u64,
        /// The minimum.
        minimum: u64,
    },
    /// The free space is back above the warning band.
    SpaceRestored,
    /// A file was written but the database did not take its reference.
    ReferenceFailing {
        /// The database error code.
        code: &'static str,
    },
    /// References are being recorded again.
    ReferenceRecovered {
        /// Files written meanwhile without a reference.
        unreferenced: u64,
    },
}

/// A product that was stored: published on [`ProductStore::stored_events`] for the image index
/// and the reception history (tasks 088 and 170). Never published for an idempotent duplicate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProductStored {
    /// The reference of the file.
    pub file: FileReference,
    /// The identifier of the reference.
    pub id: String,
    /// Whether the database holds the reference (otherwise re-indexing will find the file).
    pub referenced: bool,
    /// When the product reached the store (its reception time).
    pub received: SystemTime,
}

/// Counters of the store, readable at any time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreStatus {
    /// Products written with their record.
    pub written: u64,
    /// Octets of the products written (records excluded).
    pub bytes: u64,
    /// Products refused for good ([`Rejection::TooManyDuplicates`]).
    pub rejected: u64,
    /// Products that arrived again with the same name and content: nothing was written.
    pub duplicates: u64,
    /// Products stored under a numbered name because another file had their name.
    pub renamed: u64,
    /// Products not stored because the space guard refused them.
    pub not_stored: u64,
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
    /// Files whose reference the database took.
    pub referenced: u64,
    /// Files written whose reference the database did not take.
    pub unreferenced: u64,
    /// The last reference failed.
    pub reference_failing: bool,
    /// Orphan temporary files removed when the store started.
    pub orphans_removed: u64,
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
    /// Free space of the volume of the products at the last measurement, adjusted by what was
    /// written since.
    pub free_bytes: Option<u64>,
    /// The minimum free space (0: the guard is off).
    pub min_free_bytes: u64,
    /// Where the free space stands against the minimum.
    pub space: SpaceLevel,
}

/// A hook called before each write attempt (tests: a slow or failing medium).
pub type WriteHook = Arc<dyn Fn(&Path) -> io::Result<()> + Send + Sync>;

/// The steps of writing one product, in order (tests interrupt the write between them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The product and its record are written to the temporary area and synchronized.
    Temporary,
    /// The product is given its final name.
    Product,
    /// The record is given its final name.
    Record,
}

/// A hook called before each step of a write; an error interrupts the attempt there.
pub type StepHook = Arc<dyn Fn(Step) -> io::Result<()> + Send + Sync>;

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
    /// Called before each step of an attempt; an error interrupts it there.
    pub before_step: Option<StepHook>,
    /// The data root, whose `tmp/` holds the writes in flight. Without it the temporary area is
    /// `tmp/` beside the products directory.
    pub data_dir: Option<PathBuf>,
    /// The database that takes a reference for each file. Without it nothing is referenced.
    pub database: Option<Database>,
    /// Free space of a volume, for the guard. Without it the guard never measures.
    pub free_space: Option<FreeSpace>,
    /// The minimum free space, in octets; 0 turns the guard off.
    pub min_free_bytes: u64,
    /// Interval between two measurements of the free space.
    pub space_check_interval: Duration,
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
            before_step: None,
            data_dir: None,
            database: None,
            free_space: None,
            min_free_bytes: 0,
            space_check_interval: DEFAULT_CHECK_INTERVAL,
        }
    }
}

#[derive(Default)]
struct Counters {
    written: AtomicU64,
    bytes: AtomicU64,
    rejected: AtomicU64,
    duplicates: AtomicU64,
    renamed: AtomicU64,
    not_stored: AtomicU64,
    failed_attempts: AtomicU64,
    failing: AtomicBool,
    abandoned: AtomicU64,
    refused: AtomicU64,
    over_budget: AtomicU64,
    referenced: AtomicU64,
    unreferenced: AtomicU64,
    reference_failing: AtomicBool,
    orphans_removed: AtomicU64,
    /// Octets queued or being written.
    queued_octets: AtomicU64,
    /// Milliseconds since the epoch, 0 when nothing was written.
    last_written_ms: AtomicU64,
    stopped: AtomicBool,
}

struct Shared {
    root: Arc<Mutex<PathBuf>>,
    sender: Mutex<Sender<StoredProduct>>,
    counters: Arc<Counters>,
    space: Arc<SpaceShared>,
    events: EventBus<StoreEvent>,
    stored: EventBus<ProductStored>,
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

/// The temporary area of a store: `<data root>/tmp`, or `tmp` beside the products directory when
/// the data root is not known.
fn temp_dir(root: &Path, data_dir: Option<&Path>) -> PathBuf {
    data_dir.map_or_else(
        || root.parent().unwrap_or(root).join(TMP_DIR),
        |data| data.join(TMP_DIR),
    )
}

/// `path` itself when it exists, otherwise its nearest existing parent (the volume a directory
/// that is yet to be created will be on).
fn existing_ancestor(path: &Path) -> PathBuf {
    path.ancestors()
        .find(|ancestor| !ancestor.as_os_str().is_empty() && ancestor.exists())
        .unwrap_or(path)
        .to_path_buf()
}

/// Removes the files of `temp` that a write in flight left behind: every `*.part`. Safe only when
/// no writer is running (startup, or the recovery routine of task 158). Never touches another
/// file and never leaves `temp`. Returns how many were removed.
#[must_use]
pub fn remove_orphans(temp: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(temp) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let is_part = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(PARTIAL_SUFFIX));
        let is_file = entry.file_type().is_ok_and(|t| t.is_file());
        if is_part && is_file && fs::remove_file(&path).is_ok() {
            removed += 1;
        }
    }
    removed
}

impl ProductStore {
    /// Starts a store writing under `data_dir/products`, its writer thread created through
    /// `threads`, with `data_dir` as the data root of its options. The directory is created when
    /// the first product is written.
    ///
    /// # Errors
    ///
    /// [`StorageError::InvalidCapacity`] for a capacity of 0; [`StorageError::Thread`] when the
    /// system refuses the writer thread.
    pub fn start(
        data_dir: &Path,
        mut options: StoreOptions,
        threads: &ThreadManager,
    ) -> Result<Self, StorageError> {
        options
            .data_dir
            .get_or_insert_with(|| data_dir.to_path_buf());
        Self::start_at(data_dir.join(PRODUCTS_DIR), options, threads)
    }

    /// Starts a store writing under `root` (the products directory resolved from the
    /// configuration, `storage.productsDir`). Every path of a product stays inside it
    /// ([`place`]). The directory is created when the first product is written. The orphan
    /// temporary files of an earlier run are removed first.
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
        let counters = Arc::new(Counters::default());
        counters.orphans_removed.store(
            remove_orphans(&temp_dir(&root, options.data_dir.as_deref())),
            Ordering::Relaxed,
        );
        let root = Arc::new(Mutex::new(root));
        let events = EventBus::new();
        let stored = EventBus::new();
        let space = Arc::new(SpaceShared::new(options.min_free_bytes));
        let mut writer = Writer {
            root: Arc::clone(&root),
            receiver,
            counters: Arc::clone(&counters),
            events: events.clone(),
            stored: stored.clone(),
            retry_delay: options.retry_delay,
            before_write: options.before_write,
            before_step: options.before_step,
            data_dir: options.data_dir,
            database: options.database,
            guard: SpaceGuard::new(
                Arc::clone(&space),
                options.free_space,
                options.space_check_interval,
            ),
            level: SpaceLevel::Unknown,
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
                space,
                events,
                stored,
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

    /// Sets the minimum free space, in octets (0 turns the guard off). It applies to the next
    /// product and the next measurement.
    pub fn set_min_free_bytes(&self, bytes: u64) {
        self.shared.space.set_min_free(bytes);
    }

    /// The bus of the store's events (the log subscribes).
    #[must_use]
    pub fn events(&self) -> EventBus<StoreEvent> {
        self.shared.events.clone()
    }

    /// The bus of the `product stored` events (the image index and the reception history
    /// subscribe, tasks 088 and 170).
    #[must_use]
    pub fn stored_events(&self) -> EventBus<ProductStored> {
        self.shared.stored.clone()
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
            duplicates: c.duplicates.load(Ordering::Relaxed),
            renamed: c.renamed.load(Ordering::Relaxed),
            not_stored: c.not_stored.load(Ordering::Relaxed),
            failed_attempts: c.failed_attempts.load(Ordering::Relaxed),
            failing: c.failing.load(Ordering::Relaxed),
            abandoned: c.abandoned.load(Ordering::Relaxed),
            refused: c.refused.load(Ordering::Relaxed),
            over_budget: c.over_budget.load(Ordering::Relaxed),
            referenced: c.referenced.load(Ordering::Relaxed),
            unreferenced: c.unreferenced.load(Ordering::Relaxed),
            reference_failing: c.reference_failing.load(Ordering::Relaxed),
            orphans_removed: c.orphans_removed.load(Ordering::Relaxed),
            queued: queue.len,
            capacity: queue.capacity,
            queued_octets: c.queued_octets.load(Ordering::Relaxed),
            max_queued_octets: self.shared.max_queued_octets,
            last_written: (last > 0).then(|| UNIX_EPOCH + Duration::from_millis(last)),
            free_bytes: self.shared.space.free(),
            min_free_bytes: self.shared.space.min_free(),
            space: self.shared.space.level(),
        }
    }

    /// The standard state of the store: `Error` below the minimum free space (new products are
    /// refused), `Warning` near it, while writes or references fail, `Stopped` after shutdown,
    /// otherwise `Running`.
    #[must_use]
    pub fn state(&self) -> StandardState {
        let status = self.status();
        if self.shared.counters.stopped.load(Ordering::Relaxed) {
            StandardState::Stopped
        } else if status.space == SpaceLevel::Exhausted {
            StandardState::Error(StateReason::new(
                Rejection::InsufficientSpace.code(),
                "The free space is below the minimum: new products are not stored.",
            ))
        } else if status.failing {
            StandardState::Warning(StateReason::new(
                CODE_WRITE_FAILING,
                "Products cannot be written; the store keeps trying and the pipeline is held.",
            ))
        } else if status.reference_failing {
            StandardState::Warning(StateReason::new(
                CODE_REFERENCE_FAILING,
                "Files are stored but the database did not take their references.",
            ))
        } else if status.space == SpaceLevel::Low {
            StandardState::Warning(StateReason::new(
                CODE_LOW_SPACE,
                "The free space is near the minimum.",
            ))
        } else {
            StandardState::Running
        }
    }

    /// Stops the store: no product is accepted any more, the queued ones are written, and the
    /// writer ends, within `deadline`. Products still unwritten because the medium fails are
    /// counted as abandoned. Returns whether the writer ended in time.
    #[must_use = "tells whether the writer ended in time"]
    pub fn shutdown(&self, deadline: Duration) -> bool {
        lock(&self.shared.sender).close();
        let ended = match lock(&self.shared.thread).take() {
            None => true,
            Some(thread) => {
                if thread.join_timeout(deadline).is_some() {
                    true
                } else {
                    thread.stop();
                    thread.join_timeout(Duration::from_secs(1)).is_some()
                }
            }
        };
        self.shared.counters.stopped.store(true, Ordering::Relaxed);
        ended
    }
}

/// Where a product goes: every component sanitized, the date chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    /// Directory inside the products directory: `<satellite>/<YYYY>/<MM>/<DD>/<product type>`.
    pub directory: PathBuf,
    /// The sanitized file name.
    pub name: String,
    /// The sanitized satellite directory name.
    pub satellite: String,
    /// The sanitized plugin name.
    pub plugin: String,
    /// The sanitized product type.
    pub kind: String,
    /// The time the date directory comes from.
    pub time: SystemTime,
    /// Whether `time` is the reception time because the product carries none.
    pub time_from_reception: bool,
}

/// The place of a product in the layout. Every name goes through the sanitizers, so the result is
/// always a path inside the products directory.
#[must_use]
pub fn place(product: &StoredProduct) -> Placement {
    let satellite = sanitize_component(
        product.satellite.as_deref().unwrap_or(NO_SATELLITE),
        MAX_COMPONENT_BYTES,
    );
    let kind = sanitize_component(&product.kind, MAX_COMPONENT_BYTES);
    let plugin = sanitize_component(&product.plugin, MAX_COMPONENT_BYTES);
    let time = product.product_time.unwrap_or(product.received);
    Placement {
        directory: product_directory(&satellite, civil(time), &kind),
        name: sanitize_name(&product.name),
        satellite,
        plugin,
        kind,
        time,
        time_from_reception: product.product_time.is_none(),
    }
}

enum WriteError {
    Rejected(Rejection),
    Io(io::Error),
    /// The product was published and a later step failed: the product is complete and in place,
    /// and the next attempt finds it there.
    AfterProduct {
        error: io::Error,
        name: String,
        number: u32,
    },
}

impl From<io::Error> for WriteError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// What one attempt to write a product ended with.
enum Written {
    /// The file was written under `name`; `number` is the one added to a taken name (0: none).
    Stored { name: String, number: u32 },
    /// A file of that name and content was already there: nothing was written.
    Duplicate { name: String },
}

struct Writer {
    root: Arc<Mutex<PathBuf>>,
    receiver: Receiver<StoredProduct>,
    counters: Arc<Counters>,
    events: EventBus<StoreEvent>,
    stored: EventBus<ProductStored>,
    retry_delay: Duration,
    before_write: Option<WriteHook>,
    before_step: Option<StepHook>,
    data_dir: Option<PathBuf>,
    database: Option<Database>,
    guard: SpaceGuard,
    /// The level of the last event published, so that only a change is announced.
    level: SpaceLevel,
    /// Number of the next temporary file.
    sequence: u64,
}

impl Writer {
    fn run(&mut self, stop: &StopToken) {
        self.watch_space();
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
                    self.watch_space();
                }
            }
        }
    }

    /// Measures the free space when it is due and announces a change of level.
    fn watch_space(&mut self) -> SpaceLevel {
        // The products directory is created with the first product: until then the volume is
        // the one of its nearest existing parent.
        let root = existing_ancestor(&lock(&self.root));
        let level = self.guard.refresh(&root, Instant::now());
        if level != self.level {
            let (free, minimum) = (self.guard.free().unwrap_or(0), self.guard.min_free());
            match level {
                SpaceLevel::Low => self.events.publish(StoreEvent::SpaceLow { free, minimum }),
                SpaceLevel::Exhausted => {
                    self.events
                        .publish(StoreEvent::SpaceExhausted { free, minimum });
                }
                SpaceLevel::Ok | SpaceLevel::Unknown => {
                    if matches!(self.level, SpaceLevel::Low | SpaceLevel::Exhausted) {
                        self.events.publish(StoreEvent::SpaceRestored);
                    }
                }
            }
            self.level = level;
        }
        level
    }

    /// Writes one product, retrying while the medium fails. Gives up only when the store is
    /// stopping: the product and everything still queued are then counted as abandoned. A product
    /// the space guard refuses is counted and dropped.
    fn store(&mut self, product: &StoredProduct, stop: &StopToken) {
        let placement = place(product);
        let size = product.bytes.len() as u64;
        self.watch_space();
        if !self.guard.allows(octets(product)) {
            self.counters.not_stored.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let checksum = files::checksum_of(&product.bytes);
        let mut failed: u64 = 0;
        // The name this product was already published under by an earlier attempt.
        let mut published: Option<(String, u32)> = None;
        loop {
            match self.write(product, &placement, size, &checksum) {
                Ok(written) => {
                    let written = match (written, published.take()) {
                        (Written::Duplicate { name }, Some((ours, number))) if name == ours => {
                            Written::Stored { name, number }
                        }
                        (written, _) => written,
                    };
                    self.finished(product, &placement, size, &checksum, written);
                    if self.counters.failing.swap(false, Ordering::Relaxed) {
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
                Err(error @ (WriteError::Io(_) | WriteError::AfterProduct { .. })) => {
                    let error = match error {
                        WriteError::AfterProduct {
                            error,
                            name,
                            number,
                        } => {
                            published = Some((name, number));
                            error
                        }
                        WriteError::Io(error) => error,
                        WriteError::Rejected(_) => unreachable!("matched above"),
                    };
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

    /// The bookkeeping of a product that is on disk: counters, the reference, the event.
    fn finished(
        &self,
        product: &StoredProduct,
        placement: &Placement,
        size: u64,
        checksum: &str,
        written: Written,
    ) {
        let c = &self.counters;
        let (name, fresh) = match written {
            Written::Stored { name, number } => {
                c.written.fetch_add(1, Ordering::Relaxed);
                c.bytes.fetch_add(size, Ordering::Relaxed);
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(1, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
                c.last_written_ms.store(now.max(1), Ordering::Relaxed);
                self.guard.spend(octets(product));
                if number > 0 {
                    c.renamed.fetch_add(1, Ordering::Relaxed);
                    self.events.publish(StoreEvent::NameTaken { number });
                }
                (name, true)
            }
            Written::Duplicate { name } => {
                c.duplicates.fetch_add(1, Ordering::Relaxed);
                (name, false)
            }
        };
        let reference = FileReference {
            area: Area::Products,
            path: format!("{}/{name}", portable_path(&placement.directory)),
            size,
            checksum: checksum.to_owned(),
            layout_version: LAYOUT_VERSION,
            satellite: product
                .satellite
                .is_some()
                .then(|| placement.satellite.clone()),
            plugin: placement.plugin.clone(),
            product_type: placement.kind.clone(),
            product_time: placement.time,
            time_from_reception: placement.time_from_reception,
            stored_at: SystemTime::now(),
            reception: product.reception.clone(),
            parent_id: None,
        };
        let referenced = self.reference(&reference);
        if fresh {
            self.stored.publish(ProductStored {
                id: reference.id(),
                file: reference,
                referenced,
                received: product.received,
            });
        }
    }

    /// Records the reference of a file in the database, if there is one. Whether the database
    /// holds it afterwards.
    fn reference(&self, reference: &FileReference) -> bool {
        let Some(database) = &self.database else {
            return false;
        };
        let c = &self.counters;
        match files::record_blocking(database, reference) {
            Ok(added) => {
                if added {
                    c.referenced.fetch_add(1, Ordering::Relaxed);
                }
                if c.reference_failing.swap(false, Ordering::Relaxed) {
                    self.events.publish(StoreEvent::ReferenceRecovered {
                        unreferenced: c.unreferenced.load(Ordering::Relaxed),
                    });
                }
                true
            }
            Err(error) => {
                c.unreferenced.fetch_add(1, Ordering::Relaxed);
                if !c.reference_failing.swap(true, Ordering::Relaxed) {
                    self.events
                        .publish(StoreEvent::ReferenceFailing { code: error.code() });
                }
                false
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

    /// A new name in the temporary area.
    fn temporary(&mut self, temp: &Path) -> PathBuf {
        self.sequence += 1;
        temp.join(format!(
            "{}-{}{PARTIAL_SUFFIX}",
            std::process::id(),
            self.sequence
        ))
    }

    fn write(
        &mut self,
        product: &StoredProduct,
        placement: &Placement,
        size: u64,
        checksum: &str,
    ) -> Result<Written, WriteError> {
        let root = lock(&self.root).clone();
        let directory = root.join(&placement.directory);
        if let Some(hook) = &self.before_write {
            hook(&directory)?;
        }
        swr_core::permissions::create_data_dirs(&directory)?;
        // The first numbered name with neither a file nor a record, or a file that already is
        // this product.
        let mut chosen = None;
        for number in 0..=MAX_DUPLICATES {
            let name = numbered(&placement.name, number);
            let path = directory.join(&name);
            match fs::symlink_metadata(&path) {
                Ok(meta) => {
                    if meta.is_file()
                        && meta.len() == size
                        && files::checksum_of_file(&path).is_ok_and(|c| c == checksum)
                    {
                        // The same product again: nothing to write, but its record must exist.
                        self.ensure_record(&root, &directory, &name, &product.record)?;
                        return Ok(Written::Duplicate { name });
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    if !directory.join(format!("{name}{RECORD_SUFFIX}")).exists() {
                        chosen = Some((name, number));
                        break;
                    }
                }
                Err(error) => return Err(error.into()),
            }
        }
        let (name, number) = chosen.ok_or(WriteError::Rejected(Rejection::TooManyDuplicates))?;
        let temp = temp_dir(&root, self.data_dir.as_deref());
        swr_core::permissions::create_data_dirs(&temp)?;
        let product_part = self.temporary(&temp);
        let record_part = self.temporary(&temp);
        let target = directory.join(&name);
        let record_target = directory.join(format!("{name}{RECORD_SUFFIX}"));
        let step = |step: Step| self.before_step.as_ref().map_or(Ok(()), |hook| hook(step));
        let staged = step(Step::Temporary)
            .and_then(|()| write_file(&product_part, &product.bytes))
            .and_then(|()| write_file(&record_part, product.record.as_bytes()))
            .and_then(|()| step(Step::Product))
            .and_then(|()| publish(&product_part, &target))
            .map(|()| mark_read_only(&target));
        if let Err(error) = staged {
            // Only this attempt's own partial files; a published file is never removed.
            let _ = fs::remove_file(&product_part);
            let _ = fs::remove_file(&record_part);
            return Err(WriteError::Io(error));
        }
        let finished = step(Step::Record)
            .and_then(|()| publish(&record_part, &record_target))
            .map(|()| mark_read_only(&record_target));
        if let Err(error) = finished {
            let _ = fs::remove_file(&record_part);
            return Err(WriteError::AfterProduct {
                error,
                name,
                number,
            });
        }
        Ok(Written::Stored { name, number })
    }

    /// Writes the record of a product that is already stored, when it is missing (a write that
    /// stopped between the product and its record).
    fn ensure_record(
        &mut self,
        root: &Path,
        directory: &Path,
        name: &str,
        record: &str,
    ) -> io::Result<()> {
        let target = directory.join(format!("{name}{RECORD_SUFFIX}"));
        if target.exists() {
            return Ok(());
        }
        let temp = temp_dir(root, self.data_dir.as_deref());
        swr_core::permissions::create_data_dirs(&temp)?;
        let part = self.temporary(&temp);
        let result = self
            .before_step
            .as_ref()
            .map_or(Ok(()), |hook| hook(Step::Record))
            .and_then(|()| write_file(&part, record.as_bytes()))
            .and_then(|()| publish(&part, &target));
        if result.is_err() {
            let _ = fs::remove_file(&part);
        }
        result.map(|()| mark_read_only(&target))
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

/// Marks a published file read-only where the platform allows (best effort: the file is already
/// complete and in place, and a failure here must not undo it).
fn mark_read_only(path: &Path) {
    if let Ok(meta) = fs::metadata(path) {
        let mut permissions = meta.permissions();
        permissions.set_readonly(true);
        let _ = fs::set_permissions(path, permissions);
    }
}

/// Gives the complete file `partial` its final name without ever replacing an existing file: a
/// hard link fails when the name exists; where the file system has no hard links, the name is
/// checked and the file renamed (the writer is the only one that creates files here). When the
/// temporary area is on another volume than the target, the content is copied next to the target
/// and renamed there.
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
            match fs::rename(partial, target) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
                    copy_into_place(partial, target)
                }
                Err(error) => Err(error),
            }
        }
    }
}

/// The slow path of [`publish`] across volumes: copies `partial` to a hidden partial file beside
/// `target`, synchronizes it, and gives it the final name there, where the rename is atomic.
fn copy_into_place(partial: &Path, target: &Path) -> io::Result<()> {
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
    let sibling = target.with_file_name(format!(".{name}.{}{PARTIAL_SUFFIX}", std::process::id()));
    let result = (|| {
        let mut source = fs::File::open(partial)?;
        let mut copy = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&sibling)?;
        io::copy(&mut source, &mut copy)?;
        copy.sync_all()?;
        drop(copy);
        match fs::hard_link(&sibling, target) {
            Ok(()) => fs::remove_file(&sibling),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(error),
            Err(_) => fs::rename(&sibling, target),
        }
    })();
    if result.is_err() {
        let _ = fs::remove_file(&sibling);
    } else {
        let _ = fs::remove_file(partial);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-11-13T12:00:00Z.
    const RECEIVED: u64 = 1_794_571_200;

    #[test]
    fn a_product_is_placed_by_satellite_date_and_type() {
        let product = StoredProduct {
            plugin: "plugin-a".into(),
            satellite: Some("sat-a".into()),
            kind: "emwin-text".into(),
            name: "A_TEST.TXT".into(),
            bytes: Vec::new(),
            record: String::new(),
            received: UNIX_EPOCH + Duration::from_secs(RECEIVED),
            product_time: None,
            reception: None,
        };
        let placed = place(&product);
        assert_eq!(
            portable_path(&placed.directory),
            "sat-a/2026/11/13/emwin-text"
        );
        assert_eq!(placed.name, "A_TEST.TXT");
        assert!(placed.time_from_reception);
        // The product's own time wins, in UTC, and is not flagged.
        let image = StoredProduct {
            product_time: Some(UNIX_EPOCH + Duration::from_secs(1_794_614_400 + 5)),
            satellite: None,
            ..product
        };
        let placed = place(&image);
        assert_eq!(
            portable_path(&placed.directory),
            "unknown-satellite/2026/11/14/emwin-text"
        );
        assert!(!placed.time_from_reception);
    }

    #[test]
    fn the_volume_of_a_directory_to_be_created_is_that_of_its_nearest_parent() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("a").join("b").join("products");
        assert_eq!(existing_ancestor(&missing), dir.path());
        assert_eq!(existing_ancestor(dir.path()), dir.path());
    }

    #[test]
    fn a_partial_file_is_copied_into_place_when_the_volumes_differ() {
        let dir = tempfile::tempdir().unwrap();
        let partial = dir.path().join("1-1.part");
        fs::write(&partial, b"content").unwrap();
        let target = dir.path().join("out").join("file.bin");
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        copy_into_place(&partial, &target).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"content");
        assert!(!partial.exists());
        let left: Vec<_> = fs::read_dir(target.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, ["file.bin"]);
        // A name that is taken is never replaced.
        let again = dir.path().join("1-2.part");
        fs::write(&again, b"other").unwrap();
        assert!(copy_into_place(&again, &target).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"content");
    }

    #[test]
    fn only_the_partial_files_of_the_temporary_area_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let temp = dir.path().join("tmp");
        fs::create_dir_all(temp.join("sub.part")).unwrap();
        fs::write(temp.join("1-1.part"), b"half").unwrap();
        fs::write(temp.join("1-2.part"), b"half").unwrap();
        fs::write(temp.join("keep.txt"), b"mine").unwrap();
        assert_eq!(remove_orphans(&temp), 2);
        assert!(temp.join("keep.txt").is_file() && temp.join("sub.part").is_dir());
        assert_eq!(remove_orphans(&temp), 0);
        assert_eq!(remove_orphans(&dir.path().join("missing")), 0);
    }
}
