// SPDX-License-Identifier: GPL-3.0-or-later

//! Product output at the composition root (task 168): the product sink of a pipeline hands each
//! product to the minimal product store of `swr-storage`, with its metadata record stamped with
//! the reception time and the satellite profile. The sink runs on the last execution unit of the
//! pipeline and never touches the disk: a store that is slow or failing refuses, the engine holds
//! the unit (backpressure up to the processing queue, where blocks are dropped and counted), and
//! acquisition is never blocked (`docs/architecture/data-flow.md`). The store's events reach the
//! log, its counters the monitor, and it is stopped after the pipelines.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use swr_config::ConfigManager;
use swr_core::{FileUnit, Service, ServiceError, ShutdownSignal, Subscription, Unit};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};
use swr_pipeline::{InstanceError, InstanceSpec, ProductSink, Refused, SinkFactory};
use swr_plugin_goes_hrit::product::{RECORD_FORMAT, RECORD_KIND, RECORD_SUFFIX, UNHANDLED_PREFIX};
use swr_storage::products::utc_timestamp;
use swr_storage::{ProductStore, StoreEvent, StoredProduct};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

/// Prefix of the product type of a file delivered as received, with no handler and no record
/// (`lrit-<kind>`, `docs/modules/swr-plugin-goes-hrit.md#file-reconstruction`).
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
/// Products the store refused for good, plus those lost when a sink or the store stopped.
pub const PRODUCTS_LOST: &str = "pipeline.products_lost";
/// When the last product was stored (UTC).
pub const LAST_RECEPTION: &str = "pipeline.last_reception";

/// What the sinks counted, every pipeline together.
#[derive(Debug, Default)]
pub struct SinkCounters {
    /// Products handed to the store.
    pub delivered: AtomicU64,
    /// Files with no handler not stored because the configuration says so.
    pub skipped: AtomicU64,
    /// Records that followed no product, and units that are not files.
    pub orphans: AtomicU64,
    /// Products a sink still held when it was dropped and the store did not take.
    pub lost: AtomicU64,
}

/// The product sink of one pipeline instance.
pub struct StoreSink {
    store: ProductStore,
    plugin: String,
    satellite: Option<String>,
    /// Whether files with no handler are stored.
    store_raw: bool,
    /// A product waiting for its record, the next unit.
    pending: Option<FileUnit>,
    /// The name of a product not stored (a kind delivered raw while `store_raw` is off) whose
    /// record is the next unit and is dropped with it.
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
        store_raw: bool,
        counters: Arc<SinkCounters>,
    ) -> Self {
        Self {
            store,
            plugin: plugin.to_owned(),
            satellite: satellite.map(str::to_owned),
            store_raw,
            pending: None,
            skipped: None,
            held: Vec::with_capacity(HELD_LIMIT),
            counters,
        }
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
            record: text,
            received,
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
        if file.kind().starts_with(RAW_PREFIX) {
            if self.store_raw {
                self.submit(&file, None);
            } else {
                self.counters.skipped.fetch_add(1, Ordering::Relaxed);
            }
        } else if file.kind().starts_with(UNHANDLED_PREFIX) && !self.store_raw {
            self.counters.skipped.fetch_add(1, Ordering::Relaxed);
            self.skipped = Some(file.name().to_owned());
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
    }
}

/// The sink of each pipeline instance: its products go to `store`. Whether the files with no
/// handler are stored is read from the configuration when the instance is built
/// (`plugins.goesHritStoreLritFiles` for the GOES HRIT plugin; other plugins store them).
pub fn sink_factory(
    store: ProductStore,
    configuration: Arc<ConfigManager>,
    counters: Arc<SinkCounters>,
) -> SinkFactory {
    Arc::new(
        move |spec: &InstanceSpec| -> Result<Box<dyn ProductSink>, InstanceError> {
            let store_raw = spec.plugin != swr_plugin_goes_hrit::PLUGIN_ID
                || configuration
                    .snapshot()
                    .settings()
                    .plugins
                    .goes_hrit_store_lrit_files;
            Ok(Box::new(StoreSink::new(
                store.clone(),
                &spec.plugin,
                spec.satellite.as_deref(),
                store_raw,
                Arc::clone(&counters),
            )))
        },
    )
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
            MeasurementSpec::new(PRODUCTS_STORED, "products", true),
            MeasurementSpec::new(STORAGE_FAILURES, "attempts", false).with_thresholds(1.0, 100.0),
            MeasurementSpec::new(PRODUCTS_LOST, "products", false).with_thresholds(1.0, 100.0),
            MeasurementSpec::new(LAST_RECEPTION, "text", false),
        ]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let status = self.store.status();
        let lost = status.rejected + status.abandoned + self.counters.lost.load(Ordering::Relaxed);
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
            describe(&StoreEvent::Rejected(Rejection::UnsafeName)).1,
            "product store: a product was refused (storage.unsafe_product_name)"
        );
        assert!(describe(&StoreEvent::Abandoned { products: 2 }).0);
    }
}
