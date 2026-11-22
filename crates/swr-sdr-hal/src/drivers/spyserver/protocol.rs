// SPDX-License-Identifier: GPL-3.0-or-later

//! The `SpyServer` protocol 2.0.1700, as the public clients read on 2026-11-21 use it (SDR++
//! `spyserver_source`, gr-osmosdr `spyserver`, `SDRangel` `remotetcpinput`; nothing copied, the
//! layout is restated here from the field lists: `docs/hardware/spyserver.md#protocol`).
//!
//! Every integer is a little-endian `u32`. A command is a header (command type, body size) and its
//! body; a message from the server is a 20-byte header (protocol identifier, message type whose
//! low 16 bits are the type, stream type, sequence number, body size) and its body. Every field
//! read is range-checked here; a value out of range is a protocol fault.

use crate::error::SdrHalError;

/// Protocol version sent in `HELLO`: 2.0.1700.
pub(crate) const PROTOCOL_VERSION: u32 = 0x0200_06A4;
/// The only major version the driver speaks.
pub(crate) const PROTOCOL_MAJOR: u32 = 2;
/// Client name of `HELLO` (ADR-034 decision 7: nothing else about the station is sent).
pub(crate) const CLIENT_NAME: &str = "SatWebReceiver";

/// Largest message body the server may send (`SPYSERVER_MAX_MESSAGE_BODY_SIZE`, 1 MiB).
pub(crate) const MAX_BODY_BYTES: u32 = 1 << 20;
/// Bytes of a message header.
pub(crate) const HEADER_BYTES: usize = 20;
/// Bytes of a `DEVICE_INFO` body (12 fields).
pub(crate) const DEVICE_INFO_BYTES: usize = 48;
/// Bytes of a `CLIENT_SYNC` body (9 fields).
pub(crate) const CLIENT_SYNC_BYTES: usize = 36;

const CMD_HELLO: u32 = 0;
const CMD_SET_SETTING: u32 = 2;
const CMD_PING: u32 = 3;

/// Settings of `SET_SETTING`.
pub(crate) const SETTING_STREAMING_MODE: u32 = 0;
pub(crate) const SETTING_STREAMING_ENABLED: u32 = 1;
pub(crate) const SETTING_GAIN: u32 = 2;
pub(crate) const SETTING_IQ_FORMAT: u32 = 100;
pub(crate) const SETTING_IQ_FREQUENCY: u32 = 101;
pub(crate) const SETTING_IQ_DECIMATION: u32 = 102;

/// Streaming mode "IQ only" (the station computes its own spectrum).
pub(crate) const STREAM_MODE_IQ_ONLY: u32 = 1;

/// Message types (low 16 bits of the header's message type).
pub(crate) const MSG_DEVICE_INFO: u16 = 0;
pub(crate) const MSG_CLIENT_SYNC: u16 = 1;
#[cfg_attr(not(test), allow(dead_code))] // skipped like any other status message
pub(crate) const MSG_PONG: u16 = 2;
pub(crate) const MSG_UINT8_IQ: u16 = 100;
pub(crate) const MSG_INT16_IQ: u16 = 101;
pub(crate) const MSG_INT24_IQ: u16 = 102;
pub(crate) const MSG_FLOAT_IQ: u16 = 103;

/// Largest major version read as a `SpyServer` of another version rather than another protocol.
const MAX_PLAUSIBLE_MAJOR: u32 = 15;
/// Largest decimation stage count accepted (the rate is divided by 2 per stage).
const MAX_DECIMATION_STAGES: u32 = 24;
/// Largest maximum sample rate accepted, samples per second.
const MAX_SAMPLE_RATE: u32 = 100_000_000;
/// Largest gain index accepted.
const MAX_GAIN_INDEX: u32 = 1_000;

/// Little-endian `u32` at word `index` of `bytes` (the caller checked the length).
fn word(bytes: &[u8], index: usize) -> u32 {
    let at = index * 4;
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// A command: header and body.
fn command(kind: u32, body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(8 + body.len());
    bytes.extend_from_slice(&kind.to_le_bytes());
    bytes.extend_from_slice(&u32::try_from(body.len()).unwrap_or(0).to_le_bytes());
    bytes.extend_from_slice(body);
    bytes
}

/// `HELLO`: the protocol version and the client name (no terminator, no length: the body size
/// gives it).
pub(crate) fn hello() -> Vec<u8> {
    let mut body = PROTOCOL_VERSION.to_le_bytes().to_vec();
    body.extend_from_slice(CLIENT_NAME.as_bytes());
    command(CMD_HELLO, &body)
}

/// Bytes of a `SET_SETTING` command.
pub(crate) const SET_SETTING_BYTES: usize = 16;

/// `SET_SETTING`: the setting and one value.
pub(crate) fn set_setting(setting: u32, value: u32) -> [u8; SET_SETTING_BYTES] {
    let mut bytes = [0_u8; SET_SETTING_BYTES];
    bytes[..4].copy_from_slice(&CMD_SET_SETTING.to_le_bytes());
    bytes[4..8].copy_from_slice(&8_u32.to_le_bytes());
    bytes[8..12].copy_from_slice(&setting.to_le_bytes());
    bytes[12..].copy_from_slice(&value.to_le_bytes());
    bytes
}

/// `PING` with an empty body (the keep-alive of an idle connection).
pub(crate) const PING: [u8; 8] = {
    let kind = CMD_PING.to_le_bytes();
    [kind[0], kind[1], kind[2], kind[3], 0, 0, 0, 0]
};

/// A message header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Header {
    /// Protocol version of the server (major in the high byte).
    pub(crate) protocol: u32,
    /// Message type (low 16 bits of the field).
    pub(crate) kind: u16,
    /// High 16 bits of the message type (SDR++ reads a gain in decibels there; not applied).
    pub(crate) flags: u16,
    pub(crate) sequence: u32,
    pub(crate) body: u32,
}

/// Why a header is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HeaderFault {
    /// Body larger than [`MAX_BODY_BYTES`].
    Oversized,
    /// A protocol major version other than 2 (at most 15) on a message type the protocol knows.
    Version,
    /// A protocol identifier other than 2 on a type the protocol does not know: another
    /// protocol on the port (an `rtl_tcp` greeting, for example).
    Foreign,
}

impl Header {
    /// Parses and checks a header. The protocol identifier is checked on every message with a
    /// body or a non-zero identifier: major version 2 only.
    pub(crate) fn parse(bytes: &[u8; HEADER_BYTES]) -> Result<Self, HeaderFault> {
        let message = word(bytes, 1);
        #[allow(clippy::cast_possible_truncation)] // the two halves of the field
        let header = Self {
            protocol: word(bytes, 0),
            kind: (message & 0xffff) as u16,
            flags: (message >> 16) as u16,
            sequence: word(bytes, 3),
            body: word(bytes, 4),
        };
        if header.body > MAX_BODY_BYTES {
            return Err(HeaderFault::Oversized);
        }
        if (header.body > 0 || header.protocol != 0) && header.protocol >> 24 != PROTOCOL_MAJOR {
            // A plausible version on a known type is a SpyServer of another version; anything
            // else (the `RTL0` of an `rtl_tcp` greeting reads as major 0x30) another protocol.
            return Err(
                if header.is_known() && header.protocol >> 24 <= MAX_PLAUSIBLE_MAJOR {
                    HeaderFault::Version
                } else {
                    HeaderFault::Foreign
                },
            );
        }
        Ok(header)
    }

    /// Whether the type is one of protocol 2.0.1700 (status, IQ, AF and FFT messages).
    fn is_known(self) -> bool {
        matches!(self.kind, 0..=3 | 100..=103 | 200..=203 | 300 | 301)
    }

    /// Whether the message carries IQ samples.
    pub(crate) fn is_iq(self) -> bool {
        matches!(
            self.kind,
            MSG_UINT8_IQ | MSG_INT16_IQ | MSG_INT24_IQ | MSG_FLOAT_IQ
        )
    }
}

impl HeaderFault {
    /// The error at Connect.
    pub(crate) fn error(self) -> SdrHalError {
        match self {
            Self::Oversized | Self::Foreign => SdrHalError::ProtocolError,
            Self::Version => SdrHalError::ProtocolVersion,
        }
    }
}

/// Receiver type of `DEVICE_INFO`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DeviceType {
    AirspyOne,
    AirspyHf,
    RtlSdr,
    /// A value the protocol version does not list.
    Other(u32),
}

impl DeviceType {
    /// Name shown as the model.
    pub(crate) fn name(self) -> String {
        match self {
            Self::AirspyOne => "Airspy One".to_owned(),
            Self::AirspyHf => "Airspy HF+".to_owned(),
            Self::RtlSdr => "RTL-SDR".to_owned(),
            Self::Other(code) => format!("receiver type {code}"),
        }
    }
}

/// IQ sample formats of the protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum IqFormat {
    Uint8,
    Int16,
    Int24,
    Float,
    /// 4-bit FFT format: never an IQ format.
    Dint4,
}

impl IqFormat {
    /// `None` for an unknown code; `Some(None)` for code 0 (no format forced).
    #[allow(clippy::option_option)]
    fn of(code: u32) -> Option<Option<Self>> {
        Some(match code {
            0 => None,
            1 => Some(Self::Uint8),
            2 => Some(Self::Int16),
            3 => Some(Self::Int24),
            4 => Some(Self::Float),
            5 => Some(Self::Dint4),
            _ => return None,
        })
    }

    /// Code of `SET_SETTING IQ_FORMAT`.
    pub(crate) fn code(self) -> u32 {
        match self {
            Self::Uint8 => 1,
            Self::Int16 => 2,
            Self::Int24 => 3,
            Self::Float => 4,
            Self::Dint4 => 5,
        }
    }

    /// Message type of its IQ messages.
    pub(crate) fn message(self) -> Option<u16> {
        match self {
            Self::Uint8 => Some(MSG_UINT8_IQ),
            Self::Int16 => Some(MSG_INT16_IQ),
            Self::Int24 => Some(MSG_INT24_IQ),
            Self::Float => Some(MSG_FLOAT_IQ),
            Self::Dint4 => None,
        }
    }
}

/// `DEVICE_INFO`: the receiver the server serves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DeviceInfo {
    pub(crate) device_type: DeviceType,
    pub(crate) serial: u32,
    pub(crate) max_sample_rate: u32,
    pub(crate) max_bandwidth: u32,
    pub(crate) decimation_stages: u32,
    pub(crate) gain_stages: u32,
    pub(crate) max_gain_index: u32,
    pub(crate) min_frequency: u32,
    pub(crate) max_frequency: u32,
    /// Resolution of the converter in bits (0: not given).
    pub(crate) resolution: u32,
    pub(crate) min_decimation: u32,
    /// The format the server imposes, if any.
    pub(crate) forced_format: Option<IqFormat>,
}

/// Why `DEVICE_INFO` is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InfoFault {
    /// Device type 0: the server has no receiver to offer now.
    NoDevice,
    /// A field out of range.
    Malformed,
}

impl InfoFault {
    /// The error at Connect: no receiver now is `sdr.device_busy` (retried), a malformed body
    /// `sdr.protocol_error`.
    pub(crate) fn error(self) -> SdrHalError {
        match self {
            Self::NoDevice => SdrHalError::DeviceBusy,
            Self::Malformed => SdrHalError::ProtocolError,
        }
    }
}

impl DeviceInfo {
    /// Parses and range-checks a body (at least [`DEVICE_INFO_BYTES`]; extra bytes ignored).
    pub(crate) fn parse(body: &[u8]) -> Result<Self, InfoFault> {
        if body.len() < DEVICE_INFO_BYTES {
            return Err(InfoFault::Malformed);
        }
        let device_type = match word(body, 0) {
            0 => return Err(InfoFault::NoDevice),
            1 => DeviceType::AirspyOne,
            2 => DeviceType::AirspyHf,
            3 => DeviceType::RtlSdr,
            other => DeviceType::Other(other),
        };
        let info = Self {
            device_type,
            serial: word(body, 1),
            max_sample_rate: word(body, 2),
            max_bandwidth: word(body, 3),
            decimation_stages: word(body, 4),
            gain_stages: word(body, 5),
            max_gain_index: word(body, 6),
            min_frequency: word(body, 7),
            max_frequency: word(body, 8),
            resolution: word(body, 9),
            min_decimation: word(body, 10),
            forced_format: IqFormat::of(word(body, 11)).ok_or(InfoFault::Malformed)?,
        };
        let valid = (1..=MAX_SAMPLE_RATE).contains(&info.max_sample_rate)
            && info.decimation_stages <= MAX_DECIMATION_STAGES
            && info.min_decimation <= info.decimation_stages
            && info.max_sample_rate >> info.decimation_stages >= 1
            && info.max_gain_index <= MAX_GAIN_INDEX
            && info.min_frequency < info.max_frequency
            && info.forced_format != Some(IqFormat::Dint4);
        if valid {
            Ok(info)
        } else {
            Err(InfoFault::Malformed)
        }
    }

    /// Sample rate after `decimation` stages.
    pub(crate) fn rate(&self, decimation: u32) -> u64 {
        u64::from(self.max_sample_rate >> decimation.min(31))
    }

    /// The decimation that gives `rate`, if any.
    pub(crate) fn decimation_of(&self, rate: u64) -> Option<u32> {
        (self.min_decimation..=self.decimation_stages).find(|&d| self.rate(d) == rate)
    }

    /// Resolution in bits, when the server gives a plausible one.
    pub(crate) fn resolution_bits(&self) -> Option<u8> {
        u8::try_from(self.resolution)
            .ok()
            .filter(|bits| (1..=32).contains(bits))
    }
}

/// `CLIENT_SYNC`: the receiver's state as the server shows it to this client.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ClientSync {
    pub(crate) can_control: bool,
    pub(crate) gain: u32,
    pub(crate) device_center: u32,
    pub(crate) iq_center: u32,
    pub(crate) min_iq_center: u32,
    pub(crate) max_iq_center: u32,
}

impl ClientSync {
    /// Words of the latest-value hand-over.
    pub(crate) const WORDS: usize = 6;

    /// Parses and range-checks a body (at least [`CLIENT_SYNC_BYTES`]; extra bytes ignored):
    /// the gain index must be within the receiver's.
    pub(crate) fn parse(body: &[u8], info: &DeviceInfo) -> Option<Self> {
        if body.len() < CLIENT_SYNC_BYTES {
            return None;
        }
        let sync = Self {
            can_control: word(body, 0) != 0,
            gain: word(body, 1),
            device_center: word(body, 2),
            iq_center: word(body, 3),
            min_iq_center: word(body, 5),
            max_iq_center: word(body, 6),
        };
        (sync.gain <= info.max_gain_index && sync.min_iq_center <= sync.max_iq_center)
            .then_some(sync)
    }

    pub(crate) fn to_words(self) -> [u32; Self::WORDS] {
        [
            u32::from(self.can_control),
            self.gain,
            self.device_center,
            self.iq_center,
            self.min_iq_center,
            self.max_iq_center,
        ]
    }

    pub(crate) fn from_words(words: [u32; Self::WORDS]) -> Self {
        Self {
            can_control: words[0] != 0,
            gain: words[1],
            device_center: words[2],
            iq_center: words[3],
            min_iq_center: words[4],
            max_iq_center: words[5],
        }
    }

    /// The centre of this client's IQ stream: the IQ centre, or the receiver's centre when the
    /// server gives none; `None` when neither lies in the receiver's range.
    pub(crate) fn centre(&self, info: &DeviceInfo) -> Option<u32> {
        let range = info.min_frequency..=info.max_frequency;
        [self.iq_center, self.device_center]
            .into_iter()
            .find(|f| range.contains(f))
    }
}
