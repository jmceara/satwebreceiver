// SPDX-License-Identifier: GPL-3.0-or-later

//! `HimawariCast` plugin (layer 3, `docs/modules/swr-plugin-himawaricast.md`, epic 178). Delivered by
//! task 369: the typed protocol rows ([`protocol`], rows of `docs/protocols/himawaricast.md`), the
//! datagrams of the broadcast and the files they carry ([`fazzt`]), and the decompression of those
//! files ([`bzip2`]). Delivered by task 373: the image segments ([`segment`]), the images put together
//! from them and the other products with their records ([`images`]), and the product catalog
//! ([`PRODUCT_CATALOG`]).

pub mod bzip2;
pub mod fazzt;
pub mod images;
pub mod protocol;
pub mod segment;

/// Plugin identifier, also the prefix of its stage kinds (`himawaricast.<stage>`).
pub const PLUGIN_ID: &str = "himawaricast";

/// The product catalog of the plugin (format `swr-product-catalog/1`): the product kinds it delivers
/// and the bands of the imager.
pub const PRODUCT_CATALOG: &str = include_str!("../catalog/himawaricast.json");
