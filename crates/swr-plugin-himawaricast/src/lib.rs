// SPDX-License-Identifier: GPL-3.0-or-later

//! `HimawariCast` plugin (layer 3, `docs/modules/swr-plugin-himawaricast.md`, epic 178). Delivered by
//! task 369: the typed protocol rows ([`protocol`], rows of `docs/protocols/himawaricast.md`), the
//! datagrams of the broadcast and the files they carry ([`fazzt`]), and the decompression of those
//! files ([`bzip2`]).

pub mod bzip2;
pub mod fazzt;
pub mod protocol;

/// Plugin identifier, also the prefix of its stage kinds (`himawaricast.<stage>`).
pub const PLUGIN_ID: &str = "himawaricast";
