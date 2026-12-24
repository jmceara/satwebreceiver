// SPDX-License-Identifier: GPL-3.0-or-later

//! Editing a derived version from its recipe (task 273) through the real store, database, index and
//! worker: the chain applied after the combination of a composition (the map overlay a rule draws, or
//! that the operator adds) is previewed and stored, recorded in the processing history with the
//! recipe and the parents, and the recorded recipe read back makes the same version again; a grid
//! added to it makes a new one. The chain after the combination takes the overlay and the legend band
//! only. A reduced preview finds the navigation of the full-size picture.

use std::fmt::Write as _;

use serde_json::{Value, json};
use swr_image_proc::Image;
use swr_image_proc::compose::{Recipe, examples};

use super::*;
use crate::enhance::compose::Sources;
use crate::enhance::{Output, PostError, post_chain, reduction_of};

const CH13: &str = include_str!("../../tests/data/data-functions/ch13.txt");

/// A navigated 60-pixel full disk of `channel` (the test disk of task 246), the infrared calibrated.
fn navigated(channel: &str) -> StoredProduct {
    let mut product = super::overlay::disk(&format!("nav-{channel}.png"), true);
    product.record = product
        .record
        .replace("image.channel=13", &format!("image.channel={channel}"));
    if channel != "2" {
        let text = CH13.replace('\\', "\\\\").replace('\n', "\\x0A");
        let _ = writeln!(product.record, "lrit.data_function={text}");
    }
    product
}

/// The false colour of the two navigated channels, ready to compose.
fn false_colour(station: &Station) -> (Sources, Recipe, Value) {
    station.offer(navigated("2"));
    station.offer(navigated("13"));
    wait("both originals are indexed", || station.all().len() == 2);
    let all = station.all();
    let of = |channel: &str| {
        all.iter()
            .find(|p| p.entry.channel.as_deref() == Some(channel))
            .unwrap()
            .clone()
    };
    let value = examples()
        .into_iter()
        .find(|e| e.id == "false-colour-fc")
        .unwrap()
        .recipe;
    let recipe = ImageIndex::composition_recipe(&value).unwrap();
    let sources = Sources {
        red: of("2"),
        green: of("13"),
        blue: of("13"),
    };
    (sources, recipe, value)
}

/// The chain as the record writes it: every parameter written out.
fn written(post: &Value) -> Value {
    post_chain(post).unwrap().unwrap().to_json()
}

fn output(post: &Value) -> Output {
    Output {
        post: post_chain(post).unwrap(),
        rule: None,
        neighbour: None,
    }
}

#[test]
fn a_grid_after_the_combination_is_previewed_stored_recorded_and_read_back() {
    let station = station();
    let (sources, recipe, _) = false_colour(&station);
    let borders =
        json!([{"id": "overlay", "parameters": {"borders": true, "states": false, "grid": false}}]);

    // The preview shows the borders: another picture than the composition alone, of the same size.
    let plain = station
        .index
        .compose_preview(&sources, &recipe, 64)
        .unwrap();
    let drawn = station
        .index
        .compose_preview_with(&sources, &recipe, 64, &output(&borders))
        .unwrap();
    assert_eq!(
        (drawn.width, drawn.height, drawn.channels),
        (plain.width, plain.height, 3)
    );
    assert_ne!(drawn.png, plain.png);

    // Stored with the borders: another version than the composition alone.
    let first = station
        .index
        .compose_save_with(&sources, &recipe, &output(&borders))
        .unwrap();
    assert!(first.version.created);
    let alone = station.index.compose_save(&sources, &recipe).unwrap();
    assert_ne!(alone.version.id, first.version.id);

    // The recipe is recorded with the chain after the combination and the three parents by role.
    let record = station.index.processing_of(&first.version.id).unwrap();
    assert_eq!(record.kind, "composition");
    let recorded = record.recipe.clone().unwrap();
    assert_eq!(recorded["post"], written(&borders));
    let roles: Vec<(&str, &str)> = record
        .parents
        .iter()
        .map(|(role, id, _)| (role.as_str(), id.as_str()))
        .collect();
    assert_eq!(
        roles,
        [
            ("red", sources.red.entry.id.as_str()),
            ("green", sources.green.entry.id.as_str()),
            ("blue", sources.blue.entry.id.as_str()),
        ]
    );

    // What the editor reads back (the recipe without `post`, the post chain apart, the parents) makes
    // the same version: nothing new is stored.
    let mut read_back = recorded.clone();
    let post = read_back.as_object_mut().unwrap().remove("post").unwrap();
    let again = station
        .index
        .compose_save_with(
            &sources,
            &ImageIndex::composition_recipe(&read_back).unwrap(),
            &output(&post),
        )
        .unwrap();
    assert!(!again.version.created);
    assert_eq!(again.version.id, first.version.id);

    // The operator enables the grid: a new version, the first one stays.
    let grid = json!([{"id": "overlay", "parameters": {"borders": true, "states": false, "grid": true, "gridStep": 15}}]);
    let edited = station
        .index
        .compose_save_with(&sources, &recipe, &output(&grid))
        .unwrap();
    assert!(edited.version.created);
    assert_ne!(edited.version.id, first.version.id);
    assert!(station.index.processing_of(&first.version.id).is_some());
    let edited_record = station.index.processing_of(&edited.version.id).unwrap();
    assert_eq!(edited_record.recipe.unwrap()["post"], written(&grid));
    station.stop();
}

#[test]
fn the_chain_after_the_combination_takes_the_overlay_and_the_legend_only() {
    assert!(post_chain(&json!([])).unwrap().is_none());
    let both = post_chain(&json!([{"id": "overlay"}, {"id": "annotate"}]))
        .unwrap()
        .unwrap();
    assert_eq!(both.steps().len(), 2);
    assert_eq!(
        post_chain(&json!([{"id": "gradient", "parameters": {"preset": "goestools-ir"}}]))
            .unwrap_err(),
        PostError::NotAllowed { step: 0 }
    );
    assert_eq!(
        post_chain(&json!([{"id": "overlay"}, {"id": "invert"}])).unwrap_err(),
        PostError::NotAllowed { step: 1 }
    );
    assert!(matches!(
        post_chain(&json!([{"id": "no-such-operation"}])),
        Err(PostError::Chain(
            swr_image_proc::ChainError::UnknownOperation { step: 0 }
        ))
    ));
}

#[test]
fn a_reduced_preview_has_the_size_the_full_picture_reduces_to() {
    for (width, height, side) in [
        (5424, 5424, 1024),
        (1000, 600, 64),
        (601, 1999, 333),
        (60, 60, 64),
        (7, 3, 2),
    ] {
        let samples = vec![0_u16; width as usize * height as usize];
        let image = Image::new(width, height, 8, samples).unwrap().reduced(side);
        assert_eq!(
            reduction_of((width, height), side),
            (image.width(), image.height()),
            "{width} x {height} to {side}"
        );
    }
}

/// A composite with the chain after the combination is stored and recorded the same way.
#[test]
fn a_composite_records_the_chain_after_the_combination() {
    let station = station();
    station.offer(navigated("2"));
    station.offer(navigated("13"));
    station.offer(navigated("15"));
    wait("the originals are indexed", || station.all().len() == 3);
    let all = station.all();
    let value = swr_image_proc::composite::examples()
        .into_iter()
        .find(|e| e.id == "fc-ir-cold-tops-blend")
        .unwrap()
        .recipe;
    let recipe = ImageIndex::composite_recipe(&value).unwrap();
    let sources = crate::enhance::composite::CompositeSources::new(
        recipe
            .slots()
            .into_iter()
            .map(|slot| {
                let product = all
                    .iter()
                    .find(|p| p.entry.channel.as_deref() == Some(slot.channel.as_str()))
                    .unwrap()
                    .clone();
                (slot, product)
            })
            .collect(),
    );
    let borders = json!([{"id": "overlay", "parameters": {"borders": true}}]);
    let plain = station
        .index
        .composite_preview(&sources, &recipe, 64)
        .unwrap();
    let drawn = station
        .index
        .composite_preview_with(&sources, &recipe, 64, &output(&borders))
        .unwrap();
    assert_ne!(drawn.png, plain.png);
    let saved = station
        .index
        .composite_save_with(&sources, &recipe, &output(&borders))
        .unwrap();
    let record = station.index.processing_of(&saved.version.id).unwrap();
    assert_eq!(record.kind, "composite");
    assert_eq!(record.recipe.unwrap()["post"], written(&borders));
    station.stop();
}
