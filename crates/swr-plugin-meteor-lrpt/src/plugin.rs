// SPDX-License-Identifier: GPL-3.0-or-later

//! The plugin itself (task 291): its metadata, its pipeline definition and the factories of its
//! stages (`docs/modules/swr-plugin-meteor-lrpt.md#plugin-and-pipeline`). The composition root
//! registers [`MeteorLrptPlugin`] in the plugin registry and the factories of
//! [`stage_factories`] in the stage registry. Nothing here names a satellite: the satellites the
//! plugin serves are the profiles that declare a transmission for [`PROTOCOL`], and the
//! transmission mode of each comes from its profile (`modeReference`), applied by the composition
//! root to the `mode` parameter of the stages of [`MODE_STAGES`].

use std::sync::Arc;
use std::time::Duration;

use swr_plugin::{
    CONTRACT_VERSION, CapacityClass, Compatibility, DataKind, Endpoint, HardwareRequirements,
    LinkCapacity, LinkDescriptor, PLUGIN_CONTRACT, PipelineDescriptor, PlatformTarget, Plugin,
    PluginMetadata, PortDescriptor, STAGE_CONTRACT, StageDescriptor, StageFactory, Version,
};

use crate::demod::{DemodConfig, DemodEstimates};
use crate::link::LinkMetrics;
use crate::packets::PacketMetrics;
use crate::pass_image::IMAGE_PRODUCT;
use crate::protocol::{ROLL_OFF, SYMBOL_RATE};
use crate::report::Report;
use crate::stages::{
    DEMOD_KIND, DemodFactory, IMAGES_KIND, ImageProgress, ImagesFactory, LINK_KIND, LinkFactory,
    PACKETS_KIND, PACKETS_PRODUCT, PacketsFactory,
};

/// Identifier of the reception pipeline.
pub const PIPELINE_ID: &str = "meteor-lrpt-reception";
/// Protocol identifier, the `plugin` of a satellite profile's transmission.
pub const PROTOCOL: &str = crate::PLUGIN_ID;
/// Version of the plugin.
pub const VERSION: Version = Version::new(0, 2, 0);
/// The stages of [`PIPELINE_ID`] whose `mode` parameter the profile's `modeReference` fills.
pub const MODE_STAGES: [&str; 2] = ["demod", "link"];

/// What the plugin does today: since task 302 the channel images of a pass are delivered as
/// products (`image-products`).
pub const CAPABILITIES: [&str; 6] = [
    "demodulation",
    "frame-synchronization",
    "error-correction",
    "packet-reconstruction",
    "image-assembly",
    "image-products",
];

/// Product types the pipeline delivers: the decoded packets of a pass, its channel images and
/// their records.
pub const OUTPUT_FORMATS: [&str; 3] = [PACKETS_PRODUCT, IMAGE_PRODUCT, "product-record"];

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
    ("link", LINK_KIND, DataKind::SoftSymbols, DataKind::Frames),
    ("packets", PACKETS_KIND, DataKind::Frames, DataKind::Packets),
    ("images", IMAGES_KIND, DataKind::Packets, DataKind::Products),
];

/// The capacity class of the link that carries `kind`: sample links follow the processing queue,
/// decoded data the decode queues, products the product queue.
fn capacity(kind: DataKind) -> LinkCapacity {
    LinkCapacity::Class(match kind {
        DataKind::Iq | DataKind::Complex | DataKind::Real => CapacityClass::Processing,
        DataKind::Products => CapacityClass::Product,
        _ => CapacityClass::Decode,
    })
}

/// The reception pipeline: sample source, input conditioning (format conversion, DC removal,
/// frequency correction), demodulation to soft symbols, synchronization and error correction to
/// transfer frames, source packets, channel images and the packets product, product sink.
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
        name: "Meteor-M LRPT reception".to_owned(),
        version: VERSION,
        contract_version: CONTRACT_VERSION,
        stages,
        links,
    }
}

/// What the receiver must offer: the lowest sample rate the demodulator works with (the default
/// samples per symbol × the symbol rate, LRPT-MOD-02) and the occupied bandwidth,
/// `symbol rate × (1 + roll-off)` (LRPT-RX-03 computed value).
#[must_use]
pub fn hardware_requirements() -> HardwareRequirements {
    #[allow(clippy::cast_precision_loss)]
    let sps = DemodConfig::new(1.0).samples_per_symbol as f64;
    HardwareRequirements {
        min_sample_rate: sps * SYMBOL_RATE,
        min_bandwidth_hz: SYMBOL_RATE * (1.0 + ROLL_OFF),
        platforms: Vec::new(),
    }
}

/// The Meteor-M LRPT plugin.
#[derive(Clone, Debug, Default)]
pub struct MeteorLrptPlugin {
    satellites: Vec<String>,
}

impl MeteorLrptPlugin {
    /// The plugin, serving the satellite profiles `satellites`: the identifiers of the profiles
    /// that declare a transmission for [`PROTOCOL`], read by the composition root from the
    /// satellite catalog.
    #[must_use]
    pub fn new(satellites: Vec<String>) -> Self {
        Self { satellites }
    }
}

impl Plugin for MeteorLrptPlugin {
    fn metadata(&self) -> PluginMetadata {
        let list = |items: &[&str]| items.iter().map(|&s| s.to_owned()).collect::<Vec<_>>();
        PluginMetadata {
            id: Some(crate::PLUGIN_ID.to_owned()),
            name: Some("Meteor-M LRPT".to_owned()),
            version: Some(VERSION),
            description: Some(
                "Receives the LRPT downlink of the Meteor-M satellites during their passes: \
                 QPSK or offset-QPSK demodulation (the mode of the satellite's profile), frame \
                 synchronization, error correction, source packets and the MSU-MR channel \
                 images. The decoded packets of each pass are stored as its original product; \
                 image files are not delivered yet."
                    .to_owned(),
            ),
            protocol: Some(PROTOCOL.to_owned()),
            supported_satellites: Some(self.satellites.clone()),
            capabilities: Some(list(&CAPABILITIES)),
            hardware_requirements: Some(hardware_requirements()),
            configuration_parameters: Some(Vec::new()),
            available_pipelines: Some(vec![pipeline()]),
            output_formats: Some(list(&OUTPUT_FORMATS)),
            dependencies: Some(Vec::new()),
            compatibility: Some(Compatibility {
                plugin_contract: PLUGIN_CONTRACT,
                pipeline_contract: CONTRACT_VERSION,
                stage_contract: STAGE_CONTRACT,
                // Platforms on which the tests of the pipeline were executed (task 291).
                validated_platforms: vec![PlatformTarget::WindowsX86_64],
            }),
        }
    }
}

/// The cells into which the stages publish their estimates and counters. One set serves the
/// factories registered at the composition root: the values are those of the instance that ran
/// last.
#[derive(Clone, Debug)]
pub struct Reports {
    /// Demodulator estimates.
    pub demod: Arc<Report<DemodEstimates>>,
    /// Link quality metrics.
    pub link: Arc<Report<LinkMetrics>>,
    /// Packet counters.
    pub packets: Arc<Report<PacketMetrics>>,
    /// Channel image progress.
    pub images: Arc<Report<ImageProgress>>,
    /// The symbols after the demodulator's timing loop (task 413), copied only on request.
    pub constellation: Arc<swr_core::SymbolSnapshot>,
}

impl Reports {
    /// Cells whose stages publish once per `interval`.
    #[must_use]
    pub fn new(interval: Duration) -> Self {
        Self {
            demod: Arc::new(Report::new(interval)),
            link: Arc::new(Report::new(interval)),
            packets: Arc::new(Report::new(interval)),
            images: Arc::new(Report::new(interval)),
            constellation: Arc::new(swr_core::SymbolSnapshot::new()),
        }
    }
}

/// The factory of every stage kind of the plugin (`meteor-lrpt.*`), publishing into `reports`.
#[must_use]
pub fn stage_factories(reports: &Reports) -> Vec<Arc<dyn StageFactory>> {
    vec![
        Arc::new(
            DemodFactory::new(Arc::clone(&reports.demod))
                .with_constellation(Arc::clone(&reports.constellation)),
        ),
        Arc::new(LinkFactory::new(Arc::clone(&reports.link))),
        Arc::new(PacketsFactory::new(Arc::clone(&reports.packets))),
        Arc::new(ImagesFactory::new(Arc::clone(&reports.images))),
    ]
}
