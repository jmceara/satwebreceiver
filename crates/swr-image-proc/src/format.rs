// SPDX-License-Identifier: GPL-3.0-or-later

//! The tables of the colour operations and the text formats they are written in (task 103): a
//! **gradient** (colour stops in the unit of a physical value, the semantics of the `goesproc` gradient
//! of Goestools), a **colour list** (the colours of a colour map, spread evenly over the input range) and a
//! **lookup table** (output values spread evenly over the input range). A table is the text parameter
//! of its operation, so a chain holds the whole table and a stored version can be reproduced without
//! any library.
//!
//! All of it arrives from outside (an imported file, a request), so every reader is bounded: the text
//! size, the number of entries, the range of the numbers. All the arithmetic is integer arithmetic
//! (values are thousandths of the unit; the hue of the HSV interpolation is the one step in `f64`, made
//! of additions, multiplications and divisions only, which give the same result on every platform).
//!
//! # Gradient text
//!
//! ```text
//! # a comment
//! unit K
//! interpolation rgb          # or hsv; rgb when omitted
//! stop 333 #000000           # a stop: the value, then #rrggbb or #rrggbbaa
//! stop 237.999 #00ffff
//! strip 163 330 #ffffff #fdfdfd #fbfbfb   # N colours spread evenly from the first to the last value
//! ```
//!
//! Between two neighbouring stops the colour is interpolated; two stops a thousandth apart make a
//! hard step; a value outside the first and the last stop takes the colour of that end.

use std::fmt::Write as _;

use crate::scale::to_milli;

/// Largest text a table can have, in octets: the limit of a text parameter of a chain.
pub const MAX_TEXT_BYTES: usize = 8 * 1024;
/// Most stops of a gradient (the entries of a `strip` count).
pub const MAX_STOPS: usize = 1_024;
/// Most colours of a colour list.
pub const MAX_COLORS: usize = 1_024;
/// Most entries of a lookup table.
pub const MAX_LUT: usize = 4_096;
/// Largest absolute value of a stop, in the unit.
pub const MAX_VALUE: i64 = 1_000_000_000;
/// Most characters of a unit.
pub const MAX_UNIT_CHARS: usize = 16;

/// Why a table was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableError {
    /// More text, entries or characters than the limits.
    TooLarge,
    /// A line, number or colour that cannot be read.
    Malformed,
    /// Fewer entries than a table needs (two) or a `strip` whose end is not above its start.
    TooFew,
    /// A value outside the range that is accepted.
    Range,
}

impl TableError {
    /// A stable reason, in English.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::TooLarge => "the table is over the limits",
            Self::Malformed => "the table cannot be read",
            Self::TooFew => "the table needs at least two entries",
            Self::Range => "a value of the table is out of range",
        }
    }
}

/// How the colour between two stops is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interpolation {
    /// Linear in red, green and blue.
    Rgb,
    /// Linear in saturation and value, along the shorter arc of the hue.
    Hsv,
}

/// A colour: red, green, blue and alpha (255 opaque).
pub type Rgba = [u8; 4];

/// A gradient: colour stops in thousandths of a unit, ascending.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gradient {
    unit: String,
    interpolation: Interpolation,
    stops: Vec<(i64, Rgba)>,
}

impl Gradient {
    /// A gradient from stops in any order (ascending after this; stops of the same value keep their
    /// order).
    ///
    /// # Errors
    ///
    /// [`TableError`]: fewer than two stops, more than [`MAX_STOPS`], a value over [`MAX_VALUE`] or a
    /// unit that is not short printable text.
    pub fn new(
        unit: &str,
        interpolation: Interpolation,
        mut stops: Vec<(i64, Rgba)>,
    ) -> Result<Self, TableError> {
        if stops.len() < 2 {
            return Err(TableError::TooFew);
        }
        if stops.len() > MAX_STOPS {
            return Err(TableError::TooLarge);
        }
        if stops.iter().any(|(value, _)| value.abs() > MAX_VALUE) {
            return Err(TableError::Range);
        }
        if unit.chars().count() > MAX_UNIT_CHARS || !unit.bytes().all(|b| (0x20..0x7f).contains(&b))
        {
            return Err(TableError::Malformed);
        }
        stops.sort_by_key(|(value, _)| *value);
        Ok(Self {
            unit: unit.trim().to_owned(),
            interpolation,
            stops,
        })
    }

    /// The unit the stops are in.
    #[must_use]
    pub fn unit(&self) -> &str {
        &self.unit
    }

    /// The stops, ascending, in thousandths of the unit.
    #[must_use]
    pub fn stops(&self) -> &[(i64, Rgba)] {
        &self.stops
    }

    /// How the colour between stops is made.
    #[must_use]
    pub fn interpolation(&self) -> Interpolation {
        self.interpolation
    }

    /// Whether any stop is not opaque.
    #[must_use]
    pub fn has_alpha(&self) -> bool {
        self.stops.iter().any(|(_, c)| c[3] != 255)
    }

    /// The colour at `value` (thousandths of the unit).
    #[must_use]
    pub fn color_at(&self, value: i64) -> Rgba {
        let after = self.stops.partition_point(|(v, _)| *v <= value);
        if after == 0 {
            return self.stops[0].1;
        }
        if after == self.stops.len() {
            return self.stops[after - 1].1;
        }
        let (v0, c0) = self.stops[after - 1];
        let (v1, c1) = self.stops[after];
        // v0 <= value < v1, so the span is positive.
        let (num, den) = (value - v0, v1 - v0);
        match self.interpolation {
            Interpolation::Rgb => mix_rgb(c0, c1, num, den),
            Interpolation::Hsv => mix_hsv(c0, c1, num, den),
        }
    }

    /// The gradient as text, the canonical form of the format (stops ascending, one per line).
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        if !self.unit.is_empty() {
            text.push_str("unit ");
            text.push_str(&self.unit);
            text.push('\n');
        }
        if self.interpolation == Interpolation::Hsv {
            text.push_str("interpolation hsv\n");
        }
        for (value, c) in &self.stops {
            let _ = writeln!(text, "stop {} {}", milli_text(*value), hex(*c));
        }
        text
    }

    /// Reads the text format.
    ///
    /// # Errors
    ///
    /// [`TableError`].
    pub fn parse(text: &str) -> Result<Self, TableError> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(TableError::TooLarge);
        }
        let mut unit = String::new();
        let mut interpolation = Interpolation::Rgb;
        let mut stops: Vec<(i64, Rgba)> = Vec::new();
        for raw in text.lines() {
            let line = strip_comment(raw);
            let mut words = line.split_whitespace();
            let Some(keyword) = words.next() else {
                continue;
            };
            match keyword {
                "unit" => {
                    unit = words.collect::<Vec<_>>().join(" ");
                }
                "interpolation" => {
                    interpolation = match (words.next(), words.next()) {
                        (Some("rgb"), None) => Interpolation::Rgb,
                        (Some("hsv"), None) => Interpolation::Hsv,
                        _ => return Err(TableError::Malformed),
                    };
                }
                "stop" => {
                    let (Some(value), Some(color), None) =
                        (words.next(), words.next(), words.next())
                    else {
                        return Err(TableError::Malformed);
                    };
                    stops.push((parse_value(value)?, parse_color(color)?));
                }
                "strip" => {
                    let (Some(first), Some(last)) = (words.next(), words.next()) else {
                        return Err(TableError::Malformed);
                    };
                    let (first, last) = (parse_value(first)?, parse_value(last)?);
                    let colors: Vec<Rgba> = words.map(parse_color).collect::<Result<_, _>>()?;
                    if colors.len() < 2 || last <= first {
                        return Err(TableError::TooFew);
                    }
                    if colors.len() > MAX_STOPS {
                        return Err(TableError::TooLarge);
                    }
                    let intervals = i128::try_from(colors.len() - 1).unwrap_or(1);
                    for (i, color) in colors.into_iter().enumerate() {
                        let at = i128::try_from(i).unwrap_or(0);
                        let span = i128::from(last - first);
                        let value = i128::from(first) + (span * at + intervals / 2) / intervals;
                        stops.push((i64::try_from(value).map_err(|_| TableError::Range)?, color));
                    }
                }
                _ => return Err(TableError::Malformed),
            }
            if stops.len() > MAX_STOPS {
                return Err(TableError::TooLarge);
            }
        }
        Self::new(&unit, interpolation, stops)
    }

    /// Reads the `[handler.gradient.NAME]` blocks of a Goestools configuration (TOML): each gives a
    /// gradient named in lowercase, whose stops are `{ units = <value>, color = "#rrggbb" }`. The
    /// text before the first block and every other table are ignored. Goestools gradients carry no
    /// unit in the file: `unit` is the one the caller says (the infrared channels are in K).
    ///
    /// # Errors
    ///
    /// [`TableError`]: a block that cannot be read, one with fewer than two points, more than 32
    /// blocks, or no block at all (`TooFew`).
    pub fn from_goestools(text: &str, unit: &str) -> Result<Vec<(String, Self)>, TableError> {
        const MAX_BLOCKS: usize = 32;
        let mut found: Vec<(String, Self)> = Vec::new();
        let mut current: Option<(String, String)> = None;
        let mut finish = |current: &mut Option<(String, String)>| -> Result<(), TableError> {
            if let Some((name, body)) = current.take() {
                if found.len() >= MAX_BLOCKS {
                    return Err(TableError::TooLarge);
                }
                found.push((name, goestools_block(&body, unit)?));
            }
            Ok(())
        };
        for raw in text.lines() {
            let line = raw.trim();
            if line.starts_with('[') && !line.starts_with("[[") && !line.contains('{') {
                finish(&mut current)?;
                let header = line.trim_matches(|c| c == '[' || c == ']').trim();
                if let Some(name) = header.strip_prefix("handler.gradient.") {
                    let name = name.trim().trim_matches('"').to_ascii_lowercase();
                    if name.is_empty()
                        || name.len() > 64
                        || !name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                    {
                        return Err(TableError::Malformed);
                    }
                    current = Some((name, String::new()));
                }
            } else if line.starts_with("[[") {
                finish(&mut current)?;
            } else if let Some((_, body)) = &mut current
                && !line.starts_with('#')
            {
                body.push_str(line);
                body.push('\n');
            }
        }
        finish(&mut current)?;
        if found.is_empty() {
            return Err(TableError::TooFew);
        }
        Ok(found)
    }
}

/// The points of one Goestools gradient block.
fn goestools_block(body: &str, unit: &str) -> Result<Gradient, TableError> {
    let mut stops = Vec::new();
    let mut rest = body;
    while let Some(open) = rest.find('{') {
        let close = rest[open..].find('}').ok_or(TableError::Malformed)? + open;
        let item = &rest[open + 1..close];
        let mut value = None;
        let mut color = None;
        for part in item.split(',') {
            let (key, text) = part.split_once('=').ok_or(TableError::Malformed)?;
            let text = text.trim().trim_matches('"');
            match key.trim() {
                "units" => value = Some(parse_value(text)?),
                "color" => color = Some(parse_color(text)?),
                _ => return Err(TableError::Malformed),
            }
        }
        stops.push((
            value.ok_or(TableError::Malformed)?,
            color.ok_or(TableError::Malformed)?,
        ));
        if stops.len() > MAX_STOPS {
            return Err(TableError::TooLarge);
        }
        rest = &rest[close + 1..];
    }
    Gradient::new(unit, Interpolation::Rgb, stops)
}

/// A list of colours spread evenly over the input range of a colour map.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColorList {
    colors: Vec<[u8; 3]>,
}

impl ColorList {
    /// A list of two to [`MAX_COLORS`] colours.
    ///
    /// # Errors
    ///
    /// [`TableError`].
    pub fn new(colors: Vec<[u8; 3]>) -> Result<Self, TableError> {
        if colors.len() < 2 {
            return Err(TableError::TooFew);
        }
        if colors.len() > MAX_COLORS {
            return Err(TableError::TooLarge);
        }
        Ok(Self { colors })
    }

    /// The colours.
    #[must_use]
    pub fn colors(&self) -> &[[u8; 3]] {
        &self.colors
    }

    /// The colour for a sample `value` of an input whose largest value is `max` (`max > 0`): the
    /// list resampled linearly over `0..=max`.
    #[must_use]
    pub fn color_for(&self, value: u32, max: u32) -> [u8; 3] {
        let last = self.colors.len() - 1;
        let (index, remainder, span) = position(value, max, last);
        if index >= last {
            return self.colors[last];
        }
        let (c0, c1) = (self.colors[index], self.colors[index + 1]);
        let mix = |a: u8, b: u8| lerp(i64::from(a), i64::from(b), remainder, span);
        [mix(c0[0], c1[0]), mix(c0[1], c1[1]), mix(c0[2], c1[2])]
    }

    /// The list as text: one `#rrggbb` per entry, eight to a line.
    #[must_use]
    pub fn to_text(&self) -> String {
        self.colors
            .chunks(8)
            .map(|line| {
                line.iter()
                    .map(|c| hex([c[0], c[1], c[2], 255])[..7].to_owned())
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
    }

    /// Reads colours (`#rrggbb`, separated by blanks, commas or line feeds; `#` comments from the
    /// start of a line).
    ///
    /// # Errors
    ///
    /// [`TableError`].
    pub fn parse(text: &str) -> Result<Self, TableError> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(TableError::TooLarge);
        }
        let mut colors = Vec::new();
        for line in text.lines() {
            if line.trim_start().starts_with("# ") || line.trim() == "#" {
                continue;
            }
            for word in line.split(|c: char| c.is_whitespace() || c == ',') {
                if word.is_empty() {
                    continue;
                }
                let color = parse_color(word)?;
                colors.push([color[0], color[1], color[2]]);
                if colors.len() > MAX_COLORS {
                    return Err(TableError::TooLarge);
                }
            }
        }
        Self::new(colors)
    }
}

/// A one-dimensional lookup table: output values (0 to 65 535, the fraction of the output range
/// times 65 535) spread evenly over the input range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LutTable {
    entries: Vec<u16>,
}

impl LutTable {
    /// A table of two to [`MAX_LUT`] entries.
    ///
    /// # Errors
    ///
    /// [`TableError`].
    pub fn new(entries: Vec<u16>) -> Result<Self, TableError> {
        if entries.len() < 2 {
            return Err(TableError::TooFew);
        }
        if entries.len() > MAX_LUT {
            return Err(TableError::TooLarge);
        }
        Ok(Self { entries })
    }

    /// The entries.
    #[must_use]
    pub fn entries(&self) -> &[u16] {
        &self.entries
    }

    /// The output for a sample `value` of an input whose largest value is `max`, as a count of an
    /// output whose largest value is `out_max`: the table resampled linearly over `0..=max`, then
    /// scaled to `out_max` and rounded to the nearest.
    #[must_use]
    pub fn output_for(&self, value: u32, max: u32, out_max: u32) -> u32 {
        let last = self.entries.len() - 1;
        let (index, remainder, span) = position(value, max, last);
        let at = if index >= last {
            i64::from(self.entries[last])
        } else {
            lerp::<i64>(
                i64::from(self.entries[index]),
                i64::from(self.entries[index + 1]),
                remainder,
                span,
            )
        };
        let scaled = (u64::try_from(at).unwrap_or(0) * u64::from(out_max) + 32_767) / 65_535;
        u32::try_from(scaled).unwrap_or(out_max).min(out_max)
    }

    /// The table as text: numbers separated by blanks, sixteen to a line.
    #[must_use]
    pub fn to_text(&self) -> String {
        self.entries
            .chunks(16)
            .map(|line| {
                line.iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
    }

    /// Reads numbers (0 to 65 535) separated by blanks, commas or line feeds; `#` starts a comment
    /// that runs to the end of the line.
    ///
    /// # Errors
    ///
    /// [`TableError`].
    pub fn parse(text: &str) -> Result<Self, TableError> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(TableError::TooLarge);
        }
        let mut entries = Vec::new();
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("");
            for word in line.split(|c: char| c.is_whitespace() || c == ',') {
                if word.is_empty() {
                    continue;
                }
                entries.push(word.parse::<u16>().map_err(|_| TableError::Malformed)?);
                if entries.len() > MAX_LUT {
                    return Err(TableError::TooLarge);
                }
            }
        }
        Self::new(entries)
    }
}

/// Where `value` of `0..=max` falls on a table of `last + 1` entries: the index of the entry
/// before it, the offset past that entry and the span of an entry, both in units of `1 / max`.
fn position(value: u32, max: u32, last: usize) -> (usize, i64, i64) {
    let max = u64::from(max.max(1));
    let scaled = u64::from(value.min(u32::try_from(max).unwrap_or(u32::MAX))) * last as u64;
    let index = usize::try_from(scaled / max).unwrap_or(last);
    let remainder = i64::try_from(scaled % max).unwrap_or(0);
    (index, remainder, i64::try_from(max).unwrap_or(1))
}

/// `a + (b - a) * num / den` rounded to the nearest, for `0 <= num < den`; the result is a value
/// between `a` and `b`.
fn lerp<T: TryFrom<i64> + Default>(a: i64, b: i64, num: i64, den: i64) -> T {
    let numerator = i128::from(a) * i128::from(den - num) + i128::from(b) * i128::from(num);
    let value = (numerator + i128::from(den) / 2) / i128::from(den);
    T::try_from(i64::try_from(value).unwrap_or(0)).unwrap_or_default()
}

fn mix_rgb(c0: Rgba, c1: Rgba, num: i64, den: i64) -> Rgba {
    let mut out = [0_u8; 4];
    for k in 0..4 {
        out[k] = lerp(i64::from(c0[k]), i64::from(c1[k]), num, den);
    }
    out
}

/// Linear in saturation and value, along the shorter arc of the hue; alpha linear.
#[allow(clippy::many_single_char_names)]
fn mix_hsv(c0: Rgba, c1: Rgba, num: i64, den: i64) -> Rgba {
    let (h0, s0, v0) = to_hsv(c0);
    let (h1, s1, v1) = to_hsv(c1);
    #[allow(clippy::cast_precision_loss)]
    let t = num as f64 / den as f64;
    let mut dh = h1 - h0;
    if dh > 180.0 {
        dh -= 360.0;
    } else if dh < -180.0 {
        dh += 360.0;
    }
    let mut h = h0 + dh * t;
    if h < 0.0 {
        h += 360.0;
    } else if h >= 360.0 {
        h -= 360.0;
    }
    let (r, g, b) = from_hsv(h, s0 + (s1 - s0) * t, v0 + (v1 - v0) * t);
    [r, g, b, lerp(i64::from(c0[3]), i64::from(c1[3]), num, den)]
}

#[allow(clippy::many_single_char_names)]
fn to_hsv(c: Rgba) -> (f64, f64, f64) {
    let (r, g, b) = (
        f64::from(c[0]) / 255.0,
        f64::from(c[1]) / 255.0,
        f64::from(c[2]) / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    let hue = if delta == 0.0 {
        0.0
    } else if r >= g && r >= b {
        60.0 * (((g - b) / delta) % 6.0)
    } else if g >= b {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let hue = if hue < 0.0 { hue + 360.0 } else { hue };
    (hue, if max == 0.0 { 0.0 } else { delta / max }, max)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
#[allow(clippy::many_single_char_names)]
fn from_hsv(h: f64, s: f64, v: f64) -> (u8, u8, u8) {
    let chroma = v * s;
    let sector = h / 60.0;
    let x = chroma * (1.0 - ((sector % 2.0) - 1.0).abs());
    let (r, g, b) = match sector as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = v - chroma;
    let byte = |c: f64| ((c + m) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
    (byte(r), byte(g), byte(b))
}

fn strip_comment(line: &str) -> &str {
    // A `#` starts a comment when it begins a word that is not a colour: `#rrggbb` is a colour.
    let mut previous_blank = true;
    for (at, c) in line.char_indices() {
        if c == '#' && previous_blank {
            let word = line[at + 1..].split_whitespace().next().unwrap_or("");
            let word = if line[at + 1..].starts_with(char::is_whitespace) {
                ""
            } else {
                word
            };
            if !(matches!(word.len(), 6 | 8) && word.bytes().all(|b| b.is_ascii_hexdigit())) {
                return &line[..at];
            }
        }
        previous_blank = c.is_whitespace();
    }
    line
}

/// A value of a stop, in thousandths of the unit: a decimal number of at most 18 characters.
fn parse_value(text: &str) -> Result<i64, TableError> {
    if text.is_empty() || text.len() > 18 {
        return Err(TableError::Malformed);
    }
    if !text
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-' | b'+'))
    {
        return Err(TableError::Malformed);
    }
    let number: f64 = text.parse().map_err(|_| TableError::Malformed)?;
    let milli = to_milli(number).ok_or(TableError::Range)?;
    if milli.abs() > MAX_VALUE * 1000 {
        return Err(TableError::Range);
    }
    Ok(milli)
}

/// `#rrggbb` or `#rrggbbaa`.
fn parse_color(text: &str) -> Result<Rgba, TableError> {
    let digits = text.strip_prefix('#').ok_or(TableError::Malformed)?;
    if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(TableError::Malformed);
    }
    let byte =
        |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).map_err(|_| TableError::Malformed);
    Ok([
        byte(0)?,
        byte(2)?,
        byte(4)?,
        if digits.len() == 8 { byte(6)? } else { 255 },
    ])
}

fn hex(c: Rgba) -> String {
    if c[3] == 255 {
        format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
    } else {
        format!("#{:02x}{:02x}{:02x}{:02x}", c[0], c[1], c[2], c[3])
    }
}

/// `value` (thousandths) as a decimal text without trailing zeros.
fn milli_text(value: i64) -> String {
    let sign = if value < 0 { "-" } else { "" };
    let magnitude = value.unsigned_abs();
    let (whole, frac) = (magnitude / 1000, magnitude % 1000);
    if frac == 0 {
        format!("{sign}{whole}")
    } else {
        let text = format!("{frac:03}");
        format!("{sign}{whole}.{}", text.trim_end_matches('0'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const IR: &str = "unit K\nstop 333 #000000\nstop 238 #b9b9b9\nstop 237.999 #00ffff\nstop 188 #000000\nstop 178 #ffffff\n";

    #[test]
    fn a_gradient_is_read_sorted_and_written_back_the_same() {
        let gradient = Gradient::parse(IR).unwrap();
        assert_eq!(gradient.unit(), "K");
        let values: Vec<i64> = gradient.stops().iter().map(|s| s.0).collect();
        assert_eq!(values, [178_000, 188_000, 237_999, 238_000, 333_000]);
        assert_eq!(Gradient::parse(&gradient.to_text()).unwrap(), gradient);
        assert!(gradient.to_text().contains("stop 237.999 #00ffff"));
    }

    #[test]
    fn colour_is_interpolated_between_stops_and_clamped_outside() {
        let gradient = Gradient::parse("stop 0 #000000\nstop 10 #ff8000\n").unwrap();
        assert_eq!(gradient.color_at(-5_000), [0, 0, 0, 255]);
        assert_eq!(gradient.color_at(5_000), [128, 64, 0, 255]);
        assert_eq!(gradient.color_at(10_000), [255, 128, 0, 255]);
        assert_eq!(gradient.color_at(99_000), [255, 128, 0, 255]);
    }

    #[test]
    fn two_stops_a_thousandth_apart_make_a_hard_step_at_238_kelvin() {
        let gradient = Gradient::parse(IR).unwrap();
        // 238.000 K is the grey of the warm side, 237.999 K the cyan of the cold side.
        assert_eq!(gradient.color_at(238_000), [0xb9, 0xb9, 0xb9, 255]);
        assert_eq!(gradient.color_at(237_999), [0x00, 0xff, 0xff, 255]);
        assert_eq!(gradient.color_at(238_001)[..3], [0xb9, 0xb9, 0xb9][..]);
        assert!(
            gradient.color_at(237_000)[1] > 240,
            "the cold side stays cyan"
        );
    }

    #[test]
    fn hsv_goes_the_short_way_round_the_hue() {
        let gradient =
            Gradient::parse("interpolation hsv\nstop 0 #ff0000\nstop 10 #0000ff\n").unwrap();
        // Red (0 degrees) to blue (240): the short arc passes through magenta (300), not green.
        let mid = gradient.color_at(5_000);
        assert!(mid[0] > 200 && mid[1] < 30 && mid[2] > 200, "{mid:?}");
        let rgb = Gradient::parse("stop 0 #ff0000\nstop 10 #0000ff\n").unwrap();
        assert_eq!(rgb.color_at(5_000), [128, 0, 128, 255]);
    }

    #[test]
    fn alpha_is_interpolated_and_hex_with_alpha_is_read() {
        let gradient = Gradient::parse("stop 0 #ffffff00\nstop 10 #ffffffff\n").unwrap();
        assert!(gradient.has_alpha());
        assert_eq!(gradient.color_at(0)[3], 0);
        assert_eq!(gradient.color_at(5_000)[3], 128);
        assert!(!Gradient::parse(IR).unwrap().has_alpha());
    }

    #[test]
    fn a_strip_spreads_its_colours_evenly_between_two_values() {
        let gradient = Gradient::parse("unit K\nstrip 100 200 #000000 #808080 #ffffff\n").unwrap();
        let values: Vec<i64> = gradient.stops().iter().map(|s| s.0).collect();
        assert_eq!(values, [100_000, 150_000, 200_000]);
        assert_eq!(
            Gradient::parse("strip 5 5 #000000 #ffffff"),
            Err(TableError::TooFew)
        );
        assert_eq!(
            Gradient::parse("strip 0 9 #000000"),
            Err(TableError::TooFew)
        );
    }

    #[test]
    fn what_is_not_a_gradient_is_refused() {
        for bad in [
            "",
            "stop 1 #000000",
            "stop 1 #00000\nstop 2 #ffffff",
            "stop one #000000\nstop 2 #ffffff",
            "stop 1 #000000 extra\nstop 2 #ffffff",
            "mystery 1",
            "interpolation cubic\nstop 1 #000000\nstop 2 #ffffff",
            "stop 1e999 #000000\nstop 2 #ffffff",
        ] {
            assert!(Gradient::parse(bad).is_err(), "{bad:?}");
        }
        let long = "stop 1 #000000\n".repeat(MAX_STOPS + 1);
        assert!(Gradient::parse(&long).is_err());
        let huge = "# x\n".repeat(MAX_TEXT_BYTES);
        assert_eq!(Gradient::parse(&huge), Err(TableError::TooLarge));
        assert_eq!(
            Gradient::parse("stop 2000000000000 #000000\nstop 1 #ffffff"),
            Err(TableError::Range)
        );
        assert!(
            Gradient::parse(&format!(
                "unit {}\nstop 1 #000000\nstop 2 #ffffff",
                "x".repeat(17)
            ))
            .is_err()
        );
    }

    #[test]
    fn a_goestools_block_is_read_by_name_and_other_tables_are_ignored() {
        let conf = "[[handler]]\ntype = \"image\"\n  [handler.gradient.ch13]\n  points = [\n    { units = 333, color = \"#000000\" },\n    { units = 237.999, color = \"#00ffff\" },\n    { units = 178, color = \"#ffffff\" }\n  ]\n\n[[handler]]\n  [handler.gradient.CH07]\n  # a comment\n  points = [ { units = 400, color = \"#000000\" }, { units = 190, color = \"#ffffff\" }, ]\n";
        let found = Gradient::from_goestools(conf, "K").unwrap();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].0, "ch13");
        assert_eq!(found[0].1.stops().len(), 3);
        assert_eq!(found[0].1.unit(), "K");
        assert_eq!(found[1].0, "ch07");
        assert_eq!(found[1].1.stops()[0], (190_000, [255, 255, 255, 255]));
        assert_eq!(
            Gradient::from_goestools("[server]\nport = 1\n", "K"),
            Err(TableError::TooFew)
        );
        assert!(Gradient::from_goestools("[handler.gradient.x]\npoints = [ { units = 1, color = \"red\" }, { units = 2, color = \"#fff\" } ]", "K").is_err());
        assert!(
            Gradient::from_goestools(
                "[handler.gradient.x]\npoints = [ { units = 1, color = \"#000000\" }",
                "K"
            )
            .is_err()
        );
    }

    #[test]
    fn a_colour_list_is_resampled_over_the_input_range() {
        let list = ColorList::parse("#000000 #ff0000\n# a comment\n#0000ff, #ffffff").unwrap();
        assert_eq!(list.colors().len(), 4);
        assert_eq!(list.color_for(0, 255), [0, 0, 0]);
        assert_eq!(list.color_for(255, 255), [255, 255, 255]);
        assert_eq!(list.color_for(85, 255), [255, 0, 0]);
        let two = ColorList::parse("#000000 #ffffff").unwrap();
        assert_eq!(two.color_for(128, 255), [128, 128, 128]);
        // The same list at 10 bits lands on the same colours.
        assert_eq!(list.color_for(341, 1023), [255, 0, 0]);
        assert_eq!(ColorList::parse(&list.to_text()).unwrap(), list);
        assert!(ColorList::parse("#000000").is_err());
        assert!(ColorList::parse("#00000 #ffffff").is_err());
    }

    #[test]
    fn a_lookup_table_is_resampled_to_the_input_and_the_output_range() {
        let table = LutTable::parse("0 65535").unwrap();
        assert_eq!(table.output_for(0, 255, 255), 0);
        assert_eq!(table.output_for(255, 255, 255), 255);
        assert_eq!(table.output_for(128, 255, 255), 128);
        assert_eq!(table.output_for(512, 1023, 1023), 512);
        // An inverting table at 10 bits.
        let invert = LutTable::parse("65535, 0").unwrap();
        assert_eq!(invert.output_for(0, 1023, 1023), 1023);
        assert_eq!(invert.output_for(1023, 1023, 1023), 0);
        // A 3-entry table has its middle entry at the middle of the range.
        let mid = LutTable::parse("0 65535 0").unwrap();
        assert_eq!(mid.output_for(128, 256, 255), 255);
        assert_eq!(LutTable::parse(&table.to_text()).unwrap(), table);
        assert!(LutTable::parse("0").is_err());
        assert!(LutTable::parse("0 65536").is_err());
        assert!(LutTable::parse("0 -1").is_err());
        assert!(LutTable::parse(&"1 ".repeat(MAX_LUT + 1)).is_err());
    }

    #[test]
    fn values_are_written_without_trailing_zeros() {
        assert_eq!(milli_text(237_999), "237.999");
        assert_eq!(milli_text(4_961_391), "4961.391");
        assert_eq!(milli_text(333_000), "333");
        assert_eq!(milli_text(-1_500), "-1.5");
        assert_eq!(milli_text(0), "0");
    }
}
