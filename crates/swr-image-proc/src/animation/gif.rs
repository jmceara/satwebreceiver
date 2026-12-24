// SPDX-License-Identifier: GPL-3.0-or-later

//! The animated GIF writer (task 222), over the `gif` crate: a global palette, every frame the
//! whole picture, an infinite loop, and the delay of a frame from the speed. The bytes written are
//! counted so a caller can stop an export that grows past its limit between two frames.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use gif::{DisposalMethod, Encoder, EncodingError, Frame, Repeat};

use super::palette::Palette;

/// Why an animation could not be written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AnimationError {
    /// The destination failed.
    Io(std::io::ErrorKind),
    /// The picture does not fit a GIF (a side over 65 535 pixels) or a frame has the wrong size.
    InvalidFrame,
    /// The output grew past the limit.
    TooLarge,
    /// The job was cancelled.
    Cancelled,
    /// An external encoder took longer than its limit and was stopped.
    TimedOut,
    /// The encoder refused the frame.
    Encoder(String),
}

impl From<EncodingError> for AnimationError {
    fn from(error: EncodingError) -> Self {
        match error {
            EncodingError::Io(error) => Self::Io(error.kind()),
            other => Self::Encoder(other.to_string()),
        }
    }
}

/// The delay of one frame in hundredths of a second for `fps` frames per second: at least 2, the
/// smallest delay browsers keep (a delay of 0 or 1 is shown as 10).
#[must_use]
pub fn frame_delay_centiseconds(fps: u32) -> u16 {
    let fps = fps.max(1);
    let value = (100 + fps / 2) / fps;
    u16::try_from(value.max(2)).unwrap_or(u16::MAX)
}

struct Counting<W> {
    inner: W,
    written: Arc<AtomicU64>,
}

impl<W: Write> Write for Counting<W> {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let count = self.inner.write(buffer)?;
        self.written.fetch_add(count as u64, Ordering::Relaxed);
        Ok(count)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Writes the frames of one animated GIF.
pub struct GifWriter<W: Write> {
    encoder: Encoder<Counting<W>>,
    width: u16,
    height: u16,
    delay: u16,
    written: Arc<AtomicU64>,
}

impl<W: Write> GifWriter<W> {
    /// Starts a GIF of `width` x `height` pixels with the global `palette`, looping forever, whose
    /// frames last `1 / fps` second.
    ///
    /// # Errors
    ///
    /// [`AnimationError`]: a side is 0 or over 65 535 pixels, or the destination failed.
    pub fn new(
        destination: W,
        width: u32,
        height: u32,
        palette: &Palette,
        fps: u32,
    ) -> Result<Self, AnimationError> {
        let (Ok(width), Ok(height)) = (u16::try_from(width), u16::try_from(height)) else {
            return Err(AnimationError::InvalidFrame);
        };
        if width == 0 || height == 0 {
            return Err(AnimationError::InvalidFrame);
        }
        let written = Arc::new(AtomicU64::new(0));
        let counting = Counting {
            inner: destination,
            written: Arc::clone(&written),
        };
        let mut encoder = Encoder::new(counting, width, height, &palette.rgb_table())?;
        encoder.set_repeat(Repeat::Infinite)?;
        Ok(Self {
            encoder,
            width,
            height,
            delay: frame_delay_centiseconds(fps),
            written,
        })
    }

    /// Octets written so far.
    #[must_use]
    pub fn bytes_written(&self) -> u64 {
        self.written.load(Ordering::Relaxed)
    }

    /// Writes one frame of palette indices (`width * height`), held for the delay of the speed
    /// plus `extra_ms` (the hold of the last frame).
    ///
    /// # Errors
    ///
    /// [`AnimationError`].
    pub fn write_frame(&mut self, indices: &[u8], extra_ms: u32) -> Result<(), AnimationError> {
        let extra = u16::try_from(extra_ms.div_ceil(10)).unwrap_or(u16::MAX);
        self.write_frame_delay(indices, self.delay.saturating_add(extra))
    }

    /// Writes one frame of palette indices (`width * height`) held for `delay` hundredths of a
    /// second: for a copy of an animation whose frames have each their own time (task 395).
    ///
    /// # Errors
    ///
    /// [`AnimationError`].
    pub fn write_frame_delay(&mut self, indices: &[u8], delay: u16) -> Result<(), AnimationError> {
        if indices.len() != usize::from(self.width) * usize::from(self.height) {
            return Err(AnimationError::InvalidFrame);
        }
        let frame = Frame {
            delay,
            dispose: DisposalMethod::Keep,
            width: self.width,
            height: self.height,
            buffer: std::borrow::Cow::Borrowed(indices),
            ..Frame::default()
        };
        self.encoder.write_frame(&frame)?;
        Ok(())
    }

    /// Writes the trailer and returns the destination.
    ///
    /// # Errors
    ///
    /// [`AnimationError`].
    pub fn finish(self) -> Result<W, AnimationError> {
        Ok(self.encoder.into_inner()?.inner)
    }
}

#[cfg(test)]
mod tests {
    use gif::{ColorOutput, DecodeOptions};

    use super::*;
    use crate::animation::palette::Histogram;

    #[test]
    fn the_delay_follows_the_speed_with_a_floor() {
        assert_eq!(frame_delay_centiseconds(1), 100);
        assert_eq!(frame_delay_centiseconds(4), 25);
        assert_eq!(frame_delay_centiseconds(8), 13);
        assert_eq!(frame_delay_centiseconds(20), 5);
        assert_eq!(frame_delay_centiseconds(100), 2);
    }

    #[test]
    fn three_gray_frames_decode_back_with_their_delays_and_pixels() {
        let (width, height) = (16u32, 8u32);
        let frames: Vec<Vec<u8>> = (0..3u8)
            .map(|n| {
                (0..width * height)
                    .map(|i| u8::try_from(i).unwrap().wrapping_add(n * 40))
                    .collect()
            })
            .collect();
        let mut writer = GifWriter::new(Vec::new(), width, height, &Palette::gray(), 5).unwrap();
        for (n, frame) in frames.iter().enumerate() {
            writer
                .write_frame(frame, if n == 2 { 500 } else { 0 })
                .unwrap();
        }
        assert!(writer.bytes_written() > 0);
        let bytes = writer.finish().unwrap();
        assert_eq!(&bytes[..6], b"GIF89a");
        let mut options = DecodeOptions::new();
        options.set_color_output(ColorOutput::Indexed);
        let mut decoder = options.read_info(&bytes[..]).unwrap();
        assert_eq!(decoder.global_palette().map(<[u8]>::len), Some(768));
        let mut count = 0;
        while let Some(frame) = decoder.read_next_frame().unwrap() {
            assert_eq!(frame.delay, if count == 2 { 20 + 50 } else { 20 });
            assert_eq!(&frame.buffer[..], &frames[count][..]);
            count += 1;
        }
        assert_eq!(count, 3);
    }

    #[test]
    fn the_gif_loops_forever() {
        let mut writer = GifWriter::new(Vec::new(), 2, 2, &Palette::gray(), 5).unwrap();
        writer.write_frame(&[0, 1, 2, 3], 0).unwrap();
        let bytes = writer.finish().unwrap();
        // The NETSCAPE2.0 application extension with a loop count of 0 (forever).
        let marker = b"NETSCAPE2.0";
        let at = bytes
            .windows(marker.len())
            .position(|w| w == marker)
            .unwrap();
        assert_eq!(
            &bytes[at + marker.len()..at + marker.len() + 5],
            &[3, 1, 0, 0, 0]
        );
    }

    #[test]
    fn colour_frames_keep_one_palette_and_the_same_colours_do_not_flicker() {
        let (width, height) = (24u32, 12u32);
        let make = |shift: u8| -> Vec<u8> {
            (0..width * height)
                .flat_map(|i| {
                    let x = u8::try_from(i % width * 10).unwrap();
                    [x, x.wrapping_add(shift), 255 - x]
                })
                .collect()
        };
        let (a, b) = (make(0), make(0));
        let mut histogram = Histogram::default();
        histogram.add_rgb(&a, 1);
        let palette = histogram.palette(256);
        assert!(palette.len() <= 256);
        let mut writer = GifWriter::new(Vec::new(), width, height, &palette, 10).unwrap();
        let (mut first, mut second) = (Vec::new(), Vec::new());
        palette.map_rgb(&a, &mut first);
        palette.map_rgb(&b, &mut second);
        assert_eq!(first, second);
        writer.write_frame(&first, 0).unwrap();
        writer.write_frame(&second, 0).unwrap();
        let bytes = writer.finish().unwrap();
        let mut options = DecodeOptions::new();
        options.set_color_output(ColorOutput::Indexed);
        let mut decoder = options.read_info(&bytes[..]).unwrap();
        let mut frames = Vec::new();
        while let Some(frame) = decoder.read_next_frame().unwrap() {
            assert!(frame.palette.is_none(), "no local palette");
            frames.push(frame.buffer.to_vec());
        }
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0], frames[1]);
    }

    #[test]
    fn a_frame_of_the_wrong_size_and_a_huge_picture_are_refused() {
        let mut writer = GifWriter::new(Vec::new(), 4, 4, &Palette::gray(), 5).unwrap();
        assert_eq!(
            writer.write_frame(&[0; 15], 0),
            Err(AnimationError::InvalidFrame)
        );
        assert!(matches!(
            GifWriter::new(Vec::new(), 70_000, 4, &Palette::gray(), 5),
            Err(AnimationError::InvalidFrame)
        ));
        assert!(matches!(
            GifWriter::new(Vec::new(), 0, 4, &Palette::gray(), 5),
            Err(AnimationError::InvalidFrame)
        ));
    }
}
