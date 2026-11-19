// SPDX-License-Identifier: GPL-3.0-or-later

//! Packet reconstruction (task 082): the stage `goes-hrit.packet_reconstruction` rebuilds the
//! source packets of each virtual channel from the VCDUs of `goes-hrit.frame_decoding`, with the
//! extractor of `swr-decoder` ([`swr_decoder::packet`]) configured from the rows of the parameter
//! set ([`crate::protocol`]).
//!
//! Input: VCDUs, each channel's in-band marker in `UnitHeader::gap`. Output: one packet unit per
//! complete packet that passed its CRC (`channel` = virtual channel, `application` = APID, payload =
//! the whole packet as transmitted: header, user data and CRC octets). A gap in a packet stream is
//! carried in-band on the next packet of that stream (`UnitHeader::gap`, with `discontinuity`); a
//! packet of a known stream that fails its CRC becomes a **loss marker**: a packet unit with an
//! empty payload, its `channel` and `application`, `gap.missing = 1` and `discontinuity`. A link
//! discontinuity on the input is carried to the next output (stage contract). Idle packets,
//! partial packets, packets failing their CRC and invalid headers are counted, never forwarded. The
//! VCDUs of a virtual channel that carries no kind the reception stores are counted and not
//! reassembled ([`crate::selection`], task 255).
//! Statistics: the [`PacketReport`] cell once per reporting interval and the well-known counters
//! `packets_received` and `packets_lost`.

use std::sync::Arc;

use swr_core::{Gap, PacketUnit, Unit, UnitHeader, UnitKind};
use swr_decoder::frame::{PRIMARY_HEADER_OCTETS, data_zone};
use swr_decoder::packet::{
    Crc16, ExtractorConfig, PacketCounters, PacketEvent, PacketExtractor, SequenceGap,
    StreamCounters, ZoneGap,
};
use swr_plugin::{
    BuildContext, BuildError, DataKind, KnownCounters, Outcome, Output, ParameterDescriptor,
    ParameterError, ParameterKind, ParameterSet, ParameterValue, PortAttributes, PortSpec,
    STAGE_CONTRACT, Stage, StageCounters, StageFactory, StageInfo, Version, WellKnown,
};

use crate::frame_decoding::DEFAULT_MAX_CHANNELS;
use crate::protocol::{
    CRC_INITIAL, CRC_POLYNOMIAL, HritSignal, IDLE_APID, MAX_PACKET_OCTETS, MPDU_OCTETS,
    NO_HEADER_POINTER, PACKET_TYPE, PACKET_VERSION, VCDU_OCTETS, frame_symbols,
};
use crate::report::{Pacer, Published, StreamClock};
use crate::selection::{self, Selection, SelectionSource};

/// Stage kind.
pub const KIND: &str = "goes-hrit.packet_reconstruction";
/// Default of the parameter `max_streams`.
pub const DEFAULT_MAX_STREAMS: i64 = 256;

/// A snapshot of the packet layer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PacketStatus {
    /// Totals (measured; `packets_lost` is labeled an estimate by `lost_estimate`).
    pub totals: PacketCounters,
    /// Per packet stream (virtual channel, APID), in order of first sight.
    pub streams: Vec<StreamCounters>,
    /// VCDUs of the virtual channels not reassembled because the reception stores none of their
    /// kinds (task 255), counted and dropped before the packet extractor.
    pub vcdus_skipped: u64,
}

/// The statistics cell of a packet reconstruction stage.
pub type PacketReport = Published<PacketStatus>;

/// The extractor configuration of the GOES-R HRIT packets.
#[must_use]
pub fn extractor_config(max_channels: usize, max_streams: usize) -> ExtractorConfig {
    ExtractorConfig {
        mpdu_octets: MPDU_OCTETS,
        no_header_pointer: NO_HEADER_POINTER,
        packet_version: PACKET_VERSION,
        packet_type: PACKET_TYPE,
        idle_apid: Some(IDLE_APID),
        max_packet_octets: MAX_PACKET_OCTETS,
        crc: Some(Crc16::new(CRC_POLYNOMIAL, CRC_INITIAL)),
        max_channels,
        max_streams,
    }
}

/// The factory of `goes-hrit.packet_reconstruction`.
pub struct PacketReconstructionFactory {
    frame_rate: f64,
    parameters: Vec<ParameterDescriptor>,
    report: Arc<PacketReport>,
    selection: SelectionSource,
}

impl PacketReconstructionFactory {
    /// A factory for `signal` whose stages publish into `report`.
    #[must_use]
    pub fn new(signal: &HritSignal, report: Arc<PacketReport>) -> Self {
        let integer = |key: &str, max: i64, default: i64, unit: &str| {
            ParameterDescriptor::new(
                key,
                ParameterKind::Integer {
                    min: 1,
                    max,
                    step: 1,
                },
                ParameterValue::Integer(default),
            )
            .described_by(&format!("stage.{KIND}.{key}"))
            .unit(unit)
        };
        #[allow(clippy::cast_precision_loss)]
        let frame_rate = signal.symbol_rate / frame_symbols() as f64;
        Self {
            frame_rate,
            parameters: vec![
                integer("max_channels", 64, DEFAULT_MAX_CHANNELS, "channels"),
                integer("max_streams", 4096, DEFAULT_MAX_STREAMS, "streams"),
            ],
            report,
            selection: selection::fixed(Selection::EVERYTHING),
        }
    }

    /// The stages read the kinds the reception stores from `source` when they are built, and skip
    /// the virtual channels that carry none of them ([`Selection::skips_channel`], task 255);
    /// without it every channel is reassembled.
    #[must_use]
    pub fn with_selection(mut self, source: SelectionSource) -> Self {
        self.selection = source;
        self
    }
}

impl StageFactory for PacketReconstructionFactory {
    fn kind(&self) -> &str {
        KIND
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &self.parameters
    }

    fn build(
        &self,
        parameters: &ParameterSet,
        _context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        let get = |key| {
            parameters
                .integer(key)
                .and_then(|v| usize::try_from(v).ok())
                .unwrap_or(0)
        };
        let extractor =
            PacketExtractor::new(&extractor_config(get("max_channels"), get("max_streams")))
                .map_err(|e| BuildError {
                    code: "goes_hrit.stage_build_failed",
                    message: format!("packet reconstruction: {e}"),
                })?;
        let max_outputs = extractor.max_events();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let fallback = (self.report.interval().as_secs_f64() * self.frame_rate).ceil() as u64;
        Ok(Box::new(PacketStage {
            info: StageInfo {
                kind: KIND.to_owned(),
                name: "Packet reconstruction".to_owned(),
                version: Version::new(1, 0, 0),
                contract: STAGE_CONTRACT,
                input: Some(PortSpec {
                    kind: DataKind::Frames,
                    attributes: PortAttributes {
                        sample_format: None,
                        unit_size: Some(VCDU_OCTETS),
                    },
                    max_unit: VCDU_OCTETS,
                }),
                output: Some(PortSpec {
                    kind: DataKind::Packets,
                    attributes: PortAttributes::default(),
                    max_unit: MAX_PACKET_OCTETS,
                }),
                max_outputs_per_input: max_outputs,
            },
            status: PacketStatus {
                totals: PacketCounters::default(),
                streams: Vec::with_capacity(get("max_streams")),
                vcdus_skipped: 0,
            },
            skipped_channels: (self.selection)().skipped_channels(),
            extractor,
            counters: StageCounters::default(),
            sequence: 0,
            clock: StreamClock::default(),
            pacer: Pacer::new(self.report.interval(), fallback),
            report: Arc::clone(&self.report),
        }))
    }
}

struct PacketStage {
    info: StageInfo,
    extractor: PacketExtractor,
    status: PacketStatus,
    /// Virtual channels not reassembled (bit `n` for channel `n`).
    skipped_channels: u64,
    counters: StageCounters,
    sequence: u64,
    clock: StreamClock,
    pacer: Pacer,
    report: Arc<PacketReport>,
}

impl PacketStage {
    fn publish(&mut self) {
        self.status.totals = self.extractor.counters();
        self.status.streams.clear();
        self.status
            .streams
            .extend(self.extractor.streams().copied());
        self.report.publish(&self.status);
    }
}

fn gap_of(g: SequenceGap) -> Gap {
    Gap {
        missing: Some(g.missing),
        estimate: g.estimate,
    }
}

/// Writes one packet (or loss marker) unit; false when it could not be written.
fn emit(
    output: &mut Output,
    template: &UnitHeader,
    sequence: &mut u64,
    channel: u8,
    apid: u16,
    bytes: &[u8],
    gap: Option<Gap>,
) -> bool {
    let spare = match output.spare(UnitKind::Packet) {
        Some(Unit::Packet(unit)) => Some(unit),
        _ => None,
    };
    let Some(mut unit) = spare.or_else(|| PacketUnit::with_bound(MAX_PACKET_OCTETS).ok()) else {
        return false;
    };
    if unit.extend(bytes).is_err() {
        return false;
    }
    unit.channel = u32::from(channel);
    unit.application = u32::from(apid);
    unit.header.sequence = *sequence;
    unit.header.time = template.time;
    unit.header.discontinuity = gap.is_some();
    unit.header.gap = gap;
    *sequence += 1;
    output.push(Unit::Packet(unit)).is_none()
}

impl Stage for PacketStage {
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
        let Unit::Frame(frame) = input else {
            self.counters.data_errors += 1;
            return Outcome::DataError { count: 1 };
        };
        let data = frame.data();
        if data.len() != VCDU_OCTETS {
            self.counters.data_errors += 1;
            return Outcome::DataError { count: 1 };
        }
        let time = self.clock.time(header.time);
        let channel = data[1] & 0x3F;
        if self.skipped_channels & (1_u64 << channel) != 0 {
            self.status.vcdus_skipped += 1;
            if self.pacer.tick(time) {
                self.publish();
            }
            return Outcome::Processed;
        }
        let gap = header.gap.map(|g| ZoneGap { missing: g.missing });
        debug_assert_eq!(data.len() - PRIMARY_HEADER_OCTETS, MPDU_OCTETS);
        let sequence = &mut self.sequence;
        let mut written = 0u64;
        let mut failed = 0u64;
        self.extractor
            .push(channel, data_zone(data), gap, &mut |event| {
                let ok = match event {
                    PacketEvent::Packet(p) => emit(
                        output,
                        &header,
                        sequence,
                        p.channel,
                        p.header.apid,
                        p.bytes,
                        p.gap.map(gap_of),
                    ),
                    PacketEvent::Lost { channel, apid, gap } => emit(
                        output,
                        &header,
                        sequence,
                        channel,
                        apid,
                        &[],
                        Some(gap_of(gap)),
                    ),
                };
                if ok {
                    written += 1;
                } else {
                    failed += 1;
                }
            });
        self.counters.units_out += written;
        if self.pacer.tick(time) {
            self.publish();
        }
        if failed > 0 {
            self.counters.data_errors += failed;
            return Outcome::DataError {
                count: u32::try_from(failed).unwrap_or(u32::MAX),
            };
        }
        Outcome::Processed
    }

    fn flush(&mut self, _output: &mut Output) -> Outcome {
        self.publish();
        Outcome::Processed
    }

    fn reset(&mut self) {
        self.extractor.reset();
        self.status.vcdus_skipped = 0;
        self.counters = StageCounters::default();
        self.sequence = 0;
        self.clock.reset();
        self.pacer.reset();
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        // Both parameters size the tables: a change needs a restart.
        Err(ParameterError::Rejected("restart required"))
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }

    fn well_known(&self) -> &'static [WellKnown] {
        &[WellKnown::PacketsReceived, WellKnown::PacketsLost]
    }

    fn known_counters(&self, out: &mut KnownCounters) {
        let c = self.extractor.counters();
        out.set(WellKnown::PacketsReceived, c.packets);
        out.set(WellKnown::PacketsLost, c.packets_lost);
    }
}
