// SPDX-License-Identifier: GPL-3.0-or-later

// Test arithmetic on small counts and coordinates: the casts are exact here.
#![allow(clippy::cast_precision_loss)]

use std::sync::Arc;

use serde_json::json;

use super::project::clear_cache;
use super::*;
use crate::georef::Georeference;
use crate::image::Image;
use crate::operation::{Operation, OperationError};
use crate::param::Params;

/// An orthographic view of the Earth from over longitude 0 on the equator, a disk of radius `r` pixels
/// centred in a square image: the simplest navigation with a limb.
#[derive(Debug)]
struct Orthographic {
    side: u32,
    radius: f64,
    tag: &'static str,
}

impl Georeference for Orthographic {
    fn to_pixel(&self, latitude: f64, longitude: f64) -> Option<(f64, f64)> {
        let (lat, lon) = (latitude.to_radians(), longitude.to_radians());
        if lat.cos() * lon.cos() <= 0.0 {
            return None;
        }
        let centre = f64::from(self.side - 1) / 2.0;
        Some((
            centre + self.radius * lat.cos() * lon.sin(),
            centre - self.radius * lat.sin(),
        ))
    }

    fn to_geographic(&self, column: f64, line: f64) -> Option<(f64, f64)> {
        let centre = f64::from(self.side - 1) / 2.0;
        let (x, y) = (
            (column - centre) / self.radius,
            (centre - line) / self.radius,
        );
        let across = 1.0 - y * y;
        (x * x + y * y <= 1.0).then(|| {
            (
                y.asin().to_degrees(),
                (x / across.sqrt()).clamp(-1.0, 1.0).asin().to_degrees(),
            )
        })
    }

    fn size(&self) -> (u32, u32) {
        (self.side, self.side)
    }

    fn key(&self) -> String {
        format!("ortho-{}-{}-{}", self.side, self.radius, self.tag)
    }
}

fn globe(side: u32, tag: &'static str) -> Arc<dyn Georeference> {
    Arc::new(Orthographic {
        side,
        radius: f64::from(side) * 0.45,
        tag,
    })
}

fn blank(side: u32, value: u16) -> Image {
    Image::new(side, side, 8, vec![value; (side * side) as usize]).unwrap()
}

fn params(given: &serde_json::Value) -> Params {
    Params::resolve(&crate::operations::Overlay.parameters(), given).unwrap()
}

// ---- the packaged data -------------------------------------------------------------------------

#[test]
fn the_packaged_data_decodes_and_holds_both_layers() {
    let data = data();
    let (lines, points) = data.size(Layer::Borders);
    assert!(
        lines > 1_500 && points > 70_000,
        "{lines} lines {points} points"
    );
    let (lines, points) = data.size(Layer::States);
    assert!(
        lines > 1_000 && points > 10_000,
        "{lines} lines {points} points"
    );
    assert_eq!(data.size(Layer::Grid), (0, 0));
    // Every point is a longitude and a latitude.
    for layer in [Layer::Borders, Layer::States] {
        for line in data.lines(layer).unwrap() {
            assert!(line.len() >= 2);
            for &(lon, lat) in line {
                assert!((-180_000..=180_000).contains(&lon) && (-90_000..=90_000).contains(&lat));
            }
        }
    }
    // No artificial line along the antimeridian or the South Pole survived.
    for line in data.lines(Layer::Borders).unwrap() {
        for pair in line.windows(2) {
            assert!(!(pair[0].0.abs() == 180_000 && pair[0].0 == pair[1].0));
            assert!(!(pair[0].1 == -90_000 && pair[1].1 == -90_000));
        }
    }
}

#[test]
fn a_damaged_file_is_refused_not_read_beyond_its_end() {
    assert!(decode(DATA).is_some());
    assert!(decode(b"").is_none());
    assert!(decode(b"NOTAMAP\0\x02").is_none());
    for cut in [9, 20, 1_000, DATA.len() - 1] {
        assert!(decode(&DATA[..cut]).is_none(), "cut at {cut}");
    }
    let mut extra = DATA.to_vec();
    extra.push(0);
    assert!(decode(&extra).is_none(), "trailing octet");
}

#[test]
fn known_coastline_points_are_on_the_borders_layer() {
    // Cabo San Lucas, Punta Parinas and Cap-Vert are vertices of a coast of the 1:50 m data within 0.2 degrees.
    let lines = data().lines(Layer::Borders).unwrap();
    for (name, lat, lon) in [
        ("Cabo San Lucas", 22.88_f64, -109.91_f64),
        ("Punta Parinas", -4.68, -81.33),
        ("Cap-Vert", 14.72, -17.50),
    ] {
        let nearest = lines
            .iter()
            .flatten()
            .map(|&(x, y)| (f64::from(x) / 1000.0 - lon).hypot(f64::from(y) / 1000.0 - lat))
            .fold(f64::MAX, f64::min);
        assert!(
            nearest < 0.25,
            "{name}: nearest vertex {nearest:.3} degrees away"
        );
    }
}

// ---- the graticule -----------------------------------------------------------------------------

#[test]
fn the_graticule_has_the_equator_and_the_meridians_of_the_step() {
    let lines = grid_lines(10);
    // 17 parallels (-80 to 80) and 36 meridians.
    assert_eq!(lines.len(), 17 + 36);
    assert!(lines.iter().any(|l| l.iter().all(|&(_, lat)| lat == 0)));
    assert!(lines.iter().any(|l| l.iter().all(|&(lon, _)| lon == 0)));
    // Every point of a line is on a degree, and every line is a multiple of the step.
    for line in &lines {
        assert!(
            line.iter()
                .all(|&(lon, lat)| lon % 1000 == 0 && lat % 1000 == 0)
        );
    }
    assert_eq!(grid_lines(30).len(), 5 + 12);
    assert_eq!(grid_lines(0).len(), grid_lines(1).len());
}

// ---- the projection ----------------------------------------------------------------------------

#[test]
fn a_line_is_cut_at_the_limb_and_its_ends_are_on_it() {
    let g = Orthographic {
        side: 1_001,
        radius: 450.0,
        tag: "a",
    };
    // The equator from -120 to 120 degrees: visible from -90 to 90.
    let equator: Line = (-120..=120).map(|lon| (lon * 1000, 0)).collect();
    let out = project(&g, &[equator]);
    assert_eq!(out.len(), 1);
    let line = &out[0];
    let (first, last) = (line[0], line[line.len() - 1]);
    // The ends are the limb: a pixel 450 from the centre on the equator.
    assert!(
        (f64::from(first.0) - (500.0 - 450.0)).abs() < 0.05,
        "{first:?}"
    );
    assert!(
        (f64::from(last.0) - (500.0 + 450.0)).abs() < 0.05,
        "{last:?}"
    );
    assert!(line.iter().all(|p| (f64::from(p.1) - 500.0).abs() < 1e-3));
    // A line wholly behind the Earth gives nothing; one that leaves and comes back gives two.
    let behind: Line = (100..=170).map(|lon| (lon * 1000, 0)).collect();
    assert_eq!(project(&g, &[behind]).len(), 0);
    let loop_line: Line = [-60, -100, -120, -100, -60, 0, 60]
        .into_iter()
        .map(|lon| (lon * 1000, 10_000))
        .collect();
    assert_eq!(project(&g, &[loop_line]).len(), 2);
}

#[test]
fn a_long_edge_follows_the_curve_it_has_on_the_image() {
    let g = Orthographic {
        side: 1_001,
        radius: 450.0,
        tag: "b",
    };
    // One edge from (-40, 0) to (40, 60): a straight line in the data, a curve here.
    let edge: Line = vec![(-40_000, 0), (40_000, 60_000)];
    let out = project(&g, &[edge]);
    assert!(out[0].len() > 100, "{} points", out[0].len());
    // The middle of the edge is far from the straight chord between the ends.
    let (a, b) = (out[0][0], out[0][out[0].len() - 1]);
    let middle = out[0][out[0].len() / 2];
    let distance = super::project::distance_to_segment(middle, a, b);
    assert!(distance > 5.0, "{middle:?} is {distance} px from the chord");
}

#[test]
fn projected_layers_are_cached_per_navigation() {
    clear_cache();
    let g = globe(500, "cache");
    let first = projected(&g, Layer::Borders, 10);
    let again = projected(&g, Layer::Borders, 10);
    assert!(Arc::ptr_eq(&first, &again));
    // Another navigation is another entry; the graticule step is part of the key of the graticule only.
    let other = globe(500, "other");
    assert!(!Arc::ptr_eq(&first, &projected(&other, Layer::Borders, 10)));
    let grid10 = projected(&g, Layer::Grid, 10);
    let grid5 = projected(&g, Layer::Grid, 5);
    assert!(!Arc::ptr_eq(&grid10, &grid5));
    assert!(Arc::ptr_eq(&projected(&g, Layer::Borders, 5), &first));
    assert!(first.len() > 100, "{} runs", first.len());
}

#[test]
fn simplification_keeps_the_shape_within_the_tolerance() {
    let line: Polyline = (0..=100)
        .map(|i| (i as f32, ((i as f32) * 0.2).sin() * 0.05))
        .collect();
    let out = simplify(std::slice::from_ref(&line), 0.2);
    assert_eq!(out[0].len(), 2);
    let sharp: Polyline = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (20.0, 10.0)];
    assert_eq!(simplify(std::slice::from_ref(&sharp), 0.5)[0], sharp);
    assert_eq!(simplify(&[vec![(1.0, 1.0)]], 1.0)[0], [(1.0, 1.0)]);
}

#[test]
fn clipping_to_the_view_keeps_what_is_in_it_and_the_edge_crossing() {
    let line: Polyline = (0..20).map(|i| ((i * 50) as f32, 10.0)).collect();
    let out = clip_to_view(&[line], 200.0, 100.0, 0.0);
    assert_eq!(out.len(), 1);
    // Points 0..=4 (x 0 to 200) are inside, then one past the edge.
    assert_eq!(out[0].len(), 6);
    assert_eq!(out[0][5].0, 250.0);
    // A line wholly outside gives nothing.
    let far: Polyline = vec![(1_000.0, 1_000.0), (1_100.0, 1_000.0)];
    assert_eq!(clip_to_view(&[far], 200.0, 100.0, 10.0).len(), 0);
    // A run that enters from outside begins with the point before it.
    let enter: Polyline = vec![(-500.0, 10.0), (50.0, 10.0), (100.0, 10.0)];
    let out = clip_to_view(&[enter], 200.0, 100.0, 0.0);
    assert_eq!(out[0][0], (-500.0, 10.0));
}

// ---- the drawing -------------------------------------------------------------------------------

fn stroke(width: f32, target: u16, opacity: u32) -> Stroke {
    Stroke {
        width,
        target,
        opacity,
    }
}

#[test]
fn a_one_pixel_line_on_a_pixel_row_is_that_row_at_full_ink() {
    let mut samples = vec![0_u16; 8 * 8];
    let line: Polyline = vec![(0.0, 3.0), (7.0, 3.0)];
    draw(
        &mut samples,
        (8, 8),
        &[line],
        1.0,
        stroke(1.0, 255, 10_000),
        None,
    );
    for y in 0..8 {
        for x in 0..8 {
            let v = samples[y * 8 + x];
            if y == 3 {
                assert_eq!(v, 255, "({x},{y})");
            } else {
                assert_eq!(v, 0, "({x},{y})");
            }
        }
    }
}

#[test]
fn a_line_between_two_rows_shares_its_ink_and_the_opacity_scales_it() {
    let mut samples = vec![0_u16; 8 * 8];
    let line: Polyline = vec![(0.0, 3.5), (7.0, 3.5)];
    draw(
        &mut samples,
        (8, 8),
        std::slice::from_ref(&line),
        1.0,
        stroke(1.0, 200, 10_000),
        None,
    );
    // Coverage 0.5 on each of the two rows.
    assert_eq!(samples[3 * 8 + 4], 100);
    assert_eq!(samples[4 * 8 + 4], 100);
    assert_eq!(samples[2 * 8 + 4], 0);
    // At half opacity the ink halves; at no opacity nothing is drawn.
    let mut half = vec![0_u16; 64];
    draw(
        &mut half,
        (8, 8),
        std::slice::from_ref(&line),
        1.0,
        stroke(1.0, 200, 5_000),
        None,
    );
    assert_eq!(half[3 * 8 + 4], 50);
    let mut none = vec![7_u16; 64];
    draw(&mut none, (8, 8), &[line], 1.0, stroke(1.0, 200, 0), None);
    assert!(none.iter().all(|&v| v == 7));
}

#[test]
fn a_wide_line_is_wider_and_a_black_line_darkens() {
    let mut samples = vec![200_u16; 16 * 16];
    let line: Polyline = vec![(0.0, 8.0), (15.0, 8.0)];
    draw(
        &mut samples,
        (16, 16),
        &[line],
        1.0,
        stroke(4.0, 0, 10_000),
        None,
    );
    // Four pixels wide: three rows fully inked and half a row on each side.
    let dark: Vec<usize> = (0..16).filter(|&y| samples[y * 16 + 8] == 0).collect();
    assert_eq!(dark, [7, 8, 9]);
    assert_eq!(samples[6 * 16 + 8], 100);
    assert_eq!(samples[10 * 16 + 8], 100);
    assert_eq!(samples[5 * 16 + 8], 200);
}

#[test]
fn a_diagonal_line_is_continuous_and_stays_inside_the_image() {
    let mut samples = vec![0_u16; 32 * 32];
    let line: Polyline = vec![(-10.0, -10.0), (40.0, 40.0)];
    draw(
        &mut samples,
        (32, 32),
        &[line],
        1.0,
        stroke(1.0, 255, 10_000),
        None,
    );
    for i in 0..32 {
        assert!(samples[i * 32 + i] > 200, "the diagonal at {i}");
    }
    // Far from the diagonal nothing is drawn.
    assert_eq!(samples[31 * 32], 0);
    assert_eq!(samples[31], 0);
}

#[test]
fn the_scale_of_a_reduced_image_brings_the_line_to_the_same_place() {
    // A line at row 40 of a 100-pixel original is at row 8.5 of a 20-pixel reduction (centres align):
    // (40 + 0.5) * 0.2 - 0.5 = 7.6.
    let mut samples = vec![0_u16; 20 * 20];
    let line: Polyline = vec![(0.0, 40.0), (99.0, 40.0)];
    draw(
        &mut samples,
        (20, 20),
        &[line],
        0.2,
        stroke(1.0, 255, 10_000),
        None,
    );
    let rows: Vec<usize> = (0..20).filter(|&y| samples[y * 20 + 10] > 0).collect();
    assert!(rows.contains(&7) && rows.contains(&8), "{rows:?}");
    // The line is at 7.6: nearer the centre of row 8.
    assert!(samples[8 * 20 + 10] > samples[7 * 20 + 10]);
}

#[test]
fn the_fill_is_not_drawn_on_and_a_result_is_never_the_fill() {
    let mut samples = vec![50_u16; 8 * 8];
    samples[3 * 8 + 4] = 0;
    let line: Polyline = vec![(0.0, 3.0), (7.0, 3.0)];
    // Black ink over a fill of 0: the fill stays, and the other pixels do not become 0.
    draw(
        &mut samples,
        (8, 8),
        &[line],
        1.0,
        stroke(1.0, 0, 10_000),
        Some(0),
    );
    assert_eq!(samples[3 * 8 + 4], 0);
    assert_eq!(samples[3 * 8 + 3], 50);
    assert_eq!(samples[3 * 8 + 5], 50);
}

// ---- the operation -----------------------------------------------------------------------------

#[test]
fn the_overlay_draws_borders_and_leaves_the_rest_alone() {
    clear_cache();
    let image = blank(400, 90).with_georeference(Some(globe(400, "op1")));
    let out = crate::operations::Overlay
        .apply(image.clone(), &params(&json!({})))
        .unwrap();
    let drawn = out.samples().iter().filter(|&&v| v != 90).count();
    assert!(drawn > 500, "{drawn} pixels drawn");
    // White lines: nothing darker than the background, something at the top of the scale.
    assert!(out.samples().iter().all(|&v| v >= 90));
    assert!(out.samples().iter().any(|&v| v > 200));
    // The georeference is kept, and so is the size.
    assert!(out.georeference().is_some());
    assert_eq!((out.width(), out.height()), (400, 400));
    // Deterministic.
    let again = crate::operations::Overlay
        .apply(image, &params(&json!({})))
        .unwrap();
    assert_eq!(out, again);
}

#[test]
fn the_layers_colours_and_the_grid_are_chosen() {
    clear_cache();
    let base = blank(400, 128).with_georeference(Some(globe(400, "op2")));
    let run = |given: serde_json::Value| {
        crate::operations::Overlay
            .apply(base.clone(), &params(&given))
            .unwrap()
    };
    let borders = run(json!({}));
    let states = run(json!({"borders": false, "states": true}));
    let grid = run(json!({"borders": false, "grid": true, "gridStep": 15}));
    let black = run(json!({"colour": "black"}));
    let gray = run(json!({"colour": "gray"}));
    let count = |i: &Image| i.samples().iter().filter(|&&v| v != 128).count();
    assert!(count(&states) > 0 && count(&grid) > 0);
    assert_ne!(borders, states);
    assert_ne!(borders, grid);
    assert!(black.samples().iter().all(|&v| v <= 128) && black.samples().iter().any(|&v| v < 40));
    assert!(gray.samples().iter().all(|&v| v == 128 || v == 127));
    // A coarser grid has fewer lines than a finer one.
    let fine = run(json!({"borders": false, "grid": true, "gridStep": 5}));
    assert!(count(&fine) > count(&grid));
    // No layer is not a request.
    assert!(matches!(
        crate::operations::Overlay.check(&params(&json!({"borders": false}))),
        Err(OperationError::InvalidCombination(_))
    ));
}

#[test]
fn an_image_without_a_georeference_or_with_moved_pixels_is_refused() {
    let plain = blank(64, 1);
    assert_eq!(
        crate::operations::Overlay.apply(plain.clone(), &params(&json!({}))),
        Err(OperationError::NoGeoreference)
    );
    // A crop moves the pixels: the georeference is dropped.
    let georeferenced = plain.with_georeference(Some(globe(64, "op3")));
    let crop = crate::operations::Crop
        .apply(
            georeferenced.clone(),
            &Params::resolve(
                &crate::operations::Crop.parameters(),
                &json!({"left": 1000}),
            )
            .unwrap(),
        )
        .unwrap();
    assert!(crop.georeference().is_none());
    assert_eq!(
        crate::operations::Overlay.apply(crop, &params(&json!({}))),
        Err(OperationError::NoGeoreference)
    );
    // A change of the counts keeps it, a reduction keeps it, and so does a colour image (task 249).
    let inverted = crate::operations::Invert
        .apply(
            georeferenced.clone(),
            &Params::resolve(&crate::operations::Invert.parameters(), &json!({})).unwrap(),
        )
        .unwrap();
    assert!(inverted.georeference().is_some());
    assert!(georeferenced.reduced(16).georeference().is_some());
    let colour = Image::new_color(2, 2, 3, vec![0; 12]).unwrap();
    assert!(
        colour
            .with_georeference(Some(globe(2, "c")))
            .georeference()
            .is_some()
    );
}

/// Task 249: the borders are burned into a colour image (RGB and RGBA) after a colour step, in the
/// colour chosen, the alpha made opaque under the line, the pixels away from the lines unchanged.
#[test]
fn the_borders_are_drawn_on_a_colour_image() {
    clear_cache();
    for channels in [3_u8, 4] {
        let side = 400_u32;
        let cells = (side * side) as usize * usize::from(channels);
        let samples: Vec<u16> = (0..cells)
            .map(|i| if channels == 4 && i % 4 == 3 { 0 } else { 40 })
            .collect();
        let image = Image::new_color(side, side, channels, samples)
            .unwrap()
            .with_georeference(Some(globe(side, "colour")));
        let out = crate::operations::Overlay
            .apply(image.clone(), &params(&json!({"colour": "white"})))
            .unwrap();
        assert_eq!(out.channels(), channels);
        let pixels = out.samples().chunks(usize::from(channels));
        let drawn: Vec<&[u16]> = pixels.filter(|p| p[0] > 40).collect();
        assert!(!drawn.is_empty(), "{channels} channels");
        assert!(drawn.iter().all(|p| p[0] == p[1] && p[1] == p[2]));
        assert!(drawn.iter().any(|p| p[0] >= 250));
        if channels == 4 {
            assert!(drawn.iter().all(|p| p[3] > 0));
        }
        let unchanged = out
            .samples()
            .iter()
            .zip(image.samples())
            .filter(|(a, b)| a == b)
            .count();
        assert!(unchanged > cells / 2);
        let black = crate::operations::Overlay
            .apply(image, &params(&json!({"colour": "black"})))
            .unwrap();
        assert!(
            black
                .samples()
                .chunks(usize::from(channels))
                .any(|p| p[0] == 0)
        );
    }
    // A chain may now put the overlay after a gradient: the gradient keeps the georeference.
    let chain = crate::Chain::from_json(
        &json!([{"id": "gradient", "parameters": {"preset": "goestools-ir"}}, {"id": "overlay"}]),
        &crate::Registry::standard(),
    );
    assert!(chain.is_ok(), "{chain:?}");
}

#[test]
fn a_reduced_preview_draws_the_same_lines_smaller() {
    clear_cache();
    let full = blank(800, 0).with_georeference(Some(globe(800, "op4")));
    let small = full.reduced(200);
    assert_eq!(small.width(), 200);
    let p = params(&json!({"width": 20}));
    let big = crate::operations::Overlay.apply(full, &p).unwrap();
    let little = crate::operations::Overlay.apply(small, &p).unwrap();
    // The mean ink per area is about the same at both sizes (a 2 px line at 800 is a 0.5 px line at 200).
    let mean = |i: &Image| -> f64 {
        i.samples().iter().map(|&v| f64::from(v)).sum::<f64>() / i.samples().len() as f64
    };
    let ratio = mean(&little) / mean(&big);
    assert!((0.6..1.6).contains(&ratio), "ratio {ratio:.2}");
}

#[test]
fn the_overlay_is_a_positional_operation_in_a_composition_and_a_known_error() {
    use crate::compose::Recipe;
    let recipe = json!({
        "schema": 1, "name": "x",
        "roles": {"red": {"channel": "13", "chain": [{"id": "overlay"}]},
                  "green": {"channel": "2"}, "blue": {"channel": "7"}},
        "finish": []
    });
    let error = Recipe::from_json(&recipe, &crate::Registry::standard()).unwrap_err();
    assert_eq!(error.code, "positional_in_composition");
    assert_eq!(error.field, "roles.red.chain[0]");
}
