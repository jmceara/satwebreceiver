// SPDX-License-Identifier: GPL-3.0-or-later

//! The stage adapters of the plugin (task 374, `docs/modules/swr-plugin-himawaricast.md#stages`):
//! parameters and units around the library components, no processing of their own.
//!
//! | Stage kind | Input | Output | Component |
//! |---|---|---|---|
//! | `himawaricast.demod` | complex samples | soft bits, a unit per frame | [`Receiver`] |
//! | `himawaricast.fec` | soft bits | base-band frames, valid and not | [`FecDecoder`] |
//! | `himawaricast.transport` | base-band frames | datagrams of the service | [`PacketExtractor`], [`MpeExtractor`] |
//! | `himawaricast.products` | datagrams | products and their records | [`FileAssembler`], [`Worker`] |

use std::sync::Arc;

use swr_core::{FileUnit, FrameUnit, PacketUnit, Quality, SoftBitsUnit, Unit, UnitKind};
use swr_decoder::dvbs2::{
    CODED_BITS, DEFAULT_ITERATIONS, FRAME_OCTETS, FecDecoder, MODCOD_QPSK_3_5, PacketExtractor,
    PushOutcome,
};
use swr_decoder::mpegts::{MAX_SECTION_OCTETS, MpeExtractor};
use swr_dsp::dvbs2::{Receiver, ReceiverConfig, ReceiverState};
use swr_plugin::{
    BuildContext, BuildError, DataKind, KnownCounters, Outcome, Output, ParameterDescriptor,
    ParameterError, ParameterKind, ParameterSet, ParameterValue, PortAttributes, PortSpec,
    STAGE_CONTRACT, Stage, StageCounters, StageError, StageFactory, StageInfo, StageStatus,
    Version, WellKnown,
};

use crate::fazzt::{FileAssembler, FileEvent};
use crate::images::{HRIT_IMAGE, LRIT_IMAGE, MAX_RECORD_OCTETS, Product};
use crate::protocol::{DESTINATION, FRAME_SYMBOLS, PID, PORT, ROLL_OFF, SYMBOL_RATE};
use crate::worker::{Gone, Made, Worker};

/// Kind of the demodulator stage.
pub const DEMOD_KIND: &str = "himawaricast.demod";
/// Kind of the error correction stage.
pub const FEC_KIND: &str = "himawaricast.fec";
/// Kind of the transport stream stage.
pub const TRANSPORT_KIND: &str = "himawaricast.transport";
/// Kind of the product stage.
pub const PRODUCTS_KIND: &str = "himawaricast.products";
/// Product type of a product record (the one the product sink reads).
pub const RECORD_KIND: &str = "product-record";
/// Largest carrier offset looked for, hertz: the oscillator of an LNB is the largest part of it.
pub const MAX_OFFSET_PARAMETER: &str = "max_offset_hz";
/// Most iterations of the LDPC decoder.
pub const ITERATIONS_PARAMETER: &str = "iterations";
/// Elements above the block size of the profile accepted in a unit of samples.
const BLOCK_MARGIN: usize = 64;
/// Most datagrams a frame can complete: the shortest section is over 40 octets.
const MAX_DATAGRAMS_PER_FRAME: usize = 128;
/// Units written by the product stage in one call: products with their records.
const PRODUCT_UNITS: usize = 4;

fn refused(parameter: &str, reason: &dyn std::fmt::Display) -> BuildError {
    BuildError {
        code: "himawaricast.invalid_configuration",
        message: format!("parameter `{parameter}`: {reason}"),
    }
}

fn data_error(counters: &mut StageCounters) -> Outcome {
    counters.data_errors += 1;
    Outcome::DataError { count: 1 }
}

fn port(kind: DataKind, max_unit: usize) -> PortSpec {
    PortSpec {
        kind,
        attributes: PortAttributes::default(),
        max_unit,
    }
}

fn info(
    kind: &str,
    name: &str,
    input: PortSpec,
    output: PortSpec,
    max_outputs_per_input: usize,
) -> StageInfo {
    StageInfo {
        kind: kind.to_owned(),
        name: name.to_owned(),
        version: Version::new(1, 0, 0),
        contract: STAGE_CONTRACT,
        input: Some(input),
        output: Some(output),
        max_outputs_per_input,
    }
}

// ---------------------------------------------------------------------------------------------
// Demodulator

/// Factory of `himawaricast.demod`.
#[derive(Debug)]
pub struct DemodFactory {
    parameters: [ParameterDescriptor; 1],
}

impl Default for DemodFactory {
    fn default() -> Self {
        Self {
            parameters: [ParameterDescriptor::new(
                MAX_OFFSET_PARAMETER,
                ParameterKind::Float {
                    min: 50_000.0,
                    max: 5_000_000.0,
                },
                ParameterValue::Float(1_000_000.0),
            )
            .described_by(&format!("stage.{DEMOD_KIND}.{MAX_OFFSET_PARAMETER}"))
            .unit("Hz")],
        }
    }
}

fn receiver(sample_rate: f64, max_offset_hz: f64) -> Result<Receiver, swr_dsp::DspError> {
    // Not further than the carrier can go without leaving the sampled band.
    let room = (sample_rate - SYMBOL_RATE * (1.0 + ROLL_OFF)) / 2.0;
    Receiver::new(ReceiverConfig {
        sample_rate,
        symbol_rate: SYMBOL_RATE,
        roll_off: ROLL_OFF,
        max_offset_hz: max_offset_hz.min(room.max(0.0)),
    })
}

impl StageFactory for DemodFactory {
    fn kind(&self) -> &str {
        DEMOD_KIND
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &self.parameters
    }

    fn output_rate(&self, _parameters: &ParameterSet, _input_rate: f64) -> f64 {
        2.0 * SYMBOL_RATE
    }

    fn build(
        &self,
        parameters: &ParameterSet,
        context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        let max_offset_hz = parameters
            .float(MAX_OFFSET_PARAMETER)
            .ok_or_else(|| refused(MAX_OFFSET_PARAMETER, &"missing"))?;
        let rate = context.input_rate;
        let receiver = receiver(rate, max_offset_hz).map_err(|e| refused("sample rate", &e))?;
        let bound = context.block_samples().max(1) + BLOCK_MARGIN;
        // The receiver works in blocks of its own, so two calls may complete at one.
        let frames = 2 + bound / FRAME_SYMBOLS;
        Ok(Box::new(DemodStage {
            info: info(
                DEMOD_KIND,
                "DVB-S2 receiver",
                port(DataKind::Complex, bound),
                port(DataKind::SoftSymbols, CODED_BITS),
                frames,
            ),
            rate,
            max_offset_hz,
            receiver,
            bound,
            started: false,
            counters: StageCounters::default(),
        }))
    }
}

struct DemodStage {
    info: StageInfo,
    rate: f64,
    max_offset_hz: f64,
    receiver: Receiver,
    bound: usize,
    started: bool,
    counters: StageCounters,
}

impl Stage for DemodStage {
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
            self.receiver.discontinuity();
        }
        let Unit::Complex(source) = input else {
            return data_error(&mut self.counters);
        };
        if source.data().len() > self.bound {
            return data_error(&mut self.counters);
        }
        self.started = true;
        let Self {
            receiver, counters, ..
        } = self;
        let (written, mut lost) = (counters.units_out, 0);
        receiver.process(source.data(), |frame| {
            if frame.after_gap {
                output.mark_discontinuity();
            }
            let spare = match output.spare(UnitKind::SoftBits) {
                Some(Unit::SoftBits(unit)) => Some(unit),
                _ => None,
            };
            let unit = spare
                .or_else(|| SoftBitsUnit::with_bound(CODED_BITS).ok())
                .filter(|_| frame.header.modcod == MODCOD_QPSK_3_5);
            // A frame of another code is not one of this service.
            let Some(mut unit) = unit else {
                lost += 1;
                output.mark_discontinuity();
                return;
            };
            if unit.extend(frame.soft).is_err() {
                lost += 1;
                return;
            }
            unit.rate = 2.0 * SYMBOL_RATE;
            unit.center_frequency_hz = source.center_frequency_hz;
            unit.header.sequence = counters.units_out;
            unit.header.time = header.time;
            unit.header.quality = Quality {
                snr_db: Some(frame.es_n0_db),
                ..Quality::default()
            };
            if output.push(Unit::SoftBits(unit)).is_some() {
                lost += 1;
            } else {
                counters.units_out += 1;
            }
        });
        if lost > 0 {
            counters.data_errors += lost;
            return Outcome::DataError {
                count: u32::try_from(lost).unwrap_or(u32::MAX),
            };
        }
        if counters.units_out == written {
            Outcome::NeedsMoreInput
        } else {
            Outcome::Processed
        }
    }

    fn flush(&mut self, _output: &mut Output) -> Outcome {
        // A partial frame is no frame.
        Outcome::Processed
    }

    fn reset(&mut self) {
        // The same values built it once.
        if let Ok(receiver) = receiver(self.rate, self.max_offset_hz) {
            self.receiver = receiver;
        }
        self.started = false;
        self.counters = StageCounters::default();
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        Err(ParameterError::Unknown)
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }

    fn status(&self) -> StageStatus {
        if self.started && self.receiver.status().state != ReceiverState::Locked {
            StageStatus::LockLost
        } else {
            StageStatus::Nominal
        }
    }

    fn well_known(&self) -> &'static [WellKnown] {
        &[WellKnown::FramesSynchronized, WellKnown::SyncLosses]
    }

    fn known_counters(&self, out: &mut KnownCounters) {
        let status = self.receiver.status();
        out.set(WellKnown::FramesSynchronized, status.frames);
        out.set(WellKnown::SyncLosses, status.losses);
    }
}

// ---------------------------------------------------------------------------------------------
// Error correction

/// Factory of `himawaricast.fec`. A frame that stays wrong is delivered too, marked
/// `corrected: Some(false)`: the next stage must know that it is missing.
#[derive(Debug)]
pub struct FecFactory {
    parameters: [ParameterDescriptor; 1],
}

impl Default for FecFactory {
    fn default() -> Self {
        Self {
            parameters: [ParameterDescriptor::new(
                ITERATIONS_PARAMETER,
                ParameterKind::Integer {
                    min: 5,
                    max: 100,
                    step: 1,
                },
                ParameterValue::Integer(i64::from(DEFAULT_ITERATIONS)),
            )
            .described_by(&format!("stage.{FEC_KIND}.{ITERATIONS_PARAMETER}"))],
        }
    }
}

impl StageFactory for FecFactory {
    fn kind(&self) -> &str {
        FEC_KIND
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &self.parameters
    }

    fn build(
        &self,
        parameters: &ParameterSet,
        _context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        let iterations = parameters
            .integer(ITERATIONS_PARAMETER)
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(|| refused(ITERATIONS_PARAMETER, &"missing"))?;
        let decoder = FecDecoder::new(MODCOD_QPSK_3_5, false, iterations)
            .map_err(|e| refused(ITERATIONS_PARAMETER, &e))?;
        Ok(Box::new(FecStage {
            info: info(
                FEC_KIND,
                "DVB-S2 error correction",
                port(DataKind::SoftSymbols, CODED_BITS),
                port(DataKind::Frames, FRAME_OCTETS),
                1,
            ),
            decoder,
            counters: StageCounters::default(),
            uncorrectable: 0,
        }))
    }
}

struct FecStage {
    info: StageInfo,
    decoder: FecDecoder,
    counters: StageCounters,
    uncorrectable: u64,
}

impl Stage for FecStage {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        if output.room() == 0 {
            return Outcome::OutputFull;
        }
        self.counters.units_in += 1;
        let header = input.header();
        if header.discontinuity {
            output.mark_discontinuity();
        }
        let Unit::SoftBits(soft) = input else {
            return data_error(&mut self.counters);
        };
        let Ok(outcome) = self.decoder.decode(soft.data()) else {
            output.mark_discontinuity();
            return data_error(&mut self.counters);
        };
        let spare = match output.spare(UnitKind::Frame) {
            Some(Unit::Frame(unit)) => Some(unit),
            _ => None,
        };
        let Some(mut unit) = spare.or_else(|| FrameUnit::with_bound(FRAME_OCTETS).ok()) else {
            return data_error(&mut self.counters);
        };
        if unit.set(self.decoder.frame()).is_err() {
            return data_error(&mut self.counters);
        }
        unit.corrected = Some(outcome.valid);
        unit.header.sequence = self.counters.units_out;
        unit.header.time = header.time;
        unit.header.quality = header.quality;
        if outcome.valid {
            unit.header.quality.corrected = Some(outcome.corrected_bits);
            #[allow(clippy::cast_precision_loss)]
            let rate = outcome.corrected_bits as f32 / CODED_BITS as f32;
            unit.header.quality.error_rate = Some(rate);
        } else {
            self.uncorrectable += 1;
        }
        // Room was checked above.
        if output.push(Unit::Frame(unit)).is_none() {
            self.counters.units_out += 1;
        }
        Outcome::Processed
    }

    fn flush(&mut self, _output: &mut Output) -> Outcome {
        Outcome::Processed
    }

    fn reset(&mut self) {
        // The decoder keeps nothing from one frame to the next.
        self.counters = StageCounters::default();
        self.uncorrectable = 0;
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        Err(ParameterError::Unknown)
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }

    fn well_known(&self) -> &'static [WellKnown] {
        &[WellKnown::DecodingErrors]
    }

    fn known_counters(&self, out: &mut KnownCounters) {
        out.set(WellKnown::DecodingErrors, self.uncorrectable);
    }
}

// ---------------------------------------------------------------------------------------------
// Transport stream

/// Factory of `himawaricast.transport`: base-band frames in, the payloads of the UDP datagrams of
/// the service out (channel: the PID; application: the port).
#[derive(Debug, Default)]
pub struct TransportFactory;

impl StageFactory for TransportFactory {
    fn kind(&self) -> &str {
        TRANSPORT_KIND
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &[]
    }

    fn build(
        &self,
        _parameters: &ParameterSet,
        _context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        Ok(Box::new(TransportStage {
            info: info(
                TRANSPORT_KIND,
                "Transport stream",
                port(DataKind::Frames, FRAME_OCTETS),
                port(DataKind::Packets, MAX_SECTION_OCTETS),
                MAX_DATAGRAMS_PER_FRAME,
            ),
            packets: PacketExtractor::new(),
            datagrams: MpeExtractor::new(PID),
            counters: StageCounters::default(),
        }))
    }
}

struct TransportStage {
    info: StageInfo,
    packets: PacketExtractor,
    datagrams: MpeExtractor,
    counters: StageCounters,
}

impl TransportStage {
    /// Gives the frame to the extractors (`None`: only a gap) and writes the datagrams completed.
    fn run(&mut self, frame: Option<&[u8]>, input: &swr_core::UnitHeader, output: &mut Output) {
        let Self {
            packets,
            datagrams,
            counters,
            ..
        } = self;
        let mut sink = |packet: &[u8; 188]| {
            datagrams.push(packet, |datagram| {
                if datagram.destination != DESTINATION || datagram.port != PORT {
                    return;
                }
                let spare = match output.spare(UnitKind::Packet) {
                    Some(Unit::Packet(unit)) => Some(unit),
                    _ => None,
                };
                let written = spare
                    .or_else(|| PacketUnit::with_bound(MAX_SECTION_OCTETS).ok())
                    .and_then(|mut unit| {
                        unit.extend(datagram.payload).ok()?;
                        unit.channel = u32::from(PID);
                        unit.application = u32::from(PORT);
                        unit.header.sequence = counters.units_out;
                        unit.header.time = input.time;
                        unit.header.quality = input.quality;
                        output.push(Unit::Packet(unit)).is_none().then_some(())
                    });
                match written {
                    Some(()) => counters.units_out += 1,
                    None => counters.data_errors += 1,
                }
            });
        };
        match frame {
            Some(frame) => {
                if let PushOutcome::Refused(_) = packets.push(frame, &mut sink) {
                    counters.data_errors += 1;
                }
            }
            None => packets.gap(&mut sink),
        }
    }
}

impl Stage for TransportStage {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        if output.room() < MAX_DATAGRAMS_PER_FRAME {
            return Outcome::OutputFull;
        }
        self.counters.units_in += 1;
        let header = input.header();
        let errors = self.counters.data_errors;
        let Unit::Frame(frame) = input else {
            return data_error(&mut self.counters);
        };
        let usable = frame.corrected != Some(false);
        if header.discontinuity || !usable {
            self.run(None, &header, output);
            self.datagrams.discontinuity();
        }
        if header.discontinuity {
            output.mark_discontinuity();
        }
        if usable {
            self.run(Some(frame.data()), &header, output);
        }
        match self.counters.data_errors - errors {
            0 => Outcome::Processed,
            n => Outcome::DataError {
                count: u32::try_from(n).unwrap_or(u32::MAX),
            },
        }
    }

    fn flush(&mut self, output: &mut Output) -> Outcome {
        if output.room() < MAX_DATAGRAMS_PER_FRAME {
            return Outcome::OutputFull;
        }
        self.run(None, &swr_core::UnitHeader::default(), output);
        Outcome::Processed
    }

    fn reset(&mut self) {
        self.packets = PacketExtractor::new();
        self.datagrams = MpeExtractor::new(PID);
        self.counters = StageCounters::default();
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        Err(ParameterError::Unknown)
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }

    fn well_known(&self) -> &'static [WellKnown] {
        &[WellKnown::PacketsReceived, WellKnown::PacketsLost]
    }

    fn known_counters(&self, out: &mut KnownCounters) {
        let counters = self.datagrams.counters();
        out.set(WellKnown::PacketsReceived, counters.datagrams);
        out.set(
            WellKnown::PacketsLost,
            counters.incomplete_sections + counters.damaged_sections,
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Products

/// Factory of `himawaricast.products`: datagrams in; every product followed by its record out.
#[derive(Debug, Default)]
pub struct ProductsFactory;

impl StageFactory for ProductsFactory {
    fn kind(&self) -> &str {
        PRODUCTS_KIND
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &[]
    }

    fn build(
        &self,
        _parameters: &ParameterSet,
        _context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        Ok(Box::new(ProductsStage {
            info: info(
                PRODUCTS_KIND,
                "HimawariCast products",
                port(DataKind::Packets, MAX_SECTION_OCTETS),
                port(DataKind::Products, swr_core::MAX_FILE_UNIT_BOUND),
                PRODUCT_UNITS,
            ),
            files: FileAssembler::default(),
            events: Vec::new(),
            worker: None,
            finishing: false,
            counters: StageCounters::default(),
            images: 0,
        }))
    }
}

struct ProductsStage {
    info: StageInfo,
    files: FileAssembler,
    events: Vec<FileEvent>,
    /// Started by the first file.
    worker: Option<Worker>,
    /// The worker was told to finish and has not answered yet.
    finishing: bool,
    counters: StageCounters,
    /// Images delivered.
    images: u64,
}

const NO_WORKER: StageError = StageError {
    code: "himawaricast.products_thread",
    message: "the thread that makes the products is not running",
};

impl ProductsStage {
    /// Writes a product and its record; there is room for both.
    fn write(&mut self, product: &Product, output: &mut Output) -> bool {
        let unit = |name: &str, kind: &str, data: &[u8], complete: bool, sequence: u64| {
            let mut unit = FileUnit::with_bound(data.len().max(1)).ok()?;
            unit.set_name(name, kind).ok()?;
            unit.extend(data).ok()?;
            unit.complete = complete;
            unit.header.sequence = sequence;
            Some(unit)
        };
        let next = self.counters.units_out;
        let record_name = format!("{}.record", product.name);
        let record = product.record.as_bytes();
        let file = unit(
            &product.name,
            product.kind,
            &product.data,
            product.complete,
            next,
        );
        let record = unit(&record_name, RECORD_KIND, record, true, next + 1)
            .filter(|r| r.content().len() <= MAX_RECORD_OCTETS);
        let (Some(file), Some(record)) = (file, record) else {
            return false;
        };
        let written =
            output.push(Unit::File(file)).is_none() && output.push(Unit::File(record)).is_none();
        if written {
            self.counters.units_out += 2;
            self.images += u64::from([HRIT_IMAGE, LRIT_IMAGE].contains(&product.kind));
        }
        written
    }

    /// Takes what the worker made while there is room; waits for it when `wait` says so. Returns
    /// whether the worker has finished.
    fn collect(
        &mut self,
        output: &mut Output,
        wait: impl Fn(&Worker) -> bool,
    ) -> Result<bool, Gone> {
        let Some(mut worker) = self.worker.take() else {
            return Ok(true);
        };
        let mut finished = false;
        while !finished && output.room() >= 2 {
            let made = if wait(&worker) {
                worker.take()?
            } else if let Some(made) = worker.try_take()? {
                made
            } else {
                break;
            };
            match made {
                Made::Product(product) => {
                    if !self.write(&product, output) {
                        self.counters.data_errors += 1;
                    }
                }
                Made::Used(..) => {}
                Made::Finished => finished = true,
            }
        }
        self.worker = Some(worker);
        Ok(finished)
    }

    /// Hands the received files over to the worker.
    fn hand_over(&mut self) -> Result<(), Gone> {
        for event in self.events.drain(..) {
            // An incomplete file has nothing to deliver; the assembler counted it.
            if let FileEvent::Received(file) = event {
                if self.worker.is_none() {
                    self.worker = Worker::start();
                }
                let worker = self.worker.as_mut().ok_or(Gone)?;
                if !worker.give(file.name, file.data) {
                    return Err(Gone);
                }
            }
        }
        Ok(())
    }
}

impl Stage for ProductsStage {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        if self.collect(output, Worker::is_full).is_err() {
            return Outcome::Recoverable(NO_WORKER);
        }
        if self.worker.as_ref().is_some_and(Worker::is_full) {
            return Outcome::OutputFull;
        }
        self.counters.units_in += 1;
        if input.header().discontinuity {
            output.mark_discontinuity();
        }
        let Unit::Packet(packet) = input else {
            return data_error(&mut self.counters);
        };
        let accepted = self.files.push(packet.payload(), &mut self.events);
        if self.hand_over().is_err() {
            return Outcome::Recoverable(NO_WORKER);
        }
        if accepted.is_err() {
            return data_error(&mut self.counters);
        }
        Outcome::Processed
    }

    fn flush(&mut self, output: &mut Output) -> Outcome {
        if !self.finishing {
            self.files.finish(&mut self.events);
            if self.hand_over().is_err() || self.worker.as_ref().is_some_and(|w| !w.finish()) {
                return Outcome::Fatal(NO_WORKER);
            }
            self.finishing = true;
        }
        match self.collect(output, |_| true) {
            Ok(true) => {
                self.finishing = false;
                Outcome::Processed
            }
            Ok(false) => Outcome::OutputFull,
            Err(Gone) => Outcome::Fatal(NO_WORKER),
        }
    }

    fn reset(&mut self) {
        self.files = FileAssembler::default();
        self.events.clear();
        // The thread ends by itself.
        self.worker = None;
        self.finishing = false;
        self.counters = StageCounters::default();
        self.images = 0;
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        Err(ParameterError::Unknown)
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }

    fn well_known(&self) -> &'static [WellKnown] {
        &[WellKnown::FilesReconstructed, WellKnown::ImagesReceived]
    }

    fn known_counters(&self, out: &mut KnownCounters) {
        out.set(
            WellKnown::FilesReconstructed,
            self.files.counters().files_received,
        );
        out.set(WellKnown::ImagesReceived, self.images);
    }
}

/// The factory of every stage kind of the plugin.
#[must_use]
pub fn stage_factories() -> Vec<Arc<dyn StageFactory>> {
    vec![
        Arc::new(DemodFactory::default()),
        Arc::new(FecFactory::default()),
        Arc::new(TransportFactory),
        Arc::new(ProductsFactory),
    ]
}
