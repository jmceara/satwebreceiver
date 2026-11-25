// SPDX-License-Identifier: GPL-3.0-or-later

//! Meteor-M LRPT plugin (layer 3, `docs/modules/swr-plugin-meteor-lrpt.md`, epic 182). Delivered
//! by task 289: the typed protocol parameter set of the link ([`protocol`], rows of
//! `docs/protocols/meteor-lrpt.md`), the demodulator, IQ to soft symbols ([`demod`]), and the link
//! decoder, soft symbols to corrected frames with quality metrics ([`link`]). Packets and images
//! are task 290; the plugin metadata, pipelines and registration are task 291.

pub mod demod;
pub mod link;
pub mod protocol;

/// Plugin identifier, also the prefix of its stage kinds (`meteor-lrpt.<stage>`).
pub const PLUGIN_ID: &str = "meteor-lrpt";

/// Error codes of this crate, namespaced and never reused.
pub const ERROR_CODES: &[&str] = &["meteor_lrpt.invalid_configuration"];
