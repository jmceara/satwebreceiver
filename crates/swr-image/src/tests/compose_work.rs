// SPDX-License-Identifier: GPL-3.0-or-later

//! Comparison animations and contact sheets (task 250) through the real store, database, index,
//! renditions and worker: the frames of several product lines matched by scan time with a gap where a
//! line has none, the panels and their labels, the cross-fade and the wipe frame by frame, the
//! contact sheet as a listed product with a thumbnail, the limits and the refusals.

use gif::{ColorOutput, DecodeOptions};
use swr_image_proc::animation::layout::{Plane, geometry, label_height};
use swr_image_proc::animation::{Format, Layout, Output, Style, Timing};

use super::*;
use crate::animation::{
    FrameRef, JobView, Line, LineFacts, Panels, Settings, Sheet, SheetPanel, State, SubmitError,
    Transition, Work, frames,
};
use crate::thumbnail::tests::encode_test_png;

const WIDTH: u32 = 160;
const HEIGHT: u32 = 120;

fn pixel(x: usize, y: usize, shift: usize) -> u32 {
    u32::try_from((x * 3 + y * 2 + shift * 70) % 200 + 20).unwrap()
}

fn picture(name: &str, minute: u64, channel: &str, shift: usize) -> StoredProduct {
    let mut product = image(name, minute, channel, "Full Disk", "complete");
    product.bytes = encode_test_png(WIDTH, HEIGHT, 8, 0, 0, |x, y| pixel(x, y, shift), |_| 0);
    product
}

fn index_one(station: &Station, product: StoredProduct) -> IndexedProduct {
    let before = station.all().len();
    station.offer(product);
    wait("the product is indexed", || {
        station.all().len() == before + 1
    });
    station
        .all()
        .into_iter()
        .max_by_key(|p| p.entry.indexed_at)
        .unwrap()
}

/// A product line: `minutes` of a channel, oldest first, with its frames.
fn line(station: &Station, channel: &str, minutes: &[u64], shift: usize) -> Line {
    let frames = minutes
        .iter()
        .map(|minute| {
            let product = index_one(
                station,
                picture(&format!("{channel}-{minute}.png"), *minute, channel, shift),
            );
            FrameRef {
                id: product.entry.id.clone(),
                time: product.entry.product_time,
            }
        })
        .collect();
    Line {
        facts: LineFacts {
            satellite: "goes-19".to_owned(),
            product_type: "image-abi".to_owned(),
            channel: Some(channel.to_owned()),
            region: Some("Full Disk".to_owned()),
            rule: None,
        },
        label: None,
        frames,
    }
}

fn output(fps: u32) -> Output {
    Output {
        format: Format::Gif,
        fps,
        max_side: 512,
        dwell_last_ms: 0,
    }
}

fn range() -> (std::time::SystemTime, std::time::SystemTime) {
    (
        UNIX_EPOCH + Duration::from_secs(BASE_TIME),
        UNIX_EPOCH + Duration::from_secs(BASE_TIME + 86_400),
    )
}

fn panels(lines: Vec<Line>, layout: Layout) -> Panels {
    let (from, to) = range();
    Panels {
        from,
        to,
        layout,
        lines,
        output: output(5),
    }
}

fn transition(lines: Vec<Line>, style: Style) -> Transition {
    let (from, to) = range();
    Transition {
        from,
        to,
        style,
        timing: Timing {
            fps: 5,
            hold_ms: 200,
            transition_ms: 400,
        },
        lines,
        output: output(5),
    }
}

fn finished(station: &Station, view: &JobView) -> JobView {
    let mut last = view.clone();
    wait("the job ends", || {
        last = station.index.animation_job(&view.id).unwrap();
        last.state.is_final()
    });
    last
}

fn run(station: &Station, work: Work) -> JobView {
    let view = station.index.animation_submit_work(work).unwrap();
    finished(station, &view)
}

fn stored(station: &Station, id: &str) -> (IndexedProduct, Vec<u8>) {
    let product = index::get_blocking(&station.database, id).unwrap().unwrap();
    let bytes = std::fs::read(station.dir.path().join("derived").join(&product.path)).unwrap();
    (product, bytes)
}

fn gif_frames(bytes: &[u8]) -> (u16, u16, Vec<(u16, Vec<u8>)>) {
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::Indexed);
    let mut decoder = options.read_info(bytes).unwrap();
    let mut out = Vec::new();
    while let Some(frame) = decoder.read_next_frame().unwrap() {
        out.push((frame.delay, frame.buffer.to_vec()));
    }
    (decoder.width(), decoder.height(), out)
}

/// The preview of a product as the animation reads it.
fn preview(station: &Station, id: &str) -> crate::rendition::Image {
    let product = index::get_blocking(&station.database, id).unwrap().unwrap();
    wait("the preview is made", || {
        matches!(
            station.index.preview(&product),
            crate::RenditionLookup::Ready(_)
        )
    });
    let crate::RenditionLookup::Ready(preview) = station.index.preview(&product) else {
        panic!("a preview")
    };
    frames::decode_preview(preview.jpeg).unwrap()
}

#[test]
fn two_product_lines_go_side_by_side_matched_by_scan_time_with_a_gap_where_one_has_no_frame() {
    let station = station();
    // The second line has the first two scans, and a frame 2 minutes after the third: too far.
    let a = line(&station, "C13", &[0, 10, 20], 0);
    let b = line(&station, "C02", &[0, 10, 22], 1);
    let view = run(
        &station,
        Work::Panels(panels(vec![a.clone(), b.clone()], Layout::Side)),
    );
    assert_eq!(view.state, State::Done, "{view:?}");
    assert_eq!((view.frames_total, view.frames_done), (3, 3));
    assert_eq!(view.frames_skipped, 1, "one panel was a gap");
    let (product, bytes) = stored(&station, view.product_id.as_ref().unwrap());
    assert_eq!(product.entry.product_type, "animation");
    assert_eq!(product.parent_id.as_deref(), Some(a.frames[0].id.as_str()));

    let g = geometry((2, 1), (WIDTH, HEIGHT), 512).unwrap();
    let (width, height, frames_back) = gif_frames(&bytes);
    assert_eq!((u32::from(width), u32::from(height)), (g.width, g.height));
    assert_eq!(frames_back.len(), 3);
    let at = |frame: usize, x: u32, y: u32| frames_back[frame].1[(y * g.width + x) as usize];
    // Each panel is the preview of its frame (the cell is the frame size: nothing is scaled).
    let left = preview(&station, &a.frames[0].id);
    let right = preview(&station, &b.frames[0].id);
    for (x, y) in [(0, 0), (10, 7), (100, 80), (159, 119)] {
        assert_eq!(
            at(0, x, g.label_height + y),
            left.pixels[(y * left.width + x) as usize],
            "left {x},{y}"
        );
        assert_eq!(
            at(0, g.origins[1].0 + x, g.label_height + y),
            right.pixels[(y * right.width + x) as usize],
            "right {x},{y}"
        );
    }
    // The label strip is white text on black.
    let strip: Vec<u8> = (0..g.cell_width).map(|x| at(0, x, 3)).collect();
    assert!(
        strip.contains(&255)
            || (0..g.label_height).any(|y| (0..g.cell_width).any(|x| at(0, x, y) == 255))
    );
    // The third scan's right panel is the gap tile, never the frame of another time: its picture is
    // not the preview of the frame 2 minutes late.
    let late = preview(&station, &b.frames[2].id);
    let gap_x = g.origins[1].0 + 80;
    assert_ne!(
        at(2, gap_x, g.label_height + 60),
        late.pixels[(60 * late.width + 80) as usize]
    );
    assert!(
        (0..g.cell_height).any(|y| at(2, gap_x, g.label_height + y) == 32),
        "the gap field"
    );
    // The record names what each panel showed and where there was none.
    let record = station.index.processing_of(&product.entry.id).unwrap();
    assert_eq!(record.kind, "animation");
    let recipe = record.recipe.unwrap();
    assert_eq!(recipe["kind"], "panels");
    assert_eq!(recipe["layout"], "side");
    assert_eq!(recipe["panelGaps"], 1);
    assert_eq!(recipe["toleranceSeconds"], 60);
    assert_eq!(recipe["lines"][1]["frames"][2], serde_json::Value::Null);
    assert_eq!(recipe["lines"][1]["frames"][0], b.frames[0].id);
    assert_eq!(
        record
            .parents
            .iter()
            .map(|(role, id, _)| (role.clone(), id.clone()))
            .collect::<Vec<_>>(),
        [
            ("line1".to_owned(), a.frames[0].id.clone()),
            ("line2".to_owned(), b.frames[0].id.clone())
        ]
    );
    station.stop();
}

#[test]
fn a_grid_of_four_has_equal_cells_a_label_over_each_and_an_empty_place_stays_black() {
    let station = station();
    let lines = vec![
        line(&station, "C01", &[0, 10], 0),
        line(&station, "C02", &[0, 10], 1),
        line(&station, "C03", &[0, 10], 2),
    ];
    let view = run(&station, Work::Panels(panels(lines, Layout::Grid2x2)));
    assert_eq!(view.state, State::Done, "{view:?}");
    let (_, bytes) = stored(&station, view.product_id.as_ref().unwrap());
    let g = geometry((2, 2), (WIDTH, HEIGHT), 512).unwrap();
    let (width, height, frames_back) = gif_frames(&bytes);
    assert_eq!((u32::from(width), u32::from(height)), (g.width, g.height));
    assert_eq!(g.origins.len(), 4);
    assert_eq!(frames_back.len(), 2);
    let at = |x: u32, y: u32| frames_back[0].1[(y * g.width + x) as usize];
    // The fourth place has no line: black, with no label strip drawn.
    let (x, y) = g.origins[3];
    assert!((0..g.cell_height).all(|dy| at(x + 20, y + g.label_height + dy) == 0));
    // The three others have their label strip (white text on black) and a picture.
    for place in 0..3 {
        let (x, y) = g.origins[place];
        assert!(
            (0..label_height(g.scale))
                .any(|dy| (0..g.cell_width).any(|dx| at(x + dx, y + dy) == 255))
        );
        assert!((0..g.cell_height).any(|dy| at(x + 40, y + g.label_height + dy) > 20));
    }
    station.stop();
}

#[test]
fn a_cross_fade_holds_the_first_rendition_mixes_by_weight_and_holds_the_second() {
    let station = station();
    // Three scans of each rendition, and a fourth scan of the first with no second rendition.
    let a = line(&station, "C13", &[0, 10, 20, 30], 0);
    let b = line(&station, "C02", &[0, 10, 20], 1);
    let view = run(
        &station,
        Work::Transition(transition(vec![a.clone(), b.clone()], Style::CrossFade)),
    );
    assert_eq!(view.state, State::Done, "{view:?}");
    // 200 ms and 400 ms at 5 frames per second: 1 frame held, 2 of change, 1 held, for 3 scans.
    assert_eq!((view.frames_total, view.frames_done), (12, 12));
    assert_eq!(
        view.frames_skipped, 1,
        "the scan without a second rendition"
    );
    let (product, bytes) = stored(&station, view.product_id.as_ref().unwrap());
    let g = geometry((1, 1), (WIDTH, HEIGHT), 512).unwrap();
    let (_, _, frames_back) = gif_frames(&bytes);
    assert_eq!(frames_back.len(), 12);
    let at = |frame: usize, x: u32, y: u32| {
        u32::from(frames_back[frame].1[((g.label_height + y) * g.width + x) as usize])
    };
    let first = preview(&station, &a.frames[0].id);
    let second = preview(&station, &b.frames[0].id);
    for (x, y) in [(5, 5), (60, 40), (150, 100)] {
        let (pa, pb) = (
            u32::from(first.pixels[(y * first.width + x) as usize]),
            u32::from(second.pixels[(y * second.width + x) as usize]),
        );
        assert_eq!(at(0, x, y), pa, "held first picture");
        assert_eq!(at(3, x, y), pb, "held second picture");
        // The two frames of the change: weights 85 and 171 of 256.
        for (frame, weight) in [(1, 85), (2, 171)] {
            assert_eq!(
                at(frame, x, y),
                (pa * (256 - weight) + pb * weight + 128) / 256,
                "{x},{y} frame {frame}"
            );
        }
        // The next scan starts again from the first rendition.
        let next = preview(&station, &a.frames[1].id);
        assert_eq!(
            at(4, x, y),
            u32::from(next.pixels[(y * next.width + x) as usize])
        );
    }
    // The delay is that of the speed (5 per second).
    assert!(frames_back.iter().all(|(delay, _)| *delay == 20));
    let recipe = station
        .index
        .processing_of(&product.entry.id)
        .unwrap()
        .recipe
        .unwrap();
    assert_eq!(recipe["kind"], "transition");
    assert_eq!(recipe["style"], "crossfade");
    assert_eq!(recipe["scansWithoutBoth"], 1);
    assert_eq!(recipe["pairs"].as_array().unwrap().len(), 3);
    station.stop();
}

#[test]
fn a_wipe_uncovers_the_first_rendition_from_the_left() {
    let station = station();
    let a = line(&station, "C13", &[0, 10], 0);
    let b = line(&station, "C02", &[0, 10], 1);
    let view = run(
        &station,
        Work::Transition(transition(vec![a.clone(), b.clone()], Style::Wipe)),
    );
    assert_eq!(view.state, State::Done, "{view:?}");
    let (_, bytes) = stored(&station, view.product_id.as_ref().unwrap());
    let g = geometry((1, 1), (WIDTH, HEIGHT), 512).unwrap();
    let (_, _, frames_back) = gif_frames(&bytes);
    let at = |frame: usize, x: u32, y: u32| {
        frames_back[frame].1[((g.label_height + y) * g.width + x) as usize]
    };
    let first = preview(&station, &a.frames[0].id);
    let second = preview(&station, &b.frames[0].id);
    let (pa, pb) = (
        |x: u32, y: u32| first.pixels[(y * first.width + x) as usize],
        |x: u32, y: u32| second.pixels[(y * second.width + x) as usize],
    );
    // The first frame of the change (weight 85 of 256): the edge is at column 85 * 160 / 256 = 53.
    let edge = (85 * g.cell_width + 128) / 256;
    for y in [10, 60, 110] {
        assert_eq!(at(1, edge - 1, y), pb(edge - 1, y), "left of the edge");
        assert_eq!(at(1, edge, y), pa(edge, y), "right of the edge");
        assert_eq!(at(1, 0, y), pb(0, y));
        assert_eq!(at(1, g.cell_width - 1, y), pa(g.cell_width - 1, y));
    }
    // The edge moves right.
    let edge2 = (171 * g.cell_width + 128) / 256;
    assert!(edge2 > edge);
    assert_eq!(at(2, edge2 - 1, 60), pb(edge2 - 1, 60));
    assert_eq!(at(2, edge2, 60), pa(edge2, 60));
    station.stop();
}

#[test]
fn a_contact_sheet_of_four_renditions_of_one_scan_is_a_listed_png_with_a_thumbnail() {
    let station = station();
    let products: Vec<IndexedProduct> = (0..4)
        .map(|n| {
            index_one(
                &station,
                picture(&format!("r{n}.png"), 0, &format!("C0{}", n + 1), n),
            )
        })
        .collect();
    let panels: Vec<SheetPanel> = products
        .iter()
        .enumerate()
        .map(|(n, p)| SheetPanel {
            id: p.entry.id.clone(),
            label: (n == 1).then(|| "Window".to_owned()),
        })
        .collect();
    let view = run(
        &station,
        Work::Sheet(Sheet {
            panels,
            format: Format::Png,
            max_side: 512,
        }),
    );
    assert_eq!(view.state, State::Done, "{view:?}");
    assert_eq!(
        (view.frames_total, view.frames_done, view.frames_skipped),
        (4, 4, 0)
    );
    let (product, bytes) = stored(&station, view.product_id.as_ref().unwrap());
    assert_eq!(product.entry.product_type, "contact-sheet");
    assert_eq!(product.entry.format.as_deref(), Some("png"));
    assert_eq!(product.entry.media, Media::Image);
    assert!(product.path.to_ascii_lowercase().ends_with(".png"));
    let g = geometry((2, 2), (WIDTH, HEIGHT), 512).unwrap();
    let sheet = crate::rendition::decode::decode(bytes).unwrap();
    assert_eq!(
        (sheet.width, sheet.height, sheet.channels),
        (g.width, g.height, 1)
    );
    // Every rendition is in its place, in the order asked.
    for (n, source) in products.iter().enumerate() {
        let shown = preview(&station, &source.entry.id);
        let (x, y) = g.origins[n];
        for (dx, dy) in [(0u32, 0u32), (77, 41), (159, 119)] {
            assert_eq!(
                sheet.pixels[((y + g.label_height + dy) * g.width + x + dx) as usize],
                shown.pixels[(dy * shown.width + dx) as usize],
                "picture {n} at {dx},{dy}"
            );
        }
        // Its label strip has text.
        assert!((0..label_height(g.scale)).any(|dy| {
            (0..g.cell_width).any(|dx| sheet.pixels[((y + dy) * g.width + x + dx) as usize] == 255)
        }));
    }
    // The gallery gets a thumbnail like for any image.
    wait("the thumbnail is made", || {
        matches!(
            station.index.thumbnail(&product),
            ThumbnailLookup::Ready { .. }
        )
    });
    let record = station.index.processing_of(&product.entry.id).unwrap();
    assert_eq!(record.kind, "contact-sheet");
    assert_eq!(record.parents.len(), 4);
    assert_eq!(record.recipe.unwrap()["grid"], serde_json::json!([2, 2]));
    // A JPEG sheet is a JPEG file.
    let jpeg_panels: Vec<SheetPanel> = products
        .iter()
        .map(|p| SheetPanel {
            id: p.entry.id.clone(),
            label: None,
        })
        .collect();
    let view = run(
        &station,
        Work::Sheet(Sheet {
            panels: jpeg_panels,
            format: Format::Jpeg,
            max_side: 512,
        }),
    );
    assert_eq!(view.state, State::Done, "{view:?}");
    let (jpeg, bytes) = stored(&station, view.product_id.as_ref().unwrap());
    assert_eq!(jpeg.entry.format.as_deref(), Some("jpg"));
    assert_eq!(&bytes[..2], [0xFF, 0xD8]);
    station.stop();
}

#[test]
fn pictures_too_small_for_the_size_fail_the_job_and_store_nothing() {
    let station = station();
    let lines: Vec<Line> = (1..=9)
        .map(|n| line(&station, &format!("C0{n}"), &[0, 10], n))
        .collect();
    let mut asked = panels(lines, Layout::Grid3x3);
    asked.output.max_side = 256;
    let view = run(&station, Work::Panels(asked));
    assert_eq!(view.state, State::Failed);
    assert!(view.reason.unwrap().contains("too small"));
    assert!(
        !station
            .all()
            .iter()
            .any(|p| p.entry.product_type == "animation")
    );
    station.stop();
}

#[test]
fn a_composition_is_checked_against_its_limits_before_it_is_queued() {
    let station = station();
    let a = line(&station, "C13", &[0, 10], 0);
    let b = line(&station, "C02", &[0, 10], 1);
    let c = line(&station, "C03", &[0, 10], 2);
    let refused = |work: Work| match station.index.animation_submit_work(work) {
        Err(SubmitError::Output(error)) => error.field,
        other => panic!("{other:?}"),
    };
    // The layout has no place for three.
    assert_eq!(
        refused(Work::Panels(panels(
            vec![a.clone(), b.clone(), c.clone()],
            Layout::Side
        ))),
        "lines"
    );
    assert_eq!(
        refused(Work::Panels(panels(vec![a.clone()], Layout::Side))),
        "lines"
    );
    let mut big = panels(vec![a.clone(), b.clone()], Layout::Side);
    big.output.max_side = 4_000;
    assert_eq!(refused(Work::Panels(big)), "maxSide");
    let mut mp4 = panels(vec![a.clone(), b.clone()], Layout::Side);
    mp4.output.format = Format::Png;
    assert_eq!(refused(Work::Panels(mp4)), "format");
    // A transition is between two lines, with a hold and a duration within their limits and the
    // speed of the animation, and not too many frames.
    assert_eq!(
        refused(Work::Transition(transition(vec![a.clone()], Style::Wipe))),
        "lines"
    );
    let mut long = transition(vec![a.clone(), b.clone()], Style::Wipe);
    long.timing.hold_ms = 6_000;
    assert_eq!(refused(Work::Transition(long)), "holdMs");
    let mut quick = transition(vec![a.clone(), b.clone()], Style::Wipe);
    quick.timing.transition_ms = 50;
    assert_eq!(refused(Work::Transition(quick)), "transitionMs");
    let mut speed = transition(vec![a.clone(), b.clone()], Style::Wipe);
    speed.timing.fps = 7;
    assert_eq!(refused(Work::Transition(speed)), "fps");
    let mut many = transition(vec![a.clone(), b.clone()], Style::CrossFade);
    many.lines[0].frames = (0..100).map(|_| a.frames[0].clone()).collect();
    many.timing = Timing {
        fps: 20,
        hold_ms: 5_000,
        transition_ms: 5_000,
    };
    many.output.fps = 20;
    assert_eq!(refused(Work::Transition(many)), "frames");
    // A sheet has two to nine pictures, a png or a jpeg, within the size.
    let panel = |p: &Line| SheetPanel {
        id: p.frames[0].id.clone(),
        label: None,
    };
    let sheet = |panels: Vec<SheetPanel>, format, max_side| {
        Work::Sheet(Sheet {
            panels,
            format,
            max_side,
        })
    };
    assert_eq!(
        refused(sheet(vec![panel(&a)], Format::Png, 512)),
        "productIds"
    );
    assert_eq!(
        refused(sheet(vec![panel(&a), panel(&b)], Format::Gif, 512)),
        "format"
    );
    assert_eq!(
        refused(sheet(vec![panel(&a), panel(&b)], Format::Png, 100)),
        "maxSide"
    );
    assert_eq!(
        refused(sheet(
            (0..10).map(|_| panel(&a)).collect(),
            Format::Png,
            512
        )),
        "productIds"
    );
    station.stop();
}

#[test]
fn the_hardware_profile_caps_the_size_of_a_composed_picture() {
    let station = station();
    let a = line(&station, "C13", &[0, 10], 0);
    let b = line(&station, "C02", &[0, 10], 1);
    station.index.set_animation_settings(Arc::new(|| Settings {
        composition_max_side: 300,
        ..Settings::default()
    }));
    let mut asked = panels(vec![a.clone(), b.clone()], Layout::Side);
    asked.output.max_side = 512;
    assert!(matches!(
        station.index.animation_submit_work(Work::Panels(asked)),
        Err(SubmitError::Output(error)) if error.field == "maxSide"
    ));
    // The animation of one series is not capped by it, only by the previews.
    let mut within = panels(vec![a, b], Layout::Side);
    within.output.max_side = 300;
    assert!(
        station
            .index
            .animation_submit_work(Work::Panels(within))
            .is_ok()
    );
    station.stop();
}

#[test]
fn a_plane_label_and_gap_tile_are_drawn_without_leaving_their_rectangles() {
    let mut canvas = Plane::filled(100, 60, 3, [7, 7, 7]);
    canvas.label(10, 5, 50, 1, "ABC");
    canvas.gap_tile(0, 30, 100, 30, 1, "NO FRAME");
    // Nothing outside the strip and the tile changed.
    assert_eq!(&canvas.pixels[..3], [7, 7, 7]);
    assert_eq!(
        &canvas.pixels[(25 * 100 + 70) * 3..(25 * 100 + 70) * 3 + 3],
        [7, 7, 7]
    );
}
