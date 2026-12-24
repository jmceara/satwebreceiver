// SPDX-License-Identifier: GPL-3.0-or-later

//! Product output at the composition root (task 168): the product sink of a pipeline hands each
//! product to the minimal product store of `swr-storage`, with its metadata record stamped with
//! the reception time and the satellite profile. The sink runs on the last execution unit of the
//! pipeline and never touches the disk: a store that is slow or failing refuses, the engine holds
//! the unit (backpressure up to the processing queue, where blocks are dropped and counted), and
//! acquisition is never blocked (`docs/architecture/data-flow.md`). The store's events reach the
//! log, its counters the monitor, and it is stopped after the pipelines.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use swr_config::ConfigManager;
use swr_core::{FileUnit, Service, ServiceError, ShutdownSignal, Subscription, Unit};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};
use swr_pipeline::{InstanceError, InstanceSpec, ProductSink, Refused, SinkFactory};
use swr_plugin_goes_hrit::Selection;
use swr_plugin_goes_hrit::product::{RECORD_FORMAT, RECORD_KIND, RECORD_SUFFIX};
use swr_storage::products::utc_timestamp;
use swr_storage::{ProductStore, StoreEvent, StoredProduct};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

/// Prefix of the product type of a file delivered as received, with no record built by its
/// handler (`lrit-<kind>`, `docs/modules/swr-plugin-goes-hrit.md#file-reconstruction`): the sink
/// builds one.
pub const RAW_PREFIX: &str = "lrit-";
/// Products a sink keeps when the store refuses them, before it refuses the pipeline.
const HELD_LIMIT: usize = 2;
/// Longest wait, when a sink is dropped, for the store to take what the sink still holds.
const DROP_WAIT: Duration = Duration::from_secs(2);
/// Longest wait for the store to write its queue at shutdown.
const STORE_STOP_DEADLINE: Duration = Duration::from_secs(5);
/// Store events waiting for the log; published on transitions only.
const EVENT_QUEUE: usize = 32;

/// Products stored since the application started.
pub const PRODUCTS_STORED: &str = "pipeline.products_stored";
/// Write attempts of the product store that failed.
pub const STORAGE_FAILURES: &str = "pipeline.storage_failures";
/// Products the store refused for good or did not store for lack of space, plus those lost when a
/// sink or the store stopped.
pub const PRODUCTS_LOST: &str = "pipeline.products_lost";
/// When the last product was stored (UTC).
pub const LAST_RECEPTION: &str = "pipeline.last_reception";

/// The identifier of the reception in progress for each pipeline instance, shared by the sinks
/// (which write it into the file references) and the recorder (which opens the record with it).
#[derive(Debug, Default)]
pub struct ReceptionLinks {
    ids: Mutex<HashMap<String, String>>,
    counter: AtomicU64,
}

impl ReceptionLinks {
    /// No identifier yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn fresh(&self) -> String {
        let micros = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_micros());
        let n = self.counter.fetch_add(1, Ordering::Relaxed);
        format!("r{micros:x}-{n:x}")
    }

    /// The identifier of the reception of `instance` now: the same until [`Self::finish`].
    #[must_use]
    pub fn current(&self, instance: &str) -> String {
        let mut ids = self.ids.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(id) = ids.get(instance) {
            return id.clone();
        }
        let id = self.fresh();
        ids.insert(instance.to_owned(), id.clone());
        id
    }

    /// The reception of `instance` is over: the next [`Self::current`] gives a new identifier.
    pub fn finish(&self, instance: &str) {
        self.ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(instance);
    }
}

/// What the sinks counted, every pipeline together.
#[derive(Debug, Default)]
pub struct SinkCounters {
    /// Products handed to the store.
    pub delivered: AtomicU64,
    /// Products not stored because their kind is not kept (task 255), when they reach the sink:
    /// the plugin drops them before; this is the last check, by product type.
    pub skipped: AtomicU64,
    /// Records that followed no product, and units that are not files.
    pub orphans: AtomicU64,
    /// Products a sink still held when it was dropped and the store did not take.
    pub lost: AtomicU64,
    /// Sinks alive: the receptions that deliver products now.
    pub active: AtomicUsize,
}

/// The product sink of one pipeline instance.
pub struct StoreSink {
    store: ProductStore,
    plugin: String,
    satellite: Option<String>,
    /// The kinds stored, for a plugin that has a selection (GOES HRIT); `None` stores everything.
    keep: Option<Selection>,
    /// The reception (pipeline instance) the products come from.
    reception: String,
    /// The identifiers of the receptions in progress (task 170); without it the instance name is
    /// the identifier.
    links: Option<Arc<ReceptionLinks>>,
    /// A product waiting for its record, the next unit.
    pending: Option<FileUnit>,
    /// The name of a product not stored (a kind `keep` does not keep) whose record is the next
    /// unit and is dropped with it.
    skipped: Option<String>,
    /// Products the store refused, offered again before anything else.
    held: Vec<StoredProduct>,
    counters: Arc<SinkCounters>,
}

impl StoreSink {
    /// A sink for the products of `plugin` received from `satellite`.
    #[must_use]
    pub fn new(
        store: ProductStore,
        plugin: &str,
        satellite: Option<&str>,
        reception: &str,
        keep: Option<Selection>,
        counters: Arc<SinkCounters>,
    ) -> Self {
        counters.active.fetch_add(1, Ordering::AcqRel);
        Self {
            store,
            plugin: plugin.to_owned(),
            satellite: satellite.map(str::to_owned),
            reception: reception.to_owned(),
            links: None,
            keep,
            pending: None,
            skipped: None,
            held: Vec::with_capacity(HELD_LIMIT),
            counters,
        }
    }

    /// The sink writes the identifier of the reception in progress, from `links`, into the
    /// reference of each file (task 170).
    #[must_use]
    pub fn with_links(mut self, links: Arc<ReceptionLinks>) -> Self {
        self.links = Some(links);
        self
    }

    /// Offers the held products again, oldest first; whether none is left.
    fn drain_held(&mut self) -> bool {
        while !self.held.is_empty() {
            let product = self.held.remove(0);
            if let Err(back) = self.store.offer(product) {
                self.held.insert(0, back);
                return false;
            }
            self.counters.delivered.fetch_add(1, Ordering::Relaxed);
        }
        true
    }

    /// Hands `file` to the store with its record: the one that followed it, or one built here for
    /// a file delivered without (`record` is `None`). The record gains the reception time and
    /// the satellite, which only the composition root knows.
    fn submit(&mut self, file: &FileUnit, record: Option<&[u8]>) {
        let received = SystemTime::now();
        let mut text = match record {
            Some(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            None => format!(
                "format={RECORD_FORMAT}\nproduct={}\ntype={}\nstatus={}\nsize={}\n",
                file.name(),
                file.kind(),
                if file.complete {
                    "complete"
                } else {
                    "incomplete"
                },
                file.content().len()
            ),
        };
        if !text.ends_with('\n') {
            text.push('\n');
        }
        let _ = writeln!(text, "plugin={}", self.plugin);
        if let Some(satellite) = &self.satellite {
            let _ = writeln!(text, "satellite={satellite}");
        }
        let _ = writeln!(text, "received={}", utc_timestamp(received));
        let product = StoredProduct {
            plugin: self.plugin.clone(),
            satellite: self.satellite.clone(),
            kind: file.kind().to_owned(),
            name: file.name().to_owned(),
            bytes: file.content().to_vec(),
            product_time: product_time(&text),
            record: text,
            received,
            reception: Some(self.links.as_ref().map_or_else(
                || self.reception.clone(),
                |links| links.current(&self.reception),
            )),
        };
        match self.store.offer(product) {
            Ok(()) => {
                self.counters.delivered.fetch_add(1, Ordering::Relaxed);
            }
            Err(back) => self.held.push(back),
        }
    }
}

impl ProductSink for StoreSink {
    fn deliver(&mut self, unit: Unit) -> Result<(), Refused> {
        // What the store refused goes first; while it still refuses, so does the sink.
        if !self.drain_held() {
            return Err(Refused { unit });
        }
        let Unit::File(file) = unit else {
            self.counters.orphans.fetch_add(1, Ordering::Relaxed);
            return Ok(());
        };
        let skipped = self.skipped.take();
        if file.kind() == RECORD_KIND {
            if skipped.is_some_and(|name| file.name().strip_suffix(RECORD_SUFFIX) == Some(&name)) {
                return Ok(());
            }
            match self.pending.take() {
                Some(product)
                    if file.name().strip_suffix(RECORD_SUFFIX) == Some(product.name()) =>
                {
                    self.submit(&product, Some(file.content()));
                }
                other => {
                    if let Some(product) = other {
                        self.submit(&product, None);
                    }
                    self.counters.orphans.fetch_add(1, Ordering::Relaxed);
                }
            }
            return Ok(());
        }
        // A product whose record never came is stored with a record built here.
        if let Some(previous) = self.pending.take() {
            self.submit(&previous, None);
        }
        if self.keep.is_some_and(|keep| !keep.keeps_type(file.kind())) {
            self.counters.skipped.fetch_add(1, Ordering::Relaxed);
            self.skipped = Some(file.name().to_owned());
        } else if file.kind().starts_with(RAW_PREFIX) {
            self.submit(&file, None);
        } else {
            self.pending = Some(file);
        }
        Ok(())
    }
}

impl Drop for StoreSink {
    /// The instance is being removed: what the sink still holds is offered to the store for a
    /// short time, then counted as lost and logged.
    fn drop(&mut self) {
        if let Some(product) = self.pending.take() {
            self.submit(&product, None);
        }
        let deadline = Instant::now() + DROP_WAIT;
        while !self.drain_held() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        if !self.held.is_empty() {
            let lost = self.held.len() as u64;
            self.counters.lost.fetch_add(lost, Ordering::Relaxed);
            swr_logging::storage!(
                warn,
                plugin = self.plugin.as_str(),
                products = lost,
                "products were not stored: the product store did not take them"
            );
        }
        self.counters.active.fetch_sub(1, Ordering::AcqRel);
    }
}

/// The record key that carries the observation time of an image (task 085), in UTC.
const PRODUCT_TIME_KEY: &str = "image.time_utc";

/// The time a product carries, read from its record: the date directory of the layout comes from
/// it. A record without one, or with one that cannot be read, gives `None` (the reception time is
/// used and the reference says so): a time is never guessed.
fn product_time(record: &str) -> Option<SystemTime> {
    record
        .lines()
        .find_map(|line| line.strip_prefix(PRODUCT_TIME_KEY)?.strip_prefix('='))
        .and_then(|value| swr_storage::layout::parse_utc_timestamp(value.trim()))
}

/// Applies the storage settings the configuration names now to `store`: the minimum free space
/// at once, and the products directory (`storage.productsDir`, relative to `data_dir`) when no
/// reception is delivering products: a directory saved while receptions run applies when they
/// have all stopped and the next one starts. What was written to the previous directory is left
/// there. Whether the directory changed.
fn follow_products_directory(
    store: &ProductStore,
    data_dir: &std::path::Path,
    configuration: &ConfigManager,
    counters: &SinkCounters,
) -> bool {
    store.set_min_free_bytes(configuration.snapshot().settings().storage.min_free_bytes());
    if counters.active.load(Ordering::Acquire) != 0 {
        return false;
    }
    let wanted = configuration
        .snapshot()
        .settings()
        .storage
        .resolved_products_dir(data_dir);
    if store.directory() == wanted || !store.set_directory(wanted.clone()) {
        return false;
    }
    swr_logging::storage!(
        info,
        directory = %wanted.display(),
        "products are now written to the configured directory"
    );
    true
}

/// The sink of each pipeline instance: its products go to `store`. The kinds stored are read from
/// the configuration when the instance is built (`storage.keepOnlyImages` and its choices, task
/// 255, for the GOES HRIT plugin, whose stages drop the other kinds before decoding them; the sink
/// checks the product type once more; other plugins store everything), and logged once. The
/// products directory (`storage.productsDir`, relative to `data_dir`) is read when the instance
/// is built too, and applied when no other reception is running.
///
/// The products carry the identifier of the reception in progress that `links` gives (task 170),
/// which the reception history records; without `links` the instance name is the identifier.
pub fn sink_factory(
    store: ProductStore,
    data_dir: PathBuf,
    configuration: Arc<ConfigManager>,
    counters: Arc<SinkCounters>,
    links: Option<Arc<ReceptionLinks>>,
) -> SinkFactory {
    Arc::new(
        move |spec: &InstanceSpec| -> Result<Box<dyn ProductSink>, InstanceError> {
            follow_products_directory(&store, &data_dir, &configuration, &counters);
            let keep = (spec.plugin == swr_plugin_goes_hrit::PLUGIN_ID).then(|| {
                crate::goes_hrit::selection_of(
                    configuration.snapshot().settings().storage.kept_kinds(),
                )
            });
            log_kept(&spec.name, keep);
            let sink = StoreSink::new(
                store.clone(),
                &spec.plugin,
                spec.satellite.as_deref(),
                &spec.name,
                keep,
                Arc::clone(&counters),
            );
            Ok(Box::new(match &links {
                Some(links) => sink.with_links(Arc::clone(links)),
                None => sink,
            }))
        },
    )
}

/// Says once, when a reception starts, what it stores.
fn log_kept(instance: &str, keep: Option<Selection>) {
    let Some(keep) = keep else { return };
    if keep.images_only() {
        swr_logging::pipeline!(
            info,
            instance,
            "images only: products that are not satellite images are not stored (storage.keepOnlyImages)"
        );
    } else if keep != Selection::EVERYTHING {
        let kinds: Vec<&str> = swr_plugin_goes_hrit::StoredKind::ALL
            .into_iter()
            .filter(|&k| keep.keeps(k))
            .map(swr_plugin_goes_hrit::StoredKind::name)
            .collect();
        swr_logging::pipeline!(
            info,
            instance,
            kinds = kinds.join(",").as_str(),
            "only the chosen kinds of product are stored"
        );
    }
}

/// The log entry of a store event: its severity (`true` for a warning) and its text. Never a
/// path or a product name.
#[must_use]
pub fn describe(event: &StoreEvent) -> (bool, String) {
    match event {
        StoreEvent::Failing { kind } => (
            true,
            format!("product store: a write failed ({kind}); retrying, the pipeline is held"),
        ),
        StoreEvent::Recovered { failed_attempts } => (
            false,
            format!("product store: writing again after {failed_attempts} failed attempts"),
        ),
        StoreEvent::Rejected(rejection) => (
            true,
            format!(
                "product store: a product was refused ({})",
                rejection.code()
            ),
        ),
        StoreEvent::Abandoned { products } => (
            true,
            format!("product store: {products} products were not written before the stop"),
        ),
        StoreEvent::NameTaken { number } => (
            true,
            format!(
                "product store: a product found its name taken by a file with other content and was stored as number {number}"
            ),
        ),
        StoreEvent::SpaceLow { free, minimum } => (
            true,
            format!(
                "product store: the free space is near the minimum ({} MiB free, minimum {} MiB)",
                free >> 20,
                minimum >> 20
            ),
        ),
        StoreEvent::SpaceExhausted { free, minimum } => (
            true,
            format!(
                "product store: the free space is below the minimum ({} MiB free, minimum {} MiB); new products are not stored, nothing is deleted",
                free >> 20,
                minimum >> 20
            ),
        ),
        StoreEvent::SpaceRestored => (
            false,
            "product store: the free space is back above the minimum; storing again".to_owned(),
        ),
        StoreEvent::ReferenceFailing { code } => (
            true,
            format!(
                "product store: files are stored but the database did not take their references ({code}); re-indexing will find them"
            ),
        ),
        StoreEvent::ReferenceRecovered { unreferenced } => (
            false,
            format!(
                "product store: references are recorded again ({unreferenced} files stored meanwhile have none yet)"
            ),
        ),
    }
}

/// Logs the events of the product store and stops it in the shutdown sequence, after the
/// pipelines (it is placed before them in the service list).
pub struct ProductService {
    store: ProductStore,
    events: Option<Subscription<StoreEvent>>,
    task: Option<(Handle, JoinHandle<()>)>,
}

impl ProductService {
    /// A service over `store`; subscribes to its events at once.
    #[must_use]
    pub fn new(store: ProductStore) -> Self {
        let events = Some(store.events().subscribe(EVENT_QUEUE));
        Self {
            store,
            events,
            task: None,
        }
    }
}

fn log_event(event: &StoreEvent) {
    let (warning, text) = describe(event);
    if warning {
        swr_logging::storage!(warn, "{text}");
    } else {
        swr_logging::storage!(info, "{text}");
    }
}

impl Service for ProductService {
    fn name(&self) -> &'static str {
        "products"
    }

    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let runtime = Handle::try_current()
            .map_err(|_| ServiceError::new("the product service must start inside the runtime"))?;
        let events = self
            .events
            .take()
            .ok_or_else(|| ServiceError::new("the product service is already started"))?;
        swr_logging::storage!(
            info,
            directory = %self.store.directory().display(),
            orphans_removed = self.store.status().orphans_removed,
            "product store ready"
        );
        let task = runtime.spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = shutdown.wait() => return,
                    delivery = events.recv() => {
                        let Some(delivery) = delivery else { return };
                        log_event(&delivery.event);
                    }
                }
            }
        });
        self.task = Some((runtime, task));
        Ok(())
    }

    fn stop(&mut self) {
        if let Some((runtime, task)) = self.task.take() {
            runtime.block_on(async {
                let _ = task.await;
            });
        }
        let clean = self.store.shutdown(STORE_STOP_DEADLINE);
        let status = self.store.status();
        if clean && status.abandoned == 0 {
            swr_logging::storage!(
                info,
                written = status.written,
                rejected = status.rejected,
                "product store stopped"
            );
        } else {
            swr_logging::storage!(
                warn,
                written = status.written,
                abandoned = status.abandoned,
                clean,
                "product store stopped with products not written"
            );
        }
    }
}

/// The product store as monitoring measurements, read on the monitoring side.
pub struct ProductSource {
    store: ProductStore,
    counters: Arc<SinkCounters>,
}

impl ProductSource {
    /// A source over `store` and the sinks' counters.
    #[must_use]
    pub fn new(store: ProductStore, counters: Arc<SinkCounters>) -> Self {
        Self { store, counters }
    }
}

impl MeasurementSource for ProductSource {
    fn id(&self) -> &'static str {
        "products"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![
            MeasurementSpec::new(PRODUCTS_STORED, "products", true).counter(),
            MeasurementSpec::new(STORAGE_FAILURES, "attempts", false)
                .counter()
                .with_thresholds(1.0, 100.0),
            MeasurementSpec::new(PRODUCTS_LOST, "products", false)
                .counter()
                .with_thresholds(1.0, 100.0),
            MeasurementSpec::new(LAST_RECEPTION, "text", false),
        ]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let status = self.store.status();
        let lost = status.rejected
            + status.abandoned
            + status.not_stored
            + self.counters.lost.load(Ordering::Relaxed);
        Ok(vec![
            Reading::measured(PRODUCTS_STORED, Value::Integer(status.written)),
            Reading::measured(STORAGE_FAILURES, Value::Integer(status.failed_attempts)),
            Reading::measured(PRODUCTS_LOST, Value::Integer(lost)),
            // No product yet: unavailable, never a made-up time.
            status.last_written.map_or_else(
                || Reading::unavailable(LAST_RECEPTION),
                |time| Reading::measured(LAST_RECEPTION, Value::Text(utc_timestamp(time))),
            ),
        ])
    }
}

#[cfg(test)]
mod tests {
    use swr_storage::Rejection;

    use super::*;

    #[test]
    fn a_store_event_is_logged_without_a_path_or_a_name() {
        let (warning, text) = describe(&StoreEvent::Failing {
            kind: "permission denied".to_owned(),
        });
        assert!(warning);
        assert_eq!(
            text,
            "product store: a write failed (permission denied); retrying, the pipeline is held"
        );
        assert!(!describe(&StoreEvent::Recovered { failed_attempts: 3 }).0);
        assert_eq!(
            describe(&StoreEvent::Rejected(Rejection::TooManyDuplicates)).1,
            "product store: a product was refused (storage.too_many_duplicates)"
        );
        assert!(describe(&StoreEvent::Abandoned { products: 2 }).0);
        // The space and reference events say the numbers in MiB and the codes, never a path or
        // a product name.
        let (warning, text) = describe(&StoreEvent::SpaceExhausted {
            free: 100 << 20,
            minimum: 512 << 20,
        });
        assert!(warning);
        assert!(
            text.contains("100 MiB free, minimum 512 MiB") && text.contains("nothing is deleted")
        );
        assert!(!describe(&StoreEvent::SpaceRestored).0);
        assert!(
            describe(&StoreEvent::ReferenceFailing {
                code: "storage.database_unavailable"
            })
            .1
            .contains("storage.database_unavailable")
        );
    }

    #[test]
    fn the_time_of_an_image_comes_from_its_record_and_nothing_is_guessed() {
        /// 2026-11-13T12:00:00Z.
        const RECEIVED: u64 = 1_794_571_200;
        let record = "format=swr-product-record/1
image.time_utc=2026-11-13T12:00:00Z
image.date=2026-11-13
";
        assert_eq!(
            product_time(record),
            Some(SystemTime::UNIX_EPOCH + Duration::from_secs(RECEIVED))
        );
        for none in [
            "format=swr-product-record/1
",
            "image.time_utc=yesterday
",
            "image.time_utc=
",
            "ximage.time_utc=2026-11-13T12:00:00Z
",
        ] {
            assert_eq!(product_time(none), None, "{none:?}");
        }
    }

    fn spec() -> InstanceSpec {
        InstanceSpec {
            name: "reception".to_owned(),
            plugin: "other".to_owned(),
            pipeline: "p".to_owned(),
            source: "dev".to_owned(),
            satellite: None,
            parameters: std::collections::BTreeMap::default(),
            autostart: false,
        }
    }

    /// Task 233: a directory saved while a reception runs applies when the receptions have all
    /// stopped and the next one starts; the old directory is left as it is.
    #[test]
    fn a_saved_products_directory_applies_when_no_reception_is_running() {
        let data = tempfile::tempdir().unwrap();
        let first = data.path().join("products");
        let threads = swr_core::ThreadManager::new();
        let store =
            ProductStore::start_at(first.clone(), swr_storage::StoreOptions::new(4), &threads)
                .unwrap();
        let manager = Arc::new(ConfigManager::with_validator(
            swr_config::Settings::default(),
            swr_core::EventBus::new(),
            swr_config::Validator::default(),
        ));
        let counters = Arc::new(SinkCounters::default());
        let factory = sink_factory(
            store.clone(),
            data.path().to_path_buf(),
            Arc::clone(&manager),
            Arc::clone(&counters),
            None,
        );
        let save = |directory: &str| {
            let mut settings = manager.snapshot().settings().clone();
            settings.storage.products_dir = directory.into();
            let revision = manager.snapshot().revision();
            manager.apply(revision, settings).unwrap();
        };

        // With the option absent the directory stays `<data>/products`.
        let running = factory(&spec()).unwrap();
        assert_eq!(store.directory(), first);
        assert_eq!(counters.active.load(Ordering::Acquire), 1);

        // Saved while a reception runs: the running reception keeps writing where it was, and a
        // second one starting meanwhile does not change it either.
        save("received");
        let second = factory(&spec()).unwrap();
        assert_eq!(store.directory(), first);
        drop(second);
        assert_eq!(store.directory(), first);

        // After the last one stops, the next reception uses the saved directory (relative to the
        // data directory).
        drop(running);
        assert_eq!(counters.active.load(Ordering::Acquire), 0);
        let next = factory(&spec()).unwrap();
        assert_eq!(store.directory(), data.path().join("received"));

        // An absolute directory is taken as it is.
        drop(next);
        let absolute = std::env::temp_dir().join("swr-products-task-233");
        save(absolute.to_str().unwrap());
        let _next = factory(&spec()).unwrap();
        assert_eq!(store.directory(), absolute);
        assert!(store.shutdown(Duration::from_secs(5)));
    }
}
