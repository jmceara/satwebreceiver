// SPDX-License-Identifier: GPL-3.0-or-later

//! Complex sample formats carried by sample blocks.

use std::fmt;

/// Format of the complex samples of a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SampleFormat {
    /// Interleaved unsigned 8-bit I/Q, offset binary (RTL-SDR native format).
    Cu8,
    /// Interleaved signed 16-bit I/Q (Airspy and `PlutoSDR` native format).
    Cs16,
    /// Interleaved 32-bit float I/Q: the working format of signal processing.
    Cf32,
}

impl SampleFormat {
    /// Stable name of the format (`cu8`, `cs16`, `cf32`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Cu8 => "cu8",
            Self::Cs16 => "cs16",
            Self::Cf32 => "cf32",
        }
    }

    /// Bytes of one complex sample.
    #[must_use]
    pub fn bytes_per_sample(self) -> usize {
        match self {
            Self::Cu8 => 2,
            Self::Cs16 => 4,
            Self::Cf32 => 8,
        }
    }
}

impl fmt::Display for SampleFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A complex sample type that a block can hold.
pub trait Sample: Copy + Default + Send + Sync + 'static {
    /// The format this type represents.
    const FORMAT: SampleFormat;
}

/// Complex sample, unsigned 8-bit components in offset binary (127.5 is zero).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Cu8 {
    /// In-phase component.
    pub i: u8,
    /// Quadrature component.
    pub q: u8,
}

/// Complex sample, signed 16-bit components (full scale 32 768).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Cs16 {
    /// In-phase component.
    pub i: i16,
    /// Quadrature component.
    pub q: i16,
}

/// Complex sample, 32-bit float components (full scale 1.0): the working format.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cf32 {
    /// Real (in-phase) component.
    pub re: f32,
    /// Imaginary (quadrature) component.
    pub im: f32,
}

impl Cf32 {
    /// A sample from its components.
    #[must_use]
    pub const fn new(re: f32, im: f32) -> Self {
        Self { re, im }
    }
}

impl Sample for Cu8 {
    const FORMAT: SampleFormat = SampleFormat::Cu8;
}

impl Sample for Cs16 {
    const FORMAT: SampleFormat = SampleFormat::Cs16;
}

impl Sample for Cf32 {
    const FORMAT: SampleFormat = SampleFormat::Cf32;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_match_the_declared_bytes_per_sample() {
        assert_eq!(size_of::<Cu8>(), SampleFormat::Cu8.bytes_per_sample());
        assert_eq!(size_of::<Cs16>(), SampleFormat::Cs16.bytes_per_sample());
        assert_eq!(size_of::<Cf32>(), SampleFormat::Cf32.bytes_per_sample());
    }

    #[test]
    fn names_are_stable() {
        assert_eq!(Cu8::FORMAT.to_string(), "cu8");
        assert_eq!(Cs16::FORMAT.to_string(), "cs16");
        assert_eq!(Cf32::FORMAT.to_string(), "cf32");
    }
}
