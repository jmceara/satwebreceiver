// SPDX-License-Identifier: GPL-3.0-or-later

//! GOES-R HRIT plugin (layer 3, `docs/modules/swr-plugin-goes-hrit.md`). Delivered: the typed
//! protocol parameter set of the physical layer ([`protocol`], rows of
//! `docs/protocols/goes-hrit.md`) and the demodulator stages, IQ to soft symbols ([`demod`],
//! task 078). Frame synchronization, decoding and the plugin metadata come with tasks 079–083 and
//! 168; until task 168 registers it, the application does not know this crate.

pub mod demod;
pub mod protocol;

/// Plugin identifier, also the prefix of its stage kinds (`goes-hrit.<stage>`).
pub const PLUGIN_ID: &str = "goes-hrit";

/// Error codes of this crate, namespaced and never reused.
pub const ERROR_CODES: &[&str] = &["goes_hrit.stage_build_failed"];
