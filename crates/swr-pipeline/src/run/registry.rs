// SPDX-License-Identifier: GPL-3.0-or-later

//! The pipelines of the application (task 070): one active pipeline per sample source, each bound
//! to its device through the source factory injected by the composition root, and all stopped in
//! the shutdown sequence.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use swr_core::ThreadManager;

use super::placement::ExecutionPlan;
use super::supervisor::{Controller, Pipeline};
use super::{
    CommandError, CommandOutcome, PipelineIo, ProductSink, RunObserver, SetupError, SourceOpener,
};
use crate::build::Instance;

/// Gives the source opener of a device (its identifier): a processing subscription of the
/// connection manager, created by the composition root.
pub type SourceFactory = Arc<dyn Fn(&str) -> SourceOpener + Send + Sync>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The pipelines of the application, by source device. Cloning shares them.
#[derive(Clone)]
pub struct Pipelines {
    inner: Arc<Mutex<BTreeMap<String, Pipeline>>>,
    threads: ThreadManager,
    sources: SourceFactory,
}

impl std::fmt::Debug for Pipelines {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(lock(&self.inner).keys()).finish()
    }
}

impl Pipelines {
    /// No pipeline; threads created through `threads`, sources opened through `sources`.
    #[must_use]
    pub fn new(threads: ThreadManager, sources: SourceFactory) -> Self {
        Self {
            inner: Arc::new(Mutex::new(BTreeMap::new())),
            threads,
            sources,
        }
    }

    /// Puts `instance` under a supervisor fed by `device`; nothing runs until `Start`.
    ///
    /// # Errors
    ///
    /// `SourceInUse` when a pipeline exists for `device`; the errors of [`Pipeline::spawn`].
    pub fn create(
        &self,
        device: &str,
        instance: Instance,
        plan: ExecutionPlan,
        sink: Option<Box<dyn ProductSink>>,
        observer: Option<Arc<dyn RunObserver>>,
    ) -> Result<Controller, SetupError> {
        let mut pipelines = lock(&self.inner);
        if pipelines.contains_key(device) {
            return Err(SetupError::SourceInUse(device.to_owned()));
        }
        let io = PipelineIo {
            source: (self.sources)(device),
            sink,
            observer,
        };
        let pipeline = Pipeline::spawn(instance, plan, io, &self.threads)?;
        let controller = pipeline.controller();
        pipelines.insert(device.to_owned(), pipeline);
        Ok(controller)
    }

    /// The controller of the pipeline fed by `device`.
    #[must_use]
    pub fn controller(&self, device: &str) -> Option<Controller> {
        lock(&self.inner).get(device).map(Pipeline::controller)
    }

    /// The devices that feed a pipeline.
    #[must_use]
    pub fn devices(&self) -> Vec<String> {
        lock(&self.inner).keys().cloned().collect()
    }

    /// Stops and removes the pipeline of `device`; `None` when there is none.
    #[must_use = "the result tells how the run stopped"]
    pub fn remove(
        &self,
        device: &str,
        deadline: Duration,
    ) -> Option<Result<CommandOutcome, CommandError>> {
        let pipeline = lock(&self.inner).remove(device)?;
        Some(pipeline.shutdown(deadline))
    }

    /// Stops every pipeline, all at once, each within `deadline`, and removes them (application
    /// shutdown).
    #[must_use = "the results tell how each run stopped"]
    pub fn shutdown_all(
        &self,
        deadline: Duration,
    ) -> Vec<(String, Result<CommandOutcome, CommandError>)> {
        let pipelines = std::mem::take(&mut *lock(&self.inner));
        let pending: Vec<_> = pipelines
            .into_iter()
            .map(|(device, pipeline)| {
                let ticket = pipeline.begin_shutdown(deadline);
                (device, pipeline, ticket)
            })
            .collect();
        pending
            .into_iter()
            .map(|(device, pipeline, ticket)| (device, pipeline.finish_shutdown(ticket, deadline)))
            .collect()
    }
}
