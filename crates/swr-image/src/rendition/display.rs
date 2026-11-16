// SPDX-License-Identifier: GPL-3.0-or-later

//! The display mapping of a rendition (task 219): a sample of the image, at the bit depth it was
//! transmitted with, becomes the 8-bit value a screen shows. More than 8 significant bits keep the
//! most significant 8 (`value >> (bits - 8)`); 8 bits are unchanged; fewer than 8 are spread over the
//! range. There is no contrast stretch: enhancement is a later phase, and a rendition shows the
//! image as it was received.

/// The 8-bit display value of `value`, a sample of `bits` significant bits (1 to 16). A value above
/// what `bits` can hold shows as white.
#[must_use]
pub fn to_eight_bits(value: u32, bits: u8) -> u8 {
    let bits = bits.clamp(1, 16);
    let mapped = match bits {
        9..=16 => value >> (bits - 8),
        8 => value,
        _ => {
            let full = (1_u32 << bits) - 1;
            (value.min(full) * 255 + full / 2) / full
        }
    };
    u8::try_from(mapped.min(255)).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_and_twelve_bit_values_keep_their_most_significant_eight_bits() {
        assert_eq!(to_eight_bits(0, 10), 0);
        assert_eq!(to_eight_bits(3, 10), 0);
        assert_eq!(to_eight_bits(4, 10), 1);
        assert_eq!(to_eight_bits(511, 10), 127);
        assert_eq!(to_eight_bits(512, 10), 128);
        assert_eq!(to_eight_bits(1023, 10), 255);
        assert_eq!(to_eight_bits(0, 12), 0);
        assert_eq!(to_eight_bits(15, 12), 0);
        assert_eq!(to_eight_bits(16, 12), 1);
        assert_eq!(to_eight_bits(2048, 12), 128);
        assert_eq!(to_eight_bits(4095, 12), 255);
        assert_eq!(to_eight_bits(65_535, 16), 255);
        assert_eq!(to_eight_bits(256, 16), 1);
    }

    #[test]
    fn eight_bit_values_are_unchanged() {
        for value in 0..=255_u32 {
            assert_eq!(u32::from(to_eight_bits(value, 8)), value);
        }
    }

    #[test]
    fn fewer_than_eight_bits_fill_the_range() {
        assert_eq!([to_eight_bits(0, 1), to_eight_bits(1, 1)], [0, 255]);
        assert_eq!([0, 1, 2, 3].map(|v| to_eight_bits(v, 2)), [0, 85, 170, 255]);
        assert_eq!(to_eight_bits(15, 4), 255);
        assert_eq!(to_eight_bits(8, 4), 136);
    }

    #[test]
    fn a_value_over_the_significant_bits_is_white_never_a_wrapped_value() {
        // A 10-bit image in a 16-bit container with a stray larger value.
        assert_eq!(to_eight_bits(1024, 10), 255);
        assert_eq!(to_eight_bits(65_535, 10), 255);
        assert_eq!(to_eight_bits(9, 2), 255);
    }
}
