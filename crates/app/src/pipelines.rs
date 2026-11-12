// SPDX-License-Identifier: GPL-3.0-or-later

//! Pipelines at the composition root (task 070): the engine knows no device, so this module binds
//! each pipeline's source to a `processing` subscription of its device (queue sized by
//! `processingQueueCapacity`, stream started when needed), and stops every pipeline in the shutdown
//! sequence, after the acquisition (`docs/architecture/threading.md#shutdown-order`). Pipelines are
//! created by the satellite integration (task 168) and the management interface (task 074).

use std::sync::Arc;

use swr_core::{
    Parameter, PerformanceProfile, Service, ServiceError, ShutdownSignal, ThreadManager,
};
use swr_device::{ConnectionError, ConnectionManager, ConsumerClass, DeviceId, SubscriberSpec};
use swr_pipeline::{CommandOutcome, DEFAULT_STOP_DEADLINE, Pipelines, SourceOpener};

/// Name of a pipeline's subscription in the acquisition status.
pub const SUBSCRIBER: &str = "pipeline";

/// The source of a pipeline fed by `device`: at each start, a `processing` subscription of
/// `capacity` blocks, with the stream started when it is not running.
pub fn source(connections: ConnectionManager, device: String, capacity: usize) -> SourceOpener {
    Box::new(move || {
        let id = DeviceId::parse(&device)
            .ok_or_else(|| Box::new(swr_core::Error::from(ConnectionError::NotListed)))?;
        let receiver = connections
            .subscribe(
                &id,
                &SubscriberSpec::new(SUBSCRIBER, ConsumerClass::Processing, capacity),
            )
            .map_err(|e| Box::new(swr_core::Error::from(e)))?;
        match connections.start_stream(&id) {
            Ok(()) | Err(ConnectionError::StreamBusy) => {}
            Err(error) => return Err(Box::new(swr_core::Error::from(error))),
        }
        Ok(receiver)
    })
}

/// The pipelines of the application: their threads through `threads`, their sources from the
/// connection manager.
pub fn registry(
    connections: &ConnectionManager,
    profile: &PerformanceProfile,
    threads: ThreadManager,
) -> Pipelines {
    let capacity = profile.count(Parameter::ProcessingQueueCapacity);
    let connections = connections.clone();
    Pipelines::new(
        threads,
        Arc::new(move |device: &str| source(connections.clone(), device.to_owned(), capacity)),
    )
}

/// Stops every pipeline at shutdown, each within [`DEFAULT_STOP_DEADLINE`], and logs how.
pub struct PipelineService {
    pipelines: Pipelines,
}

impl PipelineService {
    /// A service over `pipelines`.
    #[must_use]
    pub fn new(pipelines: Pipelines) -> Self {
        Self { pipelines }
    }
}

impl Service for PipelineService {
    fn name(&self) -> &'static str {
        "pipelines"
    }

    fn start(&mut self, _shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        Ok(())
    }

    fn stop(&mut self) {
        for (device, result) in self.pipelines.shutdown_all(DEFAULT_STOP_DEADLINE) {
            match result {
                Ok(CommandOutcome::Stopped(report)) if report.graceful => swr_logging::pipeline!(
                    info,
                    device = device.as_str(),
                    left_in_source = report.left_in_source,
                    "pipeline stopped"
                ),
                Ok(CommandOutcome::Stopped(report)) => swr_logging::pipeline!(
                    warn,
                    device = device.as_str(),
                    discarded = report.discarded,
                    stragglers = report.stragglers.len(),
                    "pipeline stopped after its drain deadline"
                ),
                Ok(_) => {}
                Err(error) => swr_logging::pipeline!(
                    warn,
                    device = device.as_str(),
                    code = error.code(),
                    "pipeline did not stop: {error}"
                ),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use swr_core::{
        EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo, ProfileOverrides,
    };
    use swr_device::{ConnectionSettings, DeviceManager, DiscoverySettings, DriverSource};
    use swr_pipeline::{Command, ExecutionPlan, PlacementPolicy, StageRegistry, StageValues};
    use swr_plugin::{
        CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity, LinkDescriptor,
        PipelineDescriptor, PortDescriptor, StageDescriptor, Version,
    };

    use super::*;

    fn unconnected() -> ConnectionManager {
        let devices = DeviceManager::new(
            DriverSource::registry(),
            DiscoverySettings::default(),
            EventBus::new(),
        );
        ConnectionManager::new(devices, ConnectionSettings::default(), None)
    }

    #[test]
    fn an_unknown_device_is_refused_at_start() {
        let mut opener = source(unconnected(), "no device".to_owned(), 4);
        assert!(opener().is_err());
    }

    /// The running pipelines with real devices are tested in `tests/pipeline.rs` (only
    /// `swr-device` may connect a device from a source file of `src/`).
    #[test]
    fn the_registry_binds_the_device_and_the_service_removes_every_pipeline() {
        let platform = Platform::from_description(
            PlatformDescription::from_identification(PlatformInfo::detect(), OsFamily::Linux),
            &ProfileOverrides::new(),
        );
        let pipelines = registry(&unconnected(), platform.profile(), ThreadManager::new());
        let graph = swr_pipeline::validate(&PipelineDescriptor {
            id: "app-registry".to_owned(),
            name: "Registry".to_owned(),
            version: Version::new(1, 0, 0),
            contract_version: CONTRACT_VERSION,
            stages: vec![StageDescriptor {
                id: "convert".to_owned(),
                kind: "engine.convert".to_owned(),
                inputs: vec![PortDescriptor::new("in", DataKind::Iq)],
                outputs: Vec::new(),
            }],
            links: vec![LinkDescriptor::new(
                Endpoint::Source,
                Endpoint::stage("convert", "in"),
                LinkCapacity::Class(CapacityClass::Processing),
            )],
        })
        .unwrap_or_else(|e| panic!("{:?}", e.issues()));
        let instance = swr_pipeline::build(
            &swr_pipeline::BuildRequest {
                graph: &graph,
                values: &StageValues::new(),
                profile: platform.profile(),
                source_rate: 250_000.0,
            },
            &StageRegistry::with_catalog(),
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let plan = ExecutionPlan::new(
            &graph,
            platform.profile(),
            PlacementPolicy::from_profile(platform.profile()),
        );
        let controller = pipelines
            .create("simulated:sn:absent", instance, plan, None, None)
            .unwrap_or_else(|e| panic!("{e}"));
        // The source is the device's processing subscription: refused while it is not connected.
        let refused = controller
            .execute_blocking(Command::Start, Duration::from_secs(60))
            .unwrap_err();
        assert_eq!(refused.code(), "pipeline.source_unavailable");
        assert_eq!(pipelines.devices(), ["simulated:sn:absent"]);
        PipelineService::new(pipelines.clone()).stop();
        assert_eq!(pipelines.devices(), Vec::<String>::new());
    }
}
