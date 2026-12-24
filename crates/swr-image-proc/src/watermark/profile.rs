// SPDX-License-Identifier: GPL-3.0-or-later

//! What a watermark looks like: the [`Profile`], its canonical text (the input of the hash that names
//! a marked file) and the template of its text.
//!
//! Every length is relative: the rectangle and the margin are fractions of the image, the size of the
//! text a fraction of the image height, and the shadow, the outline and the spacing are fractions of
//! the text size. The same profile therefore gives the same mark on an image of any resolution.

use std::fmt::Write as _;

use super::font::Font;
use crate::legend::Facts;

/// Version of the drawing: part of the canonical text, so a change of the engine that moves a pixel
/// makes every stored marked file stale.
pub const ENGINE_VERSION: u32 = 1;

/// The fields the text of a watermark can use. The names are those of
/// [`CAPTION_FIELDS`](crate::CAPTION_FIELDS) without `recipe`: nothing about the reception, the
/// position of the station or an identifier.
pub const FIELDS: [&str; 6] = [
    "station",
    "satellite",
    "product",
    "channel",
    "region",
    "time",
];

/// Why the text of a watermark cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextError {
    /// A `{` with no `}` after it, or a `}` alone.
    Unbalanced,
    /// A field that is not in [`FIELDS`].
    UnknownField(String),
}

/// A piece of a parsed text.
enum Piece<'a> {
    Literal(&'a str),
    Field(&'a str),
}

/// The pieces of `text`: `{field}` is a field, `{{` and `}}` are the braces themselves.
fn pieces(text: &str) -> Result<Vec<Piece<'_>>, TextError> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find(['{', '}']) {
        found.push(Piece::Literal(&rest[..at]));
        let brace = &rest[at..=at];
        let after = &rest[at + 1..];
        if after.starts_with(brace) {
            found.push(Piece::Literal(brace));
            rest = &after[1..];
            continue;
        }
        if brace == "}" {
            return Err(TextError::Unbalanced);
        }
        let close = after.find('}').ok_or(TextError::Unbalanced)?;
        let name = &after[..close];
        if !FIELDS.contains(&name) {
            return Err(TextError::UnknownField(name.to_owned()));
        }
        found.push(Piece::Field(name));
        rest = &after[close + 1..];
    }
    found.push(Piece::Literal(rest));
    Ok(found)
}

/// Whether `text` uses the field `name`.
#[must_use]
pub fn uses_field(text: &str, name: &str) -> bool {
    pieces(text).is_ok_and(|all| {
        all.iter()
            .any(|piece| matches!(piece, Piece::Field(field) if *field == name))
    })
}

/// The lines of the text of a watermark: every field replaced by its fact (nothing when there is
/// none), control characters and repeated blanks collapsed, empty lines left out. A value is inserted
/// as it is and never read as a template.
///
/// # Errors
///
/// [`TextError`].
pub fn expand(text: &str, facts: &Facts) -> Result<Vec<String>, TextError> {
    let mut whole = String::new();
    for piece in pieces(text)? {
        match piece {
            Piece::Literal(literal) => whole.push_str(literal),
            Piece::Field(name) => {
                let value = facts.get(name).unwrap_or_default();
                whole.extend(value.chars().map(|c| if c.is_control() { ' ' } else { c }));
            }
        }
    }
    Ok(whole
        .lines()
        .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|line| !line.is_empty())
        .collect())
}

/// What the mark is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The text only.
    Text,
    /// The text and the logo.
    TextAndLogo,
    /// The logo only.
    Logo,
}

/// Horizontal place of the lines of the text among themselves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// To the left.
    Left,
    /// Centred.
    Center,
    /// To the right.
    Right,
}

/// Where the logo is, seen from the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogoPosition {
    /// To the left of the text.
    Left,
    /// To the right of the text.
    Right,
    /// Above the text.
    Above,
    /// Below the text.
    Below,
}

/// The rim of the letters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Outline {
    /// Width, as a fraction of the text size.
    pub width: f64,
    /// Colour.
    pub colour: [u8; 3],
}

/// The text of the mark.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    /// The text, with its fields.
    pub content: String,
    /// The font.
    pub font: Font,
    /// Size as a fraction of the image height; `0` for the largest size the rectangle holds.
    pub size: f64,
    /// Colour.
    pub colour: [u8; 3],
    /// Opacity, 0 to 1, of the letters and their rim.
    pub opacity: f64,
    /// Place of the lines among themselves.
    pub align: Align,
    /// Whether a line that is wider than the rectangle continues on the next one.
    pub wrap: bool,
    /// The rim of the letters.
    pub outline: Option<Outline>,
}

/// The shadow of the mark (of the letters and the logo).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// Offset to the right, as a fraction of the text size.
    pub offset_x: f64,
    /// Offset downwards.
    pub offset_y: f64,
    /// Radius of the blur.
    pub blur: f64,
    /// Colour.
    pub colour: [u8; 3],
    /// Opacity, 0 to 1.
    pub opacity: f64,
}

/// How the logo is drawn. Its pixels are given apart ([`Logo`](super::Logo)).
#[derive(Clone, Debug, PartialEq)]
pub struct LogoStyle {
    /// The checksum of the logo file: part of the canonical text.
    pub digest: String,
    /// Height, as a multiple of the height of the text; without a text the logo fills the rectangle.
    pub scale: f64,
    /// Opacity, 0 to 1.
    pub opacity: f64,
    /// Where it is, seen from the text.
    pub position: LogoPosition,
    /// The gap to the text, as a fraction of the text size.
    pub spacing: f64,
}

/// Where the mark sits in its rectangle: the fraction of the free space on its left and above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Anchor {
    /// 0 left, 1 centre, 2 right.
    pub column: u8,
    /// 0 top, 1 middle, 2 bottom.
    pub row: u8,
}

/// The rectangle the mark is drawn in, as fractions of the image.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// Left edge.
    pub x: f64,
    /// Top edge.
    pub y: f64,
    /// Width.
    pub width: f64,
    /// Height.
    pub height: f64,
    /// Where the mark sits in the rectangle.
    pub anchor: Anchor,
    /// The band along the edges the rectangle is kept out of, as a fraction of the shorter side.
    pub margin: f64,
}

/// A watermark.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    /// What it is made of.
    pub mode: Mode,
    /// The text (not drawn in the mode [`Mode::Logo`]).
    pub text: Text,
    /// The shadow.
    pub shadow: Option<Shadow>,
    /// The logo, in the modes that have one.
    pub logo: Option<LogoStyle>,
    /// Where it is.
    pub placement: Placement,
    /// Repeats the mark over the whole image with this gap, a fraction of the shorter side.
    pub repeat: Option<f64>,
}

fn colour(value: [u8; 3]) -> String {
    format!("{:02x}{:02x}{:02x}", value[0], value[1], value[2])
}

impl Profile {
    /// The canonical text of the profile: the same for two profiles that draw the same mark and
    /// different when anything visible differs. What the mode does not draw is left out. `station` is
    /// the value of the field of that name, the one fact that is not of the product; it counts only
    /// when the text uses it.
    #[must_use]
    pub fn canonical(&self, station: &str) -> String {
        let mut out = format!("swr-watermark/{ENGINE_VERSION}");
        // Writing to a string cannot fail.
        if self.mode != Mode::Logo {
            let text = &self.text;
            let _ = write!(
                out,
                "|text={:?}|font={}|size={:.6}|colour={}|opacity={:.6}|align={:?}|wrap={}",
                text.content,
                text.font.name(),
                text.size,
                colour(text.colour),
                text.opacity,
                text.align,
                text.wrap
            );
            if let Some(outline) = text.outline {
                let _ = write!(
                    out,
                    "|outline={:.6},{}",
                    outline.width,
                    colour(outline.colour)
                );
            }
            if uses_field(&text.content, "station") {
                let _ = write!(out, "|station={station:?}");
            }
        }
        if let Some(shadow) = self.shadow {
            let _ = write!(
                out,
                "|shadow={:.6},{:.6},{:.6},{},{:.6}",
                shadow.offset_x,
                shadow.offset_y,
                shadow.blur,
                colour(shadow.colour),
                shadow.opacity
            );
        }
        if self.mode != Mode::Text
            && let Some(logo) = &self.logo
        {
            let _ = write!(out, "|logo={:?},{:.6}", logo.digest, logo.opacity);
            if self.mode == Mode::TextAndLogo {
                let _ = write!(
                    out,
                    ",{:.6},{:?},{:.6}",
                    logo.scale, logo.position, logo.spacing
                );
            }
        }
        let place = &self.placement;
        let _ = write!(
            out,
            "|at={:.6},{:.6},{:.6},{:.6},{},{},{:.6}",
            place.x,
            place.y,
            place.width,
            place.height,
            place.anchor.column,
            place.anchor.row,
            place.margin
        );
        if let Some(gap) = self.repeat {
            let _ = write!(out, "|repeat={gap:.6}");
        }
        out
    }
}
