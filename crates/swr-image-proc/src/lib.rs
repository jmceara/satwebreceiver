// SPDX-License-Identifier: GPL-3.0-or-later

//! Image Processing Engine (layer 3, task 096).
//!
//! The enhancement framework: an [`Operation`] is a pure, parameterized and deterministic function
//! from an [`Image`] to an [`Image`]; a [`Chain`] is an ordered list of operations with their
//! parameters; the [`Registry`] lists the operations the build knows. Nothing here reads or writes a
//! file, opens a database, spawns a thread or looks at the clock: the Image Manager (`swr-image`)
//! decodes the original, runs the chain on a worker thread and stores the result as a **derived
//! version** (an original is never modified, requirement "Preservation of originals").
//!
//! Operations work at the bit depth the image was transmitted with and never convert it; the
//! conversion to 8 bits is the business of the display ([`Image::display_samples`]).
//!
//! All the arithmetic is integer arithmetic and every parameter that is a fraction is an integer
//! count of hundredths of a percent, so the same input and chain give the same octets on every
//! platform. Parameters that are positions are fractions of the image, not pixels, so a chain means
//! the same on the reduced image of a preview and on the full image of the final version.
//!
//! The [`watermark`] is not an operation: it draws text and a logo, in floating point, on the copy of
//! an image that leaves the station (task 394, ADR-043).

pub mod animation;
pub mod catalog;
mod chain;
pub mod compose;
pub mod composite;
pub mod false_colour;
mod font;
pub mod format;
pub mod geocolor;
pub mod geofusion;
mod georef;
mod image;
mod kernels;
pub mod legend;
pub mod map;
mod operation;
pub mod operations;
mod param;
mod registry;
mod scale;
pub mod watermark;

pub use chain::{Chain, ChainError, MAX_STEPS, Step};
pub use compose::{
    ComposeError, Inputs, Mismatch, ROLES, Recipe, RecipeError, Role, SCAN_TOLERANCE_SECONDS,
    SourceFacts, match_sources,
};
pub use georef::{GeoRef, Georeference};
pub use image::{Image, ImageError, MAX_PIXELS};
pub use legend::{CAPTION_FIELDS, Facts, Legend, Tick};
pub use operation::{BitDepthRule, ChannelRule, Control, Info, Operation, OperationError};
pub use operations::Histogram;
pub use param::{
    ParamDescriptor, ParamError, ParamKind, ParamValue, Params, SCALE_PERCENT, SCALE_PERCENT_MAX,
};
pub use registry::Registry;
pub use scale::{ValueScale, is_kelvin, to_milli};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-image-proc",
        "Image Processing Engine",
        3,
        StandardState::Available,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_the_module() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-image-proc");
        assert_eq!(d.layer(), 3);
        assert_eq!(d.state(), &StandardState::Available);
    }
}
