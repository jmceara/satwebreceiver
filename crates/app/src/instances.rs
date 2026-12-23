// SPDX-License-Identifier: GPL-3.0-or-later

//! Pipeline instances at the composition root (task 074): the `pipelines.instances` option of the
//! configuration becomes the instances of the manager, the sample rate of a source is read from
//! the connection manager, parameter values changed from the interface are stored through the
//! configuration manager, and the instances marked `autostart` are started once their source is
//! connected, so that reception runs unattended from `satwebreceiver.json` alone. A failure to
//! start is logged with its reason and leaves the instance in `Error`; it never stops the
//! application. A saved `pipelines.instances` is applied without a restart (task 232): the same
//! service follows the configuration changes and reconciles the manager with the saved list.
//!
//! A source another client controls (a read-only `SpyServer`, ADR-034 decision 5 a, task 284): an
//! instance refused with `pipeline.source_read_only` keeps waiting and is tried again every
//! [`READ_ONLY_RETRY`]; when that client retunes or changes the rate of a source an instance runs
//! on, the service runs the source preparer again and the refused instance stops with that code,
//! then waits the same way.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use swr_config::{ConfigError, ConfigManager, PipelineInstance, PipelineParameter, Real};
use swr_core::{
    ConfigurationChanged, PerformanceProfile, Service, ServiceError, ShutdownSignal, Subscription,
};
use swr_device::{ConnectionEvent, ConnectionManager, DeviceId, Lifecycle};
use swr_pipeline::{
    InstanceManager, InstanceSpec, Pipelines, RateProbe, SinkFactory, SourceConnector,
    SourcePreparer, StageRegistry, StageValues, ValuesSink,
};
use swr_plugin::{ParameterValue, PluginRegistry};

/// Longest wait, at startup, for the source of an `autostart` instance to be connected.
const STARTUP_WAIT: Duration = Duration::from_secs(120);
/// Interval of the checks while waiting.
const STARTUP_POLL: Duration = Duration::from_millis(250);
/// Attempts to store changed values when the configuration keeps changing.
const SAVE_ATTEMPTS: usize = 5;
/// Configuration changes waiting to be read; only "something changed" matters, the document is
/// read from the current snapshot.
const CHANGE_QUEUE: usize = 8;
/// Refusal of a source another client controls: the instance waits for it (ADR-034 decision 5 a).
const SOURCE_READ_ONLY: &str = "pipeline.source_read_only";
/// Interval of the new attempts of an instance waiting for a read-only source.
const READ_ONLY_RETRY: Duration = Duration::from_secs(2);
/// Connection events waiting to be read by the read-only watch; a lost one means "check every
/// connected device".
const EVENT_QUEUE: usize = 64;

fn value_of(parameter: &PipelineParameter) -> ParameterValue {
    match parameter {
        PipelineParameter::Bool(b) => ParameterValue::Bool(*b),
        PipelineParameter::Integer(i) => ParameterValue::Integer(*i),
        PipelineParameter::Float(r) => ParameterValue::Float(r.0),
        PipelineParameter::Text(t) => ParameterValue::Text(t.clone()),
    }
}

fn parameter_of(value: &ParameterValue) -> PipelineParameter {
    match value {
        ParameterValue::Bool(b) => PipelineParameter::Bool(*b),
        ParameterValue::Integer(i) => PipelineParameter::Integer(*i),
        ParameterValue::Float(f) => PipelineParameter::Float(Real(*f)),
        ParameterValue::Text(t) => PipelineParameter::Text(t.clone()),
    }
}

/// The instance of the manager that a configured entry describes, with the stage parameters its
/// satellite profile gives (the transmission mode of a Meteor LRPT instance, task 291).
#[must_use]
pub fn spec_of(name: &str, instance: &PipelineInstance) -> InstanceSpec {
    let mut spec = configured_spec(name, instance);
    crate::meteor_lrpt::apply_profile_mode(&mut spec);
    spec
}

/// The instance exactly as configured.
fn configured_spec(name: &str, instance: &PipelineInstance) -> InstanceSpec {
    InstanceSpec {
        name: name.to_owned(),
        plugin: instance.plugin.clone(),
        pipeline: instance.pipeline.clone(),
        source: instance.source.device_id(),
        satellite: instance.satellite.clone(),
        parameters: instance
            .parameters
            .iter()
            .map(|(stage, values)| {
                (
                    stage.clone(),
                    values
                        .iter()
                        .map(|(key, value)| (key.clone(), value_of(value)))
                        .collect(),
                )
            })
            .collect(),
        autostart: instance.autostart,
    }
}

fn stored_parameters(
    values: &StageValues,
) -> BTreeMap<String, BTreeMap<String, PipelineParameter>> {
    values
        .iter()
        .map(|(stage, values)| {
            (
                stage.clone(),
                values
                    .iter()
                    .map(|(key, value)| (key.clone(), parameter_of(value)))
                    .collect(),
            )
        })
        .collect()
}

/// The sample rate of a source: that of the settings applied to its device, once the device is
/// connected.
pub fn rate_probe(connections: ConnectionManager) -> RateProbe {
    Arc::new(move |device: &str| {
        let id = DeviceId::parse(device)?;
        let state = connections.state(&id)?;
        if !matches!(state.lifecycle, Lifecycle::Connected | Lifecycle::Streaming) {
            return None;
        }
        let settings = connections.status(&id)?.settings?;
        #[allow(clippy::cast_precision_loss)] // sample rates are far below 2^53
        Some(settings.sample_rate.0 as f64)
    })
}

/// Opens a source for an instance that needs it (task 234, ADR-023): a device that discovery lists
/// and that is not connected is connected, with the settings stored for it, so that a reception
/// saved from the interface starts without a restart. A device in any other state (connecting,
/// connected, reconnecting, lost, failed) is left as it is: a failed open is not retried here.
pub fn source_connector(connections: ConnectionManager) -> SourceConnector {
    let rate = rate_probe(connections.clone());
    Arc::new(move |device: &str| {
        let Some(id) = DeviceId::parse(device) else {
            return false;
        };
        if rate(device).is_some() {
            return true;
        }
        match connections.connect_if_detected(&id) {
            Ok(true) => swr_logging::pipeline!(
                info,
                source = device,
                "source connected for a reception that needs it"
            ),
            Ok(false) => {}
            Err(error) => swr_logging::pipeline!(
                warn,
                source = device,
                code = error.code(),
                "the source of a reception could not be connected: {error}"
            ),
        }
        rate(device).is_some()
    })
}

/// Stores changed parameter values in `pipelines.instances.<name>.parameters`, atomically through
/// the configuration manager (retried when the revision is stale).
pub fn persistence(config: Arc<ConfigManager>) -> ValuesSink {
    Arc::new(move |name: &str, values: &StageValues| {
        for _ in 0..SAVE_ATTEMPTS {
            let snapshot = config.snapshot();
            let mut document = snapshot.settings().clone();
            let Some(entry) = document.pipelines.instances.get_mut(name) else {
                // Not a configured instance: nothing to store.
                return Ok(());
            };
            let stored = stored_parameters(values);
            if entry.parameters == stored {
                return Ok(());
            }
            entry.parameters = stored;
            match config.apply(snapshot.revision(), document) {
                Ok(_) => return Ok(()),
                Err(ConfigError::StaleRevision { .. }) => {}
                Err(error) => {
                    return Err(format!(
                        "the configuration was not written ({})",
                        error.code()
                    ));
                }
            }
        }
        Err("the configuration kept changing".to_owned())
    })
}

/// What the composition root injects into the instances (task 168): the stage factories (the
/// engine catalog and those of the plugins), the product sinks, and the preparation of a source
/// before a build (requirements of the receiver, tuning from the satellite profile).
pub struct Reception {
    /// Stage factories by kind.
    pub stages: StageRegistry,
    /// The product sink of an instance; without it a pipeline ending at the sink is refused.
    pub sinks: Option<SinkFactory>,
    /// The preparation of a source.
    pub prepare: Option<SourcePreparer>,
}

/// The manager of the application, holding the instances of the configuration. An instance the
/// plugins cannot support is logged and kept in `Error` (the manager records why).
pub fn manager(
    plugins: Arc<PluginRegistry>,
    profile: &PerformanceProfile,
    pipelines: Pipelines,
    connections: &ConnectionManager,
    configuration: &Arc<ConfigManager>,
    reception: Reception,
) -> InstanceManager {
    let mut manager = InstanceManager::new(
        plugins,
        reception.stages,
        profile.clone(),
        pipelines,
        rate_probe(connections.clone()),
    )
    .with_persistence(persistence(Arc::clone(configuration)))
    .with_source_connector(source_connector(connections.clone()));
    if let Some(sinks) = reception.sinks {
        manager = manager.with_sinks(sinks);
    }
    if let Some(prepare) = reception.prepare {
        manager = manager.with_source_preparer(prepare);
    }
    for (name, instance) in &configuration.startup().pipelines.instances {
        let spec = spec_of(name, instance);
        if let Err(error) = manager.add(spec) {
            swr_logging::pipeline!(
                warn,
                instance = name.as_str(),
                code = error.code,
                "the pipeline instance is not available: {error}"
            );
            continue;
        }
        if let Ok(view) = manager.view(name)
            && let Some(failure) = &view.last_error
        {
            swr_logging::pipeline!(
                warn,
                instance = name.as_str(),
                code = failure.code.as_str(),
                "the pipeline instance cannot be used: {}",
                failure.message
            );
        }
    }
    manager
}

/// The saved instances of a configuration document, as the manager takes them.
#[must_use]
pub fn saved_specs(settings: &swr_config::Settings) -> Vec<InstanceSpec> {
    settings
        .pipelines
        .instances
        .iter()
        .map(|(name, instance)| spec_of(name, instance))
        .collect()
}

/// Applies the saved `pipelines.instances` to the manager (task 232, ADR-023) and logs what
/// changed. Returns the added instances to start (`autostart`); `on_removed` is told the name of
/// each instance the saved configuration no longer has (task 342).
pub fn reconcile(
    manager: &InstanceManager,
    configuration: &ConfigManager,
    on_removed: &dyn Fn(&str),
) -> Vec<String> {
    let snapshot = configuration.snapshot();
    let report = manager.reconcile(saved_specs(snapshot.settings()));
    let diff = &report.diff;
    if !diff.is_empty() {
        swr_logging::pipeline!(
            info,
            "saved pipeline instances applied: added {:?}, changed {:?}, removed {:?}; \
             restart needed {:?}",
            diff.added,
            diff.changed,
            diff.removed,
            report.deferred
        );
    }
    for name in &diff.removed {
        on_removed(name);
    }
    for (name, error) in &report.refused {
        swr_logging::pipeline!(
            warn,
            instance = name.as_str(),
            code = error.code,
            "the saved pipeline instance is not registered: {error}"
        );
    }
    for name in &diff.added {
        if let Ok(view) = manager.view(name)
            && let Some(failure) = &view.last_error
        {
            swr_logging::pipeline!(
                warn,
                instance = name.as_str(),
                code = failure.code.as_str(),
                "the saved pipeline instance cannot be used: {}",
                failure.message
            );
        }
    }
    report.autostart
}

/// Starts the instances marked `autostart` once their source is connected, and applies each
/// saved `pipelines.instances` without a restart (task 232): an added instance marked
/// `autostart` is started once its source is connected, as at startup.
pub struct AutostartService {
    manager: InstanceManager,
    configuration: Arc<ConfigManager>,
    /// Taken when the service is created, so that no save is missed before it starts.
    changes: Option<Subscription<ConfigurationChanged>>,
    /// The connection manager and its events, for the sources another client controls.
    watch: Option<Watch>,
    /// Told the name of each instance a saved configuration removes.
    on_removed: Option<RemovedHook>,
    thread: Option<JoinHandle<()>>,
}

/// What the composition root does when a saved configuration removes an instance: it drops the
/// operating state recorded for it (task 342).
pub type RemovedHook = Arc<dyn Fn(&str) + Send + Sync>;

/// The read-only watch of the service.
struct Watch {
    connections: ConnectionManager,
    events: Subscription<ConnectionEvent>,
}

impl AutostartService {
    /// A service over `manager` following the saves of `configuration`.
    #[must_use]
    pub fn new(manager: InstanceManager, configuration: &Arc<ConfigManager>) -> Self {
        Self {
            manager,
            configuration: Arc::clone(configuration),
            changes: Some(configuration.events().subscribe(CHANGE_QUEUE)),
            watch: None,
            on_removed: None,
            thread: None,
        }
    }

    /// The same service telling `hook` the name of each instance a saved configuration removes.
    /// Call before the service starts.
    #[must_use]
    pub fn with_removed_hook(mut self, hook: RemovedHook) -> Self {
        self.on_removed = Some(hook);
        self
    }

    /// The same service watching the settings of the sources another client controls
    /// (ADR-034 decision 5 a): a running instance they no longer suit is stopped with
    /// `pipeline.source_read_only` and waits. Call before the service starts.
    #[must_use]
    pub fn with_read_only_watch(mut self, connections: &ConnectionManager) -> Self {
        self.watch = Some(Watch {
            events: connections.events().subscribe(EVENT_QUEUE),
            connections: connections.clone(),
        });
        self
    }
}

/// Starts instance `name` and logs the outcome; the code of a refusal.
fn start_instance(manager: &InstanceManager, name: &str, when: &str) -> Option<&'static str> {
    match manager.start(name) {
        Ok(()) => {
            swr_logging::pipeline!(info, instance = name, "pipeline instance started {when}");
            None
        }
        Err(error) => {
            swr_logging::pipeline!(
                warn,
                instance = name,
                code = error.code,
                "the pipeline instance did not start {when}: {error}"
            );
            Some(error.code)
        }
    }
}

/// An instance waiting for its source before its automatic start.
struct Waiting {
    name: String,
    deadline: Instant,
    when: &'static str,
    /// Refused by a source another client controls: tried again at this time, with no deadline.
    read_only_retry: Option<Instant>,
}

impl Waiting {
    fn read_only(name: String, now: Instant) -> Self {
        Self {
            name,
            deadline: now,
            when: "once its read-only source suited it",
            read_only_retry: Some(now + READ_ONLY_RETRY),
        }
    }
}

/// Whether instance `name` is still idle with the read-only refusal (the operator may have
/// started, changed or removed it meanwhile).
fn still_refused(manager: &InstanceManager, name: &str) -> bool {
    manager.view(name).is_ok_and(|view| {
        view.state.kind() == swr_pipeline::StateKind::Error
            && view
                .last_error
                .is_some_and(|error| error.code == SOURCE_READ_ONLY)
    })
}

/// One attempt for an instance waiting for a read-only source; whether it keeps waiting.
fn retry_read_only(manager: &InstanceManager, waiting: &mut Waiting, now: Instant) -> bool {
    let Some(due) = waiting.read_only_retry else {
        return false;
    };
    if now < due {
        return true;
    }
    if !still_refused(manager, &waiting.name) {
        return false;
    }
    match manager.start(&waiting.name) {
        Ok(()) => {
            swr_logging::pipeline!(
                info,
                instance = waiting.name.as_str(),
                "pipeline instance started {}",
                waiting.when
            );
            false
        }
        Err(error) if error.code == SOURCE_READ_ONLY => {
            waiting.read_only_retry = Some(now + READ_ONLY_RETRY);
            true
        }
        Err(error) => {
            swr_logging::pipeline!(
                warn,
                instance = waiting.name.as_str(),
                code = error.code,
                "the pipeline instance did not start {}: {error}",
                waiting.when
            );
            false
        }
    }
}

/// The devices whose settings changed since the last check, or every connected one when an event
/// was lost.
fn changed_devices(watch: &Watch) -> Vec<DeviceId> {
    let mut changed = Vec::new();
    let mut lost = false;
    while let Some(delivery) = watch.events.try_recv() {
        lost |= delivery.dropped > 0;
        if let ConnectionEvent::SettingsChanged { id, .. } = &delivery.event
            && !changed.contains(id)
        {
            changed.push(id.clone());
        }
    }
    if lost {
        return watch.connections.connected();
    }
    changed
}

/// Runs the source preparer again for the running instances on a read-only source whose settings
/// changed; each one refused is stopped by the manager and returned to wait.
fn check_read_only(manager: &InstanceManager, watch: &Watch, now: Instant) -> Vec<Waiting> {
    let mut refused = Vec::new();
    for id in changed_devices(watch) {
        if !watch
            .connections
            .device_status(&id)
            .is_ok_and(|status| status.read_only)
        {
            continue;
        }
        for view in manager.views() {
            if DeviceId::parse(&view.spec.source).as_ref() != Some(&id) {
                continue;
            }
            let name = view.spec.name;
            if let Some(error) = manager.revalidate_source(&name) {
                swr_logging::pipeline!(
                    warn,
                    instance = name.as_str(),
                    code = error.code,
                    "the pipeline instance stopped: {error}"
                );
                if error.code == SOURCE_READ_ONLY {
                    refused.push(Waiting::read_only(name, now));
                }
            }
        }
    }
    refused
}

fn run_autostart(
    manager: &InstanceManager,
    configuration: &ConfigManager,
    changes: &Subscription<ConfigurationChanged>,
    watch: Option<&Watch>,
    on_removed: Option<&(dyn Fn(&str) + Send + Sync)>,
    mut waiting: Vec<Waiting>,
    shutdown: &ShutdownSignal,
) {
    // A save between the startup document and this thread is applied too.
    let mut saved = true;
    while !shutdown.is_triggered() {
        while let Some(delivery) = changes.try_recv() {
            // A lost event still means that something changed.
            saved |= delivery.event.touches("pipelines") || delivery.dropped > 0;
        }
        if saved {
            saved = false;
            let deadline = Instant::now() + STARTUP_WAIT;
            for name in reconcile(manager, configuration, &|name| {
                if let Some(hook) = on_removed {
                    hook(name);
                }
            }) {
                waiting.retain(|w| w.name != name);
                waiting.push(Waiting {
                    name,
                    deadline,
                    when: "after the configuration was saved",
                    read_only_retry: None,
                });
            }
        }
        let now = Instant::now();
        if let Some(watch) = watch {
            for refused in check_read_only(manager, watch, now) {
                waiting.retain(|w| w.name != refused.name);
                waiting.push(refused);
            }
        }
        waiting.retain_mut(|w| {
            if shutdown.is_triggered() {
                return true;
            }
            if w.read_only_retry.is_some() {
                return retry_read_only(manager, w, now);
            }
            // A source that is listed and not connected is connected here (task 234); one that
            // is not listed yet is waited for. Past the deadline the start records why the
            // instance cannot run: the source is not ready. A source another client controls
            // that does not suit the instance makes it wait without a deadline.
            if manager.connect_source(&w.name) || now >= w.deadline {
                if start_instance(manager, &w.name, w.when) == Some(SOURCE_READ_ONLY) {
                    *w = Waiting::read_only(std::mem::take(&mut w.name), now);
                    return true;
                }
                false
            } else {
                true
            }
        });
        thread::sleep(STARTUP_POLL);
    }
}

impl Service for AutostartService {
    fn name(&self) -> &'static str {
        "pipeline-autostart"
    }

    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let deadline = Instant::now() + STARTUP_WAIT;
        let waiting: Vec<Waiting> = self
            .manager
            .autostart()
            .into_iter()
            .map(|name| Waiting {
                name,
                deadline,
                when: "at startup",
                read_only_retry: None,
            })
            .collect();
        let Some(changes) = self.changes.take() else {
            return Ok(());
        };
        let manager = self.manager.clone();
        let configuration = Arc::clone(&self.configuration);
        let watch = self.watch.take();
        let on_removed = self.on_removed.take();
        let handle = thread::Builder::new()
            .name("swr-pipeline-start".to_owned())
            .spawn(move || {
                run_autostart(
                    &manager,
                    &configuration,
                    &changes,
                    watch.as_ref(),
                    on_removed.as_deref(),
                    waiting,
                    &shutdown,
                );
            })
            .map_err(|e| ServiceError::new(format!("pipeline startup thread: {e}")))?;
        self.thread = Some(handle);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use swr_config::{PipelineSource, Settings, Validator};
    use swr_core::EventBus;

    use super::*;

    fn configured() -> PipelineInstance {
        PipelineInstance {
            plugin: "p".to_owned(),
            pipeline: "q".to_owned(),
            source: PipelineSource::File("noaa19.raw".to_owned()),
            satellite: Some("noaa-19".to_owned()),
            parameters: BTreeMap::from([(
                "filter".to_owned(),
                BTreeMap::from([
                    (
                        "passband_hz".to_owned(),
                        PipelineParameter::Float(Real(50_000.0)),
                    ),
                    ("taps".to_owned(), PipelineParameter::Integer(31)),
                    ("fast".to_owned(), PipelineParameter::Bool(true)),
                    ("mode".to_owned(), PipelineParameter::Text("a".to_owned())),
                ]),
            )]),
            autostart: true,
            pass_gate: None,
        }
    }

    #[test]
    fn a_configured_instance_becomes_a_spec_and_its_values_round_trip() {
        let spec = spec_of("replay", &configured());
        assert_eq!(spec.name, "replay");
        assert_eq!(spec.source, "file:sn:noaa19.raw");
        assert!(spec.autostart);
        assert_eq!(
            spec.parameters["filter"]["passband_hz"],
            ParameterValue::Float(50_000.0)
        );
        assert_eq!(stored_parameters(&spec.parameters), configured().parameters);
    }

    #[test]
    fn changed_values_are_stored_in_the_configuration_and_only_for_a_configured_instance() {
        let mut settings = Settings::default();
        settings
            .pipelines
            .instances
            .insert("replay".to_owned(), configured());
        let config = Arc::new(ConfigManager::with_validator(
            settings,
            EventBus::new(),
            Validator::default(),
        ));
        let sink = persistence(Arc::clone(&config));
        let mut values = StageValues::new();
        values
            .entry("filter".to_owned())
            .or_default()
            .insert("passband_hz".to_owned(), ParameterValue::Float(40_000.0));
        sink("replay", &values).unwrap();
        let snapshot = config.snapshot();
        let stored = &snapshot.settings().pipelines.instances["replay"].parameters;
        assert_eq!(
            stored["filter"]["passband_hz"],
            PipelineParameter::Float(Real(40_000.0))
        );
        // The same values again write nothing.
        let revision = config.snapshot().revision();
        sink("replay", &values).unwrap();
        assert_eq!(config.snapshot().revision(), revision);
        // An instance that is not in the configuration has nothing to store.
        sink("elsewhere", &values).unwrap();
        assert_eq!(config.snapshot().revision(), revision);
    }
}
