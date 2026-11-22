// SPDX-License-Identifier: GPL-3.0-or-later

//! Why a pipeline definition was refused: every issue the validator found, each with a code, a
//! class (`invalid_input`, or `unsupported` for a valid shape contract version 1 does not run) and
//! where it is.

use std::fmt;

use swr_core::{ErrorClass, FieldError};
use swr_plugin::DataKind;

/// Codes of this crate, namespaced and never reused.
pub const ERROR_CODES: &[&str] = &[
    "pipeline.invalid_definition",
    "pipeline.unsupported_definition",
    "pipeline.unsupported_contract",
    "pipeline.too_large",
    "pipeline.invalid_identifier",
    "pipeline.invalid_name",
    "pipeline.no_stages",
    "pipeline.duplicate_stage",
    "pipeline.duplicate_port",
    "pipeline.invalid_endpoint",
    "pipeline.unknown_stage",
    "pipeline.unknown_port",
    "pipeline.kind_mismatch",
    "pipeline.attribute_mismatch",
    "pipeline.missing_capacity",
    "pipeline.invalid_capacity",
    "pipeline.input_linked_twice",
    "pipeline.unconnected_input",
    "pipeline.unconnected_output",
    "pipeline.no_source",
    "pipeline.cycle",
    "pipeline.unreachable_stage",
    "pipeline.non_linear",
    "pipeline.stage_not_implemented",
    "pipeline.stage_unsupported",
    "pipeline.unknown_stage_values",
    "pipeline.invalid_parameters",
    "pipeline.contract_mismatch",
    "pipeline.stage_port_mismatch",
    "pipeline.stage_build_failed",
    "pipeline.stage_failed",
    "pipeline.unknown_parameter",
    "pipeline.parameter_type",
    "pipeline.parameter_range",
    "pipeline.parameter_choice",
    "pipeline.parameter_text",
    "pipeline.invalid_parameter_descriptor",
    "pipeline.restart_required",
    "pipeline.changes_busy",
    "pipeline.output_stalled",
    "pipeline.busy",
    "pipeline.closed",
    "pipeline.command_timeout",
    "pipeline.source_unavailable",
    "pipeline.thread_unavailable",
    "pipeline.still_stopping",
    "pipeline.stages_lost",
    "pipeline.sink_missing",
    "pipeline.plan_mismatch",
    "pipeline.source_in_use",
    "pipeline.no_input",
    "pipeline.input_drops",
    "pipeline.lock_lost",
    "pipeline.illegal_transition",
    "pipeline.not_implemented",
    "pipeline.unsupported",
    "pipeline.not_buildable",
    "pipeline.stage_panicked",
    "pipeline.stage_unresponsive",
    "pipeline.data_errors",
    "pipeline.sink_refused",
    "pipeline.unknown_instance",
    "pipeline.instance_invalid",
    "pipeline.instance_exists",
    "pipeline.too_many_instances",
    "pipeline.source_not_ready",
    "pipeline.hardware_insufficient",
    "pipeline.satellite_invalid",
    "pipeline.tuning_failed",
    "pipeline.source_read_only",
    "pipeline.parameters_not_saved",
];

/// Which identifier of a definition is invalid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdentifierField {
    /// The pipeline's.
    Pipeline,
    /// A stage's.
    Stage,
    /// A stage kind.
    StageKind,
    /// A port name.
    Port,
}

impl IdentifierField {
    fn name(self) -> &'static str {
        match self {
            Self::Pipeline => "pipeline identifier",
            Self::Stage => "stage identifier",
            Self::StageKind => "stage kind",
            Self::Port => "port name",
        }
    }
}

/// Why a valid graph is not a linear chain (contract version 1 runs linear chains only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NonLinear {
    /// The source feeds more than one link.
    SourceFanOut,
    /// An output feeds more than one link.
    OutputFanOut {
        /// The stage.
        stage: String,
        /// Its output.
        port: String,
    },
    /// A stage has more than one input.
    MultipleInputs {
        /// The stage.
        stage: String,
    },
    /// A stage has more than one output.
    MultipleOutputs {
        /// The stage.
        stage: String,
    },
    /// More than one link reaches the sink.
    MultipleSinks,
}

/// One problem of a definition. `link` values are indexes in the definition's `links`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issue {
    /// Written for another contract version; nothing else was checked.
    UnsupportedContract {
        /// The declared version.
        found: u32,
    },
    /// More stages or links than the limits; nothing else was checked.
    TooLarge {
        /// Stages declared.
        stages: usize,
        /// Links declared.
        links: usize,
    },
    /// An identifier is not valid.
    InvalidIdentifier {
        /// Which one.
        field: IdentifierField,
        /// Its text.
        value: String,
    },
    /// The name is empty, too long or has control characters.
    InvalidName,
    /// The definition has no stage.
    NoStages,
    /// Two stages have the same identifier.
    DuplicateStage {
        /// The identifier.
        stage: String,
    },
    /// Two ports of a stage have the same name.
    DuplicatePort {
        /// The stage.
        stage: String,
        /// The name.
        port: String,
    },
    /// A link starts at the sink or ends at the source.
    InvalidEndpoint {
        /// The link.
        link: usize,
    },
    /// A link names a stage that does not exist.
    UnknownStage {
        /// The link.
        link: usize,
        /// The stage named.
        stage: String,
    },
    /// A link names a port the stage does not have in that direction.
    UnknownPort {
        /// The link.
        link: usize,
        /// The stage.
        stage: String,
        /// The port named.
        port: String,
    },
    /// The two ends of a link carry different data kinds.
    KindMismatch {
        /// The link.
        link: usize,
        /// Kind given at the start.
        from: DataKind,
        /// Kind taken at the end.
        to: DataKind,
    },
    /// The two ends of a link declare different format attributes (sample format, unit size).
    AttributeMismatch {
        /// The link.
        link: usize,
        /// Which attribute.
        mismatch: swr_plugin::PortMismatch,
    },
    /// A link has no capacity.
    MissingCapacity {
        /// The link.
        link: usize,
    },
    /// A fixed capacity of 0 or beyond the limit.
    InvalidCapacity {
        /// The link.
        link: usize,
        /// The capacity declared.
        value: usize,
    },
    /// An input is fed by more than one link.
    InputLinkedTwice {
        /// The stage.
        stage: String,
        /// The input.
        port: String,
    },
    /// An input is fed by no link.
    UnconnectedInput {
        /// The stage.
        stage: String,
        /// The input.
        port: String,
    },
    /// An output feeds no link.
    UnconnectedOutput {
        /// The stage.
        stage: String,
        /// The output.
        port: String,
    },
    /// No link starts at the source.
    NoSource,
    /// The stages form a cycle; `stage` is one of them.
    Cycle {
        /// A stage on the cycle.
        stage: String,
    },
    /// A stage cannot be reached from the source.
    Unreachable {
        /// The stage.
        stage: String,
    },
    /// A valid graph that contract version 1 does not run.
    NonLinear(NonLinear),
}

impl Issue {
    /// Stable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnsupportedContract { .. } => "pipeline.unsupported_contract",
            Self::TooLarge { .. } => "pipeline.too_large",
            Self::InvalidIdentifier { .. } => "pipeline.invalid_identifier",
            Self::InvalidName => "pipeline.invalid_name",
            Self::NoStages => "pipeline.no_stages",
            Self::DuplicateStage { .. } => "pipeline.duplicate_stage",
            Self::DuplicatePort { .. } => "pipeline.duplicate_port",
            Self::InvalidEndpoint { .. } => "pipeline.invalid_endpoint",
            Self::UnknownStage { .. } => "pipeline.unknown_stage",
            Self::UnknownPort { .. } => "pipeline.unknown_port",
            Self::KindMismatch { .. } => "pipeline.kind_mismatch",
            Self::AttributeMismatch { .. } => "pipeline.attribute_mismatch",
            Self::MissingCapacity { .. } => "pipeline.missing_capacity",
            Self::InvalidCapacity { .. } => "pipeline.invalid_capacity",
            Self::InputLinkedTwice { .. } => "pipeline.input_linked_twice",
            Self::UnconnectedInput { .. } => "pipeline.unconnected_input",
            Self::UnconnectedOutput { .. } => "pipeline.unconnected_output",
            Self::NoSource => "pipeline.no_source",
            Self::Cycle { .. } => "pipeline.cycle",
            Self::Unreachable { .. } => "pipeline.unreachable_stage",
            Self::NonLinear(_) => "pipeline.non_linear",
        }
    }

    /// `Unsupported` for a definition written for another contract version or a shape version 1
    /// does not run; `InvalidInput` otherwise.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::UnsupportedContract { .. } | Self::NonLinear(_) => ErrorClass::Unsupported,
            _ => ErrorClass::InvalidInput,
        }
    }

    /// Where the issue is: `pipeline`, `stages.<id>`, `stages.<id>.<port>` or `links[<index>]`.
    #[must_use]
    pub fn location(&self) -> String {
        match self {
            Self::UnsupportedContract { .. }
            | Self::TooLarge { .. }
            | Self::InvalidName
            | Self::NoStages
            | Self::NoSource
            | Self::NonLinear(NonLinear::SourceFanOut | NonLinear::MultipleSinks) => {
                "pipeline".to_owned()
            }
            Self::InvalidIdentifier { field, value } => match field {
                IdentifierField::Pipeline => "pipeline".to_owned(),
                _ => format!("stages.{value}"),
            },
            Self::DuplicateStage { stage }
            | Self::Cycle { stage }
            | Self::Unreachable { stage }
            | Self::NonLinear(
                NonLinear::MultipleInputs { stage } | NonLinear::MultipleOutputs { stage },
            ) => format!("stages.{stage}"),
            Self::DuplicatePort { stage, port }
            | Self::InputLinkedTwice { stage, port }
            | Self::UnconnectedInput { stage, port }
            | Self::UnconnectedOutput { stage, port }
            | Self::NonLinear(NonLinear::OutputFanOut { stage, port }) => {
                format!("stages.{stage}.{port}")
            }
            Self::InvalidEndpoint { link }
            | Self::UnknownStage { link, .. }
            | Self::UnknownPort { link, .. }
            | Self::KindMismatch { link, .. }
            | Self::AttributeMismatch { link, .. }
            | Self::MissingCapacity { link }
            | Self::InvalidCapacity { link, .. } => format!("links[{link}]"),
        }
    }
}

impl fmt::Display for Issue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedContract { found } => write!(
                f,
                "written for pipeline contract version {found}; version {} is supported",
                swr_plugin::CONTRACT_VERSION
            ),
            Self::TooLarge { stages, links } => write!(
                f,
                "{stages} stages and {links} links exceed the limits ({} and {})",
                crate::MAX_STAGES,
                crate::MAX_LINKS
            ),
            Self::InvalidIdentifier { field, .. } => write!(f, "invalid {}", field.name()),
            Self::InvalidName => f.write_str("the name is empty, too long or not printable"),
            Self::NoStages => f.write_str("the pipeline has no stage"),
            Self::DuplicateStage { .. } => f.write_str("two stages have this identifier"),
            Self::DuplicatePort { .. } => f.write_str("two ports of the stage have this name"),
            Self::InvalidEndpoint { .. } => {
                f.write_str("a link cannot start at the sink or end at the source")
            }
            Self::UnknownStage { stage, .. } => write!(f, "no stage `{stage}`"),
            Self::UnknownPort { stage, port, .. } => {
                write!(f, "stage `{stage}` has no port `{port}` in that direction")
            }
            Self::KindMismatch { from, to, .. } => {
                write!(f, "the link carries `{from}` into a port that takes `{to}`")
            }
            Self::AttributeMismatch { mismatch, .. } => match mismatch {
                swr_plugin::PortMismatch::SampleFormat => {
                    f.write_str("the two ends declare different sample formats")
                }
                swr_plugin::PortMismatch::UnitSize => {
                    f.write_str("the two ends declare different unit sizes")
                }
                swr_plugin::PortMismatch::Kind { from, to } => {
                    write!(f, "the link carries `{from}` into a port that takes `{to}`")
                }
            },
            Self::MissingCapacity { .. } => f.write_str("the link has no capacity"),
            Self::InvalidCapacity { value, .. } => write!(
                f,
                "capacity {value} is outside 1 to {}",
                swr_plugin::MAX_LINK_CAPACITY
            ),
            Self::InputLinkedTwice { .. } => f.write_str("the input is fed by more than one link"),
            Self::UnconnectedInput { .. } => f.write_str("the input is not fed"),
            Self::UnconnectedOutput { .. } => f.write_str("the output feeds nothing"),
            Self::NoSource => f.write_str("no link starts at the source"),
            Self::Cycle { .. } => f.write_str("the stage is on a cycle"),
            Self::Unreachable { .. } => f.write_str("the stage cannot be reached from the source"),
            Self::NonLinear(reason) => {
                f.write_str("contract version 1 runs linear chains only: ")?;
                match reason {
                    NonLinear::SourceFanOut => f.write_str("the source feeds several links"),
                    NonLinear::OutputFanOut { .. } => f.write_str("the output feeds several links"),
                    NonLinear::MultipleInputs { .. } => f.write_str("the stage has several inputs"),
                    NonLinear::MultipleOutputs { .. } => {
                        f.write_str("the stage has several outputs")
                    }
                    NonLinear::MultipleSinks => f.write_str("several links reach the sink"),
                }
            }
        }
    }
}

/// A refused definition: every issue found, in a stable order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefinitionError {
    issues: Vec<Issue>,
}

impl DefinitionError {
    pub(crate) fn new(issues: Vec<Issue>) -> Self {
        Self { issues }
    }

    /// The issues, at least one.
    #[must_use]
    pub fn issues(&self) -> &[Issue] {
        &self.issues
    }

    /// `pipeline.unsupported_definition` when every issue is `Unsupported`, otherwise
    /// `pipeline.invalid_definition`.
    #[must_use]
    pub fn code(&self) -> &'static str {
        if self.class() == ErrorClass::Unsupported {
            "pipeline.unsupported_definition"
        } else {
            "pipeline.invalid_definition"
        }
    }

    /// `Unsupported` when every issue is, otherwise `InvalidInput`.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        if self
            .issues
            .iter()
            .all(|i| i.class() == ErrorClass::Unsupported)
        {
            ErrorClass::Unsupported
        } else {
            ErrorClass::InvalidInput
        }
    }
}

impl fmt::Display for DefinitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the pipeline definition was refused ({} issue{})",
            self.issues.len(),
            if self.issues.len() == 1 { "" } else { "s" }
        )
    }
}

impl std::error::Error for DefinitionError {}

impl From<DefinitionError> for swr_core::Error {
    fn from(error: DefinitionError) -> Self {
        let mut core =
            swr_core::Error::new("pipeline", error.code(), error.class(), error.to_string());
        for issue in &error.issues {
            core = core.with_field(FieldError {
                field: issue.location(),
                code: issue.code(),
                message: issue.to_string(),
            });
        }
        core
    }
}
