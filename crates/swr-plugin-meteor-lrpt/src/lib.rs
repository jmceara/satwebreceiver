// SPDX-License-Identifier: GPL-3.0-or-later

//! Meteor-M LRPT plugin (layer 3, `docs/modules/swr-plugin-meteor-lrpt.md`, epic 182). Delivered
//! by task 289: the typed protocol parameter set of the link ([`protocol`], rows of
//! `docs/protocols/meteor-lrpt.md`), the demodulator, IQ to soft symbols ([`demod`]), and the link
//! decoder, soft symbols to corrected frames with quality metrics ([`link`]). Delivered by task
//! 290: corrected frames to source packets ([`packets`]), the MSU-MR segment decompression
//! ([`msumr`]) and the channel images of a pass with their gaps ([`image`]). Delivered by task
//! 291: the stage adapters ([`stages`]) with their report cells ([`report`]) and the plugin
//! metadata, pipeline definition and stage factories ([`plugin`]), which the composition root
//! registers. Delivered by task 302: the channel images of a pass as PNG products with their
//! records ([`pass_image`]) and the product catalog ([`PRODUCT_CATALOG`]).

pub mod demod;
pub mod image;
pub mod link;
pub mod msumr;
pub mod packets;
pub mod pass_image;
pub mod plugin;
pub mod protocol;
pub mod report;
pub mod stages;

pub use plugin::{MeteorLrptPlugin, PIPELINE_ID, Reports, stage_factories};

/// Plugin identifier, also the prefix of its stage kinds (`meteor-lrpt.<stage>`).
pub const PLUGIN_ID: &str = "meteor-lrpt";

/// The product catalog of the plugin (task 302, format `swr-product-catalog/1`): the product
/// kinds it delivers. No MSU-MR channel is described: the wavelengths are not verified in the
/// project's protocol document, and a value that is not verified is left out.
pub const PRODUCT_CATALOG: &str = include_str!("../catalog/meteor-lrpt.json");

/// Error codes of this crate, namespaced and never reused.
pub const ERROR_CODES: &[&str] = &["meteor_lrpt.invalid_configuration"];
