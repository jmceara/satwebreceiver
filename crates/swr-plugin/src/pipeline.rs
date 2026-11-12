// SPDX-License-Identifier: GPL-3.0-or-later

//! The types with which a plugin declares a pipeline (`docs/architecture/pipelines.md`).
//!
//! Plain data: the declaration holds strings and numbers as the plugin wrote them, and the Pipeline
//! Engine validates it (`swr_pipeline::validate`). Nothing here runs or knows a protocol.

use std::fmt;

use swr_core::{Parameter, PerformanceProfile};

/// Version of the pipeline contract this crate defines. A definition declaring another version is
/// refused by the validator.
pub const CONTRACT_VERSION: u32 = 1;

/// Largest fixed link capacity, in units of the link's data kind.
pub const MAX_LINK_CAPACITY: usize = 1024;

/// A version `major.minor.patch` of a definition or a plugin.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    /// Incompatible changes.
    pub major: u32,
    /// Compatible additions.
    pub minor: u32,
    /// Fixes.
    pub patch: u32,
}

impl Version {
    /// A version from its three numbers.
    #[must_use]
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Parses `major.minor.patch` (decimal numbers, nothing else).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.');
        let mut number = || -> Option<u32> {
            let part = parts.next()?;
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse().ok()
        };
        let version = Self::new(number()?, number()?, number()?);
        parts.next().is_none().then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// The kind of data a port takes or gives and a link carries. Each kind is bound to its data-unit
/// type of `swr-core` by the processing contracts (task 068); `Iq` is `swr_core::IqBlock`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DataKind {
    /// Native-format IQ blocks, as acquisition publishes them: the kind of the source.
    Iq,
    /// Complex samples in the working format (`cf32`).
    Complex,
    /// Real samples (`f32`).
    Real,
    /// Soft symbols.
    SoftSymbols,
    /// Hard bits.
    Bits,
    /// Frames of bytes.
    Frames,
    /// Packets.
    Packets,
    /// Finished products (files, images, messages): the kind of the sink.
    Products,
}

impl DataKind {
    /// Every kind of this contract version.
    pub const ALL: [Self; 8] = [
        Self::Iq,
        Self::Complex,
        Self::Real,
        Self::SoftSymbols,
        Self::Bits,
        Self::Frames,
        Self::Packets,
        Self::Products,
    ];

    /// Stable name (`iq`, `complex`, `real`, `soft_symbols`, `bits`, `frames`, `packets`,
    /// `products`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Iq => "iq",
            Self::Complex => "complex",
            Self::Real => "real",
            Self::SoftSymbols => "soft_symbols",
            Self::Bits => "bits",
            Self::Frames => "frames",
            Self::Packets => "packets",
            Self::Products => "products",
        }
    }
}

impl fmt::Display for DataKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A capacity class: the performance-profile parameter that sizes a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CapacityClass {
    /// `processingQueueCapacity`: the source link.
    Processing,
    /// `tapQueueCapacity`: a lossy tap.
    Tap,
    /// `decodeQueueCapacity`: between the signal and the decode segments.
    Decode,
    /// `productQueueCapacity`: towards the product sink.
    Product,
}

impl CapacityClass {
    /// The profile parameter of the class.
    #[must_use]
    pub fn parameter(self) -> Parameter {
        match self {
            Self::Processing => Parameter::ProcessingQueueCapacity,
            Self::Tap => Parameter::TapQueueCapacity,
            Self::Decode => Parameter::DecodeQueueCapacity,
            Self::Product => Parameter::ProductQueueCapacity,
        }
    }

    /// Stable name (`processing`, `tap`, `decode`, `product`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Processing => "processing",
            Self::Tap => "tap",
            Self::Decode => "decode",
            Self::Product => "product",
        }
    }
}

/// The bounded capacity of a link.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LinkCapacity {
    /// Sized by the performance profile.
    Class(CapacityClass),
    /// A fixed count, from 1 to [`MAX_LINK_CAPACITY`].
    Fixed(usize),
}

impl LinkCapacity {
    /// The capacity on this machine. A fixed count is returned as declared (the validator has
    /// checked its range).
    #[must_use]
    pub fn resolve(self, profile: &PerformanceProfile) -> usize {
        match self {
            Self::Class(class) => profile.count(class.parameter()),
            Self::Fixed(count) => count,
        }
    }
}

/// A named, typed port of a stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortDescriptor {
    /// Name, unique among the ports of the stage.
    pub name: String,
    /// What the port takes or gives.
    pub kind: DataKind,
    /// Format attributes (task 068): checked against the other end of each link.
    pub attributes: crate::stage::PortAttributes,
}

impl PortDescriptor {
    /// A port named `name` of kind `kind`, without format attributes.
    #[must_use]
    pub fn new(name: impl Into<String>, kind: DataKind) -> Self {
        Self {
            name: name.into(),
            kind,
            attributes: crate::stage::PortAttributes::default(),
        }
    }

    /// The same port with format attributes.
    #[must_use]
    pub fn with_attributes(self, attributes: crate::stage::PortAttributes) -> Self {
        Self { attributes, ..self }
    }
}

/// A stage of a definition: its identifier in the pipeline, the stage kind that builds it and its
/// ports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageDescriptor {
    /// Identifier of this stage in the pipeline, unique.
    pub id: String,
    /// The stage kind (the factory of a plugin, task 068), for example `<plugin>.<stage>`.
    pub kind: String,
    /// Inputs.
    pub inputs: Vec<PortDescriptor>,
    /// Outputs.
    pub outputs: Vec<PortDescriptor>,
}

/// One end of a link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpoint {
    /// The source of the pipeline (only as the start of a link).
    Source,
    /// The product sink (only as the end of a link).
    Sink,
    /// A port of a stage: an output at the start of a link, an input at its end.
    Stage {
        /// Identifier of the stage.
        stage: String,
        /// Name of the port.
        port: String,
    },
}

impl Endpoint {
    /// The port `port` of stage `stage`.
    #[must_use]
    pub fn stage(stage: impl Into<String>, port: impl Into<String>) -> Self {
        Self::Stage {
            stage: stage.into(),
            port: port.into(),
        }
    }
}

/// A link of a definition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkDescriptor {
    /// Where the data comes from.
    pub from: Endpoint,
    /// Where it goes.
    pub to: Endpoint,
    /// Its bounded capacity; `None` is refused by the validator.
    pub capacity: Option<LinkCapacity>,
}

impl LinkDescriptor {
    /// A link from `from` to `to` with `capacity`.
    #[must_use]
    pub fn new(from: Endpoint, to: Endpoint, capacity: LinkCapacity) -> Self {
        Self {
            from,
            to,
            capacity: Some(capacity),
        }
    }
}

/// A pipeline as a plugin declares it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineDescriptor {
    /// Identifier, unique among the definitions of the application.
    pub id: String,
    /// Name shown to the operator.
    pub name: String,
    /// Version of the definition.
    pub version: Version,
    /// Pipeline contract version it is written for ([`CONTRACT_VERSION`]).
    pub contract_version: u32,
    /// Stages.
    pub stages: Vec<StageDescriptor>,
    /// Links.
    pub links: Vec<LinkDescriptor>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_parse_and_print() {
        assert_eq!(Version::parse("1.2.3"), Some(Version::new(1, 2, 3)));
        assert_eq!(Version::new(1, 2, 3).to_string(), "1.2.3");
        for bad in [
            "", "1", "1.2", "1.2.3.4", "1.-2.3", "a.b.c", "1..3", "1.2.+3",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        assert!(Version::new(1, 10, 0) > Version::new(1, 9, 9));
    }

    #[test]
    fn kinds_and_classes_have_stable_names() {
        let names: Vec<_> = DataKind::ALL.iter().map(|k| k.name()).collect();
        assert_eq!(
            names,
            [
                "iq",
                "complex",
                "real",
                "soft_symbols",
                "bits",
                "frames",
                "packets",
                "products"
            ]
        );
        assert_eq!(CapacityClass::Decode.name(), "decode");
        assert_eq!(
            CapacityClass::Product.parameter(),
            Parameter::ProductQueueCapacity
        );
    }

    #[test]
    fn capacities_resolve_from_the_profile() {
        let platform = swr_core::Platform::from_description(
            swr_core::PlatformDescription::from_identification(
                swr_core::PlatformInfo::detect(),
                swr_core::OsFamily::Linux,
            ),
            &swr_core::ProfileOverrides::new(),
        );
        let profile = platform.profile();
        assert_eq!(
            LinkCapacity::Class(CapacityClass::Processing).resolve(profile),
            profile.count(Parameter::ProcessingQueueCapacity)
        );
        assert_eq!(LinkCapacity::Fixed(7).resolve(profile), 7);
    }
}
