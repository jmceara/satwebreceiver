// SPDX-License-Identifier: GPL-3.0-or-later

//! The legend of a colour image (task 248): what its colours mean, generated from the gradient or the
//! colour map that produced it, so the legend and the image never disagree.
//!
//! A [`Legend`] is a [`Gradient`] (a colour map is the evenly spaced stops of its colour list over the
//! range of its input) with the range it covers. It is carried by the colour [`Image`](crate::Image) a
//! gradient or a colour map makes, and read by the `annotate` operation (the band appended below the
//! image) and by the API (the overlay of the viewer). Ticks are placed at **nice values** (1, 2, 2.5 or
//! 5 times a power of ten) in the unit of the values; a temperature in kelvin also gets its value in
//! degrees Celsius; a hard step of the gradient (two stops a thousandth of the unit apart with
//! different colours, as the 238 K step of the Goestools gradient) is a tick of its own. All
//! arithmetic is integer arithmetic on thousandths of the unit.
//!
//! [`Facts`] are the values the caption template can use (satellite, product, channel, region, time,
//! recipe, station); the Image Manager attaches them to the original it decodes.

use std::fmt::Write as _;

use crate::format::{ColorList, Gradient, Interpolation, Rgba, TableError};
use crate::scale::{ValueScale, is_kelvin};

/// Zero degrees Celsius in thousandths of a kelvin.
const CELSIUS_ZERO_MILLI: i64 = 273_150;

/// The most ticks of a legend, whatever the room.
pub const MAX_TICKS: usize = 12;

/// The names a caption template can use, in the order the interface lists them.
pub const CAPTION_FIELDS: &[&str] = &[
    "satellite",
    "product",
    "channel",
    "region",
    "time",
    "recipe",
    "station",
];

/// The values of the caption fields of an image.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    values: Vec<(String, String)>,
}

impl Facts {
    /// Facts from `(field, value)` pairs; a field that is not in [`CAPTION_FIELDS`] is left out and
    /// an empty value is the same as none.
    #[must_use]
    pub fn new(pairs: impl IntoIterator<Item = (String, String)>) -> Self {
        Self {
            values: pairs
                .into_iter()
                .filter(|(name, value)| {
                    CAPTION_FIELDS.contains(&name.as_str()) && !value.is_empty()
                })
                .collect(),
        }
    }

    /// The value of `field`, when there is one.
    #[must_use]
    pub fn get(&self, field: &str) -> Option<&str> {
        self.values
            .iter()
            .find(|(name, _)| name == field)
            .map(|(_, value)| value.as_str())
    }
}

/// Why a caption template cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplateError {
    /// A `{` with no `}` after it.
    Unclosed,
    /// A field that is not in [`CAPTION_FIELDS`].
    UnknownField(String),
}

/// The lines of a caption: the template with every `{field}` replaced by its fact (nothing when the
/// image has none), blanks collapsed, empty lines left out.
///
/// # Errors
///
/// [`TemplateError`].
pub fn expand_template(
    template: &str,
    facts: Option<&Facts>,
) -> Result<Vec<String>, TemplateError> {
    let mut lines = Vec::new();
    for raw in template.lines() {
        let mut line = String::new();
        let mut rest = raw;
        while let Some(open) = rest.find('{') {
            line.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            let close = after.find('}').ok_or(TemplateError::Unclosed)?;
            let name = &after[..close];
            if !CAPTION_FIELDS.contains(&name) {
                return Err(TemplateError::UnknownField(name.to_owned()));
            }
            if let Some(value) = facts.and_then(|f| f.get(name)) {
                line.push_str(value);
            }
            rest = &after[close + 1..];
        }
        line.push_str(rest);
        let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !collapsed.is_empty() {
            lines.push(collapsed);
        }
    }
    Ok(lines)
}

/// A tick of the legend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tick {
    /// The value, in thousandths of the unit.
    pub milli: i64,
    /// Where it is on the scale, from 0 (the low end) to 1 000 000.
    pub position: u32,
    /// The value as text, in the unit of the legend.
    pub text: String,
    /// For a temperature in kelvin, the value in degrees Celsius.
    pub celsius: Option<String>,
    /// Whether it is the hard step of the gradient.
    pub hard_step: bool,
}

/// The legend of a colour image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Legend {
    gradient: Gradient,
    unit: String,
    lo: i64,
    hi: i64,
}

impl Legend {
    /// The legend of a gradient: its range is from its first stop to its last.
    #[must_use]
    pub fn from_gradient(gradient: &Gradient, scale_unit: Option<&str>) -> Self {
        let stops = gradient.stops();
        let unit = if gradient.unit().is_empty() {
            scale_unit.unwrap_or("")
        } else {
            gradient.unit()
        };
        Self {
            gradient: gradient.clone(),
            unit: unit.to_owned(),
            lo: stops.first().map_or(0, |s| s.0),
            hi: stops.last().map_or(0, |s| s.0),
        }
    }

    /// The legend of a colour map over a grayscale image whose largest count is `max`: the colours
    /// are spread evenly over the counts, so over the values the scale gives them; an image with no
    /// scale (or one with a count that has no value) has a legend in counts.
    ///
    /// # Errors
    ///
    /// [`TableError`] when the unit cannot be a unit.
    #[allow(clippy::similar_names)]
    pub fn from_colors(
        colors: &ColorList,
        max: u32,
        scale: Option<&ValueScale>,
    ) -> Result<Self, TableError> {
        let last = u64::try_from(colors.colors().len() - 1).unwrap_or(1).max(1);
        let counts: Vec<u32> = (0..=last)
            .map(|i| u32::try_from(u64::from(max) * i / last).unwrap_or(max))
            .collect();
        let valued: Option<Vec<i64>> = scale.and_then(|s| {
            counts
                .iter()
                .map(|&c| u16::try_from(c).ok().and_then(|c| s.milli(c)))
                .collect()
        });
        let (label, values) = match (scale, valued) {
            (Some(known), Some(values)) => (known.unit().to_owned(), values),
            _ => (
                String::new(),
                counts.iter().map(|&c| i64::from(c) * 1000).collect(),
            ),
        };
        let stops: Vec<(i64, Rgba)> = values
            .iter()
            .zip(colors.colors())
            .map(|(&value, c)| (value, [c[0], c[1], c[2], 255]))
            .collect();
        let gradient = Gradient::new(&label, Interpolation::Rgb, stops)?;
        Ok(Self::from_gradient(&gradient, None))
    }

    /// The unit of the values (empty for counts).
    #[must_use]
    pub fn unit(&self) -> &str {
        &self.unit
    }

    /// The low end of the range, in thousandths of the unit.
    #[must_use]
    pub fn low(&self) -> i64 {
        self.lo
    }

    /// The high end of the range, in thousandths of the unit.
    #[must_use]
    pub fn high(&self) -> i64 {
        self.hi
    }

    /// Whether the values are temperatures in kelvin (they get a Celsius row).
    #[must_use]
    pub fn is_kelvin(&self) -> bool {
        is_kelvin(&self.unit)
    }

    /// The colour of the legend at `milli`, as RGB over `background`: a stop that is not opaque is
    /// blended with the background of the band.
    #[must_use]
    pub fn color_over(&self, milli: i64, background: [u8; 3]) -> [u8; 3] {
        let c = self.gradient.color_at(milli);
        let alpha = i32::from(c[3]);
        let mix = |c: u8, b: u8| {
            u8::try_from((i32::from(c) * alpha + i32::from(b) * (255 - alpha) + 127) / 255)
                .unwrap_or(u8::MAX)
        };
        [
            mix(c[0], background[0]),
            mix(c[1], background[1]),
            mix(c[2], background[2]),
        ]
    }

    /// The values where the colour jumps: two stops a thousandth of the unit apart or less whose
    /// colours differ. The value is that of the upper stop (where the new colour starts).
    #[must_use]
    pub fn hard_steps(&self) -> Vec<i64> {
        self.gradient
            .stops()
            .windows(2)
            .filter(|w| w[1].0 - w[0].0 <= 1 && w[0].1 != w[1].1)
            .map(|w| w[1].0)
            .collect()
    }

    /// The colour stops for a picture of the bar (the interface draws a CSS gradient from them):
    /// `(position 0..=1, [r, g, b, a])`, with samples between the stops of an HSV gradient so the
    /// browser's straight blend does not change the colours.
    #[must_use]
    pub fn bar_stops(&self) -> Vec<(f64, Rgba)> {
        let span = (self.hi - self.lo).max(1);
        #[allow(clippy::cast_precision_loss)]
        let position = |v: i64| ((v - self.lo) as f64 / span as f64).clamp(0.0, 1.0);
        let stops = self.gradient.stops();
        let mut out = Vec::new();
        for (i, &(value, color)) in stops.iter().enumerate() {
            if self.gradient.interpolation() == Interpolation::Hsv
                && let Some(&(next, _)) = stops.get(i + 1)
                && next - value > 1
            {
                out.push((position(value), color));
                for n in 1..8 {
                    let v = value + (next - value) * n / 8;
                    out.push((position(v), self.gradient.color_at(v)));
                }
                continue;
            }
            out.push((position(value), color));
        }
        out
    }

    /// The ticks of the legend, at most `max` of them (and [`MAX_TICKS`]): nice values from the
    /// low end to the high end, plus the hard steps (a nice value that would sit on top of a
    /// hard step is left out, so the step reads at its own value).
    #[must_use]
    pub fn ticks(&self, max: usize) -> Vec<Tick> {
        let max = max.clamp(2, MAX_TICKS);
        let span = self.hi - self.lo;
        if span <= 0 {
            return Vec::new();
        }
        let step = nice_step(span, i64::try_from(max).unwrap_or(2) - 1);
        let decimals = decimals_of(step);
        let steps = self.hard_steps();
        let mut values: Vec<i64> = Vec::new();
        let mut value = self.lo.div_euclid(step) * step;
        if value < self.lo {
            value += step;
        }
        while value <= self.hi {
            if !steps.iter().any(|s| (s - value).abs() * 4 < step) {
                values.push(value);
            }
            value += step;
        }
        for hard in steps {
            if (self.lo..=self.hi).contains(&hard) && values.len() < MAX_TICKS {
                values.push(hard);
            }
        }
        values.sort_unstable();
        let kelvin = self.is_kelvin();
        values
            .into_iter()
            .map(|milli| {
                let hard_step = self.hard_steps().contains(&milli);
                Tick {
                    milli,
                    position: u32::try_from(
                        i128::from(milli - self.lo) * 1_000_000 / i128::from(span),
                    )
                    .unwrap_or(0),
                    text: format_milli(milli, if hard_step { 0 } else { decimals }),
                    celsius: kelvin.then(|| {
                        format_milli(
                            milli - CELSIUS_ZERO_MILLI,
                            if hard_step { 0 } else { decimals },
                        )
                    }),
                    hard_step,
                }
            })
            .collect()
    }
}

/// The largest "nice" step (1, 2, 2.5 or 5 times a power of ten, in thousandths) that gives at most
/// `intervals` intervals over `span`.
fn nice_step(span: i64, intervals: i64) -> i64 {
    let raw = (span + intervals - 1) / intervals.max(1);
    let mut magnitude = 1_i64;
    while magnitude <= raw / 10 {
        magnitude *= 10;
    }
    // `magnitude <= raw < 10 * magnitude`: the first multiple at least `raw` is the step.
    for tenths in [10, 20, 25, 50, 100] {
        let step = magnitude * tenths / 10;
        if magnitude * tenths % 10 == 0 && step >= raw {
            return step.max(1);
        }
    }
    magnitude * 10
}

/// How many decimals show `step` exactly (0 to 3).
fn decimals_of(step: i64) -> usize {
    if step % 1000 == 0 {
        0
    } else if step % 100 == 0 {
        1
    } else if step % 10 == 0 {
        2
    } else {
        3
    }
}

/// `milli` thousandths as text with `decimals` decimals, rounded half away from zero, with a minus
/// sign (never `-0`).
#[must_use]
pub fn format_milli(milli: i64, decimals: usize) -> String {
    let decimals = decimals.min(3);
    let unit = 10_i64.pow(u32::try_from(3 - decimals).unwrap_or(0));
    let scaled = (milli.abs() + unit / 2) / unit;
    let whole = scaled / 10_i64.pow(u32::try_from(decimals).unwrap_or(0));
    let mut text = String::new();
    if milli < 0 && scaled != 0 {
        text.push('-');
    }
    let _ = write!(text, "{whole}");
    if decimals > 0 {
        let fraction = scaled % 10_i64.pow(u32::try_from(decimals).unwrap_or(0));
        let _ = write!(text, ".{fraction:0decimals$}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog;

    fn goestools() -> Legend {
        Legend::from_gradient(&catalog::gradient_named("goestools-ir").unwrap(), None)
    }

    #[test]
    fn the_ticks_of_channel_13_are_nice_values_in_kelvin_with_celsius() {
        let legend = goestools();
        assert_eq!((legend.low(), legend.high()), (178_000, 333_000));
        assert_eq!(legend.unit(), "K");
        let ticks = legend.ticks(7);
        assert!(
            ticks
                .iter()
                .any(|t| t.text == "200" && t.celsius.as_deref() == Some("-73"))
        );
        assert!(
            ticks
                .iter()
                .any(|t| t.text == "300" && t.celsius.as_deref() == Some("27"))
        );
        assert!(ticks.windows(2).all(|w| w[0].milli < w[1].milli));
        assert!(ticks.len() <= 7);
    }

    #[test]
    fn the_hard_step_at_238_kelvin_is_visible_and_is_a_tick() {
        let legend = goestools();
        assert_eq!(legend.hard_steps(), [238_000]);
        let below = legend.color_over(237_999, [0, 0, 0]);
        let above = legend.color_over(238_000, [0, 0, 0]);
        assert_eq!(below, [0x00, 0xff, 0xff]);
        assert_eq!(above, [0xb9, 0xb9, 0xb9]);
        let step: Vec<_> = legend
            .ticks(7)
            .into_iter()
            .filter(|t| t.hard_step)
            .collect();
        assert_eq!(step.len(), 1);
        assert_eq!(step[0].text, "238");
        // No other tick sits on top of it.
        assert!(
            legend
                .ticks(7)
                .iter()
                .all(|t| t.hard_step || (t.milli - 238_000).abs() >= 4_000)
        );
    }

    #[test]
    fn a_colour_map_over_counts_has_a_legend_in_counts() {
        let colors = ColorList::new(vec![[0, 0, 0], [255, 255, 255]]).unwrap();
        let legend = Legend::from_colors(&colors, 255, None).unwrap();
        assert_eq!(
            (legend.low(), legend.high(), legend.unit()),
            (0, 255_000, "")
        );
        assert_eq!(legend.color_over(0, [9, 9, 9]), [0, 0, 0]);
        assert!(legend.ticks(5).iter().all(|t| t.celsius.is_none()));
    }

    #[test]
    fn a_colour_map_over_a_scale_has_a_legend_in_its_unit() {
        let milli = (0_i64..256)
            .map(|n| Some(340_350 - (340_350 - 89_620) * n / 255))
            .collect();
        let scale = ValueScale::new("K", milli);
        let colors = ColorList::new(vec![[0, 0, 0], [255, 255, 255]]).unwrap();
        let legend = Legend::from_colors(&colors, 255, Some(&scale)).unwrap();
        assert_eq!(
            (legend.low(), legend.high(), legend.unit()),
            (89_620, 340_350, "K")
        );
        // Count 0 is the warm end: the first colour is at the high end of the scale.
        assert_eq!(legend.color_over(340_350, [1, 1, 1]), [0, 0, 0]);
        assert_eq!(legend.color_over(89_620, [1, 1, 1]), [255, 255, 255]);
    }

    #[test]
    fn numbers_are_formatted_without_negative_zero() {
        assert_eq!(format_milli(-35_150, 0), "-35");
        assert_eq!(format_milli(-100, 0), "0");
        assert_eq!(format_milli(2_500, 1), "2.5");
        assert_eq!(format_milli(-2_500, 1), "-2.5");
        assert_eq!(format_milli(237_999, 0), "238");
        assert_eq!(format_milli(5, 3), "0.005");
    }

    #[test]
    fn nice_steps_are_one_two_two_and_a_half_or_five() {
        assert_eq!(nice_step(155_000, 6), 50_000);
        assert_eq!(nice_step(155_000, 12), 20_000);
        assert_eq!(nice_step(100_000, 5), 20_000);
        assert_eq!(nice_step(1_000, 4), 250);
        assert_eq!(nice_step(1_000, 10), 100);
    }

    #[test]
    fn caption_templates_use_the_facts_and_refuse_unknown_fields() {
        let facts = Facts::new([
            ("satellite".to_owned(), "GOES-19".to_owned()),
            ("time".to_owned(), "2026-11-19 12:00 UTC".to_owned()),
            ("nonsense".to_owned(), "x".to_owned()),
        ]);
        assert_eq!(
            expand_template("{satellite}  {region} {time}\n{station}", Some(&facts)).unwrap(),
            ["GOES-19 2026-11-19 12:00 UTC"]
        );
        assert_eq!(
            expand_template("{colour}", Some(&facts)),
            Err(TemplateError::UnknownField("colour".to_owned()))
        );
        assert_eq!(expand_template("{time", None), Err(TemplateError::Unclosed));
        assert!(facts.get("nonsense").is_none());
    }
}
