// SPDX-License-Identifier: GPL-3.0-or-later

//! `HimawariCast` plugin (layer 3, `docs/modules/swr-plugin-himawaricast.md`, epic 178). Delivered by
//! task 369: the typed protocol rows ([`protocol`], rows of `docs/protocols/himawaricast.md`), the
//! datagrams of the broadcast and the files they carry ([`fazzt`]), and the decompression of those
//! files ([`bzip2`]). Delivered by task 373: the image segments ([`segment`]), the images put together
//! from them and the other products with their records ([`images`]), and the product catalog
//! ([`PRODUCT_CATALOG`]). Delivered by task 374: the stage adapters ([`stages`]), the thread that makes
//! the products ([`worker`]) and the plugin metadata and pipeline ([`plugin`]).

pub mod bzip2;
pub mod fazzt;
pub mod images;
pub mod plugin;
pub mod protocol;
pub mod segment;
pub mod stages;
#[cfg(feature = "test-support")]
pub mod testing;
pub mod worker;

pub use plugin::{HimawariCastPlugin, PIPELINE_ID};
pub use stages::stage_factories;

/// Plugin identifier, also the prefix of its stage kinds (`himawaricast.<stage>`).
pub const PLUGIN_ID: &str = "himawaricast";

/// The product catalog of the plugin (format `swr-product-catalog/1`): the product kinds it delivers
/// and the bands of the imager.
pub const PRODUCT_CATALOG: &str = include_str!("../catalog/himawaricast.json");

/// Error codes of this crate, namespaced and never reused.
pub const ERROR_CODES: &[&str] = &[
    "himawaricast.invalid_configuration",
    "himawaricast.products_thread",
];
