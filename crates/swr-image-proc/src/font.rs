// SPDX-License-Identifier: GPL-3.0-or-later

//! The font of the annotation band (task 248): a 5 x 7 pixel bitmap font drawn for this project (an
//! original work, released with it under GPL-3.0-or-later; see `docs/compliance/licensing.md`). It
//! covers printable ASCII, the degree sign and the accented letters of Portuguese, Spanish, French
//! and German (an accent is a mark drawn above, or the cedilla below, the base letter); any other
//! character is drawn as `?`. A bitmap font needs no rasterizer and no dependency, and the same
//! octets come out on every platform.
//!
//! A glyph is seven rows of five bits (bit 4 is the leftmost pixel). A text line is 11 units high
//! (two for the marks above, seven for the letters, two of space) and a character is 6 units wide.

/// Width of a character cell in units, including the space to the next one.
pub const ADVANCE: i32 = 6;
/// Height of a text line in units.
pub const LINE: i32 = 11;
/// Units reserved above the letters for the marks of an accent.
pub const ABOVE: i32 = 2;
/// Rows of a glyph.
pub const ROWS: i32 = 7;

/// A mark drawn on a letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// None.
    None,
    /// An acute accent.
    Acute,
    /// A grave accent.
    Grave,
    /// A circumflex.
    Circumflex,
    /// A tilde.
    Tilde,
    /// A diaeresis.
    Diaeresis,
    /// A cedilla below the letter.
    Cedilla,
}

/// A glyph: the rows of the letter and its mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Glyph {
    /// Seven rows of five bits.
    pub rows: [u8; 7],
    /// The mark.
    pub mark: Mark,
}

/// The rows of the printable ASCII characters from the space (0x20) to `~` (0x7e).
const ASCII: [[u8; 7]; 95] = [
    [0, 0, 0, 0, 0, 0, 0],            // space
    [4, 4, 4, 4, 4, 0, 4],            // !
    [10, 10, 10, 0, 0, 0, 0],         // "
    [10, 10, 31, 10, 31, 10, 10],     // #
    [4, 15, 20, 14, 5, 30, 4],        // $
    [24, 25, 2, 4, 8, 19, 3],         // %
    [12, 18, 20, 8, 21, 18, 13],      // &
    [4, 4, 8, 0, 0, 0, 0],            // '
    [2, 4, 8, 8, 8, 4, 2],            // (
    [8, 4, 2, 2, 2, 4, 8],            // )
    [0, 4, 21, 14, 21, 4, 0],         // *
    [0, 4, 4, 31, 4, 4, 0],           // +
    [0, 0, 0, 0, 12, 4, 8],           // ,
    [0, 0, 0, 31, 0, 0, 0],           // -
    [0, 0, 0, 0, 0, 12, 12],          // .
    [0, 1, 2, 4, 8, 16, 0],           // /
    [14, 17, 19, 21, 25, 17, 14],     // 0
    [4, 12, 4, 4, 4, 4, 14],          // 1
    [14, 17, 1, 2, 4, 8, 31],         // 2
    [31, 2, 4, 2, 1, 17, 14],         // 3
    [2, 6, 10, 18, 31, 2, 2],         // 4
    [31, 16, 30, 1, 1, 17, 14],       // 5
    [6, 8, 16, 30, 17, 17, 14],       // 6
    [31, 1, 2, 4, 8, 8, 8],           // 7
    [14, 17, 17, 14, 17, 17, 14],     // 8
    [14, 17, 17, 15, 1, 2, 12],       // 9
    [0, 12, 12, 0, 12, 12, 0],        // :
    [0, 12, 12, 0, 12, 4, 8],         // ;
    [2, 4, 8, 16, 8, 4, 2],           // <
    [0, 0, 31, 0, 31, 0, 0],          // =
    [8, 4, 2, 1, 2, 4, 8],            // >
    [14, 17, 1, 2, 4, 0, 4],          // ?
    [14, 17, 23, 21, 23, 16, 14],     // @
    [14, 17, 17, 31, 17, 17, 17],     // A
    [30, 17, 17, 30, 17, 17, 30],     // B
    [14, 17, 16, 16, 16, 17, 14],     // C
    [30, 17, 17, 17, 17, 17, 30],     // D
    [31, 16, 16, 30, 16, 16, 31],     // E
    [31, 16, 16, 30, 16, 16, 16],     // F
    [14, 17, 16, 23, 17, 17, 15],     // G
    [17, 17, 17, 31, 17, 17, 17],     // H
    [14, 4, 4, 4, 4, 4, 14],          // I
    [7, 2, 2, 2, 2, 18, 12],          // J
    [17, 18, 20, 24, 20, 18, 17],     // K
    [16, 16, 16, 16, 16, 16, 31],     // L
    [17, 27, 21, 21, 17, 17, 17],     // M
    [17, 17, 25, 21, 19, 17, 17],     // N
    [14, 17, 17, 17, 17, 17, 14],     // O
    [30, 17, 17, 30, 16, 16, 16],     // P
    [14, 17, 17, 17, 21, 18, 13],     // Q
    [30, 17, 17, 30, 20, 18, 17],     // R
    [15, 16, 16, 14, 1, 1, 30],       // S
    [31, 4, 4, 4, 4, 4, 4],           // T
    [17, 17, 17, 17, 17, 17, 14],     // U
    [17, 17, 17, 17, 17, 10, 4],      // V
    [17, 17, 17, 21, 21, 27, 17],     // W
    [17, 17, 10, 4, 10, 17, 17],      // X
    [17, 17, 10, 4, 4, 4, 4],         // Y
    [31, 1, 2, 4, 8, 16, 31],         // Z
    [14, 8, 8, 8, 8, 8, 14],          // [
    [0, 16, 8, 4, 2, 1, 0],           // \
    [14, 2, 2, 2, 2, 2, 14],          // ]
    [4, 10, 17, 0, 0, 0, 0],          // ^
    [0, 0, 0, 0, 0, 0, 31],           // _
    [8, 4, 2, 0, 0, 0, 0],            // `
    [0, 0, 14, 1, 15, 17, 15],        // a
    [16, 16, 22, 25, 17, 17, 30],     // b
    [0, 0, 14, 16, 16, 17, 14],       // c
    [1, 1, 13, 19, 17, 17, 15],       // d
    [0, 0, 14, 17, 31, 16, 14],       // e
    [6, 9, 8, 28, 8, 8, 8],           // f
    [0, 15, 17, 17, 15, 1, 14],       // g
    [16, 16, 22, 25, 17, 17, 17],     // h
    [4, 0, 12, 4, 4, 4, 14],          // i
    [2, 0, 6, 2, 2, 18, 12],          // j
    [16, 16, 18, 20, 24, 20, 18],     // k
    [12, 4, 4, 4, 4, 4, 14],          // l
    [0, 0, 26, 21, 21, 17, 17],       // m
    [0, 0, 22, 25, 17, 17, 17],       // n
    [0, 0, 14, 17, 17, 17, 14],       // o
    [0, 30, 17, 17, 30, 16, 16],      // p
    [0, 13, 19, 19, 15, 1, 1],        // q
    [0, 0, 22, 25, 16, 16, 16],       // r
    [0, 0, 15, 16, 14, 1, 30],        // s
    [8, 8, 28, 8, 8, 9, 6],           // t
    [0, 0, 17, 17, 17, 19, 13],       // u
    [0, 0, 17, 17, 17, 10, 4],        // v
    [0, 0, 17, 17, 21, 21, 10],       // w
    [0, 0, 17, 10, 4, 10, 17],        // x
    [0, 17, 17, 17, 15, 1, 14],       // y
    [0, 0, 31, 2, 4, 8, 31],          // z
    [2, 4, 4, 8, 4, 4, 2],            // {
    [4, 4, 4, 4, 4, 4, 4],            // |
    [8, 4, 4, 2, 4, 4, 8],            // }
    [0, 0, 8, 21, 2, 0, 0],           // ~
];

/// The degree sign.
const DEGREE: [u8; 7] = [6, 9, 9, 6, 0, 0, 0];

/// The accented letters: the character, its base letter and its mark.
const ACCENTED: &[(char, char, Mark)] = &[
    ('á', 'a', Mark::Acute), ('à', 'a', Mark::Grave), ('â', 'a', Mark::Circumflex),
    ('ã', 'a', Mark::Tilde), ('ä', 'a', Mark::Diaeresis),
    ('é', 'e', Mark::Acute), ('è', 'e', Mark::Grave), ('ê', 'e', Mark::Circumflex),
    ('ë', 'e', Mark::Diaeresis),
    ('í', 'i', Mark::Acute), ('ì', 'i', Mark::Grave), ('î', 'i', Mark::Circumflex),
    ('ï', 'i', Mark::Diaeresis),
    ('ó', 'o', Mark::Acute), ('ò', 'o', Mark::Grave), ('ô', 'o', Mark::Circumflex),
    ('õ', 'o', Mark::Tilde), ('ö', 'o', Mark::Diaeresis),
    ('ú', 'u', Mark::Acute), ('ù', 'u', Mark::Grave), ('û', 'u', Mark::Circumflex),
    ('ü', 'u', Mark::Diaeresis),
    ('ç', 'c', Mark::Cedilla), ('ñ', 'n', Mark::Tilde),
    ('Á', 'A', Mark::Acute), ('À', 'A', Mark::Grave), ('Â', 'A', Mark::Circumflex),
    ('Ã', 'A', Mark::Tilde), ('Ä', 'A', Mark::Diaeresis),
    ('É', 'E', Mark::Acute), ('È', 'E', Mark::Grave), ('Ê', 'E', Mark::Circumflex),
    ('Ë', 'E', Mark::Diaeresis),
    ('Í', 'I', Mark::Acute), ('Ì', 'I', Mark::Grave), ('Î', 'I', Mark::Circumflex),
    ('Ï', 'I', Mark::Diaeresis),
    ('Ó', 'O', Mark::Acute), ('Ò', 'O', Mark::Grave), ('Ô', 'O', Mark::Circumflex),
    ('Õ', 'O', Mark::Tilde), ('Ö', 'O', Mark::Diaeresis),
    ('Ú', 'U', Mark::Acute), ('Ù', 'U', Mark::Grave), ('Û', 'U', Mark::Circumflex),
    ('Ü', 'U', Mark::Diaeresis),
    ('Ç', 'C', Mark::Cedilla), ('Ñ', 'N', Mark::Tilde),
];

fn ascii(c: char) -> [u8; 7] {
    let index = (c as usize).wrapping_sub(0x20);
    ASCII.get(index).copied().unwrap_or(ASCII[usize::from(b'?' - 0x20)])
}

/// The glyph of `c`: its own, a base letter with a mark, or `?`.
#[must_use]
pub fn glyph(c: char) -> Glyph {
    let c = match c {
        '\u{2013}' | '\u{2014}' | '\u{2212}' => '-',
        '\u{b7}' | '\u{2022}' => '*',
        other => other,
    };
    if c == '\u{b0}' {
        return Glyph { rows: DEGREE, mark: Mark::None };
    }
    if c.is_ascii() && !c.is_ascii_control() {
        return Glyph { rows: ascii(c), mark: Mark::None };
    }
    if let Some(&(_, base, mark)) = ACCENTED.iter().find(|(accented, _, _)| *accented == c) {
        return Glyph { rows: ascii(base), mark };
    }
    Glyph { rows: ascii('?'), mark: Mark::None }
}

/// The pixels of a mark as `(column, row)` with the first row of the letter at 0 (marks above
/// have negative rows; the cedilla is below the last row).
#[must_use]
pub fn mark_pixels(mark: Mark) -> &'static [(i32, i32)] {
    match mark {
        Mark::None => &[],
        Mark::Acute => &[(3, -2), (2, -1)],
        Mark::Grave => &[(1, -2), (2, -1)],
        Mark::Circumflex => &[(2, -2), (1, -1), (3, -1)],
        Mark::Tilde => &[(0, -1), (1, -2), (2, -1), (3, -2), (4, -1)],
        Mark::Diaeresis => &[(1, -1), (3, -1)],
        Mark::Cedilla => &[(2, 7), (1, 8)],
    }
}

/// The width of `text` in units.
#[must_use]
pub fn text_width(text: &str) -> i32 {
    i32::try_from(text.chars().count()).unwrap_or(i32::MAX / ADVANCE) * ADVANCE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_printable_ascii_character_has_pixels_except_the_space() {
        for code in 0x21_u8..0x7f {
            let g = glyph(char::from(code));
            assert!(g.rows.iter().any(|&r| r != 0), "{code}");
            assert!(g.rows.iter().all(|&r| r < 32), "{code}");
        }
        assert_eq!(glyph(' ').rows, [0; 7]);
    }

    #[test]
    fn digits_are_all_different() {
        let rows: Vec<_> = ('0'..='9').map(|c| glyph(c).rows).collect();
        for (i, a) in rows.iter().enumerate() {
            for b in &rows[i + 1..] {
                assert_ne!(a, b);
            }
        }
    }

    #[test]
    fn accented_letters_are_their_base_letter_with_a_mark() {
        let (a, ã) = (glyph('a'), glyph('ã'));
        assert_eq!(a.rows, ã.rows);
        assert_eq!(ã.mark, Mark::Tilde);
        assert_eq!(glyph('ç').mark, Mark::Cedilla);
        assert_eq!(glyph('\u{b0}').rows, DEGREE);
        assert_eq!(glyph('\u{4e2d}'), glyph('?'));
    }

    #[test]
    fn width_counts_characters() {
        assert_eq!(text_width("238 K"), 30);
        assert_eq!(text_width("\u{b0}C"), 12);
    }
}
