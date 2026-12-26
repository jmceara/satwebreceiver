// SPDX-License-Identifier: GPL-3.0-or-later

//! The shared context of the handlers and the system information endpoint
//! (`GET /api/v1/system/info`).

use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_core::{BuildInfo, ChannelEvent, EventBus, Parameter, Platform, StandardState};
use swr_monitor::{Monitor, MonitorSettings};
use swr_plugin::PluginRegistry;
use swr_satellite::SatelliteManager;
use tokio::sync::Notify;

use crate::access::AccessPolicy;
use crate::assets::AssetSource;
use crate::config::ConfigServices;
use crate::limits::ApiLimits;
use crate::rate_limit::token::TokenLimits;
use crate::rate_limit::{RateCounters, RateLimitSource, RateLimiter, RateLimits};
use crate::response::json_response;
use crate::sdr::SdrServices;
use crate::ws::{ChannelRegistry, Hub};

/// Source of the time elapsed since the application started. Monotonic, so a change of the wall
/// clock never shows as a negative or jumping uptime.
pub trait Clock: Send + Sync {
    /// Time elapsed since the application started.
    fn uptime(&self) -> Duration;
}

/// The real clock: counts from the moment it is created.
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    started: Instant,
}

impl SystemClock {
    /// A clock that starts counting now.
    #[must_use]
    pub fn start() -> Self {
        Self {
            started: Instant::now(),
        }
    }
}

impl Clock for SystemClock {
    fn uptime(&self) -> Duration {
        self.started.elapsed()
    }
}

/// The state of the system as the API reports it, shared with the code that changes it.
///
/// Only the state of the system as a whole lives here; modules report their own states.
#[derive(Debug, Clone)]
pub struct SystemStatus {
    inner: Arc<StatusShared>,
}

#[derive(Debug)]
struct StatusShared {
    value: RwLock<StatusValue>,
    changed: Notify,
}

#[derive(Debug, Clone)]
struct StatusValue {
    state: StandardState,
    since: SystemTime,
}

impl SystemStatus {
    /// A status in `state` since `since`.
    #[must_use]
    pub fn new(state: StandardState, since: SystemTime) -> Self {
        Self {
            inner: Arc::new(StatusShared {
                value: RwLock::new(StatusValue { state, since }),
                changed: Notify::new(),
            }),
        }
    }

    /// Changes the state; `since` is the moment of the change. Wakes the publisher of the
    /// `system.status` channel.
    pub fn set(&self, state: StandardState, since: SystemTime) {
        if let Ok(mut value) = self.inner.value.write() {
            *value = StatusValue { state, since };
        }
        self.inner.changed.notify_one();
    }

    /// Completes after a change of the state. A change made before the call is not lost: it
    /// completes the next call at once.
    pub(crate) async fn changed(&self) {
        self.inner.changed.notified().await;
    }

    /// The current state and the moment it was entered.
    #[must_use]
    pub fn get(&self) -> (StandardState, SystemTime) {
        self.inner.value.read().map_or_else(
            |poisoned| {
                let value = poisoned.into_inner();
                (value.state.clone(), value.since)
            },
            |value| (value.state.clone(), value.since),
        )
    }
}

/// Gives the hub of the context the spectrum service it serves the spectrum channel from.
fn attach_spectrum(inner: &Inner) {
    if let Some(spectrum) = &inner.spectrum {
        inner.hub.attach_spectrum(spectrum.clone());
    }
}

/// Gives the hub of the context the recent-entries buffer it serves the log channel from.
fn attach_logs(inner: &Inner) {
    if let Some(logs) = &inner.logs {
        inner.hub.attach_logs(Arc::clone(&logs.buffer));
    }
}

/// A product type the receiving plugin can deliver, as the retention form lists it (task 257).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductTypeInfo {
    /// The product type, as it is stored and selected.
    pub product_type: String,
    /// Whether it is a satellite image (including the original image files); otherwise it is
    /// another kind of file.
    pub image: bool,
}

/// Everything the handlers need. Cheap to clone.
#[derive(Clone)]
pub struct ApiContext {
    inner: Arc<Inner>,
}

#[derive(Clone)]
struct Inner {
    /// IANA name of the time zone of the server.
    time_zone: Option<String>,
    build: BuildInfo,
    platform: Arc<Platform>,
    status: SystemStatus,
    clock: Arc<dyn Clock>,
    started_at: SystemTime,
    assets: Arc<dyn AssetSource>,
    access: AccessPolicy,
    limits: ApiLimits,
    rate: Arc<RateLimiter>,
    rate_counters: Arc<RateCounters>,
    bus: EventBus<ChannelEvent>,
    registry: ChannelRegistry,
    hub: Hub,
    monitor: Monitor,
    config: ConfigServices,
    satellites: Option<Arc<SatelliteManager>>,
    plugins: Option<Arc<PluginRegistry>>,
    recordings: Option<swr_dsp::recording::Recordings>,
    spectrum: Option<swr_dsp::spectrum::Spectrum>,
    pipelines: Option<swr_pipeline::InstanceManager>,
    sdr: Option<SdrServices>,
    storage: Option<crate::storage::StorageServices>,
    images: Option<crate::products::ImageServices>,
    receptions: Option<crate::receptions::ReceptionServices>,
    text_search: Option<crate::text_search::TextSearchServices>,
    alerts: Option<crate::alerts::AlertServices>,
    alert_delivery: Option<Arc<dyn crate::alert_channels::AlertDelivery>>,
    quality: Option<crate::quality::QualityServices>,
    metrics: Option<swr_monitor::MetricsHistory>,
    alignment: Option<crate::alignment::AlignmentServices>,
    ui_preferences: Option<crate::preferences::PreferencesServices>,
    orbital: Option<crate::orbital::OrbitalServices>,
    magnetic: Option<Arc<crate::magnetic::MagneticServices>>,
    alignment_phone: crate::alignment_phone::AlignmentPhone,
    retention: Option<swr_storage::retention::Retention>,
    backups: Option<swr_storage::backup::Backups>,
    recovery: Option<crate::recovery::RecoveryServices>,
    product_types: Arc<Vec<ProductTypeInfo>>,
    products: Option<swr_image::AutoProducts>,
    catalogs: Arc<swr_image::CatalogSet>,
    constellation: Option<Arc<dyn crate::ws::ConstellationSource>>,
    chain: Option<Arc<dyn crate::chain::ChainSource>>,
    auth: Option<swr_auth::Authenticator>,
    accounts_unavailable: bool,
    certificate: Option<crate::tls::Tls>,
    phone_port: Option<u16>,
    logs: Option<crate::logs::LogServices>,
    events: Arc<crate::external::EventStream>,
}

impl ApiContext {
    /// Creates the context. `platform` is detected once at startup ([`Platform::detect`]);
    /// handlers never read the operating system. The sizing the API takes from the performance
    /// profile (outgoing queue of a WebSocket client, shortest interval between two updates of a
    /// state channel) is read from it here. `bus` is the event bus of the application: the
    /// WebSocket hub subscribes to it and the producers of the channels publish to it.
    #[must_use]
    pub fn new(
        build: BuildInfo,
        platform: Platform,
        status: SystemStatus,
        started_at: SystemTime,
        assets: Arc<dyn AssetSource>,
        access: AccessPolicy,
        bus: EventBus<ChannelEvent>,
    ) -> Self {
        let limits = ApiLimits::for_profile(platform.profile());
        let streams = crate::external::StreamLimits::for_profile(platform.profile());
        let registry = ChannelRegistry::standard();
        let hub = Hub::new(bus.clone(), registry.clone(), limits.ws);
        let monitor = Monitor::new(MonitorSettings::from_profile(platform.profile()));
        let rate_counters = Arc::new(RateCounters::default());
        let rate = Arc::new(
            RateLimiter::new(
                RateLimits::for_profile(platform.profile()),
                Arc::clone(&rate_counters),
            )
            .with_token_limits(TokenLimits::for_profile(platform.profile())),
        );
        Self {
            inner: Arc::new(Inner {
                build,
                platform: Arc::new(platform),
                status,
                clock: Arc::new(SystemClock::start()),
                started_at,
                assets,
                access,
                limits,
                rate,
                rate_counters,
                bus,
                registry,
                hub,
                monitor,
                config: ConfigServices::default(),
                satellites: None,
                plugins: None,
                recordings: None,
                spectrum: None,
                pipelines: None,
                sdr: None,
                storage: None,
                images: None,
                time_zone: None,
                receptions: None,
                text_search: None,
                alerts: None,
                alert_delivery: None,
                quality: None,
                metrics: None,
                alignment: None,
                ui_preferences: None,
                orbital: None,
                magnetic: None,
                alignment_phone: crate::alignment_phone::AlignmentPhone::default(),
                retention: None,
                backups: None,
                recovery: None,
                product_types: Arc::new(Vec::new()),
                products: None,
                catalogs: Arc::new(swr_image::CatalogSet::new()),
                constellation: None,
                chain: None,
                auth: None,
                accounts_unavailable: false,
                certificate: None,
                phone_port: None,
                logs: None,
                events: Arc::new(crate::external::EventStream::new(streams)),
            }),
        }
    }

    /// The same context serving this monitor. The composition root creates the monitor, registers
    /// the sources and runs its service; the API only reads it.
    #[must_use]
    pub fn with_monitor(self, monitor: Monitor) -> Self {
        self.rebuild(|inner| inner.monitor = monitor)
    }

    /// The counters of the rate limiter as a Monitoring source (task 121), for the composition
    /// root to register. They survive [`Self::with_rate_limits`].
    #[must_use]
    pub fn rate_limit_source(&self) -> RateLimitSource {
        RateLimitSource::new(Arc::clone(&self.inner.rate_counters))
    }

    /// The same context with these request rate limits (task 121); the counters carry on.
    #[must_use]
    pub fn with_rate_limits(self, limits: RateLimits) -> Self {
        self.rebuild(|inner| {
            let tokens = inner.rate.token_limits();
            inner.rate = Arc::new(
                RateLimiter::new(limits, Arc::clone(&inner.rate_counters))
                    .with_token_limits(tokens),
            );
        })
    }

    /// The same context with these bounds for the event stream of the external API (task 365).
    #[must_use]
    pub fn with_stream_limits(self, limits: crate::external::StreamLimits) -> Self {
        self.rebuild(|inner| inner.events = Arc::new(crate::external::EventStream::new(limits)))
    }

    /// Event streams open now.
    #[must_use]
    pub fn event_streams_open(&self) -> usize {
        self.inner.events.open()
    }

    pub(crate) fn event_stream(&self) -> &Arc<crate::external::EventStream> {
        &self.inner.events
    }

    /// The same context with these limits for each API token (task 362); the other limits and
    /// the counters carry on.
    #[must_use]
    pub fn with_token_limits(self, limits: TokenLimits) -> Self {
        self.rebuild(|inner| {
            let rates = *inner.rate.limits();
            inner.rate = Arc::new(
                RateLimiter::new(rates, Arc::clone(&inner.rate_counters)).with_token_limits(limits),
            );
        })
    }

    /// The request rate limiter and sign-in throttle.
    #[must_use]
    pub fn rate_limiter(&self) -> &RateLimiter {
        &self.inner.rate
    }

    pub(crate) fn clock(&self) -> &Arc<dyn Clock> {
        &self.inner.clock
    }

    /// The same context with another clock (tests).
    #[must_use]
    pub fn with_clock(self, clock: Arc<dyn Clock>) -> Self {
        self.rebuild(|inner| inner.clock = clock)
    }

    /// The same context with the authentication service (task 116): the authentication
    /// resources, and the session check of every request while authentication is active.
    /// Without it the resources answer `api.not_implemented` and nothing is checked.
    #[must_use]
    pub fn with_auth(self, auth: swr_auth::Authenticator) -> Self {
        self.rebuild(|inner| inner.auth = Some(auth))
    }

    /// The same context for a station whose accounts cannot be read (task 451): every request that
    /// is not [`crate::authorization::OPEN_WITHOUT_ACCOUNTS`] is refused with
    /// `api.accounts_unavailable`, so an administrator who cannot be found is never taken for one
    /// who never existed.
    #[must_use]
    pub fn without_accounts(self) -> Self {
        self.rebuild(|inner| inner.accounts_unavailable = true)
    }

    pub(crate) fn accounts_unavailable(&self) -> bool {
        self.inner.accounts_unavailable
    }

    pub(crate) fn auth(&self) -> Option<&swr_auth::Authenticator> {
        self.inner.auth.as_ref()
    }

    /// The same context that serves the certificate information and the authority download of the
    /// native HTTPS (task 124). Without it the resources say HTTPS is off.
    #[must_use]
    pub fn with_certificate(self, tls: crate::tls::Tls) -> Self {
        self.rebuild(|inner| inner.certificate = Some(tls))
    }

    /// The same context that announces the HTTPS address for a phone (ADR-047).
    pub(crate) fn with_phone_port(self, port: u16) -> Self {
        self.rebuild(|inner| inner.phone_port = Some(port))
    }

    /// The context of the requests that arrive at the HTTPS address for a phone: everything is
    /// shared but the certificate and the rules of the transport.
    pub(crate) fn for_phone(self, tls: crate::tls::Tls) -> Self {
        self.rebuild(|inner| {
            inner.access = inner.access.for_phone();
            inner.certificate = Some(tls);
        })
    }

    pub(crate) fn phone_port(&self) -> Option<u16> {
        self.inner.phone_port
    }

    pub(crate) fn certificate(&self) -> Option<&crate::tls::Tls> {
        self.inner.certificate.as_ref()
    }

    /// The same context with other limits.
    #[must_use]
    pub fn with_limits(self, limits: ApiLimits) -> Self {
        self.rebuild(|inner| {
            inner.limits = limits;
            inner.hub = Hub::new(inner.bus.clone(), inner.registry.clone(), limits.ws);
            attach_spectrum(inner);
            attach_logs(inner);
        })
    }

    /// The same context with the WebSocket connection limits of the `security` section of the
    /// configuration (task 120); a total of `0` keeps the value of the profile.
    #[must_use]
    pub fn with_security_limits(self, security: &swr_config::Security) -> Self {
        let limits = self.inner.limits.with_security(security);
        let rates = RateLimits::for_profile(self.inner.platform.profile()).with_security(security);
        self.with_limits(limits).with_rate_limits(rates)
    }

    /// The same context offering these WebSocket channels.
    #[must_use]
    pub fn with_channels(self, registry: ChannelRegistry) -> Self {
        self.rebuild(|inner| {
            inner.hub = Hub::new(inner.bus.clone(), registry.clone(), inner.limits.ws);
            inner.registry = registry;
            attach_spectrum(inner);
            attach_logs(inner);
        })
    }

    fn rebuild(self, change: impl FnOnce(&mut Inner)) -> Self {
        let mut inner = (*self.inner).clone();
        change(&mut inner);
        Self {
            inner: Arc::new(inner),
        }
    }

    /// The state of the system.
    #[must_use]
    pub fn status(&self) -> &SystemStatus {
        &self.inner.status
    }

    /// The platform and its performance profile, detected at startup.
    #[must_use]
    pub fn platform(&self) -> &Platform {
        &self.inner.platform
    }

    /// Shortest interval between two updates of a state channel (profile parameter
    /// `interfaceUpdateIntervalMs`).
    pub(crate) fn interface_update_interval(&self) -> Duration {
        self.inner
            .platform
            .profile()
            .duration(Parameter::InterfaceUpdateIntervalMs)
    }

    /// The event bus producers publish to.
    #[must_use]
    pub fn event_bus(&self) -> &EventBus<ChannelEvent> {
        &self.inner.bus
    }

    /// The same context serving the configuration resources with these services.
    #[must_use]
    pub fn with_config(self, config: ConfigServices) -> Self {
        self.rebuild(|inner| inner.config = config)
    }

    /// The same context serving the satellite resources from this manager. The resources also
    /// need the configuration services ([`ApiContext::with_config`]): the selection is saved
    /// through the configuration manager.
    #[must_use]
    pub fn with_satellites(self, satellites: Arc<SatelliteManager>) -> Self {
        self.rebuild(|inner| inner.satellites = Some(satellites))
    }

    pub(crate) fn satellites(&self) -> Option<&Arc<SatelliteManager>> {
        self.inner.satellites.as_ref()
    }

    /// The same context serving the plugin resources from this registry (task 164); without it
    /// they answer `api.not_implemented`.
    #[must_use]
    pub fn with_plugins(self, plugins: Arc<PluginRegistry>) -> Self {
        self.rebuild(|inner| inner.plugins = Some(plugins))
    }

    pub(crate) fn plugins(&self) -> Option<&Arc<PluginRegistry>> {
        self.inner.plugins.as_ref()
    }

    /// The same with the IQ recordings (task 064): without them the recording resources answer
    /// `api.not_implemented`.
    #[must_use]
    pub fn with_recordings(self, recordings: swr_dsp::recording::Recordings) -> Self {
        self.rebuild(|inner| inner.recordings = Some(recordings))
    }

    /// The same with the logging system (task 156): the log resources and the `logs.entries`
    /// channel. `buffer` is the recent-entries buffer of the log handle; `directory` holds the log
    /// files the history reads (`None` when file output is off: only the buffer is searched).
    /// Without it they answer `api.not_implemented`.
    #[must_use]
    pub fn with_logs(
        self,
        buffer: Arc<swr_logging::RecentBuffer>,
        directory: Option<std::path::PathBuf>,
    ) -> Self {
        self.rebuild(|inner| {
            inner.logs = Some(crate::logs::LogServices::new(buffer, directory));
            attach_logs(inner);
        })
    }

    pub(crate) fn logs(&self) -> Option<&crate::logs::LogServices> {
        self.inner.logs.as_ref()
    }

    /// The same with the spectrum service (task 048): the `spectrum.frames` channel and the
    /// spectrum resources of the devices. Without it they answer `api.not_implemented`.
    #[must_use]
    pub fn with_spectrum(self, spectrum: swr_dsp::spectrum::Spectrum) -> Self {
        self.rebuild(|inner| {
            inner.spectrum = Some(spectrum);
            attach_spectrum(inner);
        })
    }

    pub(crate) fn spectrum(&self) -> Option<&swr_dsp::spectrum::Spectrum> {
        self.inner.spectrum.as_ref()
    }

    /// The same with the pipeline instances (task 074): without them the pipeline resources
    /// answer `api.not_implemented`.
    #[must_use]
    pub fn with_pipelines(self, pipelines: swr_pipeline::InstanceManager) -> Self {
        self.rebuild(|inner| inner.pipelines = Some(pipelines))
    }

    pub(crate) fn pipelines(&self) -> Option<&swr_pipeline::InstanceManager> {
        self.inner.pipelines.as_ref()
    }

    /// The same with the constellation of the running pipeline (task 228): the
    /// `pipelines.constellation` channel. Without it the channel never sends a message.
    #[must_use]
    pub fn with_constellation(self, source: Arc<dyn crate::ws::ConstellationSource>) -> Self {
        self.rebuild(|inner| inner.constellation = Some(source))
    }

    pub(crate) fn constellation(&self) -> Option<&Arc<dyn crate::ws::ConstellationSource>> {
        self.inner.constellation.as_ref()
    }

    /// The same with the signal chain of the pipelines (task 413): the chain resource and the
    /// `pipelines.chain` channel. Without it the resource answers `501` and the channel never
    /// sends a message.
    #[must_use]
    pub fn with_chain(self, source: Arc<dyn crate::chain::ChainSource>) -> Self {
        self.rebuild(|inner| inner.chain = Some(source))
    }

    pub(crate) fn chain(&self) -> Option<&Arc<dyn crate::chain::ChainSource>> {
        self.inner.chain.as_ref()
    }

    /// The same with the product store (task 087): the storage status resource. Without it the
    /// resource answers `api.not_implemented`. `data_dir` is the data root it reports.
    #[must_use]
    pub fn with_storage(
        self,
        store: swr_storage::ProductStore,
        data_dir: std::path::PathBuf,
    ) -> Self {
        self.rebuild(|inner| {
            inner.storage = Some(crate::storage::StorageServices { store, data_dir });
        })
    }

    /// The time zone of the server, as the system names it.
    #[must_use]
    pub fn with_time_zone(self, time_zone: Option<String>) -> Self {
        self.rebuild(|inner| inner.time_zone = time_zone)
    }

    /// The same with the image index (task 088): the product resources and the `products.indexed`
    /// channel. Without it they answer `api.not_implemented`. `database` serves the queries.
    #[must_use]
    pub fn with_images(
        self,
        index: swr_image::ImageIndex,
        database: swr_storage::db::Database,
    ) -> Self {
        self.rebuild(|inner| {
            inner.images = Some(crate::products::ImageServices {
                index,
                database,
                downloads: std::sync::Arc::new(tokio::sync::Semaphore::new(
                    crate::export::MAX_DOWNLOADS,
                )),
            });
        })
    }

    /// The same with the reception history (task 170): the reception resources and the
    /// `receptions.history` channel. Without it they answer `api.not_implemented`. `database`
    /// serves the queries and `events` carries the notices of the recorder.
    #[must_use]
    pub fn with_receptions(
        self,
        database: swr_storage::db::Database,
        events: swr_core::EventBus<swr_storage::receptions::ReceptionEvent>,
    ) -> Self {
        self.rebuild(|inner| {
            inner.receptions = Some(crate::receptions::ReceptionServices::new(database, events));
        })
    }

    /// The same with the text search (task 378): the composite search over the text database of
    /// the received text, its saved filters and its export. Without it the resources answer
    /// `api.not_implemented`. `database` keeps the saved filters.
    #[must_use]
    pub fn with_text_search(
        self,
        index: swr_storage::text_index::TextIndex,
        database: swr_storage::db::Database,
    ) -> Self {
        self.with_text_search_limits(
            index,
            database,
            crate::text_search::TextSearchLimits::default(),
        )
    }

    /// [`with_text_search`](Self::with_text_search) with other time and concurrency limits.
    #[must_use]
    pub fn with_text_search_limits(
        self,
        index: swr_storage::text_index::TextIndex,
        database: swr_storage::db::Database,
        limits: crate::text_search::TextSearchLimits,
    ) -> Self {
        self.rebuild(|inner| {
            inner.text_search = Some(crate::text_search::TextSearchServices::new(
                index, database, limits,
            ));
        })
    }

    /// The same with the alert history (task 315): the alert resources and the `alerts.events`
    /// channel. Without it they answer `api.not_implemented`. `database` serves the queries and
    /// `events` carries the records of the evaluation.
    #[must_use]
    pub fn with_alerts(
        self,
        database: swr_storage::db::Database,
        events: swr_core::EventBus<swr_alert::AlertEvent>,
    ) -> Self {
        self.rebuild(|inner| {
            inner.alerts = Some(crate::alerts::AlertServices { database, events });
        })
    }

    /// The same with the delivery channels of the alerts (task 318): their resources. Without them
    /// they answer `api.not_implemented`.
    #[must_use]
    pub fn with_alert_delivery(
        self,
        delivery: Arc<dyn crate::alert_channels::AlertDelivery>,
    ) -> Self {
        self.rebuild(|inner| inner.alert_delivery = Some(delivery))
    }

    pub(crate) fn alert_delivery(&self) -> Option<Arc<dyn crate::alert_channels::AlertDelivery>> {
        self.inner.alert_delivery.clone()
    }

    /// The same with the reception quality history (task 226): the quality resources. Without it
    /// they answer `api.not_implemented`. `database` serves the queries.
    #[must_use]
    pub fn with_quality(
        self,
        database: swr_storage::db::Database,
        store: swr_monitor::QualityStore,
    ) -> Self {
        self.rebuild(|inner| {
            inner.quality = Some(crate::quality::QualityServices { database, store });
        })
    }

    /// The same with the metrics history (task 406): the `metrics` resources. Without it they
    /// answer `501 api.not_implemented`.
    #[must_use]
    pub fn with_metrics(self, metrics: swr_monitor::MetricsHistory) -> Self {
        self.rebuild(|inner| inner.metrics = Some(metrics))
    }

    pub(crate) fn metrics(&self) -> Option<&swr_monitor::MetricsHistory> {
        self.inner.metrics.as_ref()
    }

    pub(crate) fn quality(&self) -> Option<&crate::quality::QualityServices> {
        self.inner.quality.as_ref()
    }

    /// The same with the antenna alignment log (task 114): the alignment log resources. Without it
    /// they answer `api.not_implemented`; the alignment signal resource needs no store.
    #[must_use]
    pub fn with_alignment(self, database: swr_storage::db::Database) -> Self {
        self.rebuild(|inner| {
            inner.alignment = Some(crate::alignment::AlignmentServices { database });
        })
    }

    /// The same with the store of the interface preferences of each user (task 407). Without it the
    /// `preferences/ui` resources answer `api.not_implemented`.
    #[must_use]
    pub fn with_ui_preferences(self, database: swr_storage::db::Database) -> Self {
        self.rebuild(|inner| {
            inner.ui_preferences = Some(crate::preferences::PreferencesServices { database });
        })
    }

    pub(crate) fn ui_preferences(&self) -> Option<&crate::preferences::PreferencesServices> {
        self.inner.ui_preferences.as_ref()
    }

    pub(crate) fn alignment(&self) -> Option<&crate::alignment::AlignmentServices> {
        self.inner.alignment.as_ref()
    }

    /// The same context with the orbital data resources (task 110): the store of the elements and,
    /// when this build can fetch from the network, the HTTP client the refresh uses. Without a
    /// client the refresh says so (`orbital.fetch_unavailable`) and the upload still works;
    /// without the store the resources answer `api.not_implemented`.
    #[must_use]
    pub fn with_orbital(
        self,
        database: swr_storage::db::Database,
        fetcher: Option<std::sync::Arc<dyn swr_satellite::Fetcher>>,
    ) -> Self {
        self.rebuild(|inner| {
            inner.orbital = Some(crate::orbital::OrbitalServices::new(database, fetcher));
        })
    }

    /// The same context with the World Magnetic Model of the station: the model kept in
    /// `directory` (read now) and the HTTP client its update downloads with.
    #[must_use]
    pub fn with_magnetic(
        self,
        directory: std::path::PathBuf,
        fetcher: Option<std::sync::Arc<dyn swr_satellite::Fetcher>>,
    ) -> Self {
        let services = Arc::new(crate::magnetic::MagneticServices::open(directory, fetcher));
        self.rebuild(|inner| inner.magnetic = Some(services))
    }

    pub(crate) fn alignment_phone(&self) -> &crate::alignment_phone::AlignmentPhone {
        &self.inner.alignment_phone
    }

    pub(crate) fn magnetic(&self) -> Option<&crate::magnetic::MagneticServices> {
        self.inner.magnetic.as_deref()
    }

    pub(crate) fn orbital(&self) -> Option<&crate::orbital::OrbitalServices> {
        self.inner.orbital.as_ref()
    }

    /// The same with the retention (task 171): the retention resources. Without it they answer
    /// `api.not_implemented`.
    #[must_use]
    pub fn with_retention(self, retention: swr_storage::retention::Retention) -> Self {
        self.rebuild(|inner| inner.retention = Some(retention))
    }

    pub(crate) fn retention(&self) -> Option<&swr_storage::retention::Retention> {
        self.inner.retention.as_ref()
    }

    /// The same with the backups (task 030): the backup resources. Without them they answer
    /// `api.not_implemented`.
    #[must_use]
    pub fn with_backups(self, backups: swr_storage::backup::Backups) -> Self {
        self.rebuild(|inner| inner.backups = Some(backups))
    }

    pub(crate) fn backups(&self) -> Option<&swr_storage::backup::Backups> {
        self.inner.backups.as_ref()
    }

    /// The same with the recovery reports (task 158). Without it the list is empty and the
    /// acknowledgement answers `api.not_implemented`.
    #[must_use]
    pub fn with_recovery(self, recovery: crate::recovery::RecoveryServices) -> Self {
        self.rebuild(|inner| inner.recovery = Some(recovery))
    }

    pub(crate) fn recovery(&self) -> Option<&crate::recovery::RecoveryServices> {
        self.inner.recovery.as_ref()
    }

    /// The same with the product types the receiving plugin can deliver (task 257), for the
    /// retention form: it lists them with the types present in the store, grouped as images and
    /// other.
    #[must_use]
    pub fn with_product_types(self, types: Vec<ProductTypeInfo>) -> Self {
        self.rebuild(|inner| inner.product_types = Arc::new(types))
    }

    pub(crate) fn product_types(&self) -> &[ProductTypeInfo] {
        &self.inner.product_types
    }

    /// The same with the runner of the automatic enhanced products (task 249): its state, its
    /// counters and the back-fill. Without it the rules can still be read and edited (they are
    /// configuration), and the state and the back-fill answer `api.not_implemented`.
    #[must_use]
    pub fn with_enhanced_products(self, runner: swr_image::AutoProducts) -> Self {
        self.rebuild(|inner| inner.products = Some(runner))
    }

    pub(crate) fn enhanced_products(&self) -> Option<&swr_image::AutoProducts> {
        self.inner.products.as_ref()
    }

    pub(crate) fn alerts(&self) -> Option<&crate::alerts::AlertServices> {
        self.inner.alerts.as_ref()
    }

    pub(crate) fn receptions(&self) -> Option<&crate::receptions::ReceptionServices> {
        self.inner.receptions.as_ref()
    }

    pub(crate) fn text_search(&self) -> Option<&crate::text_search::TextSearchServices> {
        self.inner.text_search.as_ref()
    }

    /// The same with the product catalogs of the plugins (task 218). Without them the catalog
    /// resource lists every value undescribed.
    #[must_use]
    pub fn with_catalogs(self, catalogs: Arc<swr_image::CatalogSet>) -> Self {
        self.rebuild(|inner| inner.catalogs = catalogs)
    }

    pub(crate) fn catalogs(&self) -> &swr_image::CatalogSet {
        &self.inner.catalogs
    }

    pub(crate) fn images(&self) -> Option<&crate::products::ImageServices> {
        self.inner.images.as_ref()
    }

    pub(crate) fn storage(&self) -> Option<&crate::storage::StorageServices> {
        self.inner.storage.as_ref()
    }

    /// The same with the SDR device resources (task 204): without them they answer
    /// `api.not_implemented`.
    #[must_use]
    pub fn with_sdr(self, sdr: SdrServices) -> Self {
        self.rebuild(|inner| inner.sdr = Some(sdr))
    }

    pub(crate) fn sdr(&self) -> Option<&SdrServices> {
        self.inner.sdr.as_ref()
    }

    /// The device entries of the configuration, by identifier; empty without a configuration
    /// manager.
    pub(crate) fn configured_devices(
        &self,
    ) -> std::collections::BTreeMap<String, swr_config::SdrDevice> {
        self.inner
            .config
            .manager
            .as_ref()
            .map(|manager| manager.snapshot().settings().sdr.devices.clone())
            .unwrap_or_default()
    }

    pub(crate) fn recordings(&self) -> Option<&swr_dsp::recording::Recordings> {
        self.inner.recordings.as_ref()
    }

    pub(crate) fn config(&self) -> &ConfigServices {
        &self.inner.config
    }

    /// The monitor the monitoring resources and the `monitor.snapshot` channel read.
    #[must_use]
    pub fn monitor(&self) -> &Monitor {
        &self.inner.monitor
    }

    /// The WebSocket hub.
    #[must_use]
    pub fn hub(&self) -> &Hub {
        &self.inner.hub
    }

    pub(crate) fn limits(&self) -> &ApiLimits {
        &self.inner.limits
    }

    pub(crate) fn access(&self) -> &AccessPolicy {
        &self.inner.access
    }

    pub(crate) fn assets(&self) -> &dyn AssetSource {
        self.inner.assets.as_ref()
    }
}

/// Formats a time as RFC 3339 in UTC with millisecond precision and a `Z`
/// (`2026-11-10T14:03:07.120Z`).
#[must_use]
pub fn format_time(time: SystemTime) -> String {
    let moment = time::OffsetDateTime::from(time);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        moment.year(),
        u8::from(moment.month()),
        moment.day(),
        moment.hour(),
        moment.minute(),
        moment.second(),
        moment.millisecond()
    )
}

/// Body of `GET /api/external/v1/status`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ExternalStatus {
    state: StateBody,
    version: &'static str,
    started_at: String,
    uptime_seconds: u64,
    now: String,
}

/// Body of `GET /api/v1/system/info`. Values that cannot be determined are `null`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfo {
    name: &'static str,
    version: &'static str,
    build: BuildBody,
    state: StateBody,
    start_time: String,
    uptime_seconds: u64,
    os: OsBody,
    architecture: &'static str,
    hardware_model: Option<String>,
    /// IANA name of the time zone of the server; `null` when the system does not tell.
    time_zone: Option<String>,
}

#[derive(Debug, Serialize)]
struct BuildBody {
    number: u64,
    revision: &'static str,
    kind: &'static str,
}

#[derive(Debug, Serialize)]
struct StateBody {
    state: &'static str,
    reason: Option<ReasonBody>,
    since: String,
}

#[derive(Debug, Serialize)]
struct ReasonBody {
    code: String,
    message: String,
}

#[derive(Debug, Serialize)]
struct OsBody {
    name: Option<String>,
    version: Option<String>,
}

/// Data of the `system.status` channel: the state of the system and the uptime.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemStatusData {
    state: StateBody,
    uptime_seconds: u64,
}

impl ApiContext {
    fn state_body(&self) -> StateBody {
        let (state, since) = self.inner.status.get();
        StateBody {
            state: state.name(),
            reason: state.reason().map(|reason| ReasonBody {
                code: reason.code().to_owned(),
                message: reason.message().to_owned(),
            }),
            since: format_time(since),
        }
    }

    /// The data of the `system.status` channel at this moment: the same source as
    /// [`ApiContext::system_info`].
    #[must_use]
    pub fn system_status_data(&self) -> SystemStatusData {
        SystemStatusData {
            state: self.state_body(),
            uptime_seconds: self.inner.clock.uptime().as_secs(),
        }
    }

    /// The answer of `GET /api/external/v1/status` (task 364): the state, the version and the times,
    /// and nothing of the hardware, the system or the build.
    #[must_use]
    pub(crate) fn external_status(&self) -> ExternalStatus {
        let inner = &*self.inner;
        ExternalStatus {
            state: self.state_body(),
            version: inner.build.semver(),
            started_at: format_time(inner.started_at),
            uptime_seconds: inner.clock.uptime().as_secs(),
            now: format_time(SystemTime::now()),
        }
    }

    /// The system information at this moment.
    #[must_use]
    pub fn system_info(&self) -> SystemInfo {
        let inner = &*self.inner;
        let platform = inner.platform.description().info();
        SystemInfo {
            name: swr_core::APP_NAME,
            version: inner.build.semver(),
            build: BuildBody {
                number: inner.build.build(),
                revision: inner.build.revision(),
                kind: inner.build.kind().name(),
            },
            state: self.state_body(),
            start_time: format_time(inner.started_at),
            uptime_seconds: inner.clock.uptime().as_secs(),
            os: OsBody {
                name: platform.os_name().map(str::to_owned),
                version: platform.os_version().map(str::to_owned),
            },
            architecture: platform.architecture(),
            hardware_model: platform.hardware_model().map(str::to_owned),
            time_zone: inner.time_zone.clone(),
        }
    }
}

/// `GET /api/v1/system/info`: public while authentication does not exist.
pub(crate) async fn system_info(State(context): State<ApiContext>) -> Response {
    json_response(StatusCode::OK, &context.system_info())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    #[test]
    fn times_are_rfc_3339_utc_with_milliseconds() {
        assert_eq!(format_time(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
        let time = UNIX_EPOCH + Duration::from_millis(1_762_783_387_120);
        assert_eq!(format_time(time), "2025-11-10T14:03:07.120Z");
        let sub_millisecond = UNIX_EPOCH + Duration::new(1, 999_999);
        assert_eq!(format_time(sub_millisecond), "1970-01-01T00:00:01.000Z");
    }

    #[test]
    fn status_can_be_changed_and_read_back() {
        let status = SystemStatus::new(StandardState::Initializing, UNIX_EPOCH);
        assert_eq!(status.get().0, StandardState::Initializing);
        let later = UNIX_EPOCH + Duration::from_secs(5);
        status.set(StandardState::Running, later);
        assert_eq!(status.get(), (StandardState::Running, later));
    }

    #[test]
    fn system_clock_counts_from_creation() {
        let clock = SystemClock::start();
        std::thread::sleep(Duration::from_millis(20));
        assert!(clock.uptime() >= Duration::from_millis(20));
    }
}
