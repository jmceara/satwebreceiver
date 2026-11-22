// SPDX-License-Identifier: GPL-3.0-or-later

//! Import of lookup tables, colour maps and gradients (task 103). A table arrives as a file chosen
//! by the operator, so it is untrusted input: its size, its format and every value are validated,
//! and what comes out is always the canonical **text** of its kind
//! ([`swr_image_proc::format`]), which is what a chain carries and what the library stores. Three
//! formats are read:
//!
//! * the text formats of the three kinds (`stop`/`strip` lines for a gradient, `#rrggbb` colours for
//!   a colour map, numbers for a lookup table);
//! * the `[handler.gradient.NAME]` blocks of a Goestools configuration (TOML), one gradient per
//!   block;
//! * a **PNG strip**, one pixel wide or high (2 to [`MAX_STRIP`] pixels), 8-bit grayscale, 16-bit
//!   grayscale, RGB or RGBA, not interlaced: a grayscale strip is a lookup table, a colour strip a
//!   colour map, and with its first and last value (and its unit) a gradient.
//!
//! Nothing here touches the disk: storing is the business of the caller.

use std::fmt::Write as _;

use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;
use swr_image_proc::catalog::Kind;
use swr_image_proc::format::{ColorList, Gradient, LutTable, MAX_TEXT_BYTES, TableError};

use crate::thumbnail::{self, ThumbnailError};

/// Largest file that is read, in octets.
pub const MAX_BYTES: usize = 64 * 1024;
/// Most pixels of a PNG strip.
pub const MAX_STRIP: usize = 512;

/// The format of an imported file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// The text format of the kind.
    Text,
    /// Goestools `[handler.gradient.NAME]` blocks (gradients only).
    Goestools,
    /// A PNG strip.
    PngStrip,
}

impl Format {
    /// The format named `name` (`text`, `goestools`, `png-strip`).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "text" => Some(Self::Text),
            "goestools" => Some(Self::Goestools),
            "png-strip" => Some(Self::PngStrip),
            _ => None,
        }
    }

    /// The name of the format.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Goestools => "goestools",
            Self::PngStrip => "png-strip",
        }
    }
}

/// What to import.
#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    /// The kind of table the file holds.
    pub kind: Kind,
    /// The format of the file.
    pub format: Format,
    /// The file.
    pub bytes: &'a [u8],
    /// The unit of a gradient the file does not give (a Goestools block, a PNG strip).
    pub unit: &'a str,
    /// The values of the first and the last pixel of a PNG strip gradient, in thousandths of the
    /// unit.
    pub range: Option<(i64, i64)>,
}

/// A table that was read, in canonical form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    /// The kind.
    pub kind: Kind,
    /// A name the file gave (a Goestools block), lowercase.
    pub name: Option<String>,
    /// The unit of a gradient.
    pub unit: String,
    /// The table as text, ready for the `custom` parameter of its operation.
    pub definition: String,
    /// How many entries or stops it has.
    pub entries: usize,
    /// The first and last value of a gradient, in thousandths of the unit.
    pub range: Option<(i64, i64)>,
    /// Whether a gradient has transparent stops.
    pub transparent: bool,
}

/// Why a file was not imported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportError {
    /// The file or the table is over the limits.
    TooLarge,
    /// The file cannot be read as the format says: the reason.
    Malformed(&'static str),
    /// The combination of kind and format is not offered, or the PNG is not one of the kinds read.
    Unsupported(&'static str),
    /// A gradient from a PNG strip needs the values of its first and last pixel.
    MissingRange,
}

impl ImportError {
    /// A stable reason, in English.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::TooLarge => "the file is over the limits",
            Self::Malformed(reason) | Self::Unsupported(reason) => reason,
            Self::MissingRange => {
                "a gradient from a PNG strip needs the values of its first and last pixel"
            }
        }
    }
}

impl From<TableError> for ImportError {
    fn from(error: TableError) -> Self {
        match error {
            TableError::TooLarge => Self::TooLarge,
            other => Self::Malformed(other.reason()),
        }
    }
}

/// Reads the file of `request` into one table, or several for a Goestools file with more than one
/// gradient.
///
/// # Errors
///
/// [`ImportError`].
pub fn import(request: &Request<'_>) -> Result<Vec<Table>, ImportError> {
    if request.bytes.len() > MAX_BYTES {
        return Err(ImportError::TooLarge);
    }
    match (request.format, request.kind) {
        (Format::Text, kind) => {
            let text = std::str::from_utf8(request.bytes)
                .map_err(|_| ImportError::Malformed("the file is not UTF-8 text"))?;
            Ok(vec![from_text(kind, text, request.unit)?])
        }
        (Format::Goestools, Kind::Gradient) => {
            let text = std::str::from_utf8(request.bytes)
                .map_err(|_| ImportError::Malformed("the file is not UTF-8 text"))?;
            Gradient::from_goestools(text, request.unit)?
                .into_iter()
                .map(|(name, gradient)| {
                    let mut table = gradient_table(&gradient, gradient.to_text())?;
                    table.name = Some(name);
                    Ok(table)
                })
                .collect()
        }
        (Format::Goestools, _) => Err(ImportError::Unsupported(
            "a Goestools configuration holds gradients only",
        )),
        (Format::PngStrip, kind) => Ok(vec![from_strip(request, kind)?]),
    }
}

fn checked(definition: String) -> Result<String, ImportError> {
    if definition.len() > MAX_TEXT_BYTES {
        return Err(ImportError::TooLarge);
    }
    Ok(definition)
}

fn gradient_table(gradient: &Gradient, definition: String) -> Result<Table, ImportError> {
    let definition = checked(definition)?;
    Ok(Table {
        kind: Kind::Gradient,
        name: None,
        unit: gradient.unit().to_owned(),
        definition,
        entries: gradient.stops().len(),
        range: gradient
            .stops()
            .first()
            .zip(gradient.stops().last())
            .map(|(a, b)| (a.0, b.0)),
        transparent: gradient.has_alpha(),
    })
}

fn from_text(kind: Kind, text: &str, unit: &str) -> Result<Table, ImportError> {
    match kind {
        Kind::Gradient => {
            // The unit of the request fills in a file that names none.
            let mut gradient = Gradient::parse(text)?;
            if gradient.unit().is_empty() && !unit.is_empty() {
                gradient =
                    Gradient::new(unit, gradient.interpolation(), gradient.stops().to_vec())?;
            }
            gradient_table(&gradient, gradient.to_text())
        }
        Kind::ColorMap => {
            let list = ColorList::parse(text)?;
            Ok(Table {
                kind,
                name: None,
                unit: String::new(),
                definition: checked(list.to_text())?,
                entries: list.colors().len(),
                range: None,
                transparent: false,
            })
        }
        Kind::Lut => {
            let table = LutTable::parse(text)?;
            Ok(Table {
                kind,
                name: None,
                unit: String::new(),
                definition: checked(table.to_text())?,
                entries: table.entries().len(),
                range: None,
                transparent: false,
            })
        }
    }
}

/// The pixels of a PNG strip.
struct Strip {
    /// 0 grayscale, 2 RGB, 6 RGBA.
    colour: u8,
    /// Bits of a grayscale sample.
    depth: u8,
    pixels: Vec<[u16; 4]>,
}

fn from_strip(request: &Request<'_>, kind: Kind) -> Result<Table, ImportError> {
    let strip = decode_strip(request.bytes)?;
    let entries = strip.pixels.len();
    match kind {
        Kind::Lut => {
            if strip.colour != 0 {
                return Err(ImportError::Unsupported(
                    "a lookup table needs a grayscale strip",
                ));
            }
            let scale = if strip.depth == 8 { 257 } else { 1 };
            let table = LutTable::new(strip.pixels.iter().map(|p| p[0] * scale).collect())?;
            Ok(Table {
                kind,
                name: None,
                unit: String::new(),
                definition: checked(table.to_text())?,
                entries,
                range: None,
                transparent: false,
            })
        }
        Kind::ColorMap | Kind::Gradient => {
            if strip.colour == 0 {
                return Err(ImportError::Unsupported(
                    "a colour map or a gradient needs a colour strip",
                ));
            }
            let hex = |pixel: &[u16; 4], with_alpha: bool| {
                if with_alpha && pixel[3] != 255 {
                    format!(
                        "#{:02x}{:02x}{:02x}{:02x}",
                        pixel[0], pixel[1], pixel[2], pixel[3]
                    )
                } else {
                    format!("#{:02x}{:02x}{:02x}", pixel[0], pixel[1], pixel[2])
                }
            };
            if kind == Kind::ColorMap {
                let list = ColorList::new(
                    strip
                        .pixels
                        .iter()
                        .map(|p| [to_byte(p[0]), to_byte(p[1]), to_byte(p[2])])
                        .collect(),
                )?;
                return Ok(Table {
                    kind,
                    name: None,
                    unit: String::new(),
                    definition: checked(list.to_text())?,
                    entries,
                    range: None,
                    transparent: false,
                });
            }
            let (first, last) = request.range.ok_or(ImportError::MissingRange)?;
            let unit = request.unit.trim();
            let mut text = String::new();
            if !unit.is_empty() {
                let _ = writeln!(text, "unit {unit}");
            }
            let _ = write!(text, "strip {} {}", milli_text(first), milli_text(last));
            for pixel in &strip.pixels {
                text.push(' ');
                text.push_str(&hex(pixel, strip.colour == 6));
            }
            text.push('\n');
            // Read back through the format, so what is stored is what an operation will read.
            let gradient = Gradient::parse(&checked(text.clone())?)?;
            gradient_table(&gradient, text)
        }
    }
}

fn to_byte(value: u16) -> u8 {
    u8::try_from(value).unwrap_or(u8::MAX)
}

fn milli_text(value: i64) -> String {
    let sign = if value < 0 { "-" } else { "" };
    let magnitude = value.unsigned_abs();
    let (whole, frac) = (magnitude / 1000, magnitude % 1000);
    if frac == 0 {
        format!("{sign}{whole}")
    } else {
        format!(
            "{sign}{whole}.{}",
            format!("{frac:03}").trim_end_matches('0')
        )
    }
}

/// Reads a PNG strip: 1 x N or N x 1, N from 2 to [`MAX_STRIP`].
fn decode_strip(file: &[u8]) -> Result<Strip, ImportError> {
    const BAD: ImportError = ImportError::Malformed("the PNG cannot be read");
    let parts = thumbnail::chunks(file).map_err(|_: ThumbnailError| BAD)?;
    let ihdr = parts
        .iter()
        .find(|(kind, _)| kind == b"IHDR")
        .map(|(_, data)| *data)
        .filter(|data| data.len() == 13)
        .ok_or(BAD)?;
    let width = u32::from_be_bytes([ihdr[0], ihdr[1], ihdr[2], ihdr[3]]) as usize;
    let height = u32::from_be_bytes([ihdr[4], ihdr[5], ihdr[6], ihdr[7]]) as usize;
    let (depth, colour, compression, filter, interlace) =
        (ihdr[8], ihdr[9], ihdr[10], ihdr[11], ihdr[12]);
    if compression != 0 || filter != 0 {
        return Err(BAD);
    }
    if interlace != 0 {
        return Err(ImportError::Unsupported("an interlaced PNG is not read"));
    }
    let (channels, bytes_per_sample) = match (colour, depth) {
        (0, 8) => (1, 1),
        (0, 16) => (1, 2),
        (2, 8) => (3, 1),
        (6, 8) => (4, 1),
        _ => {
            return Err(ImportError::Unsupported(
                "the PNG must be 8-bit grayscale, 16-bit grayscale, RGB or RGBA",
            ));
        }
    };
    let n = match (width, height) {
        (1, n) | (n, 1) if (2..=MAX_STRIP).contains(&n) => n,
        _ => {
            return Err(ImportError::Unsupported(
                "the PNG must be a strip one pixel wide or high, 2 to 512 pixels long",
            ));
        }
    };
    let bpp = channels * bytes_per_sample;
    let row_bytes = width * bpp;
    let raw_len = height * (row_bytes + 1);
    let compressed: Vec<u8> = parts
        .iter()
        .filter(|(kind, _)| kind == b"IDAT")
        .flat_map(|(_, data)| data.iter().copied())
        .collect();
    let mut raw = decompress_to_vec_zlib_with_limit(&compressed, raw_len).map_err(|_| BAD)?;
    if raw.len() != raw_len {
        return Err(BAD);
    }
    let mut rows: Vec<Vec<u8>> = Vec::with_capacity(height);
    let mut previous = vec![0_u8; row_bytes];
    for line in raw.chunks_exact_mut(row_bytes + 1) {
        let (filter, row) = line.split_first_mut().ok_or(BAD)?;
        thumbnail::unfilter(*filter, row, &previous, bpp).map_err(|_| BAD)?;
        previous.copy_from_slice(row);
        rows.push(row.to_vec());
    }
    let mut pixels = Vec::with_capacity(n);
    for k in 0..n {
        let (row, x) = if height == 1 { (0, k) } else { (k, 0) };
        let at = x * bpp;
        let cell = &rows[row][at..at + bpp];
        let sample = |i: usize| {
            if bytes_per_sample == 2 {
                u16::from_be_bytes([cell[i * 2], cell[i * 2 + 1]])
            } else {
                u16::from(cell[i])
            }
        };
        pixels.push(match channels {
            1 => [sample(0), 0, 0, 255],
            3 => [sample(0), sample(1), sample(2), 255],
            _ => [sample(0), sample(1), sample(2), sample(3)],
        });
    }
    Ok(Strip {
        colour,
        depth,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enhance::png;
    use swr_image_proc::Image;

    fn request(kind: Kind, format: Format, bytes: &[u8]) -> Request<'_> {
        Request {
            kind,
            format,
            bytes,
            unit: "K",
            range: Some((163_000, 330_000)),
        }
    }

    fn colour_strip(width: u32, height: u32, channels: u8, f: impl Fn(u32) -> [u16; 4]) -> Vec<u8> {
        let n = width * height;
        let samples: Vec<u16> = (0..n)
            .flat_map(|k| f(k).into_iter().take(usize::from(channels)))
            .collect();
        png::encode(
            &Image::new_color(width, height, channels, samples).unwrap(),
            None,
        )
    }

    #[test]
    fn a_gradient_from_text_is_stored_in_canonical_form_with_the_unit_of_the_request() {
        let table = import(&request(
            Kind::Gradient,
            Format::Text,
            b"stop 333 #000000\nstop 178 #ffffff\n",
        ))
        .unwrap()
        .remove(0);
        assert_eq!(table.unit, "K");
        assert_eq!(table.range, Some((178_000, 333_000)));
        assert_eq!(table.entries, 2);
        assert_eq!(
            Gradient::parse(&table.definition).unwrap().unit(),
            "K",
            "{}",
            table.definition
        );
    }

    #[test]
    fn a_goestools_file_gives_one_gradient_per_block() {
        let conf = b"[handler.gradient.ch13]\npoints = [ { units = 333, color = \"#000000\" }, { units = 178, color = \"#ffffff\" } ]\n[handler.gradient.ch07]\npoints = [ { units = 400, color = \"#000000\" }, { units = 190, color = \"#ffffff\" } ]\n";
        let tables = import(&request(Kind::Gradient, Format::Goestools, conf)).unwrap();
        let names: Vec<_> = tables.iter().map(|t| t.name.clone().unwrap()).collect();
        assert_eq!(names, ["ch13", "ch07"]);
        assert!(tables.iter().all(|t| t.unit == "K"));
        assert_eq!(
            import(&request(Kind::Lut, Format::Goestools, conf)),
            Err(ImportError::Unsupported(
                "a Goestools configuration holds gradients only"
            ))
        );
    }

    #[test]
    fn a_grayscale_strip_is_a_lookup_table_in_either_direction() {
        for (w, h) in [(4, 1), (1, 4)] {
            let image = Image::new(w, h, 8, vec![255, 170, 85, 0]).unwrap();
            let bytes = png::encode(&image, None);
            let table = import(&request(Kind::Lut, Format::PngStrip, &bytes))
                .unwrap()
                .remove(0);
            assert_eq!(table.entries, 4);
            assert_eq!(
                LutTable::parse(&table.definition).unwrap().entries(),
                [65_535, 43_690, 21_845, 0],
                "{w}x{h}"
            );
        }
        let sixteen = png::encode(
            &Image::new(3, 1, 16, vec![0, 40_000, 65_535]).unwrap(),
            None,
        );
        let table = import(&request(Kind::Lut, Format::PngStrip, &sixteen))
            .unwrap()
            .remove(0);
        assert_eq!(
            LutTable::parse(&table.definition).unwrap().entries(),
            [0, 40_000, 65_535]
        );
    }

    #[test]
    fn a_colour_strip_is_a_colour_map_or_a_gradient_with_its_range() {
        let bytes = colour_strip(1, 3, 3, |k| match k {
            0 => [255, 0, 0, 255],
            1 => [0, 255, 0, 255],
            _ => [0, 0, 255, 255],
        });
        let map = import(&request(Kind::ColorMap, Format::PngStrip, &bytes))
            .unwrap()
            .remove(0);
        assert_eq!(
            ColorList::parse(&map.definition).unwrap().colors(),
            [[255, 0, 0], [0, 255, 0], [0, 0, 255]]
        );
        let gradient = import(&request(Kind::Gradient, Format::PngStrip, &bytes))
            .unwrap()
            .remove(0);
        assert_eq!(gradient.range, Some((163_000, 330_000)));
        let parsed = Gradient::parse(&gradient.definition).unwrap();
        assert_eq!(parsed.unit(), "K");
        assert_eq!(parsed.stops()[1], (246_500, [0, 255, 0, 255]));
        let without = Request {
            range: None,
            ..request(Kind::Gradient, Format::PngStrip, &bytes)
        };
        assert_eq!(import(&without), Err(ImportError::MissingRange));
    }

    #[test]
    fn an_rgba_strip_keeps_its_alpha_in_a_gradient() {
        let bytes = colour_strip(2, 1, 4, |k| {
            if k == 0 {
                [255, 255, 255, 0]
            } else {
                [0, 0, 0, 255]
            }
        });
        let table = import(&request(Kind::Gradient, Format::PngStrip, &bytes))
            .unwrap()
            .remove(0);
        assert!(table.transparent);
        assert_eq!(
            Gradient::parse(&table.definition).unwrap().stops()[0].1,
            [255, 255, 255, 0]
        );
    }

    #[test]
    fn what_is_not_a_strip_is_refused() {
        let colour = colour_strip(2, 2, 3, |_| [1, 2, 3, 255]);
        assert!(matches!(
            import(&request(Kind::Lut, Format::PngStrip, &colour)),
            Err(ImportError::Unsupported(_))
        ));
        let gray = png::encode(&Image::new(3, 1, 8, vec![1, 2, 3]).unwrap(), None);
        assert!(matches!(
            import(&request(Kind::Gradient, Format::PngStrip, &gray)),
            Err(ImportError::Unsupported(_))
        ));
        assert!(matches!(
            import(&request(Kind::Lut, Format::PngStrip, b"not a png")),
            Err(ImportError::Malformed(_))
        ));
        let one = png::encode(&Image::new(1, 1, 8, vec![1]).unwrap(), None);
        assert!(matches!(
            import(&request(Kind::Lut, Format::PngStrip, &one)),
            Err(ImportError::Unsupported(_))
        ));
        let long = png::encode(&Image::new(513, 1, 8, vec![1; 513]).unwrap(), None);
        assert!(matches!(
            import(&request(Kind::Lut, Format::PngStrip, &long)),
            Err(ImportError::Unsupported(_))
        ));
        // A truncated PNG.
        let cut = &gray[..gray.len() - 20];
        assert!(import(&request(Kind::Lut, Format::PngStrip, cut)).is_err());
    }

    #[test]
    fn a_file_over_the_limits_or_not_text_is_refused() {
        let big = vec![b' '; MAX_BYTES + 1];
        assert_eq!(
            import(&request(Kind::Lut, Format::Text, &big)),
            Err(ImportError::TooLarge)
        );
        assert!(matches!(
            import(&request(Kind::Lut, Format::Text, &[0xff, 0xfe, 0x00])),
            Err(ImportError::Malformed(_))
        ));
        assert!(matches!(
            import(&request(Kind::Lut, Format::Text, b"0 1 two")),
            Err(ImportError::Malformed(_))
        ));
        // A gradient whose text does not fit in a chain is refused, not truncated.
        let many: String = (0..400)
            .map(|n| format!("stop {n}.125 #aabbcc{}", char::from(10)))
            .collect::<Vec<_>>()
            .concat();
        assert_eq!(
            import(&request(Kind::Gradient, Format::Text, many.as_bytes())),
            Err(ImportError::TooLarge)
        );
    }
}
