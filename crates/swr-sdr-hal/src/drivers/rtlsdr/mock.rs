// SPDX-License-Identifier: GPL-3.0-or-later

//! Mock of the library seam: scripted unit replies, a call log, failure injection, unplugging
//! (which shifts the indices, as the library's do), units held by another program, and a stream
//! thread like the native unit's, fed by the test (`deliver`) or automatically (`auto`).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use swr_core::Cu8;

use super::library::{
    DirectSampling, LibCode, LibError, LibResult, RtlLibrary, RtlUnit, StreamProbe, TransferSink,
    Tuner, UsbStrings,
};

/// The R820T gain table the library reports (tenths of a decibel).
pub(crate) const R820T_GAINS: [i32; 29] = [
    0, 9, 14, 27, 37, 77, 87, 125, 144, 157, 166, 197, 207, 229, 254, 280, 297, 328, 338, 364, 372,
    386, 402, 421, 434, 439, 445, 480, 496,
];

/// Replies of one mock unit.
#[derive(Clone, Debug)]
pub(crate) struct UnitReplies {
    pub(crate) strings: UsbStrings,
    pub(crate) tuner: Tuner,
    pub(crate) gains: Result<Vec<i32>, LibCode>,
    /// EEPROM configuration byte; the default has the IR endpoint flag set (Bias-T not forced).
    pub(crate) eeprom_config: Result<u8, LibCode>,
}

impl UnitReplies {
    /// An RTL2832U board with an R820T tuner, as an RTL-SDR Blog V3 reports itself.
    pub(crate) fn r820t(serial: &str) -> Self {
        Self {
            strings: UsbStrings {
                manufacturer: "Realtek".into(),
                product: "RTL2838UHIDIR".into(),
                serial: serial.into(),
            },
            tuner: Tuner::R820t,
            gains: Ok(R820T_GAINS.to_vec()),
            eeprom_config: Ok(0xA5 | 0x02),
        }
    }

    /// A board with an E4000 tuner.
    pub(crate) fn e4000(serial: &str) -> Self {
        Self {
            tuner: Tuner::E4000,
            gains: Ok(vec![-10, 15, 40, 65, 90, 115, 140]),
            ..Self::r820t(serial)
        }
    }

    /// A board whose tuner the library does not know.
    pub(crate) fn no_tuner(serial: &str) -> Self {
        Self {
            tuner: Tuner::Unknown,
            gains: Ok(vec![0]),
            ..Self::r820t(serial)
        }
    }
}

/// Automatic stream: buffers of `samples` every `interval`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Auto {
    pub(crate) samples: usize,
    pub(crate) interval: Duration,
}

/// How a unit held by another program fails at open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Held {
    No,
    /// Linux: the interface is claimed (`LIBUSB_ERROR_BUSY`); the strings stay readable.
    Busy,
    /// Windows: the unit cannot be opened at all (`LIBUSB_ERROR_ACCESS`), strings included.
    Access,
}

#[derive(Debug)]
struct UnitState {
    replies: UnitReplies,
    present: bool,
    held: Held,
    open: bool,
    auto: Option<Auto>,
}

/// Stream state of an open mock unit, shared with its stream thread and probes.
#[derive(Default)]
pub(crate) struct StreamFlags {
    streaming: AtomicBool,
    stop_requested: AtomicBool,
    counter: AtomicU8,
}

/// Sink and flags of the running stream of an open unit.
type RunningStream = (Arc<dyn TransferSink>, Arc<StreamFlags>);

#[derive(Default)]
struct State {
    /// Units by their mock identity, in plug order; a unit's index is its position among the
    /// present ones.
    units: Vec<(u32, UnitState)>,
    calls: Vec<String>,
    failures: BTreeMap<&'static str, LibCode>,
    streams: BTreeMap<u32, RunningStream>,
    /// Windows: the strings of a unit open in this process cannot be read (`LIBUSB_ERROR_ACCESS`).
    open_strings_unreadable: bool,
}

impl State {
    fn present(&self) -> Vec<u32> {
        self.units
            .iter()
            .filter(|(_, u)| u.present)
            .map(|(id, _)| *id)
            .collect()
    }

    fn unit(&mut self, id: u32) -> Option<&mut UnitState> {
        self.units
            .iter_mut()
            .find(|(unit, _)| *unit == id)
            .map(|(_, u)| u)
    }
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

    /// Plugs in a unit with a test identity `id`; it takes the next index.
    pub(crate) fn plug(&self, id: u32, replies: UnitReplies) {
        self.state().units.push((
            id,
            UnitState {
                replies,
                present: true,
                held: Held::No,
                open: false,
                auto: None,
            },
        ));
    }

    /// Unplugs a unit: the units after it move down one index; a running read loop ends on its own
    /// and further calls fail.
    pub(crate) fn unplug(&self, id: u32) {
        let mut state = self.state();
        if let Some(unit) = state.unit(id) {
            unit.present = false;
        }
        if let Some((_, flags)) = state.streams.get(&id) {
            flags.streaming.store(false, Ordering::Release);
        }
    }

    /// Makes the strings of a unit open in this process unreadable, as on Windows.
    pub(crate) fn windows_strings(&self) {
        self.state().open_strings_unreadable = true;
    }

    pub(crate) fn hold(&self, id: u32, held: Held) {
        if let Some(unit) = self.state().unit(id) {
            unit.held = held;
        }
    }

    pub(crate) fn set_auto(&self, id: u32, auto: Option<Auto>) {
        if let Some(unit) = self.state().unit(id) {
            unit.auto = auto;
        }
    }

    /// The next call of `call` fails with `code`.
    pub(crate) fn fail_next(&self, call: &'static str, code: LibCode) {
        self.state().failures.insert(call, code);
    }

    /// The library calls made so far, in order (`name` or `name(argument)`).
    pub(crate) fn calls(&self) -> Vec<String> {
        self.state().calls.clone()
    }

    pub(crate) fn clear_calls(&self) {
        self.state().calls.clear();
    }

    pub(crate) fn is_open(&self, id: u32) -> bool {
        self.state().unit(id).is_some_and(|u| u.open)
    }

    pub(crate) fn is_streaming(&self, id: u32) -> bool {
        self.state()
            .streams
            .get(&id)
            .is_some_and(|(_, flags)| flags.streaming.load(Ordering::Acquire))
    }

    /// Hands one buffer of `values` (I = value, Q = 255 - value) to the running stream of a unit,
    /// as the library's read loop does. Returns the sink's answer, `None` when no stream runs.
    pub(crate) fn deliver(&self, id: u32, values: &[u8]) -> Option<bool> {
        let (sink, flags) = {
            let state = self.state();
            let (sink, flags) = state.streams.get(&id)?;
            (Arc::clone(sink), Arc::clone(flags))
        };
        if !flags.streaming.load(Ordering::Acquire) {
            return None;
        }
        let samples: Vec<Cu8> = values
            .iter()
            .map(|&v| Cu8 {
                i: v,
                q: u8::MAX - v,
            })
            .collect();
        let keep = sink.on_transfer(&samples);
        if !keep {
            // The callback cancelled the read loop.
            flags.streaming.store(false, Ordering::Release);
        }
        Some(keep)
    }

    /// Calls the sink's fault path, as the native callback does after catching a panic.
    pub(crate) fn panic_in_callback(&self, id: u32) {
        let state = self.state();
        if let Some((sink, flags)) = state.streams.get(&id) {
            sink.on_panic();
            flags.streaming.store(false, Ordering::Release);
        }
    }

    fn log(&self, call: String) {
        self.state().calls.push(call);
    }
}

impl RtlLibrary for MockLibrary {
    type Unit = MockUnit;

    fn device_count(&self) -> u32 {
        self.log("rtlsdr_get_device_count".to_owned());
        u32::try_from(self.state().present().len()).unwrap_or(u32::MAX)
    }

    fn usb_strings(&self, index: u32) -> LibResult<UsbStrings> {
        let call = "rtlsdr_get_device_usb_strings";
        let mut state = self.state();
        state.calls.push(format!("{call}({index})"));
        if let Some(code) = state.failures.remove(call) {
            return Err(LibError::new(call, code));
        }
        let ids = state.present();
        let Some(&id) = usize::try_from(index).ok().and_then(|i| ids.get(i)) else {
            return Err(LibError::new(call, LibCode::Failed));
        };
        let unreadable_when_open = state.open_strings_unreadable;
        let unit = state.unit(id).ok_or(LibError::new(call, LibCode::Failed))?;
        if unit.held == Held::Access || (unit.open && unreadable_when_open) {
            return Err(LibError::new(call, LibCode::Access));
        }
        Ok(unit.replies.strings.clone())
    }

    fn open(&self, index: u32) -> LibResult<MockUnit> {
        let call = "rtlsdr_open";
        let mut state = self.state();
        state.calls.push(format!("{call}({index})"));
        if let Some(code) = state.failures.remove(call) {
            return Err(LibError::new(call, code));
        }
        let ids = state.present();
        let Some(&id) = usize::try_from(index).ok().and_then(|i| ids.get(i)) else {
            return Err(LibError::new(call, LibCode::Failed));
        };
        let unit = state.unit(id).ok_or(LibError::new(call, LibCode::Failed))?;
        match unit.held {
            Held::Busy => return Err(LibError::new(call, LibCode::Busy)),
            Held::Access => return Err(LibError::new(call, LibCode::Access)),
            Held::No => {}
        }
        if unit.open {
            return Err(LibError::new(call, LibCode::Busy));
        }
        unit.open = true;
        drop(state);
        Ok(MockUnit {
            library: self.clone(),
            id,
            flags: Arc::new(StreamFlags::default()),
            thread: None,
        })
    }
}

/// An open mock unit.
pub(crate) struct MockUnit {
    library: MockLibrary,
    id: u32,
    flags: Arc<StreamFlags>,
    thread: Option<JoinHandle<()>>,
}

impl MockUnit {
    /// Logs the call and returns its scripted failure, or `-1` for an unplugged unit.
    fn call(&self, name: &'static str, argument: Option<String>) -> LibResult<()> {
        let mut state = self.library.state();
        state.calls.push(match argument {
            Some(argument) => format!("{name}({argument})"),
            None => name.to_owned(),
        });
        if let Some(code) = state.failures.remove(name) {
            return Err(LibError::new(name, code));
        }
        if !state.unit(self.id).is_some_and(|u| u.present) {
            return Err(LibError::new(name, LibCode::Failed));
        }
        Ok(())
    }

    fn replies(&self) -> UnitReplies {
        self.library
            .state()
            .unit(self.id)
            .map_or_else(|| UnitReplies::r820t(""), |u| u.replies.clone())
    }

    fn join_stream(&mut self) {
        self.flags.stop_requested.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.flags.streaming.store(false, Ordering::Release);
        self.library.state().streams.remove(&self.id);
    }
}

impl RtlUnit for MockUnit {
    fn usb_strings(&mut self) -> LibResult<UsbStrings> {
        self.call("rtlsdr_get_usb_strings", None)?;
        Ok(self.replies().strings)
    }

    fn eeprom_byte(&mut self, offset: u8) -> LibResult<u8> {
        self.call("rtlsdr_read_eeprom", Some(offset.to_string()))?;
        self.replies()
            .eeprom_config
            .map_err(|code| LibError::new("rtlsdr_read_eeprom", code))
    }

    fn tuner(&mut self) -> Tuner {
        let _ = self.call("rtlsdr_get_tuner_type", None);
        self.replies().tuner
    }

    fn tuner_gains(&mut self) -> LibResult<Vec<i32>> {
        self.call("rtlsdr_get_tuner_gains", None)?;
        self.replies()
            .gains
            .map_err(|code| LibError::new("rtlsdr_get_tuner_gains", code))
    }

    fn set_sample_rate(&mut self, rate: u32) -> LibResult<()> {
        self.call("rtlsdr_set_sample_rate", Some(rate.to_string()))
    }

    fn sample_rate(&mut self) -> u32 {
        // The last rate written, as the library reports it; 900 001 S/s gives 900 001.019 S/s,
        // truncated (measured on the library, `docs/hardware/rtl-sdr.md`).
        let calls = self.library.calls();
        calls
            .iter()
            .rev()
            .find_map(|c| {
                c.strip_prefix("rtlsdr_set_sample_rate(")
                    .and_then(|r| r.strip_suffix(')'))
                    .and_then(|r| r.parse().ok())
            })
            .unwrap_or(0)
    }

    fn set_center_freq(&mut self, hz: u32) -> LibResult<()> {
        self.call("rtlsdr_set_center_freq", Some(hz.to_string()))
    }

    fn set_freq_correction(&mut self, ppm: i32) -> LibResult<()> {
        self.call("rtlsdr_set_freq_correction", Some(ppm.to_string()))
    }

    fn set_tuner_bandwidth(&mut self, hz: u32) -> LibResult<()> {
        self.call("rtlsdr_set_tuner_bandwidth", Some(hz.to_string()))
    }

    fn set_tuner_gain_mode(&mut self, manual: bool) -> LibResult<()> {
        self.call(
            "rtlsdr_set_tuner_gain_mode",
            Some(u8::from(manual).to_string()),
        )
    }

    fn set_tuner_gain(&mut self, tenths_db: i32) -> LibResult<()> {
        self.call("rtlsdr_set_tuner_gain", Some(tenths_db.to_string()))
    }

    fn set_rtl_agc(&mut self, enabled: bool) -> LibResult<()> {
        self.call("rtlsdr_set_agc_mode", Some(u8::from(enabled).to_string()))
    }

    fn set_bias_tee(&mut self, enabled: bool) -> LibResult<()> {
        self.call("rtlsdr_set_bias_tee", Some(u8::from(enabled).to_string()))
    }

    fn set_direct_sampling(&mut self, mode: DirectSampling) -> LibResult<()> {
        let value = match mode {
            DirectSampling::Off => 0,
            DirectSampling::IBranch => 1,
            DirectSampling::QBranch => 2,
        };
        self.call("rtlsdr_set_direct_sampling", Some(value.to_string()))
    }

    fn set_offset_tuning(&mut self, enabled: bool) -> LibResult<()> {
        self.call(
            "rtlsdr_set_offset_tuning",
            Some(u8::from(enabled).to_string()),
        )
    }

    fn set_test_mode(&mut self, enabled: bool) -> LibResult<()> {
        self.call("rtlsdr_set_testmode", Some(u8::from(enabled).to_string()))
    }

    fn reset_buffer(&mut self) -> LibResult<()> {
        self.call("rtlsdr_reset_buffer", None)
    }

    fn start_rx(&mut self, sink: Arc<dyn TransferSink>) -> LibResult<()> {
        self.call("rtlsdr_read_async", None)?;
        // A previous read loop that ended on its own is joined first, as the native unit does.
        self.join_stream();
        self.flags.stop_requested.store(false, Ordering::Release);
        self.flags.streaming.store(true, Ordering::Release);
        let auto = {
            let mut state = self.library.state();
            state
                .streams
                .insert(self.id, (Arc::clone(&sink), Arc::clone(&self.flags)));
            state.unit(self.id).and_then(|u| u.auto)
        };
        if let Some(auto) = auto {
            let flags = Arc::clone(&self.flags);
            self.thread = Some(thread::spawn(move || {
                let mut samples = vec![Cu8::default(); auto.samples];
                while flags.streaming.load(Ordering::Acquire)
                    && !flags.stop_requested.load(Ordering::Acquire)
                {
                    for sample in &mut samples {
                        // The RTL2832 test mode counter: one byte per component.
                        let i = flags.counter.fetch_add(1, Ordering::Relaxed);
                        let q = flags.counter.fetch_add(1, Ordering::Relaxed);
                        *sample = Cu8 { i, q };
                    }
                    if !sink.on_transfer(&samples) {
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
        let result = self.call("rtlsdr_cancel_async", None);
        self.join_stream();
        // Cancelling a loop that ended is no failure for the driver.
        match result {
            Err(error) if error.code == LibCode::Failed => Ok(()),
            other => other,
        }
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
        state.calls.push("rtlsdr_close".to_owned());
        if let Some(unit) = state.unit(self.id) {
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
