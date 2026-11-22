// SPDX-License-Identifier: GPL-3.0-or-later

//! `rtl_tcp` client driver (task 281, ADR-034): an RTL-SDR dongle served by `rtl_tcp` on a local or
//! remote host, opened from the configured endpoint. Pure Rust over the network transport
//! (`drivers/net/`), compiled with the `driver-rtltcp` feature.
//!
//! - `protocol`: the greeting and the commands;
//! - `capabilities`: capabilities from the greeting, the source options and the library facts;
//! - `device`: the control operations as commands, the stream through the transport's ring.
//!
//! Connect: the transport connects within the connect timeout; the 12-byte greeting must follow
//! within the connect timeout too. No greeting (a server busy with another client: `rtl_tcp` accepts
//! a single client and leaves the next one in the listen backlog) is `sdr.device_busy`, retried by
//! the device manager; a greeting without `RTL0` is `sdr.protocol_error`, final. A source already
//! open in this process is `sdr.device_busy` at once.
//!
//! Rules: `docs/modules/swr-sdr-hal.md#rtl_tcp-driver`; protocol and sources:
//! `docs/hardware/rtl-tcp.md`.

mod capabilities;
mod device;
mod protocol;
#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

use swr_core::Cu8;

use crate::contract::{Device, DeviceDescriptor, DriverEntryPoint, RemoteEndpoint};
use crate::drivers::net::{self, Endpoint, NetLoss, Resolver, StreamSlot};
use crate::error::SdrHalError;
use crate::registry::DriverId;

use capabilities::ServerFacts;
use device::RtlTcpDevice;
use protocol::{GREETING_BYTES, Greeting};

/// Entry point handed to the registry: a remote driver.
pub(crate) const ENTRY_POINT: Option<DriverEntryPoint> =
    Some(DriverEntryPoint::new_remote(connect_remote));

/// Manufacturer shown for every server: the protocol, since the greeting names no maker.
pub(crate) const MANUFACTURER: &str = "rtl_tcp";

/// Blocks of the ring: 64 blocks of 32 768 samples hold 4 MiB, about 0.87 s at 2.4 MS/s (the
/// RTL-SDR driver's size).
pub(crate) const RING_BLOCKS: usize = 64;
/// Samples per block of the ring.
pub(crate) const BLOCK_SAMPLES: usize = 32_768;
/// Byte buffer of the reader thread: one block.
const CHUNK_BYTES: usize = BLOCK_SAMPLES * 2;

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

/// The descriptor of a connected server: the protocol as manufacturer, the greeting (tuner and
/// gain count, the server identity of ADR-034 decision 3) as model.
pub(crate) fn descriptor(endpoint: &RemoteEndpoint, greeting: Greeting) -> DeviceDescriptor {
    DeviceDescriptor {
        driver: DriverId::RtlTcp,
        manufacturer: MANUFACTURER.to_owned(),
        model: format!(
            "{}, {} gain values",
            greeting.tuner.name(),
            greeting.gain_count
        ),
        serial: None,
        path: endpoint.address(),
        simulated: false,
    }
}

/// Reads the greeting within `timeout`.
fn read_greeting(link: &mut net::Link, endpoint: &RemoteEndpoint) -> Result<Greeting, SdrHalError> {
    let mut bytes = [0_u8; GREETING_BYTES];
    match link.read_exact(&mut bytes, endpoint.connect_timeout) {
        Ok(()) => Greeting::parse(&bytes).ok_or(SdrHalError::ProtocolError),
        // Accepted but silent: the server serves another client.
        Err(NetLoss::Silent) => Err(SdrHalError::DeviceBusy),
        Err(loss) => Err(loss.error()),
    }
}

/// Connect of a configured `rtl_tcp` source.
fn connect_remote(endpoint: &RemoteEndpoint) -> Result<Box<dyn Device>, SdrHalError> {
    let guard = OpenGuard::take(&endpoint.source_id)?;
    let mut link = net::connect(&Endpoint::from_remote(endpoint), &Resolver::SYSTEM)?;
    let greeting = read_greeting(&mut link, endpoint)?;
    let slot = StreamSlot::<Cu8>::new(RING_BLOCKS, BLOCK_SAMPLES);
    let connection = link.start(slot.sink(), CHUNK_BYTES)?;
    let facts = ServerFacts::new(greeting, &endpoint.options);
    let device = RtlTcpDevice::open(
        descriptor(endpoint, greeting),
        facts,
        connection,
        slot,
        guard,
    )?;
    Ok(Box::new(device))
}
