// SPDX-License-Identifier: GPL-3.0-or-later

//! Built-in example recipes. They are **examples**, not calibrated products: they combine the
//! transmitted counts (not radiances, reflectances or temperatures) with generic contrast steps, and
//! none of them is the product of a weather service. The plain three-channel infrared combinations
//! follow the idea of the `7_13_15` and `789` presets listed by `SatDump`
//! ([goes-imagery-enhancements.md](../../../docs/protocols/goes-imagery-enhancements.md)); the
//! visible and infrared one is only loosely inspired by the "Day Cloud Convection" preset of `SatDump`.
//!
//! Only channels the HRIT broadcast carries are used (2, 7, 8, 9, 13, 14 and 15), with the
//! identifiers the index stores (`image.channel`, without a leading zero). The infrared channels are
//! transmitted as inverted counts (255 is the coldest), so in every example the coldest clouds are
//! the brightest.

use serde_json::{Value, json};

/// The note every example starts with, so an interface can show it as such.
pub const EXAMPLE_NOTICE: &str = "Example, not a calibrated product.";

/// A built-in example recipe.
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
    /// The recipe, as the JSON that [`Recipe::from_json`](super::Recipe::from_json) reads.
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
            "recipe": self.recipe,
        })
    }
}

/// The built-in examples, in the order an interface lists them.
#[must_use]
pub fn examples() -> Vec<Example> {
    let stretch = json!([{"id": "levels", "parameters": {"blackPoint": 500, "whitePoint": 9500}}]);
    vec![
        Example {
            id: "ir-plain-7-13-15",
            title: "Infrared 7 / 13 / 15, plain",
            note: "Example, not a calibrated product. Channels 7 (shortwave window), 13 and 15 (longwave \
                   windows) as red, green and blue, each stretched by 5 % at both ends, the way the \
                   plain 7_13_15 combination of SatDump is made. The channels are inverted counts, so \
                   cold cloud tops are bright in all three and the colour only shows where the \
                   channels disagree (low cloud and fog, thin cirrus, hot ground).",
            requires: vec!["7", "13", "15"],
            recipe: json!({
                "schema": 1,
                "name": "Infrared 7 / 13 / 15, plain",
                "description": "Example: three infrared windows as red, green and blue.",
                "roles": {
                    "red": {"channel": "7", "chain": stretch},
                    "green": {"channel": "13", "chain": stretch},
                    "blue": {"channel": "15", "chain": stretch}
                },
                "finish": []
            }),
        },
        Example {
            id: "ir-plain-7-8-9",
            title: "Infrared 7 / 8 / 9, plain",
            note: "Example, not a calibrated product. Channels 7 (shortwave window), 8 and 9 (water \
                   vapour) as red, green and blue, with a mild brightening of the result, after the \
                   plain 789 combination of SatDump. Counts, not temperatures: the colours say where \
                   the channels differ, not by how many kelvin.",
            requires: vec!["7", "8", "9"],
            recipe: json!({
                "schema": 1,
                "name": "Infrared 7 / 8 / 9, plain",
                "description": "Example: shortwave window and two water vapour channels.",
                "roles": {
                    "red": {"channel": "7"},
                    "green": {"channel": "8"},
                    "blue": {"channel": "9"}
                },
                "finish": [{"id": "gamma", "parameters": {"gamma": 120}}]
            }),
        },
        Example {
            id: "visible-infrared-2-13",
            title: "Visible and infrared, convection style",
            note: "Example, not a calibrated product. The visible channel 2 (brightened, gamma 1.70) \
                   as red and green and the longwave channel 13 as blue, loosely inspired by the Day \
                   Cloud Convection preset of SatDump. It uses transmitted counts, not reflectance and \
                   temperature, and it is only meaningful by day: the visible channel is dark at night. \
                   It is not the product of any weather service.",
            requires: vec!["2", "13"],
            recipe: json!({
                "schema": 1,
                "name": "Visible and infrared, convection style",
                "description": "Example: visible channel 2 as red and green, infrared 13 as blue.",
                "roles": {
                    "red": {"channel": "2", "chain": [{"id": "gamma", "parameters": {"gamma": 170}}]},
                    "green": {"channel": "2", "chain": [{"id": "gamma", "parameters": {"gamma": 170}}]},
                    "blue": {"channel": "13"}
                },
                "finish": []
            }),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose::Recipe;
    use crate::registry::Registry;

    /// The channels the HRIT broadcast carries.
    const HRIT_CHANNELS: [&str; 7] = ["2", "7", "8", "9", "13", "14", "15"];

    #[test]
    fn there_are_a_few_examples_with_distinct_identifiers() {
        let all = examples();
        assert!((2..=4).contains(&all.len()), "{}", all.len());
        let mut ids: Vec<&str> = all.iter().map(|e| e.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all.len());
        for e in &all {
            assert!(
                e.id.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            );
            assert_ne!(e.title, "");
        }
    }

    #[test]
    fn every_example_is_a_valid_recipe_that_needs_what_it_says_and_is_labelled() {
        let registry = Registry::standard();
        for e in examples() {
            let recipe = Recipe::from_json(&e.recipe, &registry)
                .unwrap_or_else(|error| panic!("{}: {error}", e.id));
            assert_eq!(recipe.channels(), e.requires, "{}", e.id);
            assert!(e.note.starts_with(EXAMPLE_NOTICE), "{}", e.id);
            assert!(e.note.contains("not a calibrated product"));
            assert!(
                e.requires.iter().all(|c| HRIT_CHANNELS.contains(c)),
                "{}: a channel the HRIT broadcast does not carry",
                e.id
            );
            // Written back and read again: the same recipe.
            let again = Recipe::from_json(&recipe.to_json(), &registry).unwrap();
            assert_eq!(again.canonical(), recipe.canonical());
            let json = e.to_json();
            assert_eq!(json["example"], true);
            assert_eq!(json["id"], e.id);
        }
    }

    #[test]
    fn the_examples_make_a_picture_from_synthetic_channels() {
        use crate::compose::{Inputs, ROLES, compose};
        use crate::image::Image;
        let registry = Registry::standard();
        for e in examples() {
            let recipe = Recipe::from_json(&e.recipe, &registry).unwrap();
            let mut inputs = Inputs::new();
            for role in ROLES {
                let samples = (0..64_u16).map(|n| (n * 4 + 1) % 256).collect();
                inputs.insert(role, Image::new(8, 8, 8, samples).unwrap());
            }
            let image = compose(&recipe, inputs, &|| false).unwrap();
            assert_eq!((image.width(), image.height(), image.channels()), (8, 8, 3));
        }
    }
}
