// SPDX-License-Identifier: GPL-3.0-or-later

//! The GOES-R HRIT plugin at the composition root (task 168): its stage factories enter the
//! stage registry, publishing into one set of report cells created with the monitoring interval
//! of the profile, and its estimates and statistics become monitoring measurements. The plugin
//! value itself is registered in `crate::plugins`. Nothing of the plugin is known to the Pipeline
//! Engine, the API or the interface beyond what its metadata declares. The kinds the station
//! stores (`storage.keepOnlyImages` and its choices, task 255) and what it does with an image that
//! did not arrive whole (`images.discardIncomplete`, task 256) become the plugin's selection, read
//! by its stages when a pipeline instance is built.

use std::sync::Arc;
use std::time::Duration;

use swr_config::{ConfigManager, KeptKinds};
use swr_core::{Parameter, PerformanceProfile};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};
use swr_pipeline::{Pipelines, StageRegistry};
use swr_plugin_goes_hrit::lrit::ProductKind;
use swr_plugin_goes_hrit::{
    PIPELINE_ID, Reports, Selection, SelectionSource, StoredKind, stage_factories_with,
};

/// **Estimate**: mean input level before gain control.
pub const SIGNAL_LEVEL: &str = "pipeline.signal_level_dbfs";
/// **Estimate**: carrier offset followed by the carrier loop.
pub const CARRIER_OFFSET: &str = "pipeline.carrier_offset_hz";
/// **Estimate**: channel symbol error rate of the last reporting interval (Viterbi corrections
/// per channel symbol).
pub const CHANNEL_ERROR_RATE: &str = "pipeline.channel_error_rate_percent";
/// Frames that passed Reed-Solomon.
pub const FRAMES_DECODED: &str = "pipeline.frames_decoded";
/// Octets Reed-Solomon corrected.
pub const RS_CORRECTED: &str = "pipeline.rs_octets_corrected";
/// Files delivered as received because their kind has no decoding handler: the kinds without any
/// handler (images) and the files of the kinds whose content format is not documented (DCS and
/// the others, delivered raw with their header metadata).
pub const FILES_UNHANDLED: &str = "pipeline.files_unhandled";
/// EMWIN products extracted.
pub const EMWIN_PRODUCTS: &str = "pipeline.emwin_products";
/// EMWIN files and products not stored because their kind is not kept (task 255): not an error,
/// not a loss.
pub const SKIPPED_EMWIN: &str = "pipeline.products_skipped.emwin";
/// Files whose raw copy is not stored but whose text was decoded for the search database (task
/// 386): EMWIN and DCS files with the default storage choices.
pub const FILES_DECODED_ONLY: &str = "pipeline.files_decoded_only";
/// Text message files not stored because their kind is not kept.
pub const SKIPPED_TEXT: &str = "pipeline.products_skipped.text";
/// DCS files not stored because their kind is not kept.
pub const SKIPPED_DCS: &str = "pipeline.products_skipped.dcs";
/// Files of a class the classification does not name, not stored because the other kinds are
/// not kept.
pub const SKIPPED_UNKNOWN: &str = "pipeline.products_skipped.unknown";
/// Original image files not stored (the images made from them are).
pub const SKIPPED_ORIGINAL_IMAGES: &str = "pipeline.products_skipped.original_images";
/// Images that arrived incomplete and were discarded by choice (task 256): not an error, not a
/// loss, and not in the images received.
pub const IMAGES_DISCARDED_INCOMPLETE: &str = "pipeline.images_discarded_incomplete";
/// VCDUs of the virtual channels not reassembled because none of their kinds is kept.
pub const VCDUS_SKIPPED: &str = "pipeline.vcdus_skipped";
/// Spacecraft identifier of the last valid frame (data of the stream, never used to decide).
pub const SPACECRAFT_ID: &str = "pipeline.spacecraft_id";

/// DCS files handled (type 130), decoded or not.
pub const DCS_FILES: &str = "pipeline.dcs_files";
/// DCS files that are not of the format decoded (the old format that ended in 2019, garbage).
pub const DCS_UNPARSED: &str = "pipeline.dcs_unparsed";
/// DCS messages decoded (block CRC correct).
pub const DCS_MESSAGES: &str = "pipeline.dcs_messages";
/// DCS blocks of messages the ground system reports as missed.
pub const DCS_MISSED: &str = "pipeline.dcs_missed";
/// DCS messages kept (passed the platform filter and offered to the search database).
pub const DCS_KEPT: &str = "pipeline.dcs_kept";
/// DCS messages not kept because their platform is not in the filter.
pub const DCS_SKIPPED_BY_FILTER: &str = "pipeline.dcs_skipped_by_filter";
/// DCS message blocks whose CRC did not match.
pub const DCS_CRC_ERRORS: &str = "pipeline.dcs_crc_errors";
/// Seconds since the last DCS file.
pub const DCS_LAST_FILE_AGE: &str = "pipeline.dcs_last_file_age";
/// Platforms heard in the last 48 hours.
pub const DCS_PLATFORMS_48H: &str = "pipeline.dcs_platforms_48h";
/// The most recently heard platforms, newest first, comma-separated.
pub const DCS_RECENT_PLATFORMS: &str = "pipeline.dcs_recent_platforms";

/// The report cells of the plugin's stages, publishing once per monitoring interval of `profile`.
#[must_use]
pub fn reports(profile: &PerformanceProfile) -> Reports {
    Reports::new(profile.duration(Parameter::MonitoringIntervalMs))
}

/// The plugin's selection of the kinds `kinds` names (images always).
#[must_use]
pub fn selection_of(kinds: KeptKinds) -> Selection {
    let chosen = [
        (kinds.original_image_files, StoredKind::OriginalImages),
        (kinds.emwin_text, StoredKind::EmwinText),
        (kinds.emwin_graphics, StoredKind::EmwinGraphics),
        (kinds.text_messages, StoredKind::TextMessages),
        (kinds.dcs_files, StoredKind::Dcs),
        (kinds.other_files, StoredKind::Other),
    ];
    Selection::of(chosen.into_iter().filter(|(on, _)| *on).map(|(_, k)| k))
}

/// `selection` also decoding the EMWIN text and the DCS messages when the search database is on
/// (task 386), so that they reach it whatever raw files are stored.
#[must_use]
pub fn selection_with_text_index(selection: Selection, text_index_enabled: bool) -> Selection {
    if text_index_enabled {
        selection.decoding([StoredKind::EmwinText, StoredKind::Dcs])
    } else {
        selection
    }
}

/// The selection the configuration names now, read by the stages when an instance is built: a
/// saved change applies at the next instance start. It carries the kinds stored and the floor
/// below which an incomplete image is discarded (`images.discardIncomplete`).
#[must_use]
pub fn selection_source(configuration: Arc<ConfigManager>) -> SelectionSource {
    Arc::new(move || {
        let snapshot = configuration.snapshot();
        let settings = snapshot.settings();
        selection_with_text_index(
            selection_of(settings.storage.kept_kinds()),
            settings.storage.text_index_enabled,
        )
        .discarding_incomplete_below(settings.images.incomplete_floor())
    })
}

/// Registers the plugin's stage factories in `registry`, storing every kind (the tests that
/// compare with the reference outputs). See [`register_stages_with`].
#[allow(dead_code)] // the application registers with its configuration; the tests use this one
pub fn register_stages(registry: &mut StageRegistry, reports: &Reports) {
    register_stages_with(
        registry,
        reports,
        &swr_plugin_goes_hrit::selection::fixed(Selection::EVERYTHING),
    );
}

/// Registers the plugin's stage factories in `registry`, their stages reading the kinds stored
/// from `selection` when they are built. A factory the registry refuses is logged: the pipeline is
/// then `Not Implemented` at its first build, never replaced.
pub fn register_stages_with(
    registry: &mut StageRegistry,
    reports: &Reports,
    selection: &SelectionSource,
) {
    for factory in stage_factories_with(reports, selection) {
        let kind = factory.kind().to_owned();
        if let Err(error) = registry.register(factory) {
            swr_logging::system!(
                error,
                kind = kind.as_str(),
                "a GOES HRIT stage factory was not registered: {error:?}"
            );
        }
    }
}

/// The plugin's estimates and statistics as monitoring measurements, read from the report cells
/// on the monitoring side. Every value is unavailable while no GOES HRIT pipeline exists, and a
/// value no stage has published yet is unavailable too, never zero.
pub struct GoesHritSource {
    reports: Reports,
    pipelines: Pipelines,
    /// The spacecraft identifier last logged.
    spacecraft: Option<u8>,
}

impl GoesHritSource {
    /// A source over `reports`, active while `pipelines` holds a pipeline of the plugin.
    #[must_use]
    pub fn new(reports: Reports, pipelines: Pipelines) -> Self {
        Self {
            reports,
            pipelines,
            spacecraft: None,
        }
    }
}

const NAMES: [&str; 26] = [
    SIGNAL_LEVEL,
    CARRIER_OFFSET,
    CHANNEL_ERROR_RATE,
    FRAMES_DECODED,
    RS_CORRECTED,
    FILES_UNHANDLED,
    EMWIN_PRODUCTS,
    SPACECRAFT_ID,
    SKIPPED_EMWIN,
    SKIPPED_TEXT,
    SKIPPED_DCS,
    SKIPPED_UNKNOWN,
    SKIPPED_ORIGINAL_IMAGES,
    IMAGES_DISCARDED_INCOMPLETE,
    VCDUS_SKIPPED,
    FILES_DECODED_ONLY,
    DCS_FILES,
    DCS_UNPARSED,
    DCS_MESSAGES,
    DCS_MISSED,
    DCS_KEPT,
    DCS_SKIPPED_BY_FILTER,
    DCS_CRC_ERRORS,
    DCS_LAST_FILE_AGE,
    DCS_PLATFORMS_48H,
    DCS_RECENT_PLATFORMS,
];

/// The shortest age after which the last error-correction interval is stale.
const STALE_FLOOR: Duration = Duration::from_secs(10);

/// Whether the last error-correction interval is recent: stored within three reporting intervals
/// (at least [`STALE_FLOOR`]). An old one is kept by the stage while no frame arrives (receiver
/// closed, stream stopped) and must not be shown as the live channel error rate.
fn is_fresh(report: &swr_plugin_goes_hrit::error_correction::CorrectionReport) -> bool {
    fresh(report.last_interval_age(), report.interval())
}

/// Whether an interval stored `age` ago is recent for a stage reporting every `interval`.
fn fresh(age: Option<Duration>, interval: Duration) -> bool {
    age.is_some_and(|age| age <= (interval * 3).max(STALE_FLOOR))
}

/// The readings of `reports`.
#[must_use]
pub fn readings(reports: &Reports) -> Vec<Reading> {
    let estimate = |name, value: Option<f64>| {
        value.map_or_else(
            || Reading::unavailable(name),
            |v| Reading::estimate(name, Value::Number(v)),
        )
    };
    let count = |name, value: Option<u64>| {
        value.map_or_else(
            || Reading::unavailable(name),
            |v| Reading::measured(name, Value::Integer(v)),
        )
    };
    let demod = reports.telemetry.snapshot();
    let correction = reports.correction.snapshot();
    let decoded = (correction.totals.frames > 0).then_some(correction.totals);
    let frames = reports.frames.snapshot();
    let files = reports.files.snapshot();
    let emwin = reports.emwin.snapshot();
    let unhandled = |cell: &swr_plugin_goes_hrit::unhandled::UnhandledReport| {
        cell.snapshot().map_or(0, |u| u.files)
    };
    let mut out = vec![
        estimate(SIGNAL_LEVEL, demod.signal_level_dbfs),
        estimate(CARRIER_OFFSET, demod.carrier_offset_hz),
        estimate(
            CHANNEL_ERROR_RATE,
            correction
                .last_interval
                .filter(|_| is_fresh(&reports.correction))
                .and_then(|i| i.channel_error_rate_estimate)
                .map(|rate| rate * 100.0),
        ),
        count(FRAMES_DECODED, decoded.map(|t| t.frames_valid)),
        count(RS_CORRECTED, decoded.map(|t| t.rs_corrected)),
        count(
            FILES_UNHANDLED,
            files.map(|f| {
                f.unhandled.iter().sum::<u64>()
                    + unhandled(&reports.unhandled_dcs)
                    + unhandled(&reports.unhandled_other)
            }),
        ),
        count(EMWIN_PRODUCTS, emwin.map(|e| e.products.iter().sum())),
        count(
            SPACECRAFT_ID,
            frames.and_then(|f| f.link.spacecraft_id).map(u64::from),
        ),
        count(
            SKIPPED_EMWIN,
            files.map(|f| {
                f.not_stored[ProductKind::Emwin.index()]
                    + emwin.map_or(0, |e| e.not_stored.iter().sum())
            }),
        ),
        count(
            SKIPPED_TEXT,
            files.map(|f| f.not_stored[ProductKind::Text.index()]),
        ),
        count(
            SKIPPED_DCS,
            files.map(|f| f.not_stored[ProductKind::Dcs.index()]),
        ),
        count(
            SKIPPED_UNKNOWN,
            files.map(|f| f.not_stored[ProductKind::Other.index()]),
        ),
        count(
            SKIPPED_ORIGINAL_IMAGES,
            reports.images.snapshot().map(|i| i.originals_not_stored),
        ),
        count(
            IMAGES_DISCARDED_INCOMPLETE,
            reports.images.snapshot().map(|i| i.discarded_incomplete),
        ),
        count(
            VCDUS_SKIPPED,
            reports.packets.snapshot().map(|p| p.vcdus_skipped),
        ),
        count(
            FILES_DECODED_ONLY,
            files.map(|f| f.decoded_only.iter().sum()),
        ),
    ];
    out.extend(dcs_readings(reports, std::time::SystemTime::now()));
    out
}

/// The readings of the DCS decoder (task 377): every one is unavailable until the first DCS file
/// is handled, never a made-up zero.
fn dcs_readings(reports: &Reports, now: std::time::SystemTime) -> Vec<Reading> {
    let status = reports.dcs.status();
    let Some(last) = status.last_file else {
        return [
            DCS_FILES,
            DCS_UNPARSED,
            DCS_MESSAGES,
            DCS_MISSED,
            DCS_KEPT,
            DCS_SKIPPED_BY_FILTER,
            DCS_CRC_ERRORS,
            DCS_LAST_FILE_AGE,
            DCS_PLATFORMS_48H,
            DCS_RECENT_PLATFORMS,
        ]
        .into_iter()
        .map(Reading::unavailable)
        .collect();
    };
    let count = |name, value: u64| Reading::measured(name, Value::Integer(value));
    vec![
        count(DCS_FILES, status.files),
        count(DCS_UNPARSED, status.unparsed),
        count(DCS_MESSAGES, status.messages),
        count(DCS_MISSED, status.missed),
        count(DCS_KEPT, status.kept),
        count(DCS_SKIPPED_BY_FILTER, status.skipped_by_filter),
        count(DCS_CRC_ERRORS, status.crc_errors),
        count(
            DCS_LAST_FILE_AGE,
            now.duration_since(last).map_or(0, |d| d.as_secs()),
        ),
        count(DCS_PLATFORMS_48H, status.platforms_48h),
        Reading::measured(
            DCS_RECENT_PLATFORMS,
            Value::Text(status.recent_platforms.join(",")),
        ),
    ]
}

/// One log line per image the plugin discarded for being incomplete (task 256), taken from the
/// bounded notes the data path leaves; the counter above counts every one, logged or not.
fn log_discarded_images(reports: &Reports) {
    for note in reports.image_discards.drain() {
        let received = note.segments_received.map_or(0, u32::from);
        let total = note.segments_total.map_or(0, u32::from);
        let text = discarded_image_message(
            note.segments_received.map(u32::from),
            note.segments_total.map(u32::from),
        );
        swr_logging::pipeline!(
            info,
            satellite = note.satellite.as_deref().unwrap_or("unknown"),
            product = note.product.as_deref().unwrap_or("unknown"),
            channel = note.channel.as_deref().unwrap_or("none"),
            region = note.region.as_deref().unwrap_or("unknown"),
            time = note.time.as_deref().unwrap_or("unknown"),
            segments_received = received,
            segments_total = total,
            floor_percent = note.floor,
            "{text}"
        );
    }
}

/// The text of the log line of a discarded incomplete image. A number the header did not give
/// reads "unknown", and the note about the unknown count appears only then.
fn discarded_image_message(received: Option<u32>, total: Option<u32>) -> String {
    let number = |value: Option<u32>| value.map_or_else(|| "unknown".to_owned(), |v| v.to_string());
    let note = if total.is_none() {
        " (the segment count is unknown)"
    } else {
        ""
    };
    format!(
        "an incomplete image was discarded by choice (images.discardIncomplete): {} of {} segments received{note}",
        number(received),
        number(total)
    )
}

impl MeasurementSource for GoesHritSource {
    fn id(&self) -> &'static str {
        "goes_hrit"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![
            MeasurementSpec::new(SIGNAL_LEVEL, "dBFS", true),
            MeasurementSpec::new(CARRIER_OFFSET, "Hz", true),
            MeasurementSpec::new(CHANNEL_ERROR_RATE, "percent", true),
            MeasurementSpec::new(FRAMES_DECODED, "frames", true).counter(),
            MeasurementSpec::new(RS_CORRECTED, "octets", true).counter(),
            MeasurementSpec::new(FILES_UNHANDLED, "files", false).counter(),
            MeasurementSpec::new(EMWIN_PRODUCTS, "products", false).counter(),
            MeasurementSpec::new(SPACECRAFT_ID, "id", false),
            MeasurementSpec::new(SKIPPED_EMWIN, "products", false).counter(),
            MeasurementSpec::new(SKIPPED_TEXT, "files", false).counter(),
            MeasurementSpec::new(SKIPPED_DCS, "files", false).counter(),
            MeasurementSpec::new(SKIPPED_UNKNOWN, "files", false).counter(),
            MeasurementSpec::new(SKIPPED_ORIGINAL_IMAGES, "files", false).counter(),
            MeasurementSpec::new(IMAGES_DISCARDED_INCOMPLETE, "images", false).counter(),
            MeasurementSpec::new(VCDUS_SKIPPED, "frames", false).counter(),
            MeasurementSpec::new(FILES_DECODED_ONLY, "files", false).counter(),
            MeasurementSpec::new(DCS_FILES, "files", false).counter(),
            MeasurementSpec::new(DCS_UNPARSED, "files", false).counter(),
            MeasurementSpec::new(DCS_MESSAGES, "messages", false).counter(),
            MeasurementSpec::new(DCS_MISSED, "messages", false).counter(),
            MeasurementSpec::new(DCS_KEPT, "messages", false).counter(),
            MeasurementSpec::new(DCS_SKIPPED_BY_FILTER, "messages", false).counter(),
            MeasurementSpec::new(DCS_CRC_ERRORS, "blocks", false).counter(),
            MeasurementSpec::new(DCS_LAST_FILE_AGE, "s", false),
            MeasurementSpec::new(DCS_PLATFORMS_48H, "platforms", false),
            MeasurementSpec::new(DCS_RECENT_PLATFORMS, "text", false),
        ]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let active = self
            .pipelines
            .snapshots()
            .iter()
            .any(|(_, metrics)| metrics.pipeline == PIPELINE_ID);
        if !active {
            return Ok(NAMES.into_iter().map(Reading::unavailable).collect());
        }
        // The spacecraft identifier of the frames is reported as data. The satellite profiles
        // carry no identifier to compare it with (task 167), so a change is logged, not judged.
        let spacecraft = self
            .reports
            .frames
            .snapshot()
            .and_then(|f| f.link.spacecraft_id);
        if spacecraft.is_some() && spacecraft != self.spacecraft {
            swr_logging::decoder!(
                info,
                spacecraft_id = spacecraft.unwrap_or_default(),
                "the received frames carry this spacecraft identifier"
            );
            self.spacecraft = spacecraft;
        }
        log_discarded_images(&self.reports);
        for notice in self.reports.dcs.take_notices() {
            swr_logging::pipeline!(warn, "{notice}");
        }
        Ok(readings(&self.reports))
    }
}

#[cfg(test)]
mod tests {

    use swr_monitor::Provenance;

    use super::*;

    #[test]
    fn the_discard_message_notes_an_unknown_count_only_when_it_is_unknown() {
        let known = discarded_image_message(Some(12), Some(16));
        assert!(known.ends_with("12 of 16 segments received"), "{known}");
        assert!(
            !known.contains("unknown") && !known.contains("0 of 0"),
            "{known}"
        );
        let unknown = discarded_image_message(Some(3), None);
        assert!(
            unknown.ends_with("3 of unknown segments received (the segment count is unknown)"),
            "{unknown}"
        );
        let none = discarded_image_message(None, None);
        assert!(
            none.contains("unknown of unknown") && !none.contains("0 of 0"),
            "{none}"
        );
    }

    #[test]
    fn an_error_rate_interval_older_than_three_reports_is_stale() {
        let second = Duration::from_secs(1);
        assert!(!fresh(None, second));
        assert!(fresh(Some(Duration::ZERO), second));
        assert!(fresh(Some(STALE_FLOOR), second));
        assert!(!fresh(Some(STALE_FLOOR + second), second));
        let slow = Duration::from_secs(5);
        assert!(fresh(Some(Duration::from_secs(15)), slow));
        assert!(!fresh(Some(Duration::from_secs(16)), slow));
    }

    #[test]
    fn no_error_rate_is_published_before_any_interval() {
        let reports = Reports::new(Duration::from_secs(1));
        let rate = readings(&reports)
            .into_iter()
            .find(|r| r.name == CHANNEL_ERROR_RATE)
            .unwrap();
        assert!(rate.value.is_none());
    }

    #[test]
    fn every_stage_kind_of_the_plugin_enters_the_registry_once() {
        let reports = Reports::new(Duration::from_secs(1));
        let mut registry = StageRegistry::with_catalog();
        let before = registry.kinds().len();
        register_stages(&mut registry, &reports);
        let added: Vec<&str> = registry
            .kinds()
            .into_iter()
            .filter(|k| k.starts_with("goes-hrit."))
            .collect();
        assert_eq!(added.len(), 11);
        assert_eq!(registry.kinds().len(), before + 11);
        // Every stage of the plugin's pipeline can be built from this registry.
        for stage in swr_plugin_goes_hrit::plugin::pipeline().stages {
            assert!(registry.factory(&stage.kind).is_some(), "{}", stage.kind);
        }
    }

    #[test]
    fn the_configured_kinds_become_the_plugin_selection() {
        assert_eq!(selection_of(KeptKinds::IMAGES_ONLY), Selection::IMAGES_ONLY);
        let every = KeptKinds {
            original_image_files: true,
            emwin_text: true,
            emwin_graphics: true,
            text_messages: true,
            dcs_files: true,
            other_files: true,
        };
        assert_eq!(selection_of(every), Selection::EVERYTHING);
        let graphics = selection_of(KeptKinds {
            emwin_graphics: true,
            ..KeptKinds::IMAGES_ONLY
        });
        assert!(graphics.keeps(StoredKind::EmwinGraphics));
        assert!(!graphics.keeps(StoredKind::EmwinText));
        // The default configuration stores the images only, and a saved change is read by the
        // next build.
        let manager = Arc::new(ConfigManager::with_validator(
            swr_config::Settings::default(),
            swr_core::EventBus::new(),
            swr_config::Validator::default(),
        ));
        let source = selection_source(Arc::clone(&manager));
        // Images only, and (the search database being on) the EMWIN text and the DCS decoded for it.
        let default = source();
        assert!(default.images_only());
        assert_eq!(
            default,
            Selection::IMAGES_ONLY.decoding([StoredKind::EmwinText, StoredKind::Dcs])
        );
        assert!(
            default.decodes_only(StoredKind::EmwinText) && default.decodes_only(StoredKind::Dcs)
        );
        // The search database off: exactly the plain selection (task 386).
        let mut settings = manager.snapshot().settings().clone();
        settings.storage.text_index_enabled = false;
        manager
            .apply(manager.snapshot().revision(), settings)
            .unwrap();
        assert_eq!(source(), Selection::IMAGES_ONLY);
        let mut settings = manager.snapshot().settings().clone();
        settings.storage.text_index_enabled = true;
        settings.storage.keep_only_images = false;
        manager
            .apply(manager.snapshot().revision(), settings)
            .unwrap();
        assert_eq!(source(), Selection::EVERYTHING);
        // Only the DCS files stored: the EMWIN text is still decoded for the index.
        let mut settings = manager.snapshot().settings().clone();
        settings.storage.keep_emwin_text = false;
        settings.storage.keep_text_messages = false;
        settings.storage.keep_emwin_graphics = false;
        settings.storage.keep_other_files = false;
        settings.storage.keep_original_image_files = false;
        manager
            .apply(manager.snapshot().revision(), settings)
            .unwrap();
        let dcs_only = source();
        assert!(dcs_only.keeps(StoredKind::Dcs) && !dcs_only.keeps(StoredKind::EmwinText));
        assert!(
            dcs_only.decodes_only(StoredKind::EmwinText) && !dcs_only.decodes_only(StoredKind::Dcs)
        );
    }

    #[test]
    fn the_discard_choice_of_the_images_section_reaches_the_selection_at_the_next_build() {
        let manager = Arc::new(ConfigManager::with_validator(
            swr_config::Settings::default(),
            swr_core::EventBus::new(),
            swr_config::Validator::default(),
        ));
        let source = selection_source(Arc::clone(&manager));
        assert_eq!(source().incomplete_floor(), None, "off by default");
        let mut settings = manager.snapshot().settings().clone();
        settings.images.discard_incomplete = true;
        manager
            .apply(manager.snapshot().revision(), settings)
            .unwrap();
        let on = source();
        assert_eq!(on.incomplete_floor(), Some(100));
        assert!(on.images_only(), "the kinds stored are what they were");
        let mut settings = manager.snapshot().settings().clone();
        settings.images.minimum_complete_percent = 85;
        manager
            .apply(manager.snapshot().revision(), settings)
            .unwrap();
        assert_eq!(source().incomplete_floor(), Some(85));
        let mut settings = manager.snapshot().settings().clone();
        settings.images.discard_incomplete = false;
        manager
            .apply(manager.snapshot().revision(), settings)
            .unwrap();
        assert_eq!(
            source().incomplete_floor(),
            None,
            "the percentage waits for the switch"
        );
    }

    #[test]
    fn the_discarded_images_are_a_measurement_and_one_note_each() {
        use swr_plugin_goes_hrit::image::DiscardedImage;

        let reports = Reports::new(Duration::from_secs(1));
        let discarded = |readings: &[Reading]| {
            readings
                .iter()
                .find(|r| r.name == IMAGES_DISCARDED_INCOMPLETE)
                .cloned()
                .unwrap()
        };
        assert_eq!(
            discarded(&readings(&reports)).provenance,
            Provenance::Unavailable
        );
        reports
            .images
            .publish(&swr_plugin_goes_hrit::image::ImageStatus {
                discarded_incomplete: 3,
                ..Default::default()
            });
        let reading = discarded(&readings(&reports));
        assert_eq!(reading.provenance, Provenance::Measured);
        assert_eq!(reading.value, Some(Value::Integer(3)));
        reports.image_discards.push(DiscardedImage {
            satellite: Some("GOES-19".to_owned()),
            product: None,
            channel: Some("13".to_owned()),
            region: Some("FD".to_owned()),
            time: None,
            segments_received: Some(14),
            segments_total: Some(16),
            floor: 100,
        });
        log_discarded_images(&reports);
        assert!(
            reports.image_discards.drain().is_empty(),
            "taken by the log"
        );
    }

    #[test]
    fn a_value_no_stage_published_is_unavailable_never_zero() {
        let reports = Reports::new(Duration::from_secs(1));
        let readings = readings(&reports);
        assert_eq!(readings.len(), NAMES.len());
        for reading in &readings {
            assert_eq!(
                reading.provenance,
                Provenance::Unavailable,
                "{}",
                reading.name
            );
        }
        for name in NAMES {
            assert!(swr_monitor::is_valid_name(name), "{name}");
        }
    }
}

#[cfg(test)]
mod dcs_tests {
    use swr_plugin_goes_hrit::dcs::testing::{Spec, dcp_block, file};

    use super::*;

    fn dcs(readings: &[Reading]) -> Vec<(&'static str, Option<Value>)> {
        readings
            .iter()
            .filter(|r| r.name.starts_with("pipeline.dcs_"))
            .map(|r| (r.name, r.value.clone()))
            .collect()
    }

    #[test]
    fn the_dcs_readings_are_unavailable_until_a_file_is_handled_then_counted() {
        let reports = Reports::new(Duration::from_secs(1));
        let before = dcs(&readings(&reports));
        assert_eq!(before.len(), 10);
        assert!(before.iter().all(|(_, v)| v.is_none()));

        reports.dcs.process(&file(
            "pH",
            &[
                dcp_block(1, &Spec::new(0xAB, "a")),
                dcp_block(2, &Spec::new(0xCD, "b")),
            ],
        ));
        reports.dcs.process(&[0; 100]);
        let after = dcs(&readings(&reports));
        let get = |name: &str| after.iter().find(|(n, _)| *n == name).unwrap().1.clone();
        assert_eq!(get(DCS_FILES), Some(Value::Integer(2)));
        assert_eq!(get(DCS_UNPARSED), Some(Value::Integer(1)));
        assert_eq!(get(DCS_MESSAGES), Some(Value::Integer(2)));
        assert_eq!(get(DCS_KEPT), Some(Value::Integer(2)));
        assert_eq!(get(DCS_SKIPPED_BY_FILTER), Some(Value::Integer(0)));
        assert_eq!(get(DCS_PLATFORMS_48H), Some(Value::Integer(2)));
        assert!(
            matches!(get(DCS_RECENT_PLATFORMS), Some(Value::Text(t)) if t.contains("000000AB"))
        );
        assert!(get(DCS_LAST_FILE_AGE).is_some());
        // The names of the source are the declared ones.
        for (name, _) in &after {
            assert!(NAMES.contains(name), "{name}");
        }
    }
}
