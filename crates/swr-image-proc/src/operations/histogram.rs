// SPDX-License-Identifier: GPL-3.0-or-later

//! Histogram equalization and the percentile stretch (task 099), and the histogram itself.
//!
//! Both operations take the **statistics of the whole image**, so the same chain gives a different
//! mapping on a different image; they map every sample through a table built for the transmitted bit
//! depth (nothing is reduced to 8 bits). Neither is a calibrated measurement.
//!
//! - **Histogram**: one counter per count of the bit depth. The samples equal to the fill count of
//!   the image ([`Image::fill`], the lines of an incomplete image that were never received) are not
//!   counted: they are reported as `excluded`.
//! - **Equalize**: `out = round((cdf(v) - cdf_min) * max / (n - cdf_min))`, the classic cumulative
//!   distribution mapping, where `cdf(v)` is the number of valid samples at or below `v`, `cdf_min`
//!   the one of the smallest count present and `n` the number of valid samples. The smallest count
//!   present becomes 0 and the largest `max`. An image with a single count present is left as it is.
//! - **Percentile stretch**: `low` and `high` are percentiles of the valid samples (hundredths of a
//!   percent). `lo` is the smallest count whose cumulative share reaches `low` (at least one
//!   sample), `hi` the same for `high`; counts at or below `lo` become 0, at or above `hi` become
//!   `max`, and those between are spread linearly, rounded to the nearest. If `lo` and `hi` are the
//!   same count the image is left as it is.
//!
//! The fill samples are not changed, so a missing line stays what it was, and the valid samples are
//! spread over the scale **without** the fill count (a fill of 0 makes the range 1 to `max`), so a
//! result is never mistaken for fill. A legitimate sample equal to the fill count in an incomplete
//! image cannot be told from fill and is treated as fill; an image that is complete has no fill
//! count and every sample counts. A step that changes the counts before
//! these (levels, gamma, ...) drops the fill count, so a chain that wants fill excluded puts them
//! first (geometry keeps it).

use crate::image::Image;
use crate::operation::{Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params, SCALE_PERCENT, SCALE_PERCENT_MAX};

/// The histogram of a grayscale image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Histogram {
    bits: u8,
    counts: Vec<u64>,
    excluded: u64,
}

impl Histogram {
    /// The histogram of `image` at its own bit depth. Samples equal to its fill count are left out
    /// and counted in [`excluded`](Self::excluded). For a colour image the channels are counted
    /// together (the alpha channel is left out), with no fill.
    #[must_use]
    pub fn of(image: &Image) -> Self {
        let max = usize::from(image.max_value());
        let mut counts = vec![0_u64; max + 1];
        let mut excluded = 0_u64;
        let fill = image.fill();
        let channels = usize::from(image.channels());
        for (i, &sample) in image.samples().iter().enumerate() {
            if channels == 4 && i % 4 == 3 {
                continue;
            }
            if fill == Some(sample) {
                excluded += 1;
            } else {
                counts[usize::from(sample)] += 1;
            }
        }
        Self {
            bits: image.bits(),
            counts,
            excluded,
        }
    }

    /// The bit depth.
    #[must_use]
    pub fn bits(&self) -> u8 {
        self.bits
    }

    /// The largest count of the bit depth.
    #[must_use]
    pub fn max_value(&self) -> u16 {
        u16::try_from(self.counts.len() - 1).unwrap_or(u16::MAX)
    }

    /// The number of samples of every count, from 0.
    #[must_use]
    pub fn counts(&self) -> &[u64] {
        &self.counts
    }

    /// The samples left out because they are fill.
    #[must_use]
    pub fn excluded(&self) -> u64 {
        self.excluded
    }

    /// The number of samples counted.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.counts.iter().sum()
    }

    /// The counts grouped into `bins` equal ranges of the scale (the last takes the remainder), for
    /// a chart. `bins` is clamped to `1..=` the number of counts.
    #[must_use]
    pub fn binned(&self, bins: usize) -> Vec<u64> {
        let levels = self.counts.len();
        let bins = bins.clamp(1, levels);
        let mut out = vec![0_u64; bins];
        for (value, &n) in self.counts.iter().enumerate() {
            out[value * bins / levels] += n;
        }
        out
    }

    /// The smallest count whose cumulative share of the samples reaches `hundredths` of a percent
    /// (at least one sample), or `None` when nothing was counted.
    fn percentile(&self, hundredths: i64) -> Option<u16> {
        let total = self.total();
        if total == 0 {
            return None;
        }
        let share = u64::try_from(hundredths).unwrap_or(0);
        let needed = (u128::from(total) * u128::from(share))
            .div_ceil(10_000)
            .max(1);
        let mut cumulative = 0_u128;
        for (value, &n) in self.counts.iter().enumerate() {
            cumulative += u128::from(n);
            if cumulative >= needed {
                return u16::try_from(value).ok();
            }
        }
        u16::try_from(self.counts.len() - 1).ok()
    }
}

/// The counts the valid samples are spread over: the whole scale, except that a result must not
/// land on the fill count (it would then be taken for fill by the next step and by the histogram),
/// so a fill at 0 starts the range at 1 and a fill at the top ends it one below.
pub(super) fn output_range(image: &Image) -> (u16, u16) {
    let max = image.max_value();
    match image.fill() {
        Some(0) if max > 1 => (1, max),
        Some(fill) if fill == max && max > 1 => (0, max - 1),
        _ => (0, max),
    }
}

/// `from + value * (to - from) / denominator` rounded to the nearest, in 128 bits.
pub(super) fn scaled(value: u128, (from, to): (u16, u16), denominator: u128) -> u16 {
    let span = u128::from(to - from);
    let rounded = (value * span + denominator / 2) / denominator;
    from + u16::try_from(rounded.min(span)).unwrap_or(to - from)
}

/// Replaces every sample through `lut`, leaving the fill samples as they are, and keeps the fill
/// count on the result.
fn remap(mut image: Image, lut: &[u16]) -> Image {
    let fill = image.fill();
    for sample in image.samples_mut() {
        if fill != Some(*sample) {
            *sample = lut[usize::from(*sample)];
        }
    }
    image.with_fill(fill)
}

/// Global histogram equalization.
#[derive(Clone, Copy, Debug, Default)]
pub struct Equalize;

impl Operation for Equalize {
    fn id(&self) -> &'static str {
        "equalize"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        Vec::new()
    }

    fn apply(&self, image: Image, _params: &Params) -> Result<Image, OperationError> {
        let histogram = Histogram::of(&image);
        let total = u128::from(histogram.total());
        let Some(first) = histogram.counts().iter().position(|&n| n > 0) else {
            return Ok(image);
        };
        let cdf_min = u128::from(histogram.counts()[first]);
        if cdf_min == total {
            return Ok(image);
        }
        let range = output_range(&image);
        let mut cumulative = 0_u128;
        let lut: Vec<u16> = histogram
            .counts()
            .iter()
            .map(|&n| {
                cumulative += u128::from(n);
                if cumulative <= cdf_min {
                    range.0
                } else {
                    scaled(cumulative - cdf_min, range, total - cdf_min)
                }
            })
            .collect();
        Ok(remap(image, &lut))
    }
}

/// The stretch between two percentiles of the image.
#[derive(Clone, Copy, Debug, Default)]
pub struct PercentileStretch;

impl Operation for PercentileStretch {
    fn id(&self) -> &'static str {
        "percentile_stretch"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![
            ParamDescriptor {
                name: "low",
                kind: ParamKind::Integer {
                    min: 0,
                    max: SCALE_PERCENT_MAX,
                    default: 200,
                    scale: SCALE_PERCENT,
                },
                unit: "%",
            },
            ParamDescriptor {
                name: "high",
                kind: ParamKind::Integer {
                    min: 0,
                    max: SCALE_PERCENT_MAX,
                    default: 9_800,
                    scale: SCALE_PERCENT,
                },
                unit: "%",
            },
        ]
    }

    fn check(&self, params: &Params) -> Result<(), OperationError> {
        if params.integer("low") >= params.integer("high") {
            return Err(OperationError::InvalidCombination(
                "the low percentile must be below the high percentile",
            ));
        }
        Ok(())
    }

    fn apply(&self, image: Image, params: &Params) -> Result<Image, OperationError> {
        self.check(params)?;
        let histogram = Histogram::of(&image);
        let (Some(lo), Some(hi)) = (
            histogram.percentile(params.integer("low")),
            histogram.percentile(params.integer("high")),
        ) else {
            return Ok(image);
        };
        if hi <= lo {
            return Ok(image);
        }
        let max = image.max_value();
        let range = output_range(&image);
        let span = u128::from(hi - lo);
        let lut: Vec<u16> = (0..=max)
            .map(|v| {
                if v <= lo {
                    range.0
                } else if v >= hi {
                    range.1
                } else {
                    scaled(u128::from(v - lo), range, span)
                }
            })
            .collect();
        Ok(remap(image, &lut))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    #[allow(clippy::needless_pass_by_value)]
    fn run<O: Operation>(op: &O, image: Image, given: serde_json::Value) -> Image {
        let params = Params::resolve(&op.parameters(), &given).unwrap();
        op.apply(image, &params).unwrap()
    }

    #[test]
    fn the_histogram_counts_every_level_and_leaves_the_fill_out() {
        let image = Image::new(6, 1, 8, vec![0, 0, 5, 5, 5, 255]).unwrap();
        let h = Histogram::of(&image);
        assert_eq!(
            (h.bits(), h.max_value(), h.total(), h.excluded()),
            (8, 255, 6, 0)
        );
        assert_eq!((h.counts()[0], h.counts()[5], h.counts()[255]), (2, 3, 1));
        let with_fill = image.with_fill(Some(0));
        let h = Histogram::of(&with_fill);
        assert_eq!((h.total(), h.excluded(), h.counts()[0]), (4, 2, 0));
    }

    #[test]
    fn the_histogram_has_one_counter_per_count_at_each_depth() {
        for bits in [8_u8, 10, 12, 16] {
            let max = u16::try_from((1_u32 << bits) - 1).unwrap();
            let image = Image::new(2, 1, bits, vec![0, max]).unwrap();
            let h = Histogram::of(&image);
            assert_eq!(h.counts().len(), usize::from(max) + 1, "bits {bits}");
            assert_eq!((h.counts()[0], h.counts()[usize::from(max)]), (1, 1));
        }
    }

    #[test]
    fn binning_keeps_the_total_and_the_order() {
        let samples: Vec<u16> = (0..=255).collect();
        let image = Image::new(256, 1, 8, samples).unwrap();
        let h = Histogram::of(&image);
        assert_eq!(h.binned(4), [64, 64, 64, 64]);
        assert_eq!(h.binned(256).len(), 256);
        assert_eq!(h.binned(1000).len(), 256);
        assert_eq!(h.binned(0), [256]);
        let ten = Image::new(2, 1, 10, vec![0, 1023]).unwrap();
        assert_eq!(Histogram::of(&ten).binned(2), [1, 1]);
    }

    #[test]
    fn equalize_reference_output() {
        // Counts 10 x4, 20 x2, 30 x1, 200 x1: n = 8, cdf_min = 4.
        // 10 -> 0; 20: (6-4)*255/4 = 127.5 -> 128; 30: (7-4)*255/4 = 191.25 -> 191; 200 -> 255.
        let image = Image::new(8, 1, 8, vec![10, 10, 10, 10, 20, 20, 30, 200]).unwrap();
        let out = run(&Equalize, image, json!({}));
        assert_eq!(out.samples(), [0, 0, 0, 0, 128, 128, 191, 255]);
    }

    #[test]
    fn equalize_spreads_a_narrow_range_over_the_whole_depth() {
        for bits in [8_u8, 10, 16] {
            let max = u16::try_from((1_u32 << bits) - 1).unwrap();
            let base = max / 4;
            let samples: Vec<u16> = (0..100).map(|i| base + i % 50).collect();
            let image = Image::new(100, 1, bits, samples).unwrap();
            let out = run(&Equalize, image, json!({}));
            assert_eq!(*out.samples().iter().min().unwrap(), 0, "bits {bits}");
            assert_eq!(*out.samples().iter().max().unwrap(), max, "bits {bits}");
        }
    }

    #[test]
    fn a_flat_or_a_single_valued_image_is_left_as_it_is() {
        let flat = Image::new(4, 1, 8, vec![77; 4]).unwrap();
        assert_eq!(run(&Equalize, flat.clone(), json!({})), flat);
        assert_eq!(run(&PercentileStretch, flat.clone(), json!({})), flat);
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn the_cdf_of_an_equalized_ramp_is_close_to_linear() {
        // A skewed image: most samples are dark.
        let mut samples = Vec::new();
        for v in 0_u16..200 {
            for _ in 0..=(200 - v) / 10 {
                samples.push(v);
            }
        }
        let n = samples.len();
        let image = Image::new(u32::try_from(n).unwrap(), 1, 8, samples).unwrap();
        let out = run(&Equalize, image, json!({}));
        let h = Histogram::of(&out);
        let mut cumulative = 0_u64;
        let total = h.total();
        for (value, &c) in h.counts().iter().enumerate() {
            cumulative += c;
            // The cumulative share follows the value share within a few percent of the samples.
            let share = cumulative as f64 / total as f64;
            let ideal = value as f64 / 255.0;
            assert!(
                (share - ideal).abs() < 0.08,
                "value {value}: share {share:.3} ideal {ideal:.3}"
            );
        }
    }

    #[test]
    fn percentile_stretch_reference_output() {
        // 0..=99 once each: the 10th percentile is 9, the 90th is 89.
        let samples: Vec<u16> = (0..100).collect();
        let image = Image::new(100, 1, 8, samples).unwrap();
        let out = run(
            &PercentileStretch,
            image,
            json!({"low": 1000, "high": 9000}),
        );
        let s = out.samples();
        assert_eq!((s[0], s[9], s[89], s[99]), (0, 0, 255, 255));
        // 49: (49 - 9) * 255 / 80 = 127.5 -> 128.
        assert_eq!(s[49], 128);
    }

    #[test]
    fn percentile_stretch_defaults_clip_two_percent_each_side() {
        let samples: Vec<u16> = (0..1000).map(|i| 100 + i / 10).collect();
        let image = Image::new(1000, 1, 8, samples).unwrap();
        let out = run(&PercentileStretch, image, json!({}));
        assert_eq!(*out.samples().first().unwrap(), 0);
        assert_eq!(*out.samples().last().unwrap(), 255);
    }

    #[test]
    fn the_percentiles_must_be_ordered() {
        let params = |low: i64, high: i64| {
            Params::resolve(
                &PercentileStretch.parameters(),
                &json!({"low": low, "high": high}),
            )
            .unwrap()
        };
        assert!(PercentileStretch.check(&params(500, 500)).is_err());
        assert!(PercentileStretch.check(&params(900, 100)).is_err());
        assert!(PercentileStretch.check(&params(0, 10_000)).is_ok());
        let image = Image::new(2, 1, 8, vec![1, 2]).unwrap();
        assert!(PercentileStretch.apply(image, &params(500, 500)).is_err());
    }

    #[test]
    fn fill_samples_are_excluded_from_the_statistics_and_left_alone() {
        // Four dark fill samples (0) and a ramp 100..=103 that stretches to the whole range.
        let samples = vec![0, 0, 0, 0, 100, 101, 102, 103];
        let image = Image::new(8, 1, 8, samples.clone())
            .unwrap()
            .with_fill(Some(0));
        let out = run(&Equalize, image.clone(), json!({}));
        assert_eq!(&out.samples()[..4], [0, 0, 0, 0]);
        // The valid samples use 1 to 255: none of them is taken for fill.
        assert_eq!(&out.samples()[4..], [1, 86, 170, 255]);
        assert_eq!(out.fill(), Some(0));
        let stretched = run(&PercentileStretch, image, json!({"low": 0, "high": 10_000}));
        assert_eq!(&stretched.samples()[..4], [0, 0, 0, 0]);
        assert_eq!(&stretched.samples()[4..], [1, 86, 170, 255]);
        // Without the fill count the zeros are statistics too: the ramp is only the upper half.
        let counted = run(
            &PercentileStretch,
            Image::new(8, 1, 8, samples).unwrap(),
            json!({"low": 0, "high": 10_000}),
        );
        assert_ne!(&counted.samples()[4..], [1, 86, 170, 255]);
    }

    #[test]
    fn geometry_keeps_the_fill_and_a_count_change_drops_it() {
        let image = Image::new(2, 1, 8, vec![0, 9]).unwrap().with_fill(Some(0));
        let flipped = crate::operations::Flip
            .apply(
                image.clone(),
                &Params::resolve(&crate::operations::Flip.parameters(), &json!({})).unwrap(),
            )
            .unwrap();
        assert_eq!(flipped.fill(), Some(0));
        let inverted = crate::operations::Invert
            .apply(
                image,
                &Params::resolve(&crate::operations::Invert.parameters(), &json!({})).unwrap(),
            )
            .unwrap();
        assert_eq!(inverted.fill(), None);
    }

    proptest! {
        #[test]
        fn both_are_monotonic_and_stay_in_range(
            bits in prop::sample::select(vec![8_u8, 10, 12, 16]),
            seed in prop::collection::vec(0_u32..=65_535, 1..300),
            low in 0_i64..5_000,
            high in 5_001_i64..=10_000,
        ) {
            let max = u32::from(u16::try_from((1_u32 << bits) - 1).unwrap());
            let mut samples: Vec<u16> =
                seed.iter().map(|v| u16::try_from(v % (max + 1)).unwrap()).collect();
            samples.sort_unstable();
            let n = u32::try_from(samples.len()).unwrap();
            let image = Image::new(n, 1, bits, samples).unwrap();
            for out in [
                run(&Equalize, image.clone(), json!({})),
                run(&PercentileStretch, image.clone(), json!({"low": low, "high": high})),
            ] {
                prop_assert!(out.samples().windows(2).all(|w| w[0] <= w[1]));
                prop_assert!(out.samples().iter().all(|&s| u32::from(s) <= max));
            }
        }
    }
}
