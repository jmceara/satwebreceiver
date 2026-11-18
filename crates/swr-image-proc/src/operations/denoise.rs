// SPDX-License-Identifier: GPL-3.0-or-later

//! Noise reduction: a median filter, a Gaussian smoothing and an edge-preserving bilateral filter.
//! All three take one grayscale channel at the transmitted bit depth, extend the image at its border
//! by repeating the outermost pixel, and are visual enhancements, not calibrated measurements (the
//! physical scale of the image is dropped).
//!
//! - **Median** (`median`, window 3 x 3 or 5 x 5): each sample becomes the median of its window, so
//!   an isolated wrong pixel (salt and pepper, a bit error) disappears while a step edge stays sharp.
//!   An even number of valid samples (a window that holds fill) takes the rounded mean of the two
//!   middle ones. The window is gathered and sorted (at most 25 values); cost is proportional to
//!   the pixel count times `n log n` of the window, constant memory besides the result.
//! - **Gaussian** (`gaussian`, `sigma`): the separable blur of [`crate::kernels::gaussian`], the same
//!   helper the sharpening uses, in strips of rows.
//! - **Bilateral** (`bilateral`, `radius`, `spatial`, `range`): each sample becomes the mean of its
//!   `(2 radius + 1)^2` window weighted by `exp(-d^2 / 2 spatial^2) * exp(-(Δ)^2 / 2 range^2)`, `d` the
//!   distance in pixels and `Δ` the difference in counts, so neighbours across an edge weigh almost
//!   nothing and the edge is kept. The range weights come from a table indexed by `Δ`. Cost is
//!   proportional to the pixel count times `(2 radius + 1)^2` (radius at most 5, 121 taps), the
//!   most expensive operation of the registry; the memory is the result and the table.
//!
//! **Fill.** The samples equal to the fill count of the image ([`Image::fill`], the lines of an
//! incomplete image that were never received) are left out of every neighbourhood and are not
//! changed, so missing data neither bleeds into received pixels nor is invented. A pixel whose whole
//! window is fill stays as it is. The result keeps the fill count (a valid result that happens to
//! equal it cannot be told apart, as with the histogram operations). The Gaussian with fill defined
//! blurs the valid samples and the validity mask and divides, which needs two more planes of the
//! image while it runs.
//!
//! **Control.** Each filter asks `cancelled` at least once per row (the Gaussian once per strip of
//! rows), returns [`OperationError::Cancelled`] and reports its progress.

use crate::image::Image;
use crate::kernels::gaussian::blur_strips_while;
use crate::operation::{Control, Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params, SCALE_PERCENT};

/// Output rows blurred at a time by the Gaussian.
const STRIP_ROWS: usize = 64;
/// Tenths of a pixel per unit of a sigma.
const SIGMA_SCALE: u32 = 10;
/// The weight of a valid sample in the mask of the Gaussian with fill (a count in a `u16`).
const MASK_WEIGHT: f32 = 4000.0;
/// The largest bilateral radius (pixels).
pub const BILATERAL_MAX_RADIUS: i64 = 5;

fn finish(like: &Image, samples: Vec<u16>) -> Image {
    // The samples are within the depth of `like`, so the shape is always valid.
    Image::new(like.width(), like.height(), like.bits(), samples)
        .map_or_else(|_| like.clone(), |image| image.with_fill(like.fill()))
}

fn gray(image: &Image) -> Result<(), OperationError> {
    if image.is_color() {
        Err(OperationError::ColourInput)
    } else {
        Ok(())
    }
}

/// Runs `per_row(y, out_row)` for every row, asking for cancellation and reporting progress.
fn rows(
    height: usize,
    width: usize,
    control: &Control<'_>,
    mut per_row: impl FnMut(usize, &mut [u16]),
) -> Result<Vec<u16>, OperationError> {
    let mut out = vec![0_u16; width * height];
    for (y, row) in out.chunks_mut(width).enumerate() {
        if (control.cancelled)() {
            return Err(OperationError::Cancelled);
        }
        if y % 16 == 0 {
            (control.progress)(u32::try_from(y * 1000 / height).unwrap_or(1000));
        }
        per_row(y, row);
    }
    (control.progress)(1000);
    Ok(out)
}

/// `value + delta` clamped to `0..len`.
fn clamped(value: usize, delta: isize, len: usize) -> usize {
    value.saturating_add_signed(delta).min(len - 1)
}

fn none() -> Control<'static> {
    Control {
        cancelled: &|| false,
        progress: &|_| {},
    }
}

/// The median filter.
#[derive(Clone, Copy, Debug, Default)]
pub struct Median;

impl Operation for Median {
    fn id(&self) -> &'static str {
        "median"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![ParamDescriptor {
            name: "size",
            kind: ParamKind::Choice {
                options: &["3", "5"],
                default: "3",
            },
            unit: "px",
        }]
    }

    fn apply(&self, image: Image, params: &Params) -> Result<Image, OperationError> {
        self.apply_controlled(image, params, &none())
    }

    fn apply_controlled(
        &self,
        image: Image,
        params: &Params,
        control: &Control<'_>,
    ) -> Result<Image, OperationError> {
        gray(&image)?;
        let radius: isize = if params.choice("size") == "5" { 2 } else { 1 };
        let (w, h) = (image.width() as usize, image.height() as usize);
        let fill = image.fill();
        let src = image.samples();
        let out = rows(h, w, control, |y, row| {
            let mut window = [0_u16; 25];
            for (x, target) in row.iter_mut().enumerate() {
                let centre = src[y * w + x];
                if Some(centre) == fill {
                    *target = centre;
                    continue;
                }
                let mut n = 0;
                for dy in -radius..=radius {
                    let line = clamped(y, dy, h) * w;
                    for dx in -radius..=radius {
                        let v = src[line + clamped(x, dx, w)];
                        if Some(v) != fill {
                            window[n] = v;
                            n += 1;
                        }
                    }
                }
                let valid = &mut window[..n];
                valid.sort_unstable();
                *target = if n % 2 == 1 {
                    valid[n / 2]
                } else {
                    // Two middle samples: their mean, rounded up; the sum fits a u32.
                    u16::try_from(
                        (u32::from(valid[n / 2 - 1]) + u32::from(valid[n / 2])).div_ceil(2),
                    )
                    .unwrap_or(centre)
                };
            }
        })?;
        Ok(finish(&image, out))
    }
}

/// The Gaussian smoothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gaussian;

impl Operation for Gaussian {
    fn id(&self) -> &'static str {
        "gaussian"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![ParamDescriptor {
            name: "sigma",
            kind: ParamKind::Integer {
                min: 3,
                max: 100,
                default: 10,
                scale: SIGMA_SCALE,
            },
            unit: "px",
        }]
    }

    fn apply(&self, image: Image, params: &Params) -> Result<Image, OperationError> {
        self.apply_controlled(image, params, &none())
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    fn apply_controlled(
        &self,
        image: Image,
        params: &Params,
        control: &Control<'_>,
    ) -> Result<Image, OperationError> {
        gray(&image)?;
        let sigma = params.integer("sigma") as f32 / 10.0;
        let (w, h) = (image.width() as usize, image.height() as usize);
        let top = f32::from(image.max_value());
        let src = image.samples();
        let mut out = src.to_vec();
        let mut stopped = false;
        let report = |first: usize, base: u32, span: u32| {
            (control.progress)(base + u32::try_from(first * span as usize / h).unwrap_or(span));
        };
        if let Some(fill) = image.fill() {
            // Valid samples and the validity mask blurred alike; the ratio is the mean of the valid
            // neighbours.
            let valid: Vec<u16> = src.iter().map(|&v| if v == fill { 0 } else { v }).collect();
            let mask: Vec<u16> = src
                .iter()
                .map(|&v| if v == fill { 0 } else { MASK_WEIGHT as u16 })
                .collect();
            let mut weight = vec![0_u16; w * h];
            blur_strips_while(&mask, w, h, 1, sigma, STRIP_ROWS, |first, n, data| {
                if (control.cancelled)() {
                    stopped = true;
                    return false;
                }
                report(first, 0, 500);
                for (t, &d) in weight[first * w..(first + n) * w].iter_mut().zip(data) {
                    *t = d.round().clamp(0.0, 65_535.0) as u16;
                }
                true
            });
            if stopped {
                return Err(OperationError::Cancelled);
            }
            blur_strips_while(&valid, w, h, 1, sigma, STRIP_ROWS, |first, n, data| {
                if (control.cancelled)() {
                    stopped = true;
                    return false;
                }
                report(first, 500, 500);
                let range = first * w..(first + n) * w;
                for (i, (t, &b)) in out[range.clone()].iter_mut().zip(data).enumerate() {
                    let d = f32::from(weight[range.start + i]) / MASK_WEIGHT;
                    if src[range.start + i] != fill && d > 1e-3 {
                        *t = (b / d).round().clamp(0.0, top) as u16;
                    }
                }
                true
            });
        } else {
            blur_strips_while(src, w, h, 1, sigma, STRIP_ROWS, |first, n, data| {
                if (control.cancelled)() {
                    stopped = true;
                    return false;
                }
                report(first, 0, 1000);
                for (t, &b) in out[first * w..(first + n) * w].iter_mut().zip(data) {
                    *t = b.round().clamp(0.0, top) as u16;
                }
                true
            });
        }
        if stopped {
            return Err(OperationError::Cancelled);
        }
        (control.progress)(1000);
        Ok(finish(&image, out))
    }
}

/// The bilateral filter.
#[derive(Clone, Copy, Debug, Default)]
pub struct Bilateral;

impl Operation for Bilateral {
    fn id(&self) -> &'static str {
        "bilateral"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![
            ParamDescriptor {
                name: "radius",
                kind: ParamKind::Integer {
                    min: 1,
                    max: BILATERAL_MAX_RADIUS,
                    default: 2,
                    scale: 1,
                },
                unit: "px",
            },
            ParamDescriptor {
                name: "spatial",
                kind: ParamKind::Integer {
                    min: 3,
                    max: 100,
                    default: 20,
                    scale: SIGMA_SCALE,
                },
                unit: "px",
            },
            ParamDescriptor {
                name: "range",
                kind: ParamKind::Integer {
                    min: 1,
                    max: 10_000,
                    default: 1_000,
                    scale: SCALE_PERCENT,
                },
                unit: "%",
            },
        ]
    }

    fn apply(&self, image: Image, params: &Params) -> Result<Image, OperationError> {
        self.apply_controlled(image, params, &none())
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap
    )]
    fn apply_controlled(
        &self,
        image: Image,
        params: &Params,
        control: &Control<'_>,
    ) -> Result<Image, OperationError> {
        gray(&image)?;
        let radius = params.integer("radius") as isize;
        let spatial_sigma = params.integer("spatial") as f32 / 10.0;
        let max = usize::from(image.max_value());
        let range_sigma = (params.integer("range") as f32 * max as f32 / 10_000.0).max(1e-3);
        let side = (2 * radius + 1) as usize;
        let spatial: Vec<f32> = (-radius..=radius)
            .flat_map(|dy| (-radius..=radius).map(move |dx| (dx, dy)))
            .map(|(dx, dy)| {
                let d2 = (dx * dx + dy * dy) as f32;
                (-d2 / (2.0 * spatial_sigma * spatial_sigma)).exp()
            })
            .collect();
        let range: Vec<f32> = (0..=max)
            .map(|d| {
                let d = d as f32;
                (-(d * d) / (2.0 * range_sigma * range_sigma)).exp()
            })
            .collect();
        let (w, h) = (image.width() as usize, image.height() as usize);
        let fill = image.fill();
        let src = image.samples();
        let out = rows(h, w, control, |y, row| {
            for (x, target) in row.iter_mut().enumerate() {
                let centre = src[y * w + x];
                if Some(centre) == fill {
                    *target = centre;
                    continue;
                }
                let (mut sum, mut total) = (0.0_f32, 0.0_f32);
                for (j, dy) in (-radius..=radius).enumerate() {
                    let line = clamped(y, dy, h) * w;
                    for (i, dx) in (-radius..=radius).enumerate() {
                        let v = src[line + clamped(x, dx, w)];
                        if Some(v) == fill {
                            continue;
                        }
                        let weight = spatial[j * side + i] * range[usize::from(v.abs_diff(centre))];
                        sum += weight * f32::from(v);
                        total += weight;
                    }
                }
                // The centre has weight 1, so `total` is at least 1.
                *target = (sum / total).round().clamp(0.0, max as f32) as u16;
            }
        })?;
        Ok(finish(&image, out))
    }
}

#[cfg(test)]
#[allow(
    clippy::needless_pass_by_value,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
mod tests {
    use super::*;
    use crate::kernels::gaussian::blur_strips;
    use serde_json::json;
    use std::cell::Cell;

    fn run(op: &dyn Operation, image: Image, given: serde_json::Value) -> Image {
        let params = Params::resolve(&op.parameters(), &given).unwrap();
        op.apply(image, &params).unwrap()
    }

    fn flat_with_impulses(bits: u8, base: u16) -> (Image, Vec<usize>) {
        let (w, h) = (16_usize, 12_usize);
        let mut s = vec![base; w * h];
        let hits = vec![3 * w + 3, 5 * w + 10, 9 * w + 6];
        s[hits[0]] = 0;
        s[hits[1]] = u16::MAX >> (16 - bits);
        s[hits[2]] = 0;
        (Image::new(16, 12, bits, s).unwrap(), hits)
    }

    fn step(bits: u8, low: u16, high: u16) -> Image {
        let samples = (0..12).flat_map(|_| (0..16).map(|x| if x < 8 { low } else { high }));
        Image::new(16, 12, bits, samples.collect()).unwrap()
    }

    #[test]
    fn the_median_removes_isolated_impulses_in_both_sizes() {
        for size in ["3", "5"] {
            let (image, hits) = flat_with_impulses(10, 400);
            let out = run(&Median, image, json!({"size": size}));
            assert!(out.samples().iter().all(|&v| v == 400), "size {size}");
            assert!(hits.iter().all(|&i| out.samples()[i] == 400));
        }
    }

    #[test]
    fn the_median_keeps_a_step_edge_and_reference_window_values() {
        let out = run(&Median, step(8, 20, 220), json!({}));
        assert_eq!(out.samples(), step(8, 20, 220).samples());
        // 3 x 3 window 1 2 3 / 4 9 6 / 7 8 5 around the 9: sorted 1..9, median 5.
        let image = Image::new(3, 3, 8, vec![1, 2, 3, 4, 9, 6, 7, 8, 5]).unwrap();
        assert_eq!(run(&Median, image, json!({})).samples()[4], 5);
    }

    #[test]
    fn the_median_leaves_fill_out_of_the_window_and_unchanged() {
        // Fill 0: the window of the centre holds 0 0 0 / 0 40 0 / 10 20 30 -> valid 40 10 20 30 -> 25.
        let image = Image::new(3, 3, 8, vec![0, 0, 0, 0, 40, 0, 10, 20, 30])
            .unwrap()
            .with_fill(Some(0));
        let out = run(&Median, image, json!({}));
        assert_eq!(out.samples()[4], 25);
        assert_eq!(out.samples()[0], 0);
        assert_eq!(out.fill(), Some(0));
    }

    #[test]
    fn gaussian_equals_the_shared_helper_and_keeps_a_flat_image() {
        let (w, h) = (20_usize, 15_usize);
        let samples: Vec<u16> = (0..w * h)
            .map(|n| u16::try_from(n * 7 % 251).unwrap())
            .collect();
        let image = Image::new(20, 15, 8, samples.clone()).unwrap();
        let out = run(&Gaussian, image, json!({"sigma": 15}));
        let mut want = vec![0_u16; w * h];
        blur_strips(&samples, w, h, 1, 1.5, 7, |first, n, data| {
            for (t, &b) in want[first * w..(first + n) * w].iter_mut().zip(data) {
                *t = b.round().clamp(0.0, 255.0) as u16;
            }
        });
        assert_eq!(out.samples(), want.as_slice());
        let flat = Image::new(9, 9, 10, vec![321; 81]).unwrap();
        assert_eq!(run(&Gaussian, flat.clone(), json!({})), flat);
    }

    #[test]
    fn gaussian_with_fill_averages_only_valid_samples() {
        // A valid plateau of 100 next to missing lines (fill 0): the plateau must stay 100, where a
        // plain blur would pull it towards 0.
        let mut s = vec![100_u16; 16 * 12];
        for v in &mut s[..16 * 4] {
            *v = 0;
        }
        let image = Image::new(16, 12, 8, s).unwrap().with_fill(Some(0));
        let out = run(&Gaussian, image, json!({"sigma": 20}));
        assert!(out.samples()[16 * 4..].iter().all(|&v| v == 100));
        assert!(out.samples()[..16 * 4].iter().all(|&v| v == 0));
    }

    #[test]
    fn the_bilateral_keeps_a_step_edge_that_the_gaussian_blurs() {
        let bilateral = run(
            &Bilateral,
            step(8, 50, 200),
            json!({"radius": 3, "spatial": 30, "range": 500}),
        );
        let gaussian = run(&Gaussian, step(8, 50, 200), json!({"sigma": 20}));
        let row = &bilateral.samples()[..16];
        assert_eq!((row[7], row[8]), (50, 200), "{row:?}");
        let g = &gaussian.samples()[..16];
        assert!(g[7] > 70 && g[8] < 180, "{g:?}");
    }

    #[test]
    fn the_bilateral_smooths_small_noise_and_leaves_fill() {
        let (w, h) = (16_usize, 12_usize);
        let s: Vec<u16> = (0..w * h)
            .map(|n| 100 + u16::try_from(n % 2).unwrap() * 6)
            .collect();
        let image = Image::new(16, 12, 8, s).unwrap();
        let out = run(&Bilateral, image, json!({"range": 2000}));
        let spread = out.samples().iter().max().unwrap() - out.samples().iter().min().unwrap();
        assert!(spread < 6, "{spread}");
        // Fill pixels stay and do not enter the mean of their valid neighbours.
        let mut f = vec![100_u16; w * h];
        f[0] = 0;
        let image = Image::new(16, 12, 8, f).unwrap().with_fill(Some(0));
        let out = run(&Bilateral, image, json!({}));
        assert_eq!(out.samples()[0], 0);
        assert!(out.samples()[1..].iter().all(|&v| v == 100));
    }

    #[test]
    fn a_cancelled_filter_stops_with_no_image_and_progress_reaches_the_end() {
        let image = Image::new(64, 300, 8, vec![9; 64 * 300]).unwrap();
        for op in [&Median as &dyn Operation, &Gaussian, &Bilateral] {
            let params = Params::resolve(&op.parameters(), &json!({})).unwrap();
            let calls = Cell::new(0);
            let control = Control {
                cancelled: &|| {
                    calls.set(calls.get() + 1);
                    calls.get() > 2
                },
                progress: &|_| {},
            };
            assert_eq!(
                op.apply_controlled(image.clone(), &params, &control)
                    .unwrap_err(),
                OperationError::Cancelled,
                "{}",
                op.id()
            );
            let last = Cell::new(0);
            let control = Control {
                cancelled: &|| false,
                progress: &|p| {
                    assert!(p >= last.get());
                    last.set(p);
                },
            };
            op.apply_controlled(image.clone(), &params, &control)
                .unwrap();
            assert_eq!(last.get(), 1000, "{}", op.id());
        }
    }

    #[test]
    fn a_colour_image_is_refused() {
        let image = Image::new_color(2, 2, 3, vec![0; 12]).unwrap();
        let params = Params::resolve(&Median.parameters(), &json!({})).unwrap();
        assert_eq!(
            Median.apply(image, &params).unwrap_err(),
            OperationError::ColourInput
        );
    }

    /// Cost on a full disk (5424 x 5424, 10 bits). Run with
    /// `cargo test -p swr-image-proc --release -- --ignored --nocapture denoise_cost`.
    #[test]
    #[ignore = "benchmark"]
    fn denoise_cost() {
        let n = 5424_usize;
        let s: Vec<u16> = (0..n * n)
            .map(|i| u16::try_from((i * 31 + i / n * 17) % 1024).unwrap())
            .collect();
        let image = Image::new(5424, 5424, 10, s).unwrap();
        for (op, given) in [
            (&Median as &dyn Operation, json!({"size": "3"})),
            (&Median, json!({"size": "5"})),
            (&Gaussian, json!({"sigma": 20})),
            (&Bilateral, json!({"radius": 2})),
            (&Bilateral, json!({"radius": 5})),
        ] {
            let params = Params::resolve(&op.parameters(), &given).unwrap();
            let start = std::time::Instant::now();
            op.apply(image.clone(), &params).unwrap();
            eprintln!("{} {given}: {:.2?}", op.id(), start.elapsed());
        }
    }
}
