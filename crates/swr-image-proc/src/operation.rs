// SPDX-License-Identifier: GPL-3.0-or-later

//! The contract of an operation (task 096). An operation has an identifier and a version (a change
//! of behaviour is a new version, so a stored chain always says what produced a derived version),
//! descriptors for its parameters and rules for the bit depth and the channels it takes. It is a
//! pure function: the same image and parameters always give the same image, it takes the image by
//! value (so one that can work in place does), and it never touches a file, the clock or a thread.

use serde_json::{Value, json};

use crate::image::Image;
use crate::param::{ParamDescriptor, ParamKind, Params};

/// How the bit depth of the result relates to the one of the input.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BitDepthRule {
    /// The result has the bit depth of the input (every operation of this version).
    Preserved,
}

/// The channels an operation takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelRule {
    /// One channel in, one channel out (the grayscale images of the weather satellites).
    Gray,
    /// One channel in, a colour image (RGB or RGBA, 8 bits) out. No operation takes a colour image,
    /// so one of these is the last step of a chain.
    GrayToColor,
    /// A grayscale or a colour image in, the same kind out (the annotation band of task 248, which
    /// can follow a step that made a colour image).
    Any,
}

/// Why an operation could not produce an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperationError {
    /// The parameters are each valid but together make no sense (a black point not below the white
    /// point).
    InvalidCombination(&'static str),
    /// The result would have no pixel.
    EmptyResult,
    /// The step takes a grayscale image and the image it gets is a colour image.
    ColourInput,
    /// The step is defined in physical units and the image has no scale of its values: it has no
    /// image data function, or an earlier step changed its counts.
    NoCalibration,
    /// The unit of the table is the kelvin and the unit of the image is not, or the other way round.
    UnitMismatch,
    /// The table of the step cannot be read (it is empty, malformed or over the limits).
    InvalidTable(&'static str),
    /// The step needs to know where the pixels are on the Earth (the map overlay) and the image has no
    /// georeference: it is not georeferenced, or an earlier step moved its pixels (crop, rotate, flip).
    NoGeoreference,
    /// The caller cancelled while the step was running; no image is made.
    Cancelled,
}

/// What a long-running step is given to stay controllable: it asks `cancelled` between bands of rows
/// and tells `progress` how far it is, in thousandths of the step.
#[derive(Clone, Copy)]
pub struct Control<'a> {
    /// Whether the caller wants the step to stop.
    pub cancelled: &'a dyn Fn() -> bool,
    /// Called with the thousandths of the step done.
    pub progress: &'a dyn Fn(u32),
}

/// What a client is told about an operation: the content of the list of operations of the API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    /// The identifier.
    pub id: &'static str,
    /// The version of its behaviour.
    pub version: u32,
    /// The parameters.
    pub parameters: Vec<ParamDescriptor>,
    /// The bit depth rule.
    pub bit_depth: BitDepthRule,
    /// The channel rule.
    pub channels: ChannelRule,
}

impl Info {
    /// The description as JSON, as the API sends it.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "version": self.version,
            "bitDepth": match self.bit_depth { BitDepthRule::Preserved => "preserved" },
            "channels": match self.channels {
                ChannelRule::Gray => "gray",
                ChannelRule::GrayToColor => "grayToColor",
                ChannelRule::Any => "any",
            },
            "parameters": self.parameters.iter().map(descriptor_json).collect::<Vec<_>>(),
        })
    }
}

fn descriptor_json(descriptor: &ParamDescriptor) -> Value {
    let mut value = match &descriptor.kind {
        ParamKind::Integer {
            min,
            max,
            default,
            scale,
        } => json!({
            "type": "integer", "min": min, "max": max, "default": default, "scale": scale,
        }),
        ParamKind::Boolean { default } => json!({"type": "boolean", "default": default}),
        ParamKind::Choice { options, default } => {
            json!({"type": "choice", "options": options, "default": default})
        }
        ParamKind::Text { max_len } => json!({"type": "text", "maxLength": max_len}),
    };
    if let Value::Object(map) = &mut value {
        map.insert("name".to_owned(), Value::from(descriptor.name));
        map.insert("unit".to_owned(), Value::from(descriptor.unit));
    }
    value
}

impl std::fmt::Debug for dyn Operation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Operation({}@{})", self.id(), self.version())
    }
}

/// An enhancement operation.
pub trait Operation: Send + Sync {
    /// The identifier (lowercase letters, digits and `_`); stored in every chain.
    fn id(&self) -> &'static str;

    /// The version of the behaviour; stored in every chain.
    fn version(&self) -> u32;

    /// The parameters, in the order the interface shows them.
    fn parameters(&self) -> Vec<ParamDescriptor>;

    /// The bit depth rule.
    fn bit_depth(&self) -> BitDepthRule {
        BitDepthRule::Preserved
    }

    /// The channel rule.
    fn channels(&self) -> ChannelRule {
        ChannelRule::Gray
    }

    /// Whether the checked `params` make sense together. Called when a chain is checked, before any
    /// image is touched.
    ///
    /// # Errors
    ///
    /// [`OperationError`].
    fn check(&self, _params: &Params) -> Result<(), OperationError> {
        Ok(())
    }

    /// Applies the operation. The input is consumed.
    ///
    /// # Errors
    ///
    /// [`OperationError`].
    fn apply(&self, image: Image, params: &Params) -> Result<Image, OperationError>;

    /// Applies the operation and stays controllable: an operation that takes long (a neighbourhood
    /// filter of a large image) overrides this, asks `control.cancelled` between bands of rows
    /// (returning [`OperationError::Cancelled`]) and reports `control.progress`. The default is
    /// [`Operation::apply`], for the operations that take a blink.
    ///
    /// # Errors
    ///
    /// [`OperationError`].
    fn apply_controlled(
        &self,
        image: Image,
        params: &Params,
        _control: &Control<'_>,
    ) -> Result<Image, OperationError> {
        self.apply(image, params)
    }

    /// What a client is told about the operation.
    fn info(&self) -> Info {
        Info {
            id: self.id(),
            version: self.version(),
            parameters: self.parameters(),
            bit_depth: self.bit_depth(),
            channels: self.channels(),
        }
    }
}
