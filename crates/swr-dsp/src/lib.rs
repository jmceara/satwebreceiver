// SPDX-License-Identifier: GPL-3.0-or-later

//! Signal Processing Engine (layer 2).
//!
//! Delivered: conversion of the native sample formats into the working format (`cf32`), on slices
//! and on pool blocks (task 057); the FFT engine, IQ blocks into power spectra in dBFS (task 047); frequency correction, the NCO
//! mixer and the PPM helper (task 061); DC offset removal and the IQ imbalance estimate (task 163);
//! the demodulation blocks: gain control, carrier and symbol timing recovery, soft symbols (task 078);
//! the physical layer receiver of DVB-S2 (task 372).
//! The DSP blocks, the FFT engine, the spectrum tap and the IQ
//! recorder are added by later tasks; until a processing block runs, the module reports
//! `Not Implemented`.

mod convert;
pub mod dc;
pub mod demod;
pub mod dvbs2;
mod error;
pub mod fft;
pub mod filter;
pub mod freq;
pub mod recording;
pub mod resample;
pub mod simd;
pub mod spectrum;

pub use convert::{ToCf32, convert_block, cs16_to_cf32, cu8_to_cf32};
pub use error::{DspError, ERROR_CODES};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
///
/// `Not Implemented` until a signal processing block runs: format conversion alone processes no
/// signal.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-dsp",
        "Signal Processing Engine",
        2,
        StandardState::NotImplemented,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_not_implemented_in_layer_two() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-dsp");
        assert_eq!(d.layer(), 2);
        assert_eq!(d.state(), &StandardState::NotImplemented);
    }
}
