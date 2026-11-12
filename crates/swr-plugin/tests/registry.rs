// SPDX-License-Identifier: GPL-3.0-or-later

//! The plugin contract and the registry (task 164): registration, one refusal per missing field,
//! duplicate identifiers, incompatible contract versions, invalid pipelines, lookups, states and
//! dependencies. Only the test-only plugin of the kit is registered.

use std::collections::BTreeSet;
use std::sync::Arc;

use swr_plugin::testing::{TestPlugin, test_pipeline};
use swr_plugin::{
    Contract, ContractVersion, Dependency, Field, NoActivity, PLUGIN_CONTRACT, PipelineActivity,
    PipelineCheck, PlatformTarget, PluginIssue, PluginMetadata, PluginRegistry, PluginState,
    RegistryBuilder, STAGE_CONTRACT, Version,
};

/// Accepts every definition except those whose identifier starts with `bad`, standing in for the
/// validator of the Pipeline Engine (tested in `swr-pipeline`).
fn check() -> PipelineCheck {
    Box::new(|pipeline| {
        if pipeline.id.starts_with("bad") {
            Err("the stage is on a cycle".to_owned())
        } else {
            Ok(())
        }
    })
}

fn builder() -> RegistryBuilder {
    RegistryBuilder::new(check(), Some(PlatformTarget::LinuxArm64))
}

fn registry(plugins: &[TestPlugin]) -> PluginRegistry {
    let mut builder = builder();
    for plugin in plugins {
        let _ = builder.register(plugin);
    }
    builder.build(Arc::new(NoActivity))
}

fn take(field: Field, metadata: &mut PluginMetadata) {
    match field {
        Field::Identifier => metadata.id = None,
        Field::Name => metadata.name = None,
        Field::Version => metadata.version = None,
        Field::Description => metadata.description = None,
        Field::Protocol => metadata.protocol = None,
        Field::SupportedSatellites => metadata.supported_satellites = None,
        Field::Capabilities => metadata.capabilities = None,
        Field::HardwareRequirements => metadata.hardware_requirements = None,
        Field::ConfigurationParameters => metadata.configuration_parameters = None,
        Field::AvailablePipelines => metadata.available_pipelines = None,
        Field::OutputFormats => metadata.output_formats = None,
        Field::Dependencies => metadata.dependencies = None,
        Field::Compatibility => metadata.compatibility = None,
    }
}

#[test]
fn a_complete_plugin_registers_and_is_available() {
    let mut builder = builder();
    assert_eq!(builder.register(&TestPlugin::new("alpha")), Ok(()));
    let registry = builder.build(Arc::new(NoActivity));
    assert_eq!(registry.len(), 1);
    let entry = registry.get("alpha").expect("registered");
    assert!(entry.is_usable());
    assert_eq!(entry.issues(), []);
    assert_eq!(registry.state(entry), PluginState::Available);
    let info = entry.info().expect("validated");
    assert_eq!(info.protocol, "test-protocol");
    assert_eq!(info.available_pipelines[0].id, "alpha-chain");
}

#[test]
fn the_contract_has_thirteen_distinct_fields() {
    let keys: BTreeSet<_> = Field::ALL.iter().map(|f| f.key()).collect();
    assert_eq!(keys.len(), 13);
    assert_eq!(Field::ALL[0].key(), "id");
    assert_eq!(Field::ALL[12].key(), "compatibility");
}

// One test per missing field, generated so that none is forgotten.
macro_rules! missing_field_tests {
    ($($name:ident => $field:expr),+ $(,)?) => {$(
        #[test]
        fn $name() {
            let plugin = TestPlugin::new("alpha").with(|m| take($field, m));
            let mut builder = builder();
            let issues = builder.register(&plugin).expect_err("refused");
            assert!(issues.contains(&PluginIssue::MissingField($field)), "{issues:?}");
            let registry = builder.build(Arc::new(NoActivity));
            let entry = &registry.entries()[0];
            assert!(!entry.is_usable());
            assert!(entry.info().is_none());
            assert_eq!(registry.state(entry), PluginState::Error);
            let reason = entry.issues().iter().map(ToString::to_string).collect::<Vec<_>>();
            assert!(reason.iter().any(|r| r.contains($field.key())), "{reason:?}");
            assert_eq!(entry.issues()[0].code(), "plugin.missing_field");
            assert!(registry.by_protocol("test-protocol").is_empty());
        }
    )+};
}

missing_field_tests! {
    missing_identifier_is_refused => Field::Identifier,
    missing_name_is_refused => Field::Name,
    missing_version_is_refused => Field::Version,
    missing_description_is_refused => Field::Description,
    missing_protocol_is_refused => Field::Protocol,
    missing_supported_satellites_are_refused => Field::SupportedSatellites,
    missing_capabilities_are_refused => Field::Capabilities,
    missing_hardware_requirements_are_refused => Field::HardwareRequirements,
    missing_configuration_parameters_are_refused => Field::ConfigurationParameters,
    missing_available_pipelines_are_refused => Field::AvailablePipelines,
    missing_output_formats_are_refused => Field::OutputFormats,
    missing_dependencies_are_refused => Field::Dependencies,
    missing_compatibility_is_refused => Field::Compatibility,
}

#[test]
fn an_empty_declared_list_is_not_a_missing_field() {
    let plugin = TestPlugin::new("alpha").with(|m| {
        m.supported_satellites = Some(Vec::new());
        m.configuration_parameters = Some(Vec::new());
        m.available_pipelines = Some(Vec::new());
    });
    assert_eq!(builder().register(&plugin), Ok(()));
}

#[test]
fn a_duplicate_identifier_is_refused_and_listed() {
    let registry = registry(&[
        TestPlugin::new("alpha"),
        TestPlugin::new("alpha").with(|m| {
            m.available_pipelines = Some(vec![test_pipeline("other")]);
        }),
    ]);
    assert_eq!(registry.len(), 2);
    let second = &registry.entries()[1];
    assert_eq!(second.issues(), [PluginIssue::DuplicateIdentifier]);
    assert_eq!(registry.state(second), PluginState::Error);
    // The lookup gives the plugin registered first.
    assert_eq!(
        registry.get("alpha").map(swr_plugin::PluginEntry::position),
        Some(0)
    );
    assert_eq!(registry.by_protocol("test-protocol").len(), 1);
}

#[test]
fn malformed_fields_are_refused_with_their_field() {
    let plugin = TestPlugin::new("alpha").with(|m| {
        m.id = Some("Alpha Plugin".to_owned());
        m.name = Some("  ".to_owned());
        m.protocol = Some("goes.hrit".to_owned());
        m.capabilities = Some(vec!["a".to_owned(), "a".to_owned()]);
        if let Some(hardware) = m.hardware_requirements.as_mut() {
            hardware.min_sample_rate = f64::NAN;
        }
    });
    let issues = builder().register(&plugin).expect_err("refused");
    let fields: BTreeSet<_> = issues.iter().map(|i| i.field().key()).collect();
    for field in [
        "id",
        "name",
        "protocol",
        "capabilities",
        "hardwareRequirements",
    ] {
        assert!(fields.contains(field), "{field}: {issues:?}");
    }
    assert!(issues.iter().all(|i| i.code() == "plugin.invalid_field"));
}

#[test]
fn an_invalid_parameter_descriptor_is_refused() {
    let plugin = TestPlugin::new("alpha").with(|m| {
        if let Some(parameters) = m.configuration_parameters.as_mut() {
            parameters.push(parameters[0].clone());
        }
    });
    let issues = builder().register(&plugin).expect_err("refused");
    assert!(
        issues
            .iter()
            .any(|i| i.code() == "plugin.invalid_parameter"),
        "{issues:?}"
    );
}

/// A contract and the change that makes the plugin declare an unsupported version of it.
type Case = (Contract, fn(&mut PluginMetadata));

#[test]
fn incompatible_contract_versions_are_refused_with_a_reason() {
    let cases: [Case; 4] = [
        (Contract::Plugin, |m| {
            if let Some(c) = m.compatibility.as_mut() {
                c.plugin_contract = ContractVersion {
                    major: PLUGIN_CONTRACT.major + 1,
                    minor: 0,
                };
            }
        }),
        (Contract::Plugin, |m| {
            if let Some(c) = m.compatibility.as_mut() {
                c.plugin_contract.minor = PLUGIN_CONTRACT.minor + 1;
            }
        }),
        (Contract::Pipeline, |m| {
            if let Some(c) = m.compatibility.as_mut() {
                c.pipeline_contract += 1;
            }
        }),
        (Contract::Stage, |m| {
            if let Some(c) = m.compatibility.as_mut() {
                c.stage_contract.major = STAGE_CONTRACT.major + 1;
            }
        }),
    ];
    for (contract, change) in cases {
        let plugin = TestPlugin::new("alpha").with(change);
        let issues = builder().register(&plugin).expect_err("refused");
        let [issue] = issues.as_slice() else {
            panic!("{issues:?}")
        };
        assert!(
            matches!(issue, PluginIssue::IncompatibleContract { contract: c, .. } if *c == contract),
            "{issue:?}"
        );
        assert_eq!(issue.code(), "plugin.incompatible_contract");
        assert!(issue.to_string().contains("this build supports"));
    }
}

#[test]
fn an_older_minor_stage_contract_is_accepted() {
    let plugin = TestPlugin::new("alpha").with(|m| {
        if let Some(c) = m.compatibility.as_mut() {
            c.stage_contract.minor = 0;
        }
    });
    assert_eq!(builder().register(&plugin), Ok(()));
}

#[test]
fn an_invalid_pipeline_is_refused_with_the_validator_reason() {
    let plugin = TestPlugin::new("alpha").with(|m| {
        m.available_pipelines = Some(vec![test_pipeline("bad-loop")]);
    });
    let mut builder = builder();
    let issues = builder.register(&plugin).expect_err("refused");
    assert_eq!(
        issues,
        [PluginIssue::InvalidPipeline {
            pipeline: "bad-loop".to_owned(),
            reason: "the stage is on a cycle".to_owned(),
        }]
    );
    let registry = builder.build(Arc::new(NoActivity));
    let entry = &registry.entries()[0];
    // The metadata is valid, so it is shown, but the plugin cannot be used.
    assert!(entry.info().is_some());
    assert_eq!(registry.state(entry), PluginState::Error);
}

#[test]
fn a_pipeline_identifier_declared_twice_is_refused() {
    let registry = registry(&[
        TestPlugin::new("alpha"),
        TestPlugin::new("beta").with(|m| {
            m.available_pipelines = Some(vec![test_pipeline("alpha-chain")]);
        }),
    ]);
    assert_eq!(
        registry.entries()[1].issues(),
        [PluginIssue::DuplicatePipeline {
            pipeline: "alpha-chain".to_owned()
        }]
    );
}

#[test]
fn lookups_by_identifier_and_protocol() {
    let registry = registry(&[
        TestPlugin::new("alpha"),
        TestPlugin::new("beta").with(|m| m.protocol = Some("other-protocol".to_owned())),
        TestPlugin::new("gamma"),
    ]);
    assert_eq!(
        registry.get("beta").map(swr_plugin::PluginEntry::position),
        Some(1)
    );
    assert!(registry.get("delta").is_none());
    let ids: Vec<_> = registry
        .by_protocol("test-protocol")
        .iter()
        .filter_map(|e| e.id())
        .collect();
    assert_eq!(ids, ["alpha", "gamma"]);
    assert_eq!(
        registry.by_protocol("unknown"),
        [] as [&swr_plugin::PluginEntry; 0]
    );
}

#[test]
fn the_empty_registry_lists_nothing() {
    let registry = PluginRegistry::empty();
    assert!(registry.is_empty());
    assert_eq!(registry.entries(), []);
    assert!(registry.get("alpha").is_none());
    let built = builder().build(Arc::new(NoActivity));
    assert!(built.is_empty());
}

struct Running(&'static str);

impl PipelineActivity for Running {
    fn is_running(&self, pipeline: &str) -> bool {
        pipeline == self.0
    }
}

#[test]
fn a_plugin_whose_pipeline_runs_is_running() {
    let mut builder = builder();
    for plugin in [TestPlugin::new("alpha"), TestPlugin::new("beta")] {
        builder.register(&plugin).expect("valid");
    }
    let registry = builder.build(Arc::new(Running("beta-chain")));
    let state = |id| registry.state(registry.get(id).expect("registered"));
    assert_eq!(state("alpha"), PluginState::Available);
    assert_eq!(state("beta"), PluginState::Running);
}

#[test]
fn a_plugin_for_another_platform_is_unsupported() {
    let plugin = TestPlugin::new("alpha").with(|m| {
        if let Some(hardware) = m.hardware_requirements.as_mut() {
            hardware.platforms = vec![PlatformTarget::WindowsX86_64];
        }
    });
    let mut builder = builder();
    let issues = builder.register(&plugin).expect_err("not here");
    assert_eq!(
        issues,
        [PluginIssue::UnsupportedPlatform {
            current: Some(PlatformTarget::LinuxArm64)
        }]
    );
    let registry = builder.build(Arc::new(Running("alpha-chain")));
    let entry = registry.get("alpha").expect("listed");
    assert_eq!(registry.state(entry), PluginState::Unsupported);
    assert_eq!(
        registry.by_protocol("test-protocol"),
        [] as [&swr_plugin::PluginEntry; 0]
    );
}

#[test]
fn dependencies_must_be_usable_and_recent_enough() {
    let needs = |plugin: &str, version: Version| {
        let dependency = Dependency {
            plugin: plugin.to_owned(),
            min_version: version,
        };
        move |m: &mut PluginMetadata| m.dependencies = Some(vec![dependency])
    };
    let registry = registry(&[
        TestPlugin::new("base"),
        // Satisfied.
        TestPlugin::new("ok").with(needs("base", Version::new(0, 1, 0))),
        // Too old.
        TestPlugin::new("newer").with(needs("base", Version::new(2, 0, 0))),
        // Absent.
        TestPlugin::new("absent").with(needs("nowhere", Version::new(1, 0, 0))),
        // Depends on a refused plugin: refused in turn.
        TestPlugin::new("chained").with(needs("absent", Version::new(0, 1, 0))),
    ]);
    let state = |id| registry.state(registry.get(id).expect("listed"));
    assert_eq!(state("base"), PluginState::Available);
    assert_eq!(state("ok"), PluginState::Available);
    for id in ["newer", "absent", "chained"] {
        assert_eq!(state(id), PluginState::Error, "{id}");
        let entry = registry.get(id).expect("listed");
        assert_eq!(entry.issues()[0].code(), "plugin.missing_dependency");
    }
}

#[test]
fn a_plugin_cannot_depend_on_itself() {
    let plugin = TestPlugin::new("alpha").with(|m| {
        m.dependencies = Some(vec![Dependency {
            plugin: "alpha".to_owned(),
            min_version: Version::new(0, 1, 0),
        }]);
    });
    let issues = builder().register(&plugin).expect_err("refused");
    assert_eq!(issues[0].field(), Field::Dependencies);
}

#[test]
fn platform_names_are_stable() {
    let names: Vec<_> = PlatformTarget::ALL.iter().map(|p| p.name()).collect();
    assert_eq!(names, ["linux-arm64", "linux-x86_64", "windows-x86_64"]);
    assert_eq!(PluginState::Unsupported.name(), "unsupported");
}
