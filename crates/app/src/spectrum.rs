// SPDX-License-Identifier: GPL-3.0-or-later

//! The spectrum service at the composition root (task 048): the service of `swr-dsp` knows no
//! device, so this module gives it a source (a `spectrum` subscription to a connected device of
//! the connection manager, starting its stream when it is not running) and stops its taps at
//! shutdown, before the devices are released.

use std::sync::Arc;

use swr_core::{Service, ServiceError, ShutdownSignal, ThreadManager};
use swr_device::{ConnectionError, ConnectionManager, ConsumerClass, DeviceId, SubscriberSpec};
use swr_dsp::fft::FftLimits;
use swr_dsp::spectrum::{Spectrum, SpectrumSource};

/// Blocks the tap may have waiting. Small on purpose: the spectrum is a secondary visual and
/// every queued block holds a block of the device's pool; the oldest is dropped (and counted)
/// when the tap falls behind.
pub const TAP_QUEUE_BLOCKS: usize = 4;

/// The source of a tap: a `spectrum` subscription to the device, with its stream started when it
/// is not running (as the IQ recorder does). The device must be connected: connecting is the
/// operator's act (a reception pipeline, or the device control of task 159).
fn source(connections: ConnectionManager) -> SpectrumSource {
    Arc::new(move |device: &str| {
        let id = DeviceId::parse(device)
            .ok_or_else(|| Box::new(swr_core::Error::from(ConnectionError::NotListed)))?;
        let receiver = connections
            .subscribe(
                &id,
                &SubscriberSpec::new("spectrum", ConsumerClass::Spectrum, TAP_QUEUE_BLOCKS),
            )
            .map_err(|e| Box::new(swr_core::Error::from(e)))?;
        match connections.start_stream(&id) {
            Ok(()) | Err(ConnectionError::StreamBusy) => Ok(receiver),
            Err(error) => Err(Box::new(swr_core::Error::from(error))),
        }
    })
}

/// The spectrum service of the application, bounded by the FFT limits of the profile; its tap
/// threads are created by `threads`.
pub fn spectrum(
    connections: &ConnectionManager,
    limits: FftLimits,
    threads: ThreadManager,
) -> Spectrum {
    Spectrum::new(source(connections.clone()), limits, threads)
}

/// Stops the taps at shutdown (they release their subscriptions), before the devices go.
pub struct SpectrumService {
    spectrum: Spectrum,
}

impl SpectrumService {
    /// A service stopping the taps of `spectrum`.
    #[must_use]
    pub fn new(spectrum: Spectrum) -> Self {
        Self { spectrum }
    }
}

impl Service for SpectrumService {
    fn name(&self) -> &'static str {
        "spectrum"
    }

    fn start(&mut self, _shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        Ok(())
    }

    fn stop(&mut self) {
        self.spectrum.stop_all();
    }
}
