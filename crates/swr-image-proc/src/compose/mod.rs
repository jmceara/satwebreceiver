// SPDX-License-Identifier: GPL-3.0-or-later

//! RGB composition (task 104): three grayscale channels of the same scan become one 8-bit colour
//! image. The multi-input counterpart of the chain: inputs are addressed by [`Role`] (red, green,
//! blue), a [`Recipe`] (data, schema version 1) says which channel feeds each role, what is done to it
//! before the merge and what is done to the result, [`match_sources`] decides from plain facts whether
//! three sources belong to the same observation, and [`compose`] makes the image.
//!
//! Like the rest of the crate it is pure: no file, no thread, no clock, no floating point; every step
//! is integer arithmetic, so the same inputs and recipe give the same octets on every platform. The
//! Image Manager supplies the images and the facts (this crate has no index) and stores the result as
//! a derived version with its three parents.

mod align;
mod engine;
mod examples;
mod matching;
mod recipe;
mod role;

pub(crate) use align::{compatible, resample};
pub use engine::{ComposeError, Inputs, Stage, compose, compose_with, compose_with_tables};
pub use examples::{EXAMPLE_NOTICE, Example, examples};
pub use matching::{
    Mismatch, MismatchReason, SCAN_TOLERANCE_SECONDS, SourceFacts, match_recipe,
    match_recipe_within, match_sources, same_channel,
};
pub use recipe::{
    DifferenceTerm, Fusion, FusionColours, GeoColor, MAX_CHANNEL_CHARS, MAX_DESCRIPTION_CHARS,
    MAX_NAME_CHARS, MAX_TABLE_ID_CHARS, Merge, ROOT, Recipe, RecipeError, RoleSpec, SCHEMA,
};
pub use role::{ROLES, Role};
