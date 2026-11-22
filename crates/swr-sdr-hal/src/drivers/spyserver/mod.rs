// SPDX-License-Identifier: GPL-3.0-or-later

//! `SpyServer` client driver (task 282, ADR-034): a receiver served by Airspy `SpyServer` (RTL-SDR,
//! Airspy One, Airspy HF+) on a local or remote host, opened from the configured endpoint. Pure
//! Rust over the network transport (`drivers/net/`), compiled with the `driver-spyserver` feature.
//!
//! - `protocol`: the commands, the message header and the `DEVICE_INFO` and `CLIENT_SYNC` bodies;
//! - `capabilities`: capabilities from `DEVICE_INFO` and the sample format of the connection;
//! - `sink`: the reader-thread side (framing, sequence gaps, `CLIENT_SYNC` hand-over, `PING`);
//! - `device`: the control operations as `SET_SETTING` commands, the read-only mode.
//!
//! Connect: the transport connects within the connect timeout; the driver sends `HELLO` and reads
//! messages until it has `DEVICE_INFO` and `CLIENT_SYNC`, within the connect timeout too. A server
//! that closes, stays silent or offers no receiver (device type 0) refuses a new client:
//! `sdr.device_busy`, retried. A protocol major version other than 2 is `sdr.protocol_version`,
//! another protocol on the port or a malformed message `sdr.protocol_error`, both final. Then
//! the driver selects the IQ-only stream, its sample format and the decimation.
//!
//! Rules: `docs/modules/swr-sdr-hal.md#spyserver-driver`; protocol, sources and limits:
//! `docs/hardware/spyserver.md`.

mod capabilities;
mod device;
mod protocol;
mod sink;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use swr_core::{Cf32, Cs16, Cu8, SampleFormat};

use crate::contract::{
    Device, DeviceDescriptor, DriverEntryPoint, Operation, RemoteEndpoint, SettingValue,
};
use crate::drivers::net::{self, Endpoint, Link, NetLoss, Resolver, StreamSlot, WireSample};
use crate::error::SdrHalError;
use crate::registry::DriverId;

use device::SpyDevice;
use protocol::{
    ClientSync, DeviceInfo, HEADER_BYTES, Header, IqFormat, MSG_CLIENT_SYNC, MSG_DEVICE_INFO,
    SETTING_IQ_DECIMATION, SETTING_IQ_FORMAT, SETTING_STREAMING_MODE, STREAM_MODE_IQ_ONLY, hello,
    set_setting,
};
use sink::{Control, PING_INTERVAL, SpySink};

/// Entry point handed to the registry: a remote driver.
pub(crate) const ENTRY_POINT: Option<DriverEntryPoint> =
    Some(DriverEntryPoint::new_remote(connect_remote));

/// Manufacturer shown for every server: the protocol (the receiver is the model).
pub(crate) const MANUFACTURER: &str = "SpyServer";

/// Option of the source: the sample format requested (`cs16` by default, `cu8` to halve the
/// bandwidth).
pub(crate) const FORMAT_OPTION: &str = "spyserver.format";

/// Blocks of the ring: 64 blocks of 32 768 samples, about 0.87 s at 2.4 MS/s.
pub(crate) const RING_BLOCKS: usize = 64;
/// Samples per block of the ring.
pub(crate) const BLOCK_SAMPLES: usize = 32_768;
/// Byte buffer of the reader thread.
const CHUNK_BYTES: usize = 64 * 1024;
/// Most messages read by the handshake before `DEVICE_INFO` and `CLIENT_SYNC` are both in.
const HANDSHAKE_MESSAGES: usize = 16;

/// Sources open in this process, by source identifier.
static OPEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn open_sources() -> MutexGuard<'static, BTreeSet<String>> {
    OPEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A source held open; dropping it frees the source.
#[derive(Debug)]
pub(crate) struct OpenGuard(String);

impl OpenGuard {
    /// Takes the source, or `DeviceBusy` when it is already open.
    fn take(source_id: &str) -> Result<Self, SdrHalError> {
        if open_sources().insert(source_id.to_owned()) {
            Ok(Self(source_id.to_owned()))
        } else {
            Err(SdrHalError::DeviceBusy)
        }
    }
}

impl Drop for OpenGuard {
    fn drop(&mut self) {
        open_sources().remove(&self.0);
    }
}

/// The descriptor of a connected server: the receiver type as model and its serial (the server
/// identity of ADR-034 decision 3).
pub(crate) fn descriptor(endpoint: &RemoteEndpoint, info: &DeviceInfo) -> DeviceDescriptor {
    DeviceDescriptor {
        driver: DriverId::SpyServer,
        manufacturer: MANUFACTURER.to_owned(),
        model: info.device_type.name(),
        serial: Some(format!("{:08X}", info.serial)),
        path: endpoint.address(),
        simulated: false,
    }
}

/// What the handshake learnt.
#[derive(Clone, Copy)]
struct Handshake {
    info: DeviceInfo,
    sync: ClientSync,
    last_sequence: u32,
}

/// Reads exactly `buffer.len()` bytes before `deadline`.
fn read_until(link: &mut Link, buffer: &mut [u8], deadline: Instant) -> Result<(), SdrHalError> {
    let left = deadline.saturating_duration_since(Instant::now());
    match link.read_exact(buffer, left.max(Duration::from_millis(1))) {
        Ok(()) => Ok(()),
        // Accepted but silent or closed at once: the server refuses another client.
        Err(NetLoss::Silent | NetLoss::Closed | NetLoss::Reset) => Err(SdrHalError::DeviceBusy),
        Err(loss) => Err(loss.error()),
    }
}

/// Reads a body of `len` bytes, keeping its first `keep.len()` bytes; the rest is discarded
/// through a fixed buffer (the server's body size never drives an allocation).
fn read_body(
    link: &mut Link,
    len: usize,
    keep: &mut [u8],
    deadline: Instant,
) -> Result<usize, SdrHalError> {
    let kept = len.min(keep.len());
    read_until(link, &mut keep[..kept], deadline)?;
    let mut rest = len - kept;
    let mut scratch = [0_u8; 1024];
    while rest > 0 {
        let take = rest.min(scratch.len());
        read_until(link, &mut scratch[..take], deadline)?;
        rest -= take;
    }
    Ok(kept)
}

/// `HELLO`, then messages until `DEVICE_INFO` and `CLIENT_SYNC` are both in.
fn handshake(link: &mut Link, timeout: Duration) -> Result<Handshake, SdrHalError> {
    let deadline = Instant::now() + timeout;
    link.send(&hello())?;
    let mut info = None;
    let mut sync_body = None;
    for _ in 0..HANDSHAKE_MESSAGES {
        let mut bytes = [0_u8; HEADER_BYTES];
        read_until(link, &mut bytes, deadline)?;
        let header = Header::parse(&bytes).map_err(protocol::HeaderFault::error)?;
        let last_sequence = header.sequence;
        let len = usize::try_from(header.body).map_err(|_| SdrHalError::ProtocolError)?;
        let mut body = [0_u8; protocol::DEVICE_INFO_BYTES];
        let kept = read_body(link, len, &mut body, deadline)?;
        match header.kind {
            MSG_DEVICE_INFO => {
                info = Some(DeviceInfo::parse(&body[..kept]).map_err(protocol::InfoFault::error)?);
            }
            MSG_CLIENT_SYNC => sync_body = Some((body, kept)),
            _ => {}
        }
        if let (Some(info), Some((body, kept))) = (info, sync_body) {
            let sync = ClientSync::parse(&body[..kept], &info).ok_or(SdrHalError::ProtocolError)?;
            return Ok(Handshake {
                info,
                sync,
                last_sequence,
            });
        }
    }
    Err(SdrHalError::ProtocolError)
}

/// The IQ format of the connection: the server's forced one, else the option (`cs16` unless the
/// source asks for `cu8`).
fn iq_format(info: &DeviceInfo, endpoint: &RemoteEndpoint) -> Result<IqFormat, SdrHalError> {
    match info.forced_format {
        Some(IqFormat::Int24 | IqFormat::Dint4) => Err(SdrHalError::Unsupported {
            operation: Operation::Connect,
            feature: "iq_format",
        }),
        Some(forced) => Ok(forced),
        None => Ok(match endpoint.option(FORMAT_OPTION) {
            Some(SettingValue::Choice(choice)) if choice == "cu8" => IqFormat::Uint8,
            _ => IqFormat::Int16,
        }),
    }
}

/// The decimation a new connection asks for: the smallest the server allows (its full rate).
fn initial_decimation(info: &DeviceInfo) -> u32 {
    info.min_decimation
}

/// Connect of a configured `SpyServer` source.
fn connect_remote(endpoint: &RemoteEndpoint) -> Result<Box<dyn Device>, SdrHalError> {
    let guard = OpenGuard::take(&endpoint.source_id)?;
    let mut link = net::connect(&Endpoint::from_remote(endpoint), &Resolver::SYSTEM)?;
    let handshake = handshake(&mut link, endpoint.connect_timeout)?;
    let format = iq_format(&handshake.info, endpoint)?;
    let decimation = initial_decimation(&handshake.info);
    link.send(&set_setting(SETTING_STREAMING_MODE, STREAM_MODE_IQ_ONLY))?;
    link.send(&set_setting(SETTING_IQ_FORMAT, format.code()))?;
    link.send(&set_setting(SETTING_IQ_DECIMATION, decimation))?;
    match format {
        IqFormat::Uint8 => open::<Cu8>(endpoint, link, handshake, format, decimation, guard),
        IqFormat::Float => open::<Cf32>(endpoint, link, handshake, format, decimation, guard),
        _ => open::<Cs16>(endpoint, link, handshake, format, decimation, guard),
    }
}

fn open<T: WireSample>(
    endpoint: &RemoteEndpoint,
    link: Link,
    handshake: Handshake,
    format: IqFormat,
    decimation: u32,
    guard: OpenGuard,
) -> Result<Box<dyn Device>, SdrHalError> {
    debug_assert!(matches!(
        (T::FORMAT, format),
        (SampleFormat::Cu8, IqFormat::Uint8)
            | (SampleFormat::Cs16, IqFormat::Int16)
            | (SampleFormat::Cf32, IqFormat::Float)
    ));
    let info = handshake.info;
    let control = Arc::new(Control::new(handshake.sync, decimation));
    let slot = StreamSlot::<T>::new(RING_BLOCKS, BLOCK_SAMPLES);
    let iq_kind = format.message().ok_or(SdrHalError::ProtocolError)?;
    let sink = SpySink::new(
        slot.sink(),
        Arc::clone(&control),
        info,
        iq_kind,
        Some(handshake.last_sequence),
        PING_INTERVAL,
    );
    let connection = link.start(sink, CHUNK_BYTES)?;
    let device = SpyDevice::open(
        descriptor(endpoint, &info),
        info,
        control,
        connection,
        slot,
        endpoint.inactivity_timeout,
        guard,
    );
    Ok(Box::new(device))
}
