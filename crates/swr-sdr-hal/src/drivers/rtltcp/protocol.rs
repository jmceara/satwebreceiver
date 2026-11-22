// SPDX-License-Identifier: GPL-3.0-or-later

//! The `rtl_tcp` protocol: the 12-byte greeting and the 5-byte commands.
//!
//! Read from `src/rtl_tcp.c` of the osmocom rtl-sdr and RTL-SDR Blog repositories (master, read
//! 2026-11-21; GPL-2.0-or-later, nothing copied: the layout and the command codes are interface
//! facts, written here from that reading). Both files carry the same protocol code:
//!
//! - greeting, once per accepted client: `RTL0`, tuner type (`u32`), gain count (`u32`), both
//!   big-endian (`htonl`); a field the server could not read stays 0;
//! - then raw IQ bytes only; the server never answers a command;
//! - command: one code byte and one big-endian `u32` parameter (`ntohl`).
//!
//! Details and the server variants: `docs/hardware/rtl-tcp.md`.

/// Bytes of the greeting.
pub(crate) const GREETING_BYTES: usize = 12;
/// Magic of the greeting.
pub(crate) const MAGIC: [u8; 4] = *b"RTL0";
/// Bytes of a command.
pub(crate) const COMMAND_BYTES: usize = 5;

/// Tuner of the served dongle (`enum rtlsdr_tuner` of `rtl-sdr.h`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tuner {
    /// 0: none or not identified.
    Unknown,
    /// 1: Elonics E4000.
    E4000,
    /// 2: Fitipower FC0012.
    Fc0012,
    /// 3: Fitipower FC0013.
    Fc0013,
    /// 4: FCI FC2580.
    Fc2580,
    /// 5: Rafael Micro R820T (also the R860 of the RTL-SDR Blog V3).
    R820t,
    /// 6: Rafael Micro R828D (RTL-SDR Blog V4).
    R828d,
    /// A value the header does not define (a compatible server of another receiver).
    Other(u32),
}

impl Tuner {
    /// The tuner of a greeting value.
    pub(crate) fn from_code(code: u32) -> Self {
        match code {
            0 => Self::Unknown,
            1 => Self::E4000,
            2 => Self::Fc0012,
            3 => Self::Fc0013,
            4 => Self::Fc2580,
            5 => Self::R820t,
            6 => Self::R828d,
            other => Self::Other(other),
        }
    }

    /// The greeting value of the tuner.
    #[cfg(test)]
    pub(crate) fn code(self) -> u32 {
        match self {
            Self::Unknown => 0,
            Self::E4000 => 1,
            Self::Fc0012 => 2,
            Self::Fc0013 => 3,
            Self::Fc2580 => 4,
            Self::R820t => 5,
            Self::R828d => 6,
            Self::Other(code) => code,
        }
    }

    /// Name shown in the device's model.
    pub(crate) fn name(self) -> String {
        match self {
            Self::Unknown => "unknown tuner".to_owned(),
            Self::E4000 => "E4000 tuner".to_owned(),
            Self::Fc0012 => "FC0012 tuner".to_owned(),
            Self::Fc0013 => "FC0013 tuner".to_owned(),
            Self::Fc2580 => "FC2580 tuner".to_owned(),
            Self::R820t => "R820T tuner".to_owned(),
            Self::R828d => "R828D tuner".to_owned(),
            Self::Other(code) => format!("tuner type {code}"),
        }
    }

    /// Whether the tuner is one of the Rafael Micro R82xx family.
    pub(crate) fn is_r82xx(self) -> bool {
        matches!(self, Self::R820t | Self::R828d)
    }
}

/// What the greeting says about the served dongle: the server identity of ADR-034 decision 3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Greeting {
    pub(crate) tuner: Tuner,
    pub(crate) gain_count: u32,
}

impl Greeting {
    /// Parses the 12 bytes of a greeting; `None` without the `RTL0` magic.
    pub(crate) fn parse(bytes: &[u8; GREETING_BYTES]) -> Option<Self> {
        if bytes[..4] != MAGIC {
            return None;
        }
        let tuner = u32::from_be_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        let gain_count = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        Some(Self {
            tuner: Tuner::from_code(tuner),
            gain_count,
        })
    }

    /// The 12 bytes of this greeting (tests and the documentation's example).
    #[cfg(test)]
    pub(crate) fn encode(self) -> [u8; GREETING_BYTES] {
        let mut bytes = [0; GREETING_BYTES];
        bytes[..4].copy_from_slice(&MAGIC);
        bytes[4..8].copy_from_slice(&self.tuner.code().to_be_bytes());
        bytes[8..].copy_from_slice(&self.gain_count.to_be_bytes());
        bytes
    }
}

/// A command of the protocol. Codes 0x01 – 0x0e are handled by both servers read; any other code
/// is ignored by them. 0x06 (IF gain of a stage), 0x0b and 0x0c (crystal frequencies) are not
/// used by the driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// 0x01 `rtlsdr_set_center_freq`, hertz.
    Frequency(u32),
    /// 0x02 `rtlsdr_set_sample_rate`, samples per second.
    SampleRate(u32),
    /// 0x03 `rtlsdr_set_tuner_gain_mode`: `true` manual (1), `false` the tuner's AGC (0).
    ManualGain(bool),
    /// 0x04 `rtlsdr_set_tuner_gain`, tenths of a decibel.
    Gain(i32),
    /// 0x05 `rtlsdr_set_freq_correction`, ppm (two's complement).
    FrequencyCorrection(i32),
    /// 0x07 `rtlsdr_set_testmode`.
    TestMode(bool),
    /// 0x08 `rtlsdr_set_agc_mode`: the RTL2832's digital AGC.
    RtlAgc(bool),
    /// 0x09 `rtlsdr_set_direct_sampling`: 0 off, 1 I input, 2 Q input.
    DirectSampling(u32),
    /// 0x0a `rtlsdr_set_offset_tuning`.
    OffsetTuning(bool),
    /// 0x0d gain by index of the server's table (`rtlsdr_set_tuner_gain(gains[index])`).
    GainIndex(u32),
    /// 0x0e `rtlsdr_set_bias_tee` (GPIO 0).
    BiasTee(bool),
}

impl Command {
    /// Code byte of the command.
    pub(crate) fn code(self) -> u8 {
        match self {
            Self::Frequency(_) => 0x01,
            Self::SampleRate(_) => 0x02,
            Self::ManualGain(_) => 0x03,
            Self::Gain(_) => 0x04,
            Self::FrequencyCorrection(_) => 0x05,
            Self::TestMode(_) => 0x07,
            Self::RtlAgc(_) => 0x08,
            Self::DirectSampling(_) => 0x09,
            Self::OffsetTuning(_) => 0x0a,
            Self::GainIndex(_) => 0x0d,
            Self::BiasTee(_) => 0x0e,
        }
    }

    /// The parameter as sent.
    pub(crate) fn parameter(self) -> u32 {
        match self {
            Self::Frequency(v)
            | Self::SampleRate(v)
            | Self::DirectSampling(v)
            | Self::GainIndex(v) => v,
            Self::ManualGain(b)
            | Self::TestMode(b)
            | Self::RtlAgc(b)
            | Self::OffsetTuning(b)
            | Self::BiasTee(b) => u32::from(b),
            // The server reads the parameter as an `int`: two's complement on the wire.
            Self::Gain(v) | Self::FrequencyCorrection(v) => u32::from_be_bytes(v.to_be_bytes()),
        }
    }

    /// The 5 bytes of the command.
    pub(crate) fn encode(self) -> [u8; COMMAND_BYTES] {
        let p = self.parameter().to_be_bytes();
        [self.code(), p[0], p[1], p[2], p[3]]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_valid_greeting_gives_tuner_and_gain_count() {
        let bytes = [b'R', b'T', b'L', b'0', 0, 0, 0, 5, 0, 0, 0, 29];
        assert_eq!(
            Greeting::parse(&bytes),
            Some(Greeting {
                tuner: Tuner::R820t,
                gain_count: 29
            })
        );
        let other = Greeting {
            tuner: Tuner::Other(0x0102_0304),
            gain_count: 0x0a0b_0c0d,
        };
        assert_eq!(
            other.encode(),
            [b'R', b'T', b'L', b'0', 1, 2, 3, 4, 0x0a, 0x0b, 0x0c, 0x0d]
        );
        assert_eq!(Greeting::parse(&other.encode()), Some(other));
    }

    #[test]
    fn a_greeting_without_the_magic_is_refused() {
        for magic in [*b"RTL1", *b"rtl0", [0; 4], *b"SPYS"] {
            let mut bytes = [0; GREETING_BYTES];
            bytes[..4].copy_from_slice(&magic);
            assert_eq!(Greeting::parse(&bytes), None, "{magic:?}");
        }
    }

    #[test]
    fn tuner_codes_round_trip() {
        for code in 0..=8 {
            assert_eq!(Tuner::from_code(code).code(), code);
        }
        assert_eq!(Tuner::from_code(7), Tuner::Other(7));
        assert!(Tuner::R828d.is_r82xx() && !Tuner::E4000.is_r82xx());
        assert_eq!(Tuner::Other(9).name(), "tuner type 9");
    }

    #[test]
    fn every_command_has_its_bytes() {
        let cases: [(Command, [u8; 5]); 18] = [
            (
                Command::Frequency(137_100_000),
                [0x01, 0x08, 0x2b, 0xfa, 0xe0],
            ),
            (
                Command::SampleRate(2_048_000),
                [0x02, 0x00, 0x1f, 0x40, 0x00],
            ),
            (Command::ManualGain(true), [0x03, 0, 0, 0, 1]),
            (Command::ManualGain(false), [0x03, 0, 0, 0, 0]),
            (Command::Gain(496), [0x04, 0, 0, 0x01, 0xf0]),
            (Command::Gain(-10), [0x04, 0xff, 0xff, 0xff, 0xf6]),
            (
                Command::FrequencyCorrection(-1),
                [0x05, 0xff, 0xff, 0xff, 0xff],
            ),
            (Command::FrequencyCorrection(42), [0x05, 0, 0, 0, 42]),
            (Command::TestMode(true), [0x07, 0, 0, 0, 1]),
            (Command::RtlAgc(true), [0x08, 0, 0, 0, 1]),
            (Command::RtlAgc(false), [0x08, 0, 0, 0, 0]),
            (Command::DirectSampling(2), [0x09, 0, 0, 0, 2]),
            (Command::OffsetTuning(true), [0x0a, 0, 0, 0, 1]),
            (Command::GainIndex(28), [0x0d, 0, 0, 0, 28]),
            (Command::BiasTee(true), [0x0e, 0, 0, 0, 1]),
            (Command::BiasTee(false), [0x0e, 0, 0, 0, 0]),
            (Command::TestMode(false), [0x07, 0, 0, 0, 0]),
            (Command::Frequency(u32::MAX), [0x01, 0xff, 0xff, 0xff, 0xff]),
        ];
        for (command, bytes) in cases {
            assert_eq!(command.encode(), bytes, "{command:?}");
        }
    }
}
