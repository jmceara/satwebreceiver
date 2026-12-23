// SPDX-License-Identifier: GPL-3.0-or-later

//! Internal plugins at the composition root (task 164). Every plugin is a value of its own crate
//! (`swr-plugin-<protocol>`) registered by an explicit call in [`register_all`]: no directory
//! scan, no dynamic library loading. Pipelines are checked by the validator of the Pipeline
//! Engine; a plugin is `Running` while one of its pipelines runs. A refused plugin is logged and
//! stays listed with its reasons. How to add a plugin: `docs/modules/swr-plugin.md`.

use std::sync::Arc;

use swr_pipeline::{Pipelines, StageRegistry, StateKind};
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

/// Registers the internal plugins of this build: the GOES-R HRIT plugin (task 168), the
/// Meteor-M LRPT plugin (task 291) and the `HimawariCast` plugin (task 374). Adding a
/// plugin is one call here, `let _ = builder.register(&swr_plugin_<protocol>::Plugin::new());`;
/// a refused plugin is logged by [`registry`] and stays listed with its reasons. The stage
/// factories of a plugin enter the stage registry beside it (`crate::goes_hrit`).
pub fn register_all(builder: &mut RegistryBuilder) {
    let _ = builder.register(&swr_plugin_goes_hrit::GoesHritPlugin::new(satellites_of(
        swr_plugin_goes_hrit::plugin::PROTOCOL,
    )));
    let _ = builder.register(&swr_plugin_meteor_lrpt::MeteorLrptPlugin::new(
        satellites_of(swr_plugin_meteor_lrpt::plugin::PROTOCOL),
    ));
    let _ = builder.register(&swr_plugin_himawaricast::HimawariCastPlugin::new(
        satellites_of(swr_plugin_himawaricast::plugin::PROTOCOL),
    ));
}

/// Registers the stage factories of the `HimawariCast` plugin (task 374). Its stages publish the
/// well-known counters only, so nothing else is wired. A factory the registry refuses is logged: the
/// pipeline is then `Not Implemented` at its first build.
pub fn register_himawaricast_stages(registry: &mut StageRegistry) {
    for factory in swr_plugin_himawaricast::stage_factories() {
        let kind = factory.kind().to_owned();
        if let Err(error) = registry.register(factory) {
            swr_logging::system!(
                error,
                kind = kind.as_str(),
                "a HimawariCast stage factory was not registered: {error:?}"
            );
        }
    }
}

/// The product catalogs of the registered plugins (task 218), keyed by plugin id. Adding a plugin
/// with a catalog is one `add` here.
///
/// # Errors
///
/// Every reason a shipped catalog file is not valid.
pub fn catalogs() -> Result<swr_image::CatalogSet, Vec<String>> {
    let mut set = swr_image::CatalogSet::new();
    for (plugin, catalog) in [
        (
            swr_plugin_goes_hrit::PLUGIN_ID,
            swr_plugin_goes_hrit::PRODUCT_CATALOG,
        ),
        (
            swr_plugin_meteor_lrpt::PLUGIN_ID,
            swr_plugin_meteor_lrpt::PRODUCT_CATALOG,
        ),
        (
            swr_plugin_himawaricast::PLUGIN_ID,
            swr_plugin_himawaricast::PRODUCT_CATALOG,
        ),
    ] {
        set.add(plugin, catalog).map_err(|reasons| {
            reasons
                .into_iter()
                .map(|reason| format!("{plugin}: {reason}"))
                .collect::<Vec<_>>()
        })?;
    }
    Ok(set)
}

/// The satellites a protocol plugin serves: the built-in profiles that declare a transmission for
/// `protocol`. The join between plugins and profiles is made here, by identifier; no plugin
/// names a satellite.
#[must_use]
pub fn satellites_of(protocol: &str) -> Vec<String> {
    swr_satellite::Catalog::builtin()
        .profiles()
        .iter()
        .filter(|profile| profile.transmissions.iter().any(|t| t.plugin == protocol))
        .map(|profile| profile.id.clone())
        .collect()
}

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
    fn this_build_registers_the_goes_hrit_plugin_and_the_engine_accepts_its_pipeline() {
        let mut builder = RegistryBuilder::new(pipeline_check(), PlatformTarget::current());
        register_all(&mut builder);
        let registry = builder.build(Arc::new(NoActivity));
        assert_eq!(registry.len(), 3);
        let catalog = swr_satellite::Catalog::builtin();
        let mut served = 0;
        for (id, pipeline) in [
            (
                swr_plugin_goes_hrit::PLUGIN_ID,
                swr_plugin_goes_hrit::PIPELINE_ID,
            ),
            (
                swr_plugin_meteor_lrpt::PLUGIN_ID,
                swr_plugin_meteor_lrpt::PIPELINE_ID,
            ),
            (
                swr_plugin_himawaricast::PLUGIN_ID,
                swr_plugin_himawaricast::PIPELINE_ID,
            ),
        ] {
            let entry = registry.get(id).expect("listed");
            // The real validator of the Pipeline Engine found nothing to refuse.
            assert_eq!(entry.issues(), &[], "{id}");
            assert!(entry.is_usable());
            assert_eq!(registry.state(entry), swr_plugin::PluginState::Available);
            let info = entry.info().expect("valid");
            assert_eq!(info.available_pipelines[0].id, pipeline);
            // The satellites are those of the catalog that declare a transmission for the
            // protocol.
            assert!(!info.supported_satellites.is_empty(), "{id}");
            for satellite in &info.supported_satellites {
                let profile = catalog.get(satellite).expect("profile");
                assert!(
                    profile
                        .transmissions
                        .iter()
                        .any(|t| t.plugin == info.protocol),
                    "{satellite}"
                );
            }
            served += info.supported_satellites.len();
        }
        // Every built-in profile is served by one of the plugins.
        assert_eq!(served, catalog.profiles().len());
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

    /// Every product type the plugin documents (`docs/modules/swr-plugin-goes-hrit.md`, output
    /// formats), except the sidecar `product-record`.
    const PRODUCT_TYPES: [&str; 13] = [
        "emwin-text",
        "emwin-graphic",
        "emwin-unknown",
        "text-nws",
        "text-gts",
        "text-admin",
        "text-rendition",
        "image-abi",
        "image-nws",
        "image-other",
        "unhandled-dcs",
        "unhandled-other",
        "lrit-image",
    ];

    #[test]
    fn the_shipped_catalog_parses_and_describes_every_product_type_and_band() {
        let set = catalogs().expect("the shipped catalog is valid");
        let catalog = set.get(swr_plugin_goes_hrit::PLUGIN_ID).expect("listed");
        for id in PRODUCT_TYPES {
            assert!(catalog.kind(id).is_some(), "product type {id}");
        }
        assert_eq!(catalog.product_kinds.len(), PRODUCT_TYPES.len());
        // The 16 ABI bands, the image records carry the number as the channel.
        for number in 1..=16 {
            let channel = catalog.channel(&number.to_string()).expect("band");
            assert_eq!(channel.number, number);
        }
        assert_eq!(catalog.channels.len(), 16);
        // The bands the HRIT broadcast carries (docs/protocols/goes-hrit.md).
        let hrit: Vec<u32> = catalog
            .channels
            .iter()
            .filter(|c| c.transmissions.iter().any(|t| t == "hrit"))
            .map(|c| c.number)
            .collect();
        assert_eq!(hrit, vec![2, 7, 8, 9, 13, 14, 15]);
    }

    #[test]
    fn the_meteor_lrpt_catalog_describes_every_product_type_the_plugin_delivers() {
        let set = catalogs().expect("the shipped catalogs are valid");
        let catalog = set.get(swr_plugin_meteor_lrpt::PLUGIN_ID).expect("listed");
        let delivered: Vec<&str> = swr_plugin_meteor_lrpt::plugin::OUTPUT_FORMATS
            .iter()
            .copied()
            .filter(|f| *f != "product-record")
            .collect();
        assert_eq!(delivered, ["lrpt-packets", "lrpt-image"]);
        for id in &delivered {
            assert!(catalog.kind(id).is_some(), "product type {id}");
        }
        assert_eq!(catalog.product_kinds.len(), delivered.len());
        // No channel is described until its values are verified.
        assert!(catalog.channels.is_empty());
    }

    #[test]
    fn every_stage_of_the_himawaricast_pipeline_can_be_built_from_the_registry() {
        let mut registry = StageRegistry::with_catalog();
        register_himawaricast_stages(&mut registry);
        for stage in swr_plugin_himawaricast::plugin::pipeline().stages {
            assert!(registry.factory(&stage.kind).is_some(), "{}", stage.kind);
        }
    }

    #[test]
    fn the_current_platform_is_one_the_project_builds_for() {
        // The test runs on a supported platform: a plugin with no constraint is never refused
        // for the platform.
        assert!(PlatformTarget::current().is_some());
    }
}
