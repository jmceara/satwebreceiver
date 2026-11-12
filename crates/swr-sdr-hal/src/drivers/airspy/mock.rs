// SPDX-License-Identifier: GPL-3.0-or-later

//! Mock of the library seam: scripted unit replies, a call log, failure injection, unplugging,
//! and a stream that runs on its own thread like the library's, either fed by the test
//! (`deliver`) or automatically (`auto`).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use swr_core::{Cf32, Cs16};

use super::library::{
    AirspyLibrary, AirspyUnit, LibCode, LibError, LibResult, SampleType, StreamProbe, Transfer,
    TransferSamples, TransferSink,
};

/// Replies of one mock unit.
#[derive(Clone, Debug)]
pub(crate) struct UnitReplies {
    pub(crate) board_id: u8,
    pub(crate) board_name: String,
    pub(crate) firmware: String,
    pub(crate) rates: Result<Vec<u32>, LibCode>,
}

impl UnitReplies {
    /// An Airspy R2 with the NOS firmware and its two rates.
    pub(crate) fn airspy() -> Self {
        Self {
            board_id: 0,
            board_name: "AIRSPY".to_owned(),
            firmware: "AirSpy NOS v1.0.0-rc10-3-g7120e77 2018-04-28".to_owned(),
            rates: Ok(vec![10_000_000, 2_500_000]),
        }
    }

    /// An Airspy Mini with the latest published firmware (v1.0.0-rc10-6) and the two rates the
    /// firmware release notes give for the Mini (6 and 3 MS/s, rc7 to rc10).
    pub(crate) fn airspy_mini() -> Self {
        Self {
            board_id: 0,
            board_name: "AIRSPY".to_owned(),
            firmware: "AirSpy MINI v1.0.0-rc10-6-g4008185 2020-05-08".to_owned(),
            rates: Ok(vec![6_000_000, 3_000_000]),
        }
    }
}

/// Automatic stream: blocks of `samples` every `interval`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Auto {
    pub(crate) samples: usize,
    pub(crate) interval: Duration,
}

#[derive(Debug)]
#[allow(clippy::struct_excessive_bools)] // independent switches of a simulated unit
struct UnitState {
    replies: UnitReplies,
    present: bool,
    /// Open by another program: listed, but the library cannot claim it.
    busy_elsewhere: bool,
    /// With `busy_elsewhere`: the library leaves the unit out of the list too (Windows).
    unlisted_when_busy: bool,
    open: bool,
    auto: Option<Auto>,
}

/// Stream state of an open mock unit, shared with its stream thread and probes.
#[derive(Default)]
pub(crate) struct StreamFlags {
    streaming: AtomicBool,
    stop_requested: AtomicBool,
    /// Counter of the sample values produced by the automatic stream.
    produced: AtomicU64,
}

/// Sink, flags and sample type of a running stream.
type RunningStream = (Arc<dyn TransferSink>, Arc<StreamFlags>, SampleType);

#[derive(Default)]
struct State {
    units: BTreeMap<u64, UnitState>,
    calls: Vec<String>,
    failures: BTreeMap<&'static str, LibCode>,
    list_failure: Option<LibCode>,
    /// Sink and flags of the running stream of each open unit.
    streams: BTreeMap<u64, RunningStream>,
}

/// The mock library. Cloning shares it.
#[derive(Clone, Default)]
pub(crate) struct MockLibrary {
    state: Arc<Mutex<State>>,
}

impl MockLibrary {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Plugs in a unit.
    pub(crate) fn plug(&self, serial: u64, replies: UnitReplies) {
        self.state().units.insert(
            serial,
            UnitState {
                replies,
                present: true,
                busy_elsewhere: false,
                unlisted_when_busy: false,
                open: false,
                auto: None,
            },
        );
    }

    /// Unplugs a unit: a running stream ends on the library side, calls fail with a USB error.
    pub(crate) fn unplug(&self, serial: u64) {
        let mut state = self.state();
        if let Some(unit) = state.units.get_mut(&serial) {
            unit.present = false;
        }
        if let Some((_, flags, _)) = state.streams.get(&serial) {
            flags.streaming.store(false, Ordering::Release);
        }
    }

    pub(crate) fn set_busy_elsewhere(&self, serial: u64, busy: bool) {
        if let Some(unit) = self.state().units.get_mut(&serial) {
            unit.busy_elsewhere = busy;
        }
    }

    pub(crate) fn set_unlisted_when_busy(&self, serial: u64, unlisted: bool) {
        if let Some(unit) = self.state().units.get_mut(&serial) {
            unit.unlisted_when_busy = unlisted;
        }
    }

    pub(crate) fn set_auto(&self, serial: u64, auto: Option<Auto>) {
        if let Some(unit) = self.state().units.get_mut(&serial) {
            unit.auto = auto;
        }
    }

    /// The next call of `call` fails with `code`.
    pub(crate) fn fail_next(&self, call: &'static str, code: LibCode) {
        self.state().failures.insert(call, code);
    }

    pub(crate) fn fail_list(&self, code: Option<LibCode>) {
        self.state().list_failure = code;
    }

    /// The library calls made so far, in order (`name` or `name(argument)`).
    pub(crate) fn calls(&self) -> Vec<String> {
        self.state().calls.clone()
    }

    pub(crate) fn clear_calls(&self) {
        self.state().calls.clear();
    }

    pub(crate) fn is_open(&self, serial: u64) -> bool {
        self.state().units.get(&serial).is_some_and(|u| u.open)
    }

    pub(crate) fn is_streaming(&self, serial: u64) -> bool {
        self.state()
            .streams
            .get(&serial)
            .is_some_and(|(_, flags, _)| flags.streaming.load(Ordering::Acquire))
    }

    /// Hands one transfer to the running stream of a unit, as the library thread does. Returns
    /// the sink's answer, `None` when no stream runs.
    pub(crate) fn deliver(&self, serial: u64, values: &[i16], dropped: u64) -> Option<bool> {
        let (sink, flags, sample_type) = {
            let state = self.state();
            let (sink, flags, sample_type) = state.streams.get(&serial)?;
            (Arc::clone(sink), Arc::clone(flags), *sample_type)
        };
        if !flags.streaming.load(Ordering::Acquire) {
            return None;
        }
        let keep = deliver_values(sink.as_ref(), sample_type, values, dropped);
        if !keep {
            flags.streaming.store(false, Ordering::Release);
        }
        Some(keep)
    }

    /// Calls the sink's panic path, as the native callback does after catching a panic.
    pub(crate) fn panic_in_callback(&self, serial: u64) {
        let state = self.state();
        if let Some((sink, flags, _)) = state.streams.get(&serial) {
            sink.on_panic();
            flags.streaming.store(false, Ordering::Release);
        }
    }
}

/// Builds a transfer of the requested type from `values` (I = value, Q = -value) and hands it on.
fn deliver_values(
    sink: &dyn TransferSink,
    sample_type: SampleType,
    values: &[i16],
    dropped: u64,
) -> bool {
    match sample_type {
        SampleType::Int16Iq => {
            let samples: Vec<Cs16> = values
                .iter()
                .map(|&v| Cs16 {
                    i: v,
                    q: v.wrapping_neg(),
                })
                .collect();
            sink.on_transfer(&Transfer {
                samples: TransferSamples::Cs16(&samples),
                dropped_samples: dropped,
            })
        }
        SampleType::Float32Iq => {
            let samples: Vec<Cf32> = values
                .iter()
                .map(|&v| Cf32::new(f32::from(v), -f32::from(v)))
                .collect();
            sink.on_transfer(&Transfer {
                samples: TransferSamples::Cf32(&samples),
                dropped_samples: dropped,
            })
        }
    }
}

impl AirspyLibrary for MockLibrary {
    type Unit = MockUnit;

    fn list_serials(&self) -> LibResult<Vec<u64>> {
        let mut state = self.state();
        state.calls.push("airspy_list_devices".to_owned());
        if let Some(code) = state.list_failure {
            return Err(LibError::new("airspy_list_devices", code));
        }
        Ok(state
            .units
            .iter()
            .filter(|(_, u)| u.present && !(u.busy_elsewhere && u.unlisted_when_busy))
            .map(|(&serial, _)| serial)
            .collect())
    }

    fn open(&self, serial: u64) -> LibResult<MockUnit> {
        let mut state = self.state();
        state.calls.push(format!("airspy_open_sn({serial:X})"));
        if let Some(code) = state.failures.remove("airspy_open_sn") {
            return Err(LibError::new("airspy_open_sn", code));
        }
        let not_found = Err(LibError::new("airspy_open_sn", LibCode::NotFound));
        let Some(unit) = state.units.get_mut(&serial) else {
            return not_found;
        };
        if !unit.present || unit.busy_elsewhere || unit.open {
            return not_found;
        }
        unit.open = true;
        drop(state);
        Ok(MockUnit {
            library: self.clone(),
            serial,
            sample_type: SampleType::Float32Iq,
            flags: Arc::new(StreamFlags::default()),
            thread: None,
        })
    }
}

/// An open mock unit.
pub(crate) struct MockUnit {
    library: MockLibrary,
    serial: u64,
    sample_type: SampleType,
    flags: Arc<StreamFlags>,
    thread: Option<JoinHandle<()>>,
}

impl MockUnit {
    /// Logs the call and returns its scripted failure, or a USB error for an unplugged unit.
    fn call(&self, name: &'static str, argument: Option<String>) -> LibResult<()> {
        let mut state = self.library.state();
        state.calls.push(match argument {
            Some(argument) => format!("{name}({argument})"),
            None => name.to_owned(),
        });
        if let Some(code) = state.failures.remove(name) {
            return Err(LibError::new(name, code));
        }
        if !state.units.get(&self.serial).is_some_and(|u| u.present) {
            return Err(LibError::new(name, LibCode::Usb));
        }
        Ok(())
    }

    fn replies(&self) -> UnitReplies {
        self.library.state().units[&self.serial].replies.clone()
    }

    fn join_stream(&mut self) {
        self.flags.stop_requested.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.flags.streaming.store(false, Ordering::Release);
        self.library.state().streams.remove(&self.serial);
    }
}

impl AirspyUnit for MockUnit {
    fn board_id(&mut self) -> LibResult<u8> {
        self.call("airspy_board_id_read", None)?;
        Ok(self.replies().board_id)
    }

    fn board_name(&self, _board_id: u8) -> String {
        self.replies().board_name
    }

    fn firmware_version(&mut self) -> LibResult<String> {
        self.call("airspy_version_string_read", None)?;
        Ok(self.replies().firmware)
    }

    fn sample_rates(&mut self) -> LibResult<Vec<u32>> {
        self.call("airspy_get_samplerates", None)?;
        self.replies()
            .rates
            .map_err(|code| LibError::new("airspy_get_samplerates", code))
    }

    fn set_sample_rate(&mut self, rate: u32) -> LibResult<()> {
        self.call("airspy_set_samplerate", Some(rate.to_string()))
    }

    fn set_sample_type(&mut self, sample_type: SampleType) -> LibResult<()> {
        self.call("airspy_set_sample_type", Some(format!("{sample_type:?}")))?;
        self.sample_type = sample_type;
        Ok(())
    }

    fn set_frequency(&mut self, hz: u32) -> LibResult<()> {
        self.call("airspy_set_freq", Some(hz.to_string()))
    }

    fn set_lna_gain(&mut self, value: u8) -> LibResult<()> {
        self.call("airspy_set_lna_gain", Some(value.to_string()))
    }

    fn set_mixer_gain(&mut self, value: u8) -> LibResult<()> {
        self.call("airspy_set_mixer_gain", Some(value.to_string()))
    }

    fn set_vga_gain(&mut self, value: u8) -> LibResult<()> {
        self.call("airspy_set_vga_gain", Some(value.to_string()))
    }

    fn set_lna_agc(&mut self, enabled: bool) -> LibResult<()> {
        self.call("airspy_set_lna_agc", Some(u8::from(enabled).to_string()))
    }

    fn set_mixer_agc(&mut self, enabled: bool) -> LibResult<()> {
        self.call("airspy_set_mixer_agc", Some(u8::from(enabled).to_string()))
    }

    fn set_linearity_gain(&mut self, value: u8) -> LibResult<()> {
        self.call("airspy_set_linearity_gain", Some(value.to_string()))
    }

    fn set_sensitivity_gain(&mut self, value: u8) -> LibResult<()> {
        self.call("airspy_set_sensitivity_gain", Some(value.to_string()))
    }

    fn set_rf_bias(&mut self, enabled: bool) -> LibResult<()> {
        self.call("airspy_set_rf_bias", Some(u8::from(enabled).to_string()))
    }

    fn set_packing(&mut self, enabled: bool) -> LibResult<()> {
        self.call("airspy_set_packing", Some(u8::from(enabled).to_string()))?;
        if self.flags.streaming.load(Ordering::Acquire) {
            return Err(LibError::new("airspy_set_packing", LibCode::Busy));
        }
        Ok(())
    }

    fn start_rx(&mut self, sink: Arc<dyn TransferSink>) -> LibResult<()> {
        self.call("airspy_start_rx", None)?;
        // A previous stream that ended on its own is cleaned up first, as the library does.
        self.join_stream();
        // The flags are reset, not replaced: the probe taken before the start reads them.
        self.flags.stop_requested.store(false, Ordering::Release);
        self.flags.streaming.store(true, Ordering::Release);
        let auto = {
            let mut state = self.library.state();
            state.streams.insert(
                self.serial,
                (Arc::clone(&sink), Arc::clone(&self.flags), self.sample_type),
            );
            state.units[&self.serial].auto
        };
        if let Some(auto) = auto {
            let flags = Arc::clone(&self.flags);
            let sample_type = self.sample_type;
            self.thread = Some(thread::spawn(move || {
                let mut values = vec![0i16; auto.samples];
                while flags.streaming.load(Ordering::Acquire)
                    && !flags.stop_requested.load(Ordering::Acquire)
                {
                    let start = flags
                        .produced
                        .fetch_add(auto.samples as u64, Ordering::Relaxed);
                    for (k, v) in values.iter_mut().enumerate() {
                        #[allow(clippy::cast_possible_truncation)] // a wrapping ramp
                        let value = (start + k as u64) as i16;
                        *v = value;
                    }
                    if !deliver_values(sink.as_ref(), sample_type, &values, 0) {
                        flags.streaming.store(false, Ordering::Release);
                        break;
                    }
                    thread::sleep(auto.interval);
                }
            }));
        }
        Ok(())
    }

    fn stop_rx(&mut self) -> LibResult<()> {
        let result = self.call("airspy_stop_rx", None);
        self.join_stream();
        result
    }

    fn is_streaming(&self) -> bool {
        self.flags.streaming.load(Ordering::Acquire)
            && !self.flags.stop_requested.load(Ordering::Acquire)
    }

    fn probe(&self) -> Box<dyn StreamProbe> {
        Box::new(MockProbe(Arc::clone(&self.flags)))
    }
}

impl Drop for MockUnit {
    fn drop(&mut self) {
        self.join_stream();
        let mut state = self.library.state();
        state.calls.push("airspy_close".to_owned());
        if let Some(unit) = state.units.get_mut(&self.serial) {
            unit.open = false;
        }
    }
}

struct MockProbe(Arc<StreamFlags>);

impl StreamProbe for MockProbe {
    fn is_streaming(&self) -> bool {
        self.0.streaming.load(Ordering::Acquire) && !self.0.stop_requested.load(Ordering::Acquire)
    }
}
