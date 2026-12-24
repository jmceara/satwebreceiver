// SPDX-License-Identifier: GPL-3.0-or-later

//! Built-in example recipes. They are **examples**, not calibrated products: they combine the
//! transmitted counts (not radiances, reflectances or temperatures) with generic contrast steps, and
//! none of them is the product of a weather service. The plain three-channel infrared combinations
//! follow the idea of the `7_13_15` and `789` presets listed by `SatDump`
//! ([goes-imagery-enhancements.md](../../../docs/protocols/goes-imagery-enhancements.md)); the
//! visible and infrared one is only loosely inspired by the "Day Cloud Convection" preset of `SatDump`.
//!
//! The GOES examples use only channels the HRIT broadcast carries (2, 7, 8, 9, 13, 14 and 15), with
//! the identifiers the index stores (`image.channel`, without a leading zero). The infrared channels
//! are transmitted as inverted counts (255 is the coldest), so in every GOES example the coldest
//! clouds are the brightest. One example is for a Meteor-M LRPT pass (task 304): MSU-MR channels 1
//! and 2, which every Meteor-M LRPT mode of the protocol document transmits.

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
    /// The credit of the tables or curves the example uses, when it uses any.
    pub credit: Option<&'static str>,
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
            "credit": self.credit,
            "recipe": self.recipe,
        })
    }
}

fn lookup_recipe(
    name: &str,
    description: &str,
    table: &str,
    curve: Option<&str>,
    rows: &str,
    columns: &str,
) -> Value {
    lookup_recipe_with(name, description, table, curve, None, rows, columns)
}

/// A lookup recipe with a curve for the columns too (the Himawari-9 tables, task 380).
fn lookup_recipe_with(
    name: &str,
    description: &str,
    table: &str,
    curve: Option<&str>,
    column_curve: Option<&str>,
    rows: &str,
    columns: &str,
) -> Value {
    let mut merge = json!({"kind": "lookup2d", "table": table, "curve": curve});
    if let Some(column_curve) = column_curve {
        merge["columnCurve"] = json!(column_curve);
    }
    json!({
        "schema": 1,
        "name": name,
        "description": description,
        "roles": {
            "red": {"channel": rows},
            "green": {"channel": columns},
            "blue": {"channel": columns}
        },
        "merge": merge,
        "finish": []
    })
}

const WXSTAR_CREDIT: &str = "Table and channel 02 curve: Harry Dove-Robinson, wx-star.com (https://github.com/hdoverobinson/wx-star_false-color), as shipped with Goestools (Pieter Noordhuis, BSD-2-Clause).";
const USRADIOGUY_CREDIT: &str = "Table v2.8 and channel 02 curve: Carl Reinemann, usradioguy.com (https://usradioguy.com/custom-color-lookup-table/).";
const USRADIOGUY_EDITION_CREDIT: &str = "Tables and curves: Carl Reinemann, USRadioguy edition of Goestools, share/usradioguy (https://github.com/creinemann/goestools, https://usradioguy.com/goestools/), and Pieter Noordhuis, Goestools; BSD-2-Clause, Copyright 2017 Pieter Noordhuis; used unchanged with the project owner's authorization.";
const SATDUMP_CREDIT: &str = "Colour strip: SatDump contributors, GPL-3.0 (https://github.com/SatDump/SatDump); recipe idea from its ABI presets.";

/// The tables of the `USRadioguy` edition of Goestools (task 380), after `false-colour-usradioguy`.
fn usradioguy_edition_examples() -> Vec<Example> {
    vec![
        Example {
            id: "false-colour-usradioguy-night",
            title: "False colour, USRadioguy night table",
            note: "Example, not a calibrated product. Visual enhancement: the USRadioguy table with a night side. By day it paints like the usradioguy.com table (v2.8); where channel 02 is dark, cloud tops stay visible in blue-grey instead of going black. Same channel 02 curve. Needs channels 2 and 13 of one scan.",
            credit: Some(USRADIOGUY_EDITION_CREDIT),
            requires: vec!["2", "13"],
            recipe: lookup_recipe(
                "False colour, USRadioguy night table",
                "USRadioguy night table and channel 02 curve.",
                "usradioguy-night",
                Some("usradioguy"),
                "2",
                "13",
            ),
        },
        Example {
            id: "false-colour-usradioguy-natural",
            title: "False colour, USRadioguy natural table",
            note: "Example, not a calibrated product. Visual enhancement: the experimental natural table of the USRadioguy edition (dark navy oceans, green and tan land, warm grey low cloud, white high cloud, blue-grey cloud tops on the night side), read through the same channel 02 curve. The colours of land are guessed from brightness and temperature, not measured. Needs channels 2 and 13 of one scan.",
            credit: Some(USRADIOGUY_EDITION_CREDIT),
            requires: vec!["2", "13"],
            recipe: lookup_recipe(
                "False colour, USRadioguy natural table",
                "USRadioguy natural table and channel 02 curve.",
                "usradioguy-natural",
                Some("usradioguy"),
                "2",
                "13",
            ),
        },
        Example {
            id: "false-colour-himawari9",
            title: "False colour, Himawari-9 table (day)",
            note: "Example, not a calibrated product. Visual enhancement: the Himawari-9 table of the USRadioguy edition, day only. The relayed visible band (VIS) goes through the Himawari visible curve and the relayed infrared band (IR1) through the Himawari infrared curve, which bring the relayed counts to the scale of the GOES channels 2 and 13 the tables are made for. Calibrated on counts of the relay received through GOES-West. Needs the bands VIS and IR1 of one scan.",
            credit: Some(USRADIOGUY_EDITION_CREDIT),
            requires: vec!["VIS", "IR1"],
            recipe: lookup_recipe_with(
                "False colour, Himawari-9 table (day)",
                "Himawari-9 day table with the visible and infrared curves.",
                "himawari9",
                Some("himawari9-vs"),
                Some("himawari9-ir"),
                "VIS",
                "IR1",
            ),
        },
        Example {
            id: "false-colour-himawari9-night",
            title: "False colour, Himawari-9 night table",
            note: "Example, not a calibrated product. Visual enhancement: the Himawari-9 night table of the USRadioguy edition, the day table with a night side whose land colours were repainted from red to rust, brown and dry grass so the Australian outback is not orange. Same curves as the day table. Needs the bands VIS and IR1 of one scan.",
            credit: Some(USRADIOGUY_EDITION_CREDIT),
            requires: vec!["VIS", "IR1"],
            recipe: lookup_recipe_with(
                "False colour, Himawari-9 night table",
                "Himawari-9 night table with the visible and infrared curves.",
                "himawari9-night",
                Some("himawari9-vs"),
                Some("himawari9-ir"),
                "VIS",
                "IR1",
            ),
        },
    ]
}

/// A `GeoColor` recipe (task 381) over the table and the curves of `lookup`, with a fusion or without.
fn geocolor_recipe(lookup: Value, name: &str, description: &str, fusion: Option<Value>) -> Value {
    let mut recipe = lookup;
    recipe["name"] = json!(name);
    recipe["description"] = json!(description);
    recipe["merge"]["kind"] = json!("geocolor");
    recipe["merge"]["strength"] = json!(100);
    if let Some(fusion) = fusion {
        recipe["merge"]["fusion"] = fusion;
    }
    recipe
}

/// `USRG GeoColor` and `USRG GeoFusion` for GOES and for Himawari-9 (task 381).
fn geocolor_examples() -> Vec<Example> {
    let goes = || lookup_recipe("", "", "usradioguy", Some("usradioguy"), "2", "13");
    // The day colours and, where channel 02 is dark, the cloud tops of channel 13 instead of black (task 438).
    let goes_day_and_night = || {
        lookup_recipe(
            "",
            "",
            "usradioguy-day-night",
            Some("usradioguy"),
            "2",
            "13",
        )
    };
    let himawari = || {
        lookup_recipe_with(
            "",
            "",
            "himawari9-night",
            Some("himawari9-vs"),
            Some("himawari9-ir"),
            "VIS",
            "IR1",
        )
    };
    let credit = Some(crate::geocolor::CREDIT);
    vec![
        Example {
            id: "usrg-geocolor",
            title: "USRG GeoColor",
            note: "Example, not a calibrated product. Visual enhancement: the usradioguy.com false colour with natural land. On land the colour comes from the NASA Blue Marble image of the time of the year and the brightness from channel 02; bright land (snow, salt) turns white, and clouds and ocean keep the colours of the table. At night the cold cloud tops of channel 13 are blue-grey over a dark Earth. The land colour is a climatology, not something the satellite measured. Needs channels 2 and 13 of one scan and a georeferenced image.",
            credit,
            requires: vec!["2", "13"],
            recipe: geocolor_recipe(
                goes_day_and_night(),
                "USRG GeoColor",
                "False colour with the land colour of the season (Blue Marble).",
                None,
            ),
        },
        Example {
            id: "usrg-geofusion",
            title: "USRG GeoFusion",
            note: "Example, not a calibrated product. Visual enhancement: USRG GeoColor with the enhanced channel 13 colours of cold cloud tops over it, at 75 %. What is grey in the enhancement is left out; small gaps are closed so storms stay solid. Needs channels 2 and 13 of one scan, a georeferenced image and the temperature scale of channel 13.",
            credit,
            requires: vec!["2", "13"],
            recipe: geocolor_recipe(
                goes(),
                "USRG GeoFusion",
                "USRG GeoColor with the enhanced channel 13 colours of cold cloud tops.",
                Some(json!({"gradient": "ssec-cira-ch13", "strength": 75})),
            ),
        },
        Example {
            id: "usrg-geocolor-himawari9",
            title: "USRG GeoColor, Himawari-9",
            note: "Example, not a calibrated product. Visual enhancement: USRG GeoColor for Himawari-9, over its night table and with its visible and infrared curves. The land colour is the NASA Blue Marble one of the time of the year, not something the satellite measured. Needs the bands VIS and IR1 of one scan and a georeferenced image.",
            credit,
            requires: vec!["VIS", "IR1"],
            recipe: geocolor_recipe(
                himawari(),
                "USRG GeoColor, Himawari-9",
                "Himawari-9 false colour with the land colour of the season (Blue Marble).",
                None,
            ),
        },
        Example {
            id: "usrg-geofusion-himawari9",
            title: "USRG GeoFusion, Himawari-9",
            note: "Example, not a calibrated product. Visual enhancement: USRG GeoColor for Himawari-9 with the enhanced infrared colours of cold cloud tops over it, at 75 %. The relayed files carry no temperature scale, so the colours come from a table by infrared level that the USRadioguy edition measured on GOES-18. Needs the bands VIS and IR1 of one scan and a georeferenced image.",
            credit,
            requires: vec!["VIS", "IR1"],
            recipe: geocolor_recipe(
                himawari(),
                "USRG GeoFusion, Himawari-9",
                "Himawari-9 GeoColor with the enhanced infrared colours of cold cloud tops.",
                Some(json!({"colours": "himawari9-geofusion", "strength": 75})),
            ),
        },
    ]
}

/// The false colour recipes (task 105), all labelled as visual enhancements.
fn false_colour_examples() -> Vec<Example> {
    vec![
        Example {
            id: "false-colour-fc",
            title: "False colour (FC)",
            note: "Example, not a calibrated product. Visual enhancement: the Goestools fc product. Channel 02 (through the wx-star contrast curve) picks the row and channel 13 the column of the wx-star 256 x 256 table. Needs channels 2 and 13 of one scan.",
            credit: Some(WXSTAR_CREDIT),
            requires: vec!["2", "13"],
            recipe: lookup_recipe(
                "False colour (FC)",
                "Goestools fc: wx-star table and channel 02 curve.",
                "wxstar",
                Some("wxstar"),
                "2",
                "13",
            ),
        },
        Example {
            id: "false-colour-fc-sat20",
            title: "False colour (FC), 20 % saturation",
            note: "Example, not a calibrated product. Visual enhancement: the wx-star table at 20 % saturation, with the same channel 02 curve. Needs channels 2 and 13 of one scan.",
            credit: Some(WXSTAR_CREDIT),
            requires: vec!["2", "13"],
            recipe: lookup_recipe(
                "False colour (FC), 20 % saturation",
                "wx-star table at 20 % saturation.",
                "wxstar-sat20",
                Some("wxstar"),
                "2",
                "13",
            ),
        },
        Example {
            id: "false-colour-usradioguy",
            title: "False colour, usradioguy.com table",
            note: "Example, not a calibrated product. Visual enhancement: the usradioguy.com custom table (v2.8) with its improved channel 02 curve; it brings out land without washing out clouds, and winter scenes may turn bluish. Needs channels 2 and 13 of one scan.",
            credit: Some(USRADIOGUY_CREDIT),
            requires: vec!["2", "13"],
            recipe: lookup_recipe(
                "False colour, usradioguy.com",
                "usradioguy.com table v2.8 and channel 02 curve.",
                "usradioguy",
                Some("usradioguy"),
                "2",
                "13",
            ),
        },
        Example {
            id: "split-window-difference",
            title: "Split window difference",
            note: "Example, not a calibrated product. Visual enhancement: the difference between the longwave windows 13 and 15, from -10 K to +10 K, through the SatDump colour strip. It is computed from the counts on the nominal scale of channel 13, not from calibrated temperatures. Needs channels 13 and 15 of one scan.",
            credit: Some(SATDUMP_CREDIT),
            requires: vec!["13", "15"],
            recipe: lookup_recipe(
                "Split window difference",
                "Channel 13 minus channel 15 through a colour strip.",
                "split-window",
                None,
                "13",
                "15",
            ),
        },
        Example {
            id: "day-cloud-convection",
            title: "Day cloud convection",
            note: "Example, not a calibrated product. Visual enhancement after the Day Cloud Convection preset of SatDump: channel 02 with gamma 1.70 as red and green, channel 13 from 323 K (dark) to 203 K (bright) as blue, the stretch made in kelvin through the image data function. Only meaningful by day. Needs channels 2 and 13 of one scan.",
            credit: Some(SATDUMP_CREDIT),
            requires: vec!["2", "13"],
            recipe: json!({
                "schema": 1,
                "name": "Day cloud convection",
                "description": "Visual enhancement: channel 02 red and green, channel 13 blue.",
                "roles": {
                    "red": {"channel": "2", "chain": [{"id": "gamma", "parameters": {"gamma": 170}}]},
                    "green": {"channel": "2", "chain": [{"id": "gamma", "parameters": {"gamma": 170}}]},
                    "blue": {"channel": "13", "chain": [{"id": "stretch", "parameters": {"from": 323_000, "to": 203_000}}]}
                },
                "finish": []
            }),
        },
        Example {
            id: "day-rocket-plume",
            title: "Day rocket plume",
            note: "Example, not a calibrated product. Visual enhancement after the Day Rocket Plume preset of SatDump: channel 07 from 273 K to 338 K as red, channel 08 from 233 K to 253 K as green and channel 02 as blue, the stretches made in kelvin through the image data function. Needs channels 2, 7 and 8 of one scan.",
            credit: Some(SATDUMP_CREDIT),
            requires: vec!["7", "8", "2"],
            recipe: json!({
                "schema": 1,
                "name": "Day rocket plume",
                "description": "Visual enhancement: channel 07 red, channel 08 green, channel 02 blue.",
                "roles": {
                    "red": {"channel": "7", "chain": [{"id": "stretch", "parameters": {"from": 273_000, "to": 338_000}}]},
                    "green": {"channel": "8", "chain": [{"id": "stretch", "parameters": {"from": 233_000, "to": 253_000}}]},
                    "blue": {"channel": "2"}
                },
                "finish": []
            }),
        },
    ]
}

/// The *Nighttime Microphysics* difference recipe (task 253).
fn nighttime_example() -> Example {
    Example {
        id: "nighttime-microphysics",
        title: "Nighttime microphysics",
        note: "Example, not a calibrated product. Visual enhancement after the Nighttime Microphysics preset of SatDump, made from differences of channels in kelvin through the image data function at the transmitted bit depth: red is channel 15 minus channel 13 (-6.7 to +2.6 K), green is channel 13 minus channel 07 (-3.1 to +5.2 K) and blue is channel 13 (243.55 to 292.65 K). Meant for the night, when channel 07 has no reflected sunlight. Needs channels 15, 13 and 7 of one scan, each with its scale.",
        credit: Some(SATDUMP_CREDIT),
        requires: vec!["15", "13", "7"],
        recipe: json!({
            "schema": 1,
            "name": "Nighttime microphysics",
            "description": "Visual enhancement: differences of channels 15, 13 and 07 in kelvin.",
            "roles": {
                "red": {"channel": "15"},
                "green": {"channel": "13"},
                "blue": {"channel": "7"}
            },
            "merge": {"kind": "difference", "terms": {
                "red": {"plus": "red", "minus": "green", "from": -6_700, "to": 2_600},
                "green": {"plus": "green", "minus": "blue", "from": -3_100, "to": 5_200},
                "blue": {"plus": "green", "from": 243_550, "to": 292_650}
            }},
            "finish": []
        }),
    }
}

/// The built-in examples, in the order an interface lists them.
#[must_use]
pub fn examples() -> Vec<Example> {
    let stretch = json!([{"id": "levels", "parameters": {"blackPoint": 500, "whitePoint": 9500}}]);
    let mut all = vec![
        Example {
            id: "ir-plain-7-13-15",
            title: "Infrared 7 / 13 / 15, plain",
            note: "Example, not a calibrated product. Channels 7 (shortwave window), 13 and 15 (longwave \
                   windows) as red, green and blue, each stretched by 5 % at both ends, the way the \
                   plain 7_13_15 combination of SatDump is made. The channels are inverted counts, so \
                   cold cloud tops are bright in all three and the colour only shows where the \
                   channels disagree (low cloud and fog, thin cirrus, hot ground).",
            credit: None,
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
            credit: None,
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
            credit: None,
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
        Example {
            id: "meteor-lrpt-2-2-1",
            title: "Meteor LRPT 2 / 2 / 1",
            note: "Example, not a calibrated product. The MSU-MR channel images of one Meteor-M LRPT                    pass: channel 2 as red and green and channel 1 as blue, each stretched by 5 % at                    both ends. Counts, not reflectances: the colours only say where the two channels                    differ. Channels 1 and 2 are sent in every LRPT mode of the protocol document; their                    wavelengths are not verified there. Only meaningful by day. The parts of the pass                    that were not received stay marked in the result.",
            credit: None,
            requires: vec!["2", "1"],
            recipe: json!({
                "schema": 1,
                "name": "Meteor LRPT 2 / 2 / 1",
                "description": "Example: MSU-MR channel 2 as red and green, channel 1 as blue.",
                "roles": {
                    "red": {"channel": "2", "chain": stretch},
                    "green": {"channel": "2", "chain": stretch},
                    "blue": {"channel": "1", "chain": stretch}
                },
                "finish": []
            }),
        },
    ];
    let mut colours = false_colour_examples();
    let after = colours
        .iter()
        .position(|e| e.id == "false-colour-usradioguy")
        .map_or(colours.len(), |at| at + 1);
    colours.splice(
        after..after,
        usradioguy_edition_examples()
            .into_iter()
            .chain(geocolor_examples()),
    );
    all.extend(colours);
    all.push(nighttime_example());
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compose::Recipe;
    use crate::registry::Registry;

    /// The channels the HRIT broadcast carries.
    const HRIT_CHANNELS: [&str; 7] = ["2", "7", "8", "9", "13", "14", "15"];
    /// The band names of the relayed Himawari-9 images.
    const HIMAWARI_BANDS: [&str; 2] = ["VIS", "IR1"];
    /// The MSU-MR channels every Meteor-M LRPT mode of the protocol document carries.
    const LRPT_CHANNELS: [&str; 2] = ["1", "2"];

    #[test]
    fn there_are_a_few_examples_with_distinct_identifiers() {
        let all = examples();
        assert!((2..=24).contains(&all.len()), "{}", all.len());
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
            let carried: &[&str] = if e.id.starts_with("meteor-lrpt-") {
                &LRPT_CHANNELS
            } else if e.id.contains("himawari9") {
                &HIMAWARI_BANDS
            } else {
                &HRIT_CHANNELS
            };
            assert!(
                e.requires.iter().all(|c| carried.contains(c)),
                "{}: a channel the broadcast does not carry",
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
                let scale = crate::ValueScale::new(
                    "K",
                    (0..=255_i64).map(|c| Some((150 + c) * 1000)).collect(),
                );
                let image = Image::new(8, 8, 8, samples).unwrap();
                inputs.insert(role, image.with_scale(Some(std::sync::Arc::new(scale))));
            }
            let made = compose(&recipe, inputs, &|| false);
            // The land of a GeoColor recipe is refused when it is not known where the image is.
            if e.recipe["merge"]["kind"] == "geocolor" {
                let refused = crate::ComposeError::NotGeoreferenced;
                assert_eq!(made.unwrap_err(), refused, "{}", e.id);
                assert_eq!(e.credit, Some(crate::geocolor::CREDIT));
                continue;
            }
            let image = made.unwrap();
            assert_eq!((image.width(), image.height(), image.channels()), (8, 8, 3));
        }
    }
}
