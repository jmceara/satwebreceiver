// SPDX-License-Identifier: GPL-3.0-or-later

//! Data units exchanged between pipeline stages (task 068, `docs/architecture/pipelines.md`):
//! protocol-neutral, each with the common [`UnitHeader`] and a maximum size fixed when the unit is
//! created. A unit never grows past its bound: data from the air is untrusted, so a producer that
//! would exceed it gets [`UnitError::TooLarge`] (a data error), never an allocation. Units move by
//! ownership between stages and are reused (`clear`) instead of reallocated.

use std::fmt;
use std::time::Instant;

use crate::iq::{Cf32, IqBlock};

/// Largest bound of any unit but a file unit, in elements or bytes (16 MiB): a stage that declares
/// more is refused.
pub const MAX_UNIT_BOUND: usize = 16 << 20;
/// Largest bound of a file unit, in bytes (32 MiB, ADR-022): the uncompressed size of the largest
/// image of the broadcasts handled (5 424 × 5 424 samples of 8 bits) plus its encoding overhead, so
/// every such image fits whatever its content. File units are allocated at the exact size of their
/// product, so the bound costs nothing for small ones.
pub const MAX_FILE_UNIT_BOUND: usize = 32 << 20;
/// Longest name of a file unit, in bytes.
pub const MAX_FILE_NAME_BYTES: usize = 255;
/// Longest product type of a file unit, in bytes.
pub const MAX_FILE_TYPE_BYTES: usize = 64;

/// Errors of the data units. Plain values, never allocated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitError {
    /// The content would exceed the bound of the unit.
    TooLarge {
        /// Size asked for.
        requested: usize,
        /// Bound of the unit.
        bound: usize,
    },
    /// A bound of 0 or above [`MAX_UNIT_BOUND`] ([`MAX_FILE_UNIT_BOUND`] for a file unit).
    InvalidBound(usize),
    /// A file name or type that is empty, too long, or has characters outside letters, digits,
    /// `.`, `_`, `-` (no path separator can reach the product sink).
    InvalidName,
}

impl fmt::Display for UnitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { requested, bound } => {
                write!(f, "{requested} exceeds the bound {bound} of the unit")
            }
            Self::InvalidBound(bound) => write!(f, "bound {bound} is not allowed"),
            Self::InvalidName => f.write_str("the file name or type is not allowed"),
        }
    }
}

impl std::error::Error for UnitError {}

fn check_bound(bound: usize) -> Result<usize, UnitError> {
    check_bound_within(bound, MAX_UNIT_BOUND)
}

fn check_bound_within(bound: usize, max: usize) -> Result<usize, UnitError> {
    if bound == 0 || bound > max {
        Err(UnitError::InvalidBound(bound))
    } else {
        Ok(bound)
    }
}

/// Optional quality indicators a producing stage may attach (none is invented).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quality {
    /// Signal-to-noise ratio estimate, dB.
    pub snr_db: Option<f32>,
    /// Errors corrected in this unit (symbols or bits, as the producer defines).
    pub corrected: Option<u32>,
    /// Bit or symbol error rate estimate, 0 to 1.
    pub error_rate: Option<f32>,
}

/// Units of the same stream known to be missing immediately before a unit: the in-band loss
/// marker of the frame and packet layers (stage contract 1.5). A unit carrying it also carries
/// `discontinuity`. What "the same stream" is belongs to the producer (a virtual channel, an
/// application identifier).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gap {
    /// Estimated number of units missing; `None` when it cannot be estimated (the stream's
    /// counter restarted, or the stream starts).
    pub missing: Option<u64>,
    /// The count may be off by whole cycles of the producer's counter: an estimate, labeled so.
    pub estimate: bool,
}

/// The common header of every unit.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UnitHeader {
    /// Sequence number in the producer's output stream, from 0.
    pub sequence: u64,
    /// Stream time of the unit's first element (the acquisition time, carried along).
    pub time: Option<Instant>,
    /// Data is missing before this unit (or it is not contiguous with the previous one): a
    /// synchronizer re-acquires. Every stage propagates it to its next output.
    pub discontinuity: bool,
    /// Units of this unit's stream missing immediately before it, when the producer counts them
    /// (contract 1.5); `None` otherwise. A stage does not propagate it: it describes its
    /// producer's stream only.
    pub gap: Option<Gap>,
    /// Quality indicators, when the producer measures them.
    pub quality: Quality,
}

/// A bounded block of samples or symbols of type `T` with their rate.
#[derive(Clone, Debug, PartialEq)]
pub struct SampleUnit<T> {
    /// Common header.
    pub header: UnitHeader,
    /// Samples (or symbols) per second; 0 when unknown.
    pub rate: f64,
    /// Center frequency, hertz, when the samples are still at radio frequency offset.
    pub center_frequency_hz: Option<u64>,
    data: Vec<T>,
    bound: usize,
}

impl<T: Copy> SampleUnit<T> {
    /// An empty unit holding at most `bound` elements, allocated now.
    ///
    /// # Errors
    ///
    /// `InvalidBound` for 0 or more than [`MAX_UNIT_BOUND`].
    pub fn with_bound(bound: usize) -> Result<Self, UnitError> {
        let bound = check_bound(bound)?;
        Ok(Self {
            header: UnitHeader::default(),
            rate: 0.0,
            center_frequency_hz: None,
            data: Vec::with_capacity(bound),
            bound,
        })
    }

    /// The elements.
    #[must_use]
    pub fn data(&self) -> &[T] {
        &self.data
    }

    /// Bound of the unit.
    #[must_use]
    pub fn bound(&self) -> usize {
        self.bound
    }

    /// Appends elements; never allocates.
    ///
    /// # Errors
    ///
    /// `TooLarge` when the result would exceed the bound (nothing is appended).
    pub fn extend(&mut self, items: &[T]) -> Result<(), UnitError> {
        let requested = self.data.len() + items.len();
        if requested > self.bound {
            return Err(UnitError::TooLarge {
                requested,
                bound: self.bound,
            });
        }
        self.data.extend_from_slice(items);
        Ok(())
    }

    /// Empties the unit for reuse (keeps its memory) and resets the header.
    pub fn clear(&mut self) {
        self.data.clear();
        self.header = UnitHeader::default();
        self.rate = 0.0;
        self.center_frequency_hz = None;
    }

    /// Mutable access to the elements (processing in place).
    pub fn data_mut(&mut self) -> &mut [T] {
        &mut self.data
    }

    /// Shortens the content to `len` elements (nothing when it is shorter already).
    pub fn truncate(&mut self, len: usize) {
        self.data.truncate(len);
    }
}

impl<T: Copy + Default> SampleUnit<T> {
    /// Sets the content to `len` default elements and returns them to be written (a DSP block
    /// writing its output into the unit); never allocates.
    ///
    /// # Errors
    ///
    /// `TooLarge` past the bound.
    pub fn fill(&mut self, len: usize) -> Result<&mut [T], UnitError> {
        if len > self.bound {
            return Err(UnitError::TooLarge {
                requested: len,
                bound: self.bound,
            });
        }
        self.data.clear();
        self.data.resize(len, T::default());
        Ok(&mut self.data)
    }
}

/// Complex samples or symbols in the working format.
pub type ComplexUnit = SampleUnit<Cf32>;
/// Real samples.
pub type RealUnit = SampleUnit<f32>;
/// Soft bit decisions: signed, the sign is the bit (negative = 1, as the producer documents), the
/// magnitude the confidence.
pub type SoftBitsUnit = SampleUnit<i8>;

/// A bounded run of hard bits, packed most significant bit first.
#[derive(Clone, Debug, PartialEq)]
pub struct BitsUnit {
    /// Common header (the quality fields are unused).
    pub header: UnitHeader,
    bytes: Vec<u8>,
    bits: usize,
    bound_bits: usize,
}

impl BitsUnit {
    /// An empty unit holding at most `bound_bits` bits.
    ///
    /// # Errors
    ///
    /// `InvalidBound`.
    pub fn with_bound(bound_bits: usize) -> Result<Self, UnitError> {
        let bound_bits = check_bound(bound_bits)?;
        Ok(Self {
            header: UnitHeader::default(),
            bytes: Vec::with_capacity(bound_bits.div_ceil(8)),
            bits: 0,
            bound_bits,
        })
    }

    /// Appends one bit; never allocates.
    ///
    /// # Errors
    ///
    /// `TooLarge` at the bound.
    pub fn push(&mut self, bit: bool) -> Result<(), UnitError> {
        if self.bits == self.bound_bits {
            return Err(UnitError::TooLarge {
                requested: self.bits + 1,
                bound: self.bound_bits,
            });
        }
        if self.bits.is_multiple_of(8) {
            self.bytes.push(0);
        }
        if bit && let Some(last) = self.bytes.last_mut() {
            *last |= 0x80 >> (self.bits % 8);
        }
        self.bits += 1;
        Ok(())
    }

    /// Bit `index`, or `None` past the end.
    #[must_use]
    pub fn bit(&self, index: usize) -> Option<bool> {
        (index < self.bits).then(|| self.bytes[index / 8] & (0x80 >> (index % 8)) != 0)
    }

    /// Number of bits.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bits
    }

    /// Whether it holds no bit.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bits == 0
    }

    /// The packed bytes (the last one padded with zeros).
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Empties the unit for reuse.
    pub fn clear(&mut self) {
        self.bytes.clear();
        self.bits = 0;
        self.header = UnitHeader::default();
    }
}

/// A fixed-size block of bytes found by a synchronizer, with its synchronization and correction
/// state. Its length is an attribute of the producing stage.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameUnit {
    /// Common header.
    pub header: UnitHeader,
    /// Bit errors in the synchronization marker that was matched.
    pub sync_errors: u32,
    /// The phase ambiguity the synchronizer found and corrected, as an index of its ambiguity set
    /// (0: as received); `None` when the producer resolves none (task 079).
    pub ambiguity: Option<u8>,
    /// Whether the frame passed error correction (`None` before correction).
    pub corrected: Option<bool>,
    data: Vec<u8>,
    bound: usize,
}

impl FrameUnit {
    /// An empty frame of at most `bound` bytes.
    ///
    /// # Errors
    ///
    /// `InvalidBound`.
    pub fn with_bound(bound: usize) -> Result<Self, UnitError> {
        let bound = check_bound(bound)?;
        Ok(Self {
            header: UnitHeader::default(),
            sync_errors: 0,
            ambiguity: None,
            corrected: None,
            data: Vec::with_capacity(bound),
            bound,
        })
    }

    /// The bytes.
    #[must_use]
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Replaces the bytes; never allocates.
    ///
    /// # Errors
    ///
    /// `TooLarge` past the bound.
    pub fn set(&mut self, bytes: &[u8]) -> Result<(), UnitError> {
        if bytes.len() > self.bound {
            return Err(UnitError::TooLarge {
                requested: bytes.len(),
                bound: self.bound,
            });
        }
        self.data.clear();
        self.data.extend_from_slice(bytes);
        Ok(())
    }

    /// Mutable access to the bytes (error correction in place).
    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    /// Bound.
    #[must_use]
    pub fn bound(&self) -> usize {
        self.bound
    }

    /// Empties the frame for reuse.
    pub fn clear(&mut self) {
        self.data.clear();
        self.sync_errors = 0;
        self.ambiguity = None;
        self.corrected = None;
        self.header = UnitHeader::default();
    }
}

/// A variable-length payload with opaque identifiers: their meaning belongs to the protocol.
#[derive(Clone, Debug, PartialEq)]
pub struct PacketUnit {
    /// Common header.
    pub header: UnitHeader,
    /// Opaque channel identifier (a virtual channel, for example).
    pub channel: u32,
    /// Opaque application identifier.
    pub application: u32,
    payload: Vec<u8>,
    bound: usize,
}

impl PacketUnit {
    /// An empty packet of at most `bound` bytes.
    ///
    /// # Errors
    ///
    /// `InvalidBound`.
    pub fn with_bound(bound: usize) -> Result<Self, UnitError> {
        let bound = check_bound(bound)?;
        Ok(Self {
            header: UnitHeader::default(),
            channel: 0,
            application: 0,
            payload: Vec::with_capacity(bound),
            bound,
        })
    }

    /// The payload.
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Appends payload bytes; never allocates.
    ///
    /// # Errors
    ///
    /// `TooLarge` past the bound (nothing appended).
    pub fn extend(&mut self, bytes: &[u8]) -> Result<(), UnitError> {
        let requested = self.payload.len() + bytes.len();
        if requested > self.bound {
            return Err(UnitError::TooLarge {
                requested,
                bound: self.bound,
            });
        }
        self.payload.extend_from_slice(bytes);
        Ok(())
    }

    /// Empties the packet for reuse.
    pub fn clear(&mut self) {
        self.payload.clear();
        self.channel = 0;
        self.application = 0;
        self.header = UnitHeader::default();
    }
}

/// A reconstructed file or product, handed off to the product sink as an owned buffer. The
/// pipeline never writes it: the sink of the composition root does
/// (`docs/architecture/pipelines.md`).
#[derive(Clone, Debug, PartialEq)]
pub struct FileUnit {
    /// Common header.
    pub header: UnitHeader,
    name: String,
    kind: String,
    content: Vec<u8>,
    bound: usize,
    /// Whether every part of the file was received; an incomplete product is still handed off,
    /// marked so.
    pub complete: bool,
}

fn valid_name(text: &str, max: usize) -> bool {
    !text.is_empty()
        && text.len() <= max
        && !text.starts_with('.')
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

impl FileUnit {
    /// An empty file of at most `bound` bytes (at most [`MAX_FILE_UNIT_BOUND`]), allocated now.
    ///
    /// # Errors
    ///
    /// `InvalidBound`.
    pub fn with_bound(bound: usize) -> Result<Self, UnitError> {
        let bound = check_bound_within(bound, MAX_FILE_UNIT_BOUND)?;
        Ok(Self {
            header: UnitHeader::default(),
            name: String::with_capacity(MAX_FILE_NAME_BYTES),
            kind: String::with_capacity(MAX_FILE_TYPE_BYTES),
            content: Vec::with_capacity(bound),
            bound,
            complete: false,
        })
    }

    /// Sets the name (letters, digits, `.`, `_`, `-`; not starting with `.`; at most 255 bytes)
    /// and the product type (same characters, at most 64 bytes).
    ///
    /// # Errors
    ///
    /// `InvalidName`.
    pub fn set_name(&mut self, name: &str, kind: &str) -> Result<(), UnitError> {
        if !valid_name(name, MAX_FILE_NAME_BYTES) || !valid_name(kind, MAX_FILE_TYPE_BYTES) {
            return Err(UnitError::InvalidName);
        }
        self.name.clear();
        self.name.push_str(name);
        self.kind.clear();
        self.kind.push_str(kind);
        Ok(())
    }

    /// Name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Product type.
    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// Content.
    #[must_use]
    pub fn content(&self) -> &[u8] {
        &self.content
    }

    /// Appends content; never allocates.
    ///
    /// # Errors
    ///
    /// `TooLarge` past the bound (nothing appended).
    pub fn extend(&mut self, bytes: &[u8]) -> Result<(), UnitError> {
        let requested = self.content.len() + bytes.len();
        if requested > self.bound {
            return Err(UnitError::TooLarge {
                requested,
                bound: self.bound,
            });
        }
        self.content.extend_from_slice(bytes);
        Ok(())
    }

    /// Hands the content off (the sink owns it from here); the unit keeps a new empty buffer of
    /// the same bound for reuse, so the hand-off of a product allocates once per product.
    pub fn take_content(&mut self) -> Vec<u8> {
        std::mem::replace(&mut self.content, Vec::with_capacity(self.bound))
    }

    /// Empties the unit for reuse.
    pub fn clear(&mut self) {
        self.name.clear();
        self.kind.clear();
        self.content.clear();
        self.complete = false;
        self.header = UnitHeader::default();
    }
}

/// Any data unit, as a pipeline link carries it.
#[derive(Clone, Debug)]
pub enum Unit {
    /// Native-format IQ blocks from acquisition (the source).
    Iq(IqBlock),
    /// Complex samples or symbols in the working format.
    Complex(ComplexUnit),
    /// Real samples.
    Real(RealUnit),
    /// Soft bit decisions.
    SoftBits(SoftBitsUnit),
    /// Hard bits.
    Bits(BitsUnit),
    /// Frames.
    Frame(FrameUnit),
    /// Packets.
    Packet(PacketUnit),
    /// Files and products.
    File(FileUnit),
}

/// The kinds of [`Unit`], in the order of the link data kinds of `swr-plugin`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UnitKind {
    /// [`Unit::Iq`].
    Iq,
    /// [`Unit::Complex`].
    Complex,
    /// [`Unit::Real`].
    Real,
    /// [`Unit::SoftBits`].
    SoftBits,
    /// [`Unit::Bits`].
    Bits,
    /// [`Unit::Frame`].
    Frame,
    /// [`Unit::Packet`].
    Packet,
    /// [`Unit::File`].
    File,
}

impl Unit {
    /// The kind of the unit.
    #[must_use]
    pub fn kind(&self) -> UnitKind {
        match self {
            Self::Iq(_) => UnitKind::Iq,
            Self::Complex(_) => UnitKind::Complex,
            Self::Real(_) => UnitKind::Real,
            Self::SoftBits(_) => UnitKind::SoftBits,
            Self::Bits(_) => UnitKind::Bits,
            Self::Frame(_) => UnitKind::Frame,
            Self::Packet(_) => UnitKind::Packet,
            Self::File(_) => UnitKind::File,
        }
    }

    /// The header (for an IQ block, built from its metadata).
    #[must_use]
    pub fn header(&self) -> UnitHeader {
        match self {
            Self::Iq(block) => {
                let metadata = block.metadata();
                UnitHeader {
                    sequence: metadata.sequence,
                    time: metadata.monotonic_time,
                    discontinuity: metadata.discontinuity,
                    gap: None,
                    quality: Quality::default(),
                }
            }
            Self::Complex(u) => u.header,
            Self::Real(u) => u.header,
            Self::SoftBits(u) => u.header,
            Self::Bits(u) => u.header,
            Self::Frame(u) => u.header,
            Self::Packet(u) => u.header,
            Self::File(u) => u.header,
        }
    }

    /// Mutable header; `None` for an IQ block, whose metadata is fixed by acquisition.
    pub fn header_mut(&mut self) -> Option<&mut UnitHeader> {
        match self {
            Self::Iq(_) => None,
            Self::Complex(u) => Some(&mut u.header),
            Self::Real(u) => Some(&mut u.header),
            Self::SoftBits(u) => Some(&mut u.header),
            Self::Bits(u) => Some(&mut u.header),
            Self::Frame(u) => Some(&mut u.header),
            Self::Packet(u) => Some(&mut u.header),
            Self::File(u) => Some(&mut u.header),
        }
    }

    /// Size of the content, in elements (samples, symbols, bits) or bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            Self::Iq(b) => b.len(),
            Self::Complex(u) => u.data().len(),
            Self::Real(u) => u.data().len(),
            Self::SoftBits(u) => u.data().len(),
            Self::Bits(u) => u.len(),
            Self::Frame(u) => u.data().len(),
            Self::Packet(u) => u.payload().len(),
            Self::File(u) => u.content().len(),
        }
    }

    /// Whether the content is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Empties the unit for reuse; an IQ block cannot be reused by a stage and is left as is.
    pub fn clear(&mut self) {
        match self {
            Self::Iq(_) => {}
            Self::Complex(u) => u.clear(),
            Self::Real(u) => u.clear(),
            Self::SoftBits(u) => u.clear(),
            Self::Bits(u) => u.clear(),
            Self::Frame(u) => u.clear(),
            Self::Packet(u) => u.clear(),
            Self::File(u) => u.clear(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlockPool, Cs16};

    #[test]
    fn file_units_have_their_own_larger_bound_and_the_others_keep_theirs() {
        // ADR-022: 32 MiB for file units, 16 MiB for every other unit.
        assert!(FileUnit::with_bound(MAX_FILE_UNIT_BOUND).is_ok());
        assert_eq!(
            FileUnit::with_bound(MAX_FILE_UNIT_BOUND + 1).err(),
            Some(UnitError::InvalidBound(MAX_FILE_UNIT_BOUND + 1))
        );
        assert_eq!(
            FileUnit::with_bound(0).err(),
            Some(UnitError::InvalidBound(0))
        );
        for bound in [MAX_UNIT_BOUND + 1, MAX_FILE_UNIT_BOUND] {
            assert!(ComplexUnit::with_bound(bound).is_err());
            assert!(RealUnit::with_bound(bound).is_err());
            assert!(SoftBitsUnit::with_bound(bound).is_err());
            assert!(BitsUnit::with_bound(bound).is_err());
            assert!(FrameUnit::with_bound(bound).is_err());
            assert!(PacketUnit::with_bound(bound).is_err());
        }
    }

    #[test]
    fn bounds_are_enforced_without_growing() {
        assert_eq!(
            ComplexUnit::with_bound(0).err(),
            Some(UnitError::InvalidBound(0))
        );
        assert!(RealUnit::with_bound(MAX_UNIT_BOUND + 1).is_err());
        let mut unit = RealUnit::with_bound(4).unwrap_or_else(|_| unreachable!());
        let capacity = unit.data.capacity();
        unit.extend(&[1.0, 2.0, 3.0])
            .unwrap_or_else(|_| unreachable!());
        assert_eq!(
            unit.extend(&[4.0, 5.0]),
            Err(UnitError::TooLarge {
                requested: 5,
                bound: 4
            })
        );
        assert_eq!(unit.data(), [1.0, 2.0, 3.0]);
        assert_eq!(unit.data.capacity(), capacity);
        unit.header.discontinuity = true;
        unit.clear();
        assert!(unit.data().is_empty() && !unit.header.discontinuity);
    }

    #[test]
    fn bits_pack_msb_first_within_their_bound() {
        let mut bits = BitsUnit::with_bound(10).unwrap_or_else(|_| unreachable!());
        for b in [
            true, false, true, true, false, false, false, false, true, true,
        ] {
            bits.push(b).unwrap_or_else(|_| unreachable!());
        }
        assert_eq!(bits.bytes(), [0b1011_0000, 0b1100_0000]);
        assert_eq!(bits.bit(8), Some(true));
        assert_eq!(bits.bit(10), None);
        assert!(bits.push(true).is_err());
        assert_eq!(bits.len(), 10);
    }

    #[test]
    fn frames_packets_and_files_are_bounded() {
        let mut frame = FrameUnit::with_bound(4).unwrap_or_else(|_| unreachable!());
        assert!(frame.set(&[1, 2, 3, 4, 5]).is_err());
        frame.set(&[1, 2, 3, 4]).unwrap_or_else(|_| unreachable!());
        frame.data_mut()[0] = 9;
        assert_eq!(frame.data(), [9, 2, 3, 4]);
        let mut packet = PacketUnit::with_bound(3).unwrap_or_else(|_| unreachable!());
        packet.extend(&[1, 2]).unwrap_or_else(|_| unreachable!());
        assert!(packet.extend(&[3, 4]).is_err());
        assert_eq!(packet.payload(), [1, 2]);
        let mut file = FileUnit::with_bound(8).unwrap_or_else(|_| unreachable!());
        for bad in ["", "../etc", "a/b", ".hidden", "x y"] {
            assert_eq!(
                file.set_name(bad, "image"),
                Err(UnitError::InvalidName),
                "{bad}"
            );
        }
        file.set_name("ch13.lrit", "image")
            .unwrap_or_else(|_| unreachable!());
        file.extend(b"abc").unwrap_or_else(|_| unreachable!());
        assert!(file.extend(b"123456").is_err());
        assert_eq!(file.take_content(), b"abc");
        assert_eq!(file.content().len(), 0);
        assert_eq!(file.name(), "ch13.lrit");
    }

    #[test]
    fn the_header_of_an_iq_block_comes_from_its_metadata() {
        let pool = BlockPool::<Cs16>::new(1, 4).unwrap_or_else(|_| unreachable!());
        let mut block = pool.try_acquire().unwrap_or_else(|_| unreachable!());
        {
            let mut writer = block.write();
            writer.set_len(4).unwrap_or_else(|_| unreachable!());
            writer.metadata_mut().sequence = 9;
            writer.metadata_mut().discontinuity = true;
        }
        let mut unit = Unit::Iq(IqBlock::from(block.freeze()));
        assert_eq!(unit.kind(), UnitKind::Iq);
        assert_eq!(unit.header().sequence, 9);
        assert!(unit.header().discontinuity);
        assert!(unit.header_mut().is_none());
        assert_eq!(unit.len(), 4);
        let mut complex =
            Unit::Complex(ComplexUnit::with_bound(2).unwrap_or_else(|_| unreachable!()));
        if let Some(header) = complex.header_mut() {
            header.sequence = 3;
        }
        assert_eq!(complex.header().sequence, 3);
        assert!(complex.is_empty());
    }
}
