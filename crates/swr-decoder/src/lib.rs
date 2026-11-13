// SPDX-License-Identifier: GPL-3.0-or-later

//! Decoder Engine (layer 3, `docs/modules/swr-decoder.md`): the channel layers shared by the
//! protocol plugins, generic over their parameters (no protocol value is written here).
//!
//! Delivered: frame synchronization on soft symbols with ambiguity resolution and a lock state
//! machine ([`sync`], task 079), and the encoders that tell what a marker looks like on the channel
//! ([`code`]). Error correction, frames and packets follow (tasks 080–083).

pub mod code;
mod error;
pub mod sync;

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
