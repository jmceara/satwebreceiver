// SPDX-License-Identifier: GPL-3.0-or-later

//! The add-compare-select kernels of the Viterbi decoder's lane form (task 239): butterflies with
//! `i16` path metrics whose four branch metrics are `+m, −m, −m, +m` ([`crate::viterbi`]).
//!
//! - [`group`]: eight butterflies, portable arithmetic on fixed-size arrays; a step of any code is
//!   a sequence of groups ([`step`]).
//! - [`block64`]: every step of a block for a code of 64 states (constraint length 7), with
//!   explicit vector instructions: NEON on ARM64, SSE2 on `x86_64` (both part of the base
//!   architecture, no run-time detection), [`step`] elsewhere. The eight vectors of metrics stay
//!   in registers from one step to the next. Integer arithmetic: the decisions are identical on
//!   every target and to [`step`].
//!
//! For butterfly `p` with predecessors `l = low[p]` and `h = high[p]` (the two halves of the
//! metrics) and branch metric `m = Σ signs[j][p] · symbols[j]`: state `2p` gets `max(l + m, h − m)`
//! and takes the high predecessor when `h − m > l + m`; state `2p + 1` gets `max(l − m, h + m)`
//! and takes it when `h + m > l − m`. A step writes one decision bit per state: bit `s mod 8` of
//! octet `s / 8` is set when state `s` took its high predecessor. The caller keeps the metrics
//! inside `i16` by subtracting the best one at least every [`RENORMALIZE`] steps; [`block64`] does
//! it itself (a common offset changes no decision).

/// Butterflies per group.
pub(crate) const GROUP: usize = 8;

/// Steps between two renormalizations of the metrics.
pub(crate) const RENORMALIZE: usize = 16;

/// Signs of one group: per polynomial (unused slots 0), per butterfly, +1 or −1.
pub(crate) type Signs = [[i16; GROUP]; 4];

/// The soft symbols of one step as `i16`, unused slots 0.
#[inline]
fn widen(symbols: &[i8]) -> [i16; 4] {
    let mut wide = [0i16; 4];
    for (w, &s) in wide.iter_mut().zip(symbols) {
        *w = i16::from(s);
    }
    wide
}

/// One group of eight butterflies; `n` symbols are used. `next` receives its 16 states, `taken`
/// their decision bits.
#[inline]
pub(crate) fn group(
    low: &[i16; GROUP],
    high: &[i16; GROUP],
    signs: &Signs,
    symbols: [i16; 4],
    n: usize,
    next: &mut [i16; 2 * GROUP],
    taken: &mut [u8; 2],
) {
    let mut m = [0i16; GROUP];
    for (sign, symbol) in signs.iter().zip(symbols).take(n) {
        for i in 0..GROUP {
            m[i] += sign[i] * symbol;
        }
    }
    let mut from_high = 0u16;
    for i in 0..GROUP {
        let (l0, h0) = (low[i] + m[i], high[i] - m[i]);
        let (l1, h1) = (low[i] - m[i], high[i] + m[i]);
        next[2 * i] = l0.max(h0);
        next[2 * i + 1] = l1.max(h1);
        from_high |= (u16::from(h0 > l0) | (u16::from(h1 > l1) << 1)) << (2 * i);
    }
    *taken = from_high.to_le_bytes();
}

/// One step of a code of `metrics.len()` states (a multiple of 16) from `metrics` into `next`
/// with the `n = symbols.len()` soft symbols of the step; `taken` receives `metrics.len() / 8`
/// decision octets.
#[inline]
pub(crate) fn step(
    metrics: &[i16],
    next: &mut [i16],
    signs: &[Signs],
    symbols: &[i8],
    taken: &mut [u8],
) {
    let n = symbols.len().min(4);
    let wide = widen(symbols);
    let (low, high) = metrics.split_at(metrics.len() / 2);
    for ((((low, high), next), signs), taken) in low
        .as_chunks::<GROUP>()
        .0
        .iter()
        .zip(high.as_chunks::<GROUP>().0)
        .zip(next.as_chunks_mut::<{ 2 * GROUP }>().0)
        .zip(signs)
        .zip(taken.as_chunks_mut::<2>().0)
    {
        group(low, high, signs, wide, n, next, taken);
    }
}

/// Subtracts the best metric from all.
#[inline]
pub(crate) fn renormalize(metrics: &mut [i16]) {
    let best = metrics.iter().copied().max().unwrap_or(0);
    for m in metrics {
        *m -= best;
    }
}

/// Every step of a block for a 64-state code with [`step`]: `symbols` holds `n` soft symbols per
/// step (a trailing incomplete group is ignored), `decisions` receives 8 octets per step (the
/// steps beyond its length are not run). The reference of [`block64`] and its form on the targets
/// without a vector version.
#[cfg_attr(any(target_arch = "aarch64", target_arch = "x86_64"), cfg(test))]
pub(crate) fn scalar_block64(
    symbols: &[i8],
    n: usize,
    signs: &[Signs; 4],
    metrics: &mut [i16; 64],
    decisions: &mut [u8],
) {
    let mut next = [0i16; 64];
    for (index, (group, taken)) in symbols
        .chunks_exact(n.clamp(1, 4))
        .zip(decisions.as_chunks_mut::<8>().0)
        .enumerate()
    {
        step(metrics, &mut next, signs, group, taken);
        *metrics = next;
        if index % RENORMALIZE == RENORMALIZE - 1 {
            renormalize(metrics);
        }
    }
}

/// Every step of a block for a 64-state code: `symbols` holds `n` soft symbols per step (a
/// trailing incomplete group is ignored), `decisions` receives 8 octets per step (the steps beyond
/// its length are not run). `metrics` is renormalized every [`RENORMALIZE`] steps.
#[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
pub(crate) fn block64(
    symbols: &[i8],
    n: usize,
    signs: &[Signs; 4],
    metrics: &mut [i16; 64],
    decisions: &mut [u8],
) {
    // One instance per number of symbols: the sum over the polynomials has no loop.
    match n {
        0 | 1 => vector::block64::<1>(symbols, signs, metrics, decisions),
        2 => vector::block64::<2>(symbols, signs, metrics, decisions),
        3 => vector::block64::<3>(symbols, signs, metrics, decisions),
        _ => vector::block64::<4>(symbols, signs, metrics, decisions),
    }
}

#[cfg(target_arch = "aarch64")]
mod vector {
    use std::arch::aarch64::{
        vaddq_s16, vandq_u8, vcgtq_s16, vdupq_n_s16, vdupq_n_u8, vget_low_u8, vld1q_s16, vld1q_u8,
        vmaxq_s16, vmaxvq_s16, vmlaq_s16, vmulq_s16, vpaddq_u8, vreinterpretq_u8_u16, vst1_u8,
        vst1q_s16, vsubq_s16, vtrn1q_u8, vzip1q_s16, vzip2q_s16,
    };

    use super::{GROUP, RENORMALIZE, Signs};

    /// [`super::block64`] for `N` symbols per step (1 to 4).
    #[allow(unsafe_code)]
    pub(super) fn block64<const N: usize>(
        symbols: &[i8],
        signs: &[Signs; 4],
        metrics: &mut [i16; 64],
        decisions: &mut [u8],
    ) {
        const WEIGHTS: [u8; 16] = [1, 2, 4, 8, 16, 32, 64, 128, 1, 2, 4, 8, 16, 32, 64, 128];
        // SAFETY: NEON is mandatory on AArch64. Every load reads 8 `i16` (or the 16 octets of
        // `WEIGHTS`) and every store writes 8 `i16` inside a fixed-size array: vector `v < 8` of
        // the metrics is `metrics[8v..8v + 8]`, the signs of group `g < 4` and polynomial
        // `j < N ≤ 4` are `signs[g][j]` (8 values). The decision store writes the 8 octets of
        // `taken`, a `[u8; 8]` taken from `decisions`. No alignment is required.
        unsafe {
            let weights = vld1q_u8(WEIGHTS.as_ptr());
            let mut sign = [[vdupq_n_s16(0); N]; 4];
            for (g, group) in sign.iter_mut().enumerate() {
                for (j, s) in group.iter_mut().enumerate() {
                    *s = vld1q_s16(signs[g][j].as_ptr());
                }
            }
            let mut state = [vdupq_n_s16(0); 8];
            for (v, s) in state.iter_mut().enumerate() {
                *s = vld1q_s16(metrics.as_ptr().add(GROUP * v));
            }
            for (index, (group, taken)) in symbols
                .as_chunks::<N>()
                .0
                .iter()
                .zip(decisions.as_chunks_mut::<8>().0)
                .enumerate()
            {
                let mut symbol = [vdupq_n_s16(0); N];
                for (wide, &soft) in symbol.iter_mut().zip(group) {
                    *wide = vdupq_n_s16(i16::from(soft));
                }
                let mut next = [vdupq_n_s16(0); 8];
                let mut packed = [vdupq_n_u8(0); 4];
                for g in 0..4 {
                    let mut m = vmulq_s16(sign[g][0], symbol[0]);
                    for j in 1..N {
                        m = vmlaq_s16(m, sign[g][j], symbol[j]);
                    }
                    let (l, h) = (state[g], state[g + 4]);
                    let (l0, h0) = (vaddq_s16(l, m), vsubq_s16(h, m));
                    let (l1, h1) = (vsubq_s16(l, m), vaddq_s16(h, m));
                    let even = vmaxq_s16(l0, h0);
                    let odd = vmaxq_s16(l1, h1);
                    next[2 * g] = vzip1q_s16(even, odd);
                    next[2 * g + 1] = vzip2q_s16(even, odd);
                    // One octet per state, in state order (the low octet of the mask of `2p`,
                    // then of `2p + 1`), each weighted by its bit in its decision octet.
                    let masks = vtrn1q_u8(
                        vreinterpretq_u8_u16(vcgtq_s16(h0, l0)),
                        vreinterpretq_u8_u16(vcgtq_s16(h1, l1)),
                    );
                    packed[g] = vandq_u8(masks, weights);
                }
                // Three pairwise additions sum the eight weighted octets of each decision octet
                // (distinct bits: no carry) and leave the eight decision octets in order.
                let halves = vpaddq_u8(
                    vpaddq_u8(packed[0], packed[1]),
                    vpaddq_u8(packed[2], packed[3]),
                );
                vst1_u8(taken.as_mut_ptr(), vget_low_u8(vpaddq_u8(halves, halves)));
                state = next;
                if index % RENORMALIZE == RENORMALIZE - 1 {
                    let best = vmaxq_s16(
                        vmaxq_s16(vmaxq_s16(state[0], state[1]), vmaxq_s16(state[2], state[3])),
                        vmaxq_s16(vmaxq_s16(state[4], state[5]), vmaxq_s16(state[6], state[7])),
                    );
                    let best = vdupq_n_s16(vmaxvq_s16(best));
                    for s in &mut state {
                        *s = vsubq_s16(*s, best);
                    }
                }
            }
            for (v, s) in state.iter().enumerate() {
                vst1q_s16(metrics.as_mut_ptr().add(GROUP * v), *s);
            }
        }
    }
}

#[cfg(target_arch = "x86_64")]
mod vector {
    use std::arch::x86_64::{
        __m128i, _mm_add_epi16, _mm_cmpgt_epi16, _mm_loadu_si128, _mm_max_epi16, _mm_movemask_epi8,
        _mm_mullo_epi16, _mm_or_si128, _mm_set1_epi16, _mm_setzero_si128, _mm_slli_epi16,
        _mm_srli_epi16, _mm_storeu_si128, _mm_sub_epi16, _mm_unpackhi_epi16, _mm_unpacklo_epi16,
    };

    use super::{GROUP, RENORMALIZE, Signs};

    /// [`super::block64`] for `N` symbols per step (1 to 4).
    #[allow(unsafe_code, clippy::cast_ptr_alignment)] // unaligned loads and stores only
    pub(super) fn block64<const N: usize>(
        symbols: &[i8],
        signs: &[Signs; 4],
        metrics: &mut [i16; 64],
        decisions: &mut [u8],
    ) {
        // SAFETY: SSE2 is mandatory on x86_64. Every load reads 8 `i16` and every store writes
        // 8 `i16` inside a fixed-size array: vector `v < 8` of the metrics is
        // `metrics[8v..8v + 8]`, the signs of group `g < 4` and polynomial `j < N ≤ 4` are
        // `signs[g][j]` (8 values), the scratch `lanes` is a `[i16; 8]`. Unaligned loads and
        // stores.
        unsafe {
            let mut sign = [[_mm_setzero_si128(); N]; 4];
            for (g, group) in sign.iter_mut().enumerate() {
                for (j, s) in group.iter_mut().enumerate() {
                    *s = _mm_loadu_si128(signs[g][j].as_ptr().cast::<__m128i>());
                }
            }
            let mut state = [_mm_setzero_si128(); 8];
            for (v, s) in state.iter_mut().enumerate() {
                *s = _mm_loadu_si128(metrics.as_ptr().add(GROUP * v).cast::<__m128i>());
            }
            for (index, (group, taken)) in symbols
                .as_chunks::<N>()
                .0
                .iter()
                .zip(decisions.as_chunks_mut::<8>().0)
                .enumerate()
            {
                let mut symbol = [_mm_setzero_si128(); N];
                for (wide, &soft) in symbol.iter_mut().zip(group) {
                    *wide = _mm_set1_epi16(i16::from(soft));
                }
                let mut next = [_mm_setzero_si128(); 8];
                for g in 0..4 {
                    let mut m = _mm_mullo_epi16(sign[g][0], symbol[0]);
                    for j in 1..N {
                        m = _mm_add_epi16(m, _mm_mullo_epi16(sign[g][j], symbol[j]));
                    }
                    let (l, h) = (state[g], state[g + 4]);
                    let (l0, h0) = (_mm_add_epi16(l, m), _mm_sub_epi16(h, m));
                    let (l1, h1) = (_mm_sub_epi16(l, m), _mm_add_epi16(h, m));
                    let even = _mm_max_epi16(l0, h0);
                    let odd = _mm_max_epi16(l1, h1);
                    next[2 * g] = _mm_unpacklo_epi16(even, odd);
                    next[2 * g + 1] = _mm_unpackhi_epi16(even, odd);
                    // One octet per state, in state order: the low octet of each 16-bit lane
                    // from the mask of `2p`, the high octet from the mask of `2p + 1`; their
                    // sign bits are the decision bits.
                    let masks = _mm_or_si128(
                        _mm_srli_epi16::<8>(_mm_cmpgt_epi16(h0, l0)),
                        _mm_slli_epi16::<8>(_mm_cmpgt_epi16(h1, l1)),
                    );
                    let bits = _mm_movemask_epi8(masks).to_le_bytes();
                    taken[2 * g] = bits[0];
                    taken[2 * g + 1] = bits[1];
                }
                state = next;
                if index % RENORMALIZE == RENORMALIZE - 1 {
                    let best = _mm_max_epi16(
                        _mm_max_epi16(
                            _mm_max_epi16(state[0], state[1]),
                            _mm_max_epi16(state[2], state[3]),
                        ),
                        _mm_max_epi16(
                            _mm_max_epi16(state[4], state[5]),
                            _mm_max_epi16(state[6], state[7]),
                        ),
                    );
                    let mut lanes = [0i16; GROUP];
                    _mm_storeu_si128(lanes.as_mut_ptr().cast::<__m128i>(), best);
                    let best = _mm_set1_epi16(lanes.iter().copied().max().unwrap_or(0));
                    for s in &mut state {
                        *s = _mm_sub_epi16(*s, best);
                    }
                }
            }
            for (v, s) in state.iter().enumerate() {
                _mm_storeu_si128(metrics.as_mut_ptr().add(GROUP * v).cast::<__m128i>(), *s);
            }
        }
    }
}

/// Every step of a block for a 64-state code: `symbols` holds `n` soft symbols per step (a
/// trailing incomplete group is ignored), `decisions` receives 8 octets per step (the steps beyond
/// its length are not run). `metrics` is renormalized every [`RENORMALIZE`] steps.
#[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
pub(crate) fn block64(
    symbols: &[i8],
    n: usize,
    signs: &[Signs; 4],
    metrics: &mut [i16; 64],
    decisions: &mut [u8],
) {
    scalar_block64(symbols, n, signs, metrics, decisions);
}

#[cfg(test)]
#[allow(clippy::cast_possible_wrap)] // test symbols built from small octets
mod tests {
    use super::*;

    #[test]
    fn the_vector_block_equals_the_portable_steps() {
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        let mut next_value = move || {
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            x.wrapping_mul(0x2545_F491_4F6C_DD1D)
        };
        for round in 0..200 {
            let n = 1 + round % 4;
            let steps = [1usize, 15, 16, 17, 100, 333][round % 6];
            let mut signs = [[[0i16; GROUP]; 4]; 4];
            for group in &mut signs {
                for sign in group.iter_mut().take(n) {
                    for s in sign {
                        *s = if next_value() >> 63 == 1 { -1 } else { 1 };
                    }
                }
            }
            // Symbols over the whole range, often 0 (ties between the two predecessors).
            let symbols: Vec<i8> = (0..steps * n + round % n)
                .map(|_| match next_value() % 5 {
                    0 => 0,
                    #[allow(clippy::cast_possible_truncation)]
                    _ => (next_value() % 256) as u8 as i8,
                })
                .collect();
            // Start metrics inside the range the decoder uses for a known start.
            let mut a = [0i16; 64];
            for v in &mut a {
                #[allow(clippy::cast_possible_truncation)]
                let value = (next_value() % 4000) as i16;
                *v = -value;
            }
            let mut b = a;
            let (mut da, mut db) = (vec![0u8; 8 * steps], vec![0xFFu8; 8 * steps]);
            block64(&symbols, n, &signs, &mut a, &mut da);
            scalar_block64(&symbols, n, &signs, &mut b, &mut db);
            assert_eq!(da, db, "round {round}");
            assert_eq!(a, b, "round {round}");
        }
    }
}
