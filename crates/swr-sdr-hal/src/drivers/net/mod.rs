// SPDX-License-Identifier: GPL-3.0-or-later

//! Network transport of the remote sources (ADR-034, task 279), shared by every network driver.
//!
//! A protocol driver writes only its protocol over these pieces:
//!
//! - [`Endpoint`]: host, port and the time limits, each injectable (defaults of ADR-034).
//! - [`Resolver`]: name resolution on a short-lived thread (`swr-resolve`) bounded by the connect
//!   timeout, at most one in flight per source; a literal address needs no thread.
//! - [`connect`]: `TcpStream::connect_timeout` over every resolved address within the connect
//!   timeout overall, `TCP_NODELAY`, write timeout; gives a [`Link`] for the handshake.
//! - [`Link::start`]: the reader thread (`swr-net-<n>`) that drains the socket into a
//!   [`StreamSink`] and ends on closure, reset, silence or a protocol fault; gives the
//!   [`Connection`], which serialises the commands.
//! - [`StreamSlot`], [`SampleSink`], [`NetReader`]: the sample path. The sink decodes the bytes
//!   straight into pool blocks of the bounded ring (`drivers/ring.rs`); a full ring drops and counts
//!   (`DetectedByDriver`); the reader is the `StreamReader` of the device.
//!
//! Reception first (`docs/architecture/data-flow.md`): the reader thread allocates its byte buffer
//! once and then takes no lock, makes no allocation and writes no log per block; every wait is
//! bounded. Nothing here uses `unsafe` or a crate beyond `std`.

// Without the test support, the pieces only the tests and the framing protocol (SpyServer, task
// 282) use are unused by the rtl_tcp driver alone.
#![cfg_attr(
    not(any(feature = "test-support", test)),
    allow(dead_code, unused_imports)
)]

mod link;
mod resolve;
mod stream;

use std::time::Duration;

use crate::contract::RemoteEndpoint;
use crate::error::SdrHalError;

pub use link::{Connection, Link, StreamSink, connect};
pub use resolve::{LookupFn, Resolver};
pub use stream::{NetReader, SampleSink, StreamSlot, WireSample};

#[cfg(feature = "test-support")]
pub use link::set_chunk_hook;

/// Where a remote server is and how long to wait for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    /// Key of the source (its identifier): at most one resolution in flight per key.
    pub key: String,
    /// DNS name, IPv4 literal or IPv6 literal (with or without brackets).
    pub host: String,
    /// TCP port.
    pub port: u16,
    /// Limit of resolution and connection together.
    pub connect_timeout: Duration,
    /// Silence after which the reader ends with [`NetLoss::Silent`]; changeable while connected
    /// ([`Connection::set_inactivity_timeout`]).
    pub inactivity_timeout: Duration,
    /// Limit of one command write.
    pub write_timeout: Duration,
}

impl Endpoint {
    /// Default connect timeout (ADR-034 decision 1).
    pub const DEFAULT_CONNECT_TIMEOUT: Duration = RemoteEndpoint::DEFAULT_CONNECT_TIMEOUT;
    /// Default inactivity timeout (ADR-034 decision 1).
    pub const DEFAULT_INACTIVITY_TIMEOUT: Duration = RemoteEndpoint::DEFAULT_INACTIVITY_TIMEOUT;
    /// Default write timeout of a command (task 279).
    pub const DEFAULT_WRITE_TIMEOUT: Duration = Duration::from_secs(2);

    /// An endpoint with the default time limits.
    #[must_use]
    pub fn new(key: impl Into<String>, host: impl Into<String>, port: u16) -> Self {
        Self {
            key: key.into(),
            host: host.into(),
            port,
            connect_timeout: Self::DEFAULT_CONNECT_TIMEOUT,
            inactivity_timeout: Self::DEFAULT_INACTIVITY_TIMEOUT,
            write_timeout: Self::DEFAULT_WRITE_TIMEOUT,
        }
    }

    /// The endpoint of a configured remote source.
    #[must_use]
    pub fn from_remote(remote: &RemoteEndpoint) -> Self {
        Self {
            key: remote.source_id.clone(),
            host: remote.host.clone(),
            port: remote.port,
            connect_timeout: remote.connect_timeout,
            inactivity_timeout: remote.inactivity_timeout,
            write_timeout: Self::DEFAULT_WRITE_TIMEOUT,
        }
    }
}

/// Why a connection ended without being closed by the station.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum NetLoss {
    /// The server closed the connection (end of stream).
    Closed = 1,
    /// The connection was reset or a read failed.
    Reset = 2,
    /// No byte for the inactivity timeout.
    Silent = 3,
    /// A command could not be written within the write timeout.
    WriteFailed = 4,
    /// The protocol found a malformed message or another protocol on the port.
    Protocol = 5,
    /// The server speaks an unsupported version of the protocol.
    ProtocolVersion = 6,
}

impl NetLoss {
    /// The error of the loss: `sdr.device_disconnected` for closure, reset and a failed write,
    /// `sdr.stream_silent`, `sdr.protocol_error`, `sdr.protocol_version`.
    #[must_use]
    pub fn error(self) -> SdrHalError {
        match self {
            Self::Closed | Self::Reset | Self::WriteFailed => SdrHalError::Disconnected,
            Self::Silent => SdrHalError::StreamSilent,
            Self::Protocol => SdrHalError::ProtocolError,
            Self::ProtocolVersion => SdrHalError::ProtocolVersion,
        }
    }

    fn from_u8(value: u8) -> Option<Self> {
        Some(match value {
            1 => Self::Closed,
            2 => Self::Reset,
            3 => Self::Silent,
            4 => Self::WriteFailed,
            5 => Self::Protocol,
            6 => Self::ProtocolVersion,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::DriverId;

    #[test]
    fn losses_map_to_their_codes_and_round_trip() {
        for loss in [
            NetLoss::Closed,
            NetLoss::Reset,
            NetLoss::Silent,
            NetLoss::WriteFailed,
            NetLoss::Protocol,
            NetLoss::ProtocolVersion,
        ] {
            assert_eq!(NetLoss::from_u8(loss as u8), Some(loss));
        }
        assert_eq!(NetLoss::from_u8(0), None);
        assert_eq!(NetLoss::Closed.error().code(), "sdr.device_disconnected");
        assert_eq!(
            NetLoss::WriteFailed.error().code(),
            "sdr.device_disconnected"
        );
        assert_eq!(NetLoss::Silent.error().code(), "sdr.stream_silent");
        assert_eq!(NetLoss::Protocol.error().code(), "sdr.protocol_error");
        assert_eq!(
            NetLoss::ProtocolVersion.error().code(),
            "sdr.protocol_version"
        );
    }

    #[test]
    fn a_remote_endpoint_gives_its_time_limits() {
        let mut remote = RemoteEndpoint::new("roof", DriverId::Simulated, "::1", 1234);
        remote.inactivity_timeout = Duration::from_secs(9);
        let endpoint = Endpoint::from_remote(&remote);
        assert_eq!(endpoint.key, "roof");
        assert_eq!(endpoint.port, 1234);
        assert_eq!(endpoint.inactivity_timeout, Duration::from_secs(9));
        assert_eq!(endpoint.write_timeout, Endpoint::DEFAULT_WRITE_TIMEOUT);
    }
}
