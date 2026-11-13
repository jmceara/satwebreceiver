// SPDX-License-Identifier: GPL-3.0-or-later

//! GOES-R HRIT plugin (layer 3, `docs/modules/swr-plugin-goes-hrit.md`). Delivered: the typed
//! protocol parameter set of the physical layer ([`protocol`], rows of
//! `docs/protocols/goes-hrit.md`) and the demodulator stages, IQ to soft symbols ([`demod`],
//! task 078), frame synchronization, soft symbols to aligned frames ([`frame_sync`], task 079), and
//! error correction, frames to corrected VCDUs ([`error_correction`], task 080), frame and packet
//! decoding and LRIT/HRIT file reconstruction with the product handler contract (tasks 081–083),
//! and the EMWIN handler ([`emwin`], task 084) with the shared product output ([`product`]). The
//! plugin metadata comes with task 168; until task 168 registers it, the application does not know
//! this crate.

pub mod demod;
pub mod emwin;
pub mod error_correction;
pub mod file_reconstruction;
pub mod frame_decoding;
pub mod frame_sync;
pub mod lrit;
pub mod packet_reconstruction;
pub mod product;
pub mod protocol;
pub mod report;

/// Plugin identifier, also the prefix of its stage kinds (`goes-hrit.<stage>`).
pub const PLUGIN_ID: &str = "goes-hrit";

/// Error codes of this crate, namespaced and never reused.
pub const ERROR_CODES: &[&str] = &["goes_hrit.stage_build_failed"];
