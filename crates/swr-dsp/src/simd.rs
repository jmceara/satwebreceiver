// SPDX-License-Identifier: GPL-3.0-or-later

//! Explicit SIMD kernels of the hot paths (task 239), each with a portable scalar version that is
//! the reference of its tests and the fallback on other architectures.
//!
//! - **ARM64:** NEON is part of the base architecture (every Raspberry Pi 3/4/5 running a 64-bit
//!   system has it): always used, no run-time detection needed.
//! - **`x86_64`:** SSE2 is part of the base architecture (every 64-bit Windows and Linux computer):
//!   always used.
//! - **Other targets:** the scalar version.
//!
//! The results differ from the scalar version only in the order of the float additions (within a
//! few units in the last place of the sum; the tests bound it). For a given machine they do not
//! depend on how a stream is split into blocks.

use swr_core::Cf32;

/// `Σ taps[k] · window[k]` over the common length: real taps, complex samples.
#[inline]
#[must_use]
pub fn dot_real_complex(taps: &[f32], window: &[Cf32]) -> Cf32 {
    #[cfg(target_arch = "aarch64")]
    {
        neon::dot_real_complex(taps, window)
    }
    #[cfg(target_arch = "x86_64")]
    {
        sse::dot_real_complex(taps, window)
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        scalar_dot_real_complex(taps, window)
    }
}

/// The portable version of [`dot_real_complex`]: eight independent partial sums per component.
#[must_use]
pub fn scalar_dot_real_complex(taps: &[f32], window: &[Cf32]) -> Cf32 {
    const LANES: usize = 8;
    let n = taps.len().min(window.len());
    let (taps, window) = (&taps[..n], &window[..n]);
    let (t_chunks, t_rest) = taps.as_chunks::<LANES>();
    let (w_chunks, w_rest) = window.as_chunks::<LANES>();
    let mut re = [0.0f32; LANES];
    let mut im = [0.0f32; LANES];
    for (tc, wc) in t_chunks.iter().zip(w_chunks) {
        for lane in 0..LANES {
            re[lane] += tc[lane] * wc[lane].re;
            im[lane] += tc[lane] * wc[lane].im;
        }
    }
    let mut sum = Cf32::new(re.iter().sum(), im.iter().sum());
    for (&h, x) in t_rest.iter().zip(w_rest) {
        sum.re += h * x.re;
        sum.im += h * x.im;
    }
    sum
}

/// `Σ taps[k] · (re[k] + j·im[k])` over the length of `taps`: real taps, complex samples stored as
/// separate real and imaginary parts (`re` and `im` at least as long as `taps`).
#[inline]
#[must_use]
pub fn dot_real_split(taps: &[f32], re: &[f32], im: &[f32]) -> Cf32 {
    let n = taps.len();
    let (re, im) = (&re[..n], &im[..n]);
    #[cfg(target_arch = "aarch64")]
    {
        neon::dot_real_split(taps, re, im)
    }
    #[cfg(target_arch = "x86_64")]
    {
        sse::dot_real_split(taps, re, im)
    }
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    {
        scalar_dot_real_split(taps, re, im)
    }
}

/// The portable version of [`dot_real_split`].
#[must_use]
pub fn scalar_dot_real_split(taps: &[f32], re: &[f32], im: &[f32]) -> Cf32 {
    let mut sum = Cf32::default();
    for ((&h, &r), &i) in taps.iter().zip(re).zip(im) {
        sum.re += h * r;
        sum.im += h * i;
    }
    sum
}

/// FIR filtering, real taps, of complex samples stored as separate parts: `out[j] = Σ taps[k] ·
/// x[j + k]` for every `j < out.len()`, with `x = re + j·im` (`re` and `im` at least
/// `out.len() + taps.len() − 1` long). Eight consecutive outputs are computed together: each
/// loaded vector of samples feeds several outputs, the taps stay in registers (on the Cortex-A72
/// the per-output dot product is bound by loads, this form by multiply-adds). The remaining
/// outputs are computed one by one in the same order of additions: every output is the same
/// whether or not it falls in a block.
///
/// # Panics
///
/// When `re` or `im` is shorter than stated.
#[inline]
pub fn fir_real_split(taps: &[f32], re: &[f32], im: &[f32], out: &mut [Cf32]) {
    if out.is_empty() || taps.is_empty() {
        out.fill(Cf32::default());
        return;
    }
    let needed = out.len() + taps.len() - 1;
    let (re, im) = (&re[..needed], &im[..needed]);
    #[cfg(target_arch = "aarch64")]
    let done = neon::fir_real_split_blocks(taps, re, im, out);
    #[cfg(target_arch = "x86_64")]
    let done = sse::fir_real_split_blocks(taps, re, im, out);
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    let done = 0;
    let n = taps.len();
    for (j, y) in out.iter_mut().enumerate().skip(done) {
        *y = sequential_output(taps, &re[j..j + n], &im[j..j + n]);
    }
}

/// One output of [`fir_real_split`] with the additions in the order of the block kernels: one
/// accumulator per component, taps in order, fused multiply-adds on ARM64 (as `vfmaq`), separate
/// multiply and add on other targets (as SSE2). The outputs are therefore bit-identical whichever
/// of them fall in a block, and a stream gives the same values however it is split.
#[inline]
fn sequential_output(taps: &[f32], re: &[f32], im: &[f32]) -> Cf32 {
    let mut sum = Cf32::default();
    for ((&h, &x), &y) in taps.iter().zip(re).zip(im) {
        #[cfg(target_arch = "aarch64")]
        {
            sum.re = h.mul_add(x, sum.re);
            sum.im = h.mul_add(y, sum.im);
        }
        #[cfg(not(target_arch = "aarch64"))]
        {
            sum.re += h * x;
            sum.im += h * y;
        }
    }
    sum
}

/// The portable version of [`fir_real_split`] (the reference of the tests).
pub fn scalar_fir_real_split(taps: &[f32], re: &[f32], im: &[f32], out: &mut [Cf32]) {
    let n = taps.len();
    for (j, y) in out.iter_mut().enumerate() {
        *y = scalar_dot_real_split(taps, &re[j..j + n], &im[j..j + n]);
    }
}

/// `a · b + c`: one fused operation where the base architecture has it (ARM64, as the NEON
/// kernels), a multiplication and an addition elsewhere (as the SSE2 kernels; a fused operation
/// without the instruction would be a library call). Loops over small arrays written with it
/// become vector multiply-adds.
#[allow(clippy::inline_always)] // folds into the kernels; a call would cost more than the body
#[inline(always)]
#[must_use]
pub fn fused(a: f32, b: f32, c: f32) -> f32 {
    #[cfg(target_arch = "aarch64")]
    {
        a.mul_add(b, c)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        a * b + c
    }
}

/// Sine and cosine of `x` (radians, `|x| ≤ 64`), absolute error below 10⁻⁶: the angle is reduced
/// to `r ∈ [−π/4, π/4]` around the nearest multiple `q·π/2` (two-constant reduction), `sin r` and
/// `cos r` are degree-7 and degree-8 Taylor polynomials (truncation error below 3.2·10⁻⁷ at π/4),
/// and the pair is swapped and negated by `q mod 4` without branches (a branch on the quadrant is
/// mispredicted whenever the phase wanders across a boundary). Plain arithmetic with [`fused`]
/// multiply-adds; no branch and no table, so a loop over a small array of angles is computed with
/// vector instructions, each angle exactly as alone.
#[inline]
#[must_use]
pub fn sin_cos(x: f32) -> (f32, f32) {
    // π/2 = HI + LO, HI with 17 significant bits: `q · HI` is exact for |q| < 2⁷.
    const HI: f32 = 1.570_785_5;
    const LO: f32 = 1.080_433_4e-5;
    let scaled = x * std::f32::consts::FRAC_2_PI;
    #[allow(clippy::cast_possible_truncation)]
    let quadrant = (scaled + 0.5f32.copysign(scaled)) as i32;
    #[allow(clippy::cast_precision_loss)]
    let qf = quadrant as f32;
    let reduced = fused(-qf, LO, fused(-qf, HI, x));
    let r2 = reduced * reduced;
    let sin_poly = fused(
        r2,
        fused(r2, fused(r2, -1.0 / 5040.0, 1.0 / 120.0), -1.0 / 6.0),
        1.0,
    );
    let sin = reduced * sin_poly;
    let cos = fused(
        r2,
        fused(
            r2,
            fused(r2, fused(r2, 1.0 / 40_320.0, -1.0 / 720.0), 1.0 / 24.0),
            -0.5,
        ),
        1.0,
    );
    // Odd quadrants swap the pair; quadrants 2 and 3 negate the sine, 1 and 2 the cosine.
    let swap = quadrant & 1 != 0;
    let (sine, cosine) = if swap { (cos, sin) } else { (sin, cos) };
    #[allow(clippy::cast_sign_loss)]
    let (sin_sign, cos_sign) = (
        ((quadrant as u32) & 2) << 30,
        ((quadrant.wrapping_add(1) as u32) & 2) << 30,
    );
    (
        f32::from_bits(sine.to_bits() ^ sin_sign),
        f32::from_bits(cosine.to_bits() ^ cos_sign),
    )
}

/// Samples per group of the group kernels below.
pub const GROUP: usize = 8;

/// Position of each sample in its group.
const RAMP: [f32; GROUP] = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];

/// Sum of the values of a group in the order the group kernels use:
/// `((v0 + v1) + (v2 + v3)) + ((v4 + v5) + (v6 + v7))`.
#[inline]
#[must_use]
pub fn group_sum(v: &[f32; GROUP]) -> f32 {
    ((v[0] + v[1]) + (v[2] + v[3])) + ((v[4] + v[5]) + (v[6] + v[7]))
}

/// Gain control of one group: `y = gain · x` and the magnitudes `|x|` of its samples.
#[inline]
pub fn gain_group(x: &[Cf32; GROUP], gain: f32, y: &mut [Cf32; GROUP]) -> [f32; GROUP] {
    #[cfg(target_arch = "aarch64")]
    {
        neon::gain_group(x, gain, y)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        scalar_gain_group(x, gain, y)
    }
}

/// The portable version of [`gain_group`]: each sample as alone.
pub fn scalar_gain_group(x: &[Cf32; GROUP], gain: f32, y: &mut [Cf32; GROUP]) -> [f32; GROUP] {
    let mut magnitudes = [0.0f32; GROUP];
    for k in 0..GROUP {
        magnitudes[k] = (x[k].re * x[k].re + x[k].im * x[k].im).sqrt();
        y[k] = Cf32::new(x[k].re * gain, x[k].im * gain);
    }
    magnitudes
}

/// `x` rotated by `−phase` (`|phase| ≤ 64`), with the phase error of a binary constellation
/// `clip(Re y · Im y, ±1)` and the squares of the two components of the result.
#[inline]
#[must_use]
pub fn rotate(x: Cf32, phase: f32) -> (Cf32, f32, f32, f32) {
    let (sin, cos) = sin_cos(phase);
    let re = fused(x.im, sin, x.re * cos);
    let im = fused(-x.re, sin, x.im * cos);
    (
        Cf32::new(re, im),
        (re * im).clamp(-1.0, 1.0),
        re * re,
        im * im,
    )
}

/// The sums a carrier loop takes of a group: `[Σe, Σ(G − k)·e_k, Σi2, Σq2]`, each in the order
/// of [`group_sum`].
#[inline]
#[must_use]
pub fn rotation_sums(e: &[f32; GROUP], i2: &[f32; GROUP], q2: &[f32; GROUP]) -> [f32; 4] {
    let mut weighted = [0.0f32; GROUP];
    for k in 0..GROUP {
        weighted[k] = (8.0 - RAMP[k]) * e[k];
    }
    [
        group_sum(e),
        group_sum(&weighted),
        group_sum(i2),
        group_sum(q2),
    ]
}

/// Carrier removal of one group: sample `k` rotated by `−(phase + k·frequency)` exactly as
/// [`rotate`] does, and the [`rotation_sums`] of the group.
#[inline]
pub fn rotate_group(
    x: &[Cf32; GROUP],
    phase: f32,
    frequency: f32,
    y: &mut [Cf32; GROUP],
) -> [f32; 4] {
    #[cfg(target_arch = "aarch64")]
    {
        neon::rotate_group(x, phase, frequency, y)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        scalar_rotate_group(x, phase, frequency, y)
    }
}

/// The portable version of [`rotate_group`].
pub fn scalar_rotate_group(
    x: &[Cf32; GROUP],
    phase: f32,
    frequency: f32,
    y: &mut [Cf32; GROUP],
) -> [f32; 4] {
    let (mut e, mut i2, mut q2) = ([0.0f32; GROUP], [0.0f32; GROUP], [0.0f32; GROUP]);
    for k in 0..GROUP {
        (y[k], e[k], i2[k], q2[k]) = rotate(x[k], phase + RAMP[k] * frequency);
    }
    rotation_sums(&e, &i2, &q2)
}

/// The soft symbol of an in-phase value at `scale`: `clip(round(re · scale), ±127)`.
#[inline]
#[must_use]
pub fn soft_symbol(re: f32, scale: f32) -> i8 {
    #[allow(clippy::cast_possible_truncation)]
    let value = (re * scale).round().clamp(-127.0, 127.0) as i8;
    value
}

/// Soft symbols of one group ([`soft_symbol`] of each in-phase component) and the magnitudes
/// `|Re y|`.
#[inline]
pub fn soft_group(y: &[Cf32; GROUP], scale: f32, out: &mut [i8; GROUP]) -> [f32; GROUP] {
    #[cfg(target_arch = "aarch64")]
    {
        neon::soft_group(y, scale, out)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        scalar_soft_group(y, scale, out)
    }
}

/// The portable version of [`soft_group`].
pub fn scalar_soft_group(y: &[Cf32; GROUP], scale: f32, out: &mut [i8; GROUP]) -> [f32; GROUP] {
    let mut magnitudes = [0.0f32; GROUP];
    for k in 0..GROUP {
        magnitudes[k] = y[k].re.abs();
        out[k] = soft_symbol(y[k].re, scale);
    }
    magnitudes
}

/// `Σ paired[2k] · window[k]` over whole pairs of samples: real taps stored twice each
/// (`h0 h0 h1 h1 …`, the layout of the interleaved samples), complex samples. One partial sum per
/// component and sample parity, taps in order with [`fused`] multiply-adds.
#[inline]
#[must_use]
pub fn dot_paired(paired: &[f32], window: &[Cf32]) -> Cf32 {
    #[cfg(target_arch = "aarch64")]
    {
        neon::dot_paired(paired, window)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        scalar_dot_paired(paired, window)
    }
}

/// The portable version of [`dot_paired`].
#[must_use]
pub fn scalar_dot_paired(paired: &[f32], window: &[Cf32]) -> Cf32 {
    let mut sums = [0.0f32; 4];
    for (h, x) in paired
        .as_chunks::<4>()
        .0
        .iter()
        .zip(window.as_chunks::<2>().0)
    {
        let samples = [x[0].re, x[0].im, x[1].re, x[1].im];
        for lane in 0..4 {
            sums[lane] = fused(h[lane], samples[lane], sums[lane]);
        }
    }
    Cf32::new(sums[0] + sums[2], sums[1] + sums[3])
}

/// Mueller & Müller timing errors of four consecutive symbols `y[2..6]` after `y[0]` and `y[1]`:
/// for symbol `k`, with `c = sgn(Re) + j·sgn(Im)` (`sgn 0 = 1`),
/// `e = clip(Re[(y_k − y_{k−2})·c*_{k−1}] − Re[(c_k − c_{k−2})·y*_{k−1}], ±1)`. Also the sums of
/// the magnitudes and of the powers of the four symbols, each as `(v0 + v1) + (v2 + v3)`.
#[inline]
#[must_use]
pub fn timing_errors(y: &[Cf32; 6]) -> ([f32; 4], f32, f32) {
    #[cfg(target_arch = "aarch64")]
    {
        neon::timing_errors(y)
    }
    #[cfg(not(target_arch = "aarch64"))]
    {
        scalar_timing_errors(y)
    }
}

/// The portable version of [`timing_errors`].
#[must_use]
pub fn scalar_timing_errors(y: &[Cf32; 6]) -> ([f32; 4], f32, f32) {
    let sign = |v: f32| if v >= 0.0 { 1.0f32 } else { -1.0 };
    let (mut errors, mut magnitudes, mut powers) = ([0.0f32; 4], [0.0f32; 4], [0.0f32; 4]);
    for k in 0..4 {
        let (current, last, older) = (y[k + 2], y[k + 1], y[k]);
        let symbols_term =
            (current.re - older.re) * sign(last.re) + (current.im - older.im) * sign(last.im);
        let decisions_term = (sign(current.re) - sign(older.re)) * last.re
            + (sign(current.im) - sign(older.im)) * last.im;
        errors[k] = (symbols_term - decisions_term).clamp(-1.0, 1.0);
        powers[k] = current.re * current.re + current.im * current.im;
        magnitudes[k] = powers[k].sqrt();
    }
    (
        errors,
        (magnitudes[0] + magnitudes[1]) + (magnitudes[2] + magnitudes[3]),
        (powers[0] + powers[1]) + (powers[2] + powers[3]),
    )
}

#[cfg(target_arch = "aarch64")]
mod neon {
    use std::arch::aarch64::{
        float32x4_t, float32x4x2_t, vabsq_f32, vadd_f32, vaddq_f32, vaddq_s32, vaddvq_f32,
        vandq_u32, vbslq_f32, vcgezq_f32, vcombine_s16, vcvtq_f32_s32, vcvtq_s32_f32, vdupq_n_f32,
        vdupq_n_s32, vdupq_n_u32, veorq_u32, vfmaq_f32, vfmaq_laneq_f32, vfmaq_n_f32, vfmsq_f32,
        vget_high_f32, vget_low_f32, vgetq_lane_f32, vld1q_f32, vld2q_f32, vmaxq_f32, vminq_f32,
        vmulq_f32, vmulq_n_f32, vorrq_u32, vpaddq_f32, vqmovn_s16, vqmovn_s32,
        vreinterpretq_f32_u32, vreinterpretq_u32_f32, vreinterpretq_u32_s32, vrndaq_f32,
        vshlq_n_u32, vsqrtq_f32, vst1_f32, vst1_s8, vst1q_f32, vst2q_f32, vsubq_f32, vtstq_s32,
        vuzp1q_f32,
    };

    use swr_core::Cf32;

    /// Four taps per step: `vld2q` splits four complex samples into a real and an imaginary
    /// vector, one fused multiply-add per component. Four accumulators per component in rotation,
    /// so that consecutive multiply-adds do not wait for each other; a tail of fewer than four taps
    /// is scalar.
    #[allow(unsafe_code)]
    #[inline]
    pub(super) fn dot_real_complex(taps: &[f32], window: &[Cf32]) -> Cf32 {
        let len = taps.len().min(window.len());
        let steps = len / 4;
        let tp = taps.as_ptr();
        // `Cf32` is `#[repr(C)] { re: f32, im: f32 }`: a slice of `len` samples is `2·len` contiguous
        // `f32` values.
        let wp = window.as_ptr().cast::<f32>();
        // SAFETY: NEON is mandatory on AArch64. Step `k` reads taps `4k..4k + 4` and samples
        // `4k..4k + 4` (floats `8k..8k + 8`) with `4k + 4 ≤ steps · 4 ≤ len`, inside both slices;
        // the loads have no alignment requirement.
        let (re, im) = unsafe {
            let mut re = [vdupq_n_f32(0.0); 4];
            let mut im = [vdupq_n_f32(0.0); 4];
            let mut step = 0;
            while step + 4 <= steps {
                for lane in 0..4 {
                    let first = 4 * (step + lane);
                    let tap = vld1q_f32(tp.add(first));
                    let pair = vld2q_f32(wp.add(2 * first));
                    re[lane] = vfmaq_f32(re[lane], tap, pair.0);
                    im[lane] = vfmaq_f32(im[lane], tap, pair.1);
                }
                step += 4;
            }
            for lane in 0..steps - step {
                let first = 4 * (step + lane);
                let tap = vld1q_f32(tp.add(first));
                let pair = vld2q_f32(wp.add(2 * first));
                re[lane] = vfmaq_f32(re[lane], tap, pair.0);
                im[lane] = vfmaq_f32(im[lane], tap, pair.1);
            }
            (
                vaddvq_f32(vaddq_f32(vaddq_f32(re[0], re[1]), vaddq_f32(re[2], re[3]))),
                vaddvq_f32(vaddq_f32(vaddq_f32(im[0], im[1]), vaddq_f32(im[2], im[3]))),
            )
        };
        let mut sum = Cf32::new(re, im);
        for (&h, x) in taps[steps * 4..len].iter().zip(&window[steps * 4..len]) {
            sum.re += h * x.re;
            sum.im += h * x.im;
        }
        sum
    }

    /// Eight taps per step, two accumulators per component.
    #[allow(unsafe_code)]
    #[inline]
    pub(super) fn dot_real_split(taps: &[f32], re: &[f32], im: &[f32]) -> Cf32 {
        let n = taps.len().min(re.len()).min(im.len());
        let (tp, rp, ip) = (taps.as_ptr(), re.as_ptr(), im.as_ptr());
        let mut k = 0;
        // SAFETY: NEON is mandatory on AArch64. Every load reads 4 values at offsets `k..k + 4`
        // with `k + 4 ≤ n`, inside the three slices; no alignment requirement.
        let (sre, sim) = unsafe {
            let (mut r0, mut r1) = (vdupq_n_f32(0.0), vdupq_n_f32(0.0));
            let (mut i0, mut i1) = (vdupq_n_f32(0.0), vdupq_n_f32(0.0));
            while k + 8 <= n {
                let h0 = vld1q_f32(tp.add(k));
                let h1 = vld1q_f32(tp.add(k + 4));
                r0 = vfmaq_f32(r0, h0, vld1q_f32(rp.add(k)));
                i0 = vfmaq_f32(i0, h0, vld1q_f32(ip.add(k)));
                r1 = vfmaq_f32(r1, h1, vld1q_f32(rp.add(k + 4)));
                i1 = vfmaq_f32(i1, h1, vld1q_f32(ip.add(k + 4)));
                k += 8;
            }
            if k + 4 <= n {
                let h0 = vld1q_f32(tp.add(k));
                r0 = vfmaq_f32(r0, h0, vld1q_f32(rp.add(k)));
                i0 = vfmaq_f32(i0, h0, vld1q_f32(ip.add(k)));
                k += 4;
            }
            (vaddvq_f32(vaddq_f32(r0, r1)), vaddvq_f32(vaddq_f32(i0, i1)))
        };
        let mut sum = Cf32::new(sre, sim);
        for ((&h, &x), &y) in taps[k..n].iter().zip(&re[k..n]).zip(&im[k..n]) {
            sum.re += h * x;
            sum.im += h * y;
        }
        sum
    }

    /// Blocks of eight outputs; returns how many outputs were written (a multiple of eight).
    /// Four taps per step with lane-indexed multiply-adds; a remainder of taps (fewer than
    /// four) with broadcast multiply-adds.
    #[allow(unsafe_code)]
    #[inline]
    pub(super) fn fir_real_split_blocks(
        taps: &[f32],
        re: &[f32],
        im: &[f32],
        out: &mut [Cf32],
    ) -> usize {
        let n = taps.len();
        let blocks = out.len() / 8;
        if re.len() < out.len() + n - 1 || im.len() < out.len() + n - 1 {
            return 0;
        }
        let whole = n - n % 4;
        let (tp, rp, ip) = (taps.as_ptr(), re.as_ptr(), im.as_ptr());
        let op = out.as_mut_ptr().cast::<f32>();
        // SAFETY: NEON is mandatory on AArch64. Block `b` computes outputs `8b..8b + 8` and reads
        // samples `8b + k .. 8b + k + 8` for taps `k < n`: the last index is
        // `8·blocks − 1 + n − 1 < out.len() + n − 1 ≤ re.len(), im.len()` (checked above). Tap
        // loads read `k..k + 4` with `k + 4 ≤ whole ≤ n`. The stores write the 16 floats of
        // outputs `8b..8b + 8` (`Cf32` is `#[repr(C)]`, two `f32`), inside `out`.
        unsafe {
            for b in 0..blocks {
                let base = 8 * b;
                let (rb, ib) = (rp.add(base), ip.add(base));
                let (mut r0, mut r1) = (vdupq_n_f32(0.0), vdupq_n_f32(0.0));
                let (mut i0, mut i1) = (vdupq_n_f32(0.0), vdupq_n_f32(0.0));
                let mut k = 0;
                macro_rules! step {
                    ($h:expr, $lane:literal) => {{
                        let kk = k + $lane;
                        r0 = vfmaq_laneq_f32::<$lane>(r0, vld1q_f32(rb.add(kk)), $h);
                        r1 = vfmaq_laneq_f32::<$lane>(r1, vld1q_f32(rb.add(kk + 4)), $h);
                        i0 = vfmaq_laneq_f32::<$lane>(i0, vld1q_f32(ib.add(kk)), $h);
                        i1 = vfmaq_laneq_f32::<$lane>(i1, vld1q_f32(ib.add(kk + 4)), $h);
                    }};
                }
                while k < whole {
                    let h = vld1q_f32(tp.add(k));
                    step!(h, 0);
                    step!(h, 1);
                    step!(h, 2);
                    step!(h, 3);
                    k += 4;
                }
                while k < n {
                    let h = *tp.add(k);
                    r0 = vfmaq_n_f32(r0, vld1q_f32(rb.add(k)), h);
                    r1 = vfmaq_n_f32(r1, vld1q_f32(rb.add(k + 4)), h);
                    i0 = vfmaq_n_f32(i0, vld1q_f32(ib.add(k)), h);
                    i1 = vfmaq_n_f32(i1, vld1q_f32(ib.add(k + 4)), h);
                    k += 1;
                }
                vst2q_f32(op.add(2 * base), float32x4x2_t(r0, i0));
                vst2q_f32(op.add(2 * base + 8), float32x4x2_t(r1, i1));
            }
        }
        8 * blocks
    }

    /// The interleaved floats of a slice of samples.
    #[allow(clippy::inline_always)] // a pointer cast inside the kernels
    #[inline(always)]
    fn floats(x: &[Cf32]) -> *const f32 {
        // `Cf32` is `#[repr(C)] { re: f32, im: f32 }`: `n` samples are `2n` contiguous `f32`.
        x.as_ptr().cast::<f32>()
    }

    /// The four values of a vector.
    #[allow(unsafe_code, clippy::inline_always)] // one store inside the kernels
    #[inline(always)]
    fn lanes(v: float32x4_t) -> [f32; 4] {
        let mut out = [0.0f32; 4];
        // SAFETY: NEON is mandatory on AArch64; the store writes the 4 floats of `out`.
        unsafe { vst1q_f32(out.as_mut_ptr(), v) };
        out
    }

    /// [`super::gain_group`]: the squares of the interleaved floats added in pairs are the
    /// powers `re² + im²` (the additions of the scalar version), their square roots the
    /// magnitudes.
    #[allow(unsafe_code)]
    #[inline]
    pub(super) fn gain_group(x: &[Cf32; 8], gain: f32, y: &mut [Cf32; 8]) -> [f32; 8] {
        let (xp, yp) = (floats(x), y.as_mut_ptr().cast::<f32>());
        let mut magnitudes = [0.0f32; 8];
        // SAFETY: NEON is mandatory on AArch64. `x` and `y` are 8 samples, 16 contiguous floats
        // each: the loads and stores at float offsets 0, 4, 8, 12 stay inside; `magnitudes` has
        // 8 floats for the stores at 0 and 4. No alignment requirement.
        unsafe {
            for half in 0..2 {
                let a = vld1q_f32(xp.add(8 * half));
                let b = vld1q_f32(xp.add(8 * half + 4));
                vst1q_f32(yp.add(8 * half), vmulq_n_f32(a, gain));
                vst1q_f32(yp.add(8 * half + 4), vmulq_n_f32(b, gain));
                let powers = vpaddq_f32(vmulq_f32(a, a), vmulq_f32(b, b));
                vst1q_f32(magnitudes.as_mut_ptr().add(4 * half), vsqrtq_f32(powers));
            }
        }
        magnitudes
    }

    /// [`super::sin_cos`] of four angles, operation for operation.
    #[allow(unsafe_code)]
    #[inline(always)]
    fn sin_cos(x: float32x4_t) -> (float32x4_t, float32x4_t) {
        const HI: f32 = 1.570_785_5;
        const LO: f32 = 1.080_433_4e-5;
        // SAFETY: NEON is mandatory on AArch64; register operations only.
        unsafe {
            let scaled = vmulq_n_f32(x, std::f32::consts::FRAC_2_PI);
            // 0.5 with the sign of `scaled`.
            let half = vreinterpretq_f32_u32(vorrq_u32(
                vandq_u32(vreinterpretq_u32_f32(scaled), vdupq_n_u32(0x8000_0000)),
                vdupq_n_u32(0.5f32.to_bits()),
            ));
            let quadrant = vcvtq_s32_f32(vaddq_f32(scaled, half));
            let qf = vcvtq_f32_s32(quadrant);
            let reduced = vfmsq_f32(vfmsq_f32(x, qf, vdupq_n_f32(HI)), qf, vdupq_n_f32(LO));
            let r2 = vmulq_f32(reduced, reduced);
            let mut sin = vfmaq_f32(vdupq_n_f32(1.0 / 120.0), r2, vdupq_n_f32(-1.0 / 5040.0));
            sin = vfmaq_f32(vdupq_n_f32(-1.0 / 6.0), r2, sin);
            sin = vfmaq_f32(vdupq_n_f32(1.0), r2, sin);
            sin = vmulq_f32(reduced, sin);
            let mut cos = vfmaq_f32(vdupq_n_f32(-1.0 / 720.0), r2, vdupq_n_f32(1.0 / 40_320.0));
            cos = vfmaq_f32(vdupq_n_f32(1.0 / 24.0), r2, cos);
            cos = vfmaq_f32(vdupq_n_f32(-0.5), r2, cos);
            cos = vfmaq_f32(vdupq_n_f32(1.0), r2, cos);
            let swap = vtstq_s32(quadrant, vdupq_n_s32(1));
            let sine = vbslq_f32(swap, cos, sin);
            let cosine = vbslq_f32(swap, sin, cos);
            let two = vdupq_n_u32(2);
            let sin_sign = vshlq_n_u32::<30>(vandq_u32(vreinterpretq_u32_s32(quadrant), two));
            let cos_sign = vshlq_n_u32::<30>(vandq_u32(
                vreinterpretq_u32_s32(vaddq_s32(quadrant, vdupq_n_s32(1))),
                two,
            ));
            (
                vreinterpretq_f32_u32(veorq_u32(vreinterpretq_u32_f32(sine), sin_sign)),
                vreinterpretq_f32_u32(veorq_u32(vreinterpretq_u32_f32(cosine), cos_sign)),
            )
        }
    }

    /// [`super::rotate_group`]: four samples per step, each lane the operations of
    /// [`super::rotate`]; the four sums by pairwise additions in the order of
    /// [`super::group_sum`].
    #[allow(unsafe_code)]
    #[inline]
    pub(super) fn rotate_group(
        x: &[Cf32; 8],
        phase: f32,
        frequency: f32,
        y: &mut [Cf32; 8],
    ) -> [f32; 4] {
        const RAMP: [f32; 8] = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0];
        const WEIGHTS: [f32; 8] = [8.0, 7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0];
        let (xp, yp) = (floats(x), y.as_mut_ptr().cast::<f32>());
        // SAFETY: NEON is mandatory on AArch64. `x` and `y` are 8 samples, 16 contiguous floats
        // each: `vld2q`/`vst2q` at float offsets 0 and 8 read and write 8 floats inside;
        // `RAMP` and `WEIGHTS` have 8 floats for the loads at 0 and 4. No alignment requirement.
        unsafe {
            let (one, minus_one) = (vdupq_n_f32(1.0), vdupq_n_f32(-1.0));
            let mut e = [vdupq_n_f32(0.0); 2];
            let mut w = [vdupq_n_f32(0.0); 2];
            let mut i2 = [vdupq_n_f32(0.0); 2];
            let mut q2 = [vdupq_n_f32(0.0); 2];
            for half in 0..2 {
                let ramp = vld1q_f32(RAMP.as_ptr().add(4 * half));
                let angle = vaddq_f32(vdupq_n_f32(phase), vmulq_n_f32(ramp, frequency));
                let (sin, cos) = sin_cos(angle);
                let pair = vld2q_f32(xp.add(8 * half));
                let re = vfmaq_f32(vmulq_f32(pair.0, cos), pair.1, sin);
                let im = vfmsq_f32(vmulq_f32(pair.1, cos), pair.0, sin);
                vst2q_f32(yp.add(8 * half), float32x4x2_t(re, im));
                e[half] = vmaxq_f32(vminq_f32(vmulq_f32(re, im), one), minus_one);
                w[half] = vmulq_f32(vld1q_f32(WEIGHTS.as_ptr().add(4 * half)), e[half]);
                i2[half] = vmulq_f32(re, re);
                q2[half] = vmulq_f32(im, im);
            }
            let errors = vpaddq_f32(vpaddq_f32(e[0], e[1]), vpaddq_f32(w[0], w[1]));
            let energy = vpaddq_f32(vpaddq_f32(i2[0], i2[1]), vpaddq_f32(q2[0], q2[1]));
            lanes(vpaddq_f32(errors, energy))
        }
    }

    /// [`super::soft_group`]: the in-phase components of eight symbols, scaled, rounded half
    /// away from zero, clipped and narrowed.
    #[allow(unsafe_code)]
    #[inline]
    pub(super) fn soft_group(y: &[Cf32; 8], scale: f32, out: &mut [i8; 8]) -> [f32; 8] {
        let yp = floats(y);
        let mut magnitudes = [0.0f32; 8];
        // SAFETY: NEON is mandatory on AArch64. `y` is 8 samples, 16 contiguous floats: the
        // loads at float offsets 0, 4, 8, 12 stay inside; `magnitudes` has 8 floats for the
        // stores at 0 and 4, `out` 8 octets for the store. No alignment requirement.
        unsafe {
            let (high, low) = (vdupq_n_f32(127.0), vdupq_n_f32(-127.0));
            let mut narrow = [vqmovn_s32(vdupq_n_s32(0)); 2];
            for (half, slot) in narrow.iter_mut().enumerate() {
                let re = vuzp1q_f32(vld1q_f32(yp.add(8 * half)), vld1q_f32(yp.add(8 * half + 4)));
                vst1q_f32(magnitudes.as_mut_ptr().add(4 * half), vabsq_f32(re));
                let rounded = vrndaq_f32(vmulq_n_f32(re, scale));
                let clipped = vminq_f32(vmaxq_f32(rounded, low), high);
                *slot = vqmovn_s32(vcvtq_s32_f32(clipped));
            }
            vst1_s8(
                out.as_mut_ptr(),
                vqmovn_s16(vcombine_s16(narrow[0], narrow[1])),
            );
        }
        magnitudes
    }

    /// [`super::dot_paired`]: one vector multiply-add per pair of samples.
    #[allow(unsafe_code)]
    #[inline]
    pub(super) fn dot_paired(paired: &[f32], window: &[Cf32]) -> Cf32 {
        let steps = (paired.len() / 4).min(window.len() / 2);
        let (tp, wp) = (paired.as_ptr(), floats(window));
        let mut out = [0.0f32; 2];
        // SAFETY: NEON is mandatory on AArch64. Step `k < steps` reads floats `4k..4k + 4` of
        // `paired` (`4·steps ≤ paired.len()`) and of the samples (`4·steps ≤ 2·window.len()`
        // floats); the store writes the 2 floats of `out`. No alignment requirement.
        unsafe {
            let mut sums = vdupq_n_f32(0.0);
            for k in 0..steps {
                sums = vfmaq_f32(sums, vld1q_f32(tp.add(4 * k)), vld1q_f32(wp.add(4 * k)));
            }
            vst1_f32(
                out.as_mut_ptr(),
                vadd_f32(vget_low_f32(sums), vget_high_f32(sums)),
            );
        }
        Cf32::new(out[0], out[1])
    }

    /// [`super::timing_errors`]: the four symbols as lanes.
    #[allow(unsafe_code)]
    #[inline]
    pub(super) fn timing_errors(y: &[Cf32; 6]) -> ([f32; 4], f32, f32) {
        let p = floats(y);
        // SAFETY: NEON is mandatory on AArch64. `y` is 6 samples, 12 contiguous floats: the
        // three `vld2q` read 8 floats at float offsets 0, 2 and 4. No alignment requirement.
        unsafe {
            let (one, minus_one) = (vdupq_n_f32(1.0), vdupq_n_f32(-1.0));
            let sign = |v: float32x4_t| vbslq_f32(vcgezq_f32(v), one, minus_one);
            let older = vld2q_f32(p);
            let last = vld2q_f32(p.add(2));
            let current = vld2q_f32(p.add(4));
            let symbols_term = vaddq_f32(
                vmulq_f32(vsubq_f32(current.0, older.0), sign(last.0)),
                vmulq_f32(vsubq_f32(current.1, older.1), sign(last.1)),
            );
            let decisions_term = vaddq_f32(
                vmulq_f32(vsubq_f32(sign(current.0), sign(older.0)), last.0),
                vmulq_f32(vsubq_f32(sign(current.1), sign(older.1)), last.1),
            );
            let errors = vmaxq_f32(
                vminq_f32(vsubq_f32(symbols_term, decisions_term), one),
                minus_one,
            );
            let powers = vaddq_f32(
                vmulq_f32(current.0, current.0),
                vmulq_f32(current.1, current.1),
            );
            let pairs = vpaddq_f32(vsqrtq_f32(powers), powers);
            let sums = vpaddq_f32(pairs, pairs);
            (
                lanes(errors),
                vgetq_lane_f32::<0>(sums),
                vgetq_lane_f32::<1>(sums),
            )
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod sse {
    use std::arch::x86_64::{
        __m128, _mm_add_ps, _mm_loadu_ps, _mm_mul_ps, _mm_set1_ps, _mm_setzero_ps, _mm_storeu_ps,
        _mm_unpackhi_ps, _mm_unpacklo_ps,
    };

    use swr_core::Cf32;

    /// Eight taps per iteration: each tap is duplicated (`h0 h0 h1 h1`) and multiplied with the
    /// interleaved samples (`re0 im0 re1 im1`); the even lanes accumulate the real part, the odd
    /// lanes the imaginary part.
    #[allow(unsafe_code)]
    #[inline]
    pub(super) fn dot_real_complex(taps: &[f32], window: &[Cf32]) -> Cf32 {
        let n = taps.len().min(window.len());
        let blocks = n / 8;
        let tp = taps.as_ptr();
        // `Cf32` is `#[repr(C)] { re: f32, im: f32 }`: `n` samples are `2n` contiguous `f32`.
        let wp = window.as_ptr().cast::<f32>();
        let mut lanes = [0.0f32; 4];
        // SAFETY: SSE2 is mandatory on x86_64. Each iteration reads taps `i..i + 8` and samples
        // `i..i + 8` (floats `2i..2i + 16`) with `i + 8 ≤ blocks · 8 ≤ n`, inside both slices;
        // unaligned loads; the store writes the 4-element local array.
        unsafe {
            let mut acc: [__m128; 4] = [_mm_setzero_ps(); 4];
            for b in 0..blocks {
                let i = b * 8;
                let h0 = _mm_loadu_ps(tp.add(i));
                let h1 = _mm_loadu_ps(tp.add(i + 4));
                let pairs = [
                    _mm_unpacklo_ps(h0, h0),
                    _mm_unpackhi_ps(h0, h0),
                    _mm_unpacklo_ps(h1, h1),
                    _mm_unpackhi_ps(h1, h1),
                ];
                for (k, (a, h)) in acc.iter_mut().zip(pairs).enumerate() {
                    let x = _mm_loadu_ps(wp.add(2 * i + 4 * k));
                    *a = _mm_add_ps(*a, _mm_mul_ps(h, x));
                }
            }
            let total = _mm_add_ps(_mm_add_ps(acc[0], acc[1]), _mm_add_ps(acc[2], acc[3]));
            _mm_storeu_ps(lanes.as_mut_ptr(), total);
        }
        let mut sum = Cf32::new(lanes[0] + lanes[2], lanes[1] + lanes[3]);
        for (&h, x) in taps[blocks * 8..n].iter().zip(&window[blocks * 8..n]) {
            sum.re += h * x.re;
            sum.im += h * x.im;
        }
        sum
    }

    /// Eight taps per step, two accumulators per component.
    #[allow(unsafe_code)]
    #[inline]
    pub(super) fn dot_real_split(taps: &[f32], re: &[f32], im: &[f32]) -> Cf32 {
        let n = taps.len().min(re.len()).min(im.len());
        let (tp, rp, ip) = (taps.as_ptr(), re.as_ptr(), im.as_ptr());
        let mut k = 0;
        let mut lanes = [[0.0f32; 4]; 2];
        // SAFETY: SSE2 is mandatory on x86_64. Every load reads 4 values at offsets `k..k + 4`
        // with `k + 4 ≤ n`, inside the three slices; unaligned loads; the stores write the local
        // arrays.
        unsafe {
            let (mut r0, mut r1) = (_mm_setzero_ps(), _mm_setzero_ps());
            let (mut i0, mut i1) = (_mm_setzero_ps(), _mm_setzero_ps());
            while k + 8 <= n {
                let h0 = _mm_loadu_ps(tp.add(k));
                let h1 = _mm_loadu_ps(tp.add(k + 4));
                r0 = _mm_add_ps(r0, _mm_mul_ps(h0, _mm_loadu_ps(rp.add(k))));
                i0 = _mm_add_ps(i0, _mm_mul_ps(h0, _mm_loadu_ps(ip.add(k))));
                r1 = _mm_add_ps(r1, _mm_mul_ps(h1, _mm_loadu_ps(rp.add(k + 4))));
                i1 = _mm_add_ps(i1, _mm_mul_ps(h1, _mm_loadu_ps(ip.add(k + 4))));
                k += 8;
            }
            if k + 4 <= n {
                let h0 = _mm_loadu_ps(tp.add(k));
                r0 = _mm_add_ps(r0, _mm_mul_ps(h0, _mm_loadu_ps(rp.add(k))));
                i0 = _mm_add_ps(i0, _mm_mul_ps(h0, _mm_loadu_ps(ip.add(k))));
                k += 4;
            }
            _mm_storeu_ps(lanes[0].as_mut_ptr(), _mm_add_ps(r0, r1));
            _mm_storeu_ps(lanes[1].as_mut_ptr(), _mm_add_ps(i0, i1));
        }
        let [lr, li] = lanes;
        let mut sum = Cf32::new(
            (lr[0] + lr[1]) + (lr[2] + lr[3]),
            (li[0] + li[1]) + (li[2] + li[3]),
        );
        for ((&h, &x), &y) in taps[k..n].iter().zip(&re[k..n]).zip(&im[k..n]) {
            sum.re += h * x;
            sum.im += h * y;
        }
        sum
    }

    /// Blocks of eight outputs; returns how many outputs were written (a multiple of eight).
    #[allow(unsafe_code)]
    #[inline]
    pub(super) fn fir_real_split_blocks(
        taps: &[f32],
        re: &[f32],
        im: &[f32],
        out: &mut [Cf32],
    ) -> usize {
        let n = taps.len();
        let blocks = out.len() / 8;
        if re.len() < out.len() + n - 1 || im.len() < out.len() + n - 1 {
            return 0;
        }
        let (rp, ip) = (re.as_ptr(), im.as_ptr());
        let op = out.as_mut_ptr().cast::<f32>();
        // SAFETY: SSE2 is mandatory on x86_64. Block `b` reads samples `8b + k .. 8b + k + 8` for
        // taps `k < n`: the last index is `8·blocks − 1 + n − 1 < out.len() + n − 1 ≤ re.len(),
        // im.len()` (checked above); unaligned loads. The stores write the 16 floats of outputs
        // `8b..8b + 8` (`Cf32` is `#[repr(C)]`, two `f32`), inside `out`.
        unsafe {
            for b in 0..blocks {
                let base = 8 * b;
                let (rb, ib) = (rp.add(base), ip.add(base));
                let (mut r0, mut r1) = (_mm_setzero_ps(), _mm_setzero_ps());
                let (mut i0, mut i1) = (_mm_setzero_ps(), _mm_setzero_ps());
                for (k, &tap) in taps.iter().enumerate() {
                    let h = _mm_set1_ps(tap);
                    r0 = _mm_add_ps(r0, _mm_mul_ps(h, _mm_loadu_ps(rb.add(k))));
                    r1 = _mm_add_ps(r1, _mm_mul_ps(h, _mm_loadu_ps(rb.add(k + 4))));
                    i0 = _mm_add_ps(i0, _mm_mul_ps(h, _mm_loadu_ps(ib.add(k))));
                    i1 = _mm_add_ps(i1, _mm_mul_ps(h, _mm_loadu_ps(ib.add(k + 4))));
                }
                _mm_storeu_ps(op.add(2 * base), _mm_unpacklo_ps(r0, i0));
                _mm_storeu_ps(op.add(2 * base + 4), _mm_unpackhi_ps(r0, i0));
                _mm_storeu_ps(op.add(2 * base + 8), _mm_unpacklo_ps(r1, i1));
                _mm_storeu_ps(op.add(2 * base + 12), _mm_unpackhi_ps(r1, i1));
            }
        }
        8 * blocks
    }
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::many_single_char_names
)] // small test indices, the names of the formulas
mod tests {
    use super::*;

    /// Deterministic values in [−1, 1).
    fn values(seed: u32, n: usize) -> Vec<f32> {
        let mut state = seed.wrapping_mul(2_654_435_761).max(1);
        (0..n)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                #[allow(clippy::cast_precision_loss)]
                let v = state as f32 / u32::MAX as f32;
                2.0 * v - 1.0
            })
            .collect()
    }

    fn split(n: usize, seed: u32) -> (Vec<f32>, Vec<f32>) {
        (values(seed, n), values(seed + 77, n))
    }

    fn samples<const N: usize>(seed: u32, scale: f32) -> [Cf32; N] {
        let v = values(seed, 2 * N);
        std::array::from_fn(|k| Cf32::new(scale * v[2 * k], scale * v[2 * k + 1]))
    }

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }

    fn sample_bits(v: &[Cf32]) -> Vec<(u32, u32)> {
        v.iter().map(|x| (x.re.to_bits(), x.im.to_bits())).collect()
    }

    #[test]
    fn the_gain_group_is_the_scalar_version_bit_for_bit() {
        for round in 0..500u32 {
            let scale = [1.0, 1e-3, 30.0, 1e-20, 0.0][round as usize % 5];
            let x: [Cf32; GROUP] = samples(round + 1, scale);
            let gain = 0.01 + round as f32 * 3.7;
            let (mut a, mut b) = ([Cf32::default(); GROUP], [Cf32::new(1.0, 1.0); GROUP]);
            let ma = gain_group(&x, gain, &mut a);
            let mb = scalar_gain_group(&x, gain, &mut b);
            assert_eq!(bits(&ma), bits(&mb), "round {round}");
            assert_eq!(sample_bits(&a), sample_bits(&b), "round {round}");
        }
    }

    #[test]
    fn the_rotation_group_is_the_scalar_version_bit_for_bit() {
        for round in 0..2000u32 {
            let v = values(round + 9000, 2);
            // Phases over [−π, π], frequencies up to ±0.45 rad per sample, small and large
            // amplitudes (the error clips at ±1).
            let phase = v[0] * std::f32::consts::PI;
            let frequency = v[1] * 0.45;
            let scale = [1.0, 0.05, 4.0, 0.0][round as usize % 4];
            let x: [Cf32; GROUP] = samples(round + 1, scale);
            let (mut a, mut b) = ([Cf32::default(); GROUP], [Cf32::new(1.0, 1.0); GROUP]);
            let sa = rotate_group(&x, phase, frequency, &mut a);
            let sb = scalar_rotate_group(&x, phase, frequency, &mut b);
            assert_eq!(sample_bits(&a), sample_bits(&b), "round {round}");
            assert_eq!(bits(&sa), bits(&sb), "round {round}");
            // And each sample is the one-sample rotation at its predicted phase.
            for k in 0..GROUP {
                let (y, ..) = rotate(x[k], phase + k as f32 * frequency);
                assert_eq!(sample_bits(&[y]), sample_bits(&[a[k]]));
            }
        }
    }

    #[test]
    fn the_soft_group_is_the_scalar_version() {
        for round in 0..500u32 {
            let scale: f32 = [44.0, 1.0, 0.5, 1e6, 0.0, 127.0][round as usize % 6];
            let mut y: [Cf32; GROUP] = samples(round + 1, 3.0);
            // Ties (round half away from zero), the clip points and zeros of both signs.
            if round % 7 == 0 {
                for (k, v) in [0.5, -0.5, 1.5, -2.5, 127.5, -127.5, 0.0, -0.0]
                    .iter()
                    .enumerate()
                {
                    y[k].re = *v / scale.max(1e-9);
                }
            }
            let (mut a, mut b) = ([0i8; GROUP], [1i8; GROUP]);
            let ma = soft_group(&y, scale, &mut a);
            let mb = scalar_soft_group(&y, scale, &mut b);
            assert_eq!(a, b, "round {round}");
            assert_eq!(bits(&ma), bits(&mb), "round {round}");
            assert!(a.iter().all(|&v| v != i8::MIN));
        }
    }

    #[test]
    fn the_paired_dot_product_is_the_scalar_version_bit_for_bit() {
        for taps in [2usize, 4, 6, 8, 16, 32] {
            for round in 0..100u32 {
                let h = values(round + taps as u32, taps);
                let paired: Vec<f32> = h.iter().flat_map(|&v| [v, v]).collect();
                let v = values(round + 400, 2 * taps);
                let window: Vec<Cf32> = (0..taps)
                    .map(|k| Cf32::new(v[2 * k], v[2 * k + 1]))
                    .collect();
                let a = dot_paired(&paired, &window);
                let b = scalar_dot_paired(&paired, &window);
                assert_eq!(sample_bits(&[a]), sample_bits(&[b]), "{taps} taps");
                // The value is the plain sum of products.
                let exact = h
                    .iter()
                    .zip(&window)
                    .fold((0.0f64, 0.0f64), |acc, (&t, x)| {
                        (
                            acc.0 + f64::from(t) * f64::from(x.re),
                            acc.1 + f64::from(t) * f64::from(x.im),
                        )
                    });
                assert!((f64::from(a.re) - exact.0).abs() < 1e-5);
                assert!((f64::from(a.im) - exact.1).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn the_timing_errors_are_the_scalar_version_bit_for_bit() {
        for round in 0..2000u32 {
            let scale = [1.0, 0.2, 5.0, 0.0][round as usize % 4];
            let mut y: [Cf32; 6] = samples(round + 1, scale);
            if round % 5 == 0 {
                // Components exactly on a decision boundary, of both signs of zero.
                y[(round as usize / 5) % 6].re = 0.0;
                y[(round as usize / 7) % 6].im = -0.0;
            }
            let (ea, ma, pa) = timing_errors(&y);
            let (eb, mb, pb) = scalar_timing_errors(&y);
            assert_eq!(bits(&ea), bits(&eb), "round {round}");
            assert_eq!(ma.to_bits(), mb.to_bits(), "round {round}");
            assert_eq!(pa.to_bits(), pb.to_bits(), "round {round}");
        }
    }

    #[test]
    fn the_split_kernels_match_the_scalar_versions() {
        for taps_len in [1, 3, 4, 7, 8, 9, 31, 32, 33, 36, 61] {
            let taps = values(taps_len as u32, taps_len);
            for outputs in [0, 1, 7, 8, 9, 16, 23, 100] {
                let (re, im) = split(outputs + taps_len + 2, 500 + outputs as u32);
                let mut fast = vec![Cf32::new(9.0, 9.0); outputs];
                let mut reference = vec![Cf32::default(); outputs];
                fir_real_split(&taps, &re, &im, &mut fast);
                scalar_fir_real_split(&taps, &re, &im, &mut reference);
                // Every output equals the one computed alone (block or tail alike).
                for j in 0..outputs {
                    let mut alone = [Cf32::default()];
                    fir_real_split(&taps, &re[j..], &im[j..], &mut alone);
                    assert_eq!(alone[0], fast[j], "{taps_len} taps, output {j} alone");
                }
                for (j, (a, b)) in fast.iter().zip(&reference).enumerate() {
                    let scale: f32 = taps.iter().map(|h| h.abs()).sum::<f32>().max(1.0);
                    assert!(
                        (a.re - b.re).abs() <= 1e-6 * scale && (a.im - b.im).abs() <= 1e-6 * scale,
                        "{taps_len} taps, output {j} of {outputs}: {a:?} vs {b:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn the_fast_sine_and_cosine_are_within_one_millionth() {
        let mut worst = 0.0f64;
        // The carrier loop's range (±π) densely, then a wider range.
        for i in -200_000..=200_000 {
            let x = f64::from(i) * std::f64::consts::PI / 200_000.0;
            #[allow(clippy::cast_possible_truncation)]
            let xf = x as f32;
            let (s, c) = sin_cos(xf);
            let exact = f64::from(xf);
            worst = worst
                .max((f64::from(s) - exact.sin()).abs())
                .max((f64::from(c) - exact.cos()).abs());
        }
        for i in -1000..=1000 {
            let xf = i as f32 * 0.0137;
            let (s, c) = sin_cos(xf);
            let exact = f64::from(xf);
            worst = worst
                .max((f64::from(s) - exact.sin()).abs())
                .max((f64::from(c) - exact.cos()).abs());
        }
        assert!(worst < 1e-6, "worst error {worst}");
    }

    #[test]
    fn the_simd_dot_product_matches_a_double_precision_reference() {
        for n in 0..=80 {
            let taps = values(1 + n as u32, n);
            let flat = values(1000 + n as u32, 2 * n + 6);
            let window: Vec<Cf32> = flat.chunks(2).map(|c| Cf32::new(c[0], c[1])).collect();
            let (mut re, mut im, mut scale) = (0.0f64, 0.0f64, 0.0f64);
            for (&h, x) in taps.iter().zip(&window) {
                re += f64::from(h) * f64::from(x.re);
                im += f64::from(h) * f64::from(x.im);
                scale += f64::from(h.abs()) * f64::from(x.re.abs().max(x.im.abs()));
            }
            // Window longer than the taps: only the common length counts.
            for got in [
                dot_real_complex(&taps, &window),
                scalar_dot_real_complex(&taps, &window),
            ] {
                let tolerance = 1e-6 * scale.max(1.0);
                assert!((f64::from(got.re) - re).abs() <= tolerance, "re, n = {n}");
                assert!((f64::from(got.im) - im).abs() <= tolerance, "im, n = {n}");
            }
        }
    }
}
