// SPDX-License-Identifier: GPL-3.0-or-later

//! Built-in composite recipes. They are **visual enhancements**, not calibrated products: they
//! combine renditions that are themselves made from transmitted counts, and none of them is the
//! product of a weather service. The first two follow the picture the community makes by laying the
//! enhanced infrared over the false colour (usradioguy.com blends `ch15_enhanced` over the false
//! colour at 55 %, see
//! [goes-imagery-enhancements.md](../../../../docs/protocols/goes-imagery-enhancements.md)); the
//! third follows the idea of the *False Color IR Merge* of `SatDump`: false colour by day, infrared
//! by night.
//!
//! The false colour is the one of task 105 (the wx-star table). The gradients are the built-in ones
//! of task 103; the credits of every table travel with the example.

use serde_json::{Value, json};

use crate::compose;

/// The note every example starts with, so an interface can show it as such.
pub const EXAMPLE_NOTICE: &str = "Visual enhancement, not a calibrated product.";

/// A built-in composite recipe.
#[derive(Clone, Debug)]
pub struct Example {
    /// A stable identifier (lowercase letters, digits and `-`).
    pub id: &'static str,
    /// A short title.
    pub title: &'static str,
    /// What the example is and is not; starts with [`EXAMPLE_NOTICE`].
    pub note: &'static str,
    /// The channels the example needs (identifiers as the index stores them), each once.
    pub requires: Vec<&'static str>,
    /// The credit of the tables and curves the example uses.
    pub credit: String,
    /// The recipe, as the JSON that [`CompositeRecipe::from_json`](super::CompositeRecipe::from_json) reads.
    pub recipe: Value,
}

impl Example {
    /// The example as JSON for the API: the recipe and what describes it; `"example": true` marks it.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "id": self.id,
            "title": self.title,
            "note": self.note,
            "example": true,
            "requires": self.requires,
            "credit": self.credit,
            "recipe": self.recipe,
        })
    }
}

/// The false colour of the composition examples: the recipe and its credit. (Both are part of the
/// crate: a test fails if the example is renamed, and then the composites have no base.)
fn false_colour() -> (Value, String) {
    compose::examples()
        .into_iter()
        .find(|e| e.id == "false-colour-fc")
        .map(|fc| (fc.recipe, fc.credit.unwrap_or_default().to_owned()))
        .unwrap_or_default()
}

fn gradient_of(channel: &str, preset: &str) -> Value {
    json!({
        "channel": channel,
        "chain": [{"id": "gradient", "parameters": {"preset": preset}}],
    })
}

const GOESTOOLS_CREDIT: &str = "Gradient goestools-ir: Pieter Noordhuis, Goestools (BSD-2-Clause) and the usradioguy.com configuration.";
const SATDUMP_CREDIT: &str = "Gradients satdump-ir and satdump-ir-transparent: SatDump contributors, GPL-3.0 (https://github.com/SatDump/SatDump).";

/// The built-in composite recipes.
///
#[must_use]
pub fn examples() -> Vec<Example> {
    let (fc, fc_credit) = false_colour();
    let recipe = |name: &str, description: &str, top: Value, mode: Value| {
        json!({
            "schema": 1, "name": name, "description": description,
            "base": {"composition": fc.clone()}, "top": top, "mode": mode,
        })
    };
    vec![
        Example {
            id: "fc-ir-cold-tops-blend",
            title: "False colour + IR cold tops (blend)",
            note: "Visual enhancement, not a calibrated product. The false colour (channels 2 and 13) \
                   with the enhanced infrared of channel 15 laid over it at 55 %, the way the \
                   usradioguy.com pictures are made. The infrared brings the cold cloud tops out in \
                   colour; the whole picture is tinted by it, so lower the opacity for more of the false colour.",
            requires: vec!["2", "13", "15"],
            credit: format!("{fc_credit} {GOESTOOLS_CREDIT}"),
            recipe: recipe(
                "False colour + IR cold tops (blend)",
                "False colour with channel 15 enhanced infrared at 55 %.",
                gradient_of("15", "goestools-ir"),
                json!({"type": "blend", "opacity": 5500}),
            ),
        },
        Example {
            id: "fc-ir-cold-tops-layer",
            title: "False colour + IR cold tops (layer)",
            note: "Visual enhancement, not a calibrated product. Only the coloured cold cloud tops of \
                   channel 13 (the warm side of its gradient is transparent) lie over the false \
                   colour, which is left untouched everywhere else.",
            requires: vec!["2", "13"],
            credit: format!("{fc_credit} {SATDUMP_CREDIT}"),
            recipe: recipe(
                "False colour + IR cold tops (layer)",
                "False colour with the cold tops of channel 13 over it.",
                gradient_of("13", "satdump-ir-transparent"),
                json!({"type": "layer", "key": {"type": "alpha"}}),
            ),
        },
        Example {
            id: "fc-day-ir-night",
            title: "False colour day / IR night",
            note: "Visual enhancement, not a calibrated product. The false colour where the sun is up \
                   and the infrared of channel 13 where it is down, mixed through a twilight band from \
                   0 to 8 degrees of sun elevation (the sun elevation of each pixel comes from the \
                   navigation of the image, accurate to about 0.01 degrees). Without it the night side \
                   of a false colour is dark.",
            requires: vec!["2", "13"],
            credit: format!("{fc_credit} {SATDUMP_CREDIT}"),
            recipe: recipe(
                "False colour day / IR night",
                "False colour by day, channel 13 infrared by night.",
                gradient_of("13", "satdump-ir"),
                json!({"type": "dayNight", "twilightLow": 0, "twilightHigh": 80}),
            ),
        },
    ]
}
