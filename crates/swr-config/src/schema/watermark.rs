// SPDX-License-Identifier: GPL-3.0-or-later

//! `images.watermark` (task 394, ADR-043): the mark burned into a separate copy of an image. Off by
//! default. Lengths are fractions, so the same values work on an image of any resolution; the engine
//! is `swr_image_proc::watermark`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::sdr::Real;

/// Longest text of a watermark, in characters.
pub const MAX_WATERMARK_TEXT_CHARS: usize = 200;
/// Most lines the text may be written on.
pub const MAX_WATERMARK_TEXT_LINES: usize = 5;
/// The fields the text may use, as `{field}`; `{{` and `}}` are the braces themselves. Nothing of the
/// reception, the position of the station or an identifier.
pub const WATERMARK_FIELDS: [&str; 6] = [
    "station",
    "satellite",
    "product",
    "channel",
    "region",
    "time",
];
/// The fonts shipped with the program.
pub const WATERMARK_FONTS: [&str; 2] = ["sora", "jetbrainsMono"];
/// Lowest opacity of the text and the logo: a mark that is on can be seen.
pub const MIN_WATERMARK_OPACITY: f64 = 0.05;
/// Smallest side of the rectangle of the mark, as a fraction of the image.
pub const MIN_WATERMARK_SIDE: f64 = 0.02;
/// Smallest text, as a fraction of the image height (`0` fills the rectangle).
pub const MIN_WATERMARK_TEXT_SIZE: f64 = 0.005;

/// Where the watermark applies. The original is never marked: a marked file is another file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WatermarkScope {
    /// Nowhere.
    #[default]
    Off,
    /// What the public gallery serves.
    PublicGallery,
    /// What users download and what the station exports.
    Exports,
    /// Every image and animation that leaves the station: the public gallery and the exports.
    All,
}

impl WatermarkScope {
    /// Whether the public gallery serves only marked files.
    #[must_use]
    pub fn covers_public_gallery(self) -> bool {
        matches!(self, Self::PublicGallery | Self::All)
    }

    /// Whether downloads and exports are marked files.
    #[must_use]
    pub fn covers_exports(self) -> bool {
        matches!(self, Self::Exports | Self::All)
    }
}

/// What the mark is made of.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WatermarkMode {
    /// The text only.
    #[default]
    Text,
    /// The text and the logo.
    TextAndLogo,
    /// The logo only.
    Logo,
}

/// Place of the lines of the text among themselves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)] // The names say it.
pub enum WatermarkAlign {
    Left,
    #[default]
    Center,
    Right,
}

/// Where the logo is, seen from the text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)] // The names say it.
pub enum WatermarkLogoPosition {
    #[default]
    Left,
    Right,
    Above,
    Below,
}

/// Where the mark sits in its rectangle.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[allow(missing_docs)] // The names say it.
pub enum WatermarkAnchor {
    TopLeft,
    Top,
    TopRight,
    Left,
    Center,
    Right,
    BottomLeft,
    Bottom,
    #[default]
    BottomRight,
}

impl WatermarkAnchor {
    /// The column and the row: 0 left or top, 1 centre, 2 right or bottom.
    #[must_use]
    pub fn cell(self) -> (u8, u8) {
        match self {
            Self::TopLeft => (0, 0),
            Self::Top => (1, 0),
            Self::TopRight => (2, 0),
            Self::Left => (0, 1),
            Self::Center => (1, 1),
            Self::Right => (2, 1),
            Self::BottomLeft => (0, 2),
            Self::Bottom => (1, 2),
            Self::BottomRight => (2, 2),
        }
    }
}

/// The rim of the letters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct WatermarkOutline {
    /// Whether it is drawn.
    pub enabled: bool,
    /// Width, as a fraction of the text size.
    pub width: Real,
    /// Colour, `#rrggbb`.
    pub colour: String,
}

impl Default for WatermarkOutline {
    fn default() -> Self {
        Self {
            enabled: false,
            width: Real(0.05),
            colour: "#000000".to_owned(),
        }
    }
}

/// The text of the mark.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct WatermarkText {
    /// The text, with fields of [`WATERMARK_FIELDS`].
    pub content: String,
    /// One of [`WATERMARK_FONTS`].
    pub font: String,
    /// Whether the letters are bold.
    pub bold: bool,
    /// Size as a fraction of the image height; `0`: the largest size the rectangle holds.
    pub size: Real,
    /// Colour, `#rrggbb`.
    pub colour: String,
    /// Opacity.
    pub opacity: Real,
    /// Place of the lines among themselves.
    pub align: WatermarkAlign,
    /// Whether a line wider than the rectangle continues on the next one.
    pub wrap: bool,
    /// The rim of the letters.
    pub outline: WatermarkOutline,
}

impl Default for WatermarkText {
    fn default() -> Self {
        Self {
            content: String::new(),
            font: WATERMARK_FONTS[0].to_owned(),
            bold: true,
            size: Real(0.0),
            colour: "#ffffff".to_owned(),
            opacity: Real(0.8),
            align: WatermarkAlign::default(),
            wrap: true,
            outline: WatermarkOutline::default(),
        }
    }
}

/// The shadow of the letters and the logo. Lengths are fractions of the text size (of a tenth of the
/// height of the logo in the mode `logo`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct WatermarkShadow {
    /// Whether it is drawn.
    pub enabled: bool,
    /// Offset to the right.
    pub offset_x: Real,
    /// Offset downwards.
    pub offset_y: Real,
    /// Radius of the blur.
    pub blur: Real,
    /// Colour, `#rrggbb`.
    pub colour: String,
    /// Opacity.
    pub opacity: Real,
}

impl Default for WatermarkShadow {
    fn default() -> Self {
        Self {
            enabled: true,
            offset_x: Real(0.05),
            offset_y: Real(0.05),
            blur: Real(0.1),
            colour: "#000000".to_owned(),
            opacity: Real(0.6),
        }
    }
}

/// The logo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct WatermarkLogo {
    /// The name the station gave the uploaded file ([`is_watermark_logo_name`]); empty for none.
    pub file: String,
    /// Height, as a multiple of the height of the text (not used in the mode `logo`, where the logo
    /// fills the rectangle).
    pub scale: Real,
    /// Opacity.
    pub opacity: Real,
    /// Where it is, seen from the text.
    pub position: WatermarkLogoPosition,
    /// The gap to the text, as a fraction of the text size.
    pub spacing: Real,
}

impl Default for WatermarkLogo {
    fn default() -> Self {
        Self {
            file: String::new(),
            scale: Real(1.0),
            opacity: Real(1.0),
            position: WatermarkLogoPosition::default(),
            spacing: Real(0.4),
        }
    }
}

/// The rectangle of the mark, as fractions of the image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct WatermarkPlacement {
    /// Left edge.
    pub x: Real,
    /// Top edge.
    pub y: Real,
    /// Width.
    pub width: Real,
    /// Height.
    pub height: Real,
    /// Where the mark sits in the rectangle.
    pub anchor: WatermarkAnchor,
    /// The band along the edges the rectangle is kept out of, as a fraction of the shorter side.
    pub margin: Real,
}

impl Default for WatermarkPlacement {
    fn default() -> Self {
        Self {
            x: Real(0.66),
            y: Real(0.91),
            width: Real(0.32),
            height: Real(0.07),
            anchor: WatermarkAnchor::default(),
            margin: Real(0.01),
        }
    }
}

/// The repetition of the mark over the whole image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct WatermarkRepeat {
    /// Whether the mark is repeated.
    pub enabled: bool,
    /// The gap between two marks, as a fraction of the shorter side of the image.
    pub gap: Real,
}

impl Default for WatermarkRepeat {
    fn default() -> Self {
        Self {
            enabled: false,
            gap: Real(0.1),
        }
    }
}

/// `images.watermark`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Watermark {
    /// Where it applies.
    pub scope: WatermarkScope,
    /// What it is made of.
    pub mode: WatermarkMode,
    /// The text.
    pub text: WatermarkText,
    /// The shadow.
    pub shadow: WatermarkShadow,
    /// The logo.
    pub logo: WatermarkLogo,
    /// Where it is.
    pub placement: WatermarkPlacement,
    /// The repetition.
    pub repeat: WatermarkRepeat,
}

/// Whether `name` is the name of a stored logo: `logo-<16 hexadecimal digits>.png`, which the station
/// makes from the content. Nothing else is accepted, so no path and no address can be written there.
#[must_use]
pub fn is_watermark_logo_name(name: &str) -> bool {
    name.strip_prefix("logo-")
        .and_then(|rest| rest.strip_suffix(".png"))
        .is_some_and(|digest| {
            digest.len() == 16
                && digest
                    .bytes()
                    .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
}

/// The red, green and blue of `#rrggbb`.
#[must_use]
pub fn watermark_colour(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let part = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

/// The names between the braces of the text of a watermark, `{{` and `}}` being the braces
/// themselves; `None` when a brace has no partner. The same reading as the engine's.
#[must_use]
pub fn watermark_text_fields(text: &str) -> Option<Vec<&str>> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['{', '}']) {
        let after = &rest[at + 1..];
        if after.starts_with(&rest[at..=at]) {
            rest = &after[1..];
            continue;
        }
        if rest[at..].starts_with('}') {
            return None;
        }
        let (name, tail) = after.split_once('}')?;
        names.push(name);
        rest = tail;
    }
    Some(names)
}

/// The `watermark` object of a document that passed the field rules: a missing key takes its
/// default. `None` when a value cannot be read (the caller treats it as an error).
pub(crate) fn watermark_from_value(value: &Value) -> Option<Watermark> {
    Watermark::deserialize(value).ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_default_is_off_and_is_read_back_as_it_is_written() {
        let written = serde_json::to_value(Watermark::default()).unwrap();
        assert_eq!(
            written,
            json!({
                "scope": "off",
                "mode": "text",
                "text": {
                    "content": "", "font": "sora", "bold": true, "size": 0.0, "colour": "#ffffff",
                    "opacity": 0.8, "align": "center", "wrap": true,
                    "outline": { "enabled": false, "width": 0.05, "colour": "#000000" }
                },
                "shadow": {
                    "enabled": true, "offsetX": 0.05, "offsetY": 0.05, "blur": 0.1,
                    "colour": "#000000", "opacity": 0.6
                },
                "logo": { "file": "", "scale": 1.0, "opacity": 1.0, "position": "left", "spacing": 0.4 },
                "placement": {
                    "x": 0.66, "y": 0.91, "width": 0.32, "height": 0.07, "anchor": "bottomRight",
                    "margin": 0.01
                },
                "repeat": { "enabled": false, "gap": 0.1 }
            })
        );
        assert_eq!(watermark_from_value(&written), Some(Watermark::default()));
        assert_eq!(watermark_from_value(&json!({})), Some(Watermark::default()));
        // A whole number is a number.
        let read = watermark_from_value(&json!({ "text": { "size": 0, "opacity": 1 } })).unwrap();
        assert_eq!(read.text.opacity, Real(1.0));
        assert_eq!(read.text.font, "sora");
        assert!(watermark_from_value(&json!({ "scope": "everywhere" })).is_none());
    }

    #[test]
    fn a_scope_covers_the_gallery_the_exports_or_both() {
        let covers =
            |scope: WatermarkScope| (scope.covers_public_gallery(), scope.covers_exports());
        assert_eq!(covers(WatermarkScope::Off), (false, false));
        assert_eq!(covers(WatermarkScope::PublicGallery), (true, false));
        assert_eq!(covers(WatermarkScope::Exports), (false, true));
        assert_eq!(covers(WatermarkScope::All), (true, true));
    }

    #[test]
    fn a_logo_is_named_by_the_station_and_a_colour_has_six_digits() {
        assert!(is_watermark_logo_name("logo-0123456789abcdef.png"));
        for bad in [
            "",
            "logo.png",
            "logo-0123456789ABCDEF.png",
            "logo-0123456789abcdef.svg",
            "../logo-0123456789abcdef.png",
            "https://example.org/logo.png",
        ] {
            assert!(!is_watermark_logo_name(bad), "{bad}");
        }
        assert_eq!(watermark_colour("#0A10ff"), Some([10, 16, 255]));
        for bad in ["", "#fff", "0a10ff", "#0a10f", "#0a10fg", "#é0000"] {
            assert_eq!(watermark_colour(bad), None, "{bad}");
        }
    }
}
