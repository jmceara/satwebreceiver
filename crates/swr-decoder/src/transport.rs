// SPDX-License-Identifier: GPL-3.0-or-later

//! File assembly (task 083): the transport layer that joins the packets of one stream into a
//! file under control of their sequence flags (first, continuation, last, whole), removes the
//! transport header of the first packet and the integrity octets of every packet, and records
//! where packets are missing. Several files are open at once up to a fixed maximum; a file is
//! closed when its last packet arrives, when a new file starts on its stream, when it has been
//! idle longer than the timeout, or when the table is full and it is the oldest.
//!
//! Every value a protocol chooses is a parameter ([`AssemblerConfig`]). Memory is bounded: at most
//! `max_open` files of at most `max_file_octets` octets each, plus their segment and missing-part
//! lists, bounded too; a declared size beyond the maximum is refused before anything grows.

use std::time::Duration;

use crate::DecoderError;
use crate::packet::PacketHeader;

/// Sequence flags of a continuation packet.
pub const FLAGS_CONTINUATION: u8 = 0;
/// Sequence flags of the first packet of a file.
pub const FLAGS_FIRST: u8 = 1;
/// Sequence flags of the last packet of a file.
pub const FLAGS_LAST: u8 = 2;
/// Sequence flags of a file in one packet.
pub const FLAGS_WHOLE: u8 = 3;

/// Parameters of the assembler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssemblerConfig {
    /// Octets of the packet primary header before the user data.
    pub packet_header_octets: usize,
    /// Octets at the end of each packet's user data that are not file data (an integrity check).
    pub trailer_octets: usize,
    /// Octets of the transport header at the start of the first packet's user data: a 16-bit
    /// file counter and a 64-bit file length in bits, most significant octet first (10).
    pub transport_header_octets: usize,
    /// Files open at once (1…256).
    pub max_open: usize,
    /// Largest file, octets (1…2³⁰).
    pub max_file_octets: usize,
    /// Most packets one file may span (1…2²⁰).
    pub max_segments: usize,
    /// A file without a packet for this long (stream time) is closed incomplete; `None` disables
    /// the timeout (the table maximum still bounds memory).
    pub timeout: Option<Duration>,
}

/// One packet's contribution to a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Segment {
    /// Offset of its data in the file.
    pub offset: usize,
    /// Octets of data.
    pub len: usize,
    /// Sequence count of its packet.
    pub sequence_count: u16,
}

/// Packets missing inside or at the end of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MissingPart {
    /// Offset in the received data where the missing packets belong.
    pub at: usize,
    /// Number of packets missing, when known.
    pub packets: Option<u64>,
}

/// Why a file was closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closure {
    /// Its last packet arrived.
    Last,
    /// A new file started on its stream before its last packet.
    Superseded,
    /// No packet for longer than the timeout.
    Timeout,
    /// The table of open files was full and it was the oldest.
    Evicted,
    /// End of the stream.
    Flushed,
}

/// A file closed by the assembler.
#[derive(Clone, Copy, Debug)]
pub struct AssembledFile<'a> {
    /// Channel of its packets.
    pub channel: u8,
    /// APID of its packets.
    pub apid: u16,
    /// File counter of the transport header.
    pub file_counter: u16,
    /// File length declared by the transport header, bits.
    pub declared_bits: u64,
    /// The data received (transport header and integrity octets removed), in order.
    pub data: &'a [u8],
    /// Each packet's part of `data`.
    pub segments: &'a [Segment],
    /// Where packets are missing; empty when the file is complete.
    pub missing: &'a [MissingPart],
    /// Why it was closed.
    pub closure: Closure,
    /// Stream time of its first and last packets, when known.
    pub first_time: Option<Duration>,
    /// Stream time of its last packet.
    pub last_time: Option<Duration>,
}

impl AssembledFile<'_> {
    /// Every packet arrived, the last one included.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.missing.is_empty() && self.closure == Closure::Last
    }
}

/// Counters of the assembler.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AssemblerCounters {
    /// Packets taken.
    pub packets: u64,
    /// Files closed complete.
    pub files_complete: u64,
    /// Files closed incomplete (delivered with their missing parts).
    pub files_incomplete: u64,
    /// Packets that continue no open file (their first packet was lost), discarded.
    pub orphan_packets: u64,
    /// Files refused: declared or grown beyond the maximum size or segment count, or a first
    /// packet too short for the transport header.
    pub files_refused: u64,
    /// Incomplete files closed by the timeout.
    pub timeouts: u64,
    /// Incomplete files closed because the table was full.
    pub evictions: u64,
}

#[derive(Debug)]
struct OpenFile {
    channel: u8,
    apid: u16,
    file_counter: u16,
    declared_bits: u64,
    data: Vec<u8>,
    segments: Vec<Segment>,
    missing: Vec<MissingPart>,
    first_time: Option<Duration>,
    last_time: Option<Duration>,
    touched: u64,
    open: bool,
}

/// The file assembler.
#[derive(Debug)]
pub struct FileAssembler {
    config: AssemblerConfig,
    files: Vec<OpenFile>,
    clock: u64,
    counters: AssemblerCounters,
}

/// Most missing parts recorded per file; further losses merge into the last one.
const MAX_MISSING_PARTS: usize = 64;

impl FileAssembler {
    /// An assembler; the table of open files is reserved here, each file's buffers grow with its
    /// data up to the maximum and are reused by later files.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` (block `file_assembler`) for a value outside its range.
    pub fn new(config: &AssemblerConfig) -> Result<Self, DecoderError> {
        let invalid = |p| DecoderError::invalid("file_assembler", p);
        if config.packet_header_octets == 0 || config.packet_header_octets > 64 {
            return Err(invalid("packet_header_octets"));
        }
        if config.trailer_octets > 64 || config.transport_header_octets != 10 {
            return Err(invalid("transport_header_octets"));
        }
        if config.max_open == 0 || config.max_open > 256 {
            return Err(invalid("max_open"));
        }
        if config.max_file_octets == 0 || config.max_file_octets > 1 << 30 {
            return Err(invalid("max_file_octets"));
        }
        if config.max_segments == 0 || config.max_segments > 1 << 20 {
            return Err(invalid("max_segments"));
        }
        Ok(Self {
            config: *config,
            files: Vec::with_capacity(config.max_open),
            clock: 0,
            counters: AssemblerCounters::default(),
        })
    }

    /// The configuration.
    #[must_use]
    pub fn config(&self) -> &AssemblerConfig {
        &self.config
    }

    /// Takes one packet (`bytes`: the whole packet, already verified) of `channel`; `missing`:
    /// packets of its stream lost just before it (`Some(None)`: an unknown number), from the
    /// packet layer's marker. Closed files go to `out`.
    pub fn push(
        &mut self,
        channel: u8,
        bytes: &[u8],
        missing: Option<Option<u64>>,
        time: Option<Duration>,
        out: &mut dyn FnMut(AssembledFile<'_>),
    ) {
        let Some(header) = PacketHeader::parse(bytes) else {
            return;
        };
        self.counters.packets += 1;
        self.clock += 1;
        let start = self.config.packet_header_octets;
        let end = bytes.len().saturating_sub(self.config.trailer_octets);
        let user = bytes.get(start..end).unwrap_or(&[]);
        let index = self.find(channel, header.apid);
        if let Some(i) = index
            && let Some(lost) = missing
        {
            self.note_missing(i, lost);
        }
        match header.sequence_flags {
            FLAGS_FIRST | FLAGS_WHOLE => {
                if let Some(i) = index {
                    self.close(i, Closure::Superseded, out);
                }
                self.open(channel, &header, user, time, out);
            }
            _ => match index {
                None => self.counters.orphan_packets += 1,
                Some(i) => self.append(i, &header, user, time, out),
            },
        }
    }

    /// A packet of the stream was lost (an integrity failure reported in-band): recorded in the
    /// open file of the stream, if any.
    pub fn lost(&mut self, channel: u8, apid: u16, packets: Option<u64>) {
        if let Some(i) = self.find(channel, apid) {
            self.note_missing(i, packets);
        }
    }

    /// Closes the files idle for longer than the timeout at stream time `now`.
    pub fn tick(&mut self, now: Duration, out: &mut dyn FnMut(AssembledFile<'_>)) {
        let Some(timeout) = self.config.timeout else {
            return;
        };
        for i in 0..self.files.len() {
            let f = &self.files[i];
            if f.open && f.last_time.is_some_and(|t| now.saturating_sub(t) > timeout) {
                self.counters.timeouts += 1;
                self.close(i, Closure::Timeout, out);
            }
        }
    }

    /// Closes every open file (end of the stream).
    pub fn flush(&mut self, out: &mut dyn FnMut(AssembledFile<'_>)) {
        for i in 0..self.files.len() {
            if self.files[i].open {
                self.close(i, Closure::Flushed, out);
            }
        }
    }

    /// Files open now.
    #[must_use]
    pub fn open_files(&self) -> usize {
        self.files.iter().filter(|f| f.open).count()
    }

    /// The counters.
    #[must_use]
    pub fn counters(&self) -> AssemblerCounters {
        self.counters
    }

    /// Back to a new assembler (open files dropped without delivery); buffers kept.
    pub fn reset(&mut self) {
        for f in &mut self.files {
            f.open = false;
        }
        self.clock = 0;
        self.counters = AssemblerCounters::default();
    }

    fn find(&self, channel: u8, apid: u16) -> Option<usize> {
        self.files
            .iter()
            .position(|f| f.open && f.channel == channel && f.apid == apid)
    }

    fn note_missing(&mut self, i: usize, packets: Option<u64>) {
        let f = &mut self.files[i];
        let at = f.data.len();
        let full = f.missing.len() == MAX_MISSING_PARTS;
        match f.missing.last_mut() {
            Some(last) if last.at == at || full => {
                last.packets = match (last.packets, packets) {
                    (Some(a), Some(b)) => Some(a + b),
                    _ => None,
                };
            }
            _ => f.missing.push(MissingPart { at, packets }),
        }
    }

    fn open(
        &mut self,
        channel: u8,
        header: &PacketHeader,
        user: &[u8],
        time: Option<Duration>,
        out: &mut dyn FnMut(AssembledFile<'_>),
    ) {
        let th = self.config.transport_header_octets;
        if user.len() < th {
            self.counters.files_refused += 1;
            return;
        }
        let file_counter = u16::from_be_bytes([user[0], user[1]]);
        let mut bits = [0u8; 8];
        bits.copy_from_slice(&user[2..10]);
        let declared_bits = u64::from_be_bytes(bits);
        let data = &user[th..];
        let max_bits = (self.config.max_file_octets as u64).saturating_mul(8);
        if declared_bits > max_bits || data.len() > self.config.max_file_octets {
            self.counters.files_refused += 1;
            return;
        }
        let slot = self.slot(out);
        let f = &mut self.files[slot];
        f.channel = channel;
        f.apid = header.apid;
        f.file_counter = file_counter;
        f.declared_bits = declared_bits;
        f.data.clear();
        f.segments.clear();
        f.missing.clear();
        f.data.extend_from_slice(data);
        f.segments.push(Segment {
            offset: 0,
            len: data.len(),
            sequence_count: header.sequence_count,
        });
        f.first_time = time;
        f.last_time = time;
        f.touched = self.clock;
        f.open = true;
        if header.sequence_flags == FLAGS_WHOLE {
            self.close(slot, Closure::Last, out);
        }
    }

    fn append(
        &mut self,
        i: usize,
        header: &PacketHeader,
        user: &[u8],
        time: Option<Duration>,
        out: &mut dyn FnMut(AssembledFile<'_>),
    ) {
        let max_octets = self.config.max_file_octets;
        let max_segments = self.config.max_segments;
        let f = &mut self.files[i];
        if f.data.len() + user.len() > max_octets || f.segments.len() == max_segments {
            f.open = false;
            self.counters.files_refused += 1;
            return;
        }
        f.segments.push(Segment {
            offset: f.data.len(),
            len: user.len(),
            sequence_count: header.sequence_count,
        });
        f.data.extend_from_slice(user);
        if time.is_some() {
            f.last_time = time;
        }
        f.touched = self.clock;
        if header.sequence_flags == FLAGS_LAST {
            self.close(i, Closure::Last, out);
        }
    }

    /// A free slot: a closed one, a new one while under the maximum, or the oldest open file,
    /// closed as evicted.
    fn slot(&mut self, out: &mut dyn FnMut(AssembledFile<'_>)) -> usize {
        if let Some(i) = self.files.iter().position(|f| !f.open) {
            return i;
        }
        if self.files.len() < self.config.max_open {
            self.files.push(OpenFile {
                channel: 0,
                apid: 0,
                file_counter: 0,
                declared_bits: 0,
                data: Vec::new(),
                segments: Vec::new(),
                missing: Vec::new(),
                first_time: None,
                last_time: None,
                touched: 0,
                open: false,
            });
            return self.files.len() - 1;
        }
        let oldest = self
            .files
            .iter()
            .enumerate()
            .min_by_key(|(_, f)| f.touched)
            .map_or(0, |(i, _)| i);
        self.counters.evictions += 1;
        self.close(oldest, Closure::Evicted, out);
        oldest
    }

    fn close(&mut self, i: usize, closure: Closure, out: &mut dyn FnMut(AssembledFile<'_>)) {
        let f = &mut self.files[i];
        f.open = false;
        if closure != Closure::Last {
            // The rest of the file never came: a missing tail of unknown size.
            let at = f.data.len();
            if f.missing.last().is_none_or(|m| m.at != at) && f.missing.len() < MAX_MISSING_PARTS {
                f.missing.push(MissingPart { at, packets: None });
            }
        }
        let file = AssembledFile {
            channel: f.channel,
            apid: f.apid,
            file_counter: f.file_counter,
            declared_bits: f.declared_bits,
            data: &f.data,
            segments: &f.segments,
            missing: &f.missing,
            closure,
            first_time: f.first_time,
            last_time: f.last_time,
        };
        if file.complete() {
            self.counters.files_complete += 1;
        } else {
            self.counters.files_incomplete += 1;
        }
        out(file);
    }
}
