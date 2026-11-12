// SPDX-License-Identifier: GPL-3.0-or-later

//! The definition validator: valid chains, every invalid case with its reason, shapes contract
//! version 1 does not run, and random definitions that never make it panic
//! (docs/modules/swr-pipeline.md#tests). No hardware.

#![allow(clippy::unwrap_used, clippy::panic)]

use proptest::prelude::*;
use swr_core::ErrorClass;
use swr_pipeline::{IdentifierField, Issue, Node, NonLinear, PipelineGraph, validate};
use swr_plugin::{
    CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity, LinkDescriptor,
    PipelineDescriptor, PortDescriptor, StageDescriptor, Version,
};

const PROCESSING: LinkCapacity = LinkCapacity::Class(CapacityClass::Processing);
const DECODE: LinkCapacity = LinkCapacity::Class(CapacityClass::Decode);
const PRODUCT: LinkCapacity = LinkCapacity::Class(CapacityClass::Product);

fn stage(id: &str, input: Option<DataKind>, output: Option<DataKind>) -> StageDescriptor {
    StageDescriptor {
        id: id.to_owned(),
        kind: format!("test.{id}"),
        inputs: input
            .map(|k| PortDescriptor::new("in", k))
            .into_iter()
            .collect(),
        outputs: output
            .map(|k| PortDescriptor::new("out", k))
            .into_iter()
            .collect(),
    }
}

fn link(from: Endpoint, to: Endpoint, capacity: LinkCapacity) -> LinkDescriptor {
    LinkDescriptor::new(from, to, capacity)
}

fn out(stage: &str) -> Endpoint {
    Endpoint::stage(stage, "out")
}

fn inp(stage: &str) -> Endpoint {
    Endpoint::stage(stage, "in")
}

/// source → convert (iq → complex) → demod (complex → soft) → decode (soft → products) → sink
fn chain() -> PipelineDescriptor {
    PipelineDescriptor {
        id: "test-chain".to_owned(),
        name: "Test chain".to_owned(),
        version: Version::new(1, 0, 0),
        contract_version: CONTRACT_VERSION,
        stages: vec![
            stage("convert", Some(DataKind::Iq), Some(DataKind::Complex)),
            stage(
                "demod",
                Some(DataKind::Complex),
                Some(DataKind::SoftSymbols),
            ),
            stage(
                "decode",
                Some(DataKind::SoftSymbols),
                Some(DataKind::Products),
            ),
        ],
        links: vec![
            link(Endpoint::Source, inp("convert"), PROCESSING),
            link(out("convert"), inp("demod"), LinkCapacity::Fixed(4)),
            link(out("demod"), inp("decode"), DECODE),
            link(out("decode"), Endpoint::Sink, PRODUCT),
        ],
    }
}

fn issues(definition: &PipelineDescriptor) -> Vec<Issue> {
    validate(definition).unwrap_err().issues().to_vec()
}

fn ok(definition: &PipelineDescriptor) -> PipelineGraph {
    validate(definition).unwrap_or_else(|e| panic!("{:?}", e.issues()))
}

// ---- valid definitions ------------------------------------------------------------------------

#[test]
fn a_linear_chain_is_accepted_in_execution_order() {
    let graph = ok(&chain());
    assert_eq!(graph.id().as_str(), "test-chain");
    assert_eq!(graph.name(), "Test chain");
    assert_eq!(graph.version(), Version::new(1, 0, 0));
    let ids: Vec<_> = graph.stages().iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["convert", "demod", "decode"]);
    assert_eq!(graph.source_link().from, Node::Source);
    assert_eq!(graph.source_link().kind, DataKind::Iq);
    assert_eq!(graph.sink_link().unwrap().kind, DataKind::Products);
    assert_eq!(graph.stage("demod").unwrap().0, 1);
    assert_links_follow_the_chain(&graph);
}

#[test]
fn stages_and_links_declared_in_any_order_are_ordered_by_the_chain() {
    let mut definition = chain();
    definition.stages.reverse();
    definition.links.rotate_left(2);
    let graph = ok(&definition);
    let ids: Vec<_> = graph.stages().iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["convert", "demod", "decode"]);
    assert_links_follow_the_chain(&graph);
}

#[test]
fn a_chain_may_end_without_the_sink() {
    let definition = PipelineDescriptor {
        stages: vec![stage("measure", Some(DataKind::Iq), None)],
        links: vec![link(Endpoint::Source, inp("measure"), PROCESSING)],
        ..chain()
    };
    let graph = ok(&definition);
    assert!(graph.sink_link().is_none());
    assert_eq!(graph.links().len(), 1);
}

/// Every link index points into the graph, kinds match at both ends, and each stage's input is
/// the end of the previous link.
fn assert_links_follow_the_chain(graph: &PipelineGraph) {
    assert_eq!(
        graph.links().len(),
        graph.stages().len() + usize::from(graph.sink_link().is_some())
    );
    for (position, link) in graph.links().iter().enumerate() {
        if let Node::Stage { stage, port } = link.from {
            assert_eq!(stage + 1, position);
            assert_eq!(graph.stages()[stage].outputs[port].kind, link.kind);
        }
        if let Node::Stage { stage, port } = link.to {
            assert_eq!(stage, position);
            assert_eq!(graph.stages()[stage].inputs[port].kind, link.kind);
        }
    }
}

#[test]
fn capacities_resolve_with_the_profile() {
    let graph = ok(&chain());
    let platform = swr_core::Platform::from_description(
        swr_core::PlatformDescription::from_identification(
            swr_core::PlatformInfo::detect(),
            swr_core::OsFamily::Linux,
        ),
        &swr_core::ProfileOverrides::new(),
    );
    let profile = platform.profile();
    assert_eq!(
        graph.capacities(profile),
        [
            profile.count(swr_core::Parameter::ProcessingQueueCapacity),
            4,
            profile.count(swr_core::Parameter::DecodeQueueCapacity),
            profile.count(swr_core::Parameter::ProductQueueCapacity),
        ]
    );
}

// ---- invalid definitions ----------------------------------------------------------------------

#[test]
fn a_port_type_mismatch_is_refused_and_nothing_else_is_reported_for_it() {
    let mut definition = chain();
    definition.stages[1].inputs[0].kind = DataKind::Real;
    assert_eq!(
        issues(&definition),
        [Issue::KindMismatch {
            link: 1,
            from: DataKind::Complex,
            to: DataKind::Real,
        }]
    );
    // The source gives IQ blocks and the sink takes products.
    let mut definition = chain();
    definition.stages[0].inputs[0].kind = DataKind::Complex;
    definition.stages[2].outputs[0].kind = DataKind::Packets;
    let found = issues(&definition);
    assert!(found.contains(&Issue::KindMismatch {
        link: 0,
        from: DataKind::Iq,
        to: DataKind::Complex
    }));
    assert!(found.contains(&Issue::KindMismatch {
        link: 3,
        from: DataKind::Packets,
        to: DataKind::Products
    }));
}

#[test]
fn ports_with_different_declared_attributes_are_refused() {
    use swr_plugin::PortAttributes;
    let sized = |size| PortAttributes {
        unit_size: Some(size),
        ..PortAttributes::default()
    };
    let mut definition = chain();
    definition.stages[1].outputs[0] =
        PortDescriptor::new("out", DataKind::SoftSymbols).with_attributes(sized(8192));
    definition.stages[2].inputs[0] =
        PortDescriptor::new("in", DataKind::SoftSymbols).with_attributes(sized(1024));
    assert_eq!(
        issues(&definition),
        [Issue::AttributeMismatch {
            link: 2,
            mismatch: swr_plugin::PortMismatch::UnitSize
        }]
    );
    // An attribute declared on one side only is checked at run time.
    definition.stages[1].outputs[0].attributes = PortAttributes::default();
    ok(&definition);
}

#[test]
fn a_cycle_is_refused() {
    // convert → demod → loop → demod: demod has two inputs fed by the cycle.
    let mut definition = chain();
    definition.stages.push(StageDescriptor {
        id: "loop".to_owned(),
        kind: "test.loop".to_owned(),
        inputs: vec![PortDescriptor::new("in", DataKind::Complex)],
        outputs: vec![PortDescriptor::new("out", DataKind::Complex)],
    });
    definition.stages[1]
        .inputs
        .push(PortDescriptor::new("back", DataKind::Complex));
    definition.stages[1]
        .outputs
        .push(PortDescriptor::new("tap", DataKind::Complex));
    definition
        .links
        .push(link(Endpoint::stage("demod", "tap"), inp("loop"), DECODE));
    definition
        .links
        .push(link(out("loop"), Endpoint::stage("demod", "back"), DECODE));
    let found = issues(&definition);
    assert!(
        found
            .iter()
            .any(|i| matches!(i, Issue::Cycle { stage } if stage == "demod" || stage == "loop")),
        "{found:?}"
    );
    let error = validate(&definition).unwrap_err();
    assert_eq!(error.class(), ErrorClass::InvalidInput);
    assert_eq!(error.code(), "pipeline.invalid_definition");
}

#[test]
fn a_cycle_without_a_way_in_is_also_unreachable() {
    let mut definition = chain();
    definition
        .stages
        .push(stage("a", Some(DataKind::Real), Some(DataKind::Real)));
    definition
        .stages
        .push(stage("b", Some(DataKind::Real), Some(DataKind::Real)));
    definition.links.push(link(out("a"), inp("b"), DECODE));
    definition.links.push(link(out("b"), inp("a"), DECODE));
    let found = issues(&definition);
    assert!(found.iter().any(|i| matches!(i, Issue::Cycle { .. })));
    assert!(found.contains(&Issue::Unreachable {
        stage: "a".to_owned()
    }));
    assert!(found.contains(&Issue::Unreachable {
        stage: "b".to_owned()
    }));
}

#[test]
fn duplicate_identifiers_are_refused() {
    let mut definition = chain();
    definition.stages[2].id = "demod".to_owned();
    assert!(issues(&definition).contains(&Issue::DuplicateStage {
        stage: "demod".to_owned()
    }));
    let mut definition = chain();
    definition.stages[0]
        .outputs
        .push(PortDescriptor::new("in", DataKind::Complex));
    assert!(issues(&definition).contains(&Issue::DuplicatePort {
        stage: "convert".to_owned(),
        port: "in".to_owned()
    }));
}

#[test]
fn zero_too_large_or_missing_capacity_is_refused() {
    let mut definition = chain();
    definition.links[1].capacity = Some(LinkCapacity::Fixed(0));
    definition.links[2].capacity = None;
    definition.links[3].capacity = Some(LinkCapacity::Fixed(swr_plugin::MAX_LINK_CAPACITY + 1));
    assert_eq!(
        issues(&definition),
        [
            Issue::InvalidCapacity { link: 1, value: 0 },
            Issue::MissingCapacity { link: 2 },
            Issue::InvalidCapacity {
                link: 3,
                value: swr_plugin::MAX_LINK_CAPACITY + 1
            },
        ]
    );
    let mut definition = chain();
    definition.links[1].capacity = Some(LinkCapacity::Fixed(swr_plugin::MAX_LINK_CAPACITY));
    ok(&definition);
}

#[test]
fn identifiers_and_name_are_checked() {
    let mut definition = chain();
    definition.id = "Bad Id".to_owned();
    definition.name = " \n".to_owned();
    definition.stages[0].kind = String::new();
    definition.stages[1].outputs[0].name = "Out!".to_owned();
    let found = issues(&definition);
    assert!(found.contains(&Issue::InvalidIdentifier {
        field: IdentifierField::Pipeline,
        value: "Bad Id".to_owned()
    }));
    assert!(found.contains(&Issue::InvalidName));
    assert!(found.contains(&Issue::InvalidIdentifier {
        field: IdentifierField::StageKind,
        value: String::new()
    }));
    assert!(found.contains(&Issue::InvalidIdentifier {
        field: IdentifierField::Port,
        value: "demod.Out!".to_owned()
    }));
    // A stage that is itself invalid is not reported again as unknown by its links.
    assert!(
        !found
            .iter()
            .any(|i| matches!(i, Issue::UnknownStage { .. }))
    );
}

#[test]
fn unknown_stages_ports_and_wrong_endpoints_are_refused() {
    let mut definition = chain();
    definition.links[1].to = inp("nowhere");
    definition.links[2].from = Endpoint::stage("demod", "in"); // an input used as an output
    definition
        .links
        .push(link(Endpoint::Sink, Endpoint::Source, PROCESSING));
    let found = issues(&definition);
    assert!(found.contains(&Issue::UnknownStage {
        link: 1,
        stage: "nowhere".to_owned()
    }));
    assert!(found.contains(&Issue::UnknownPort {
        link: 2,
        stage: "demod".to_owned(),
        port: "in".to_owned()
    }));
    assert!(found.contains(&Issue::InvalidEndpoint { link: 4 }));
}

#[test]
fn every_port_is_connected_exactly_once_and_the_source_is_used() {
    let mut definition = chain();
    definition.links.remove(0);
    let found = issues(&definition);
    assert!(found.contains(&Issue::NoSource));
    assert!(found.contains(&Issue::UnconnectedInput {
        stage: "convert".to_owned(),
        port: "in".to_owned()
    }));
    let mut definition = chain();
    definition.links.remove(3);
    assert!(issues(&definition).contains(&Issue::UnconnectedOutput {
        stage: "decode".to_owned(),
        port: "out".to_owned()
    }));
    let mut definition = chain();
    definition
        .links
        .push(link(Endpoint::Source, inp("convert"), PROCESSING));
    assert!(issues(&definition).contains(&Issue::InputLinkedTwice {
        stage: "convert".to_owned(),
        port: "in".to_owned()
    }));
}

#[test]
fn empty_too_large_and_other_contract_versions_are_refused() {
    let definition = PipelineDescriptor {
        stages: Vec::new(),
        links: Vec::new(),
        ..chain()
    };
    let found = issues(&definition);
    assert!(found.contains(&Issue::NoStages));
    assert!(found.contains(&Issue::NoSource));

    let mut definition = chain();
    definition.contract_version = 2;
    let error = validate(&definition).unwrap_err();
    assert_eq!(error.issues(), [Issue::UnsupportedContract { found: 2 }]);
    assert_eq!(error.class(), ErrorClass::Unsupported);

    let mut definition = chain();
    definition.stages = (0..=swr_pipeline::MAX_STAGES)
        .map(|n| stage(&format!("s{n}"), None, None))
        .collect();
    assert!(matches!(
        issues(&definition).as_slice(),
        [Issue::TooLarge { .. }]
    ));
}

// ---- valid shapes that contract version 1 does not run ----------------------------------------

#[test]
fn non_linear_shapes_are_unsupported_not_invalid() {
    // The demodulator also feeds a second decoder: fan-out and two sinks.
    let mut definition = chain();
    definition.stages.push(stage(
        "decode2",
        Some(DataKind::SoftSymbols),
        Some(DataKind::Products),
    ));
    definition
        .links
        .push(link(out("demod"), inp("decode2"), DECODE));
    definition
        .links
        .push(link(out("decode2"), Endpoint::Sink, PRODUCT));
    let error = validate(&definition).unwrap_err();
    assert_eq!(error.class(), ErrorClass::Unsupported);
    assert_eq!(error.code(), "pipeline.unsupported_definition");
    assert!(
        error
            .issues()
            .contains(&Issue::NonLinear(NonLinear::OutputFanOut {
                stage: "demod".to_owned(),
                port: "out".to_owned()
            }))
    );
    assert!(
        error
            .issues()
            .contains(&Issue::NonLinear(NonLinear::MultipleSinks))
    );

    // A stage with two inputs, both fed from the source.
    let mut definition = chain();
    definition.stages[0]
        .inputs
        .push(PortDescriptor::new("in2", DataKind::Iq));
    definition.links.push(link(
        Endpoint::Source,
        Endpoint::stage("convert", "in2"),
        PROCESSING,
    ));
    let found = issues(&definition);
    assert!(found.contains(&Issue::NonLinear(NonLinear::SourceFanOut)));
    assert!(found.contains(&Issue::NonLinear(NonLinear::MultipleInputs {
        stage: "convert".to_owned()
    })));
}

#[test]
fn a_shape_issue_is_not_reported_while_the_definition_is_invalid() {
    let mut definition = chain();
    definition.stages.push(stage(
        "decode2",
        Some(DataKind::SoftSymbols),
        Some(DataKind::Products),
    ));
    definition
        .links
        .push(link(out("demod"), inp("decode2"), DECODE));
    definition
        .links
        .push(link(out("decode2"), Endpoint::Sink, PRODUCT));
    definition.links[0].capacity = None;
    let found = issues(&definition);
    assert!(found.contains(&Issue::MissingCapacity { link: 0 }));
    assert!(!found.iter().any(|i| matches!(i, Issue::NonLinear(_))));
}

#[test]
fn an_error_converts_with_one_field_per_issue() {
    let mut definition = chain();
    definition.links[2].capacity = None;
    definition.stages[1].id = "Demod".to_owned();
    let error = validate(&definition).unwrap_err();
    let count = error.issues().len();
    let core: swr_core::Error = error.into();
    assert_eq!(core.module(), "pipeline");
    assert_eq!(core.code(), "pipeline.invalid_definition");
    assert_eq!(core.fields().len(), count);
    assert!(core.fields().iter().any(|f| f.field == "links[2]"));
    for field in core.fields() {
        assert!(swr_core::is_valid_code("pipeline", field.code));
    }
}

// ---- random definitions -----------------------------------------------------------------------

const NAMES: [&str; 5] = ["a", "b", "c", "d", "Bad"];

fn kind() -> impl Strategy<Value = DataKind> {
    prop::sample::select(DataKind::ALL.to_vec())
}

fn endpoint() -> impl Strategy<Value = Endpoint> {
    prop_oneof![
        Just(Endpoint::Source),
        Just(Endpoint::Sink),
        (
            prop::sample::select(NAMES.to_vec()),
            prop::sample::select(vec!["in", "out", "x"])
        )
            .prop_map(|(s, p)| Endpoint::stage(s, p)),
    ]
}

fn capacity() -> impl Strategy<Value = Option<LinkCapacity>> {
    prop_oneof![
        Just(None),
        (0usize..1100).prop_map(|n| Some(LinkCapacity::Fixed(n))),
        Just(Some(PROCESSING)),
        Just(Some(DECODE)),
    ]
}

fn random_definition() -> impl Strategy<Value = PipelineDescriptor> {
    let stage = (
        prop::sample::select(NAMES.to_vec()),
        prop::collection::vec((prop::sample::select(vec!["in", "x", ""]), kind()), 0..3),
        prop::collection::vec((prop::sample::select(vec!["out", "x"]), kind()), 0..3),
    )
        .prop_map(|(id, inputs, outputs)| StageDescriptor {
            id: id.to_owned(),
            kind: format!("test.{}", id.to_lowercase()),
            inputs: inputs
                .into_iter()
                .map(|(n, k)| PortDescriptor::new(n, k))
                .collect(),
            outputs: outputs
                .into_iter()
                .map(|(n, k)| PortDescriptor::new(n, k))
                .collect(),
        });
    let link = (endpoint(), endpoint(), capacity())
        .prop_map(|(from, to, capacity)| LinkDescriptor { from, to, capacity });
    (
        prop::collection::vec(stage, 0..6),
        prop::collection::vec(link, 0..10),
        0u32..3,
    )
        .prop_map(|(stages, links, contract)| PipelineDescriptor {
            id: "random".to_owned(),
            name: "Random".to_owned(),
            version: Version::new(0, 1, 0),
            contract_version: contract,
            stages,
            links,
        })
}

/// A valid chain of `kinds.len() - 1` stages: stage n turns `kinds[n]` into `kinds[n + 1]`.
fn valid_chain() -> impl Strategy<Value = (PipelineDescriptor, bool)> {
    (
        prop::collection::vec(kind(), 1..8),
        any::<bool>(),
        any::<u64>(),
    )
        .prop_map(|(mut kinds, with_sink, seed)| {
            kinds.insert(0, DataKind::Iq);
            if with_sink {
                kinds.push(DataKind::Products);
            }
            let count = kinds.len() - 1;
            // The last stage has no output unless the chain ends at the sink.
            let mut stages: Vec<_> = (0..count)
                .map(|n| {
                    let output = (n + 1 < count || with_sink).then_some(kinds[n + 1]);
                    stage(&format!("s{n}"), Some(kinds[n]), output)
                })
                .collect();
            let mut links = vec![link(Endpoint::Source, inp("s0"), PROCESSING)];
            for n in 1..count {
                links.push(link(
                    out(&format!("s{}", n - 1)),
                    inp(&format!("s{n}")),
                    DECODE,
                ));
            }
            if with_sink {
                links.push(link(
                    out(&format!("s{}", count - 1)),
                    Endpoint::Sink,
                    PRODUCT,
                ));
            }
            // Declaration order does not matter.
            let shift = usize::try_from(seed % 7).unwrap_or(0);
            let stage_shift = shift % stages.len();
            stages.rotate_left(stage_shift);
            let link_shift = shift % links.len();
            links.rotate_left(link_shift);
            (
                PipelineDescriptor {
                    stages,
                    links,
                    ..chain()
                },
                with_sink,
            )
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn random_definitions_never_panic_and_accepted_ones_are_chains(definition in random_definition()) {
        match validate(&definition) {
            Ok(graph) => {
                prop_assert!(!graph.stages().is_empty());
                assert_links_follow_the_chain(&graph);
            }
            Err(error) => {
                prop_assert!(!error.issues().is_empty());
                for issue in error.issues() {
                    prop_assert!(swr_pipeline::ERROR_CODES.contains(&issue.code()));
                    let _ = (issue.to_string(), issue.location());
                }
            }
        }
    }

    #[test]
    fn every_valid_chain_is_accepted((definition, with_sink) in valid_chain()) {
        let graph = ok(&definition);
        prop_assert_eq!(graph.stages().len(), definition.stages.len());
        prop_assert_eq!(graph.sink_link().is_some(), with_sink);
        for (n, stage) in graph.stages().iter().enumerate() {
            prop_assert_eq!(stage.id.as_str(), format!("s{n}"));
        }
        assert_links_follow_the_chain(&graph);
    }
}
