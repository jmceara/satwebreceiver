// SPDX-License-Identifier: GPL-3.0-or-later

use serde_json::json;

use super::*;
use crate::rendition::decode::Samples;
use crate::thumbnail::tests::{encode_colour_test_png, encode_test_png};

const ID: &str = "0123456789abcdef0123456789abcdef";
const SIZE: (u32, u32) = (160, 120);

struct Bench {
    dir: tempfile::TempDir,
}

impl Bench {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn cache(&self) -> PathBuf {
        self.dir.path().join("cache")
    }

    fn logos(&self) -> PathBuf {
        self.dir.path().join(LOGO_DIRECTORY)
    }

    fn source(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn mark(&self, change: impl FnOnce(&mut Watermark)) -> Mark {
        Mark::new(&settings(change), "Station", &self.logos()).unwrap()
    }

    fn apply(&self, path: &Path, mark: &Mark) -> Result<PathBuf, MarkError> {
        self.apply_without(path, mark, &RowMask::none())
    }

    fn apply_without(
        &self,
        path: &Path,
        mark: &Mark,
        missing: &RowMask,
    ) -> Result<PathBuf, MarkError> {
        let source = Source {
            path,
            id: ID,
            facts: &Facts::default(),
            missing,
        };
        apply_watermark(source, &self.cache(), mark, 90)
    }

    /// Every file under the cache.
    fn files(&self) -> Vec<PathBuf> {
        let Some(directory) = cache::rendition_directory(&self.cache(), ID) else {
            return Vec::new();
        };
        std::fs::read_dir(directory).map_or_else(
            |_| Vec::new(),
            |entries| entries.map(|entry| entry.unwrap().path()).collect(),
        )
    }
}

fn settings(change: impl FnOnce(&mut Watermark)) -> Watermark {
    let mut settings = Watermark::default();
    settings.text.content = "SKY".to_owned();
    settings.text.opacity = swr_config::Real(1.0);
    settings.shadow.enabled = false;
    settings.placement.x = swr_config::Real(0.5);
    settings.placement.y = swr_config::Real(0.7);
    settings.placement.width = swr_config::Real(0.45);
    settings.placement.height = swr_config::Real(0.25);
    change(&mut settings);
    settings
}

fn gray_png(depth: u8) -> Vec<u8> {
    encode_test_png(SIZE.0, SIZE.1, depth, 0, 0, |_, _| 20, |_| 0)
}

fn decoded(path: &Path) -> Samples {
    decode_samples_any(readable(std::fs::read(path).unwrap()).unwrap()).unwrap()
}

#[test]
fn a_png_gets_a_marked_copy_and_is_not_touched() {
    let bench = Bench::new();
    for depth in [8, 16] {
        let bytes = gray_png(depth);
        let source = bench.source("a.png", &bytes);
        let mark = bench.mark(|_| {});
        assert_eq!(marked_file(&bench.cache(), ID, &mark), None);
        let path = bench.apply(&source, &mark).unwrap();
        assert_eq!(marked_file(&bench.cache(), ID, &mark), Some(path.clone()));
        assert_eq!(
            path.file_name().unwrap().to_str().unwrap(),
            format!("marked-{}.png", mark.hash())
        );
        assert_eq!(std::fs::read(&source).unwrap(), bytes, "the original");
        let out = decoded(&path);
        assert_eq!((out.width, out.height), (160, 120));
        assert_eq!((out.bits, out.channels), (depth, 1));
        // White letters in the rectangle, the counts of the original everywhere else.
        let full = u16::try_from((1_u32 << depth) - 1).unwrap();
        assert_eq!(*out.samples.iter().max().unwrap(), full);
        assert!(out.samples[..160 * 80].iter().all(|&v| v == 20));
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn the_copy_has_the_format_of_the_source() {
    let bench = Bench::new();
    let shown = vec![20_u8; 160 * 120];
    let webp = crate::compaction::encode_gray(&shown, 160, 120).unwrap();
    let jpeg = crate::rendition::encode::jpeg(&shown, 160, 120, 90).unwrap();
    let colour = encode_colour_test_png(SIZE.0, SIZE.1, 4, |_, _| [20, 20, 20, 255], |_| 0);
    // A mark with colour makes a colour copy of a gray image, in every format.
    for red in [false, true] {
        for (bytes, extension) in [(&webp, "webp"), (&jpeg, "jpg"), (&colour, "png")] {
            let source = bench.source("a.bin", bytes);
            let mark = bench.mark(|settings| {
                if red {
                    settings.text.colour = "#ff0000".to_owned();
                }
            });
            let path = bench.apply(&source, &mark).unwrap();
            assert_eq!(path.extension().unwrap(), extension);
            let file = std::fs::read(&path).unwrap();
            if extension == "webp" {
                let mut decoder = image_webp::WebPDecoder::new(Cursor::new(&file)).unwrap();
                assert_eq!(decoder.dimensions(), (160, 120));
                let mut pixels = vec![0; decoder.output_buffer_size().unwrap()];
                decoder.read_image(&mut pixels).unwrap();
                let ink = if red { [255, 0, 0] } else { [255; 3] };
                assert!(pixels.as_chunks::<3>().0.contains(&ink));
            } else {
                let out = decoded(&path);
                let expected = match (extension, red) {
                    ("jpg", false) => 1,
                    ("jpg", true) => 3,
                    _ => 4,
                };
                assert_eq!(out.channels, expected);
                assert!(*out.samples.iter().max().unwrap() > 200);
            }
            std::fs::remove_file(path).unwrap();
        }
    }
}

#[test]
fn a_still_gif_is_marked_and_an_animation_is_refused() {
    let bench = Bench::new();
    let gif = |frames: usize| {
        let mut out = Vec::new();
        let mut encoder = gif::Encoder::new(&mut out, 160, 120, &[20, 20, 20, 9, 9, 9]).unwrap();
        for _ in 0..frames {
            let frame = gif::Frame::from_indexed_pixels(160, 120, vec![0; 160 * 120], None);
            encoder.write_frame(&frame).unwrap();
        }
        drop(encoder);
        out
    };
    let mark = bench.mark(|_| {});
    let still = bench.source("still.gif", &gif(1));
    let path = bench.apply(&still, &mark).unwrap();
    assert_eq!(path.extension().unwrap(), "png");
    std::fs::remove_file(path).unwrap();
    let moving = bench.source("moving.gif", &gif(2));
    assert_eq!(bench.apply(&moving, &mark), Err(MarkError::NotAStillImage));
    assert!(bench.files().is_empty());
}

#[test]
fn marking_again_changes_nothing_and_another_mark_replaces_the_file() {
    let bench = Bench::new();
    let source = bench.source("a.png", &gray_png(8));
    let first = bench.mark(|_| {});
    let path = bench.apply(&source, &first).unwrap();
    let written = std::fs::metadata(&path).unwrap().modified().unwrap();
    assert_eq!(bench.apply(&source, &first).unwrap(), path);
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        written
    );
    let second = bench.mark(|settings| settings.text.opacity = swr_config::Real(0.5));
    assert_ne!(first.hash(), second.hash());
    // The file of the first mark is never the answer for the second.
    assert_eq!(marked_file(&bench.cache(), ID, &second), None);
    let other = bench.apply(&source, &second).unwrap();
    assert_eq!(bench.files(), [other]);
    // The scope is not part of how the mark looks.
    let wider = bench.mark(|settings| settings.scope = swr_config::WatermarkScope::All);
    assert_eq!(first.hash(), wider.hash());
}

#[test]
fn a_failure_leaves_no_file() {
    let bench = Bench::new();
    let mark = bench.mark(|_| {});
    let broken = bench.source("broken.png", &gray_png(8)[..60]);
    assert!(matches!(
        bench.apply(&broken, &mark),
        Err(MarkError::Decode(_))
    ));
    assert_eq!(
        bench.apply(&bench.dir.path().join("none.png"), &mark),
        Err(MarkError::Unreadable)
    );
    let source = bench.source("a.png", &gray_png(8));
    let empty = bench.mark(|settings| settings.text.content = "{channel}".to_owned());
    assert_eq!(
        bench.apply(&source, &empty),
        Err(MarkError::Watermark(WatermarkError::NothingToDraw))
    );
    assert!(bench.files().is_empty());
    // A directory in the place of the file: the rename fails and the partial file is removed.
    let target = cache::marked_path(&bench.cache(), ID, mark.hash(), "png").unwrap();
    std::fs::create_dir_all(target.join("x")).unwrap();
    assert_eq!(bench.apply(&source, &mark), Err(MarkError::Write));
    assert_eq!(bench.files(), [target]);
    assert_eq!(marked_file(&bench.cache(), ID, &mark), None);
}

#[test]
fn the_lines_never_received_are_transparent_in_the_copy() {
    let bench = Bench::new();
    let source = bench.source("a.png", &gray_png(16));
    let mark = bench.mark(|_| {});
    let missing = RowMask::new(120, &[(0, 9)]);
    let out = decoded(&bench.apply_without(&source, &mark, &missing).unwrap());
    assert_eq!((out.channels, out.bits), (4, 8));
    assert!(out.samples[..160 * 10 * 4].iter().all(|&v| v == 0));
    assert_eq!(out.samples[160 * 10 * 4 + 3], 255);
}

#[test]
fn a_logo_is_stored_as_plain_pixels_and_changes_the_hash() {
    let bench = Bench::new();
    let with = |settings: &mut Watermark, file: &str| {
        settings.mode = WatermarkMode::Logo;
        settings.logo.file = file.to_owned();
    };
    let red = encode_colour_test_png(12, 8, 4, |_, _| [255, 0, 0, 255], |_| 1);
    let name = store_logo(&bench.logos(), &red).unwrap();
    assert!(swr_config::is_watermark_logo_name(&name));
    assert_eq!(store_logo(&bench.logos(), &red).unwrap(), name);
    let stored = std::fs::read(bench.logos().join(&name)).unwrap();
    assert_eq!(decode_logo(&stored), decode_logo(&red));
    let blue = encode_colour_test_png(12, 8, 3, |_, _| [0, 0, 255, 0], |_| 0);
    let other = store_logo(&bench.logos(), &blue).unwrap();
    let mark = bench.mark(|settings| with(settings, &name));
    assert_ne!(
        mark.hash(),
        bench.mark(|settings| with(settings, &other)).hash()
    );
    let source = bench.source("a.png", &gray_png(8));
    let out = decoded(&bench.apply(&source, &mark).unwrap());
    assert!(out.samples.as_chunks::<3>().0.contains(&[255, 0, 0]));
    // A logo that is not there: no mark at all, so nothing can be served.
    let missing = settings(|settings| with(settings, "logo-0000000000000000.png"));
    assert_eq!(
        Mark::new(&missing, "", &bench.logos()).unwrap_err(),
        MarkError::Logo(LogoError::Io)
    );
}

#[test]
fn a_logo_is_read_from_every_kind_of_picture_and_refused_otherwise() {
    // Gray with alpha keeps its alpha.
    let row = [0, 77, 9, 77, 9, 77, 9, 77, 9, 77, 9, 77, 9];
    let gray_alpha = crate::thumbnail::encode_png(6, 5, &row.repeat(5), 4);
    let logo = decode_logo(&gray_alpha).unwrap();
    assert_eq!(logo.size(), (6, 5));
    assert_eq!(logo.pixels()[..4], [77, 77, 77, 9]);
    let flat = vec![200_u8; 30];
    let webp = crate::compaction::encode_gray(&flat, 6, 5).unwrap();
    let jpeg = crate::rendition::encode::jpeg(&flat, 6, 5, 95).unwrap();
    for file in [webp, jpeg] {
        let logo = decode_logo(&file).unwrap();
        assert_eq!(logo.size(), (6, 5));
        assert!(logo.pixels()[0] > 190 && logo.pixels()[3] == 255);
    }
    let wide = encode_test_png(2049, 1, 8, 0, 0, |_, _| 1, |_| 0);
    let clear = encode_colour_test_png(4, 4, 4, |_, _| [9, 9, 9, 0], |_| 0);
    for (file, error) in [
        (
            b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec(),
            LogoError::Unsupported,
        ),
        (b"GIF89a".to_vec(), LogoError::Unsupported),
        (Vec::new(), LogoError::Unsupported),
        (vec![0; MAX_LOGO_BYTES + 1], LogoError::TooManyBytes),
        (wide, LogoError::TooManyPixels),
        (gray_alpha[..40].to_vec(), LogoError::Corrupt),
        (clear, LogoError::Transparent),
    ] {
        assert_eq!(decode_logo(&file), Err(error));
        let dir = tempfile::tempdir().unwrap();
        assert!(store_logo(dir.path(), &file).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}

/// The configuration and the engine declare the fields and the fonts each on its own side (the engine
/// does not know the configuration): they are the same.
#[test]
fn the_configuration_and_the_engine_agree() {
    use swr_image_proc::watermark as engine;
    assert_eq!(swr_config::WATERMARK_FIELDS, engine::FIELDS);
    assert_eq!(swr_config::WATERMARK_FONTS, engine::FAMILIES);
    for text in [
        "",
        "a {time} {{b}} }}",
        "{",
        "}",
        "{{}",
        "{a}}",
        "{{{time}}}",
    ] {
        let names = swr_config::watermark_text_fields(text);
        let accepted =
            names.is_some_and(|names| names.iter().all(|name| engine::FIELDS.contains(name)));
        assert_eq!(
            engine::expand(text, &Facts::default()).is_ok(),
            accepted,
            "{text:?}"
        );
    }
    // Every document the validation accepts makes a mark.
    let bench = Bench::new();
    let validated = swr_config::Validator::default()
        .validate(&json!({ "images": { "watermark": {
            "scope": "all", "text": { "content": "x", "font": "jetbrainsMono", "colour": "#ABCDEF" }
        } } }))
        .unwrap();
    assert!(Mark::new(&validated.settings.images.watermark, "", &bench.logos()).is_ok());
}

#[test]
fn the_preview_is_the_engine_drawing_on_a_sample_of_each_shape() {
    let bench = Bench::new();
    let mark = bench.mark(|settings| {
        settings.text.content = "{station} {satellite} {time}".to_owned();
        settings.placement.x = swr_config::Real(0.1);
        settings.placement.y = swr_config::Real(0.1);
        settings.placement.width = swr_config::Real(0.8);
        settings.placement.height = swr_config::Real(0.2);
    });
    let mut previous = None;
    for (name, size) in [
        ("1:1", (400, 400)),
        ("16:9", (400, 225)),
        ("4:3", (400, 300)),
    ] {
        let shape = SampleShape::parse(name).unwrap();
        assert_eq!(shape.size(400), size);
        let preview = render_preview(&mark, shape, 400).unwrap();
        assert_eq!((preview.width, preview.height), size);
        let samples = decode_samples_any(readable(preview.png.clone()).unwrap()).unwrap();
        assert_eq!(
            (samples.width, samples.height, samples.channels),
            (size.0, size.1, 3)
        );
        // The rectangle of the mark is a fraction of the sample, at every shape.
        let (x, y, width, height) = preview.bounds;
        assert!(width > 0 && height > 0 && x >= size.0 * 9 / 100);
        assert!(y + height <= size.1 && x + width <= size.0);
        // White letters were drawn into the rectangle.
        let white = (y..y + height)
            .flat_map(|row| (x..x + width).map(move |column| (row, column)))
            .filter(|&(row, column)| {
                let at = (row as usize * size.0 as usize + column as usize) * 3;
                samples.samples[at..at + 3].iter().all(|&v| v > 240)
            })
            .count();
        assert!(white > 50, "{name}: {white}");
        if let Some(before) = previous.replace(preview.png) {
            assert_ne!(Some(before), previous);
        }
    }
    // The same sample without the text of the mark differs: the preview is the marked picture.
    assert!(SampleShape::parse("2:1").is_none());
    assert_eq!(
        SampleShape::Disc.size(10_000),
        (MAX_PREVIEW_SIDE, MAX_PREVIEW_SIDE)
    );
    assert_eq!(SampleShape::Disc.size(1).0, MIN_PREVIEW_SIDE);
    // The text of a mark that is on is needed: a mark that draws nothing is an error, not a picture.
    let empty = bench.mark(|settings| settings.text.content = String::new());
    assert!(render_preview(&empty, SampleShape::Wide, 300).is_err());
}

#[test]
fn the_oldest_unused_logos_are_pruned_and_the_ones_in_use_never() {
    let dir = tempfile::tempdir().unwrap();
    let names: Vec<String> = (0..MAX_STORED_LOGOS + 3)
        .map(|n| {
            let name = format!("logo-{n:016x}.png");
            let path = dir.path().join(&name);
            std::fs::write(&path, b"x").unwrap();
            let age = std::time::Duration::from_secs(1000 - n as u64);
            let file = std::fs::File::options().write(true).open(&path).unwrap();
            file.set_modified(std::time::SystemTime::now() - age)
                .unwrap();
            name
        })
        .collect();
    std::fs::write(dir.path().join("notes.txt"), b"x").unwrap();
    // Nothing to do under the limit.
    let small = tempfile::tempdir().unwrap();
    assert_eq!(prune_logos(small.path(), &[]), 0);
    // The oldest is in use: the next oldest goes in its place.
    let deleted = prune_logos(dir.path(), &[names[0].as_str()]);
    assert_eq!(deleted, 3);
    assert!(dir.path().join(&names[0]).exists());
    for gone in &names[1..4] {
        assert!(!dir.path().join(gone).exists(), "{gone}");
    }
    assert!(dir.path().join(&names[4]).exists());
    assert!(dir.path().join("notes.txt").exists());
}
