// SPDX-License-Identifier: GPL-3.0-or-later

//! The pipeline graph: a definition that passed the validator. Identifiers are checked, every link
//! is resolved to stage and port indexes, and the stages and links are in execution order.

use swr_core::PerformanceProfile;
use swr_plugin::{DataKind, LinkCapacity, Version};

use crate::ident::Identifier;

/// A typed port of a stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    /// Name, unique among the ports of the stage.
    pub name: Identifier,
    /// What it takes or gives.
    pub kind: DataKind,
    /// Format attributes (task 068).
    pub attributes: swr_plugin::PortAttributes,
}

/// A stage of the graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stage {
    /// Identifier in the pipeline.
    pub id: Identifier,
    /// The stage kind that builds it (task 069 resolves it through the plugin registry).
    pub kind: Identifier,
    /// Inputs.
    pub inputs: Vec<Port>,
    /// Outputs.
    pub outputs: Vec<Port>,
}

/// One end of a resolved link. Indexes are valid for the graph that holds the link.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Node {
    /// The source (start of a link).
    Source,
    /// The product sink (end of a link).
    Sink,
    /// Port `port` of stage `stage`: an output at the start of a link, an input at its end.
    Stage {
        /// Index in [`PipelineGraph::stages`].
        stage: usize,
        /// Index in the stage's outputs (start) or inputs (end).
        port: usize,
    },
}

/// A resolved link.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    /// Start.
    pub from: Node,
    /// End.
    pub to: Node,
    /// The data kind it carries (the same at both ends).
    pub kind: DataKind,
    /// Its bounded capacity.
    pub capacity: LinkCapacity,
}

/// A validated pipeline. Contract version 1: a linear chain, stages in execution order, links in
/// chain order (the source link first, then the output link of each stage).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineGraph {
    pub(crate) id: Identifier,
    pub(crate) name: String,
    pub(crate) version: Version,
    pub(crate) stages: Vec<Stage>,
    pub(crate) links: Vec<Link>,
}

impl PipelineGraph {
    /// Identifier of the pipeline.
    #[must_use]
    pub fn id(&self) -> &Identifier {
        &self.id
    }

    /// Name shown to the operator.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Version of the definition.
    #[must_use]
    pub fn version(&self) -> Version {
        self.version
    }

    /// Stages, in execution order.
    #[must_use]
    pub fn stages(&self) -> &[Stage] {
        &self.stages
    }

    /// Links, in chain order.
    #[must_use]
    pub fn links(&self) -> &[Link] {
        &self.links
    }

    /// The link that starts at the source.
    #[must_use]
    pub fn source_link(&self) -> &Link {
        // The validator guarantees exactly one, placed first.
        &self.links[0]
    }

    /// The link that reaches the sink, when the chain ends there.
    #[must_use]
    pub fn sink_link(&self) -> Option<&Link> {
        self.links.iter().find(|l| l.to == Node::Sink)
    }

    /// The stage with identifier `id`.
    #[must_use]
    pub fn stage(&self, id: &str) -> Option<(usize, &Stage)> {
        self.stages
            .iter()
            .enumerate()
            .find(|(_, s)| s.id.as_str() == id)
    }

    /// The capacity of each link on this machine, in link order.
    #[must_use]
    pub fn capacities(&self, profile: &PerformanceProfile) -> Vec<usize> {
        self.links
            .iter()
            .map(|l| l.capacity.resolve(profile))
            .collect()
    }
}
