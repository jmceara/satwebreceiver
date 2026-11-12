// SPDX-License-Identifier: GPL-3.0-or-later

//! The definition validator (`docs/architecture/pipelines.md#rules`). It never panics, whatever the
//! definition, and reports every issue it finds rather than the first one.

use std::collections::{HashMap, HashSet, VecDeque};

use swr_plugin::{
    CONTRACT_VERSION, DataKind, Endpoint, LinkCapacity, MAX_LINK_CAPACITY, PipelineDescriptor,
    PortAttributes, PortDescriptor, PortMismatch, compatible,
};

use crate::error::{DefinitionError, IdentifierField, Issue, NonLinear};
use crate::graph::{Link, Node, PipelineGraph, Port, Stage};
use crate::ident::Identifier;

/// Most stages in one definition.
pub const MAX_STAGES: usize = 64;
/// Most links in one definition.
pub const MAX_LINKS: usize = 128;
/// Longest pipeline name, in characters.
pub const MAX_NAME_CHARS: usize = 128;

/// One end of a link once looked up: the node and the kind it carries, or `None` when the end is
/// invalid (already reported).
type Resolved = Option<(Node, DataKind, PortAttributes)>;

/// Validates a definition into a graph.
///
/// # Errors
///
/// [`DefinitionError`] with every issue found: invalid definitions (`invalid_input`), and valid
/// graphs that contract version 1 does not run (`unsupported`, reported only when nothing is
/// invalid).
pub fn validate(definition: &PipelineDescriptor) -> Result<PipelineGraph, DefinitionError> {
    if definition.contract_version != CONTRACT_VERSION {
        return Err(DefinitionError::new(vec![Issue::UnsupportedContract {
            found: definition.contract_version,
        }]));
    }
    if definition.stages.len() > MAX_STAGES || definition.links.len() > MAX_LINKS {
        return Err(DefinitionError::new(vec![Issue::TooLarge {
            stages: definition.stages.len(),
            links: definition.links.len(),
        }]));
    }
    let mut issues = Vec::new();
    let id = Identifier::parse(&definition.id);
    if id.is_none() {
        issues.push(Issue::InvalidIdentifier {
            field: IdentifierField::Pipeline,
            value: definition.id.clone(),
        });
    }
    let name_chars = definition.name.chars().count();
    if name_chars == 0
        || name_chars > MAX_NAME_CHARS
        || definition.name.chars().any(char::is_control)
        || definition.name.trim().is_empty()
    {
        issues.push(Issue::InvalidName);
    }
    if definition.stages.is_empty() {
        issues.push(Issue::NoStages);
    }

    let stages = stages(definition, &mut issues);
    let index: HashMap<&str, usize> = stages
        .iter()
        .enumerate()
        .filter_map(|(i, s)| s.as_ref().map(|s| (s.id.as_str(), i)))
        .collect();
    let declared: HashSet<&str> = definition.stages.iter().map(|s| s.id.as_str()).collect();
    let lookup = Lookup {
        stages: &stages,
        index: &index,
        declared: &declared,
    };
    let mut links = Vec::with_capacity(definition.links.len());
    let mut ends = Vec::with_capacity(definition.links.len());
    for (number, link) in definition.links.iter().enumerate() {
        let (resolved_ends, resolved) = resolve_link(number, link, &lookup, &mut issues);
        ends.push(resolved_ends);
        links.push(resolved);
    }
    // The topology counts every link whose two ends exist, even one with another problem, so that
    // a wrong kind or capacity is not also reported as an unconnected port.
    let edges = Edges::count(&stages, &ends);
    connectivity(&stages, &edges, &mut issues);
    if edges.source == 0 {
        issues.push(Issue::NoSource);
    }
    shape(&stages, &ends, &mut issues);

    if issues.is_empty() {
        linear(&stages, &edges, &mut issues);
    }
    if !issues.is_empty() {
        return Err(DefinitionError::new(issues));
    }
    let (Some(id), Some(stages), Some(links)) = (
        id,
        stages.into_iter().collect::<Option<Vec<_>>>(),
        links.into_iter().collect::<Option<Vec<_>>>(),
    ) else {
        // Every invalid part was reported; nothing invalid is left at this point.
        return Err(DefinitionError::new(vec![Issue::NoStages]));
    };
    Ok(chain(
        id,
        definition.name.clone(),
        definition.version,
        stages,
        &links,
    ))
}

/// Checks the stages: identifiers, kinds, port names and duplicates. A stage is `None` when its
/// identifier is invalid or repeated (links to it are then reported as unknown only if the name is
/// absent altogether).
fn stages(definition: &PipelineDescriptor, issues: &mut Vec<Issue>) -> Vec<Option<Stage>> {
    let mut seen = HashSet::new();
    let mut result = Vec::with_capacity(definition.stages.len());
    for stage in &definition.stages {
        let id = Identifier::parse(&stage.id);
        if id.is_none() {
            issues.push(Issue::InvalidIdentifier {
                field: IdentifierField::Stage,
                value: stage.id.clone(),
            });
        }
        let kind = Identifier::parse(&stage.kind);
        if kind.is_none() {
            issues.push(Issue::InvalidIdentifier {
                field: IdentifierField::StageKind,
                value: stage.kind.clone(),
            });
        }
        let duplicate = !seen.insert(stage.id.as_str());
        if duplicate {
            issues.push(Issue::DuplicateStage {
                stage: stage.id.clone(),
            });
        }
        let mut names = HashSet::new();
        let inputs = ports(&stage.id, &stage.inputs, &mut names, issues);
        let outputs = ports(&stage.id, &stage.outputs, &mut names, issues);
        result.push(match (id, kind, inputs, outputs, duplicate) {
            (Some(id), Some(kind), Some(inputs), Some(outputs), false) => Some(Stage {
                id,
                kind,
                inputs,
                outputs,
            }),
            _ => None,
        });
    }
    result
}

/// Checks the ports of one direction of a stage; `names` holds the names seen in the stage.
fn ports<'a>(
    stage: &str,
    declared: &'a [PortDescriptor],
    names: &mut HashSet<&'a str>,
    issues: &mut Vec<Issue>,
) -> Option<Vec<Port>> {
    let mut ok = true;
    let mut out = Vec::with_capacity(declared.len());
    for port in declared {
        if !names.insert(port.name.as_str()) {
            issues.push(Issue::DuplicatePort {
                stage: stage.to_owned(),
                port: port.name.clone(),
            });
            ok = false;
        }
        if let Some(name) = Identifier::parse(&port.name) {
            out.push(Port {
                name,
                kind: port.kind,
                attributes: port.attributes,
            });
        } else {
            issues.push(Issue::InvalidIdentifier {
                field: IdentifierField::Port,
                value: format!("{stage}.{}", port.name),
            });
            ok = false;
        }
    }
    ok.then_some(out)
}

/// What a link end is looked up in.
struct Lookup<'a> {
    stages: &'a [Option<Stage>],
    index: &'a HashMap<&'a str, usize>,
    /// Every stage identifier declared, valid or not.
    declared: &'a HashSet<&'a str>,
}

/// Looks up one end of a link.
fn end(
    number: usize,
    endpoint: &Endpoint,
    at_start: bool,
    lookup: &Lookup<'_>,
    issues: &mut Vec<Issue>,
) -> Resolved {
    match (endpoint, at_start) {
        (Endpoint::Source, true) => Some((Node::Source, DataKind::Iq, PortAttributes::default())),
        (Endpoint::Sink, false) => {
            Some((Node::Sink, DataKind::Products, PortAttributes::default()))
        }
        (Endpoint::Source, false) | (Endpoint::Sink, true) => {
            issues.push(Issue::InvalidEndpoint { link: number });
            None
        }
        (Endpoint::Stage { stage, port }, _) => {
            let Some(&position) = lookup.index.get(stage.as_str()) else {
                // A declared stage that is itself invalid was reported already.
                if !lookup.declared.contains(stage.as_str()) {
                    issues.push(Issue::UnknownStage {
                        link: number,
                        stage: stage.clone(),
                    });
                }
                return None;
            };
            let declared = lookup.stages[position].as_ref()?;
            let ports = if at_start {
                &declared.outputs
            } else {
                &declared.inputs
            };
            if let Some(p) = ports.iter().position(|p| p.name.as_str() == port) {
                Some((
                    Node::Stage {
                        stage: position,
                        port: p,
                    },
                    ports[p].kind,
                    ports[p].attributes,
                ))
            } else {
                issues.push(Issue::UnknownPort {
                    link: number,
                    stage: stage.clone(),
                    port: port.clone(),
                });
                None
            }
        }
    }
}

/// The two ends of a link, when both exist; the link, when nothing about it is wrong.
fn resolve_link(
    number: usize,
    link: &swr_plugin::LinkDescriptor,
    lookup: &Lookup<'_>,
    issues: &mut Vec<Issue>,
) -> (Option<(Node, Node)>, Option<Link>) {
    let from = end(number, &link.from, true, lookup, issues);
    let to = end(number, &link.to, false, lookup, issues);
    let capacity = match link.capacity {
        None => {
            issues.push(Issue::MissingCapacity { link: number });
            None
        }
        Some(LinkCapacity::Fixed(value)) if value == 0 || value > MAX_LINK_CAPACITY => {
            issues.push(Issue::InvalidCapacity {
                link: number,
                value,
            });
            None
        }
        Some(capacity) => Some(capacity),
    };
    let (Some((from, given, given_attributes)), Some((to, taken, taken_attributes))) = (from, to)
    else {
        return (None, None);
    };
    match compatible((given, given_attributes), (taken, taken_attributes)) {
        Ok(()) => {}
        Err(PortMismatch::Kind { .. }) => {
            issues.push(Issue::KindMismatch {
                link: number,
                from: given,
                to: taken,
            });
            return (Some((from, to)), None);
        }
        Err(mismatch) => {
            issues.push(Issue::AttributeMismatch {
                link: number,
                mismatch,
            });
            return (Some((from, to)), None);
        }
    }
    let link = capacity.map(|capacity| Link {
        from,
        to,
        kind: given,
        capacity,
    });
    (Some((from, to)), link)
}

/// How many links touch each port, and the stage-to-stage edges.
struct Edges {
    /// Per stage, per input: links feeding it.
    feeding: Vec<Vec<usize>>,
    /// Per stage, per output: links it feeds.
    fed: Vec<Vec<usize>>,
    /// Links from the source.
    source: usize,
    /// Links to the sink.
    sink: usize,
}

impl Edges {
    fn count(stages: &[Option<Stage>], ends: &[Option<(Node, Node)>]) -> Self {
        let mut edges = Self {
            feeding: stages
                .iter()
                .map(|s| vec![0; s.as_ref().map_or(0, |s| s.inputs.len())])
                .collect(),
            fed: stages
                .iter()
                .map(|s| vec![0; s.as_ref().map_or(0, |s| s.outputs.len())])
                .collect(),
            source: 0,
            sink: 0,
        };
        for &(from, to) in ends.iter().flatten() {
            match from {
                Node::Source => edges.source += 1,
                Node::Stage { stage, port } => edges.fed[stage][port] += 1,
                Node::Sink => {}
            }
            match to {
                Node::Sink => edges.sink += 1,
                Node::Stage { stage, port } => edges.feeding[stage][port] += 1,
                Node::Source => {}
            }
        }
        edges
    }
}

/// Every input fed exactly once, every output feeding something.
fn connectivity(stages: &[Option<Stage>], edges: &Edges, issues: &mut Vec<Issue>) {
    for (position, stage) in stages.iter().enumerate() {
        let Some(stage) = stage else { continue };
        for (port, count) in stage.inputs.iter().zip(&edges.feeding[position]) {
            let (stage, port) = (stage.id.to_string(), port.name.to_string());
            match count {
                0 => issues.push(Issue::UnconnectedInput { stage, port }),
                1 => {}
                _ => issues.push(Issue::InputLinkedTwice { stage, port }),
            }
        }
        for (port, count) in stage.outputs.iter().zip(&edges.fed[position]) {
            if *count == 0 {
                issues.push(Issue::UnconnectedOutput {
                    stage: stage.id.to_string(),
                    port: port.name.to_string(),
                });
            }
        }
    }
}

/// Cycles and stages the source cannot reach, over the links that were resolved.
fn shape(stages: &[Option<Stage>], ends: &[Option<(Node, Node)>], issues: &mut Vec<Issue>) {
    let count = stages.len();
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut previous: Vec<Vec<usize>> = vec![Vec::new(); count];
    let mut incoming = vec![0usize; count];
    let mut roots = Vec::new();
    for &(from, to) in ends.iter().flatten() {
        match (from, to) {
            (Node::Stage { stage: a, .. }, Node::Stage { stage: b, .. }) => {
                next[a].push(b);
                previous[b].push(a);
                incoming[b] += 1;
            }
            (Node::Source, Node::Stage { stage, .. }) => roots.push(stage),
            _ => {}
        }
    }
    // Kahn: what is left once every stage without a pending producer is removed lies on a cycle
    // or behind one.
    let mut pending = incoming.clone();
    let mut queue: VecDeque<usize> = (0..count).filter(|&s| pending[s] == 0).collect();
    let mut removed = vec![false; count];
    while let Some(stage) = queue.pop_front() {
        removed[stage] = true;
        for &after in &next[stage] {
            pending[after] -= 1;
            if pending[after] == 0 {
                queue.push_back(after);
            }
        }
    }
    // Every stage left has a producer that is left too: walking producers back from any of them
    // must repeat a stage, and the first repeated one is on a cycle.
    if let Some(start) = (0..count).find(|&s| !removed[s]) {
        let mut visited = vec![false; count];
        let mut current = start;
        while !std::mem::replace(&mut visited[current], true) {
            match previous[current].iter().find(|&&p| !removed[p]) {
                Some(&p) => current = p,
                None => break,
            }
        }
        if let Some(stage) = &stages[current] {
            issues.push(Issue::Cycle {
                stage: stage.id.to_string(),
            });
        }
    }
    let mut reached = vec![false; count];
    let mut queue: VecDeque<usize> = roots.into_iter().collect();
    while let Some(stage) = queue.pop_front() {
        if std::mem::replace(&mut reached[stage], true) {
            continue;
        }
        queue.extend(next[stage].iter().copied());
    }
    for (position, stage) in stages.iter().enumerate() {
        if let Some(stage) = stage
            && !reached[position]
        {
            issues.push(Issue::Unreachable {
                stage: stage.id.to_string(),
            });
        }
    }
}

/// Contract version 1: a valid graph must be a single chain.
fn linear(stages: &[Option<Stage>], edges: &Edges, issues: &mut Vec<Issue>) {
    if edges.source > 1 {
        issues.push(Issue::NonLinear(NonLinear::SourceFanOut));
    }
    if edges.sink > 1 {
        issues.push(Issue::NonLinear(NonLinear::MultipleSinks));
    }
    for (position, stage) in stages.iter().enumerate() {
        let Some(stage) = stage else { continue };
        if stage.inputs.len() > 1 {
            issues.push(Issue::NonLinear(NonLinear::MultipleInputs {
                stage: stage.id.to_string(),
            }));
        }
        if stage.outputs.len() > 1 {
            issues.push(Issue::NonLinear(NonLinear::MultipleOutputs {
                stage: stage.id.to_string(),
            }));
        }
        for (port, count) in stage.outputs.iter().zip(&edges.fed[position]) {
            if *count > 1 {
                issues.push(Issue::NonLinear(NonLinear::OutputFanOut {
                    stage: stage.id.to_string(),
                    port: port.name.to_string(),
                }));
            }
        }
    }
}

/// Orders a validated linear graph: stages from the source to the end, links in chain order, node
/// indexes remapped to the new stage order.
fn chain(
    id: Identifier,
    name: String,
    version: swr_plugin::Version,
    stages: Vec<Stage>,
    links: &[Link],
) -> PipelineGraph {
    let after = |node: Node| links.iter().find(|l| l.from == node);
    let mut order = Vec::with_capacity(stages.len());
    let mut chained = Vec::with_capacity(links.len());
    let mut current = after(Node::Source);
    while let Some(link) = current {
        chained.push(*link);
        match link.to {
            Node::Stage { stage, .. } => {
                order.push(stage);
                current = after(Node::Stage { stage, port: 0 });
            }
            Node::Sink | Node::Source => current = None,
        }
    }
    let mut new_index = vec![0usize; stages.len()];
    for (new, &old) in order.iter().enumerate() {
        new_index[old] = new;
    }
    let remap = |node: Node| match node {
        Node::Stage { stage, port } => Node::Stage {
            stage: new_index[stage],
            port,
        },
        other => other,
    };
    for link in &mut chained {
        link.from = remap(link.from);
        link.to = remap(link.to);
    }
    let mut slots: Vec<Option<Stage>> = stages.into_iter().map(Some).collect();
    let stages = order.iter().filter_map(|&old| slots[old].take()).collect();
    PipelineGraph {
        id,
        name,
        version,
        stages,
        links: chained,
    }
}
