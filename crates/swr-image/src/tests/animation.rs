// SPDX-License-Identifier: GPL-3.0-or-later

//! Animation export (task 222) through the real store, database, index, renditions and worker: the
//! GIF of grayscale and colour frames decoded back, the MP4 through a stand-in encoder, the product
//! stored with its parents and parameters, the limits, the bounded queue and cancellation. No test
//! needs a real `ffmpeg`.

use gif::{ColorOutput, DecodeOptions};
use serde_json::json;
use swr_image_proc::animation::{Format, Output};

use super::*;
use crate::animation::mp4::fake::{self, Fake};
use crate::animation::{
    CancelOutcome, JobView, Request, Series, Settings, State, SubmitError, frames,
};
use crate::thumbnail::tests::encode_test_png;

fn value(x: usize, y: usize, shift: usize) -> u32 {
    u32::try_from((x * 7 + y * 5 + shift * 31) % 256).unwrap()
}

fn real(name: &str, minute: u64, shift: usize) -> StoredProduct {
    let mut product = image(name, minute, "C13", "Full Disk", "complete");
    product.bytes = encode_test_png(40, 30, 8, 0, 0, |x, y| value(x, y, shift), |_| 0);
    product
}

fn index_one(station: &Station, product: StoredProduct) -> IndexedProduct {
    let before = station.all().len();
    station.offer(product);
    wait("the product is indexed", || {
        station.all().len() == before + 1
    });
    station.all().remove(0)
}

/// `count` grayscale frames, oldest first.
fn gray_frames(station: &Station, count: usize) -> Vec<IndexedProduct> {
    (0..count)
        .map(|n| index_one(station, real(&format!("f{n}.png"), n as u64 * 10, n)))
        .collect()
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

fn request(frames: &[IndexedProduct], output: Output) -> Request {
    Request {
        series: series(),
        frames: frames.iter().map(|p| p.entry.id.clone()).collect(),
        output,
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

fn run(station: &Station, request: Request) -> JobView {
    let view = station.index.animation_submit(request).unwrap();
    finished(station, &view)
}

fn derived_dir(station: &Station) -> PathBuf {
    station.dir.path().join("derived")
}

fn stored_file(station: &Station, id: &str) -> (IndexedProduct, Vec<u8>) {
    let product = index::get_blocking(&station.database, id).unwrap().unwrap();
    let bytes = std::fs::read(derived_dir(station).join(&product.path)).unwrap();
    (product, bytes)
}

fn partial_files(station: &Station) -> Vec<PathBuf> {
    fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|e| {
                e.eq_ignore_ascii_case("part") || e.eq_ignore_ascii_case("partial")
            }) {
                found.push(path);
            }
        }
    }
    let mut found = Vec::new();
    walk(&derived_dir(station), &mut found);
    found
}

/// The delay and the indices of every frame of a GIF.
type GifFrames = Vec<(u16, Vec<u8>)>;

fn decoded(bytes: &[u8]) -> (gif::Decoder<&[u8]>, GifFrames) {
    let mut options = DecodeOptions::new();
    options.set_color_output(ColorOutput::Indexed);
    let mut decoder = options.read_info(bytes).unwrap();
    let mut frames = Vec::new();
    while let Some(frame) = decoder.read_next_frame().unwrap() {
        assert!(frame.palette.is_none(), "one global palette, no local ones");
        frames.push((frame.delay, frame.buffer.to_vec()));
    }
    (decoder, frames)
}

fn preview_of(station: &Station, product: &IndexedProduct) -> crate::rendition::Image {
    wait("the preview is made", || {
        matches!(
            station.index.preview(product),
            crate::RenditionLookup::Ready(_)
        )
    });
    let crate::RenditionLookup::Ready(preview) = station.index.preview(product) else {
        panic!("a preview")
    };
    frames::decode_preview(preview.jpeg).unwrap()
}

#[test]
fn a_gif_of_three_frames_is_a_derived_animation_of_its_first_frame_with_its_parameters() {
    let station = station();
    let products = gray_frames(&station, 3);
    let originals: Vec<Vec<u8>> = products
        .iter()
        .map(|p| std::fs::read(station.root.join(&p.path)).unwrap())
        .collect();
    let view = run(&station, request(&products, output(Format::Gif)));
    assert_eq!(view.state, State::Done, "{view:?}");
    assert_eq!(
        (view.frames_done, view.frames_total, view.frames_skipped),
        (3, 3, 0)
    );
    let (product, bytes) = stored_file(&station, view.product_id.as_ref().unwrap());

    // Listed beside its first frame as an animation, in the derived area.
    assert_eq!(product.entry.product_type, "animation");
    assert_eq!(product.entry.format.as_deref(), Some("gif"));
    // Task 270: named after the line it shows (its series: channel and region).
    assert_eq!(product.entry.title.as_deref(), Some("C13 · Full Disk"));
    assert_eq!(product.entry.media, Media::Image);
    // Task 392: an export a person asked for is listed under no rule.
    assert_eq!(product.entry.rule, None);
    assert_eq!(
        product.parent_id.as_deref(),
        Some(products[0].entry.id.as_str())
    );
    assert_eq!(product.area, Area::Derived);
    assert!(
        product.path.contains("/animation/") && product.path.to_ascii_lowercase().ends_with(".gif")
    );
    assert_eq!(
        (product.entry.width, product.entry.height),
        (Some(40), Some(30))
    );

    // The GIF decodes back: three frames, the delay of the speed, the last held, the pixels of the
    // previews (grayscale palette: the indices are the pixel values).
    let (decoder, frames_back) = decoded(&bytes);
    assert_eq!((decoder.width(), decoder.height()), (40, 30));
    assert_eq!(decoder.global_palette().map(<[u8]>::len), Some(768));
    assert_eq!(frames_back.len(), 3);
    assert_eq!(
        frames_back
            .iter()
            .map(|(delay, _)| *delay)
            .collect::<Vec<_>>(),
        [20, 20, 70]
    );
    for (n, product) in products.iter().enumerate() {
        let expected = frames::fit(preview_of(&station, product), (40, 30));
        assert_eq!(frames_back[n].1, expected.pixels, "frame {n}");
    }

    // How it was made: parents, parameters, history; the frames untouched.
    let record = station.index.processing_of(&product.entry.id).unwrap();
    assert_eq!(record.kind, "animation");
    assert_eq!(
        record
            .parents
            .iter()
            .map(|(role, id, _)| (role.as_str(), id.as_str()))
            .collect::<Vec<_>>(),
        [
            ("first", products[0].entry.id.as_str()),
            ("frame", products[1].entry.id.as_str()),
            ("last", products[2].entry.id.as_str()),
        ]
    );
    let recipe = record.recipe.unwrap();
    assert_eq!(recipe["format"], "gif");
    assert_eq!(
        (recipe["fps"].clone(), recipe["maxSide"].clone()),
        (5.into(), 256.into())
    );
    assert_eq!(recipe["dwellLastMs"], 500);
    assert_eq!(recipe["frames"].as_array().unwrap().len(), 3);
    assert_eq!(recipe["series"]["channel"], "C13");
    assert!(recipe["encoder"].as_str().unwrap().starts_with("gif "));
    assert!(
        runtime()
            .block_on(files::derived_of(&station.database, &products[0].entry.id))
            .unwrap()
            .iter()
            .any(|(id, _)| *id == product.entry.id)
    );
    for (product, before) in products.iter().zip(&originals) {
        assert_eq!(
            &std::fs::read(station.root.join(&product.path)).unwrap(),
            before
        );
    }
    assert!(partial_files(&station).is_empty());
    station.stop();
}

#[test]
fn the_same_request_gives_the_same_product() {
    let station = station();
    let products = gray_frames(&station, 2);
    let first = run(&station, request(&products, output(Format::Gif)));
    let second = run(&station, request(&products, output(Format::Gif)));
    assert_eq!(first.state, State::Done);
    assert_eq!(second.product_id, first.product_id);
    let animations: Vec<_> = station
        .all()
        .into_iter()
        .filter(|p| p.entry.product_type == "animation")
        .collect();
    assert_eq!(animations.len(), 1);
    station.stop();
}

#[test]
fn an_asked_time_is_written_on_every_frame() {
    let station = station();
    let products = gray_frames(&station, 2);
    let frames_of = |stamp| {
        let mut asked = request(&products, output(Format::Gif));
        asked.stamp = stamp;
        let view = run(&station, asked);
        assert_eq!(view.state, State::Done, "{view:?}");
        let (_, bytes) = stored_file(&station, view.product_id.as_ref().unwrap());
        decoded(&bytes).1
    };
    let plain = frames_of(None);
    let written = frames_of(Some(-180));
    assert_eq!(written.len(), plain.len());
    for (with, without) in written.iter().zip(&plain) {
        assert_ne!(with.1, without.1);
    }
    station.stop();
}

#[test]
fn colour_frames_share_one_palette_of_at_most_256_colours_close_to_the_previews() {
    let station = station();
    let products = gray_frames(&station, 3);
    // Colour versions of the frames: the same scan through a colour map.
    let steps = ImageIndex::enhancement_chain(
        &json!([{"id": "colormap", "parameters": {"preset": "viridis"}}]),
    )
    .unwrap();
    let versions: Vec<IndexedProduct> = products
        .iter()
        .map(|product| {
            let saved = station.index.enhance_save(product, &steps).unwrap();
            wait("the colour version is indexed", || {
                index::get_blocking(&station.database, &saved.id)
                    .unwrap()
                    .is_some()
            });
            index::get_blocking(&station.database, &saved.id)
                .unwrap()
                .unwrap()
        })
        .collect();
    let mut asked = request(&versions, output(Format::Gif));
    asked.series.product_type = "enhanced".to_owned();
    let view = run(&station, asked);
    assert_eq!(view.state, State::Done, "{view:?}");
    let (_, bytes) = stored_file(&station, view.product_id.as_ref().unwrap());
    let (decoder, frames_back) = decoded(&bytes);
    let palette = decoder.global_palette().unwrap().to_vec();
    assert!(
        palette.len() <= 768 && palette.len() > 3 * 16,
        "{} colours",
        palette.len() / 3
    );
    assert_eq!(frames_back.len(), 3);
    // The colours are those of the previews within the documented bound (JPEG of the preview plus
    // the 5-bit quantization of the palette): a mean error of at most 12 levels.
    for (n, version) in versions.iter().enumerate() {
        let expected = frames::fit(preview_of(&station, version), (40, 30));
        let samples = frames::samples(&expected);
        let mut error = 0u64;
        for (pixel, index) in samples.as_chunks::<3>().0.iter().zip(&frames_back[n].1) {
            let colour = &palette[usize::from(*index) * 3..usize::from(*index) * 3 + 3];
            error += pixel
                .iter()
                .zip(colour)
                .map(|(a, b)| u64::from(a.abs_diff(*b)))
                .max()
                .unwrap();
        }
        assert!(
            error / (40 * 30) <= 12,
            "frame {n}: mean error {}",
            error / (40 * 30)
        );
    }
    station.stop();
}

#[test]
fn a_frame_that_is_gone_or_not_an_image_is_left_out_and_counted_never_replaced() {
    let station = station();
    let products = gray_frames(&station, 2);
    let note = index_one(&station, text("note.txt", 500));
    let mut asked = request(&products, output(Format::Gif));
    asked.frames.insert(1, note.entry.id.clone());
    asked.frames.push("f".repeat(32));
    let view = run(&station, asked);
    assert_eq!(view.state, State::Done, "{view:?}");
    assert_eq!(view.frames_skipped, 2);
    let (_, bytes) = stored_file(&station, view.product_id.as_ref().unwrap());
    assert_eq!(decoded(&bytes).1.len(), 2);
    let record = station
        .index
        .processing_of(view.product_id.as_ref().unwrap())
        .unwrap();
    assert_eq!(record.recipe.unwrap()["framesSkipped"], 2);
    station.stop();
}

#[test]
fn an_animation_with_no_readable_frame_fails_and_stores_nothing() {
    let station = station();
    let mut asked = request(&[], output(Format::Gif));
    asked.frames = vec!["a".repeat(32)];
    let view = run(&station, asked);
    assert_eq!(view.state, State::Failed);
    assert_eq!(view.code, Some("image.export_no_frames"));
    assert!(
        !station
            .all()
            .iter()
            .any(|p| p.entry.product_type == "animation")
    );
    assert!(partial_files(&station).is_empty());
    station.stop();
}

#[test]
fn an_output_over_the_limit_aborts_the_job_and_removes_the_temporary_file() {
    let station = station();
    let products = gray_frames(&station, 3);
    station.index.set_animation_settings(Arc::new(|| Settings {
        max_export_bytes: 100,
        ..Settings::default()
    }));
    let view = run(&station, request(&products, output(Format::Gif)));
    assert_eq!(view.state, State::Failed);
    assert_eq!(view.code, Some("image.export_too_large"));
    assert!(
        !station
            .all()
            .iter()
            .any(|p| p.entry.product_type == "animation")
    );
    assert!(partial_files(&station).is_empty());
    station.stop();
}

#[test]
fn a_request_is_checked_against_the_limits_before_it_is_queued() {
    let station = station();
    let products = gray_frames(&station, 1);
    let good = request(&products, output(Format::Gif));
    for (changed, field) in [
        (
            Output {
                fps: 0,
                ..good.output
            },
            "fps",
        ),
        (
            Output {
                fps: 21,
                ..good.output
            },
            "fps",
        ),
        (
            Output {
                max_side: 100,
                ..good.output
            },
            "maxSide",
        ),
        (
            Output {
                max_side: 4_000,
                ..good.output
            },
            "maxSide",
        ),
        (
            Output {
                dwell_last_ms: 5_000,
                ..good.output
            },
            "dwellLastMs",
        ),
    ] {
        let refused = station
            .index
            .animation_submit(Request {
                output: changed,
                ..good.clone()
            })
            .unwrap_err();
        assert!(
            matches!(&refused, SubmitError::Output(e) if e.field == field),
            "{refused:?}"
        );
    }
    let empty = Request {
        frames: vec![],
        ..good
    };
    assert_eq!(
        station.index.animation_submit(empty).unwrap_err(),
        SubmitError::NoFrames
    );
    station.stop();
}

#[test]
fn mp4_is_unsupported_without_a_working_program_and_says_why() {
    let station = station();
    let products = gray_frames(&station, 1);
    let capabilities = station.index.animation_capabilities();
    assert!(capabilities.gif);
    assert!(!capabilities.mp4.available);
    assert!(capabilities.mp4.reason.unwrap().contains("no ffmpeg"));
    let refused = station
        .index
        .animation_submit(request(&products, output(Format::Mp4)))
        .unwrap_err();
    assert!(matches!(refused, SubmitError::Unsupported(_)));
    // A program that does not answer -version is unsupported with its own reason.
    let broken = Fake::new("noversion");
    let path = broken.path();
    station
        .index
        .set_animation_settings(Arc::new(move || Settings {
            ffmpeg_path: path.clone(),
            ..Settings::default()
        }));
    let capabilities = station.index.animation_capabilities();
    assert!(!capabilities.mp4.available);
    assert!(capabilities.mp4.reason.unwrap().contains("error"));
    station.stop();
}

fn with_program(station: &Station, fake: &Fake) {
    let path = fake.path();
    station
        .index
        .set_animation_settings(Arc::new(move || Settings {
            ffmpeg_path: path.clone(),
            ..Settings::default()
        }));
}

#[test]
fn an_mp4_is_fed_raw_frames_through_the_encoder_and_stored_like_a_gif() {
    let station = station();
    let fake = Fake::new("ok");
    with_program(&station, &fake);
    let products = gray_frames(&station, 3);
    let capabilities = station.index.animation_capabilities();
    assert!(capabilities.mp4.available);
    assert_eq!(
        capabilities.mp4.encoder.as_deref(),
        Some("fake-ffmpeg version 9.9-test")
    );
    let asked = Output {
        fps: 4,
        dwell_last_ms: 1_000,
        ..output(Format::Mp4)
    };
    let view = run(&station, request(&products, asked));
    assert_eq!(view.state, State::Done, "{view:?}");
    let (product, bytes) = stored_file(&station, view.product_id.as_ref().unwrap());
    assert_eq!(product.entry.format.as_deref(), Some("mp4"));
    assert!(product.path.to_ascii_lowercase().ends_with(".mp4"));
    assert_eq!(bytes, vec![7_u8; 1000]);
    // 3 frames and the last held one second at 4 frames per second: 4 more copies of it.
    let sidecar = |extension: &str| {
        std::fs::read_dir(derived_dir(&station))
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.to_string_lossy().ends_with(extension))
            .unwrap()
    };
    let input: u64 = std::fs::read_to_string(sidecar(".stdin"))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(input, (3 + 4) * 40 * 30);
    let output_path = PathBuf::from(sidecar(".args").to_string_lossy().trim_end_matches(".args"));
    let arguments = fake::recorded_arguments(&output_path);
    assert_eq!(arguments[5..9], ["-pix_fmt", "gray", "-s", "40x30"]);
    assert_eq!(arguments[9..11], ["-r", "4"]);
    let record = station
        .index
        .processing_of(&product.entry.id)
        .unwrap()
        .recipe
        .unwrap();
    assert_eq!(record["encoder"], "fake-ffmpeg version 9.9-test");
    assert_eq!(record["format"], "mp4");
    assert!(partial_files(&station).is_empty());
    station.stop();
}

#[test]
fn a_failing_encoder_fails_the_job_with_what_it_said_and_stores_nothing() {
    let station = station();
    let fake = Fake::new("fail");
    with_program(&station, &fake);
    let products = gray_frames(&station, 2);
    let view = run(&station, request(&products, output(Format::Mp4)));
    assert_eq!(view.state, State::Failed);
    assert_eq!(view.code, Some("image.export_failed"));
    assert!(view.reason.unwrap().contains('E'));
    assert!(
        !station
            .all()
            .iter()
            .any(|p| p.entry.product_type == "animation")
    );
    assert!(partial_files(&station).is_empty());
    station.stop();
}

#[test]
fn an_mp4_over_the_limit_aborts_and_removes_the_file() {
    let station = station();
    let fake = Fake::new("big");
    let path = fake.path();
    station
        .index
        .set_animation_settings(Arc::new(move || Settings {
            ffmpeg_path: path.clone(),
            max_export_bytes: 100_000,
            ..Settings::default()
        }));
    let products = gray_frames(&station, 2);
    let view = run(&station, request(&products, output(Format::Mp4)));
    assert_eq!(view.state, State::Failed);
    assert_eq!(view.code, Some("image.export_too_large"));
    assert!(partial_files(&station).is_empty());
    station.stop();
}

#[test]
fn one_job_runs_at_a_time_four_wait_the_fifth_is_refused_and_a_job_can_be_cancelled() {
    let station = station();
    let fake = Fake::new("hang");
    with_program(&station, &fake);
    let products = gray_frames(&station, 2);
    let asked = request(&products, output(Format::Mp4));
    let running = station.index.animation_submit(asked.clone()).unwrap();
    wait("the first job runs", || {
        station.index.animation_job(&running.id).unwrap().state == State::Running
    });
    let waiting: Vec<JobView> = (0..4)
        .map(|_| station.index.animation_submit(asked.clone()).unwrap())
        .collect();
    assert!(waiting.iter().all(|view| view.state == State::Queued));
    assert_eq!(
        station.index.animation_submit(asked.clone()).unwrap_err(),
        SubmitError::Busy
    );

    // A waiting job is removed at once; a running one is told to stop and the next one starts.
    assert_eq!(
        station.index.animation_cancel(&waiting[0].id),
        Some(CancelOutcome::Cancelled)
    );
    assert_eq!(
        station.index.animation_job(&waiting[0].id).unwrap().state,
        State::Cancelled
    );
    assert_eq!(
        station.index.animation_cancel(&running.id),
        Some(CancelOutcome::Requested)
    );
    assert_eq!(finished(&station, &running).state, State::Cancelled);
    wait("the next job runs", || {
        station.index.animation_job(&waiting[1].id).unwrap().state == State::Running
    });
    assert_eq!(
        station.index.animation_cancel(&running.id),
        Some(CancelOutcome::Finished(State::Cancelled))
    );
    assert_eq!(station.index.animation_cancel("999"), None);
    assert_eq!(station.index.animation_cancel("x"), None);
    for view in &waiting[1..] {
        let _ = station.index.animation_cancel(&view.id);
    }
    assert_eq!(finished(&station, &waiting[1]).state, State::Cancelled);
    assert!(
        !station
            .all()
            .iter()
            .any(|p| p.entry.product_type == "animation")
    );
    wait("the temporary files are gone", || {
        partial_files(&station).is_empty()
    });
    station.stop();
}

#[test]
fn the_progress_of_a_job_is_published_on_the_event_bus() {
    let station = station();
    let events = station.index.animation_events().subscribe(256);
    let products = gray_frames(&station, 3);
    let view = run(&station, request(&products, output(Format::Gif)));
    assert_eq!(view.state, State::Done);
    let mut seen = Vec::new();
    while let Some(delivery) = events.try_recv() {
        seen.push((delivery.event.state, delivery.event.frames_done));
    }
    assert_eq!(seen.first(), Some(&(State::Queued, 0)));
    assert!(seen.contains(&(State::Running, 0)));
    assert!(seen.contains(&(State::Running, 3)));
    assert_eq!(seen.last().map(|(state, _)| *state), Some(State::Done));
    station.stop();
}

/// Peak resident memory of the process in KiB (Linux), 0 elsewhere.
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

/// Not a test of behaviour (task 400): the cost of the default animation of the built-in rules (24
/// frames, 768 px, GIF, 500 ms a frame) with the receive side stood in for by busy threads that do
/// receiver-like arithmetic (a complex multiply-accumulate filter over a buffer) at normal priority.
/// For each load level it prints the encode time and how much the busy threads' throughput fell while
/// the encode ran (1.00 = reception did not notice it). Run in release mode on the machine to measure:
/// `cargo test -p swr-image --release --lib measure_the_default_animation -- --ignored --nocapture`.
/// `SWR_MEASURE_BUSY` (comma list of thread counts) replaces the default levels.
#[test]
#[ignore = "a measurement, not a check: prints times"]
#[allow(clippy::cast_precision_loss)]
fn measure_the_default_animation_under_a_busy_receiver() {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::time::Instant;

    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let levels: Vec<usize> = std::env::var("SWR_MEASURE_BUSY").map_or_else(
        |_| vec![0, cores.saturating_sub(1), cores],
        |text| {
            text.split(',')
                .filter_map(|v| v.trim().parse().ok())
                .collect()
        },
    );
    let station = station();
    let frames: Vec<IndexedProduct> = (0..24)
        .map(|n| {
            let mut product = image(
                &format!("d{n}.png"),
                n as u64 * 10,
                "C13",
                "Full Disk",
                "complete",
            );
            product.bytes = crate::thumbnail::tests::encode_colour_test_png(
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
    let mut asked = request(&frames, output(Format::Gif));
    asked.output.max_side = 768;
    asked.output.fps = 2;
    for busy in levels {
        let stop = Arc::new(AtomicBool::new(false));
        let work = Arc::new(AtomicU64::new(0));
        let threads: Vec<_> = (0..busy)
            .map(|_| {
                let (stop, work) = (Arc::clone(&stop), Arc::clone(&work));
                std::thread::spawn(move || {
                    let taps: Vec<(f32, f32)> = (0..64)
                        .map(|k| (k as f32 * 0.01, 1.0 - k as f32 * 0.01))
                        .collect();
                    let input: Vec<(f32, f32)> = (0..4096)
                        .map(|k| ((k % 17) as f32, (k % 5) as f32))
                        .collect();
                    let mut sink = 0.0_f32;
                    while !stop.load(Ordering::Relaxed) {
                        let mut acc = (0.0_f32, 0.0_f32);
                        for window in input.windows(64).step_by(8) {
                            for (a, b) in window.iter().zip(&taps) {
                                acc.0 += a.0 * b.0 - a.1 * b.1;
                                acc.1 += a.0 * b.1 + a.1 * b.0;
                            }
                        }
                        sink += acc.0 + acc.1;
                        work.fetch_add(1, Ordering::Relaxed);
                    }
                    std::hint::black_box(sink)
                })
            })
            .collect();
        // The rate of the busy threads alone, then during the encodes.
        let rate = |since: u64, from: Instant| {
            (work.load(Ordering::Relaxed) - since) as f64 / from.elapsed().as_secs_f64().max(1e-9)
        };
        let alone = if busy == 0 {
            0.0
        } else {
            let (before, start) = (work.load(Ordering::Relaxed), Instant::now());
            std::thread::sleep(Duration::from_secs(3));
            rate(before, start)
        };
        let mut seconds = Vec::new();
        let (before, start) = (work.load(Ordering::Relaxed), Instant::now());
        for _ in 0..3 {
            let began = Instant::now();
            let view = run(&station, asked.clone());
            assert_eq!(view.state, State::Done, "{view:?}");
            seconds.push(began.elapsed().as_secs_f64());
        }
        let during = rate(before, start);
        stop.store(true, Ordering::Relaxed);
        for thread in threads {
            thread.join().unwrap();
        }
        let mean = seconds.iter().sum::<f64>() / seconds.len() as f64;
        let ratio = if busy == 0 { 1.0 } else { during / alone };
        eprintln!(
            "MEASURE default animation 24 frames 768px gif: busy threads {busy} of {cores} cores, encode {mean:.2} s (runs {seconds:.2?}), busy throughput during the encode {ratio:.2} of alone, peak memory {} KiB",
            peak_kib()
        );
    }
    station.stop();
}
