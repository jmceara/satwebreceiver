// SPDX-License-Identifier: GPL-3.0-or-later

//! Internal plugins at the composition root (task 164). Every plugin is a value of its own crate
//! (`swr-plugin-<protocol>`) registered by an explicit call in [`register_all`]: no directory
//! scan, no dynamic library loading. Pipelines are checked by the validator of the Pipeline
//! Engine; a plugin is `Running` while one of its pipelines runs. A refused plugin is logged and
//! stays listed with its reasons. How to add a plugin: `docs/modules/swr-plugin.md`.

use std::sync::Arc;

use swr_pipeline::{Pipelines, StateKind};
use swr_plugin::{
    PipelineActivity, PipelineCheck, PlatformTarget, PluginRegistry, RegistryBuilder,
};

/// The validator of the Pipeline Engine (task 067), as the registry takes it: every issue of a
/// refused definition, with its location, in one safe text.
pub fn pipeline_check() -> PipelineCheck {
    Box::new(|definition| {
        swr_pipeline::validate(definition)
            .map(|_| ())
            .map_err(|error| {
                error
                    .issues()
                    .iter()
                    .map(|issue| format!("{}: {issue}", issue.location()))
                    .collect::<Vec<_>>()
                    .join("; ")
            })
    })
}

/// Registers the internal plugins of this build. None ships before the GOES HRIT plugin (task
/// 168): the registry is empty and the interface says so. Adding a plugin is one call here,
/// `let _ = builder.register(&swr_plugin_<protocol>::Plugin::new());`; a refused plugin is
/// logged by [`registry`] and stays listed with its reasons.
pub fn register_all(_builder: &mut RegistryBuilder) {}

/// Logs a plugin refused at registration: its declared identifier and every reason.
fn report(id: Option<&str>, reasons: &[swr_plugin::PluginIssue]) {
    let reasons = reasons
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ");
    swr_logging::system!(
        warn,
        plugin = id.unwrap_or("<no identifier>"),
        reasons = reasons.as_str(),
        "a plugin cannot be used"
    );
}

/// Whether a pipeline built from a definition runs, read from the engine when a state is asked
/// for (the pipeline instance carries the definition's identifier).
struct Activity(Pipelines);

impl PipelineActivity for Activity {
    fn is_running(&self, pipeline: &str) -> bool {
        self.0.devices().iter().any(|device| {
            self.0.controller(device).is_some_and(|controller| {
                controller.id() == pipeline
                    && matches!(
                        controller.state().state.kind(),
                        StateKind::Initializing | StateKind::Running | StateKind::Warning
                    )
            })
        })
    }
}

/// The plugin registry of the application, with the state of each plugin read from `pipelines`.
pub fn registry(pipelines: &Pipelines) -> Arc<PluginRegistry> {
    let mut builder = RegistryBuilder::new(pipeline_check(), PlatformTarget::current());
    register_all(&mut builder);
    let registry = builder.build(Arc::new(Activity(pipelines.clone())));
    for entry in registry.entries().iter().filter(|e| !e.issues().is_empty()) {
        report(entry.id(), entry.issues());
    }
    swr_logging::system!(
        info,
        plugins = registry.len(),
        usable = registry.entries().iter().filter(|e| e.is_usable()).count(),
        "plugin registry built"
    );
    Arc::new(registry)
}

#[cfg(test)]
mod tests {
    use super::*;
    use swr_plugin::NoActivity;
    use swr_plugin::testing::{TestPlugin, test_pipeline};

    #[test]
    fn this_build_registers_no_plugin() {
        let mut builder = RegistryBuilder::new(pipeline_check(), PlatformTarget::current());
        register_all(&mut builder);
        assert!(builder.build(Arc::new(NoActivity)).is_empty());
    }

    #[test]
    fn the_engine_validator_accepts_the_test_pipeline_and_refuses_a_broken_one() {
        let mut builder = RegistryBuilder::new(pipeline_check(), PlatformTarget::current());
        assert_eq!(builder.register(&TestPlugin::new("alpha")), Ok(()));
        let broken = TestPlugin::new("beta").with(|m| {
            let mut pipeline = test_pipeline("beta-chain");
            pipeline.links.pop();
            m.available_pipelines = Some(vec![pipeline]);
        });
        let issues = builder.register(&broken).expect_err("refused");
        assert_eq!(issues[0].code(), "plugin.invalid_pipeline");
        assert_ne!(issues[0].to_string(), "");
    }

    #[test]
    fn the_current_platform_is_one_the_project_builds_for() {
        // The test runs on a supported platform: a plugin with no constraint is never refused
        // for the platform.
        assert!(PlatformTarget::current().is_some());
    }
}
