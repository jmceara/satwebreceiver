// SPDX-License-Identifier: GPL-3.0-or-later

//! The GIF graphics of NWS and EMWIN products as a source of thumbnails: the first frame of the GIF is
//! decoded (`gif`, already a dependency of the workspace), laid on its canvas and written as an
//! 8-bit RGBA PNG in memory, which the thumbnailer then reduces like any colour PNG. The stored
//! original is untouched.

use crate::thumbnail::{MAX_RAW_BYTES, MAX_SIDE, ThumbnailError, encode_png};

/// Whether `bytes` start like a GIF file.
#[must_use]
pub fn is_gif(bytes: &[u8]) -> bool {
    bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")
}

/// The first frame of the GIF `bytes` as an 8-bit RGBA PNG of the size of its canvas.
///
/// # Errors
///
/// [`ThumbnailError::Corrupt`] for a file that does not decode, [`ThumbnailError::TooLarge`] over
/// the thumbnailer's bounds.
pub fn first_frame_png(bytes: &[u8]) -> Result<Vec<u8>, ThumbnailError> {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut decoder = options
        .read_info(bytes)
        .map_err(|_| ThumbnailError::Corrupt)?;
    let (width, height) = (usize::from(decoder.width()), usize::from(decoder.height()));
    if width == 0 || height == 0 {
        return Err(ThumbnailError::Corrupt);
    }
    if u32::try_from(width.max(height)).unwrap_or(u32::MAX) > MAX_SIDE
        || width * height * 4 > MAX_RAW_BYTES
    {
        return Err(ThumbnailError::TooLarge);
    }
    let frame = decoder
        .read_next_frame()
        .map_err(|_| ThumbnailError::Corrupt)?
        .ok_or(ThumbnailError::Corrupt)?;
    let (left, top) = (usize::from(frame.left), usize::from(frame.top));
    let (frame_w, frame_h) = (usize::from(frame.width), usize::from(frame.height));
    if frame.buffer.len() < frame_w * frame_h * 4 {
        return Err(ThumbnailError::Corrupt);
    }
    // Transparent canvas; the frame is laid at its offset and clipped to the canvas.
    let row_bytes = width * 4;
    let mut scanlines = vec![0_u8; (row_bytes + 1) * height];
    for y in 0..frame_h.min(height.saturating_sub(top)) {
        let columns = frame_w.min(width.saturating_sub(left));
        let target = (top + y) * (row_bytes + 1) + 1 + left * 4;
        let source = y * frame_w * 4;
        scanlines[target..target + columns * 4]
            .copy_from_slice(&frame.buffer[source..source + columns * 4]);
    }
    let (out_w, out_h) = (u32::from(decoder.width()), u32::from(decoder.height()));
    // A picture with no transparent pixel is RGB: renditions of it are JPEG, not PNG.
    let opaque = scanlines.chunks_exact(row_bytes + 1).all(|line| {
        line[1..]
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[3] == 255)
    });
    if opaque {
        let mut rgb = Vec::with_capacity((width * 3 + 1) * height);
        for line in scanlines.chunks_exact(row_bytes + 1) {
            rgb.push(0);
            for pixel in line[1..].as_chunks::<4>().0 {
                rgb.extend_from_slice(&pixel[..3]);
            }
        }
        return Ok(encode_png(out_w, out_h, &rgb, 2));
    }
    Ok(encode_png(out_w, out_h, &scanlines, 6))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thumbnail;

    /// A 4 x 2 GIF with a two-colour palette (red, blue), left half red.
    fn sample() -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = gif::Encoder::new(&mut out, 4, 2, &[255, 0, 0, 0, 0, 255]).unwrap();
            let frame = gif::Frame {
                width: 4,
                height: 2,
                buffer: std::borrow::Cow::Owned(vec![0, 0, 1, 1, 0, 0, 1, 1]),
                ..gif::Frame::default()
            };
            encoder.write_frame(&frame).unwrap();
        }
        out
    }

    #[test]
    fn a_gif_gets_a_colour_thumbnail() {
        let gif = sample();
        assert!(is_gif(&gif));
        let png = first_frame_png(&gif).unwrap();
        let made = thumbnail::make(&png, 2).unwrap();
        assert_eq!((made.width, made.height), (2, 1));
    }

    #[test]
    fn what_is_not_a_gif_is_refused() {
        assert!(!is_gif(b"\x89PNG"));
        assert_eq!(first_frame_png(b"GIF89a"), Err(ThumbnailError::Corrupt));
    }
}
