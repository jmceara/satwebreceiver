// SPDX-License-Identifier: GPL-3.0-or-later

//! The products of the broadcast (task 373, `docs/modules/swr-plugin-himawaricast.md#products`): the
//! segments of a band and observation become one image; every other file is delivered as received.
//!
//! Segments are kept **compressed** until their image closes, because a whole observation is open at
//! once (14 bands of 15 MB each); then one image at a time is decompressed, placed and encoded.

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;

use swr_plugin::png;

use crate::bzip2::decompress;
use crate::protocol::{COUNT_BITS, MAX_DECOMPRESSED_OCTETS, SATELLITE};
use crate::segment::{Form, Geometry, Segment, SegmentName, rfc3339};

/// Product type of an image from the HRIT segments.
pub const HRIT_IMAGE: &str = "himawari-hrit-image";
/// Product type of an image from the LRIT segments.
pub const LRIT_IMAGE: &str = "himawari-lrit-image";
/// Product type of an image segment delivered as received.
pub const SEGMENT_FILE: &str = "himawari-segment";
/// Product type of the forecast grids [HC-FILE-04].
pub const GRID_FILE: &str = "himawaricast-grid";
/// Product type of the surface and upper-air observations [HC-FILE-04].
pub const OBSERVATION_FILE: &str = "himawaricast-observations";
/// Product type of the ocean winds of the scatterometer [HC-FILE-04].
pub const WIND_FILE: &str = "himawaricast-winds";
/// Product type of any other file.
pub const OTHER_FILE: &str = "himawaricast-other";
/// Every product type.
pub const PRODUCT_TYPES: [&str; 7] = [
    HRIT_IMAGE,
    LRIT_IMAGE,
    SEGMENT_FILE,
    GRID_FILE,
    OBSERVATION_FILE,
    WIND_FILE,
    OTHER_FILE,
];
/// First line of every record: the format and its version (the one the product sink reads).
pub const RECORD_FORMAT: &str = "swr-product-record/1";
/// Longest record text: the data function takes most of it (1 333 octets in a received file, at
/// most 4 characters each), within the 64 KiB the index reads.
pub const MAX_RECORD_OCTETS: usize = 60 << 10;
/// Largest data function kept in a record, octets.
const MAX_DATA_FUNCTION: usize = 12 << 10;
/// Closed images remembered, so that a late segment opens nothing.
const CLOSED_KEPT: usize = 64;

/// Bounds of a [`Products`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProductsConfig {
    /// Most images open at once.
    pub max_open_images: usize,
    /// Most octets of segments held, as received.
    pub max_held_octets: usize,
    /// Minutes of observation time after which an image is closed: it is that much older than the
    /// newest segment.
    pub max_age_minutes: i64,
    /// Most samples of an image that is put together; the segments of a larger one are delivered as
    /// received.
    pub max_pixels: usize,
    /// Largest encoded image, octets.
    pub max_image_octets: usize,
}

impl Default for ProductsConfig {
    /// Three observations of 18 images, 128 MiB, 30 minutes, and the 36 Mi samples and 32 MiB that
    /// the rest of the application accepts.
    fn default() -> Self {
        Self {
            max_open_images: 54,
            max_held_octets: 128 << 20,
            max_age_minutes: 30,
            max_pixels: 36 << 20,
            max_image_octets: 32 << 20,
        }
    }
}

/// Counters of a [`Products`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProductsCounters {
    /// Files given.
    pub files: u64,
    /// Segments kept for an image.
    pub segments: u64,
    /// Segments that had already arrived, or of an image already closed.
    pub repeated: u64,
    /// Files with the name of a segment that could not be used, delivered as received.
    pub unusable: u64,
    /// Images delivered with every segment.
    pub images_complete: u64,
    /// Images delivered with segments missing.
    pub images_incomplete: u64,
    /// Files delivered as received.
    pub files_as_received: u64,
}

/// A product and its record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Product {
    /// File name.
    pub name: String,
    /// Product type, one of [`PRODUCT_TYPES`].
    pub kind: &'static str,
    /// Octets.
    pub data: Vec<u8>,
    /// Whether nothing is missing.
    pub complete: bool,
    /// Text of the product record.
    pub record: String,
}

/// Why an image was closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Closed {
    Complete,
    Superseded,
    Evicted,
    EndOfStream,
}

impl Closed {
    /// The names the interface explains.
    fn name(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Superseded => "superseded",
            Self::Evicted => "evicted",
            Self::EndOfStream => "end-of-stream",
        }
    }
}

#[derive(Clone, Debug)]
struct OpenImage {
    band: &'static str,
    form: Form,
    observation: i64,
    /// The headers of the first segment that arrived.
    headers: Segment,
    /// The segments as received, with their names, by number from 1.
    segments: Vec<Option<(String, Vec<u8>)>>,
}

impl OpenImage {
    fn octets(&self) -> usize {
        self.segments.iter().flatten().map(|(_, d)| d.len()).sum()
    }
}

/// Why a file with the name of a segment is delivered as received.
#[derive(Clone, Copy, Debug)]
enum Reason {
    /// It cannot be used.
    Unusable(&'static str),
    /// It is good, but too large for an image here.
    TooLarge(&'static str),
}

#[derive(Clone, Debug)]
enum Ready {
    Image(String, OpenImage, Closed),
    File(String, &'static str, Vec<u8>, Option<Reason>),
}

/// Turns the files of the broadcast into products. [`Products::push`] takes a file, then
/// [`Products::next_product`] gives the products that are ready, one at a time.
#[derive(Clone, Debug)]
pub struct Products {
    config: ProductsConfig,
    /// By image name.
    open: BTreeMap<String, OpenImage>,
    held: usize,
    newest: i64,
    closed: VecDeque<String>,
    ready: VecDeque<Ready>,
    counters: ProductsCounters,
}

impl Default for Products {
    fn default() -> Self {
        Self::new(ProductsConfig::default())
    }
}

/// The samples of a segment and its headers, from the file as received.
fn open_segment(data: &[u8]) -> Result<(Segment, Vec<u8>), &'static str> {
    let file = if data.starts_with(b"BZh") {
        decompress(data, MAX_DECOMPRESSED_OCTETS).map_err(|_| "the file cannot be decompressed")?
    } else {
        data.to_vec()
    };
    Ok((Segment::read(&file)?, file))
}

/// The product type of a file that is not an image segment [HC-FILE-04].
fn kind_of(name: &str) -> &'static str {
    let grid = name.strip_prefix("GS").is_some_and(|rest| {
        rest.as_bytes()
            .get(..6)
            .is_some_and(|d| d.iter().all(u8::is_ascii_digit))
    });
    if grid {
        GRID_FILE
    } else if name.starts_with("essential_1_") {
        OBSERVATION_FILE
    } else if name.starts_with("essential_2_") {
        WIND_FILE
    } else {
        OTHER_FILE
    }
}

/// Adds `key=value` with every octet outside printable ASCII, and the backslash, escaped.
fn field(record: &mut String, key: &str, value: &[u8]) {
    let _ = write!(record, "{key}=");
    for &b in value {
        match b {
            b'\\' => record.push_str("\\\\"),
            0x20..=0x7E => record.push(char::from(b)),
            _ => {
                let _ = write!(record, "\\x{b:02X}");
            }
        }
    }
    record.push('\n');
}

/// The first fields of every record.
fn head(name: &str, kind: &str, size: usize, status: &str, reason: Option<&str>) -> String {
    let mut record = format!("format={RECORD_FORMAT}\n");
    field(&mut record, "product", name.as_bytes());
    field(&mut record, "type", kind.as_bytes());
    field(&mut record, "status", status.as_bytes());
    if let Some(reason) = reason {
        field(&mut record, "reason", reason.as_bytes());
    }
    let _ = writeln!(record, "size={size}");
    record
}

/// What the name of an image says.
fn origin(record: &mut String, band: &str, form: Form, observation: i64) {
    let time = rfc3339(observation);
    let _ = write!(
        record,
        "image.satellite={SATELLITE}\nimage.product=DK01\nimage.region=FD\nimage.channel={band}\n\
         image.time_utc={time}\nimage.date={}\nimage.time={}\nhimawaricast.form={}\n",
        &time[..10],
        &time[11..time.len() - 1],
        match form {
            Form::Hrit => "HRIT",
            Form::Lrit => "LRIT",
        }
    );
}

impl Products {
    /// With nothing open.
    #[must_use]
    pub fn new(config: ProductsConfig) -> Self {
        Self {
            config,
            open: BTreeMap::new(),
            held: 0,
            newest: i64::MIN,
            closed: VecDeque::with_capacity(CLOSED_KEPT),
            ready: VecDeque::new(),
            counters: ProductsCounters::default(),
        }
    }

    /// What happened so far.
    #[must_use]
    pub fn counters(&self) -> ProductsCounters {
        self.counters
    }

    /// Images waiting for segments.
    #[must_use]
    pub fn open_images(&self) -> usize {
        self.open.len()
    }

    /// Takes a file as received, with its name.
    pub fn push(&mut self, name: &str, data: Vec<u8>) {
        self.counters.files += 1;
        let Some(parsed) = SegmentName::parse(name) else {
            let kind = kind_of(name);
            self.ready
                .push_back(Ready::File(name.to_owned(), kind, data, None));
            return;
        };
        if self.closed.iter().any(|c| c == parsed.image) {
            self.counters.repeated += 1;
            return;
        }
        let checked = open_segment(&data).and_then(|(segment, _)| {
            let known = self.open.get(parsed.image).map(|i| i.headers.geometry);
            if segment.number != parsed.number {
                Err("the number of the segment is not that of its name")
            } else if known.is_some_and(|g| g != segment.geometry) {
                Err("the segment is not of the size of the others")
            } else {
                Ok(segment)
            }
        });
        let headers = match checked {
            Ok(segment) if segment.geometry.pixels() <= self.config.max_pixels => segment,
            other => {
                let reason = match other {
                    Ok(_) => {
                        Reason::TooLarge("the image is larger than this software puts together")
                    }
                    Err(reason) => {
                        self.counters.unusable += 1;
                        Reason::Unusable(reason)
                    }
                };
                let file = Ready::File(name.to_owned(), SEGMENT_FILE, data, Some(reason));
                self.ready.push_back(file);
                return;
            }
        };
        self.keep(name, &parsed, headers, data);
    }

    fn keep(&mut self, name: &str, parsed: &SegmentName<'_>, headers: Segment, data: Vec<u8>) {
        let index = usize::from(headers.number - 1);
        let image = self
            .open
            .entry(parsed.image.to_owned())
            .or_insert_with(|| OpenImage {
                band: parsed.band,
                form: parsed.form,
                observation: parsed.observation,
                segments: vec![None; usize::from(headers.geometry.segments)],
                headers,
            });
        if image.segments[index].is_some() {
            self.counters.repeated += 1;
            return;
        }
        self.held += data.len();
        self.counters.segments += 1;
        image.segments[index] = Some((name.to_owned(), data));
        if image.segments.iter().all(Option::is_some) {
            self.close(parsed.image, Closed::Complete);
        }
        self.newest = self.newest.max(parsed.observation);
        while let Some((key, observation)) = self.oldest() {
            let reason = if observation + self.config.max_age_minutes <= self.newest {
                Closed::Superseded
            } else if self.open.len() > self.config.max_open_images
                || self.held > self.config.max_held_octets
            {
                Closed::Evicted
            } else {
                break;
            };
            self.close(&key, reason);
        }
    }

    fn oldest(&self) -> Option<(String, i64)> {
        self.open
            .iter()
            .min_by_key(|(_, i)| i.observation)
            .map(|(key, i)| (key.clone(), i.observation))
    }

    fn close(&mut self, key: &str, reason: Closed) {
        let Some(image) = self.open.remove(key) else {
            return;
        };
        self.held -= image.octets();
        if self.closed.len() == CLOSED_KEPT {
            self.closed.pop_front();
        }
        self.closed.push_back(key.to_owned());
        self.ready
            .push_back(Ready::Image(key.to_owned(), image, reason));
    }

    /// Closes every open image: the stream ended.
    pub fn finish(&mut self) {
        while let Some((key, _)) = self.oldest() {
            self.close(&key, Closed::EndOfStream);
        }
    }

    /// The next product that is ready. An image is decompressed and encoded in this call.
    pub fn next_product(&mut self) -> Option<Product> {
        loop {
            match self.ready.pop_front()? {
                Ready::File(name, kind, data, reason) => {
                    self.counters.files_as_received += 1;
                    return Some(as_received(name, kind, data, reason));
                }
                Ready::Image(key, image, reason) => {
                    if let Some(product) = self.image(&key, &image, reason) {
                        if product.complete {
                            self.counters.images_complete += 1;
                        } else {
                            self.counters.images_incomplete += 1;
                        }
                        return Some(product);
                    }
                    // It does not fit a product: its segments do.
                    for (name, data) in image.segments.into_iter().flatten().rev() {
                        let why = Reason::TooLarge("the encoded image is larger than a product");
                        self.ready
                            .push_front(Ready::File(name, SEGMENT_FILE, data, Some(why)));
                    }
                }
            }
        }
    }

    /// The image with the segments it has; what is missing is 0.
    fn image(&self, key: &str, image: &OpenImage, closed: Closed) -> Option<Product> {
        let g: Geometry = image.headers.geometry;
        let octets = g.segment_octets();
        let mut samples = vec![0; octets * image.segments.len()];
        let mut arrived = vec![false; image.segments.len()];
        for ((place, segment), arrived) in samples
            .chunks_mut(octets)
            .zip(&image.segments)
            .zip(&mut arrived)
        {
            // Checked when it arrived.
            if let Some((_, data)) = segment
                && let Ok((headers, file)) = open_segment(data)
            {
                place.copy_from_slice(&file[headers.samples_at..]);
                *arrived = true;
            }
        }
        let lines = g.lines * image.segments.len();
        let bits = if g.sample_octets == 1 { 8 } else { COUNT_BITS };
        let limit = self.config.max_image_octets;
        let data = png::encode_gray(&samples, g.columns, lines, bits, limit).ok()?;
        drop(samples);

        let kind = match image.form {
            Form::Hrit => HRIT_IMAGE,
            Form::Lrit => LRIT_IMAGE,
        };
        let name = format!("{key}.png");
        let complete = arrived.iter().all(|a| *a);
        let (status, why) = if complete {
            ("complete", None)
        } else {
            ("incomplete", Some("segments missing; filled"))
        };
        let mut record = head(&name, kind, data.len(), status, why);
        origin(&mut record, image.band, image.form, image.observation);
        let received = arrived.iter().filter(|a| **a).count();
        let _ = write!(
            record,
            "image.format=png\nimage.columns={}\nimage.lines={lines}\nimage.bits_per_pixel={}\n\
             image.png_bit_depth={}\nimage.fill_value=0\nimage.closed={}\nimage.segments={}\n\
             image.segments_received={received}\n",
            g.columns,
            g.sample_octets * 8,
            g.sample_octets * 8,
            closed.name(),
            g.segments
        );
        if !complete {
            missing(&mut record, &arrived, g.lines);
        }
        let sources: Vec<&str> = image
            .segments
            .iter()
            .flatten()
            .map(|(n, _)| n.as_str())
            .collect();
        field(&mut record, "image.sources", sources.join(",").as_bytes());
        let h = &image.headers;
        field(
            &mut record,
            "lrit.navigation.projection",
            h.projection.as_bytes(),
        );
        // The offsets are those of the whole image in every segment [HC-FILE-05].
        let [cfac, lfac, coff, loff] = h.navigation;
        let _ = write!(
            record,
            "lrit.navigation.column_scaling={cfac}\nlrit.navigation.line_scaling={lfac}\n\
             lrit.navigation.column_offset={coff}\nlrit.navigation.line_offset={loff}\n\
             lrit.segment.start_column=0\nlrit.segment.start_line=0\n"
        );
        if (1..=MAX_DATA_FUNCTION).contains(&h.data_function.len()) {
            field(&mut record, "lrit.data_function", &h.data_function);
        }
        Some(Product {
            name,
            kind,
            data,
            complete,
            record,
        })
    }
}

/// The segments (from 1) and lines (from 0) that did not arrive.
fn missing(record: &mut String, arrived: &[bool], lines: usize) {
    let mut segments = Vec::new();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for (index, _) in arrived.iter().enumerate().filter(|(_, a)| !**a) {
        segments.push((index + 1).to_string());
        let (first, last) = (index * lines, (index + 1) * lines - 1);
        match ranges.last_mut() {
            Some(range) if range.1 + 1 == first => range.1 = last,
            _ => ranges.push((first, last)),
        }
    }
    let ranges: Vec<String> = ranges.iter().map(|(a, b)| format!("{a}-{b}")).collect();
    let _ = write!(
        record,
        "image.missing_segments={}\nimage.missing_lines={}\nimage.missing_line_count={}\n",
        segments.join(","),
        ranges.join(","),
        segments.len() * lines
    );
}

fn as_received(name: String, kind: &'static str, data: Vec<u8>, reason: Option<Reason>) -> Product {
    let (status, why) = match reason {
        None => ("complete", None),
        Some(Reason::TooLarge(why)) => ("complete", Some(why)),
        Some(Reason::Unusable(why)) => ("not-extracted", Some(why)),
    };
    let mut record = head(&name, kind, data.len(), status, why);
    record.push_str("himawaricast.contents=as received, not decoded\n");
    if let Some(n) = SegmentName::parse(&name) {
        origin(&mut record, n.band, n.form, n.observation);
        let _ = writeln!(record, "himawaricast.segment={}", n.number);
    }
    Product {
        name,
        kind,
        data,
        complete: status == "complete",
        record,
    }
}
