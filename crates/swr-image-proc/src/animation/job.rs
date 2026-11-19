// SPDX-License-Identifier: GPL-3.0-or-later

//! The shape of an exported animation: its format, speed and size, and the limits the request is
//! checked against.

use std::ops::RangeInclusive;

/// Frames per second an export may ask for.
pub const FPS: RangeInclusive<u32> = 1..=20;
/// Smallest longest side, in pixels, of an exported frame.
pub const MIN_SIDE: u32 = 256;
/// Longest extra time the last frame is held, in milliseconds.
pub const MAX_DWELL_MS: u32 = 2_000;
/// Longest side of the default export, in pixels.
pub const DEFAULT_SIDE: u32 = 768;
/// Jobs one station keeps waiting; one more is refused.
pub const MAX_QUEUED_JOBS: usize = 4;

/// The container of an exported animation, or of a contact sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// An animated GIF: always available.
    Gif,
    /// An MP4 video made by an external `ffmpeg` program.
    Mp4,
    /// A PNG still image (a contact sheet).
    Png,
    /// A JPEG still image (a contact sheet).
    Jpeg,
}

impl Format {
    /// The stable name an API tells.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Gif => "gif",
            Self::Mp4 => "mp4",
            Self::Png => "png",
            Self::Jpeg => "jpeg",
        }
    }

    /// The extension of the file.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Jpeg => "jpg",
            other => other.name(),
        }
    }

    /// The format with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "gif" => Some(Self::Gif),
            "mp4" => Some(Self::Mp4),
            "png" => Some(Self::Png),
            "jpeg" => Some(Self::Jpeg),
            _ => None,
        }
    }

    /// The media type of the file.
    #[must_use]
    pub fn content_type(self) -> &'static str {
        match self {
            Self::Gif => "image/gif",
            Self::Mp4 => "video/mp4",
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
        }
    }

    /// Whether the format holds an animation (GIF, MP4) and not a still picture.
    #[must_use]
    pub fn is_animation(self) -> bool {
        matches!(self, Self::Gif | Self::Mp4)
    }
}

/// How the animation is made: everything a request says besides which frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Output {
    /// The container.
    pub format: Format,
    /// Frames per second, within [`FPS`].
    pub fps: u32,
    /// Longest side of a frame, in pixels, from [`MIN_SIDE`] to the preview side.
    pub max_side: u32,
    /// Extra time the last frame is held, in milliseconds, up to [`MAX_DWELL_MS`].
    pub dwell_last_ms: u32,
}

/// The member of an [`Output`] that is out of range, and why.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputError {
    /// The request member.
    pub field: &'static str,
    /// What is wrong.
    pub reason: &'static str,
}

impl Output {
    /// Checks the members against their limits; `side_limit` is the largest side the previews
    /// have (`images.previewMaxSide`).
    ///
    /// # Errors
    ///
    /// The first member out of range.
    pub fn validate(&self, side_limit: u32) -> Result<(), OutputError> {
        if !FPS.contains(&self.fps) {
            return Err(OutputError {
                field: "fps",
                reason: "frames per second must be from 1 to 20",
            });
        }
        if self.max_side < MIN_SIDE || self.max_side > side_limit.max(MIN_SIDE) {
            return Err(OutputError {
                field: "maxSide",
                reason: "the longest side must be from 256 pixels to the preview size",
            });
        }
        if self.dwell_last_ms > MAX_DWELL_MS {
            return Err(OutputError {
                field: "dwellLastMs",
                reason: "the hold of the last frame must be from 0 to 2000 milliseconds",
            });
        }
        Ok(())
    }

    /// Checks the longest side of a still picture (a contact sheet) against the same limits as the
    /// frames of an animation: from [`MIN_SIDE`] to `side_limit`.
    ///
    /// # Errors
    ///
    /// The member out of range.
    pub fn validate_side(max_side: u32, side_limit: u32) -> Result<(), OutputError> {
        if max_side < MIN_SIDE || max_side > side_limit.max(MIN_SIDE) {
            return Err(OutputError {
                field: "maxSide",
                reason: "the longest side must be from 256 pixels to the preview size",
            });
        }
        Ok(())
    }

    /// The size of a frame of `width` x `height` pixels fitted to [`max_side`](Self::max_side):
    /// never larger than the frame, the proportion kept, each side at least 1.
    #[must_use]
    pub fn fitted(&self, width: u32, height: u32) -> (u32, u32) {
        let longest = width.max(height);
        if longest <= self.max_side || longest == 0 {
            return (width.max(1), height.max(1));
        }
        let scale = |side: u32| {
            let value = (u64::from(side) * u64::from(self.max_side) + u64::from(longest) / 2)
                / u64::from(longest);
            u32::try_from(value).unwrap_or(self.max_side).max(1)
        };
        (scale(width), scale(height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUTPUT: Output = Output {
        format: Format::Gif,
        fps: 8,
        max_side: 768,
        dwell_last_ms: 500,
    };

    #[test]
    fn the_limits_are_checked_member_by_member() {
        assert_eq!(OUTPUT.validate(2048), Ok(()));
        for (output, field) in [
            (Output { fps: 0, ..OUTPUT }, "fps"),
            (Output { fps: 21, ..OUTPUT }, "fps"),
            (
                Output {
                    max_side: 255,
                    ..OUTPUT
                },
                "maxSide",
            ),
            (
                Output {
                    max_side: 2049,
                    ..OUTPUT
                },
                "maxSide",
            ),
            (
                Output {
                    dwell_last_ms: 2001,
                    ..OUTPUT
                },
                "dwellLastMs",
            ),
        ] {
            assert_eq!(output.validate(2048).unwrap_err().field, field);
        }
        assert_eq!(
            Output {
                max_side: 256,
                ..OUTPUT
            }
            .validate(2048),
            Ok(())
        );
        assert_eq!(
            Output {
                fps: 20,
                dwell_last_ms: 2000,
                ..OUTPUT
            }
            .validate(2048),
            Ok(())
        );
    }

    #[test]
    fn a_frame_is_fitted_keeping_its_proportion_and_never_enlarged() {
        assert_eq!(OUTPUT.fitted(2048, 2048), (768, 768));
        assert_eq!(OUTPUT.fitted(2048, 1024), (768, 384));
        assert_eq!(OUTPUT.fitted(1024, 2048), (384, 768));
        assert_eq!(OUTPUT.fitted(400, 300), (400, 300));
        assert_eq!(OUTPUT.fitted(10_000, 3), (768, 1));
    }

    #[test]
    fn the_format_names_round_trip() {
        for format in [Format::Gif, Format::Mp4] {
            assert_eq!(Format::from_name(format.name()), Some(format));
        }
        assert_eq!(Format::from_name("webm"), None);
        for format in [Format::Png, Format::Jpeg] {
            assert_eq!(Format::from_name(format.name()), Some(format));
            assert!(!format.is_animation());
        }
        assert_eq!(Format::Jpeg.extension(), "jpg");
        assert_eq!(Format::Gif.extension(), "gif");
        assert_eq!(Format::Png.content_type(), "image/png");
        assert!(Format::Mp4.is_animation());
        assert!(
            Output::validate_side(256, 2048).is_ok() && Output::validate_side(255, 2048).is_err()
        );
    }
}
