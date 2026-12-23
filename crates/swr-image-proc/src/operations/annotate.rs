// SPDX-License-Identifier: GPL-3.0-or-later

//! Annotate (task 248): a band appended **below** (or to the right of) the image with the caption
//! (satellite, product, region, time, recipe, station) and, for a colour image made by a gradient or a
//! colour map, the legend: a colour bar with ticks in the physical unit (and degrees Celsius for
//! kelvin). The band is added, never drawn over the image, so the pixels of the image are untouched
//! (byte for byte) and no data is covered.
//!
//! The legend comes from the [`Legend`](crate::Legend) the colour operation attached to the image, so
//! it is the same definition that made the colours. A grayscale image has no legend (its band has the
//! caption only) and a colour image with none (a false-colour table in two dimensions, a
//! composition) gets the caption and a note that the colours are a visual enhancement.
//!
//! Parameters: `position` (`bottom` or `right`), `legend`, `caption` (on or off), the `template` of the
//! caption (lines with `{satellite}`, `{product}`, `{channel}`, `{region}`, `{time}`, `{recipe}` and
//! `{station}`; empty is the default one), the `style` (`dark` or `light` band) and the `language` of the
//! burned-in words (`en` or `pt-BR`). The text is drawn with the bitmap font of [`crate::font`]; its
//! size follows the size of the image, so a reduced preview shows a band of proportional size.

use crate::font::{self, ABOVE, ADVANCE, LINE, ROWS};
use crate::image::Image;
use crate::legend::{Legend, Tick, expand_template};
use crate::operation::{ChannelRule, Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params};

/// The default caption.
pub const DEFAULT_TEMPLATE: &str = "{satellite} {product} {region} {time}";
/// Longest caption template, in octets.
pub const MAX_TEMPLATE_BYTES: usize = 240;
/// The smallest side of the image the band runs along.
const MIN_SIDE: u32 = 96;
/// The most caption lines.
const MAX_CAPTION_LINES: usize = 4;
/// Longest unit drawn, in characters.
const MAX_UNIT_CHARS: usize = 8;

/// The annotation operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct Annotate;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Language {
    English,
    Portuguese,
}

impl Language {
    fn note(self) -> &'static str {
        match self {
            Self::English => "Visual enhancement",
            Self::Portuguese => "Realce visual",
        }
    }
    fn counts(self) -> &'static str {
        match self {
            Self::English => "counts",
            Self::Portuguese => "contagens",
        }
    }
    fn number(self, text: &str) -> String {
        match self {
            Self::English => text.to_owned(),
            Self::Portuguese => text.replace('.', ","),
        }
    }
}

/// The pixels of one band, in the channels of the image.
struct Canvas {
    width: i32,
    height: i32,
    channels: usize,
    data: Vec<u16>,
}

impl Canvas {
    fn new(width: i32, height: i32, channels: usize, background: &[u16]) -> Self {
        let cells = usize::try_from(width * height).unwrap_or(0);
        let mut data = Vec::with_capacity(cells * channels);
        for _ in 0..cells {
            data.extend_from_slice(background);
        }
        Self {
            width,
            height,
            channels,
            data,
        }
    }

    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, paint: &[u16]) {
        for row in y.max(0)..(y + h).min(self.height) {
            for col in x.max(0)..(x + w).min(self.width) {
                let at = usize::try_from(row * self.width + col).unwrap_or(0) * self.channels;
                self.data[at..at + self.channels].copy_from_slice(paint);
            }
        }
    }

    /// Draws `text` with the top of its line at `y`; returns the width drawn in pixels.
    fn text(&mut self, x: i32, y: i32, unit: i32, text: &str, paint: &[u16]) -> i32 {
        let mut left = x;
        for c in text.chars() {
            let glyph = font::glyph(c);
            let top = y + ABOVE * unit;
            for (row, bits) in glyph.rows.iter().enumerate() {
                for col in 0..5_i32 {
                    if bits >> (4 - col) & 1 == 1 {
                        let row = i32::try_from(row).unwrap_or(0);
                        self.rect(left + col * unit, top + row * unit, unit, unit, paint);
                    }
                }
            }
            for &(col, row) in font::mark_pixels(glyph.mark) {
                self.rect(left + col * unit, top + row * unit, unit, unit, paint);
            }
            left += ADVANCE * unit;
        }
        left - x
    }
}

/// How the colours of the band are written in the samples of the image.
struct Paints {
    background: Vec<u16>,
    foreground: Vec<u16>,
    rgb: [u8; 3],
    gray: bool,
    channels: usize,
    max: u16,
}

impl Paints {
    fn new(image: &Image, light: bool) -> Self {
        let channels = usize::from(image.channels());
        let (bg, fg): ([u8; 3], [u8; 3]) = if light {
            ([245, 245, 245], [20, 20, 20])
        } else {
            ([20, 20, 20], [235, 235, 235])
        };
        let max = image.max_value();
        let paint = |rgb: [u8; 3]| -> Vec<u16> {
            if channels == 1 {
                let level = (u32::from(rgb[0]) * u32::from(max) + 127) / 255;
                vec![u16::try_from(level).unwrap_or(max)]
            } else {
                let mut p: Vec<u16> = rgb.iter().map(|&c| u16::from(c)).collect();
                if channels == 4 {
                    p.push(255);
                }
                p
            }
        };
        Self {
            background: paint(bg),
            foreground: paint(fg),
            rgb: bg,
            gray: channels == 1,
            channels,
            max,
        }
    }

    fn bar(&self, color: [u8; 3]) -> Vec<u16> {
        let mut p: Vec<u16> = color.iter().map(|&c| u16::from(c)).collect();
        if self.channels == 4 {
            p.push(255);
        }
        let _ = (self.gray, self.max);
        p
    }
}

/// Wraps `line` at `chars` characters, breaking a longer word; at most `limit` lines.
fn wrap(lines: &[String], chars: usize, limit: usize) -> Vec<String> {
    let chars = chars.max(4);
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        let mut current = String::new();
        for word in line.split(' ') {
            let mut word: Vec<char> = word.chars().collect();
            let used = current.chars().count();
            if used > 0 && used + 1 + word.len() <= chars {
                current.push(' ');
                current.extend(word);
                continue;
            }
            if used > 0 {
                out.push(std::mem::take(&mut current));
            }
            while word.len() > chars {
                out.push(word.drain(..chars).collect());
            }
            current = word.into_iter().collect();
        }
        if !current.is_empty() {
            out.push(current);
        }
    }
    if out.len() > limit {
        out.truncate(limit);
        if let Some(last) = out.last_mut() {
            let keep = last.chars().count().saturating_sub(3);
            *last = last.chars().take(keep).collect::<String>() + "...";
        }
    }
    out
}

/// The ticks that fit along `length` pixels with labels of `unit` pixels per unit.
fn fitting_ticks(legend: &Legend, length: i32, unit: i32, language: Language) -> Vec<Tick> {
    let guess = usize::try_from(length / (ADVANCE * unit * 6))
        .unwrap_or(2)
        .max(2);
    for count in (2..=guess).rev() {
        let ticks = legend.ticks(count);
        let widths: Vec<i32> = ticks
            .iter()
            .map(|t| {
                let a = font::text_width(&language.number(&t.text));
                let b = t
                    .celsius
                    .as_ref()
                    .map_or(0, |c| font::text_width(&language.number(c)));
                a.max(b) * unit
            })
            .collect();
        let span = i64::from(length);
        let centres: Vec<i64> = ticks
            .iter()
            .map(|t| i64::from(t.position) * span / 1_000_000)
            .collect();
        let fits = centres
            .windows(2)
            .zip(widths.windows(2))
            .all(|(c, w)| c[1] - c[0] >= i64::from(i32::midpoint(w[0], w[1]) + 3 * unit));
        if fits || count == 2 {
            return ticks;
        }
    }
    legend.ticks(2)
}

fn unit_label(legend: &Legend, language: Language) -> String {
    let unit = legend.unit();
    let unit = if unit.is_empty() {
        language.counts()
    } else {
        unit
    };
    unit.chars().take(MAX_UNIT_CHARS).collect()
}

/// The band below the image: `width` pixels wide.
fn bottom_band(
    width: i32,
    unit: i32,
    lines: &[String],
    legend: Option<&Legend>,
    paints: &Paints,
    language: Language,
) -> Canvas {
    let pad = 3 * unit;
    let chars = usize::try_from((width - 2 * pad) / (ADVANCE * unit)).unwrap_or(4);
    let caption = wrap(lines, chars, MAX_CAPTION_LINES);
    let caption_height = i32::try_from(caption.len()).unwrap_or(0) * LINE * unit;
    let rows = legend.map_or(0, |l| if l.is_kelvin() { 2 } else { 1 });
    let bar_height = 8 * unit;
    let legend_height = if legend.is_some() {
        3 * unit + bar_height + 2 * unit + rows * LINE * unit
    } else {
        0
    };
    let height = 2 * pad + caption_height + legend_height
        - if legend.is_some() && caption.is_empty() {
            3 * unit
        } else {
            0
        };
    let mut canvas = Canvas::new(width, height, paints.channels, &paints.background);
    let mut y = pad;
    for line in &caption {
        canvas.text(pad, y, unit, line, &paints.foreground);
        y += LINE * unit;
    }
    let Some(legend) = legend else { return canvas };
    if !caption.is_empty() {
        y += 3 * unit;
    }
    let first = unit_label(legend, language);
    let second = "\u{b0}C";
    let margin = (font::text_width(&first).max(if rows == 2 {
        font::text_width(second)
    } else {
        0
    }) + 2 * ADVANCE / 3)
        * unit;
    let bar_len = (width - 2 * pad - margin).max(8);
    let (span, low) = (i128::from(legend.high() - legend.low()), legend.low());
    for x in 0..bar_len {
        let milli = low
            + i64::try_from(span * i128::from(2 * x + 1) / i128::from(2 * bar_len)).unwrap_or(0);
        let paint = paints.bar(legend.color_over(milli, paints.rgb));
        canvas.rect(pad + x, y, 1, bar_height, &paint);
    }
    let ticks = fitting_ticks(legend, bar_len, unit, language);
    for tick in &ticks {
        let at = pad
            + i32::try_from(i64::from(tick.position) * i64::from(bar_len) / 1_000_000).unwrap_or(0);
        let length = if tick.hard_step { 4 * unit } else { 2 * unit };
        canvas.rect(
            at - unit / 2,
            y + bar_height,
            unit.max(1),
            length,
            &paints.foreground,
        );
        let label = |canvas: &mut Canvas, text: &str, row: i32| {
            let text = language.number(text);
            let w = font::text_width(&text) * unit;
            let left = (at - w / 2).clamp(pad, (pad + bar_len - w).max(pad));
            canvas.text(
                left,
                y + bar_height + 2 * unit + row * LINE * unit,
                unit,
                &text,
                &paints.foreground,
            );
        };
        label(&mut canvas, &tick.text, 0);
        if let Some(celsius) = &tick.celsius {
            label(&mut canvas, celsius, 1);
        }
    }
    let right = pad + bar_len + 2 * unit;
    canvas.text(
        right,
        y + bar_height + 2 * unit,
        unit,
        &first,
        &paints.foreground,
    );
    if rows == 2 {
        canvas.text(
            right,
            y + bar_height + 2 * unit + LINE * unit,
            unit,
            second,
            &paints.foreground,
        );
    }
    canvas
}

/// The band to the right of the image: as tall as the image.
#[allow(clippy::too_many_lines)]
fn right_band(
    height: i32,
    unit: i32,
    lines: &[String],
    legend: Option<&Legend>,
    paints: &Paints,
    language: Language,
) -> Canvas {
    let pad = 3 * unit;
    let bar_width = 8 * unit;
    let kelvin = legend.is_some_and(Legend::is_kelvin);
    // The pitch of a label is one line; the ticks that fit are one per two lines.
    let pitch = LINE * unit;
    let header = if legend.is_some() { pitch } else { 0 };
    let room = height - 2 * pad - header;
    let caption_limit = if legend.is_some() {
        usize::try_from((room - 5 * pitch) / pitch)
            .unwrap_or(0)
            .min(MAX_CAPTION_LINES)
    } else {
        usize::try_from((height - 2 * pad) / pitch)
            .unwrap_or(0)
            .min(MAX_CAPTION_LINES)
    };
    let min_chars = 20_usize;
    // Width: the caption wraps at 20 characters, the legend needs its labels.
    let ticks_for = |bar_len: i32| {
        legend.map(|l| {
            let count = usize::try_from(bar_len / (2 * pitch))
                .unwrap_or(2)
                .clamp(2, 12);
            l.ticks(count)
        })
    };
    let caption_guess = wrap(lines, min_chars, caption_limit);
    let used = i32::try_from(caption_guess.len()).unwrap_or(0) * pitch;
    let bar_len = (room
        - used
        - if caption_guess.is_empty() {
            0
        } else {
            3 * unit
        })
    .max(8);
    let ticks = ticks_for(bar_len).unwrap_or_default();
    let col1 = ticks
        .iter()
        .map(|t| font::text_width(&language.number(&t.text)))
        .max()
        .unwrap_or(0)
        * unit;
    let col2 = ticks
        .iter()
        .filter_map(|t| t.celsius.as_ref())
        .map(|c| font::text_width(&language.number(c)))
        .max()
        .unwrap_or(0)
        * unit;
    let unit_text = legend.map(|l| unit_label(l, language)).unwrap_or_default();
    let head1 = font::text_width(&unit_text) * unit;
    let head2 = if kelvin {
        font::text_width("\u{b0}C") * unit
    } else {
        0
    };
    let (col1, col2) = (col1.max(head1), col2.max(head2));
    let legend_width = if legend.is_some() {
        bar_width + 3 * unit + col1 + if kelvin { 3 * unit + col2 } else { 0 }
    } else {
        0
    };
    let caption_width = i32::try_from(min_chars).unwrap_or(20) * ADVANCE * unit;
    let width = 2 * pad + caption_width.max(legend_width);
    let chars = usize::try_from((width - 2 * pad) / (ADVANCE * unit)).unwrap_or(min_chars);
    let caption = wrap(lines, chars, caption_limit);
    let mut canvas = Canvas::new(width, height, paints.channels, &paints.background);
    let mut y = pad;
    for line in &caption {
        canvas.text(pad, y, unit, line, &paints.foreground);
        y += pitch;
    }
    let Some(legend) = legend else { return canvas };
    if !caption.is_empty() {
        y += 3 * unit;
    }
    let x1 = pad + bar_width + 3 * unit;
    let x2 = x1 + col1 + 3 * unit;
    canvas.text(x1, y, unit, &unit_text, &paints.foreground);
    if kelvin {
        canvas.text(x2, y, unit, "\u{b0}C", &paints.foreground);
    }
    y += pitch;
    let bar_len = (height - pad - y).max(8);
    let (span, low) = (i128::from(legend.high() - legend.low()), legend.low());
    for row in 0..bar_len {
        let milli = legend.high()
            - i64::try_from(span * i128::from(2 * row + 1) / i128::from(2 * bar_len)).unwrap_or(0);
        let _ = low;
        let paint = paints.bar(legend.color_over(milli, paints.rgb));
        canvas.rect(pad, y + row, bar_width, 1, &paint);
    }
    let ticks = ticks_for(bar_len).unwrap_or_default();
    for tick in &ticks {
        let at = y + bar_len
            - i32::try_from(i64::from(tick.position) * i64::from(bar_len) / 1_000_000).unwrap_or(0);
        let length = if tick.hard_step { 4 * unit } else { 2 * unit };
        canvas.rect(
            pad + bar_width,
            at - unit / 2,
            length.min(3 * unit),
            unit.max(1),
            &paints.foreground,
        );
        let top = (at - (ABOVE + ROWS / 2) * unit).clamp(y - 2 * unit, y + bar_len - 9 * unit);
        canvas.text(
            x1,
            top,
            unit,
            &language.number(&tick.text),
            &paints.foreground,
        );
        if let Some(celsius) = &tick.celsius {
            canvas.text(x2, top, unit, &language.number(celsius), &paints.foreground);
        }
    }
    canvas
}

impl Operation for Annotate {
    fn id(&self) -> &'static str {
        "annotate"
    }

    fn version(&self) -> u32 {
        1
    }

    fn channels(&self) -> ChannelRule {
        ChannelRule::Any
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![
            ParamDescriptor {
                name: "position",
                kind: ParamKind::Choice {
                    options: &["bottom", "right"],
                    default: "bottom",
                },
                unit: "",
            },
            ParamDescriptor {
                name: "legend",
                kind: ParamKind::Boolean { default: true },
                unit: "",
            },
            ParamDescriptor {
                name: "caption",
                kind: ParamKind::Boolean { default: true },
                unit: "",
            },
            ParamDescriptor {
                name: "template",
                kind: ParamKind::Text {
                    max_len: MAX_TEMPLATE_BYTES,
                },
                unit: "",
            },
            ParamDescriptor {
                name: "style",
                kind: ParamKind::Choice {
                    options: &["dark", "light"],
                    default: "dark",
                },
                unit: "",
            },
            ParamDescriptor {
                name: "language",
                kind: ParamKind::Choice {
                    options: &["en", "pt-BR"],
                    default: "en",
                },
                unit: "",
            },
        ]
    }

    fn check(&self, params: &Params) -> Result<(), OperationError> {
        if !(params.boolean("legend") || params.boolean("caption")) {
            return Err(OperationError::InvalidCombination(
                "choose the legend, the caption or both",
            ));
        }
        expand_template(params.text("template"), None)
            .map(|_| ())
            .map_err(|_| {
                OperationError::InvalidCombination(
                    "the caption template has a field that does not exist or a brace left open",
                )
            })
    }

    fn apply(&self, image: Image, params: &Params) -> Result<Image, OperationError> {
        self.check(params)?;
        let language = if params.choice("language") == "pt-BR" {
            Language::Portuguese
        } else {
            Language::English
        };
        let right = params.choice("position") == "right";
        let side = if right { image.height() } else { image.width() };
        if side < MIN_SIDE {
            return Err(OperationError::InvalidCombination(
                "the image is too small to carry a band",
            ));
        }
        let template = if params.text("template").trim().is_empty() {
            DEFAULT_TEMPLATE
        } else {
            params.text("template")
        };
        let mut lines = if params.boolean("caption") {
            expand_template(template, image.facts().map(|f| &**f)).map_err(|_| {
                OperationError::InvalidCombination("the caption template cannot be used")
            })?
        } else {
            Vec::new()
        };
        let legend = if params.boolean("legend") {
            image.legend().cloned()
        } else {
            None
        };
        if params.boolean("legend")
            && legend.is_none()
            && image.is_color()
            && params.boolean("caption")
        {
            lines.push(language.note().to_owned());
        }
        if lines.is_empty() && legend.is_none() {
            return Err(OperationError::InvalidCombination(
                "there is nothing to show: no legend for this image and an empty caption",
            ));
        }
        let unit = i32::try_from(((side + 240) / 480).clamp(1, 8)).unwrap_or(1);
        let paints = Paints::new(&image, params.choice("style") == "light");
        let (width, height) = (image.width(), image.height());
        let band = if right {
            right_band(
                i32::try_from(height).unwrap_or(i32::MAX),
                unit,
                &lines,
                legend.as_deref(),
                &paints,
                language,
            )
        } else {
            bottom_band(
                i32::try_from(width).unwrap_or(i32::MAX),
                unit,
                &lines,
                legend.as_deref(),
                &paints,
                language,
            )
        };
        let channels = usize::from(image.channels());
        let (bits, is_color, wide) = (image.bits(), image.is_color(), image.width() as usize);
        let band_w = usize::try_from(band.width).unwrap_or(0);
        let band_h = u32::try_from(band.height).unwrap_or(0);
        let samples = image.into_samples();
        let (out, new_w, new_h) = if right {
            let mut out = Vec::with_capacity(samples.len() + band.data.len());
            for (row, band_row) in samples
                .chunks(wide * channels)
                .zip(band.data.chunks(band_w * channels))
            {
                out.extend_from_slice(row);
                out.extend_from_slice(band_row);
            }
            (out, width + u32::try_from(band_w).unwrap_or(0), height)
        } else {
            let mut out = samples;
            out.extend_from_slice(&band.data);
            (out, width, height + band_h)
        };
        let made = if is_color {
            Image::new_color(new_w, new_h, u8::try_from(channels).unwrap_or(3), out)
        } else {
            Image::new(new_w, new_h, bits, out)
        };
        made.map_err(|_| OperationError::EmptyResult)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;
    use crate::legend::Facts;
    use crate::scale::ValueScale;
    use serde_json::json;
    use std::sync::Arc;

    fn run(image: Image, parameters: &serde_json::Value) -> Result<Image, OperationError> {
        let params = Params::resolve(&Annotate.parameters(), parameters).unwrap();
        Annotate.apply(image, &params)
    }

    fn facts() -> Arc<Facts> {
        Arc::new(Facts::new([
            ("satellite".to_owned(), "GOES-19".to_owned()),
            ("product".to_owned(), "Channel 13".to_owned()),
            ("region".to_owned(), "Full disk".to_owned()),
            ("time".to_owned(), "2026-11-19 12:00 UTC".to_owned()),
        ]))
    }

    fn infrared() -> Arc<ValueScale> {
        let milli = (0_i64..256)
            .map(|n| Some(340_350 - (340_350 - 89_620) * n / 255))
            .collect();
        Arc::new(ValueScale::new("K", milli))
    }

    /// A 600 x 100 channel 13 image coloured with the Goestools gradient.
    fn coloured() -> Image {
        let samples = (0..600 * 100)
            .map(|i| u16::try_from(i % 256).unwrap())
            .collect();
        let gray = Image::new(600, 100, 8, samples)
            .unwrap()
            .with_scale(Some(infrared()))
            .with_facts(Some(facts()));
        let params = Params::resolve(
            &crate::operations::GradientMap.parameters(),
            &json!({"preset": "goestools-ir"}),
        )
        .unwrap();
        crate::operations::GradientMap.apply(gray, &params).unwrap()
    }

    #[test]
    fn the_band_is_appended_below_and_the_image_is_byte_identical() {
        let image = coloured();
        let before = image.samples().to_vec();
        let out = run(image, &json!({})).unwrap();
        assert_eq!((out.width(), out.channels()), (600, 3));
        assert!(out.height() > 100);
        assert_eq!(&out.samples()[..before.len()], &before[..]);
        // The band is not blank: the bar has more than the background and text colour.
        let band = &out.samples()[before.len()..];
        let colours: std::collections::HashSet<_> = band.chunks(3).collect();
        assert!(colours.len() > 20);
    }

    #[test]
    fn a_band_on_the_right_keeps_every_row_of_the_image() {
        let image = coloured();
        let before = image.samples().to_vec();
        let out = run(image, &json!({"position": "right"})).unwrap();
        assert_eq!(out.height(), 100);
        assert!(out.width() > 600);
        let stride = out.width() as usize * 3;
        for row in 0..100 {
            assert_eq!(
                &out.samples()[row * stride..row * stride + 1800],
                &before[row * 1800..(row + 1) * 1800]
            );
        }
    }

    #[test]
    fn the_band_dimensions_follow_the_size_of_the_image() {
        let small = run(coloured(), &json!({})).unwrap();
        let big_samples: Vec<u16> = (0..1920 * 20)
            .map(|i| u16::try_from(i % 256).unwrap())
            .collect();
        let gray = Image::new(1920, 20, 8, big_samples)
            .unwrap()
            .with_scale(Some(infrared()))
            .with_facts(Some(facts()));
        let params =
            Params::resolve(&crate::operations::GradientMap.parameters(), &json!({})).unwrap();
        let big = crate::operations::GradientMap.apply(gray, &params).unwrap();
        let big = run(big, &json!({})).unwrap();
        // A wider image has bigger text, so a taller band.
        assert!(big.height() - 20 > small.height() - 100);
    }

    #[test]
    fn the_legend_shows_the_hard_step_of_channel_13() {
        let out = run(coloured(), &json!({"caption": false})).unwrap();
        // The caption is off, so the bar starts one pad (3 pixels) below the image: on a row of the
        // bar the colour jumps from cyan to grey at 238 K and changes slowly elsewhere.
        let row = 100 + 4;
        let line = &out.samples()[row * 600 * 3..(row + 1) * 600 * 3];
        let pixels: Vec<&[u16]> = line.chunks(3).collect();
        let jump = |i: usize| -> bool {
            pixels[i]
                .iter()
                .zip(pixels[i + 1])
                .map(|(a, b)| a.abs_diff(*b))
                .sum::<u16>()
                > 150
        };
        // The bar is 584 pixels from x = 3 over 178 K to 333 K: 238 K is at x = 3 + 60 / 155 * 584.
        let found = (225..=235).any(jump);
        // And the colour scale below it is smooth: no other jump inside the bar.
        assert!(
            (8..580)
                .filter(|i| !(225..=235).contains(i))
                .all(|i| !jump(i))
        );
        assert!(found);
    }

    #[test]
    fn a_gray_image_gets_the_caption_only_and_keeps_its_depth() {
        let samples = (0..200 * 100)
            .map(|i| u16::try_from(i % 1024).unwrap())
            .collect();
        let image = Image::new(200, 100, 10, samples)
            .unwrap()
            .with_facts(Some(facts()));
        let before = image.samples().to_vec();
        let out = run(image, &json!({})).unwrap();
        assert_eq!((out.bits(), out.channels(), out.width()), (10, 1, 200));
        assert_eq!(&out.samples()[..before.len()], &before[..]);
        assert!(out.samples()[before.len()..].iter().any(|&s| s > 800));
        assert!(out.samples().iter().all(|&s| s <= 1023));
    }

    #[test]
    fn a_colour_image_with_no_legend_gets_the_visual_enhancement_note() {
        let image = Image::new_color(200, 100, 3, vec![100; 200 * 100 * 3])
            .unwrap()
            .with_facts(Some(facts()));
        let with_note = run(image.clone(), &json!({})).unwrap();
        let without = run(image, &json!({"legend": false})).unwrap();
        // The note is a second caption line: the band is taller.
        assert!(with_note.height() > without.height());
    }

    #[test]
    fn template_fields_are_checked_and_an_empty_result_refused() {
        let params =
            Params::resolve(&Annotate.parameters(), &json!({"template": "{colour}"})).unwrap();
        assert!(Annotate.check(&params).is_err());
        let none = Params::resolve(
            &Annotate.parameters(),
            &json!({"legend": false, "caption": false}),
        )
        .unwrap();
        assert!(Annotate.check(&none).is_err());
        let gray = Image::new(200, 100, 8, vec![0; 20_000]).unwrap();
        assert!(run(gray, &json!({"legend": false})).is_err());
        let tiny = Image::new(50, 50, 8, vec![0; 2_500])
            .unwrap()
            .with_facts(Some(facts()));
        assert!(run(tiny, &json!({})).is_err());
    }

    #[test]
    fn the_caption_lines_come_from_the_template() {
        let image = coloured();
        let one = run(
            image.clone(),
            &json!({"legend": false, "template": "{satellite}"}),
        )
        .unwrap();
        let two = run(
            image,
            &json!({"legend": false, "template": "{satellite}\n{time}"}),
        )
        .unwrap();
        assert_eq!(two.height() - one.height(), 11);
    }

    #[test]
    fn a_colour_map_image_is_annotated_in_counts() {
        let gray = Image::new(
            300,
            120,
            8,
            (0..300 * 120)
                .map(|i| u16::try_from(i % 256).unwrap())
                .collect(),
        )
        .unwrap()
        .with_facts(Some(facts()));
        let params =
            Params::resolve(&crate::operations::ColorMap.parameters(), &json!({})).unwrap();
        let mapped = crate::operations::ColorMap.apply(gray, &params).unwrap();
        assert!(mapped.legend().is_some());
        assert!(run(mapped, &json!({"position": "right", "language": "pt-BR"})).is_ok());
    }

    #[test]
    fn it_follows_a_colour_step_in_a_chain_and_only_there() {
        use crate::{Chain, ChainError, Registry};
        let registry = Registry::standard();
        let chain =
            Chain::from_json(&json!([{"id": "gradient"}, {"id": "annotate"}]), &registry).unwrap();
        assert!(chain.makes_color());
        let out = chain
            .apply(
                Image::new(300, 50, 8, vec![10; 300 * 50])
                    .unwrap()
                    .with_scale(Some(infrared()))
                    .with_facts(Some(facts())),
            )
            .unwrap();
        assert!(out.height() > 50);
        assert_eq!(
            Chain::from_json(&json!([{"id": "gradient"}, {"id": "invert"}]), &registry)
                .unwrap_err(),
            ChainError::Operation {
                step: 1,
                error: OperationError::ColourInput
            }
        );
        let _ = catalog::GRADIENT_PRESETS;
    }
}
