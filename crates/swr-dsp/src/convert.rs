// SPDX-License-Identifier: GPL-3.0-or-later

//! Conversion of native sample formats into the working format `cf32` (full scale 1.0).
//!
//! The loops run over equal-length slices with one subtraction and one multiply per component and no
//! branch, so the compiler vectorizes them (NEON on ARM64, SSE2/AVX2 on `x86_64`) without
//! intrinsics or `unsafe`. Scaling:
//!
//! - `cu8` (offset binary): `x / 127.5 - 1`, so 0 → -1.0, 255 → +1.0 and the center 127.5 → 0.
//! - `cs16`: `x / 32768`, so -32768 → -1.0 and 32767 → 0.99997.
//! - `cf32`: copied unchanged.

use swr_core::{BlockMetadata, Cf32, Cs16, Cu8, Sample, SharedBlock, WritableBlock};

use crate::error::DspError;

const CU8_SCALE: f32 = 1.0 / 127.5;
const CS16_SCALE: f32 = 1.0 / 32_768.0;

/// A sample format that converts into the working format.
pub trait ToCf32: Sample {
    /// Converts `src` into the first `src.len()` samples of `dst`; returns the count written.
    fn convert(src: &[Self], dst: &mut [Cf32]) -> Result<usize, DspError>;
}

fn destination(dst: &mut [Cf32], needed: usize) -> Result<&mut [Cf32], DspError> {
    let available = dst.len();
    dst.get_mut(..needed)
        .ok_or(DspError::DestinationTooSmall { needed, available })
}

/// Converts offset-binary 8-bit samples (RTL-SDR) into `cf32`. Returns the number of samples
/// written; a destination shorter than `src` is refused and left untouched.
pub fn cu8_to_cf32(src: &[Cu8], dst: &mut [Cf32]) -> Result<usize, DspError> {
    let out = destination(dst, src.len())?;
    for (o, s) in out.iter_mut().zip(src) {
        *o = Cf32::new(
            (f32::from(s.i) - 127.5) * CU8_SCALE,
            (f32::from(s.q) - 127.5) * CU8_SCALE,
        );
    }
    Ok(src.len())
}

/// Converts signed 16-bit samples into `cf32`. Returns the number of samples written; a
/// destination shorter than `src` is refused and left untouched.
pub fn cs16_to_cf32(src: &[Cs16], dst: &mut [Cf32]) -> Result<usize, DspError> {
    let out = destination(dst, src.len())?;
    for (o, s) in out.iter_mut().zip(src) {
        *o = Cf32::new(f32::from(s.i) * CS16_SCALE, f32::from(s.q) * CS16_SCALE);
    }
    Ok(src.len())
}

impl ToCf32 for Cu8 {
    fn convert(src: &[Self], dst: &mut [Cf32]) -> Result<usize, DspError> {
        cu8_to_cf32(src, dst)
    }
}

impl ToCf32 for Cs16 {
    fn convert(src: &[Self], dst: &mut [Cf32]) -> Result<usize, DspError> {
        cs16_to_cf32(src, dst)
    }
}

impl ToCf32 for Cf32 {
    fn convert(src: &[Self], dst: &mut [Cf32]) -> Result<usize, DspError> {
        destination(dst, src.len())?.copy_from_slice(src);
        Ok(src.len())
    }
}

/// Converts a shared native block into a working-format block: samples, length and metadata.
/// Returns the number of samples written; on error the destination is left empty.
pub fn convert_block<S: ToCf32>(
    src: &SharedBlock<S>,
    dst: &mut WritableBlock<Cf32>,
) -> Result<usize, DspError> {
    let reader = src.read();
    let mut writer = dst.write();
    match S::convert(reader.samples(), writer.buffer_mut()) {
        Ok(written) => {
            *writer.metadata_mut() = *reader.metadata();
            // `convert` checked that `written` fits the destination buffer.
            let _ = writer.set_len(written);
            Ok(written)
        }
        Err(error) => {
            *writer.metadata_mut() = BlockMetadata::default();
            // Length 0 is always within capacity.
            let _ = writer.set_len(0);
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use swr_core::BlockPool;

    #[test]
    fn cu8_maps_the_extremes_and_the_center() {
        let src = [Cu8 { i: 0, q: 255 }, Cu8 { i: 127, q: 128 }];
        let mut dst = [Cf32::default(); 2];
        assert_eq!(cu8_to_cf32(&src, &mut dst), Ok(2));
        assert!((dst[0].re + 1.0).abs() < 1e-6);
        assert!((dst[0].im - 1.0).abs() < 1e-6);
        assert!((dst[1].re + 1.0 / 255.0).abs() < 1e-6);
        assert!((dst[1].im - 1.0 / 255.0).abs() < 1e-6);
    }

    #[test]
    fn cu8_matches_the_reference_formula_for_every_value() {
        let src: Vec<Cu8> = (0..=255u8).map(|v| Cu8 { i: v, q: 255 - v }).collect();
        let mut dst = vec![Cf32::default(); src.len() + 1];
        assert_eq!(cu8_to_cf32(&src, &mut dst), Ok(src.len()));
        assert_eq!(dst[src.len()], Cf32::default());
        for (s, d) in src.iter().zip(&dst) {
            assert!(d.re.abs() <= 1.0 + 1e-6 && d.im.abs() <= 1.0 + 1e-6);
            assert!((d.re - (f32::from(s.i) - 127.5) / 127.5).abs() < 1e-6);
            assert!((d.im - (f32::from(s.q) - 127.5) / 127.5).abs() < 1e-6);
        }
    }

    #[test]
    fn cs16_maps_the_extremes_and_zero() {
        let src = [
            Cs16 {
                i: i16::MIN,
                q: i16::MAX,
            },
            Cs16 { i: 0, q: -16_384 },
        ];
        let mut dst = [Cf32::default(); 2];
        assert_eq!(cs16_to_cf32(&src, &mut dst), Ok(2));
        assert_eq!(dst[0], Cf32::new(-1.0, 32_767.0 / 32_768.0));
        assert_eq!(dst[1], Cf32::new(0.0, -0.5));
    }

    #[test]
    fn cs16_matches_the_reference_formula_for_every_value() {
        let src: Vec<Cs16> = (i16::MIN..=i16::MAX)
            .map(|v| Cs16 {
                i: v,
                q: v.wrapping_neg(),
            })
            .collect();
        let mut dst = vec![Cf32::default(); src.len() + 1];
        assert_eq!(cs16_to_cf32(&src, &mut dst), Ok(src.len()));
        assert_eq!(dst[src.len()], Cf32::default());
        for (s, d) in src.iter().zip(&dst) {
            assert!((-1.0..1.0).contains(&d.re) && (-1.0..1.0).contains(&d.im));
            assert_eq!(d.re, f32::from(s.i) / 32_768.0);
            assert_eq!(d.im, f32::from(s.q) / 32_768.0);
        }
    }

    #[test]
    fn cf32_is_copied_unchanged() {
        let src = [Cf32::new(0.1, -0.2), Cf32::new(3.0, 4.0)];
        let mut dst = [Cf32::default(); 3];
        assert_eq!(Cf32::convert(&src, &mut dst), Ok(2));
        assert_eq!(&dst[..2], &src);
    }

    #[test]
    fn a_short_destination_is_refused_and_left_untouched() {
        let src = [Cs16 { i: 1, q: 1 }; 3];
        let mut dst = [Cf32::new(9.0, 9.0); 2];
        assert_eq!(
            cs16_to_cf32(&src, &mut dst),
            Err(DspError::DestinationTooSmall {
                needed: 3,
                available: 2
            })
        );
        assert_eq!(dst, [Cf32::new(9.0, 9.0); 2]);
        assert!(cu8_to_cf32(&[Cu8::default(); 3], &mut dst).is_err());
        assert!(Cf32::convert(&[Cf32::default(); 3], &mut dst).is_err());
    }

    #[test]
    fn blocks_carry_samples_and_metadata_into_the_working_format() {
        let native = BlockPool::<Cu8>::new(1, 4).unwrap();
        let working = BlockPool::<Cf32>::new(1, 4).unwrap();
        let mut block = native.try_acquire().unwrap();
        {
            let mut writer = block.write();
            writer.copy_from(&[Cu8 { i: 255, q: 0 }; 3]).unwrap();
            writer.metadata_mut().sequence = 11;
            writer.metadata_mut().center_frequency_hz = 1_694_100_000;
            writer.metadata_mut().discontinuity = true;
        }
        let shared = block.freeze();
        let mut out = working.try_acquire().unwrap();
        assert_eq!(convert_block(&shared, &mut out), Ok(3));
        let out = out.freeze();
        assert_eq!(out.len(), 3);
        for sample in out.read().samples() {
            assert!((sample.re - 1.0).abs() < 1e-6 && (sample.im + 1.0).abs() < 1e-6);
        }
        assert_eq!(out.metadata(), shared.metadata());
    }

    #[test]
    fn a_block_larger_than_the_destination_leaves_it_empty() {
        let native = BlockPool::<Cs16>::new(1, 8).unwrap();
        let working = BlockPool::<Cf32>::new(1, 4).unwrap();
        let mut block = native.try_acquire().unwrap();
        block.write().copy_from(&[Cs16::default(); 8]).unwrap();
        let shared = block.freeze();
        let mut out = working.try_acquire().unwrap();
        assert!(convert_block(&shared, &mut out).is_err());
        assert!(out.freeze().is_empty());
    }
}
