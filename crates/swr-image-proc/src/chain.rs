// SPDX-License-Identifier: GPL-3.0-or-later

//! The operation chain: an ordered list of steps, each an operation (identifier and version) with
//! checked parameters. A chain is data: it is read from JSON, checked against the registry before
//! any image is touched, applied one step after the other, and written back as JSON and as a
//! canonical text that names it. The chain stored with a derived version is exactly what produced
//! it, so the version can be reproduced and its history read.

use serde_json::{Value, json};

use crate::image::Image;
use crate::operation::{ChannelRule, Control, Operation, OperationError};
use crate::param::{ParamError, Params};
use crate::registry::Registry;

/// Most steps in a chain.
pub const MAX_STEPS: usize = 16;

/// A step of a chain: a known operation at a known version and its checked parameters.
#[derive(Clone, Debug)]
pub struct Step {
    operation: &'static dyn Operation,
    params: Params,
}

impl Step {
    /// The identifier of the operation.
    #[must_use]
    pub fn id(&self) -> &'static str {
        self.operation.id()
    }

    /// The version of the operation.
    #[must_use]
    pub fn version(&self) -> u32 {
        self.operation.version()
    }

    /// The checked parameters.
    #[must_use]
    pub fn params(&self) -> &Params {
        &self.params
    }

    /// The step as JSON: `{"id", "version", "parameters"}`, every parameter present.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id(),
            "version": self.version(),
            "parameters": self.params.to_json(),
        })
    }
}

/// Why a chain was refused or could not be applied. `step` is the position in the chain, from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChainError {
    /// The chain is not an array of at most [`MAX_STEPS`] objects with the members of a step.
    Shape,
    /// The chain has no step (there is nothing to save: the original is the result).
    Empty,
    /// No operation of this identifier.
    UnknownOperation {
        /// The step.
        step: usize,
    },
    /// The step names a version of the operation this build does not have.
    UnknownVersion {
        /// The step.
        step: usize,
    },
    /// A parameter is unknown, of the wrong type or out of range.
    Parameter {
        /// The step.
        step: usize,
        /// The reason.
        error: ParamError,
    },
    /// The parameters of the step make no sense together, or the step left no image.
    Operation {
        /// The step.
        step: usize,
        /// The reason.
        error: OperationError,
    },
    /// The chain was asked to stop between two steps.
    Cancelled,
}

/// An ordered list of steps.
#[derive(Clone, Debug, Default)]
pub struct Chain {
    steps: Vec<Step>,
}

impl Chain {
    /// Reads a chain from JSON: an array of `{"id", "version"?, "parameters"?}`. An omitted version
    /// is the current one (the chain written back always carries it) and omitted parameters take
    /// their defaults. The parameters of every step are checked, and so are those that only make
    /// sense together; nothing is applied.
    ///
    /// # Errors
    ///
    /// [`ChainError`].
    pub fn from_json(value: &Value, registry: &Registry) -> Result<Self, ChainError> {
        let Value::Array(items) = value else {
            return Err(ChainError::Shape);
        };
        if items.len() > MAX_STEPS {
            return Err(ChainError::Shape);
        }
        let mut steps: Vec<Step> = Vec::with_capacity(items.len());
        for (step, item) in items.iter().enumerate() {
            let Value::Object(map) = item else {
                return Err(ChainError::Shape);
            };
            if map
                .keys()
                .any(|key| !matches!(key.as_str(), "id" | "version" | "parameters"))
            {
                return Err(ChainError::Shape);
            }
            let id = map
                .get("id")
                .and_then(Value::as_str)
                .ok_or(ChainError::Shape)?;
            let operation = registry
                .get(id)
                .ok_or(ChainError::UnknownOperation { step })?;
            if let Some(version) = map.get("version")
                && version.as_u64() != Some(u64::from(operation.version()))
            {
                return Err(ChainError::UnknownVersion { step });
            }
            let params = Params::resolve(
                &operation.parameters(),
                map.get("parameters").unwrap_or(&Value::Null),
            )
            .map_err(|error| ChainError::Parameter { step, error })?;
            // An operation takes a grayscale image: after a step that makes a colour image there is
            // nothing left that can follow it.
            if operation.channels() != ChannelRule::Any
                && steps
                    .iter()
                    .any(|s| s.operation.channels() == ChannelRule::GrayToColor)
            {
                return Err(ChainError::Operation {
                    step,
                    error: OperationError::ColourInput,
                });
            }
            operation
                .check(&params)
                .map_err(|error| ChainError::Operation { step, error })?;
            steps.push(Step { operation, params });
        }
        Ok(Self { steps })
    }

    /// The steps.
    #[must_use]
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// Whether the result of the chain is a colour image.
    #[must_use]
    pub fn makes_color(&self) -> bool {
        self.steps
            .iter()
            .any(|s| s.operation.channels() == ChannelRule::GrayToColor)
    }

    /// Whether the chain has no step.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// The chain as JSON.
    #[must_use]
    pub fn to_json(&self) -> Value {
        Value::Array(self.steps.iter().map(Step::to_json).collect())
    }

    /// The canonical text of the chain, `id@version{name=value,...};...`: the same chain always
    /// has the same text, so it names the derived version it produces.
    #[must_use]
    pub fn canonical(&self) -> String {
        self.steps
            .iter()
            .map(|s| format!("{}@{}{{{}}}", s.id(), s.version(), s.params.canonical()))
            .collect::<Vec<_>>()
            .join(";")
    }

    /// Applies the chain to `image`, step by step.
    ///
    /// # Errors
    ///
    /// [`ChainError::Empty`] for a chain with no step; [`ChainError::Operation`] for a step that
    /// failed.
    pub fn apply(&self, image: Image) -> Result<Image, ChainError> {
        self.apply_until(image, &|| false)
    }

    /// Like [`Chain::apply`], asking `cancelled` before each step; a `true` ends the chain with
    /// [`ChainError::Cancelled`] and the image is dropped.
    ///
    /// # Errors
    ///
    /// See [`Chain::apply`].
    pub fn apply_until(
        &self,
        image: Image,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Image, ChainError> {
        self.apply_controlled(image, cancelled, &|_| {})
    }

    /// Like [`Chain::apply_until`], also telling `progress` the thousandths of the whole chain done
    /// (each step weighs the same). A step that takes long also stops inside itself when `cancelled`
    /// turns `true`.
    ///
    /// # Errors
    ///
    /// See [`Chain::apply`].
    pub fn apply_controlled(
        &self,
        image: Image,
        cancelled: &dyn Fn() -> bool,
        progress: &dyn Fn(u32),
    ) -> Result<Image, ChainError> {
        if self.steps.is_empty() {
            return Err(ChainError::Empty);
        }
        let mut image = image;
        for (step, item) in self.steps.iter().enumerate() {
            if cancelled() {
                return Err(ChainError::Cancelled);
            }
            if image.is_color() && item.operation.channels() != ChannelRule::Any {
                return Err(ChainError::Operation {
                    step,
                    error: OperationError::ColourInput,
                });
            }
            let count = u32::try_from(self.steps.len()).unwrap_or(u32::MAX).max(1);
            let base = u32::try_from(step).unwrap_or(0) * 1000;
            let inner = |done: u32| progress((base + done.min(1000)) / count);
            let control = Control {
                cancelled,
                progress: &inner,
            };
            image = item
                .operation
                .apply_controlled(image, &item.params, &control)
                .map_err(|error| match error {
                    OperationError::Cancelled => ChainError::Cancelled,
                    error => ChainError::Operation { step, error },
                })?;
        }
        progress(1000);
        Ok(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain(value: &Value) -> Result<Chain, ChainError> {
        Chain::from_json(value, &Registry::standard())
    }

    fn gradient(w: u32, h: u32) -> Image {
        let samples = (0..w * h)
            .map(|n| u16::try_from(n % 256).unwrap())
            .collect();
        Image::new(w, h, 8, samples).unwrap()
    }

    #[test]
    fn a_chain_is_read_checked_and_written_back_with_every_parameter() {
        let c = chain(&json!([
            {"id": "levels", "parameters": {"whitePoint": 9000}},
            {"id": "rotate", "version": 1, "parameters": {"angle": "270"}},
            {"id": "invert"}
        ]))
        .unwrap();
        assert_eq!(c.steps().len(), 3);
        assert_eq!(
            c.to_json(),
            json!([
                {"id": "levels", "version": 1, "parameters": {"blackPoint": 0, "whitePoint": 9000}},
                {"id": "rotate", "version": 1, "parameters": {"angle": "270"}},
                {"id": "invert", "version": 1, "parameters": {}}
            ])
        );
        assert_eq!(
            c.canonical(),
            "levels@1{blackPoint=0,whitePoint=9000};rotate@1{angle=270};invert@1{}"
        );
        // Written back and read again: the same chain.
        assert_eq!(chain(&c.to_json()).unwrap().canonical(), c.canonical());
    }

    #[test]
    fn what_is_not_a_valid_chain_is_refused_before_any_image_is_touched() {
        assert_eq!(chain(&json!({})).unwrap_err(), ChainError::Shape);
        assert_eq!(chain(&json!([1])).unwrap_err(), ChainError::Shape);
        assert_eq!(
            chain(&json!([{"version": 1}])).unwrap_err(),
            ChainError::Shape
        );
        assert_eq!(
            chain(&json!([{"id": "invert", "extra": 1}])).unwrap_err(),
            ChainError::Shape
        );
        assert_eq!(
            chain(&json!([{"id": "nope"}])).unwrap_err(),
            ChainError::UnknownOperation { step: 0 }
        );
        assert_eq!(
            chain(&json!([{"id": "invert"}, {"id": "invert", "version": 2}])).unwrap_err(),
            ChainError::UnknownVersion { step: 1 }
        );
        assert!(matches!(
            chain(&json!([{"id": "levels", "parameters": {"blackPoint": 20000}}])).unwrap_err(),
            ChainError::Parameter {
                step: 0,
                error: ParamError::Range("blackPoint")
            }
        ));
        assert!(matches!(
            chain(
                &json!([{"id": "levels", "parameters": {"blackPoint": 9000, "whitePoint": 1000}}])
            )
            .unwrap_err(),
            ChainError::Operation {
                step: 0,
                error: OperationError::InvalidCombination(_)
            }
        ));
        let long = Value::Array(vec![json!({"id": "invert"}); MAX_STEPS + 1]);
        assert_eq!(chain(&long).unwrap_err(), ChainError::Shape);
        assert!(chain(&Value::Array(vec![json!({"id": "invert"}); MAX_STEPS])).is_ok());
    }

    #[test]
    fn the_same_chain_on_the_same_image_gives_the_same_image() {
        let c = chain(&json!([
            {"id": "crop", "parameters": {"left": 1000, "bottom": 2000}},
            {"id": "levels", "parameters": {"blackPoint": 1500, "whitePoint": 8500}},
            {"id": "rotate"},
            {"id": "flip", "parameters": {"axis": "both"}},
            {"id": "invert"}
        ]))
        .unwrap();
        let first = c.apply(gradient(64, 48)).unwrap();
        let second = c.apply(gradient(64, 48)).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.bits(), 8);
        // The crop took 6 of 64 columns and 10 of 48 lines; the turn swapped the sides.
        assert_eq!((first.width(), first.height()), (38, 58));
    }

    #[test]
    fn an_empty_chain_and_a_cancelled_chain_give_no_image() {
        let none = chain(&json!([])).unwrap();
        assert!(none.is_empty());
        assert_eq!(none.apply(gradient(4, 4)).unwrap_err(), ChainError::Empty);
        let some = chain(&json!([{"id": "invert"}])).unwrap();
        assert_eq!(
            some.apply_until(gradient(4, 4), &|| true).unwrap_err(),
            ChainError::Cancelled
        );
    }

    #[test]
    fn a_step_that_leaves_no_image_names_its_position() {
        let c = chain(&json!([{"id": "invert"}, {"id": "crop", "parameters": {"left": 5000}}]))
            .unwrap();
        assert_eq!(
            c.apply(Image::new(1, 1, 8, vec![3]).unwrap()).unwrap_err(),
            ChainError::Operation {
                step: 1,
                error: OperationError::EmptyResult
            }
        );
    }

    #[test]
    fn a_reduced_image_gives_the_picture_of_the_reduced_full_image() {
        // Pointwise operations commute with the reduction up to rounding; the geometry follows the
        // fractions, so a preview shows the area the final version will have.
        let c = chain(&json!([
            {"id": "crop", "parameters": {"left": 2500, "top": 1000, "right": 2500, "bottom": 1000}},
            {"id": "rotate"},
            {"id": "invert"}
        ]))
        .unwrap();
        let full = gradient(400, 300);
        let final_image = c.apply(full.clone()).unwrap();
        let preview = c.apply(full.reduced(100)).unwrap();
        assert_eq!((final_image.width(), final_image.height()), (240, 200));
        assert_eq!((preview.width(), preview.height()), (59, 50));
    }
}
