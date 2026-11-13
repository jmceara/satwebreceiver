// SPDX-License-Identifier: GPL-3.0-or-later

//! The stage contract (task 068, `docs/modules/swr-plugin.md#stage-contract`): what every pipeline
//! stage implements, the outcomes of its calls, the output it writes into, port compatibility and
//! contract versioning. Stages are synchronous and block-based: called by the engine's threads,
//! they create no thread, do no blocking I/O, take no lock shared with acquisition, and neither
//! allocate nor log per unit in steady state (outputs come from the spares the engine recycles).

use std::fmt;

use swr_core::{SampleFormat, Unit, UnitKind};

use crate::pipeline::DataKind;

/// A version of the stage contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContractVersion {
    /// Incompatible changes.
    pub major: u32,
    /// Compatible additions.
    pub minor: u32,
}

/// The stage contract this crate defines.
/// Version 1.1 added [`Stage::status`] with a default (task 071); version 1.2 added
/// [`Outcome::Recoverable`] (task 072); version 1.3 added the well-known counters,
/// [`Stage::well_known`] and [`Stage::known_counters`] with defaults (task 073); version 1.4 added
/// the frame synchronization keys of [`WellKnown`] (task 079). A stage built against an earlier
/// minor version keeps working unchanged: it never returns the new outcome and declares no
/// well-known counter (or only those of its version). Version 1.5 added the in-band loss marker
/// `UnitHeader::gap` of `swr-core` (task 081): a stage of an earlier minor version leaves it
/// `None` and never reads it.
pub const STAGE_CONTRACT: ContractVersion = ContractVersion { major: 1, minor: 5 };

/// Why a stage's contract version is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContractMismatch {
    /// Another major version: built against an incompatible contract.
    Major {
        /// Version the stage declares.
        declared: ContractVersion,
        /// Version of the engine.
        supported: ContractVersion,
    },
    /// A newer minor version than the engine knows: it may use additions the engine lacks.
    NewerMinor {
        /// Version the stage declares.
        declared: ContractVersion,
        /// Version of the engine.
        supported: ContractVersion,
    },
}

impl fmt::Display for ContractMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Major {
                declared,
                supported,
            } => write!(
                f,
                "the stage was built for contract {}.{}, the engine supports {}.x",
                declared.major, declared.minor, supported.major
            ),
            Self::NewerMinor {
                declared,
                supported,
            } => write!(
                f,
                "the stage needs contract {}.{}, the engine supports up to {}.{}",
                declared.major, declared.minor, supported.major, supported.minor
            ),
        }
    }
}

/// Checks a stage's declared contract version against [`STAGE_CONTRACT`].
///
/// # Errors
///
/// [`ContractMismatch`] for another major version or a newer minor version.
pub fn check_contract(declared: ContractVersion) -> Result<(), ContractMismatch> {
    let supported = STAGE_CONTRACT;
    if declared.major != supported.major {
        Err(ContractMismatch::Major {
            declared,
            supported,
        })
    } else if declared.minor > supported.minor {
        Err(ContractMismatch::NewerMinor {
            declared,
            supported,
        })
    } else {
        Ok(())
    }
}

/// The unit kind that carries a link data kind.
#[must_use]
pub fn unit_kind(kind: DataKind) -> UnitKind {
    match kind {
        DataKind::Iq => UnitKind::Iq,
        DataKind::Complex => UnitKind::Complex,
        DataKind::Real => UnitKind::Real,
        DataKind::SoftSymbols => UnitKind::SoftBits,
        DataKind::Bits => UnitKind::Bits,
        DataKind::Frames => UnitKind::Frame,
        DataKind::Packets => UnitKind::Packet,
        DataKind::Products => UnitKind::File,
    }
}

/// Format attributes of a port, beyond its data kind. `None` is "any" on an input and "not known
/// before run time" on an output.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PortAttributes {
    /// Native sample format of IQ blocks.
    pub sample_format: Option<SampleFormat>,
    /// Fixed size of every unit (frame length in bytes, block length in samples).
    pub unit_size: Option<usize>,
}

/// Why two ports cannot be linked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortMismatch {
    /// Different data kinds.
    Kind {
        /// Kind given.
        from: DataKind,
        /// Kind taken.
        to: DataKind,
    },
    /// Both declare a sample format, and they differ.
    SampleFormat,
    /// Both declare a unit size, and they differ.
    UnitSize,
}

/// Whether an output (`from`) can feed an input (`to`): the same data kind, and every attribute
/// both declare equal. An attribute only one side declares is checked at run time.
///
/// # Errors
///
/// The first [`PortMismatch`] found.
pub fn compatible(
    from: (DataKind, PortAttributes),
    to: (DataKind, PortAttributes),
) -> Result<(), PortMismatch> {
    if from.0 != to.0 {
        return Err(PortMismatch::Kind {
            from: from.0,
            to: to.0,
        });
    }
    if matches!((from.1.sample_format, to.1.sample_format), (Some(a), Some(b)) if a != b) {
        return Err(PortMismatch::SampleFormat);
    }
    if matches!((from.1.unit_size, to.1.unit_size), (Some(a), Some(b)) if a != b) {
        return Err(PortMismatch::UnitSize);
    }
    Ok(())
}

/// One port of a stage as the stage declares it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortSpec {
    /// Data kind.
    pub kind: DataKind,
    /// Format attributes.
    pub attributes: PortAttributes,
    /// Largest unit on this port (elements or bytes): the producer never exceeds it; the bounds
    /// of the units it allocates.
    pub max_unit: usize,
}

/// What a stage is.
#[derive(Clone, Debug, PartialEq)]
pub struct StageInfo {
    /// Stage kind identifier (`<plugin>.<stage>`).
    pub kind: String,
    /// Name shown to the operator.
    pub name: String,
    /// Version of the stage.
    pub version: crate::pipeline::Version,
    /// Stage contract the stage was built against.
    pub contract: ContractVersion,
    /// Its input; `None` for none.
    pub input: Option<PortSpec>,
    /// Its output; `None` for none.
    pub output: Option<PortSpec>,
    /// Most units it writes for one input unit (the engine keeps that much room).
    pub max_outputs_per_input: usize,
}

/// An error a stage reports: a recoverable or a fatal failure (task 072,
/// `docs/modules/swr-pipeline.md#error-management`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StageError {
    /// Stable code, `<plugin>.<snake_case>` or `pipeline.<snake_case>`.
    pub code: &'static str,
    /// Safe message.
    pub message: &'static str,
}

/// The outcome of a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The input was consumed; outputs, if any, are written.
    Processed,
    /// The input was consumed and kept; more is needed before an output.
    NeedsMoreInput,
    /// The output has no room: the engine drains it and calls again with the same input; the
    /// stage continues where it stopped.
    OutputFull,
    /// The input (or part of it) was invalid and dropped, counted; processing continues.
    DataError {
        /// Invalid items found.
        count: u32,
    },
    /// The stage's own state is inconsistent but a reset makes it usable (contract 1.2): the
    /// engine resets the stage, counts the failure, marks a discontinuity on its next output and
    /// goes on with the next input. The input is not given again.
    Recoverable(StageError),
    /// The stage cannot continue: the run ends and the engine's recovery policy applies.
    Fatal(StageError),
}

/// A value of a stage parameter (descriptors and validation: task 069).
#[derive(Clone, Debug, PartialEq)]
pub enum ParameterValue {
    /// On or off.
    Bool(bool),
    /// A whole number.
    Integer(i64),
    /// A real number.
    Float(f64),
    /// A text.
    Text(String),
}

/// Why a parameter change was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParameterError {
    /// The stage has no such parameter.
    Unknown,
    /// The value is not accepted, with the reason.
    Rejected(&'static str),
}

/// Counters a stage reports.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StageCounters {
    /// Units taken.
    pub units_in: u64,
    /// Units written.
    pub units_out: u64,
    /// Invalid items dropped.
    pub data_errors: u64,
}

/// A counter with a fixed key that any stage may publish (contract 1.3, task 073), so that the
/// interface shows it without knowing the protocol. A stage declares the keys it counts
/// ([`Stage::well_known`]); a key that no stage of a running pipeline declares is absent, never
/// zero. Adding a key is a compatible change of the contract (a new minor version).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum WellKnown {
    /// Packets received complete and valid.
    PacketsReceived,
    /// Packets known to be missing (gaps in their sequence).
    PacketsLost,
    /// Units the decoder could not decode (uncorrectable codewords, invalid frames).
    DecodingErrors,
    /// Files reconstructed from their packets.
    FilesReconstructed,
    /// Images received.
    ImagesReceived,
    /// Frames delivered by a frame synchronizer (contract 1.4).
    FramesSynchronized,
    /// Times a frame synchronizer lost its lock (contract 1.4).
    SyncLosses,
    /// Markers found away from where the lock expected them, re-aligning the frames (contract 1.4).
    SyncSlips,
    /// Markers accepted with at least one symbol in error (contract 1.4).
    MarkersWithErrors,
}

impl WellKnown {
    /// Every key of this contract version, in the order of [`KnownCounters`].
    pub const ALL: [Self; 9] = [
        Self::PacketsReceived,
        Self::PacketsLost,
        Self::DecodingErrors,
        Self::FilesReconstructed,
        Self::ImagesReceived,
        Self::FramesSynchronized,
        Self::SyncLosses,
        Self::SyncSlips,
        Self::MarkersWithErrors,
    ];

    /// Stable key.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::PacketsReceived => "packets_received",
            Self::PacketsLost => "packets_lost",
            Self::DecodingErrors => "decoding_errors",
            Self::FilesReconstructed => "files_reconstructed",
            Self::ImagesReceived => "images_received",
            Self::FramesSynchronized => "frames_synchronized",
            Self::SyncLosses => "sync_losses",
            Self::SyncSlips => "sync_slips",
            Self::MarkersWithErrors => "markers_with_errors",
        }
    }

    /// Unit of the count.
    #[must_use]
    pub fn unit(self) -> &'static str {
        match self {
            Self::PacketsReceived | Self::PacketsLost => "packets",
            Self::DecodingErrors => "errors",
            Self::FilesReconstructed => "files",
            Self::ImagesReceived => "images",
            Self::FramesSynchronized | Self::MarkersWithErrors => "frames",
            Self::SyncLosses => "losses",
            Self::SyncSlips => "slips",
        }
    }

    /// The key named `key`.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.key() == key)
    }

    fn index(self) -> usize {
        match self {
            Self::PacketsReceived => 0,
            Self::PacketsLost => 1,
            Self::DecodingErrors => 2,
            Self::FilesReconstructed => 3,
            Self::ImagesReceived => 4,
            Self::FramesSynchronized => 5,
            Self::SyncLosses => 6,
            Self::SyncSlips => 7,
            Self::MarkersWithErrors => 8,
        }
    }
}

/// A value for each well-known counter, absent unless set: a fixed array, never allocated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KnownCounters {
    values: [Option<u64>; 9],
}

impl KnownCounters {
    /// Sets the value of `key`.
    pub fn set(&mut self, key: WellKnown, value: u64) {
        self.values[key.index()] = Some(value);
    }

    /// The value of `key`, if set.
    #[must_use]
    pub fn get(&self, key: WellKnown) -> Option<u64> {
        self.values[key.index()]
    }

    /// Adds `value` to `key` (an absent key becomes `value`).
    pub fn add(&mut self, key: WellKnown, value: u64) {
        let slot = &mut self.values[key.index()];
        *slot = Some(slot.unwrap_or(0).saturating_add(value));
    }

    /// Every key with its value, in the order of [`WellKnown::ALL`].
    pub fn iter(&self) -> impl Iterator<Item = (WellKnown, Option<u64>)> + '_ {
        WellKnown::ALL.into_iter().map(|k| (k, self.get(k)))
    }

    /// Whether no key is set.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.iter().all(Option::is_none)
    }
}

/// The condition a stage reports about its signal (contract 1.1), read by the engine at a low rate
/// to derive the stage's state (task 071). Only measured conditions: never an estimate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum StageStatus {
    /// Nothing to report (also every stage without a notion of lock).
    #[default]
    Nominal,
    /// The stage tracks a signal (carrier, symbol timing, frame sync) and has lost it.
    LockLost,
}

/// Where a stage writes its outputs: a bounded list of produced units and a list of spare units
/// the engine recycles, so that steady state allocates nothing. Allocated once by the engine.
#[derive(Debug)]
pub struct Output {
    produced: Vec<Unit>,
    spares: Vec<Unit>,
    discontinuity: bool,
}

impl Output {
    /// An output for at most `capacity` produced units and as many spares.
    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            produced: Vec::with_capacity(capacity),
            spares: Vec::with_capacity(capacity),
            discontinuity: false,
        }
    }

    /// Room left for produced units.
    #[must_use]
    pub fn room(&self) -> usize {
        self.produced.capacity() - self.produced.len()
    }

    /// A spare unit of `kind`, emptied, when the engine recycled one; `None` otherwise (the stage
    /// then allocates one of its declared bound: this happens only while the pipeline warms up).
    pub fn spare(&mut self, kind: UnitKind) -> Option<Unit> {
        let index = self.spares.iter().position(|u| u.kind() == kind)?;
        let mut unit = self.spares.swap_remove(index);
        unit.clear();
        Some(unit)
    }

    /// Marks the next produced unit as a discontinuity: a stage calls it when its input carried
    /// the marker (or when it lost synchronization), so the marker travels downstream.
    pub fn mark_discontinuity(&mut self) {
        self.discontinuity = true;
    }

    /// Writes a unit; the pending discontinuity marker goes onto it. Returns the unit back when
    /// there is no room (the stage then returns [`Outcome::OutputFull`]), `None` when written.
    #[must_use]
    pub fn push(&mut self, mut unit: Unit) -> Option<Unit> {
        if self.room() == 0 {
            return Some(unit);
        }
        if std::mem::take(&mut self.discontinuity)
            && let Some(header) = unit.header_mut()
        {
            header.discontinuity = true;
        }
        self.produced.push(unit);
        None
    }

    /// The units produced so far, removed (engine side).
    pub fn drain(&mut self) -> std::vec::Drain<'_, Unit> {
        self.produced.drain(..)
    }

    /// Gives a consumed unit back for reuse (engine side); dropped when the spares are full or it
    /// is an IQ block (those return to their pool).
    pub fn recycle(&mut self, unit: Unit) {
        if unit.kind() != UnitKind::Iq && self.spares.len() < self.spares.capacity() {
            self.spares.push(unit);
        }
    }
}

/// A pipeline stage.
pub trait Stage: Send {
    /// What the stage is.
    fn info(&self) -> &StageInfo;

    /// Processes one input unit, writing its outputs.
    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome;

    /// End of stream: writes what the stage still holds. Calling it again writes nothing.
    fn flush(&mut self, output: &mut Output) -> Outcome;

    /// Back to the state of a new instance (after a discontinuity the engine cannot bridge, or a
    /// restart).
    fn reset(&mut self);

    /// Applies a parameter change already validated against the stage's descriptors (task 069).
    ///
    /// # Errors
    ///
    /// [`ParameterError`] when the stage does not accept it.
    fn apply(&mut self, name: &str, value: &ParameterValue) -> Result<(), ParameterError>;

    /// Counters since construction or the last reset.
    fn counters(&self) -> StageCounters;

    /// The condition of the stage (contract 1.1). Called by the engine at a low rate, at a batch
    /// boundary, never per unit; cheap and without side effect. The default reports nothing.
    fn status(&self) -> StageStatus {
        StageStatus::Nominal
    }

    /// The well-known counters the stage counts (contract 1.3, task 073); fixed for the life of
    /// the stage. The default declares none.
    fn well_known(&self) -> &'static [WellKnown] {
        &[]
    }

    /// Writes the current value of each declared well-known counter into `out` (contract 1.3):
    /// counted since construction or the last reset, like [`Stage::counters`]. Called by the
    /// engine at a low rate, at a batch boundary, never per unit; cheap, without side effect and
    /// without allocation. Keys the stage did not declare are ignored. The default writes nothing.
    fn known_counters(&self, out: &mut KnownCounters) {
        let _ = out;
    }
}

#[cfg(test)]
mod tests {
    use swr_core::{ComplexUnit, FrameUnit};

    use super::*;

    #[test]
    fn well_known_keys_are_stable_and_absent_unless_set() {
        let keys: Vec<&str> = WellKnown::ALL.iter().map(|k| k.key()).collect();
        assert_eq!(
            keys,
            [
                "packets_received",
                "packets_lost",
                "decoding_errors",
                "files_reconstructed",
                "images_received",
                "frames_synchronized",
                "sync_losses",
                "sync_slips",
                "markers_with_errors"
            ]
        );
        for key in WellKnown::ALL {
            assert_eq!(WellKnown::from_key(key.key()), Some(key));
            assert_ne!(key.unit(), "");
        }
        assert_eq!(WellKnown::from_key("bytes"), None);
        let mut counters = KnownCounters::default();
        assert!(counters.is_empty());
        assert!(counters.iter().all(|(_, v)| v.is_none()));
        counters.set(WellKnown::PacketsLost, 0);
        counters.add(WellKnown::ImagesReceived, 2);
        counters.add(WellKnown::ImagesReceived, 3);
        assert_eq!(counters.get(WellKnown::PacketsLost), Some(0));
        assert_eq!(counters.get(WellKnown::ImagesReceived), Some(5));
        assert_eq!(counters.get(WellKnown::PacketsReceived), None);
    }

    #[test]
    fn contract_versions_are_negotiated() {
        assert!(check_contract(STAGE_CONTRACT).is_ok());
        assert!(check_contract(ContractVersion { major: 1, minor: 0 }).is_ok());
        let major = check_contract(ContractVersion { major: 2, minor: 0 }).unwrap_err();
        assert!(matches!(major, ContractMismatch::Major { .. }));
        assert!(major.to_string().contains("2.0"));
        assert!(matches!(
            check_contract(ContractVersion { major: 1, minor: 7 }),
            Err(ContractMismatch::NewerMinor { .. })
        ));
    }

    #[test]
    fn ports_are_compatible_by_kind_and_declared_attributes() {
        let frames = |size| {
            (
                DataKind::Frames,
                PortAttributes {
                    unit_size: size,
                    ..PortAttributes::default()
                },
            )
        };
        assert!(compatible(frames(Some(1024)), frames(Some(1024))).is_ok());
        assert!(compatible(frames(None), frames(Some(1024))).is_ok());
        assert_eq!(
            compatible(frames(Some(892)), frames(Some(1024))),
            Err(PortMismatch::UnitSize)
        );
        assert!(matches!(
            compatible(frames(None), (DataKind::Packets, PortAttributes::default())),
            Err(PortMismatch::Kind { .. })
        ));
        let iq = |format| {
            (
                DataKind::Iq,
                PortAttributes {
                    sample_format: Some(format),
                    unit_size: None,
                },
            )
        };
        assert_eq!(
            compatible(iq(SampleFormat::Cu8), iq(SampleFormat::Cs16)),
            Err(PortMismatch::SampleFormat)
        );
        for kind in DataKind::ALL {
            let _ = unit_kind(kind);
        }
        assert_eq!(unit_kind(DataKind::Products), UnitKind::File);
    }

    #[test]
    fn the_output_is_bounded_recycles_and_carries_the_discontinuity() {
        let mut output = Output::with_capacity(2);
        assert!(output.spare(UnitKind::Frame).is_none());
        output.mark_discontinuity();
        let frame = Unit::Frame(FrameUnit::with_bound(8).unwrap_or_else(|_| unreachable!()));
        assert!(output.push(frame).is_none());
        let complex = Unit::Complex(ComplexUnit::with_bound(8).unwrap_or_else(|_| unreachable!()));
        assert!(output.push(complex).is_none());
        assert_eq!(output.room(), 0);
        let extra = Unit::Complex(ComplexUnit::with_bound(8).unwrap_or_else(|_| unreachable!()));
        assert!(output.push(extra).is_some());
        let drained: Vec<Unit> = output.drain().collect();
        assert!(drained[0].header().discontinuity);
        assert!(!drained[1].header().discontinuity);
        for unit in drained {
            output.recycle(unit);
        }
        let mut reused = output
            .spare(UnitKind::Frame)
            .unwrap_or_else(|| unreachable!());
        assert!(reused.is_empty() && !reused.header().discontinuity);
        if let Unit::Frame(frame) = &mut reused {
            assert_eq!(frame.bound(), 8);
        }
    }
}
