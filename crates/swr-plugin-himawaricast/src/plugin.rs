// SPDX-License-Identifier: GPL-3.0-or-later

//! The plugin itself (task 374): its metadata and its pipeline definition
//! (`docs/modules/swr-plugin-himawaricast.md#plugin-and-pipeline`). The composition root registers
//! [`HimawariCastPlugin`] in the plugin registry and the factories of
//! [`crate::stages::stage_factories`] in the stage registry. Nothing here names the transmitting
//! satellite: it is the profile that declares a transmission for [`PROTOCOL`].

use swr_plugin::{
    CONTRACT_VERSION, CapacityClass, Compatibility, DataKind, Endpoint, HardwareRequirements,
    LinkCapacity, LinkDescriptor, PLUGIN_CONTRACT, PipelineDescriptor, PlatformTarget, Plugin,
    PluginMetadata, PortDescriptor, STAGE_CONTRACT, StageDescriptor, Version,
};

use crate::images::PRODUCT_TYPES;
use crate::protocol::{ROLL_OFF, SYMBOL_RATE};
use crate::stages::{DEMOD_KIND, FEC_KIND, PRODUCTS_KIND, RECORD_KIND, TRANSPORT_KIND};

/// Identifier of the reception pipeline.
pub const PIPELINE_ID: &str = "himawaricast-reception";
/// Protocol identifier, the `plugin` of a satellite profile's transmission.
pub const PROTOCOL: &str = crate::PLUGIN_ID;
/// Version of the plugin.
pub const VERSION: Version = Version::new(0, 1, 0);

/// What the plugin does.
pub const CAPABILITIES: [&str; 6] = [
    "demodulation",
    "frame-synchronization",
    "error-correction",
    "file-reconstruction",
    "image-assembly",
    "image-products",
];

/// Stage identifiers of the pipeline, in order, with their kinds and port kinds.
const STAGES: [(&str, &str, DataKind, DataKind); 7] = [
    ("convert", "engine.convert", DataKind::Iq, DataKind::Complex),
    (
        "dc",
        "engine.dc_block",
        DataKind::Complex,
        DataKind::Complex,
    ),
    (
        "shift",
        "engine.frequency_shift",
        DataKind::Complex,
        DataKind::Complex,
    ),
    (
        "demod",
        DEMOD_KIND,
        DataKind::Complex,
        DataKind::SoftSymbols,
    ),
    ("fec", FEC_KIND, DataKind::SoftSymbols, DataKind::Frames),
    (
        "transport",
        TRANSPORT_KIND,
        DataKind::Frames,
        DataKind::Packets,
    ),
    (
        "products",
        PRODUCTS_KIND,
        DataKind::Packets,
        DataKind::Products,
    ),
];

fn capacity(kind: DataKind) -> LinkCapacity {
    LinkCapacity::Class(match kind {
        DataKind::Iq | DataKind::Complex | DataKind::Real => CapacityClass::Processing,
        DataKind::Products => CapacityClass::Product,
        _ => CapacityClass::Decode,
    })
}

/// The reception pipeline, one chain from the sample source to the product sink.
#[must_use]
pub fn pipeline() -> PipelineDescriptor {
    let stages = STAGES
        .iter()
        .map(|&(id, kind, input, output)| StageDescriptor {
            id: id.to_owned(),
            kind: kind.to_owned(),
            inputs: vec![PortDescriptor::new("in", input)],
            outputs: vec![PortDescriptor::new("out", output)],
        })
        .collect();
    let mut links = Vec::with_capacity(STAGES.len() + 1);
    let mut from = Endpoint::Source;
    for &(id, _, input, _) in &STAGES {
        links.push(LinkDescriptor::new(
            from,
            Endpoint::stage(id, "in"),
            capacity(input),
        ));
        from = Endpoint::stage(id, "out");
    }
    links.push(LinkDescriptor::new(
        from,
        Endpoint::Sink,
        capacity(DataKind::Products),
    ));
    PipelineDescriptor {
        id: PIPELINE_ID.to_owned(),
        name: "HimawariCast reception".to_owned(),
        version: VERSION,
        contract_version: CONTRACT_VERSION,
        stages,
        links,
    }
}

/// What the receiver must offer: two samples per symbol and the occupied bandwidth (row HC-RX-01).
#[must_use]
pub fn hardware_requirements() -> HardwareRequirements {
    HardwareRequirements {
        min_sample_rate: 2.0 * SYMBOL_RATE,
        min_bandwidth_hz: SYMBOL_RATE * (1.0 + ROLL_OFF),
        platforms: Vec::new(),
    }
}

/// The `HimawariCast` plugin.
#[derive(Clone, Debug, Default)]
pub struct HimawariCastPlugin {
    satellites: Vec<String>,
}

impl HimawariCastPlugin {
    /// The plugin, serving the satellite profiles `satellites`: those that declare a transmission for
    /// [`PROTOCOL`], read by the composition root from the satellite catalog.
    #[must_use]
    pub fn new(satellites: Vec<String>) -> Self {
        Self { satellites }
    }
}

impl Plugin for HimawariCastPlugin {
    fn metadata(&self) -> PluginMetadata {
        let list = |items: &[&str]| items.iter().map(|&s| s.to_owned()).collect::<Vec<_>>();
        let mut formats = list(&PRODUCT_TYPES);
        formats.push(RECORD_KIND.to_owned());
        PluginMetadata {
            id: Some(crate::PLUGIN_ID.to_owned()),
            name: Some("HimawariCast".to_owned()),
            version: Some(VERSION),
            description: Some(
                "Receives the HimawariCast service of the Japan Meteorological Agency: full disks \
                 of the Himawari satellite every ten minutes, relayed in C band over East Asia, \
                 Oceania and the western Pacific only. Never tested on a real signal: checked on \
                 synthetic ones and on files received by others. The visible band at 1 km and the \
                 forecast and observation files are stored as received, not decoded."
                    .to_owned(),
            ),
            protocol: Some(PROTOCOL.to_owned()),
            supported_satellites: Some(self.satellites.clone()),
            capabilities: Some(list(&CAPABILITIES)),
            hardware_requirements: Some(hardware_requirements()),
            configuration_parameters: Some(Vec::new()),
            available_pipelines: Some(vec![pipeline()]),
            output_formats: Some(formats),
            dependencies: Some(Vec::new()),
            compatibility: Some(Compatibility {
                plugin_contract: PLUGIN_CONTRACT,
                pipeline_contract: CONTRACT_VERSION,
                stage_contract: STAGE_CONTRACT,
                // The platform on which the tests of the pipeline were executed (task 374).
                validated_platforms: vec![PlatformTarget::WindowsX86_64],
            }),
        }
    }
}
