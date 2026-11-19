// SPDX-License-Identifier: GPL-3.0-or-later

//! Transition animations (task 250): a change from one rendition of a scan to another (for example
//! the false colour to the enhanced channel 15 of the same scan), as a **cross-fade** (the two pictures
//! mixed in proportion) or a moving **wipe** (the second picture uncovering the first from the left),
//! once for each scan of the series.
//!
//! Each scan is shown as: the first rendition held, the transition, the second rendition held. The
//! speed of the animation turns the **hold** and the **duration** of the transition (milliseconds)
//! into frames; the frames of a transition lie strictly between the two held pictures, so the first
//! and the last picture of a scan are always seen unmixed. All the arithmetic is integer: a *weight* is
//! a count of 256ths of the second picture (0 is only the first, 256 only the second).

use super::layout::Plane;

/// The hold of a rendition, in milliseconds, at most.
pub const MAX_HOLD_MS: u32 = 5_000;
/// The duration of a transition, in milliseconds, from and to.
pub const TRANSITION_MS: std::ops::RangeInclusive<u32> = 100..=5_000;
/// The most frames an animation may have in all (a transition multiplies the scans).
pub const MAX_OUTPUT_FRAMES: usize = 900;

/// How the second picture replaces the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// The pictures are mixed in proportion.
    CrossFade,
    /// The second picture uncovers the first from the left edge to the right edge.
    Wipe,
}

impl Style {
    /// The stable name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::CrossFade => "crossfade",
            Self::Wipe => "wipe",
        }
    }

    /// The style with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "crossfade" => Some(Self::CrossFade),
            "wipe" => Some(Self::Wipe),
            _ => None,
        }
    }
}

/// How a transition animation is timed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timing {
    /// Frames per second.
    pub fps: u32,
    /// How long each rendition is held, in milliseconds.
    pub hold_ms: u32,
    /// How long the transition lasts, in milliseconds.
    pub transition_ms: u32,
}

/// What one output frame shows: a scan and how much of its second rendition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    /// The scan (an index of the matched pairs).
    pub scan: usize,
    /// 0 to 256: how much of the second picture (256ths); 0 is the first alone, 256 the second alone.
    pub weight: u16,
}

fn frames_of(milliseconds: u32, fps: u32) -> usize {
    let frames = (u64::from(milliseconds) * u64::from(fps) + 500) / 1000;
    usize::try_from(frames).unwrap_or(usize::MAX)
}

/// How many frames each rendition is held (at least one: it is always seen) and how many frames the
/// transition between the held pictures has (at least one).
#[must_use]
pub fn frame_counts(timing: Timing) -> (usize, usize) {
    (
        frames_of(timing.hold_ms, timing.fps).max(1),
        frames_of(timing.transition_ms, timing.fps).max(1),
    )
}

/// The weights of the `steps` frames of a transition: strictly between 0 and 256, evenly spaced, the
/// last one closer to 256 than the first to 0 by nothing (`weight(i) = 256 * i / (steps + 1)`).
#[must_use]
pub fn crossfade_weights(steps: usize) -> Vec<u16> {
    (1..=steps)
        .map(|i| u16::try_from((256 * i + steps.div_ceil(2)) / (steps + 1)).unwrap_or(256))
        .collect()
}

/// The column the edge of a wipe reaches in each of its `steps` frames: the second picture covers
/// the columns before it. Strictly between 0 and `width`.
#[must_use]
pub fn wipe_positions(width: u32, steps: usize) -> Vec<u32> {
    crossfade_weights(steps)
        .into_iter()
        .map(|weight| {
            let position = (u64::from(weight) * u64::from(width) + 128) / 256;
            u32::try_from(position)
                .unwrap_or(width)
                .clamp(1, width.saturating_sub(1).max(1))
        })
        .collect()
}

/// The frames of the whole animation for `scans` matched pairs.
#[must_use]
pub fn moments(scans: usize, timing: Timing) -> Vec<Moment> {
    let (hold, steps) = frame_counts(timing);
    let weights = crossfade_weights(steps);
    let mut all = Vec::with_capacity(scans * (2 * hold + steps));
    for scan in 0..scans {
        all.extend((0..hold).map(|_| Moment { scan, weight: 0 }));
        all.extend(weights.iter().map(|&weight| Moment { scan, weight }));
        all.extend((0..hold).map(|_| Moment { scan, weight: 256 }));
    }
    all
}

/// How many frames the animation of `scans` pairs has.
#[must_use]
pub fn frame_total(scans: usize, timing: Timing) -> usize {
    let (hold, steps) = frame_counts(timing);
    scans.saturating_mul(2 * hold + steps)
}

/// The mix of two planes of the same size and kind: each sample `(a * (256 - w) + b * w + 128) / 256`.
///
/// # Panics
///
/// Never; planes of different sizes are mixed as far as the shorter goes.
#[must_use]
pub fn crossfade(a: &Plane, b: &Plane, weight: u16) -> Plane {
    let weight = u32::from(weight.min(256));
    let pixels = a
        .pixels
        .iter()
        .zip(&b.pixels)
        .map(|(&x, &y)| {
            u8::try_from((u32::from(x) * (256 - weight) + u32::from(y) * weight + 128) / 256)
                .unwrap_or(u8::MAX)
        })
        .collect();
    Plane {
        width: a.width,
        height: a.height,
        channels: a.channels,
        pixels,
    }
}

/// The wipe of two planes of the same size and kind: the columns before `position` from `b`, the
/// rest from `a`.
#[must_use]
pub fn wipe(a: &Plane, b: &Plane, position: u32) -> Plane {
    let channels = usize::from(a.channels);
    let width = a.width as usize;
    let edge = (position as usize).min(width) * channels;
    let mut pixels = a.pixels.clone();
    for (row, target) in pixels.chunks_mut(width * channels).enumerate() {
        let from = row * width * channels;
        let end = (from + edge).min(b.pixels.len());
        if end > from {
            target[..end - from].copy_from_slice(&b.pixels[from..end]);
        }
    }
    Plane {
        width: a.width,
        height: a.height,
        channels: a.channels,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TIMING: Timing = Timing {
        fps: 10,
        hold_ms: 300,
        transition_ms: 500,
    };

    #[test]
    fn the_timing_becomes_frames_with_at_least_one_of_each() {
        assert_eq!(frame_counts(TIMING), (3, 5));
        assert_eq!(
            frame_counts(Timing {
                fps: 1,
                hold_ms: 0,
                transition_ms: 100
            }),
            (1, 1)
        );
        assert_eq!(
            frame_counts(Timing {
                fps: 20,
                hold_ms: 5_000,
                transition_ms: 5_000
            }),
            (100, 100)
        );
    }

    #[test]
    fn the_weights_of_a_crossfade_rise_evenly_strictly_between_the_two_pictures() {
        assert_eq!(crossfade_weights(1), [128]);
        assert_eq!(crossfade_weights(3), [64, 128, 192]);
        assert_eq!(crossfade_weights(5), [43, 85, 128, 171, 213]);
        for steps in 1..40 {
            let weights = crossfade_weights(steps);
            assert_eq!(weights.len(), steps);
            assert!(weights.iter().all(|&w| (1..256).contains(&w)), "{steps}");
            assert!(weights.windows(2).all(|pair| pair[0] < pair[1]), "{steps}");
        }
    }

    #[test]
    fn the_edge_of_a_wipe_moves_from_the_left_to_the_right_inside_the_picture() {
        assert_eq!(wipe_positions(100, 3), [25, 50, 75]);
        assert_eq!(wipe_positions(100, 1), [50]);
        for steps in 1..30 {
            let positions = wipe_positions(640, steps);
            assert!(
                positions.windows(2).all(|pair| pair[0] < pair[1]),
                "{steps}"
            );
            assert!(positions.iter().all(|&p| (1..640).contains(&p)));
        }
        assert_eq!(wipe_positions(2, 4).len(), 4);
    }

    #[test]
    fn every_scan_holds_the_first_picture_changes_and_holds_the_second() {
        let all = moments(2, TIMING);
        assert_eq!(all.len(), frame_total(2, TIMING));
        assert_eq!(all.len(), 2 * (3 + 5 + 3));
        let first: Vec<u16> = all[..11].iter().map(|m| m.weight).collect();
        assert_eq!(first, [0, 0, 0, 43, 85, 128, 171, 213, 256, 256, 256]);
        assert!(all[..11].iter().all(|m| m.scan == 0));
        assert!(all[11..].iter().all(|m| m.scan == 1));
        assert_eq!(
            all[11].weight, 0,
            "the next scan starts from its first rendition"
        );
        assert_eq!(frame_total(0, TIMING), 0);
    }

    fn plane(width: u32, value: u8) -> Plane {
        Plane::filled(width, 2, 1, [value, 0, 0])
    }

    #[test]
    fn a_crossfade_mixes_by_weight_and_keeps_the_ends() {
        let (a, b) = (plane(4, 0), plane(4, 200));
        assert_eq!(crossfade(&a, &b, 0).pixels, a.pixels);
        assert_eq!(crossfade(&a, &b, 256).pixels, b.pixels);
        assert_eq!(crossfade(&a, &b, 128).pixels, vec![100; 8]);
        assert_eq!(crossfade(&a, &b, 64).pixels, vec![50; 8]);
        // Colour planes mix channel by channel.
        let red = Plane::filled(1, 1, 3, [255, 0, 0]);
        let blue = Plane::filled(1, 1, 3, [0, 0, 255]);
        assert_eq!(crossfade(&red, &blue, 128).pixels, [128, 0, 128]);
    }

    #[test]
    fn a_wipe_shows_the_second_picture_left_of_the_edge() {
        let (a, b) = (plane(4, 10), plane(4, 90));
        let out = wipe(&a, &b, 1);
        assert_eq!(out.pixels, [90, 10, 10, 10, 90, 10, 10, 10]);
        assert_eq!(wipe(&a, &b, 0).pixels, a.pixels);
        assert_eq!(wipe(&a, &b, 4).pixels, b.pixels);
        let colour_a = Plane::filled(3, 1, 3, [1, 2, 3]);
        let colour_b = Plane::filled(3, 1, 3, [7, 8, 9]);
        assert_eq!(
            wipe(&colour_a, &colour_b, 2).pixels,
            [7, 8, 9, 7, 8, 9, 1, 2, 3]
        );
    }

    #[test]
    fn the_styles_have_stable_names() {
        for style in [Style::CrossFade, Style::Wipe] {
            assert_eq!(Style::from_name(style.name()), Some(style));
        }
        assert_eq!(Style::from_name("dissolve"), None);
    }
}
