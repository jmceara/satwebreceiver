// SPDX-License-Identifier: GPL-3.0-or-later

//! The Meteor-M LRPT plugin at the composition root (task 291): its stage factories enter the
//! stage registry, publishing into one set of report cells created with the monitoring interval
//! of the profile, and the transmission mode of a satellite profile becomes the `mode` parameter
//! of the stages of an instance of that satellite. The plugin value itself is registered in
//! `crate::plugins`, its product catalog in `crate::plugins::catalogs` (task 302). No monitoring
//! measurement reads the report cells yet.

use swr_core::{Parameter, PerformanceProfile};
use swr_pipeline::{InstanceSpec, StageRegistry};
use swr_plugin::ParameterValue;
use swr_plugin_meteor_lrpt::plugin::{MODE_STAGES, PROTOCOL};
use swr_plugin_meteor_lrpt::stages::MODE_PARAMETER;
use swr_plugin_meteor_lrpt::{Reports, stage_factories};

/// The report cells of the plugin's stages, publishing once per monitoring interval of `profile`.
#[must_use]
pub fn reports(profile: &PerformanceProfile) -> Reports {
    Reports::new(profile.duration(Parameter::MonitoringIntervalMs))
}

/// Registers the plugin's stage factories in `registry`. A factory the registry refuses is logged:
/// the pipeline is then `Not Implemented` at its first build, never replaced.
pub fn register_stages(registry: &mut StageRegistry, reports: &Reports) {
    for factory in stage_factories(reports) {
        let kind = factory.kind().to_owned();
        if let Err(error) = registry.register(factory) {
            swr_logging::system!(
                error,
                kind = kind.as_str(),
                "a Meteor LRPT stage factory was not registered: {error:?}"
            );
        }
    }
}

/// The transmission mode the built-in profile `satellite` gives to the protocol of this plugin:
/// the `modeReference` of its first transmission for [`PROTOCOL`].
#[must_use]
pub fn profile_mode(satellite: &str) -> Option<String> {
    swr_satellite::Catalog::builtin()
        .get(satellite)?
        .transmissions
        .iter()
        .find(|t| t.plugin == PROTOCOL)?
        .mode_reference
        .clone()
}

/// Fills the `mode` parameter of the stages of [`MODE_STAGES`] of an instance of this plugin from
/// the profile of its satellite (`modeReference`), unless the instance sets it itself: a
/// satellite that changes mode is a new profile version, not a configuration or code change.
/// Instances of another plugin, or without a satellite or a profile mode, are left unchanged.
pub fn apply_profile_mode(spec: &mut InstanceSpec) {
    if spec.plugin != PROTOCOL {
        return;
    }
    let Some(mode) = spec.satellite.as_deref().and_then(profile_mode) else {
        return;
    };
    for stage in MODE_STAGES {
        spec.parameters
            .entry(stage.to_owned())
            .or_default()
            .entry(MODE_PARAMETER.to_owned())
            .or_insert_with(|| ParameterValue::Text(mode.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use swr_plugin_meteor_lrpt::protocol::{MODE_OQPSK_72K, MODE_QPSK_72K};

    fn spec(plugin: &str, satellite: Option<&str>) -> InstanceSpec {
        InstanceSpec {
            name: "lrpt".to_owned(),
            plugin: plugin.to_owned(),
            pipeline: swr_plugin_meteor_lrpt::PIPELINE_ID.to_owned(),
            source: "file:sn:pass".to_owned(),
            satellite: satellite.map(str::to_owned),
            parameters: BTreeMap::new(),
            autostart: false,
        }
    }

    fn mode(spec: &InstanceSpec, stage: &str) -> Option<ParameterValue> {
        spec.parameters.get(stage)?.get(MODE_PARAMETER).cloned()
    }

    /// The built-in profiles with a transmission for `protocol` (none is named in code).
    fn satellites_of(protocol: &str) -> Vec<String> {
        swr_satellite::Catalog::builtin()
            .profiles()
            .iter()
            .filter(|p| p.transmissions.iter().any(|t| t.plugin == protocol))
            .map(|p| p.id.clone())
            .collect()
    }

    /// The first built-in profile with a transmission for the plugin.
    fn lrpt_satellite() -> String {
        satellites_of(PROTOCOL)
            .into_iter()
            .next()
            .expect("a built-in profile for the plugin")
    }

    #[test]
    fn the_profile_mode_fills_the_mode_of_the_demodulator_and_link_stages() {
        let satellite = lrpt_satellite();
        assert_eq!(profile_mode(&satellite).as_deref(), Some(MODE_OQPSK_72K));
        let mut s = spec(PROTOCOL, Some(&satellite));
        apply_profile_mode(&mut s);
        for stage in MODE_STAGES {
            assert_eq!(
                mode(&s, stage),
                Some(ParameterValue::Text(MODE_OQPSK_72K.to_owned()))
            );
        }
        // Applied twice, the same instance: the reconciliation sees no change.
        let again = {
            let mut t = s.clone();
            apply_profile_mode(&mut t);
            t
        };
        assert_eq!(again, s);
    }

    #[test]
    fn a_mode_set_by_the_instance_is_kept() {
        let mut s = spec(PROTOCOL, Some(&lrpt_satellite()));
        s.parameters.insert(
            "demod".to_owned(),
            BTreeMap::from([(
                MODE_PARAMETER.to_owned(),
                ParameterValue::Text(MODE_QPSK_72K.to_owned()),
            )]),
        );
        apply_profile_mode(&mut s);
        assert_eq!(
            mode(&s, "demod"),
            Some(ParameterValue::Text(MODE_QPSK_72K.to_owned()))
        );
        assert_eq!(
            mode(&s, "link"),
            Some(ParameterValue::Text(MODE_OQPSK_72K.to_owned()))
        );
    }

    #[test]
    fn other_plugins_and_instances_without_a_profile_mode_are_unchanged() {
        let goes = satellites_of(swr_plugin_goes_hrit::plugin::PROTOCOL);
        for mut s in [
            spec(swr_plugin_goes_hrit::PLUGIN_ID, Some(&lrpt_satellite())),
            spec(PROTOCOL, None),
            spec(PROTOCOL, Some("no-such-satellite")),
            spec(PROTOCOL, goes.first().map(String::as_str)),
        ] {
            let before = s.clone();
            apply_profile_mode(&mut s);
            assert_eq!(s, before);
        }
    }

    #[test]
    fn every_stage_of_the_pipeline_can_be_built_from_the_registry() {
        let mut registry = StageRegistry::with_catalog();
        let reports = Reports::new(std::time::Duration::from_secs(1));
        register_stages(&mut registry, &reports);
        for stage in swr_plugin_meteor_lrpt::plugin::pipeline().stages {
            assert!(registry.factory(&stage.kind).is_some(), "{}", stage.kind);
        }
        // The stages the profile mode reaches declare the parameter.
        for stage in swr_plugin_meteor_lrpt::plugin::pipeline()
            .stages
            .iter()
            .filter(|s| MODE_STAGES.contains(&s.id.as_str()))
        {
            let factory = registry.factory(&stage.kind).unwrap();
            assert!(
                factory.parameters().iter().any(|p| p.key == MODE_PARAMETER),
                "{}",
                stage.kind
            );
        }
    }
}
