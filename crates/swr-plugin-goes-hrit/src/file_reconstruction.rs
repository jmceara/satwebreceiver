// SPDX-License-Identifier: GPL-3.0-or-later

//! LRIT/HRIT file reconstruction (task 083): the stage `goes-hrit.file_reconstruction` joins the
//! packets of `goes-hrit.packet_reconstruction` into files with the assembler of `swr-decoder`
//! ([`swr_decoder::transport`]), parses their headers ([`swr_decoder::lrit`] and
//! [`crate::lrit`]), applies the recovery rule to incomplete files, classifies them and hands each
//! one to the product handler of its kind ([`ProductHandler`]); a file whose class yields no kind the
//! reception stores is counted and discarded as soon as its headers are read, before any fill,
//! decompression or decoding ([`crate::selection`], task 255); a file of a kind without a handler
//! is forwarded as a file unit (the LRIT file as transmitted, or its decompressed copy, type
//! `lrit-<kind>`) and counted as unhandled. Rice-compressed images are decompressed packet by
//! packet ([`crate::decompression`], task 202).
//!
//! Memory is bounded by the parameters `max_open_files` (0: from the performance profile) and
//! `max_file_kib`. Statistics: the [`FileReport`] cell once per reporting interval and the
//! well-known counter `files_reconstructed`.

use std::sync::Arc;
use std::time::Duration;

use swr_core::{FileUnit, ProfileId, Unit};
use swr_decoder::lrit::LritHeaders;
use swr_decoder::transport::{AssembledFile, AssemblerConfig, AssemblerCounters, FileAssembler};
use swr_plugin::{
    BuildContext, BuildError, DataKind, KnownCounters, Outcome, Output, ParameterDescriptor,
    ParameterError, ParameterKind, ParameterSet, ParameterValue, PortAttributes, PortSpec,
    STAGE_CONTRACT, Stage, StageCounters, StageFactory, StageInfo, Version, WellKnown,
};

use crate::decompression::{
    Compression, Outcome as Decompression, RiceSetup, compression, decompress,
};
use crate::lrit::{
    ProductHandler, ProductKind, RECORD_HEADER_STRUCTURE, ReconstructedFile, Recovery, classify,
    file_name, recovery,
};
use crate::protocol::{
    CRC_OCTETS, MAX_PACKET_OCTETS, PACKET_HEADER_OCTETS, TRANSPORT_HEADER_OCTETS,
};
use crate::report::{Pacer, Published, StreamClock};
use crate::selection::{self, Selection, SelectionSource};

/// Stage kind.
pub const KIND: &str = "goes-hrit.file_reconstruction";
/// Default of `max_file_kib`: 8 MiB, above the largest GOES-R HRIT image segment.
pub const DEFAULT_MAX_FILE_KIB: i64 = 8192;
/// Default of `timeout_s`.
pub const DEFAULT_TIMEOUT_S: i64 = 300;
/// Most packets one file may span.
pub const MAX_SEGMENTS: usize = 1 << 16;

/// Files open at once for a profile (`max_open_files` = 0).
#[must_use]
pub fn profile_max_open(profile: ProfileId) -> usize {
    match profile {
        ProfileId::RaspberryPi3 => 8,
        ProfileId::RaspberryPi4 | ProfileId::RaspberryPi5 => 16,
        _ => 32,
    }
}

/// A snapshot of the file layer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileStatus {
    /// The assembler's counters (packets, files closed complete or incomplete, orphans, refused,
    /// timeouts, evictions).
    pub assembly: AssemblerCounters,
    /// Complete files delivered.
    pub files_reconstructed: u64,
    /// Incomplete files recovered with fill and delivered, marked incomplete.
    pub files_recovered: u64,
    /// Incomplete files discarded by the recovery rule.
    pub files_discarded: u64,
    /// Files whose headers did not parse, discarded.
    pub header_errors: u64,
    /// Files delivered, per kind (order of [`ProductKind::ALL`]).
    pub by_kind: [u64; 5],
    /// Files delivered with no handler for their kind, per kind.
    pub unhandled: [u64; 5],
    /// Rice-compressed files delivered decompressed (complete or recovered).
    pub files_decompressed: u64,
    /// Compressed files delivered without decompression (not Rice, or parameters out of range).
    pub not_decompressed: u64,
    /// Packets of compressed files that did not decompress.
    pub decompression_failures: u64,
    /// Complete uncompressed files whose transport header length differs from their size, and
    /// decompressed files whose data differs from the size of their image structure.
    pub length_mismatches: u64,
    /// Header records of a type this layer does not know, preserved.
    pub unknown_records: u64,
    /// Files open at the last publication.
    pub open_files: u64,
    /// Files discarded right after their headers were read because the reception stores none of
    /// the kinds their class yields (task 255), per class (order of [`ProductKind::ALL`]). Not
    /// counted as delivered, reconstructed or lost.
    pub not_stored: [u64; 5],
    /// Files of a class whose raw copy is not stored but whose text was decoded for the search
    /// database (task 386), per class. They are also counted in `not_stored`.
    pub decoded_only: [u64; 5],
}

/// The statistics cell of a file reconstruction stage.
pub type FileReport = Published<FileStatus>;

/// Builds a handler for each stage instance.
pub type HandlerBuilder = Arc<dyn Fn() -> Box<dyn ProductHandler> + Send + Sync>;

/// The assembler configuration of the GOES-R HRIT transport layer.
#[must_use]
pub fn assembler_config(
    max_open: usize,
    max_file_octets: usize,
    timeout: Option<Duration>,
) -> AssemblerConfig {
    AssemblerConfig {
        packet_header_octets: PACKET_HEADER_OCTETS,
        trailer_octets: CRC_OCTETS,
        transport_header_octets: TRANSPORT_HEADER_OCTETS,
        max_open,
        max_file_octets,
        max_segments: MAX_SEGMENTS,
        timeout,
    }
}

/// The factory of `goes-hrit.file_reconstruction`.
pub struct FileReconstructionFactory {
    parameters: Vec<ParameterDescriptor>,
    handlers: Vec<HandlerBuilder>,
    report: Arc<FileReport>,
    selection: SelectionSource,
}

impl FileReconstructionFactory {
    /// A factory whose stages publish into `report`, with no product handler yet.
    #[must_use]
    pub fn new(report: Arc<FileReport>) -> Self {
        let integer = |key: &str, min: i64, max: i64, default: i64, unit: &str| {
            ParameterDescriptor::new(
                key,
                ParameterKind::Integer { min, max, step: 1 },
                ParameterValue::Integer(default),
            )
            .described_by(&format!("stage.{KIND}.{key}"))
            .unit(unit)
        };
        Self {
            parameters: vec![
                integer("max_open_files", 0, 256, 0, "files"),
                integer("max_file_kib", 64, 1 << 20, DEFAULT_MAX_FILE_KIB, "KiB"),
                integer("timeout_s", 1, 86_400, DEFAULT_TIMEOUT_S, "s"),
                ParameterDescriptor::new(
                    "fill_missing",
                    ParameterKind::Boolean,
                    ParameterValue::Bool(false),
                )
                .described_by(&format!("stage.{KIND}.fill_missing")),
            ],
            handlers: Vec::new(),
            report,
            selection: selection::fixed(Selection::EVERYTHING),
        }
    }

    /// The stages read the kinds the reception stores from `source` when they are built (task
    /// 255); without it every kind is stored.
    #[must_use]
    pub fn with_selection(mut self, source: SelectionSource) -> Self {
        self.selection = source;
        self
    }

    /// Registers the handler of one product kind (the last one registered for a kind wins).
    #[must_use]
    pub fn with_handler(mut self, builder: HandlerBuilder) -> Self {
        self.handlers.push(builder);
        self
    }
}

impl StageFactory for FileReconstructionFactory {
    fn kind(&self) -> &str {
        KIND
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &self.parameters
    }

    fn build(
        &self,
        parameters: &ParameterSet,
        context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        let get = |key| {
            parameters
                .integer(key)
                .and_then(|v| usize::try_from(v).ok())
                .unwrap_or(0)
        };
        let max_open = match get("max_open_files") {
            0 => profile_max_open(context.profile.id()),
            n => n,
        };
        let max_file_octets = get("max_file_kib").saturating_mul(1024);
        let timeout = Duration::from_secs(u64::try_from(get("timeout_s")).unwrap_or(1));
        let fill_missing = matches!(
            parameters.get("fill_missing"),
            Some(ParameterValue::Bool(true))
        );
        let assembler =
            FileAssembler::new(&assembler_config(max_open, max_file_octets, Some(timeout)))
                .map_err(|e| BuildError {
                    code: "goes_hrit.stage_build_failed",
                    message: format!("file reconstruction: {e}"),
                })?;
        let selection = (self.selection)();
        let mut handlers: [Option<Box<dyn ProductHandler>>; 5] = Default::default();
        for builder in &self.handlers {
            let mut handler = builder();
            handler.set_profile(context.profile.id());
            handler.set_selection(selection);
            let index = handler.kind().index();
            handlers[index] = Some(handler);
        }
        let per_file = handlers
            .iter()
            .flatten()
            .map(|h| h.max_outputs())
            .max()
            .unwrap_or(1)
            .max(1);
        // A packet closes its own file, the file it supersedes, the file evicted for it, and the
        // files the timeout closes (at most every open one); then each handler's tick.
        let ticks: usize = handlers.iter().flatten().map(|h| h.max_outputs()).sum();
        // The largest unit really emitted: a file, or a product a handler makes from one.
        let max_unit = handlers
            .iter()
            .flatten()
            .map(|h| h.max_unit())
            .fold(max_file_octets, usize::max);
        let max_outputs = (max_open + 3) * per_file + ticks;
        // Packets per publication when units carry no time.
        let fallback = 1_000;
        Ok(Box::new(FileStage {
            info: StageInfo {
                kind: KIND.to_owned(),
                name: "File reconstruction".to_owned(),
                version: Version::new(1, 0, 0),
                contract: STAGE_CONTRACT,
                input: Some(PortSpec {
                    kind: DataKind::Packets,
                    attributes: PortAttributes::default(),
                    max_unit: MAX_PACKET_OCTETS,
                }),
                output: Some(PortSpec {
                    kind: DataKind::Products,
                    attributes: PortAttributes::default(),
                    max_unit,
                }),
                max_outputs_per_input: max_outputs,
            },
            assembler,
            context: Delivery {
                handlers,
                selection,
                fill_missing,
                max_file_octets,
                status: FileStatus::default(),
                failed: 0,
                written: 0,
                sequence: 0,
            },
            counters: StageCounters::default(),
            clock: StreamClock::default(),
            pacer: Pacer::new(self.report.interval(), fallback),
            report: Arc::clone(&self.report),
        }))
    }
}

struct Delivery {
    handlers: [Option<Box<dyn ProductHandler>>; 5],
    selection: Selection,
    fill_missing: bool,
    max_file_octets: usize,
    status: FileStatus,
    failed: u64,
    written: u64,
    sequence: u64,
}

fn known_record(t: u8) -> bool {
    t <= 7 || (128..=132).contains(&t) || t == RECORD_HEADER_STRUCTURE
}

impl Delivery {
    /// One closed file: a file whose class yields no kind the reception stores is counted and
    /// discarded at once (task 255); a Rice-compressed image is decompressed (its own recovery
    /// rule); anything else goes through the recovery rule of uncompressed files.
    fn deliver(&mut self, file: &AssembledFile<'_>, output: &mut Output) {
        if let Ok(headers) = LritHeaders::parse(file.data) {
            if self.drops(classify(&headers)) {
                return;
            }
            if let Compression::Rice(setup) = compression(&headers, self.max_file_octets) {
                self.deliver_rice(file, &headers, &setup, output);
                return;
            }
        }
        self.deliver_plain(file, output);
    }

    /// Whether a file of `class` is discarded because the reception stores none of its kinds;
    /// counts it.
    fn drops(&mut self, class: ProductKind) -> bool {
        if self.selection.decodes_class(class) {
            return false;
        }
        self.status.not_stored[class.index()] += 1;
        true
    }

    /// A Rice-compressed image: decompressed packet by packet, holes filled when recovery is on.
    fn deliver_rice(
        &mut self,
        file: &AssembledFile<'_>,
        headers: &LritHeaders<'_>,
        setup: &RiceSetup,
        output: &mut Output,
    ) {
        if !file.complete() && !self.fill_missing {
            self.status.files_discarded += 1;
            return;
        }
        let done = match decompress(file, headers, setup, self.fill_missing) {
            Decompression::Done(d) => d,
            Decompression::Discarded { failures, .. } => {
                self.status.decompression_failures += failures;
                self.status.files_discarded += 1;
                return;
            }
        };
        self.status.decompression_failures += done.failures;
        self.status.files_decompressed += 1;
        if done.file.len() - headers.len() != setup.data_octets() {
            self.status.length_mismatches += 1;
        }
        self.count_unknown(headers);
        let reconstructed = ReconstructedFile {
            channel: file.channel,
            apid: file.apid,
            file_counter: file.file_counter,
            decompressed: Some(done.file),
            compressed: true,
            kind: classify(headers),
            name: file_name(Some(headers), file),
            complete: file.complete() && done.failures == 0,
            missing: file.missing.to_vec(),
            filled: done.filled,
            first_time: file.first_time,
            last_time: file.last_time,
            bytes: file.data.to_vec(),
        };
        self.hand_over(&reconstructed, output);
    }

    fn count_unknown(&mut self, headers: &LritHeaders<'_>) {
        self.status.unknown_records += headers
            .records()
            .flatten()
            .filter(|r| !known_record(r.header_type))
            .count() as u64;
    }

    /// Any other file: the recovery rule, the headers, the classification.
    fn deliver_plain(&mut self, file: &AssembledFile<'_>, output: &mut Output) {
        let insert = match recovery(file, self.fill_missing, self.max_file_octets) {
            Recovery::Complete => None,
            Recovery::Recovered(parts) => Some(parts),
            Recovery::Discarded(_) => {
                self.status.files_discarded += 1;
                return;
            }
        };
        let mut bytes = Vec::with_capacity(
            file.data.len() + insert.as_ref().map_or(0, |f| f.iter().map(|p| p.1).sum()),
        );
        let mut filled = Vec::new();
        let mut from = 0;
        for &(at, octets) in insert.iter().flatten() {
            bytes.extend_from_slice(&file.data[from..at]);
            filled.push(bytes.len()..bytes.len() + octets);
            bytes.resize(bytes.len() + octets, crate::lrit::FILL_OCTET);
            from = at;
        }
        bytes.extend_from_slice(&file.data[from..]);
        let Ok(headers) = LritHeaders::parse(&bytes) else {
            self.status.header_errors += 1;
            return;
        };
        let kind = classify(&headers);
        // Headers that parse only once the fill is in place: the raw file could not be judged.
        if self.drops(kind) {
            return;
        }
        let compressed = compression(&headers, self.max_file_octets) != Compression::None;
        self.count_unknown(&headers);
        if compressed {
            self.status.not_decompressed += 1;
        } else if insert.is_none() && file.declared_bits != (bytes.len() as u64) * 8 {
            self.status.length_mismatches += 1;
        }
        let name = file_name(Some(&headers), file);
        let reconstructed = ReconstructedFile {
            channel: file.channel,
            apid: file.apid,
            file_counter: file.file_counter,
            decompressed: None,
            compressed,
            kind,
            name,
            complete: insert.is_none(),
            missing: file.missing.to_vec(),
            filled,
            first_time: file.first_time,
            last_time: file.last_time,
            bytes,
        };
        self.hand_over(&reconstructed, output);
    }

    /// Counts a delivered file and gives it to the handler of its kind, or forwards it as a file
    /// unit (the decompressed copy when there is one).
    fn hand_over(&mut self, reconstructed: &ReconstructedFile, output: &mut Output) {
        let kind = reconstructed.kind;
        if reconstructed.complete {
            self.status.files_reconstructed += 1;
        } else {
            self.status.files_recovered += 1;
        }
        self.status.by_kind[kind.index()] += 1;
        // A class decoded for the search database whose raw file is not stored (task 386): the
        // handler decodes it and delivers nothing of it; without a handler there is nothing to do.
        let decoded_only = !self.selection.stores_class(kind);
        if decoded_only {
            self.status.not_stored[kind.index()] += 1;
            self.status.decoded_only[kind.index()] += 1;
        }
        if let Some(handler) = self.handlers[kind.index()].as_mut() {
            self.written += handler.handle(reconstructed, output) as u64;
            return;
        }
        if decoded_only {
            return;
        }
        self.status.unhandled[kind.index()] += 1;
        let content = reconstructed.content();
        let Ok(mut unit) = FileUnit::with_bound(content.len().max(1)) else {
            self.failed += 1;
            return;
        };
        let kind_name = format!("lrit-{}", kind.name());
        if unit.set_name(&reconstructed.name, &kind_name).is_err() || unit.extend(content).is_err()
        {
            self.failed += 1;
            return;
        }
        unit.complete = reconstructed.complete;
        unit.header.sequence = self.sequence;
        self.sequence += 1;
        if output.push(Unit::File(unit)).is_some() {
            self.failed += 1;
        } else {
            self.written += 1;
        }
    }
}

struct FileStage {
    info: StageInfo,
    assembler: FileAssembler,
    context: Delivery,
    counters: StageCounters,
    clock: StreamClock,
    pacer: Pacer,
    report: Arc<FileReport>,
}

impl FileStage {
    /// Images delivered by the image handler, when one is registered.
    fn images_received(&self) -> Option<u64> {
        self.context
            .handlers
            .iter()
            .flatten()
            .find_map(|h| h.images_received())
    }

    fn publish(&mut self) {
        self.context.status.assembly = self.assembler.counters();
        self.context.status.open_files = self.assembler.open_files() as u64;
        self.report.publish(&self.context.status);
    }

    fn finish(&mut self) -> Outcome {
        self.counters.units_out += std::mem::take(&mut self.context.written);
        let failed = std::mem::take(&mut self.context.failed);
        if failed > 0 {
            self.counters.data_errors += failed;
            return Outcome::DataError {
                count: u32::try_from(failed).unwrap_or(u32::MAX),
            };
        }
        Outcome::Processed
    }
}

impl Stage for FileStage {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        if output.room() < self.info.max_outputs_per_input {
            return Outcome::OutputFull;
        }
        self.counters.units_in += 1;
        let header = input.header();
        if header.discontinuity {
            output.mark_discontinuity();
        }
        let Unit::Packet(packet) = input else {
            self.counters.data_errors += 1;
            return Outcome::DataError { count: 1 };
        };
        let time = self.clock.time(header.time);
        let (Ok(channel), Ok(apid)) = (
            u8::try_from(packet.channel),
            u16::try_from(packet.application),
        ) else {
            self.counters.data_errors += 1;
            return Outcome::DataError { count: 1 };
        };
        let context = &mut self.context;
        if packet.payload().is_empty() {
            // A loss marker of the packet layer.
            self.assembler
                .lost(channel, apid, header.gap.and_then(|g| g.missing));
        } else {
            let missing = header.gap.map(|g| g.missing);
            self.assembler
                .push(channel, packet.payload(), missing, time, &mut |f| {
                    context.deliver(&f, output);
                });
        }
        if let Some(now) = time {
            let context = &mut self.context;
            self.assembler
                .tick(now, &mut |f| context.deliver(&f, output));
            for h in self.context.handlers.iter_mut().flatten() {
                self.context.written += h.tick(now, output) as u64;
            }
        }
        if self.pacer.tick(time) {
            self.publish();
        }
        self.finish()
    }

    fn flush(&mut self, output: &mut Output) -> Outcome {
        let context = &mut self.context;
        self.assembler.flush(&mut |f| context.deliver(&f, output));
        let mut pending = false;
        for h in self.context.handlers.iter_mut().flatten() {
            self.context.written += h.flush(output) as u64;
            pending |= h.pending();
        }
        self.publish();
        let outcome = self.finish();
        // A handler still holds products the output had no room for: called again once drained.
        if pending && outcome == Outcome::Processed {
            return Outcome::OutputFull;
        }
        outcome
    }

    fn reset(&mut self) {
        self.assembler.reset();
        for h in self.context.handlers.iter_mut().flatten() {
            h.reset();
        }
        self.context.status = FileStatus::default();
        self.context.sequence = 0;
        self.counters = StageCounters::default();
        self.clock.reset();
        self.pacer.reset();
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        // The limits size the assembler: a change needs a restart.
        Err(ParameterError::Rejected("restart required"))
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }

    fn well_known(&self) -> &'static [WellKnown] {
        if self.images_received().is_some() {
            &[WellKnown::FilesReconstructed, WellKnown::ImagesReceived]
        } else {
            &[WellKnown::FilesReconstructed]
        }
    }

    fn known_counters(&self, out: &mut KnownCounters) {
        out.set(
            WellKnown::FilesReconstructed,
            self.context.status.files_reconstructed + self.context.status.files_recovered,
        );
        if let Some(images) = self.images_received() {
            out.set(WellKnown::ImagesReceived, images);
        }
    }
}
