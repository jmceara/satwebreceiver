// SPDX-License-Identifier: GPL-3.0-or-later

//! The fonts of the watermark: Sora and `JetBrains` Mono (SIL Open Font License 1.1, the fonts of the
//! interface), regular and bold, each in two files (Latin and extended Latin). A character neither
//! file has is drawn as a question mark. No font is read from the disk or uploaded.

use ab_glyph::{Font as _, FontRef, Glyph, GlyphId, PxScale, ScaleFont as _, point};

/// A font of the watermark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    /// Sora.
    Sora,
    /// Sora, bold.
    SoraBold,
    /// `JetBrains` Mono.
    JetBrainsMono,
    /// `JetBrains` Mono, bold.
    JetBrainsMonoBold,
}

/// The families, by the name the configuration uses.
pub const FAMILIES: [&str; 2] = ["sora", "jetbrainsMono"];

/// Baseline to baseline distance, as a fraction of the text size.
const LINE_HEIGHT: f32 = 1.25;

impl Font {
    /// The font of `family` ([`FAMILIES`]) in this weight.
    #[must_use]
    pub fn of(family: &str, bold: bool) -> Option<Self> {
        match (family, bold) {
            ("sora", false) => Some(Self::Sora),
            ("sora", true) => Some(Self::SoraBold),
            ("jetbrainsMono", false) => Some(Self::JetBrainsMono),
            ("jetbrainsMono", true) => Some(Self::JetBrainsMonoBold),
            _ => None,
        }
    }

    /// Stable name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Sora => "sora",
            Self::SoraBold => "sora-bold",
            Self::JetBrainsMono => "jetbrains-mono",
            Self::JetBrainsMonoBold => "jetbrains-mono-bold",
        }
    }

    fn files(self) -> [&'static [u8]; 2] {
        match self {
            Self::Sora => [
                include_bytes!("../../assets/fonts/sora-latin-regular.ttf"),
                include_bytes!("../../assets/fonts/sora-latin-ext-regular.ttf"),
            ],
            Self::SoraBold => [
                include_bytes!("../../assets/fonts/sora-latin-bold.ttf"),
                include_bytes!("../../assets/fonts/sora-latin-ext-bold.ttf"),
            ],
            Self::JetBrainsMono => [
                include_bytes!("../../assets/fonts/jetbrains-mono-latin-regular.ttf"),
                include_bytes!("../../assets/fonts/jetbrains-mono-latin-ext-regular.ttf"),
            ],
            Self::JetBrainsMonoBold => [
                include_bytes!("../../assets/fonts/jetbrains-mono-latin-bold.ttf"),
                include_bytes!("../../assets/fonts/jetbrains-mono-latin-ext-bold.ttf"),
            ],
        }
    }

    /// The font read from the files of the build; `None` only if a file were damaged, which a test
    /// excludes.
    pub(super) fn open(self) -> Option<Face> {
        let [main, extended] = self.files();
        Some(Face {
            files: [
                FontRef::try_from_slice(main).ok()?,
                FontRef::try_from_slice(extended).ok()?,
            ],
        })
    }
}

/// An open font. Every length it gives is a fraction of the text size.
pub(super) struct Face {
    files: [FontRef<'static>; 2],
}

/// The lines of a text as they are drawn, with their widths.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Block {
    pub(super) lines: Vec<(String, f32)>,
    pub(super) width: f32,
    pub(super) height: f32,
}

impl Face {
    fn glyph(&self, c: char) -> (&FontRef<'static>, GlyphId) {
        let find = |c| {
            self.files
                .iter()
                .map(|font| (font, font.glyph_id(c)))
                .find(|(_, id)| id.0 != 0)
        };
        find(c)
            .or_else(|| find('?'))
            .unwrap_or((&self.files[0], GlyphId(0)))
    }

    /// The scale that makes the em square `size` pixels.
    fn scale(font: &FontRef<'static>, size: f32) -> PxScale {
        let em = font.units_per_em().unwrap_or(1000.0);
        PxScale::from(size * font.height_unscaled() / em)
    }

    fn width(&self, text: &str) -> f32 {
        text.chars()
            .map(|c| {
                let (font, id) = self.glyph(c);
                font.as_scaled(Self::scale(font, 1.0)).h_advance(id)
            })
            .sum()
    }

    /// The distances of the top and the bottom of a line from its baseline.
    fn extent(&self) -> (f32, f32) {
        let font = &self.files[0];
        let scaled = font.as_scaled(Self::scale(font, 1.0));
        (scaled.ascent(), -scaled.descent())
    }

    /// `lines` laid out in at most `limit` of width when it is given: a line that is wider continues
    /// on the next one, broken at blanks (a word alone is never broken).
    pub(super) fn layout(&self, lines: &[String], limit: Option<f32>) -> Block {
        let mut out: Vec<(String, f32)> = Vec::new();
        for line in lines {
            let whole = self.width(line);
            let Some(limit) = limit.filter(|limit| whole > *limit) else {
                out.push((line.clone(), whole));
                continue;
            };
            let mut current = String::new();
            for word in line.split(' ') {
                let candidate = if current.is_empty() {
                    word.to_owned()
                } else {
                    format!("{current} {word}")
                };
                if !current.is_empty() && self.width(&candidate) > limit {
                    let width = self.width(&current);
                    out.push((std::mem::replace(&mut current, word.to_owned()), width));
                } else {
                    current = candidate;
                }
            }
            let width = self.width(&current);
            out.push((current, width));
        }
        let (ascent, descent) = self.extent();
        let steps = u16::try_from(out.len().saturating_sub(1)).unwrap_or(u16::MAX);
        let height = if out.is_empty() {
            0.0
        } else {
            ascent + descent + f32::from(steps) * LINE_HEIGHT
        };
        let width = out.iter().map(|(_, width)| *width).fold(0.0, f32::max);
        Block {
            lines: out,
            width,
            height,
        }
    }

    /// Draws `block` at `size` pixels with its top left corner at `origin`: `put(x, y, coverage)`
    /// for every pixel a letter touches. `slack` is the part of the free space of a line that goes
    /// on its left.
    pub(super) fn draw(
        &self,
        block: &Block,
        size: f32,
        origin: (f32, f32),
        slack: f32,
        mut put: impl FnMut(i32, i32, f32),
    ) {
        let (ascent, _) = self.extent();
        let mut baseline = origin.1 + ascent * size;
        for (line, width) in &block.lines {
            let mut x = origin.0 + (block.width - width) * slack * size;
            for c in line.chars() {
                let (font, id) = self.glyph(c);
                let scale = Self::scale(font, size);
                let glyph = Glyph {
                    id,
                    scale,
                    position: point(x, baseline),
                };
                if let Some(outlined) = font.outline_glyph(glyph) {
                    let bounds = outlined.px_bounds();
                    #[allow(clippy::cast_possible_truncation)] // Whole pixels of a bounded layer.
                    let (left, top) = (bounds.min.x as i32, bounds.min.y as i32);
                    outlined.draw(|dx, dy, coverage| {
                        put(
                            left.saturating_add_unsigned(dx),
                            top.saturating_add_unsigned(dy),
                            coverage,
                        );
                    });
                }
                x += font.as_scaled(scale).h_advance(id);
            }
            baseline += LINE_HEIGHT * size;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Font; 4] = [
        Font::Sora,
        Font::SoraBold,
        Font::JetBrainsMono,
        Font::JetBrainsMonoBold,
    ];

    #[test]
    fn every_font_of_the_build_opens_and_has_the_latin_letters() {
        for font in ALL {
            let face = font.open().unwrap();
            let question = face.glyph('?').1;
            for c in "ABCxyz0189 ãçéíõúÃÇ°©-–:/".chars() {
                let (_, id) = face.glyph(c);
                assert!(id.0 != 0 && id != question, "{} {c:?}", font.name());
            }
            // From the second file, and a character no file has.
            assert!(std::ptr::eq(face.glyph('ł').0, &raw const face.files[1]));
            assert_eq!(face.glyph('漢').1, question);
        }
        for family in FAMILIES {
            assert_ne!(Font::of(family, false), Font::of(family, true));
            assert!(Font::of(family, true).is_some());
        }
        assert_eq!(Font::of("arial", false), None);
    }

    #[test]
    fn a_line_wraps_at_blanks_and_a_word_is_never_broken() {
        let face = Font::JetBrainsMono.open().unwrap();
        let one = face.width("a");
        let lines = ["aaa bbb ccc".to_owned(), "x".to_owned()];
        let texts = |block: &Block| {
            block
                .lines
                .iter()
                .map(|(line, _)| line.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(texts(&face.layout(&lines, None)), ["aaa bbb ccc", "x"]);
        let wrapped = face.layout(&lines, Some(one * 7.5));
        assert_eq!(texts(&wrapped), ["aaa bbb", "ccc", "x"]);
        assert!((wrapped.width - one * 7.0).abs() < 1e-3);
        let narrow = face.layout(&lines, Some(one));
        assert_eq!(texts(&narrow), ["aaa", "bbb", "ccc", "x"]);
        assert!(narrow.width > one);
        assert!(narrow.height > wrapped.height);
    }
}
