// SPDX-License-Identifier: GPL-3.0-or-later

//! The demodulator of the GOES-R HRIT signal as pipeline stages (task 078): IQ at the device rate
//! in, soft symbols out. Each stage wraps one `swr-dsp` block; the protocol values come from a
//! [`HritSignal`], the loop values from the stage parameters below (configuration with documented
//! defaults, `docs/modules/swr-plugin-goes-hrit.md#demodulator`).
//!
//! | Kind | Block | Input → output |
//! |---|---|---|
//! | `goes-hrit.rate` | `ResamplerChain` to `samples_per_symbol × symbol_rate` (task 063) | `complex` → `complex` |
//! | `goes-hrit.agc` | `Agc` | `complex` → `complex` |
//! | `goes-hrit.carrier` | `CostasLoop` (BPSK) | `complex` → `complex` |
//! | `goes-hrit.matched_filter` | `root_raised_cosine` + `Fir` (task 062) | `complex` → `complex` |
//! | `goes-hrit.timing` | `SymbolSync` (Mueller & Müller, MMSE interpolator) | `complex` → `complex` (one per symbol) |
//! | `goes-hrit.soft_symbols` | `SoftQuantizer` | `complex` → `soft_symbols` |
//!
//! The chain in that order is the demodulator; `engine.convert` precedes it (native IQ to `cf32`).

mod stage;
mod telemetry;
#[cfg(feature = "test-support")]
pub mod testing;

use std::sync::Arc;

use swr_plugin::{ParameterDescriptor, ParameterKind, ParameterValue, StageFactory};

pub use stage::BLOCK_MARGIN;
pub use telemetry::{DemodulatorEstimates, Telemetry};

use crate::protocol::HritSignal;

/// Mean magnitude of the soft symbols (`soft_symbols.target_mean_abs` default): 44, the mean
/// magnitude goesrecv produces on the nominal reference recording (44.4 over its first 200 frames,
/// `tests/data/goes-hrit/goes19-hrit-softbits-nominal`), so the later stages see the same scale as
/// on the reference soft bits.
pub const SOFT_TARGET_MEAN_ABS: f64 = 44.0;

/// Carrier lock indicator thresholds (on, off) over windows of [`CARRIER_LOCK_WINDOW`] samples.
/// Measured on the reference recordings (`docs/modules/swr-plugin-goes-hrit.md`): 0.53 nominal,
/// 0.44 marginal, below 0.05 on noise and on the recording without usable signal.
pub const CARRIER_LOCK_THRESHOLDS: (f32, f32) = (0.25, 0.15);
/// Samples per carrier lock window (about 2.2 ms at 1.854 MS/s).
pub const CARRIER_LOCK_WINDOW: usize = 4096;
/// Timing lock indicator thresholds (on, off) over windows of [`TIMING_LOCK_WINDOW`] symbols.
/// Measured: 0.86 nominal, 0.84 marginal, 0.71 to 0.77 on noise (π/4 ≈ 0.785 for white Gaussian
/// noise); a weaker separation than the carrier indicator, hence the longer window.
pub const TIMING_LOCK_THRESHOLDS: (f32, f32) = (0.82, 0.80);
/// Symbols per timing lock window (about 8.8 ms).
pub const TIMING_LOCK_WINDOW: usize = 8192;

/// The stages of the demodulator, in chain order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DemodStage {
    /// `goes-hrit.rate`.
    Rate,
    /// `goes-hrit.agc`.
    Agc,
    /// `goes-hrit.carrier`.
    Carrier,
    /// `goes-hrit.matched_filter`.
    MatchedFilter,
    /// `goes-hrit.timing`.
    Timing,
    /// `goes-hrit.soft_symbols`.
    SoftSymbols,
}

impl DemodStage {
    /// Every stage, in chain order.
    pub const ALL: [Self; 6] = [
        Self::Rate,
        Self::Agc,
        Self::Carrier,
        Self::MatchedFilter,
        Self::Timing,
        Self::SoftSymbols,
    ];

    /// Stage kind.
    #[must_use]
    pub fn kind(self) -> &'static str {
        match self {
            Self::Rate => "goes-hrit.rate",
            Self::Agc => "goes-hrit.agc",
            Self::Carrier => "goes-hrit.carrier",
            Self::MatchedFilter => "goes-hrit.matched_filter",
            Self::Timing => "goes-hrit.timing",
            Self::SoftSymbols => "goes-hrit.soft_symbols",
        }
    }

    /// Name shown to the operator.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Rate => "Working rate",
            Self::Agc => "Gain control",
            Self::Carrier => "Carrier recovery",
            Self::MatchedFilter => "Matched filter",
            Self::Timing => "Symbol timing recovery",
            Self::SoftSymbols => "Soft symbols",
        }
    }

    /// Descriptors of the stage's parameters, with their defaults.
    #[must_use]
    pub fn parameters(self, signal: &HritSignal) -> Vec<ParameterDescriptor> {
        let kind = self.kind();
        let float = |key: &str, min: f64, max: f64, default: f64, unit: Option<&str>| {
            let d = ParameterDescriptor::new(
                key,
                ParameterKind::Float { min, max },
                ParameterValue::Float(default),
            )
            .described_by(&format!("stage.{kind}.{key}"));
            match unit {
                Some(u) => d.unit(u),
                None => d,
            }
        };
        let integer = |key: &str, min: i64, max: i64, default: i64, unit: Option<&str>| {
            let d = ParameterDescriptor::new(
                key,
                ParameterKind::Integer { min, max, step: 1 },
                ParameterValue::Integer(default),
            )
            .described_by(&format!("stage.{kind}.{key}"));
            match unit {
                Some(u) => d.unit(u),
                None => d,
            }
        };
        let damping = || float("damping", 0.1, 4.0, std::f64::consts::FRAC_1_SQRT_2, None);
        match self {
            Self::Rate => vec![
                integer("samples_per_symbol", 2, 4, 2, None),
                float("attenuation_db", 40.0, 100.0, 60.0, Some("dB")),
            ],
            Self::Agc => vec![
                float("attack_s", 1e-4, 1.0, 0.01, Some("s")),
                float("decay_s", 1e-4, 1.0, 0.01, Some("s")),
            ],
            Self::Carrier => vec![
                float("loop_bandwidth", 1e-4, 0.05, 0.004, Some("rad/sample")),
                damping(),
                float("max_offset_hz", 0.0, 400_000.0, 120_000.0, Some("Hz")),
            ],
            Self::MatchedFilter => vec![
                float("roll_off", 0.1, 1.0, signal.roll_off, None),
                integer("span_symbols", 4, 64, 16, Some("symbols")),
            ],
            Self::Timing => vec![
                float("loop_bandwidth", 1e-4, 0.05, 0.001, Some("rad/symbol")),
                damping(),
                float(
                    "max_deviation",
                    1e-4,
                    0.05,
                    signal.symbol_rate_tolerance,
                    None,
                ),
            ],
            Self::SoftSymbols => vec![
                float("target_mean_abs", 8.0, 100.0, SOFT_TARGET_MEAN_ABS, None),
                integer("time_constant_symbols", 64, 1 << 20, 4096, Some("symbols")),
            ],
        }
    }
}

/// The factories of every demodulator stage for `signal`; their stages publish into `telemetry`.
#[must_use]
pub fn factories(signal: &HritSignal, telemetry: &Arc<Telemetry>) -> Vec<Arc<dyn StageFactory>> {
    DemodStage::ALL
        .iter()
        .map(|&s| {
            Arc::new(stage::Factory::new(s, *signal, Arc::clone(telemetry)))
                as Arc<dyn StageFactory>
        })
        .collect()
}
