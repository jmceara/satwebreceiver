// SPDX-License-Identifier: GPL-3.0-or-later

use serde_json::{Value, json};

use super::*;
use crate::compose::{Role, SourceFacts};
use crate::registry::Registry;

fn rgb(width: u32, height: u32, pixels: &[[u16; 3]]) -> Image {
    Image::new_color(width, height, 3, pixels.iter().flatten().copied().collect()).unwrap()
}

fn rgba(width: u32, height: u32, pixels: &[[u16; 4]]) -> Image {
    Image::new_color(width, height, 4, pixels.iter().flatten().copied().collect()).unwrap()
}

fn pixel(image: &Image, i: usize) -> Vec<u16> {
    let c = usize::from(image.channels());
    image.samples()[i * c..(i + 1) * c].to_vec()
}

// ---- blend -------------------------------------------------------------------------------------

#[test]
fn a_blend_is_exact_at_the_opacity_and_the_ends_are_the_inputs() {
    let base = rgb(2, 1, &[[100, 0, 0], [10, 20, 30]]);
    let top = rgb(2, 1, &[[0, 200, 0], [250, 250, 250]]);
    // 55 %: 100 * 0.45 = 45; 200 * 0.55 = 110.
    let out = combine(&base, &top, Mode::Blend { opacity: 5_500 }, None).unwrap();
    assert_eq!(pixel(&out, 0), [45, 110, 0]);
    // 10 * 0.45 + 250 * 0.55 = 142; 20 * 0.45 + 137.5 = 146.5 -> 147 (half up); 30 * 0.45 + 137.5 = 151.
    assert_eq!(pixel(&out, 1), [142, 147, 151]);
    assert_eq!(
        combine(&base, &top, Mode::Blend { opacity: 0 }, None).unwrap(),
        base
    );
    assert_eq!(
        combine(&base, &top, Mode::Blend { opacity: 10_000 }, None).unwrap(),
        top
    );
    assert_eq!((out.channels(), out.bits()), (3, 8));
}

#[test]
fn the_alpha_of_the_top_counts_in_a_blend() {
    let base = rgb(1, 1, &[[100, 100, 100]]);
    // alpha 128 at 100 %: 100 + (0 - 100) * 128 / 255 = 49.8 -> 50.
    let half = rgba(1, 1, &[[0, 0, 0, 128]]);
    let out = combine(&base, &half, Mode::Blend { opacity: 10_000 }, None).unwrap();
    assert_eq!(pixel(&out, 0), [50, 50, 50]);
    // Fully transparent: the base, whatever the opacity.
    let clear = rgba(1, 1, &[[255, 0, 0, 0]]);
    assert_eq!(
        combine(&base, &clear, Mode::Blend { opacity: 10_000 }, None).unwrap(),
        base
    );
}

#[test]
fn a_base_with_transparency_keeps_an_alpha_channel_in_the_result() {
    // A transparent base shows the top; an opaque top over a half base gives an opaque pixel.
    let base = rgba(2, 1, &[[9, 9, 9, 0], [50, 60, 70, 128]]);
    let top = rgb(2, 1, &[[200, 100, 50], [200, 100, 50]]);
    let out = combine(&base, &top, Mode::Blend { opacity: 10_000 }, None).unwrap();
    assert_eq!(out.channels(), 4);
    assert_eq!(pixel(&out, 0), [200, 100, 50, 255]);
    assert_eq!(pixel(&out, 1), [200, 100, 50, 255]);
    // Half-transparent top over a half-transparent base: alpha 128 + 128 * (1 - 0.502) = 191.7 -> 192.
    let top = rgba(1, 1, &[[0, 0, 0, 128]]);
    let base = rgba(1, 1, &[[255, 255, 255, 128]]);
    let out = combine(&base, &top, Mode::Blend { opacity: 10_000 }, None).unwrap();
    assert_eq!(out.samples()[3], 192);
    // Nothing on both sides: nothing.
    let out = combine(
        &rgba(1, 1, &[[1, 2, 3, 0]]),
        &rgba(1, 1, &[[4, 5, 6, 0]]),
        Mode::Blend { opacity: 10_000 },
        None,
    )
    .unwrap();
    assert_eq!(out.samples(), [1, 2, 3, 0]);
}

// ---- layer -------------------------------------------------------------------------------------

#[test]
fn a_layer_on_alpha_shows_only_the_opaque_part_of_the_top() {
    let base = rgb(3, 1, &[[10, 10, 10], [10, 10, 10], [10, 10, 10]]);
    let top = rgba(3, 1, &[[255, 0, 0, 0], [0, 255, 0, 255], [0, 0, 255, 51]]);
    let out = combine(&base, &top, Mode::Layer { key: Key::Alpha }, None).unwrap();
    assert_eq!(pixel(&out, 0), [10, 10, 10]);
    assert_eq!(pixel(&out, 1), [0, 255, 0]);
    // alpha 51 = 20 %: 10 * 0.8 + 255 * 0.2 = 59 on blue, 10 * 0.8 = 8 elsewhere.
    assert_eq!(pixel(&out, 2), [8, 8, 59]);
}

#[test]
fn a_layer_on_alpha_needs_a_top_with_transparency() {
    let base = rgb(1, 1, &[[1, 1, 1]]);
    let top = rgb(1, 1, &[[9, 9, 9]]);
    assert_eq!(
        combine(&base, &top, Mode::Layer { key: Key::Alpha }, None),
        Err(CompositeError::NoTransparency)
    );
}

#[test]
fn a_layer_on_a_colour_key_drops_what_is_within_the_tolerance() {
    let base = rgb(3, 1, &[[5, 5, 5], [5, 5, 5], [5, 5, 5]]);
    let top = rgb(3, 1, &[[0, 0, 0], [3, 2, 4], [40, 0, 0]]);
    let key = Key::Colour {
        colour: [0, 0, 0],
        tolerance: 4,
    };
    let out = combine(&base, &top, Mode::Layer { key }, None).unwrap();
    // The key and a pixel within 4 on every channel are transparent; the third is shown.
    assert_eq!(pixel(&out, 0), [5, 5, 5]);
    assert_eq!(pixel(&out, 1), [5, 5, 5]);
    assert_eq!(pixel(&out, 2), [40, 0, 0]);
    // A tolerance of 0 is an exact match only.
    let exact = Key::Colour {
        colour: [0, 0, 0],
        tolerance: 0,
    };
    let out = combine(&base, &top, Mode::Layer { key: exact }, None).unwrap();
    assert_eq!(pixel(&out, 1), [3, 2, 4]);
    // A top that also has alpha: the key wins where it matches.
    let top = rgba(1, 1, &[[0, 0, 0, 255]]);
    let out = combine(&rgb(1, 1, &[[7, 7, 7]]), &top, Mode::Layer { key }, None).unwrap();
    assert_eq!(pixel(&out, 0), [7, 7, 7]);
}

// ---- day and night -----------------------------------------------------------------------------

#[test]
fn the_day_weight_follows_the_elevation_through_the_twilight() {
    let (low, high) = (0, 80);
    assert_eq!(day_weight(Some(-50), low, high), 0);
    assert_eq!(day_weight(Some(0), low, high), 0);
    assert_eq!(day_weight(Some(40), low, high), 32_768);
    assert_eq!(day_weight(Some(80), low, high), 65_536);
    assert_eq!(day_weight(Some(900), low, high), 65_536);
    // Off the disk it is night.
    assert_eq!(day_weight(None, low, high), 0);
    // Monotonic.
    let mut previous = 0;
    for e in -10..=90 {
        let w = day_weight(Some(e), low, high);
        assert!(w >= previous);
        previous = w;
    }
}

#[test]
fn a_day_night_merge_mixes_the_renditions_by_the_elevation_of_each_pixel() {
    // Four pixels at elevations -2, 0 (edge), 4 (middle) and 9 degrees; the band is 0 to 8.
    let elevations = [-20, 0, 40, 90];
    let grid = ElevationGrid::build(4, 1, 1, |x, _| Some(elevations[x as usize]));
    let day = rgb(4, 1, &[[200, 200, 200]; 4]);
    let night = rgb(4, 1, &[[100, 0, 50]; 4]);
    let mode = Mode::DayNight {
        twilight_low: 0,
        twilight_high: 80,
    };
    let out = combine(&day, &night, mode, Some(&grid)).unwrap();
    assert_eq!(pixel(&out, 0), [100, 0, 50]);
    assert_eq!(pixel(&out, 1), [100, 0, 50]);
    assert_eq!(pixel(&out, 2), [150, 100, 125]);
    assert_eq!(pixel(&out, 3), [200, 200, 200]);
    // A pixel off the disk is the night rendition.
    let off = ElevationGrid::build(4, 1, 1, |_, _| None);
    assert_eq!(combine(&day, &night, mode, Some(&off)).unwrap(), night);
    assert_eq!(
        combine(&day, &night, mode, None),
        Err(CompositeError::NoElevation)
    );
}

#[test]
fn the_elevation_grid_interpolates_and_knows_what_is_off_the_disk() {
    // A linear field: tenths of a degree equal to the column times ten, 100 px wide, a sample every 16.
    let grid = ElevationGrid::build(100, 40, 16, |x, _| Some(i32::try_from(x).unwrap() * 10));
    for x in [0_u32, 1, 15, 16, 37, 63, 99] {
        assert_eq!(grid.at(x, 7), Some(i32::try_from(x).unwrap() * 10), "x {x}");
    }
    assert_eq!(ElevationGrid::samples_of(100, 40, 16), (8, 4));
    // The left half off the disk: a pixel with a valid neighbour sample is still valid (a thin rim),
    // one far inside the off-disk area is not.
    let half = ElevationGrid::build(100, 40, 16, |x, _| (x >= 50).then_some(100));
    assert_eq!(half.at(2, 3), None);
    assert_eq!(half.at(90, 3), Some(100));
    assert_eq!(half.at(58, 3), Some(100));
    assert!(half.at(49, 3).is_some());
}

// ---- refusals of the engine --------------------------------------------------------------------

#[test]
fn renditions_of_another_size_or_without_colour_are_refused() {
    let a = rgb(2, 1, &[[1, 1, 1]; 2]);
    let b = rgb(1, 2, &[[1, 1, 1]; 2]);
    assert_eq!(
        combine(&a, &b, Mode::Blend { opacity: 5_000 }, None),
        Err(CompositeError::Shape)
    );
    let gray = Image::new(2, 1, 8, vec![1, 2]).unwrap();
    assert_eq!(
        combine(&gray, &a, Mode::Blend { opacity: 5_000 }, None),
        Err(CompositeError::NotColour(Part::Base))
    );
    assert_eq!(
        combine(&a, &gray, Mode::Blend { opacity: 5_000 }, None),
        Err(CompositeError::NotColour(Part::Top))
    );
}

// ---- the recipe --------------------------------------------------------------------------------

fn registry() -> Registry {
    Registry::standard()
}

fn parse(value: &Value) -> Result<CompositeRecipe, RecipeError> {
    CompositeRecipe::from_json(value, &registry())
}

fn first_example() -> Value {
    examples()[0].recipe.clone()
}

#[test]
fn every_example_is_a_valid_labelled_recipe_that_round_trips() {
    let all = examples();
    assert_eq!(all.len(), 3);
    for example in &all {
        assert!(
            example.note.starts_with(EXAMPLE_NOTICE),
            "{} is not labelled",
            example.id
        );
        assert_ne!(example.credit, "");
        let recipe = parse(&example.recipe).unwrap_or_else(|e| panic!("{}: {e}", example.id));
        let again = parse(&recipe.to_json()).unwrap();
        assert_eq!(recipe.canonical(), again.canonical(), "{}", example.id);
        // The channels listed are the ones the recipe reads.
        let mut channels: Vec<String> = recipe.slots().into_iter().map(|s| s.channel).collect();
        channels.sort();
        channels.dedup();
        let mut wanted: Vec<String> = example.requires.iter().map(|c| (*c).to_owned()).collect();
        wanted.sort();
        assert_eq!(channels, wanted, "{}", example.id);
    }
    let ids: Vec<&str> = all.iter().map(|e| e.id).collect();
    assert_eq!(
        ids,
        [
            "fc-ir-cold-tops-blend",
            "fc-ir-cold-tops-layer",
            "fc-day-ir-night"
        ]
    );
}

#[test]
fn the_canonical_text_ignores_the_name_and_follows_the_mode() {
    let a = parse(&first_example()).unwrap();
    let mut renamed = first_example();
    renamed["name"] = json!("Another name");
    renamed["description"] = json!("Another description");
    assert_eq!(parse(&renamed).unwrap().canonical(), a.canonical());
    let b = a.with_mode(Mode::Blend { opacity: 4_000 });
    assert_ne!(b.canonical(), a.canonical());
    assert!(a.canonical().contains("blend{opacity=5500}"));
}

#[test]
fn the_slots_name_every_source_with_its_part_and_role() {
    let recipe = parse(&first_example()).unwrap();
    let slots = recipe.slots();
    let labels: Vec<String> = slots.iter().map(Slot::label).collect();
    assert!(labels.contains(&"top".to_owned()), "{labels:?}");
    assert!(labels.iter().any(|l| l.starts_with("base.")));
    assert_eq!(slots.iter().filter(|s| s.part == Part::Top).count(), 1);
    assert_eq!(
        slots.iter().find(|s| s.part == Part::Top).unwrap().channel,
        "15"
    );
    assert!(
        slots
            .iter()
            .filter(|s| s.part == Part::Base)
            .all(|s| s.role.is_some())
    );
}

fn refused(change: impl FnOnce(&mut Value)) -> RecipeError {
    let mut value = first_example();
    change(&mut value);
    parse(&value).unwrap_err()
}

#[test]
#[allow(clippy::too_many_lines)]
fn a_recipe_that_is_not_valid_names_the_member_and_a_stable_code() {
    let at = |e: RecipeError, field: &str, code: &str| {
        assert_eq!((e.field.as_str(), e.code), (field, code), "{e}");
    };
    at(refused(|v| v["schema"] = json!(2)), "schema", "schema");
    at(refused(|v| v["name"] = json!("")), "name", "name");
    at(
        refused(|v| v["extra"] = json!(1)),
        "$.extra",
        "unknown_member",
    );
    at(
        refused(|v| {
            v.as_object_mut().unwrap().remove("mode");
        }),
        "mode",
        "missing",
    );
    at(
        refused(|v| {
            v.as_object_mut().unwrap().remove("top");
        }),
        "top",
        "missing",
    );
    at(
        refused(|v| v["mode"] = json!({"type": "blend", "opacity": 10_001})),
        "mode.opacity",
        "parameter",
    );
    at(
        refused(|v| v["mode"] = json!({"type": "blend", "opacity": -1})),
        "mode.opacity",
        "parameter",
    );
    at(
        refused(|v| v["mode"] = json!({"type": "wipe"})),
        "mode.type",
        "parameter",
    );
    at(
        refused(|v| v["mode"] = json!({"type": "blend", "opacity": 5, "key": {}})),
        "mode.key",
        "unknown_member",
    );
    at(
        refused(|v| v["mode"] = json!({"type": "dayNight", "twilightLow": 80, "twilightHigh": 0})),
        "mode",
        "invalid_combination",
    );
    at(
        refused(|v| {
            v["mode"] = json!({"type": "dayNight", "twilightLow": -500, "twilightHigh": 0});
        }),
        "mode.twilightLow",
        "parameter",
    );
    at(
        refused(|v| {
            v["mode"] = json!({"type": "layer", "key": {"type": "colour", "colour": "red", "tolerance": 1}});
        }),
        "mode.key.colour",
        "parameter",
    );
    at(
        refused(
            |v| v["mode"] = json!({"type": "layer", "key": {"type": "colour", "colour": "#000000", "tolerance": 300}}),
        ),
        "mode.key.tolerance",
        "parameter",
    );
    at(
        refused(|v| v["top"]["chain"] = json!([])),
        "top.chain",
        "not_colour",
    );
    at(
        refused(|v| v["top"]["chain"] = json!([{"id": "invert"}])),
        "top.chain",
        "not_colour",
    );
    at(
        refused(|v| v["top"]["chain"] = json!([{"id": "rotate"}, {"id": "gradient"}])),
        "top.chain[0]",
        "geometry_in_rendition",
    );
    at(
        refused(|v| v["top"]["chain"] = json!([{"id": "nope"}])),
        "top.chain[0]",
        "unknown_operation",
    );
    at(
        refused(|v| v["base"] = json!({"composition": {"schema": 1}, "channel": "2"})),
        "base",
        "shape",
    );
    at(
        refused(|v| v["base"]["composition"]["roles"]["red"]["channel"] = json!("")),
        "base.composition.roles.red.channel",
        "channel",
    );
}

#[test]
fn the_modes_round_trip_through_json() {
    for mode in [
        json!({"type": "blend", "opacity": 0}),
        json!({"type": "layer", "key": {"type": "alpha"}}),
        json!({"type": "layer", "key": {"type": "colour", "colour": "#0a0b0c", "tolerance": 7}}),
        json!({"type": "dayNight", "twilightLow": -60, "twilightHigh": 100}),
    ] {
        let parsed = mode_from_json(&mode, "mode").unwrap();
        assert_eq!(parsed.to_json(), mode);
    }
}

// ---- matching ----------------------------------------------------------------------------------

const T0: i64 = 1_763_000_000_000;

fn fact(channel: &str, at: i64) -> SourceFacts {
    SourceFacts {
        satellite: Some("GOES-19".to_owned()),
        region: Some("FD".to_owned()),
        channel: Some(channel.to_owned()),
        time_unix_ms: at,
        complete: true,
        coverage_known: false,
        derived: false,
        reception: None,
    }
}

fn slot(part: Part, role: Option<Role>, channel: &str) -> Slot {
    Slot {
        part,
        role,
        channel: channel.to_owned(),
    }
}

type Scan = Vec<(Slot, SourceFacts)>;

fn scan() -> Scan {
    vec![
        (slot(Part::Base, Some(Role::Red), "2"), fact("02", T0)),
        (
            slot(Part::Base, Some(Role::Green), "13"),
            fact("13", T0 + 1_000),
        ),
        (slot(Part::Top, None, "15"), fact("15", T0 + 2_000)),
    ]
}

#[test]
fn sources_of_one_scan_match_and_each_rule_names_the_slot_at_fault() {
    assert_eq!(match_slots(&scan()), Ok(()));
    let reason = |change: &dyn Fn(&mut Scan)| {
        let mut slots = scan();
        change(&mut slots);
        match_slots(&slots).unwrap_err()
    };
    let e = reason(&|s| s[2].1.time_unix_ms = T0 + 61_000);
    assert_eq!(
        (e.reason, e.slot.as_str()),
        (MismatchReason::TimeApart, "top")
    );
    assert_eq!(e.against.as_deref(), Some("base.red"));
    // Exactly at the tolerance is still the same scan.
    let mut at_limit = scan();
    at_limit[2].1.time_unix_ms = T0 + 60_000;
    assert_eq!(match_slots(&at_limit), Ok(()));
    let e = reason(&|s| s[1].1.derived = true);
    assert_eq!(
        (e.reason, e.slot.as_str()),
        (MismatchReason::Derived, "base.green")
    );
    let e = reason(&|s| s[0].1.complete = false);
    assert_eq!(
        (e.reason, e.slot.as_str()),
        (MismatchReason::Incomplete, "base.red")
    );
    let e = reason(&|s| s[2].1.satellite = Some("GOES-18".to_owned()));
    assert_eq!(
        (e.reason, e.slot.as_str()),
        (MismatchReason::DifferentSatellite, "top")
    );
    let e = reason(&|s| s[1].1.region = Some("M1".to_owned()));
    assert_eq!(
        (e.reason, e.slot.as_str()),
        (MismatchReason::DifferentRegion, "base.green")
    );
    let e = reason(&|s| s[2].1.channel = Some("14".to_owned()));
    assert_eq!(
        (e.reason, e.slot.as_str()),
        (MismatchReason::WrongChannel, "top")
    );
    let e = reason(&|s| s[0].1.channel = None);
    assert_eq!(e.reason, MismatchReason::MissingChannel);
    let e = reason(&|s| s[0].1.satellite = None);
    assert_eq!(e.reason, MismatchReason::UnknownSatellite);
    let e = reason(&|s| s[0].1.region = None);
    assert_eq!(e.reason, MismatchReason::UnknownRegion);
}

#[test]
fn the_same_source_may_feed_two_slots_and_channels_match_as_numbers() {
    // Channel 13 is both the green role of the false colour and the top of the layer.
    let slots = vec![
        (slot(Part::Base, Some(Role::Red), "2"), fact("2", T0)),
        (slot(Part::Base, Some(Role::Green), "13"), fact("13", T0)),
        (slot(Part::Top, None, "13"), fact("13", T0)),
    ];
    assert_eq!(match_slots(&slots), Ok(()));
    assert_eq!(match_slots(&[]), Ok(()));
}
