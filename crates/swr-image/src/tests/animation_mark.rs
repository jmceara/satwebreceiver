// SPDX-License-Identifier: GPL-3.0-or-later

//! The watermark on animations (task 395, ADR-043) through the real store, index, renditions and
//! worker: the original without a mark and the marked copy as a rendition of the product, the GIF
//! palette under a semi-transparent mark, the MP4 raw frames, the size limit and the cancellation
//! while the copy is made, the copy of an exported file, and the contact sheet. The tests that need a
//! real `ffmpeg` are ignored unless `SWR_TEST_FFMPEG` names the program.

use std::sync::atomic::AtomicBool;

use gif::{ColorOutput, DecodeOptions};
use swr_image_proc::animation::{Format, Output};

use super::*;
use crate::animation::mp4::fake::Fake;
use crate::animation::{
    FrameRef, JobView, Line, LineFacts, Marked, Panels, Request, Series, Settings, Sheet,
    SheetPanel, State, Watermarking, Work, frames,
};
use crate::thumbnail::tests::{encode_colour_test_png, encode_test_png};
use crate::watermark::{Mark, MarkError};

const WIDTH: u32 = 160;
const HEIGHT: u32 = 120;
/// The size of the large frames, where the palette samples every few pixels of the picture.
const BIG_WIDTH: u32 = 256;
const BIG_HEIGHT: u32 = 192;
/// Where the mark is: the lower right of the frame (`placement` of [`watermark`]).
const REGION_TOP: usize = 84;
const REGION_LEFT: usize = 80;

fn watermark(change: impl FnOnce(&mut swr_config::Watermark)) -> swr_config::Watermark {
    let mut settings = swr_config::Watermark {
        scope: swr_config::WatermarkScope::PublicGallery,
        ..swr_config::Watermark::default()
    };
    settings.text.content = "SKY".to_owned();
    settings.text.opacity = swr_config::Real(1.0);
    settings.text.outline.enabled = false;
    settings.shadow.enabled = false;
    settings.placement.x = swr_config::Real(0.5);
    settings.placement.y = swr_config::Real(0.7);
    settings.placement.width = swr_config::Real(0.45);
    settings.placement.height = swr_config::Real(0.25);
    change(&mut settings);
    settings
}

fn mark_of(station: &Station, change: impl FnOnce(&mut swr_config::Watermark)) -> Arc<Mark> {
    Arc::new(Mark::new(&watermark(change), "Station", station.dir.path()).unwrap())
}

fn use_settings(station: &Station, watermark: Watermarking, ffmpeg: &str, limit: u64) {
    let ffmpeg = ffmpeg.to_owned();
    station
        .index
        .set_animation_settings(Arc::new(move || Settings {
            ffmpeg_path: ffmpeg.clone(),
            max_export_bytes: limit,
            watermark: watermark.clone(),
            ..Settings::default()
        }));
}

fn gray(name: &str, minute: u64, shift: usize) -> StoredProduct {
    let mut product = image(name, minute, "C13", "Full Disk", "complete");
    product.bytes = encode_test_png(
        WIDTH,
        HEIGHT,
        8,
        0,
        0,
        |_, _| u32::try_from(20 + shift * 30).unwrap(),
        |_| 0,
    );
    product
}

fn colourful(name: &str, minute: u64, shift: usize) -> StoredProduct {
    let mut product = image(name, minute, "C13", "Full Disk", "complete");
    product.bytes = encode_colour_test_png(
        WIDTH,
        HEIGHT,
        3,
        |x, y| {
            let at = |v: usize| u8::try_from(v % 256).unwrap();
            [
                at(x * 255 / 159),
                at(y * 255 / 119 + shift * 20),
                at(x * y / 7 + shift),
                255,
            ]
        },
        |_| 0,
    );
    product
}

/// A frame of pseudo-random colours: every colour cell of the palette histogram is about as full as
/// any other, so the 256 entries are spread over the whole range and none is free for a mark.
fn noise(name: &str, minute: u64, shift: usize) -> StoredProduct {
    let mut product = image(name, minute, "C13", "Full Disk", "complete");
    product.bytes = encode_colour_test_png(
        BIG_WIDTH,
        BIG_HEIGHT,
        3,
        |x, y| {
            let mut v = ((y * BIG_WIDTH as usize + x) as u64 + shift as u64 * 7919)
                .wrapping_mul(0x9E37_79B9_7F4A_7C15);
            v ^= v >> 29;
            v = v.wrapping_mul(0xBF58_476D_1CE4_E5B9);
            [0_u32, 16, 32]
                .map(|shift| ((v >> (8 + shift)) & 0xff) as u8)
                .into_iter()
                .chain([255])
                .collect::<Vec<u8>>()
                .try_into()
                .unwrap()
        },
        |_| 0,
    );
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

fn series() -> Series {
    Series {
        satellite: "goes-19".to_owned(),
        product_type: "image-abi".to_owned(),
        channel: Some("C13".to_owned()),
        region: Some("Full Disk".to_owned()),
        rule: None,
        from: UNIX_EPOCH + Duration::from_secs(BASE_TIME),
        to: UNIX_EPOCH + Duration::from_secs(BASE_TIME + 86_400),
    }
}

fn output(format: Format) -> Output {
    Output {
        format,
        fps: 5,
        max_side: 256,
        dwell_last_ms: 500,
    }
}

fn request(frames: &[IndexedProduct], format: Format) -> Request {
    Request {
        series: series(),
        frames: frames.iter().map(|p| p.entry.id.clone()).collect(),
        output: output(format),
        automatic: false,
        stamp: None,
    }
}

fn finished(station: &Station, view: &JobView) -> JobView {
    let id = view.id.clone();
    let mut last = view.clone();
    wait("the job ends", || {
        last = station.index.animation_job(&id).unwrap();
        last.state.is_final()
    });
    last
}

fn run(station: &Station, work: Work) -> JobView {
    let view = station.index.animation_submit_work(work).unwrap();
    finished(station, &view)
}

fn derived_file(station: &Station, id: &str) -> Vec<u8> {
    let product = index::get_blocking(&station.database, id).unwrap().unwrap();
    std::fs::read(station.dir.path().join("derived").join(&product.path)).unwrap()
}

fn cache_dir(station: &Station) -> PathBuf {
    station.dir.path().join("cache")
}

fn marked_copy(station: &Station, id: &str, mark: &Mark, extension: &str) -> Option<PathBuf> {
    swr_storage::cache::marked_path(&cache_dir(station), id, mark.hash(), extension)
        .filter(|path| path.is_file())
}

fn leftovers(station: &Station) -> Vec<PathBuf> {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|e| {
                e.eq_ignore_ascii_case("partial") || e.eq_ignore_ascii_case("part")
            }) {
                found.push(path);
            }
        }
    }
    let mut found = Vec::new();
    walk(station.dir.path(), &mut found);
    found
}

/// The delay and the indices of every frame of a GIF.
type GifFrames = Vec<(u16, Vec<u8>)>;

/// The palette, the frames and the size of a GIF.
fn decoded(bytes: &[u8]) -> (Vec<u8>, GifFrames, (u16, u16)) {
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::Indexed);
    let mut decoder = options.read_info(bytes).unwrap();
    let size = (decoder.width(), decoder.height());
    let palette = decoder.global_palette().unwrap().to_vec();
    let mut frames = Vec::new();
    while let Some(frame) = decoder.read_next_frame().unwrap() {
        frames.push((frame.delay, frame.buffer.to_vec()));
    }
    (palette, frames, size)
}

fn in_region(x: usize, y: usize) -> bool {
    y >= REGION_TOP && x >= REGION_LEFT
}

fn frames_of(station: &Station, count: usize) -> Vec<IndexedProduct> {
    (0..count)
        .map(|n| index_one(station, gray(&format!("f{n}.png"), n as u64 * 10, n)))
        .collect()
}

#[test]
fn a_gif_job_under_a_covering_scope_makes_the_original_and_the_marked_copy_with_the_mark_on_every_frame()
 {
    let station = station();
    let mark = mark_of(&station, |_| {});
    use_settings(&station, Watermarking::On(mark.clone()), "", 200 << 20);
    let products = frames_of(&station, 3);
    let before = station.all().len();
    let events = station.index.animation_events().subscribe(256);
    let view = run(&station, Work::Series(request(&products, Format::Gif)));
    assert_eq!(view.state, State::Done, "{view:?}");
    assert_eq!(view.marked, Marked::Made);
    let id = view.product_id.clone().unwrap();
    // One product more, not two: the copy is a rendition, never a product, and not in the derived area.
    assert_eq!(station.all().len(), before + 1);
    let copy = marked_copy(&station, &id, &mark, "gif").expect("the marked copy");
    assert!(copy.starts_with(cache_dir(&station)));
    assert_eq!(
        copy.file_name().unwrap().to_str().unwrap(),
        format!("marked-{}.gif", mark.hash())
    );
    let original = derived_file(&station, &id);
    let marked = std::fs::read(&copy).unwrap();
    let (_, plain, plain_size) = decoded(&original);
    let (_, marked_frames, marked_size) = decoded(&marked);
    // The same frame count, timing and size.
    assert_eq!(plain_size, (160, 120));
    assert_eq!(marked_size, plain_size);
    assert_eq!(plain.len(), 3);
    assert_eq!(marked_frames.len(), plain.len());
    for (n, ((delay, plain), (marked_delay, marked))) in
        plain.iter().zip(&marked_frames).enumerate()
    {
        assert_eq!(delay, marked_delay, "frame {n}");
        // The original has no mark pixel: one flat level.
        assert!(
            plain.iter().all(|&v| v == plain[0]),
            "frame {n} of the original"
        );
        let mut inside = 0;
        for (at, (a, b)) in plain.iter().zip(marked).enumerate() {
            let (x, y) = (at % WIDTH as usize, at / WIDTH as usize);
            if !in_region(x, y) {
                assert_eq!(a, b, "frame {n} outside the rectangle at {x},{y}");
            } else if b == &255 {
                inside += 1;
            }
        }
        assert!(inside > 20, "frame {n} has {inside} mark pixels");
    }
    // Two stages: the copy is announced before the job ends.
    let mut stages = Vec::new();
    while let Some(delivery) = events.try_recv() {
        stages.push((delivery.event.state, delivery.event.marked.clone()));
    }
    assert!(stages.contains(&(State::Running, Marked::Encoding)));
    assert_eq!(stages.last(), Some(&(State::Done, Marked::Made)));
    assert!(leftovers(&station).is_empty());
    station.stop();
}

#[test]
fn with_the_scope_off_there_is_one_file_and_one_encode() {
    let station = station();
    let mark = mark_of(&station, |_| {});
    let fake = Fake::new("ok");
    use_settings(&station, Watermarking::Off, &fake.path(), 200 << 20);
    let products = frames_of(&station, 3);
    let view = run(&station, Work::Series(request(&products, Format::Gif)));
    assert_eq!(view.state, State::Done, "{view:?}");
    assert_eq!(view.marked, Marked::NotAsked);
    let id = view.product_id.unwrap();
    assert_eq!(marked_copy(&station, &id, &mark, "gif"), None);
    // The encoder of an MP4 ran once.
    let view = run(&station, Work::Series(request(&products, Format::Mp4)));
    assert_eq!(view.state, State::Done, "{view:?}");
    assert_eq!(view.marked, Marked::NotAsked);
    let runs = std::fs::read_to_string(fake.program.with_extension("count")).unwrap();
    assert_eq!(runs.trim(), "1");
    station.stop();
}

/// The distance between the colour of the pixel `at` of `frame` and `expected`, the greatest of the
/// three channels.
fn distance(table: &[u8], index: u8, expected: &[u8]) -> u64 {
    let colour = &table[usize::from(index) * 3..usize::from(index) * 3 + 3];
    colour
        .iter()
        .zip(expected)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .max()
        .unwrap()
}

/// What one colour animation with a semi-transparent orange mark shows in the rectangle of the mark.
struct PaletteCase {
    /// Mean error in the rectangle with the palette of the marked copy.
    with_mark: u64,
    /// Mean error with the palette of the original (that never saw the mark).
    without_mark: u64,
    /// Mean error of the picture alone with the palette of the original.
    baseline: u64,
    /// Global palette of the original and of the marked copy.
    plain_table: Vec<u8>,
    table: Vec<u8>,
    /// Mean error with the palette of the marked copy at the pixels where the mark shows its own
    /// colour (within 3 of it in every channel), and how many there are.
    glyph_error: u64,
    glyph_pixels: u64,
}

/// Makes the animation of three colourful frames under `change` of the mark and measures the
/// colours of the mark rectangle in the original and in the marked copy.
fn palette_case(
    frame: fn(&str, u64, usize) -> StoredProduct,
    (frame_w, frame_h): (u32, u32),
    change: impl FnOnce(&mut swr_config::Watermark),
) -> PaletteCase {
    let station = station();
    let mark = mark_of(&station, |settings| {
        settings.text.opacity = swr_config::Real(0.5);
        settings.text.colour = "#ff3000".to_owned();
        change(settings);
    });
    use_settings(&station, Watermarking::On(mark.clone()), "", 200 << 20);
    let products: Vec<IndexedProduct> = (0..3)
        .map(|n| index_one(&station, frame(&format!("c{n}.png"), n as u64 * 10, n)))
        .collect();
    let view = run(&station, Work::Series(request(&products, Format::Gif)));
    assert_eq!(view.state, State::Done, "{view:?}");
    assert_eq!(view.marked, Marked::Made);
    let id = view.product_id.unwrap();
    let (plain_table, plain, _) = decoded(&derived_file(&station, &id));
    let copy = marked_copy(&station, &id, &mark, "gif").unwrap();
    let (table, marked, _) = decoded(&std::fs::read(copy).unwrap());
    // What the frames should show: the preview with the mark blended in exactly.
    let facts = mark.facts_of(
        Some("goes-19"),
        "animation",
        Some("C13"),
        Some("Full Disk"),
        UNIX_EPOCH,
    );
    let overlay = mark.overlay(&facts, frame_w, frame_h).unwrap();
    let (left, top, w, h) = overlay.bounds();
    let (mut with_mark, mut without_mark, mut baseline, mut pixels) = (0_u64, 0_u64, 0_u64, 0_u64);
    let (mut glyph_error, mut glyph_pixels) = (0_u64, 0_u64);
    for (n, product) in products.iter().enumerate() {
        wait("the preview", || {
            matches!(
                station.index.preview(product),
                crate::RenditionLookup::Ready(_)
            )
        });
        let crate::RenditionLookup::Ready(preview) = station.index.preview(product) else {
            panic!("a preview")
        };
        let unmarked = frames::samples(&frames::decode_preview(preview.jpeg).unwrap());
        let mut shown = unmarked.clone();
        overlay.blend(&mut shown, 3, 255).unwrap();
        for y in top as usize..(top + h) as usize {
            for x in left as usize..(left + w) as usize {
                let at = y * frame_w as usize + x;
                let expected = &shown[at * 3..at * 3 + 3];
                with_mark += distance(&table, marked[n].1[at], expected);
                without_mark += distance(&plain_table, plain[n].1[at], expected);
                baseline += distance(&plain_table, plain[n].1[at], &unmarked[at * 3..at * 3 + 3]);
                pixels += 1;
                if expected
                    .iter()
                    .zip([0xff, 0x30, 0x00])
                    .all(|(a, b)| a.abs_diff(b) <= 3)
                {
                    glyph_error += distance(&table, marked[n].1[at], expected);
                    glyph_pixels += 1;
                }
            }
        }
    }
    let (with_mark, without_mark, baseline) =
        (with_mark / pixels, without_mark / pixels, baseline / pixels);
    station.stop();
    PaletteCase {
        with_mark,
        without_mark,
        baseline,
        plain_table,
        table,
        glyph_error: glyph_error.checked_div(glyph_pixels).unwrap_or(u64::MAX),
        glyph_pixels,
    }
}

/// How many entries of a palette are far from gray (the greatest channel difference is over 40).
fn colourful_entries(table: &[u8]) -> usize {
    table
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|c| c.iter().max().unwrap() - c.iter().min().unwrap() > 40)
        .count()
}

#[test]
fn the_palette_of_a_colour_gif_keeps_the_colours_of_a_semi_transparent_mark() {
    let case = palette_case(colourful, (WIDTH, HEIGHT), |_| {});
    eprintln!(
        "mean error in the mark rectangle: {} with its palette, {} with the original palette, {} for the picture alone",
        case.with_mark, case.without_mark, case.baseline
    );
    assert!(case.table.len() <= 768 && case.table.len() > 3 * 32);
    // A colour frame is never given a gray palette, in the original or in the marked copy.
    assert!(
        colourful_entries(&case.plain_table) > 64,
        "gray palette: {} colourful entries in the original",
        colourful_entries(&case.plain_table)
    );
    assert!(colourful_entries(&case.table) > 64);
    // The picture itself costs `baseline` in a 256-colour palette; the mark may add little to it,
    // and the palette that never saw the mark does far worse.
    assert!(
        case.with_mark <= case.baseline + 4,
        "{} over {}",
        case.with_mark,
        case.baseline
    );
    assert!(
        case.with_mark < case.without_mark,
        "{} against {}",
        case.with_mark,
        case.without_mark
    );
}

/// A small mark over frames whose colours fill the palette: the picture is sampled every few
/// pixels but the rectangle of the mark is counted once more in full, so the colour the mark
/// shows still has an entry of its own. Without that weight the error at the pixels of the mark
/// was 14 (14 against 3 measured, with a 256 x 192 frame and a mark of 20 % by 10 %).
#[test]
fn a_small_mark_over_frames_that_fill_the_palette_keeps_its_exact_colour() {
    let case = palette_case(noise, (BIG_WIDTH, BIG_HEIGHT), |settings| {
        settings.text.opacity = swr_config::Real(1.0);
        settings.placement.width = swr_config::Real(0.2);
        settings.placement.height = swr_config::Real(0.1);
    });
    assert!(case.glyph_pixels > 100, "{} pixels", case.glyph_pixels);
    assert!(
        case.glyph_error <= 6,
        "mean error {} over {} pixels of the mark",
        case.glyph_error,
        case.glyph_pixels
    );
}

/// The same small mark on a GIF exported before the watermark was on (marked again by decoding
/// it): the rectangle of the mark is counted once more in the new palette, so the colour the mark
/// shows keeps an entry of its own although the picture uses the whole palette.
#[test]
fn a_small_mark_on_an_exported_gif_keeps_its_exact_colour_in_the_new_palette() {
    let station = station();
    let products: Vec<IndexedProduct> = (0..3)
        .map(|n| index_one(&station, noise(&format!("n{n}.png"), n as u64 * 10, n)))
        .collect();
    use_settings(&station, Watermarking::Off, "", 200 << 20);
    let view = run(&station, Work::Series(request(&products, Format::Gif)));
    assert_eq!(view.state, State::Done, "{view:?}");
    let id = view.product_id.unwrap();
    let product = index::get_blocking(&station.database, &id)
        .unwrap()
        .unwrap();
    let mark = mark_of(&station, |settings| {
        settings.text.opacity = swr_config::Real(1.0);
        settings.text.colour = "#ff3000".to_owned();
        settings.placement.width = swr_config::Real(0.2);
        settings.placement.height = swr_config::Real(0.1);
    });
    let (plain_table, plain, (frame_w, frame_h)) = decoded(&derived_file(&station, &id));
    let copy = station
        .index
        .mark_animation(&product, &mark, &Arc::new(AtomicBool::new(false)))
        .unwrap();
    let (table, marked, _) = decoded(&std::fs::read(copy).unwrap());
    let facts = mark.facts_of(
        Some("goes-19"),
        "animation",
        Some("C13"),
        Some("Full Disk"),
        UNIX_EPOCH,
    );
    let overlay = mark
        .overlay(&facts, u32::from(frame_w), u32::from(frame_h))
        .unwrap();
    let (left, top, w, h) = overlay.bounds();
    let (mut error, mut pixels) = (0_u64, 0_u64);
    for (n, (_, indices)) in plain.iter().enumerate() {
        let mut shown: Vec<u8> = indices
            .iter()
            .flat_map(|i| table_colour(&plain_table, *i))
            .collect();
        overlay.blend(&mut shown, 3, 255).unwrap();
        for y in top as usize..(top + h) as usize {
            for x in left as usize..(left + w) as usize {
                let at = y * usize::from(frame_w) + x;
                let expected = &shown[at * 3..at * 3 + 3];
                if expected
                    .iter()
                    .zip([0xff, 0x30, 0x00])
                    .all(|(a, b)| a.abs_diff(b) <= 3)
                {
                    error += distance(&table, marked[n].1[at], expected);
                    pixels += 1;
                }
            }
        }
    }
    assert!(pixels > 100, "{pixels} pixels");
    // 3 measured; without the extra weight of the rectangle the error was 19.
    assert!(
        error / pixels <= 6,
        "mean error {} over {pixels} pixels of the mark",
        error / pixels
    );
    station.stop();
}

fn table_colour(table: &[u8], index: u8) -> [u8; 3] {
    let at = usize::from(index) * 3;
    [table[at], table[at + 1], table[at + 2]]
}

#[test]
fn an_mp4_job_feeds_the_encoder_the_original_frames_and_then_the_marked_ones() {
    let station = station();
    let mark = mark_of(&station, |_| {});
    let fake = Fake::new("dump");
    use_settings(
        &station,
        Watermarking::On(mark.clone()),
        &fake.path(),
        200 << 20,
    );
    let products = frames_of(&station, 3);
    let view = run(&station, Work::Series(request(&products, Format::Mp4)));
    assert_eq!(view.state, State::Done, "{view:?}");
    assert_eq!(view.marked, Marked::Made);
    let id = view.product_id.unwrap();
    assert!(marked_copy(&station, &id, &mark, "mp4").is_some());
    let derived = station.dir.path().join("derived");
    let mut dumps: Vec<(u64, Vec<u8>)> = std::fs::read_dir(&derived)
        .unwrap()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let sequence = name
                .strip_prefix(".animation-")?
                .split('-')
                .nth(1)?
                .split('.')
                .next()?
                .parse()
                .ok()?;
            name.to_ascii_lowercase()
                .ends_with(".raw")
                .then(|| (sequence, std::fs::read(e.path()).unwrap()))
        })
        .collect();
    dumps.sort();
    assert_eq!(dumps.len(), 2, "two encodes");
    let frame_bytes = (WIDTH * HEIGHT) as usize;
    // 3 frames and the last held half a second at 5 frames per second: 3 more copies of it.
    let (plain, marked) = (&dumps[0].1, &dumps[1].1);
    assert_eq!(plain.len(), (3 + 3) * frame_bytes);
    assert_eq!(marked.len(), plain.len());
    for n in 0..6 {
        let (a, b) = (
            &plain[n * frame_bytes..][..frame_bytes],
            &marked[n * frame_bytes..][..frame_bytes],
        );
        assert!(a.iter().all(|&v| v == a[0]), "frame {n} of the original");
        let mut inside = 0;
        for (at, (x, y)) in a.iter().zip(b).enumerate() {
            if in_region(at % WIDTH as usize, at / WIDTH as usize) {
                inside += usize::from(*y == 255);
            } else {
                assert_eq!(x, y, "frame {n} outside the rectangle");
            }
        }
        assert!(inside > 20, "frame {n} has {inside} mark pixels");
    }
    // Both runs of the encoder were asked for the same settings.
    let arguments = |sequence: u64| -> Vec<String> {
        let name = std::fs::read_dir(&derived)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .find(|n| {
                n.contains(&format!("-{sequence}.")) && n.to_ascii_lowercase().ends_with(".args")
            })
            .unwrap();
        std::fs::read_to_string(derived.join(name))
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    };
    let (first, second) = (arguments(dumps[0].0), arguments(dumps[1].0));
    assert_eq!(first[..first.len() - 1], second[..second.len() - 1]);
    station.stop();
}

#[test]
fn a_copy_over_the_size_limit_is_reported_and_leaves_the_original_whole() {
    let station = station();
    let mark = mark_of(&station, |_| {});
    let fake = Fake::new("big2nd");
    use_settings(
        &station,
        Watermarking::On(mark.clone()),
        &fake.path(),
        1 << 20,
    );
    let products = frames_of(&station, 2);
    let view = run(&station, Work::Series(request(&products, Format::Mp4)));
    assert_eq!(view.state, State::Done, "{view:?}");
    let Marked::Failed(reason) = &view.marked else {
        panic!("{view:?}")
    };
    assert!(reason.contains("largest"), "{reason}");
    let id = view.product_id.unwrap();
    assert_eq!(derived_file(&station, &id), vec![7_u8; 1000]);
    assert_eq!(marked_copy(&station, &id, &mark, "mp4"), None);
    assert!(leftovers(&station).is_empty());
    station.stop();
}

#[test]
fn cancelling_while_the_copy_is_made_cancels_the_job_and_stores_nothing() {
    let station = station();
    let mark = mark_of(&station, |_| {});
    let fake = Fake::new("hang2nd");
    use_settings(
        &station,
        Watermarking::On(mark.clone()),
        &fake.path(),
        200 << 20,
    );
    let products = frames_of(&station, 3);
    let view = station
        .index
        .animation_submit(request(&products, Format::Mp4))
        .unwrap();
    wait("the copy is being made", || {
        station.index.animation_job(&view.id).unwrap().marked == Marked::Encoding
    });
    station.index.animation_cancel(&view.id).unwrap();
    let done = finished(&station, &view);
    assert_eq!(done.state, State::Cancelled, "{done:?}");
    assert!(
        !station
            .all()
            .iter()
            .any(|p| p.entry.product_type == "animation")
    );
    wait("the temporary files are gone", || {
        leftovers(&station).is_empty()
    });
    station.stop();
}

#[test]
fn a_mark_that_cannot_be_made_leaves_the_original_stored_and_says_why() {
    let station = station();
    use_settings(
        &station,
        Watermarking::Unavailable("the logo of the watermark is missing"),
        "",
        200 << 20,
    );
    let products = frames_of(&station, 2);
    let view = run(&station, Work::Series(request(&products, Format::Gif)));
    assert_eq!(view.state, State::Done, "{view:?}");
    assert_eq!(
        view.marked,
        Marked::Failed("the logo of the watermark is missing".to_owned())
    );
    assert!(derived_file(&station, &view.product_id.unwrap()).starts_with(b"GIF89a"));
    station.stop();
}

fn panels_of(station: &Station) -> Panels {
    let lines = (1..=2)
        .map(|n| {
            let mut product = image(
                &format!("p{n}.png"),
                0,
                &format!("C0{n}"),
                "Full Disk",
                "complete",
            );
            product.bytes = encode_test_png(WIDTH, HEIGHT, 8, 0, 0, |_, _| 40 + n * 60, |_| 0);
            let product = index_one(station, product);
            Line {
                facts: LineFacts {
                    satellite: "goes-19".to_owned(),
                    product_type: "image-abi".to_owned(),
                    channel: Some(format!("C0{n}")),
                    region: Some("Full Disk".to_owned()),
                    rule: None,
                },
                label: None,
                frames: vec![FrameRef {
                    id: product.entry.id.clone(),
                    time: product.entry.product_time,
                }],
            }
        })
        .collect();
    Panels {
        lines,
        layout: swr_image_proc::animation::Layout::Side,
        output: output(Format::Gif),
        from: UNIX_EPOCH + Duration::from_secs(BASE_TIME),
        to: UNIX_EPOCH + Duration::from_secs(BASE_TIME + 86_400),
    }
}

#[test]
fn a_comparison_animation_and_a_contact_sheet_get_the_same_treatment() {
    let station = station();
    let mark = mark_of(&station, |settings| {
        settings.placement.y = swr_config::Real(0.0);
    });
    use_settings(&station, Watermarking::On(mark.clone()), "", 200 << 20);
    let panels = panels_of(&station);
    let sheet_panels: Vec<SheetPanel> = panels
        .lines
        .iter()
        .map(|line| SheetPanel {
            id: line.frames[0].id.clone(),
            label: None,
        })
        .collect();
    let view = run(&station, Work::Panels(panels));
    assert_eq!(view.state, State::Done, "{view:?}");
    assert_eq!(view.marked, Marked::Made);
    let id = view.product_id.unwrap();
    let copy = marked_copy(&station, &id, &mark, "gif").expect("a marked comparison");
    let (_, plain, size) = decoded(&derived_file(&station, &id));
    let (_, marked, marked_size) = decoded(&std::fs::read(copy).unwrap());
    assert_eq!(size, marked_size);
    assert_ne!(plain, marked, "the mark is drawn");
    // The sheet is a PNG: the copy is a PNG too.
    let view = run(
        &station,
        Work::Sheet(Sheet {
            panels: sheet_panels,
            format: Format::Png,
            max_side: 512,
        }),
    );
    assert_eq!(view.state, State::Done, "{view:?}");
    assert_eq!(view.marked, Marked::Made);
    let id = view.product_id.unwrap();
    let copy = marked_copy(&station, &id, &mark, "png").expect("a marked sheet");
    let plain = crate::rendition::decode::decode(derived_file(&station, &id)).unwrap();
    let marked = crate::rendition::decode::decode(std::fs::read(copy).unwrap()).unwrap();
    assert_eq!((plain.width, plain.height), (marked.width, marked.height));
    assert_ne!(plain.pixels, marked.pixels);
    station.stop();
}

#[test]
fn an_exported_gif_is_marked_again_by_decoding_it_and_a_file_that_cannot_be_decoded_is_refused() {
    let station = station();
    let products = frames_of(&station, 3);
    // Exported before the watermark was on.
    use_settings(&station, Watermarking::Off, "", 200 << 20);
    let view = run(&station, Work::Series(request(&products, Format::Gif)));
    let id = view.product_id.unwrap();
    let product = index::get_blocking(&station.database, &id)
        .unwrap()
        .unwrap();
    let mark = mark_of(&station, |_| {});
    let idle = Arc::new(AtomicBool::new(false));
    let original = derived_file(&station, &id);
    let copy = station
        .index
        .mark_animation(&product, &mark, &idle)
        .unwrap();
    assert_eq!(marked_copy(&station, &id, &mark, "gif"), Some(copy.clone()));
    assert_eq!(
        derived_file(&station, &id),
        original,
        "the original is not touched"
    );
    let (_, plain, size) = decoded(&original);
    let (_, marked, marked_size) = decoded(&std::fs::read(&copy).unwrap());
    assert_eq!(size, marked_size);
    assert_eq!(plain.len(), marked.len());
    for ((delay, a), (marked_delay, b)) in plain.iter().zip(&marked) {
        assert_eq!(delay, marked_delay);
        let mut inside = 0;
        for (at, (x, y)) in a.iter().zip(b).enumerate() {
            if in_region(at % WIDTH as usize, at / WIDTH as usize) {
                inside += usize::from(*y == 255);
            } else {
                assert_eq!(x, y);
            }
        }
        assert!(inside > 20);
    }
    // Asking again gives the file that is there.
    assert_eq!(
        station
            .index
            .mark_animation(&product, &mark, &idle)
            .unwrap(),
        copy
    );
    // A cancelled marking leaves nothing.
    let another = mark_of(&station, |settings| {
        settings.text.content = "OTHER".to_owned();
    });
    let stop = Arc::new(AtomicBool::new(true));
    assert_eq!(
        station.index.mark_animation(&product, &another, &stop),
        Err(MarkError::Cancelled)
    );
    assert_eq!(marked_copy(&station, &id, &another, "gif"), None);
    assert!(leftovers(&station).is_empty());
    // A file whose frames cannot be decoded cannot be marked.
    let file = station.dir.path().join("derived").join(&product.path);
    let mut permissions = std::fs::metadata(&file).unwrap().permissions();
    #[allow(
        clippy::permissions_set_readonly_false,
        reason = "a test file on a temporary directory"
    )]
    permissions.set_readonly(false);
    std::fs::set_permissions(&file, permissions).unwrap();
    std::fs::write(&file, [b"GIF89a".as_slice(), &[7; 64]].concat()).unwrap();
    let broken = mark_of(&station, |settings| {
        settings.text.content = "BROKEN".to_owned();
    });
    let refused = station
        .index
        .mark_animation(&product, &broken, &idle)
        .unwrap_err();
    assert!(
        matches!(refused, MarkError::CannotBeMarked(_)),
        "{refused:?}"
    );
    assert_eq!(marked_copy(&station, &id, &broken, "gif"), None);
    assert!(leftovers(&station).is_empty());
    // A still image is not an animation.
    assert!(matches!(
        station.index.mark_animation(&products[0], &mark, &idle),
        Err(MarkError::CannotBeMarked(_))
    ));
    // An MP4 cannot be marked without the program.
    station.stop();
}

/// The `ffmpeg` of `SWR_TEST_FFMPEG`, when it names a file.
fn real_ffmpeg() -> Option<String> {
    std::env::var("SWR_TEST_FFMPEG")
        .ok()
        .filter(|path| Path::new(path).is_file())
}

/// Decodes frame `n` of the MP4 `file` to raw gray (`width` x `height`) with the real program.
fn real_frame(program: &str, file: &Path, n: usize, width: usize, height: usize) -> Vec<u8> {
    let out = std::process::Command::new(program)
        .args(["-v", "error", "-i"])
        .arg(file)
        .args(["-vf", &format!("select=eq(n\\,{n})"), "-frames:v", "1"])
        .args(["-f", "rawvideo", "-pix_fmt", "gray", "-"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.stdout.len(), width * height, "a frame");
    out.stdout
}

#[test]
#[ignore = "needs a real ffmpeg: set SWR_TEST_FFMPEG to its path"]
fn a_real_mp4_shows_the_mark_on_every_frame_and_the_original_does_not() {
    let program = real_ffmpeg().expect("SWR_TEST_FFMPEG");
    let station = station();
    let mark = mark_of(&station, |settings| {
        settings.text.content = "SKYSAT".to_owned();
    });
    use_settings(
        &station,
        Watermarking::On(mark.clone()),
        &program,
        200 << 20,
    );
    let products = frames_of(&station, 4);
    let view = run(&station, Work::Series(request(&products, Format::Mp4)));
    assert_eq!(view.state, State::Done, "{view:?}");
    assert_eq!(view.marked, Marked::Made);
    let id = view.product_id.unwrap();
    let product = index::get_blocking(&station.database, &id)
        .unwrap()
        .unwrap();
    let original = station.dir.path().join("derived").join(&product.path);
    let copy = marked_copy(&station, &id, &mark, "mp4").unwrap();
    for n in [0, 2, 5] {
        let plain = real_frame(&program, &original, n, WIDTH as usize, HEIGHT as usize);
        let marked = real_frame(&program, &copy, n, WIDTH as usize, HEIGHT as usize);
        let level = i32::from(plain[0]);
        let (mut bright_plain, mut bright_marked, mut outside) = (0, 0, 0);
        for (at, (a, b)) in plain.iter().zip(&marked).enumerate() {
            if in_region(at % WIDTH as usize, at / WIDTH as usize) {
                bright_plain += usize::from(i32::from(*a) > level + 80);
                bright_marked += usize::from(i32::from(*b) > level + 80);
            } else {
                outside = outside.max((i32::from(*a) - i32::from(*b)).abs());
            }
        }
        assert_eq!(bright_plain, 0, "frame {n}: the original has no mark");
        assert!(
            bright_marked > 30,
            "frame {n}: {bright_marked} mark pixels after the encoder"
        );
        assert!(
            outside <= 6,
            "frame {n}: the rest of the picture changed by {outside}"
        );
    }
    // The exported file marked again by decoding it (a second lossy generation) shows the mark too.
    let again = mark_of(&station, |settings| {
        settings.text.content = "AGAIN".to_owned();
    });
    let idle = Arc::new(AtomicBool::new(false));
    let remade = station
        .index
        .mark_animation(&product, &again, &idle)
        .unwrap();
    let frame = real_frame(&program, &remade, 1, WIDTH as usize, HEIGHT as usize);
    let level = i32::from(frame[0]);
    let bright = frame
        .iter()
        .enumerate()
        .filter(|(at, v)| {
            in_region(at % WIDTH as usize, at / WIDTH as usize) && i32::from(**v) > level + 80
        })
        .count();
    assert!(bright > 30, "{bright} mark pixels in the file marked again");
    station.stop();
}

#[test]
fn a_video_description_is_read_from_what_ffmpeg_prints() {
    let text = "Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'a.mp4':\n  Stream #0:0[0x1](und): Video: h264 (High) (avc1 / 0x31637661), yuv420p(progressive), 768x576 [SAR 1:1 DAR 4:3], 59 kb/s, 5 fps, 5 tbr, 10240 tbn (default)";
    assert_eq!(
        crate::animation::remark::parse_video(text),
        Some((768, 576, 5))
    );
    assert_eq!(crate::animation::remark::parse_video("nothing"), None);
}

/// The peak resident memory of the process in KiB (Linux), 0 elsewhere.
fn peak_kib() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                line.strip_prefix("VmHWM:")?
                    .split_whitespace()
                    .next()?
                    .parse()
                    .ok()
            })
        })
        .unwrap_or(0)
}

/// Seconds a job of `work` takes, and its job view.
fn timed(station: &Station, work: Work) -> (f64, JobView) {
    let start = std::time::Instant::now();
    let view = run(station, work);
    (start.elapsed().as_secs_f64(), view)
}

/// Not a test of behaviour: the time and the memory of the second output, for the documentation
/// (`docs/modules/swr-image-proc.md`). Run in release mode on the machine to measure:
/// `cargo test -p swr-image --release --lib measure_the_cost -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check: prints times"]
fn measure_the_cost_of_the_marked_copy() {
    let station = station();
    let frames: Vec<IndexedProduct> = (0..24)
        .map(|n| {
            let mut product = image(
                &format!("m{n}.png"),
                n as u64 * 10,
                "C13",
                "Full Disk",
                "complete",
            );
            product.bytes = encode_colour_test_png(
                1024,
                768,
                3,
                |x, y| {
                    let at = |v: usize| u8::try_from(v % 256).unwrap();
                    [at(x / 4 + n * 3), at(y / 3 + n), at((x ^ y) / 3), 255]
                },
                |_| 0,
            );
            product.record = product
                .record
                .replace("image.columns=8", "image.columns=1024")
                .replace("image.lines=8", "image.lines=768");
            index_one(&station, product)
        })
        .collect();
    for product in &frames {
        wait("the preview", || {
            matches!(
                station.index.preview(product),
                crate::RenditionLookup::Ready(_)
            )
        });
    }
    let mark = mark_of(&station, |settings| {
        settings.text.content = "{station} {satellite} {channel} {time}".to_owned();
        settings.text.opacity = swr_config::Real(0.6);
        settings.shadow.enabled = true;
    });
    let ffmpeg = real_ffmpeg();
    let mut formats = vec![(Format::Gif, String::new())];
    if let Some(program) = ffmpeg {
        formats.push((Format::Mp4, program));
    }
    for (format, program) in formats {
        for side in [768_u32, 512] {
            let mut asked = request(&frames, format);
            asked.output.max_side = side;
            asked.output.fps = 8;
            let mut times = [Vec::new(), Vec::new()];
            let mut peaks = [0_u64; 2];
            for (slot, covered) in [false, true].into_iter().enumerate() {
                let watermark = if covered {
                    Watermarking::On(mark.clone())
                } else {
                    Watermarking::Off
                };
                use_settings(&station, watermark, &program, 400 << 20);
                for _ in 0..3 {
                    let (seconds, view) = timed(&station, Work::Series(asked.clone()));
                    assert_eq!(view.state, State::Done, "{view:?}");
                    assert_eq!(view.marked == Marked::Made, covered, "{view:?}");
                    times[slot].push(seconds);
                }
                peaks[slot] = peak_kib();
            }
            let mean =
                |v: &Vec<f64>| v.iter().sum::<f64>() / f64::from(u32::try_from(v.len()).unwrap());
            eprintln!(
                "MEASURE {} {side}px 24 frames: one output {:.2} s, two outputs {:.2} s (the copy adds {:.2} s, {:.0} ms a frame); peak memory {} then {} KiB",
                format.name(),
                mean(&times[0]),
                mean(&times[1]),
                mean(&times[1]) - mean(&times[0]),
                (mean(&times[1]) - mean(&times[0])) * 1000.0 / 24.0,
                peaks[0],
                peaks[1],
            );
        }
    }
    station.stop();
}
