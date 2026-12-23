// SPDX-License-Identifier: GPL-3.0-or-later

//! The plugin itself (task 168): its metadata, its pipeline definition and the factories of its
//! stages (`docs/modules/swr-plugin-goes-hrit.md#plugin-and-pipeline`). The composition root
//! registers [`GoesHritPlugin`] in the plugin registry and the factories of [`stage_factories`] in
//! the stage registry; the satellite profile, the configuration, the sample source and the
//! product output are injected there. Nothing here names a satellite: the satellites the plugin
//! serves are the profiles that declare a transmission for its protocol, given by the composition
//! root, and frequency and identity come from the selected profile.

use std::sync::Arc;
use std::time::Duration;

use swr_plugin::{
    CONTRACT_VERSION, CapacityClass, Compatibility, DataKind, Endpoint, HardwareRequirements,
    LinkCapacity, LinkDescriptor, PLUGIN_CONTRACT, ParameterDescriptor, ParameterKind,
    ParameterValue, PipelineDescriptor, PlatformTarget, Plugin, PluginMetadata, PortDescriptor,
    STAGE_CONTRACT, StageDescriptor, StageFactory, Version,
};

use crate::dcs_hub::{DcsHandler, DcsHub};
use crate::demod::{self, DemodStage, Telemetry};
use crate::emwin::{BulletinTap, EmwinHandler, EmwinLimits, EmwinReport};
use crate::error_correction::{self, CorrectionReport, ErrorCorrectionFactory};
use crate::file_reconstruction::{self, FileReconstructionFactory, FileReport};
use crate::frame_decoding::{self, FrameDecodingFactory, FrameReport};
use crate::frame_sync::{self, FrameSyncFactory, SyncReport};
use crate::image::{DiscardNotes, ImageHandler, ImageLimits, ImageReport};
use crate::lrit::ProductKind;
use crate::packet_reconstruction::{self, PacketReconstructionFactory, PacketReport};
use crate::protocol::{HritCoding, HritSignal};
use crate::selection::{self, Selection, SelectionSource};
use crate::text::{TextHandler, TextLimits, TextReport};
use crate::unhandled::{UnhandledHandler, UnhandledReport};

/// Identifier of the reception pipeline.
pub const PIPELINE_ID: &str = "goes-hrit-reception";
/// Protocol identifier, the `plugin` of a satellite profile's transmission.
pub const PROTOCOL: &str = crate::PLUGIN_ID;
/// Version of the plugin.
pub const VERSION: Version = Version::new(0, 1, 0);
/// Key of the plugin parameter that keeps the original image files (`lrit-image`) and, when the
/// configuration does not choose them one by one, the DCS files and the files of other kinds
/// (`plugins.goesHritStoreLritFiles`, an alias since task 255 of the *original image files* choice
/// of `storage`).
pub const STORE_LRIT_FILES: &str = "store_lrit_files";

/// What the plugin does today. DCS files (also decoded, task 377, into the DCS hub) and the kinds the
/// classification does not name are delivered raw with their header metadata
/// (`unhandled-<kind>`), which is not a capability.
pub const CAPABILITIES: [&str; 11] = [
    "demodulation",
    "frame-synchronization",
    "error-correction",
    "frame-decoding",
    "packet-reconstruction",
    "file-reconstruction",
    "emwin-products",
    "text-messages",
    "incomplete-file-recovery",
    "rice-decompression",
    "image-products",
];

/// Product types the pipeline delivers: the EMWIN products, the text messages and their
/// renditions, the images (task 085), the files of the kinds delivered raw with their header
/// metadata, the original image files, and the metadata record of each product.
pub const OUTPUT_FORMATS: [&str; 14] = [
    "emwin-text",
    "emwin-graphic",
    "emwin-unknown",
    "text-nws",
    "text-gts",
    "text-admin",
    "text-rendition",
    "image-abi",
    "image-nws",
    "image-other",
    "unhandled-dcs",
    "unhandled-other",
    "lrit-image",
    "product-record",
];

/// Stage identifiers of the pipeline, in order, with their kinds and port kinds.
const STAGES: [(&str, &str, DataKind, DataKind); 14] = [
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
        "rate",
        "goes-hrit.rate",
        DataKind::Complex,
        DataKind::Complex,
    ),
    ("agc", "goes-hrit.agc", DataKind::Complex, DataKind::Complex),
    (
        "carrier",
        "goes-hrit.carrier",
        DataKind::Complex,
        DataKind::Complex,
    ),
    (
        "matched-filter",
        "goes-hrit.matched_filter",
        DataKind::Complex,
        DataKind::Complex,
    ),
    (
        "timing",
        "goes-hrit.timing",
        DataKind::Complex,
        DataKind::Complex,
    ),
    (
        "soft-symbols",
        "goes-hrit.soft_symbols",
        DataKind::Complex,
        DataKind::SoftSymbols,
    ),
    (
        "frame-sync",
        frame_sync::KIND,
        DataKind::SoftSymbols,
        DataKind::Frames,
    ),
    (
        "error-correction",
        error_correction::KIND,
        DataKind::Frames,
        DataKind::Frames,
    ),
    (
        "frame-decoding",
        frame_decoding::KIND,
        DataKind::Frames,
        DataKind::Frames,
    ),
    (
        "packets",
        packet_reconstruction::KIND,
        DataKind::Frames,
        DataKind::Packets,
    ),
    (
        "files",
        file_reconstruction::KIND,
        DataKind::Packets,
        DataKind::Products,
    ),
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
/// frequency correction, then filtering and resampling to the working rate), demodulation,
/// frame synchronization, error correction, frames and virtual channels, packets, LRIT/HRIT
/// files with their product handlers, product sink.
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
        name: "GOES-R HRIT reception".to_owned(),
        version: VERSION,
        contract_version: CONTRACT_VERSION,
        stages,
        links,
    }
}

/// The plugin parameters: what the composition root reads from the `plugins` section of the
/// configuration.
#[must_use]
pub fn configuration_parameters() -> Vec<ParameterDescriptor> {
    vec![
        ParameterDescriptor::new(
            STORE_LRIT_FILES,
            ParameterKind::Boolean,
            ParameterValue::Bool(true),
        )
        .described_by("config.plugins.goesHritStoreLritFiles"),
    ]
}

/// What the receiver must offer, from the parameter set: the lowest sample rate the demodulator
/// works with and the occupied bandwidth of the signal, `symbol rate × (1 + roll-off)`.
#[must_use]
pub fn hardware_requirements(signal: &HritSignal) -> HardwareRequirements {
    HardwareRequirements {
        min_sample_rate: signal.min_samples_per_symbol * signal.symbol_rate,
        min_bandwidth_hz: signal.symbol_rate * (1.0 + signal.roll_off),
        platforms: Vec::new(),
    }
}

/// The GOES-R HRIT plugin.
#[derive(Clone, Debug, Default)]
pub struct GoesHritPlugin {
    satellites: Vec<String>,
}

impl GoesHritPlugin {
    /// The plugin, serving the satellite profiles `satellites`: the identifiers of the profiles
    /// that declare a transmission for [`PROTOCOL`], which the composition root reads from the
    /// satellite catalog.
    #[must_use]
    pub fn new(satellites: Vec<String>) -> Self {
        Self { satellites }
    }
}

impl Plugin for GoesHritPlugin {
    fn metadata(&self) -> PluginMetadata {
        let list = |items: &[&str]| items.iter().map(|&s| s.to_owned()).collect::<Vec<_>>();
        PluginMetadata {
            id: Some(crate::PLUGIN_ID.to_owned()),
            name: Some("GOES-R HRIT".to_owned()),
            version: Some(VERSION),
            description: Some(
                "Receives the HRIT/EMWIN broadcast of the GOES-R series: demodulation, frame \
                 synchronization, error correction, virtual channels, packets and LRIT/HRIT \
                 files. EMWIN products, text messages and images are extracted: images are \
                 assembled from their segments (Rice-compressed ones decompressed) and \
                 delivered as lossless PNG at the bit depth transmitted, incomplete ones filled \
                 and marked; DCS files are stored as received and their messages decoded into the search database."
                    .to_owned(),
            ),
            protocol: Some(PROTOCOL.to_owned()),
            supported_satellites: Some(self.satellites.clone()),
            capabilities: Some(list(&CAPABILITIES)),
            hardware_requirements: Some(hardware_requirements(&HritSignal::GOES_R)),
            configuration_parameters: Some(configuration_parameters()),
            available_pipelines: Some(vec![pipeline()]),
            output_formats: Some(list(&OUTPUT_FORMATS)),
            dependencies: Some(Vec::new()),
            compatibility: Some(Compatibility {
                plugin_contract: PLUGIN_CONTRACT,
                pipeline_contract: CONTRACT_VERSION,
                stage_contract: STAGE_CONTRACT,
                // Platforms on which the end-to-end tests of task 168 were executed
                // (`docs/modules/swr-plugin-goes-hrit.md#plugin-and-pipeline`).
                validated_platforms: vec![PlatformTarget::WindowsX86_64],
            }),
        }
    }
}

/// The cells into which the stages of the plugin publish their estimates and statistics. One set
/// serves the factories registered at the composition root: the values are those of the instance
/// that ran last (one receiver per station is the supported case).
#[derive(Clone)]
pub struct Reports {
    /// Demodulator estimates.
    pub telemetry: Arc<Telemetry>,
    /// Frame synchronization state and counters.
    pub sync: Arc<SyncReport>,
    /// Error correction statistics.
    pub correction: Arc<CorrectionReport>,
    /// Frames by virtual channel.
    pub frames: Arc<FrameReport>,
    /// Packets by stream.
    pub packets: Arc<PacketReport>,
    /// Files by kind.
    pub files: Arc<FileReport>,
    /// EMWIN products.
    pub emwin: Arc<EmwinReport>,
    /// The hand-off of the complete EMWIN text products to the bulletin retention (task 212).
    pub bulletins: Arc<BulletinTap>,
    /// Text messages.
    pub text: Arc<TextReport>,
    /// Images.
    pub images: Arc<ImageReport>,
    /// The images discarded for being incomplete (task 256), waiting to be logged.
    pub image_discards: Arc<DiscardNotes>,
    /// DCS files delivered raw (content format not documented).
    pub unhandled_dcs: Arc<UnhandledReport>,
    /// The decoding of the DCS files: filter, counters, platforms heard and the hand-off of the kept
    /// messages to the search database (task 377).
    pub dcs: Arc<DcsHub>,
    /// Files of the other kinds delivered raw (content format not documented).
    pub unhandled_other: Arc<UnhandledReport>,
}

impl Reports {
    /// Cells whose stages publish once per `interval` (the profile's monitoring interval).
    #[must_use]
    pub fn new(interval: Duration) -> Self {
        Self {
            telemetry: Arc::new(Telemetry::new(interval)),
            sync: Arc::new(SyncReport::new(interval)),
            correction: Arc::new(CorrectionReport::new(interval)),
            frames: Arc::new(FrameReport::new(interval)),
            packets: Arc::new(PacketReport::new(interval)),
            files: Arc::new(FileReport::new(interval)),
            emwin: Arc::new(EmwinReport::new(interval)),
            bulletins: Arc::new(BulletinTap::new()),
            text: Arc::new(TextReport::new(interval)),
            images: Arc::new(ImageReport::new(interval)),
            image_discards: Arc::new(DiscardNotes::new()),
            unhandled_dcs: Arc::new(UnhandledReport::new(interval)),
            dcs: Arc::new(DcsHub::new()),
            unhandled_other: Arc::new(UnhandledReport::new(interval)),
        }
    }
}

/// The factory of every stage kind of the plugin (`goes-hrit.*`), publishing into `reports`: the
/// six demodulator stages, frame synchronization, error correction, frame decoding, packet
/// reconstruction and file reconstruction with the product handlers that exist (EMWIN, text, images, and
/// the raw delivery of DCS and the other kinds). Every kind is stored; see
/// [`stage_factories_with`].
#[must_use]
pub fn stage_factories(reports: &Reports) -> Vec<Arc<dyn StageFactory>> {
    stage_factories_with(reports, &selection::fixed(Selection::EVERYTHING))
}

/// [`stage_factories`] whose packet and file reconstruction stages read, when they are built, the
/// kinds the reception stores from `selection` (task 255): what yields none of them is dropped at
/// the virtual channel or at the file class, before it is decoded.
#[must_use]
pub fn stage_factories_with(
    reports: &Reports,
    selection: &SelectionSource,
) -> Vec<Arc<dyn StageFactory>> {
    let signal = HritSignal::GOES_R;
    let coding = HritCoding::GOES_R;
    let mut factories = demod::factories(&signal, &reports.telemetry);
    debug_assert_eq!(factories.len(), DemodStage::ALL.len());
    factories.push(Arc::new(FrameSyncFactory::new(
        &signal,
        Arc::clone(&reports.sync),
    )));
    factories.push(Arc::new(ErrorCorrectionFactory::new(
        &signal,
        &coding,
        Arc::clone(&reports.correction),
    )));
    factories.push(Arc::new(FrameDecodingFactory::new(
        &signal,
        Arc::clone(&reports.frames),
    )));
    factories.push(Arc::new(
        PacketReconstructionFactory::new(&signal, Arc::clone(&reports.packets))
            .with_selection(Arc::clone(selection)),
    ));
    factories.push(Arc::new(
        FileReconstructionFactory::new(Arc::clone(&reports.files))
            .with_selection(Arc::clone(selection))
            .with_handler(EmwinHandler::builder_tapped(
                EmwinLimits::default(),
                Arc::clone(&reports.emwin),
                Arc::clone(&reports.bulletins),
            ))
            .with_handler(ImageHandler::builder_noting(
                ImageLimits::default(),
                Arc::clone(&reports.images),
                Arc::clone(&reports.image_discards),
            ))
            .with_handler(TextHandler::builder(
                TextLimits::default(),
                Arc::clone(&reports.text),
            ))
            .with_handler(DcsHandler::builder(
                Arc::clone(&reports.unhandled_dcs),
                Arc::clone(&reports.dcs),
            ))
            .with_handler(UnhandledHandler::builder(
                ProductKind::Other,
                Arc::clone(&reports.unhandled_other),
            )),
    ));
    factories
}
