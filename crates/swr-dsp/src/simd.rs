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

/// Sine and cosine of `x` (radians, `|x| ≤ 64`), absolute error below 10⁻⁶: the angle is reduced
/// to `r ∈ [−π/4, π/4]` around the nearest multiple `q·π/2` (two-constant reduction), `sin r` and
/// `cos r` are degree-7 and degree-8 Taylor polynomials (truncation error below 3.2·10⁻⁷ at π/4),
/// and the pair is swapped and negated by `q mod 4` without branches (a branch on the quadrant is
/// mispredicted whenever the phase wanders across a boundary). Plain arithmetic, the same on every
/// target.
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
    let reduced = (x - qf * HI) - qf * LO;
    let r2 = reduced * reduced;
    let sin = reduced * (1.0 + r2 * (-1.0 / 6.0 + r2 * (1.0 / 120.0 + r2 * (-1.0 / 5040.0))));
    let cos = 1.0 + r2 * (-0.5 + r2 * (1.0 / 24.0 + r2 * (-1.0 / 720.0 + r2 * (1.0 / 40_320.0))));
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

#[cfg(target_arch = "aarch64")]
mod neon {
    use std::arch::aarch64::{
        float32x4x2_t, vaddq_f32, vaddvq_f32, vdupq_n_f32, vfmaq_f32, vfmaq_laneq_f32, vfmaq_n_f32,
        vld1q_f32, vld2q_f32, vst2q_f32,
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
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)] // small test indices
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
