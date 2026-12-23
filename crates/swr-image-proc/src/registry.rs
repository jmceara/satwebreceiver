// SPDX-License-Identifier: GPL-3.0-or-later

//! The registry of the operations a build knows. Later tasks add theirs to [`Registry::standard`].

use crate::operation::{Info, Operation};
use crate::operations::{
    Annotate, Bilateral, Brightness, Clahe, ColorMap, Contrast, Crop, Equalize, Flip, Gamma,
    Gaussian, GradientMap, Invert, Levels, LookupTable, Median, Overlay, PercentileStretch, Rotate,
    Sharpen, Stretch,
};

static OPERATIONS: &[&dyn Operation] = &[
    &Invert,
    &Crop,
    &Rotate,
    &Flip,
    &Levels,
    &Brightness,
    &Contrast,
    &Gamma,
    &Sharpen,
    &Median,
    &Gaussian,
    &Bilateral,
    &Equalize,
    &PercentileStretch,
    &Clahe,
    &Overlay,
    &Stretch,
    &LookupTable,
    &ColorMap,
    &GradientMap,
    &Annotate,
];

/// The operations of this build, in the order the interface lists them.
#[derive(Clone, Copy, Debug)]
pub struct Registry {
    operations: &'static [&'static dyn Operation],
}

impl Registry {
    /// The operations of this version of the application.
    #[must_use]
    pub fn standard() -> Self {
        Self {
            operations: OPERATIONS,
        }
    }

    /// The operation named `id`, whatever its version.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&'static dyn Operation> {
        self.operations.iter().copied().find(|op| op.id() == id)
    }

    /// What a client is told about every operation.
    #[must_use]
    pub fn infos(&self) -> Vec<Info> {
        self.operations.iter().map(|op| op.info()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_operations_are_registered_once_each() {
        let registry = Registry::standard();
        let ids: Vec<&str> = registry.infos().iter().map(|i| i.id).collect();
        assert_eq!(
            ids,
            [
                "invert",
                "crop",
                "rotate",
                "flip",
                "levels",
                "brightness",
                "contrast",
                "gamma",
                "sharpen",
                "median",
                "gaussian",
                "bilateral",
                "equalize",
                "percentile_stretch",
                "clahe",
                "overlay",
                "stretch",
                "lut",
                "colormap",
                "gradient",
                "annotate"
            ]
        );
        assert!(registry.get("levels").is_some());
        assert!(registry.get("nope").is_none());
        for info in registry.infos() {
            assert!(info.version >= 1);
            assert!(
                info.id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            );
        }
    }
}
