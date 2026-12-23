// SPDX-License-Identifier: GPL-3.0-or-later

//! Decoder Engine (layer 3, `docs/modules/swr-decoder.md`): the channel layers shared by the
//! protocol plugins, generic over their parameters (no protocol value is written here).
//!
//! Delivered: frame synchronization on soft symbols with ambiguity resolution and a lock state
//! machine ([`sync`], task 079), the encoders that tell what a marker looks like on the channel
//! ([`code`]), and error correction (task 080): soft-decision Viterbi decoding ([`viterbi`]),
//! de-randomization ([`randomizer`]), interleaved Reed-Solomon with dual-basis symbols
//! ([`reed_solomon`]) and the concatenated decoder of a synchronized frame ([`correction`]);
//! transfer frames ([`frame`]), packets ([`packet`]), file assembly and LRIT headers
//! ([`transport`], [`lrit`]) (tasks 081–083); lossless Rice decoding of CCSDS 121.0 ([`rice`],
//! task 202).

mod acs;
pub mod code;
pub mod correction;
pub mod dvbs2;
mod error;
pub mod frame;
pub mod lrit;
pub mod mpegts;
pub mod packet;
pub mod randomizer;
pub mod reed_solomon;
pub mod rice;
pub mod sync;
pub mod transport;
pub mod viterbi;

pub use error::{DecoderError, ERROR_CODES};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate: `Not Implemented` until a decoder runs in the application
/// (task 168).
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-decoder",
        "Decoder Engine",
        3,
        StandardState::NotImplemented,
    )
}
