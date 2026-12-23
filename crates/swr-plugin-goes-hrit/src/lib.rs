// SPDX-License-Identifier: GPL-3.0-or-later

//! GOES-R HRIT plugin (layer 3, `docs/modules/swr-plugin-goes-hrit.md`). Delivered: the typed
//! protocol parameter set of the physical layer ([`protocol`], rows of
//! `docs/protocols/goes-hrit.md`) and the demodulator stages, IQ to soft symbols ([`demod`],
//! task 078), frame synchronization, soft symbols to aligned frames ([`frame_sync`], task 079), and
//! error correction, frames to corrected VCDUs ([`error_correction`], task 080), frame and packet
//! decoding and LRIT/HRIT file reconstruction with the product handler contract (tasks 081–083),
//! the EMWIN handler ([`emwin`], task 084) with the shared product output ([`product`]), the text
//! and message handler ([`text`], task 169) with the raw delivery of the kinds whose content format
//! is not documented ([`unhandled`]), the image handler ([`image`], task 085) with the lossless PNG
//! encoder of `swr-plugin` ([`png`], re-exported), the choice of the kinds stored ([`selection`], task 255), and the plugin metadata, its pipeline definition and its stage factories ([`plugin`], task 168),
//! which the composition root registers.

pub mod bulletin;
pub mod dcs;
pub mod dcs_hub;
pub mod decompression;
pub mod demod;
pub mod emwin;
pub mod error_correction;
pub mod file_reconstruction;
pub mod frame_decoding;
pub mod frame_sync;
pub mod geo;
pub mod image;
mod image_encoder;
pub mod lrit;
pub mod packet_reconstruction;
pub mod plugin;
pub use swr_plugin::png;
pub mod product;
pub mod protocol;
pub mod report;
pub mod selection;
pub mod text;
pub mod unhandled;

pub use plugin::{GoesHritPlugin, PIPELINE_ID, Reports, stage_factories, stage_factories_with};
pub use selection::{Selection, SelectionSource, StoredKind};

/// Plugin identifier, also the prefix of its stage kinds (`goes-hrit.<stage>`).
pub const PLUGIN_ID: &str = "goes-hrit";

/// The product catalog of this plugin (task 218): the product kinds and the ABI channels it produces, in
/// the format `swr-product-catalog/1` parsed by `swr-image` (this crate does not depend on it).
pub const PRODUCT_CATALOG: &str = include_str!("../catalog/goes-r-hrit.json");

/// Error codes of this crate, namespaced and never reused.
pub const ERROR_CODES: &[&str] = &["goes_hrit.stage_build_failed"];
