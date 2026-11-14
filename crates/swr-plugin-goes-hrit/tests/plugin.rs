// SPDX-License-Identifier: GPL-3.0-or-later

//! The plugin metadata and pipeline definition (task 168): every item of
//! `docs/requirements/plugins-satellites.md` is declared and valid; the pipeline is one chain
//! from the source to the product sink through a factory of every kind it names; the hardware
//! requirements come from the parameter set. The engine's validator and the registration in the
//! application are tested in `crates/app` (`src/goes_hrit.rs`, `tests/goes_hrit_plugin.rs`).

#![allow(clippy::unwrap_used, clippy::panic)]

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use swr_plugin::{
    DataKind, Endpoint, Field, NoActivity, PlatformTarget, Plugin, PluginState, RegistryBuilder,
};
use swr_plugin_goes_hrit::plugin::{
    CAPABILITIES, OUTPUT_FORMATS, PROTOCOL, STORE_LRIT_FILES, hardware_requirements, pipeline,
};
use swr_plugin_goes_hrit::protocol::HritSignal;
use swr_plugin_goes_hrit::{GoesHritPlugin, PIPELINE_ID, PLUGIN_ID, Reports, stage_factories};

/// The plugin as the composition root builds it, with the satellites of a catalog.
fn plugin() -> GoesHritPlugin {
    GoesHritPlugin::new(vec!["goes-18".to_owned(), "goes-19".to_owned()])
}

#[test]
fn every_required_item_is_declared_and_the_plugin_registers() {
    let metadata = plugin().metadata();
    // The 13 items of the requirement, none forgotten.
    assert_eq!(Field::ALL.len(), 13);
    assert!(metadata.id.is_some() && metadata.name.is_some() && metadata.version.is_some());
    assert!(metadata.description.is_some() && metadata.protocol.is_some());
    assert!(metadata.supported_satellites.is_some() && metadata.capabilities.is_some());
    assert!(metadata.hardware_requirements.is_some());
    assert!(metadata.configuration_parameters.is_some());
    assert!(metadata.available_pipelines.is_some() && metadata.output_formats.is_some());
    assert!(metadata.dependencies.is_some() && metadata.compatibility.is_some());

    let mut builder = RegistryBuilder::new(Box::new(|_| Ok(())), PlatformTarget::current());
    assert_eq!(builder.register(&plugin()), Ok(()));
    let registry = builder.build(Arc::new(NoActivity));
    let entry = registry.get(PLUGIN_ID).unwrap();
    assert_eq!(registry.state(entry), PluginState::Available);
    let info = entry.info().unwrap();
    assert_eq!(info.protocol, PROTOCOL);
    assert_eq!(info.supported_satellites, ["goes-18", "goes-19"]);
    assert_eq!(info.capabilities, CAPABILITIES);
    assert_eq!(info.output_formats, OUTPUT_FORMATS);
    assert_eq!(info.dependencies, []);
    assert_eq!(info.available_pipelines.len(), 1);
    assert_eq!(info.available_pipelines[0].id, PIPELINE_ID);
    assert_eq!(info.configuration_parameters.len(), 1);
    assert_eq!(info.configuration_parameters[0].key, STORE_LRIT_FILES);
    assert_eq!(registry.by_protocol(PROTOCOL).len(), 1);
    // A capability without a handler is not declared; Rice decompression runs (task 202).
    for absent in ["image-processing", "message-processing"] {
        assert!(!info.capabilities.iter().any(|c| c == absent));
    }
    assert!(info.capabilities.iter().any(|c| c == "rice-decompression"));
}

#[test]
fn the_hardware_requirements_come_from_the_parameter_set() {
    let signal = HritSignal::GOES_R;
    let requirements = hardware_requirements(&signal);
    assert!(
        (requirements.min_sample_rate - signal.min_samples_per_symbol * signal.symbol_rate).abs()
            < 1e-6
    );
    assert!(
        (requirements.min_bandwidth_hz - signal.symbol_rate * (1.0 + signal.roll_off)).abs() < 1e-6
    );
    assert!(requirements.min_bandwidth_hz < requirements.min_sample_rate);
    assert_eq!(requirements.platforms, []);
}

#[test]
fn the_pipeline_is_one_chain_from_the_source_to_the_sink_with_a_factory_for_every_kind() {
    let definition = pipeline();
    let stages = &definition.stages;
    assert_eq!(stages.len(), 14);
    // Linear: source, each stage's output to the next stage's input, sink.
    assert_eq!(definition.links.len(), stages.len() + 1);
    assert_eq!(definition.links[0].from, Endpoint::Source);
    assert_eq!(definition.links.last().unwrap().to, Endpoint::Sink);
    for (n, pair) in stages.windows(2).enumerate() {
        assert_eq!(pair[0].outputs[0].kind, pair[1].inputs[0].kind, "{n}");
        let link = &definition.links[n + 1];
        assert_eq!(link.from, Endpoint::stage(pair[0].id.clone(), "out"));
        assert_eq!(link.to, Endpoint::stage(pair[1].id.clone(), "in"));
    }
    assert!(definition.links.iter().all(|l| l.capacity.is_some()));
    assert_eq!(stages[0].inputs[0].kind, DataKind::Iq);
    assert_eq!(stages.last().unwrap().outputs[0].kind, DataKind::Products);
    let ids: BTreeSet<&str> = stages.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids.len(), stages.len());

    // Every plugin kind the definition names has a factory, and no factory is left unused.
    let reports = Reports::new(Duration::from_secs(1));
    let factories = stage_factories(&reports);
    let offered: BTreeSet<String> = factories.iter().map(|f| f.kind().to_owned()).collect();
    assert_eq!(offered.len(), factories.len());
    let named: BTreeSet<String> = stages
        .iter()
        .filter(|s| s.kind.starts_with("goes-hrit."))
        .map(|s| s.kind.clone())
        .collect();
    assert_eq!(named, offered);
    // The rest comes from the engine catalog.
    assert!(
        stages
            .iter()
            .all(|s| s.kind.starts_with("goes-hrit.") || s.kind.starts_with("engine."))
    );
}
