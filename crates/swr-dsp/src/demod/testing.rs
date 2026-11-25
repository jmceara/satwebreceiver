// SPDX-License-Identifier: GPL-3.0-or-later

//! Synthetic signals for the demodulation tests (feature `test-support`, never in the binary):
//! seeded noise, BPSK (and QPSK or offset QPSK, task 289) shaped with a continuous root-raised-cosine pulse at any samples per symbol,
//! with a carrier offset, a carrier phase, a timing offset and a symbol-rate error, and the
//! comparison of recovered symbols with the transmitted ones. Every signal produced here is
//! **synthetic** and is labeled so by the tests that use it.

use std::f64::consts::PI;

use swr_core::Cf32;

/// Seeded pseudo-random generator (xorshift64*), deterministic across platforms.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    /// A generator from a seed (0 is replaced by a fixed non-zero value).
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(if seed == 0 {
            0x9E37_79B9_7F4A_7C15
        } else {
            seed
        })
    }

    /// Next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `(0, 1]`.
    pub fn uniform(&mut self) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let v = ((self.next_u64() >> 11) + 1) as f64 / (1u64 << 53) as f64;
        v
    }

    /// Standard normal (Box-Muller).
    pub fn gaussian(&mut self) -> f64 {
        let r = (-2.0 * self.uniform().ln()).sqrt();
        r * (2.0 * PI * self.uniform()).cos()
    }

    /// Random ±1 symbols.
    pub fn bpsk_symbols(&mut self, count: usize) -> Vec<f32> {
        (0..count)
            .map(|_| {
                if self.next_u64() >> 63 == 0 {
                    1.0
                } else {
                    -1.0
                }
            })
            .collect()
    }
}

/// Root-raised-cosine pulse of unit energy (`∫p² dt = 1`), `t` in symbols.
#[must_use]
pub fn rrc_pulse(t: f64, roll_off: f64) -> f64 {
    let b = roll_off;
    if t.abs() < 1e-9 {
        1.0 - b + 4.0 * b / PI
    } else if (t.abs() - 1.0 / (4.0 * b)).abs() < 1e-7 {
        b / 2f64.sqrt()
            * ((1.0 + 2.0 / PI) * (PI / (4.0 * b)).sin()
                + (1.0 - 2.0 / PI) * (PI / (4.0 * b)).cos())
    } else {
        ((PI * t * (1.0 - b)).sin() + 4.0 * b * t * (PI * t * (1.0 + b)).cos())
            / (PI * t * (1.0 - (4.0 * b * t).powi(2)))
    }
}

/// A synthetic BPSK signal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BpskSpec {
    /// Samples per symbol at the receiver (any value ≥ 1; a symbol-rate error is a value off the
    /// receiver's nominal).
    pub samples_per_symbol: f64,
    /// Roll-off of the root-raised-cosine pulse.
    pub roll_off: f64,
    /// Span of the pulse, symbols (it is cut beyond `±span/2`).
    pub span_symbols: usize,
    /// Timing offset, fraction of a symbol.
    pub timing_offset: f64,
    /// Carrier offset, cycles per sample.
    pub frequency: f64,
    /// Carrier phase at the first sample, radians.
    pub phase: f64,
    /// Amplitude of the pulse train.
    pub amplitude: f64,
    /// `Es/N0` in dB; `None` for no noise.
    pub es_n0_db: Option<f64>,
}

impl Default for BpskSpec {
    /// Two samples per symbol, roll-off 0.3, span 16, no offset, amplitude 0.1, no noise.
    fn default() -> Self {
        Self {
            samples_per_symbol: 2.0,
            roll_off: 0.3,
            span_symbols: 16,
            timing_offset: 0.0,
            frequency: 0.0,
            phase: 0.0,
            amplitude: 0.1,
            es_n0_db: None,
        }
    }
}

impl BpskSpec {
    /// Noise standard deviation per component for the spec's `Es/N0` (0 without noise):
    /// `Es = A²·sps` per symbol, `N0 = 2σ²` per sample.
    #[must_use]
    pub fn noise_sigma(&self) -> f64 {
        self.es_n0_db.map_or(0.0, |db| {
            let ratio = 10f64.powf(db / 10.0);
            self.amplitude * (self.samples_per_symbol / (2.0 * ratio)).sqrt()
        })
    }
}

/// The samples of `symbols` (±1) shaped and impaired as `spec` says; the first symbol is centered
/// on sample `span/2 · sps + timing_offset · sps`.
#[must_use]
pub fn bpsk_signal(spec: &BpskSpec, symbols: &[f32], rng: &mut Rng) -> Vec<Cf32> {
    let sps = spec.samples_per_symbol;
    #[allow(clippy::cast_precision_loss)]
    let half = spec.span_symbols as f64 / 2.0;
    // Pulse table at 1/1024 symbol resolution with linear interpolation (error below 1e-6).
    let resolution = 1024.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let table_len = (2.0 * half * resolution) as usize + 2;
    let table: Vec<f64> = (0..table_len)
        .map(|i| {
            #[allow(clippy::cast_precision_loss)]
            let t = i as f64 / resolution - half;
            rrc_pulse(t, spec.roll_off)
        })
        .collect();
    let pulse = |t: f64| {
        if t.abs() >= half {
            return 0.0;
        }
        let x = (t + half) * resolution;
        let i = x.floor();
        let f = x - i;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let i = i as usize;
        table[i] * (1.0 - f) + table[i + 1] * f
    };
    #[allow(clippy::cast_precision_loss)]
    let total_symbols = symbols.len() as f64 + 2.0 * half;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let samples = (total_symbols * sps).ceil() as usize;
    let sigma = spec.noise_sigma();
    let mut out = Vec::with_capacity(samples);
    for n in 0..samples {
        #[allow(clippy::cast_precision_loss)]
        let t = n as f64 / sps - half - spec.timing_offset;
        #[allow(clippy::cast_possible_truncation)]
        let first = ((t - half).ceil().max(0.0)) as i64;
        #[allow(clippy::cast_possible_truncation)]
        let last = (t + half).floor() as i64;
        let mut value = 0.0;
        for k in first..=last {
            #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
            if let Some(&a) = symbols.get(k as usize) {
                #[allow(clippy::cast_precision_loss)]
                let dt = t - k as f64;
                value += f64::from(a) * pulse(dt);
            }
        }
        value *= spec.amplitude;
        #[allow(clippy::cast_precision_loss)]
        let angle = 2.0 * PI * spec.frequency * n as f64 + spec.phase;
        let (s, c) = angle.sin_cos();
        let (nr, ni) = if sigma > 0.0 {
            (sigma * rng.gaussian(), sigma * rng.gaussian())
        } else {
            (0.0, 0.0)
        };
        #[allow(clippy::cast_possible_truncation)]
        out.push(Cf32::new((value * c + nr) as f32, (value * s + ni) as f32));
    }
    out
}

/// A synthetic QPSK signal, or offset QPSK with `offset` (task 289): the in-phase symbols `i` and
/// the quadrature symbols `q` (±1, the same count) each shaped and impaired as `spec` says (the
/// amplitude is per component); with `offset` the quadrature component lags by half a symbol. The
/// noise of `spec` is added once, so its `Es/N0` is per component (per bit).
#[must_use]
pub fn qpsk_signal(
    spec: &BpskSpec,
    i: &[f32],
    q: &[f32],
    offset: bool,
    rng: &mut Rng,
) -> Vec<Cf32> {
    let clean = BpskSpec {
        es_n0_db: None,
        ..*spec
    };
    let quadrature = BpskSpec {
        phase: spec.phase + PI / 2.0,
        timing_offset: spec.timing_offset + if offset { 0.5 } else { 0.0 },
        ..clean
    };
    let a = bpsk_signal(&clean, i, rng);
    let b = bpsk_signal(&quadrature, q, rng);
    let sigma = spec.noise_sigma();
    #[allow(clippy::cast_possible_truncation)]
    a.iter()
        .zip(&b)
        .map(|(x, y)| {
            let (nr, ni) = if sigma > 0.0 {
                (sigma * rng.gaussian(), sigma * rng.gaussian())
            } else {
                (0.0, 0.0)
            };
            Cf32::new(x.re + y.re + nr as f32, x.im + y.im + ni as f32)
        })
        .collect()
}

/// Complementary error function (W. H. Press et al., *Numerical Recipes*, Chebyshev fit,
/// fractional error below 1.2·10⁻⁷).
#[must_use]
pub fn erfc(x: f64) -> f64 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.5 * z);
    let poly = -z * z - 1.265_512_23
        + t * (1.000_023_68
            + t * (0.374_091_96
                + t * (0.096_784_18
                    + t * (-0.186_288_06
                        + t * (0.278_868_07
                            + t * (-1.135_203_98
                                + t * (1.488_515_87 + t * (-0.822_152_23 + t * 0.170_872_77))))))));
    let r = t * poly.exp();
    if x >= 0.0 { r } else { 2.0 - r }
}

/// Theoretical BPSK symbol error rate at `Es/N0` (dB): `½·erfc(√(Es/N0))`.
#[must_use]
pub fn bpsk_ser(es_n0_db: f64) -> f64 {
    0.5 * erfc(10f64.powf(es_n0_db / 20.0))
}

/// Result of [`compare_symbols`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Comparison {
    /// Index in `sent` of the first received value compared (after the skipped ones).
    pub offset: usize,
    /// Whether the received values are inverted (the 180° ambiguity).
    pub inverted: bool,
    /// Symbols compared.
    pub compared: usize,
    /// Hard-decision errors among them.
    pub errors: usize,
}

impl Comparison {
    /// Error rate.
    #[must_use]
    pub fn rate(&self) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let r = self.errors as f64 / self.compared.max(1) as f64;
        r
    }
}

/// Aligns `received` (in-phase values or soft symbols) with `sent` (±1) and counts hard-decision
/// errors: the first `skip` received values are ignored (convergence); received value
/// `skip + i` is matched with `sent[offset + i]`, `offset` searched within `skip ± max_offset` on
/// 512 values, with either sign.
#[must_use]
pub fn compare_symbols(
    received: &[f32],
    sent: &[f32],
    skip: usize,
    max_offset: usize,
) -> Option<Comparison> {
    let rx = received.get(skip..)?;
    let probe = rx.len().min(512);
    let mut best = (0usize, 0.0f64);
    for offset in skip.saturating_sub(max_offset)..=skip + max_offset {
        let Some(window) = sent.get(offset..offset + probe) else {
            break;
        };
        let corr: f64 = rx[..probe]
            .iter()
            .zip(window)
            .map(|(r, s)| f64::from(r.signum() * s))
            .sum();
        if corr.abs() > best.1.abs() {
            best = (offset, corr);
        }
    }
    let (offset, corr) = best;
    let inverted = corr < 0.0;
    let sent = sent.get(offset..)?;
    let compared = rx.len().min(sent.len());
    let errors = rx[..compared]
        .iter()
        .zip(&sent[..compared])
        .filter(|(r, s)| {
            let r = if inverted { -**r } else { **r };
            (r >= 0.0) != (**s >= 0.0)
        })
        .count();
    Some(Comparison {
        offset,
        inverted,
        compared,
        errors,
    })
}
