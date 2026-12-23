// SPDX-License-Identifier: GPL-3.0-or-later

//! Mock of the library seam: scripted module replies, a call log, failure injection, unplugging,
//! and a stream that gives what the test queued (`feed`) or samples by itself (`auto`).

use std::collections::{BTreeMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::contract::SampleBuffer;

use super::capabilities::Answers;
use super::library::{
    Args, LibCode, LibError, LibResult, RawRange, ReadOutcome, SettingInfo, SoapyLibrary,
    SoapyStream, SoapyUnit, WireFormat,
};

/// One reply of `readStream`.
#[derive(Clone, Debug)]
pub(crate) enum Feed {
    /// Samples whose components are these values (I and Q alike), `true` with `END_ABRUPT`.
    Samples(Vec<i16>, bool),
    Overflow,
    Corruption,
    Fail(LibCode),
    Panic,
}

/// State of the one unit of the mock.
#[derive(Default)]
struct State {
    listed: Vec<Args>,
    answers: Option<Answers>,
    channels: usize,
    present: bool,
    open: usize,
    streams: usize,
    active: bool,
    values: BTreeMap<String, f64>,
    /// Getters that answer this instead of what was set.
    fixed: BTreeMap<&'static str, f64>,
    calls: Vec<String>,
    failures: BTreeMap<&'static str, LibCode>,
    feed: VecDeque<Feed>,
    /// Samples per read and interval of a stream that produces by itself.
    auto: Option<(usize, Duration)>,
    mtu: Option<usize>,
}

/// The mock library. Cloning shares it.
#[derive(Clone, Default)]
pub(crate) struct MockLibrary {
    state: Arc<(Mutex<State>, Condvar)>,
}

impl MockLibrary {
    /// A library whose enumeration gives one unit with these arguments and replies.
    pub(crate) fn with(args: &[(&str, &str)], answers: Answers) -> Self {
        let library = Self::default();
        {
            let mut state = library.state();
            state.listed = vec![args_of(args)];
            state.answers = Some(answers);
            state.channels = 1;
            state.present = true;
            state.mtu = Some(4_096);
        }
        library
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn list(&self, listed: Vec<Args>) {
        self.state().listed = listed;
    }

    pub(crate) fn set_channels(&self, channels: usize) {
        self.state().channels = channels;
    }

    pub(crate) fn set_mtu(&self, mtu: Option<usize>) {
        self.state().mtu = mtu;
    }

    pub(crate) fn set_auto(&self, auto: Option<(usize, Duration)>) {
        self.state().auto = auto;
    }

    /// Unplugs the unit: no longer listed, and every call fails.
    pub(crate) fn unplug(&self) {
        let mut state = self.state();
        state.present = false;
        state.listed.clear();
        self.state.1.notify_all();
    }

    /// The next call of `call` fails with `code`.
    pub(crate) fn fail_next(&self, call: &'static str, code: LibCode) {
        self.state().failures.insert(call, code);
    }

    /// The getter answers `value` from now on.
    pub(crate) fn fix(&self, getter: &'static str, value: f64) {
        self.state().fixed.insert(getter, value);
    }

    /// Queues one reply of `readStream`.
    pub(crate) fn feed(&self, feed: Feed) {
        self.state().feed.push_back(feed);
        self.state.1.notify_all();
    }

    /// The library calls that change the unit, in order (`name(arguments)`).
    pub(crate) fn calls(&self) -> Vec<String> {
        self.state().calls.clone()
    }

    pub(crate) fn clear_calls(&self) {
        self.state().calls.clear();
    }

    /// Units and streams open now.
    pub(crate) fn held(&self) -> (usize, usize) {
        let state = self.state();
        (state.open, state.streams)
    }

    fn write(&self, name: &'static str, argument: &str) -> LibResult<()> {
        let mut state = self.state();
        state.calls.push(format!("{name}({argument})"));
        if let Some(code) = state.failures.remove(name) {
            return Err(LibError::new(name, code, "scripted"));
        }
        if state.present {
            Ok(())
        } else {
            Err(LibError::new(name, LibCode::CallFailed, "unit is gone"))
        }
    }

    fn set(&self, name: &'static str, key: &str, value: f64) -> LibResult<()> {
        let argument = if key == name {
            value.to_string()
        } else {
            format!("{key}={value}")
        };
        self.write(name, &argument)?;
        self.state().values.insert(key.to_owned(), value);
        Ok(())
    }

    fn get(&self, name: &'static str, key: &str) -> LibResult<f64> {
        let mut state = self.state();
        if let Some(code) = state.failures.remove(name) {
            return Err(LibError::new(name, code, "scripted"));
        }
        let fixed = state.fixed.get(name).copied();
        Ok(fixed.unwrap_or_else(|| state.values.get(key).copied().unwrap_or(0.0)))
    }

    fn answer<T>(&self, name: &'static str, f: impl FnOnce(&Answers) -> T) -> LibResult<T> {
        let mut state = self.state();
        if let Some(code) = state.failures.remove(name) {
            return Err(LibError::new(name, code, "scripted"));
        }
        state
            .answers
            .as_ref()
            .map(f)
            .ok_or_else(|| LibError::new(name, LibCode::CallFailed, "no answers"))
    }
}

pub(crate) fn args_of(pairs: &[(&str, &str)]) -> Args {
    pairs
        .iter()
        .map(|&(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

impl SoapyLibrary for MockLibrary {
    type Unit = MockUnit;

    fn enumerate(&self) -> LibResult<Vec<Args>> {
        let mut state = self.state();
        if let Some(code) = state.failures.remove("enumerate") {
            return Err(LibError::new("enumerate", code, "scripted"));
        }
        Ok(state.listed.clone())
    }

    fn open(&self, args: &Args) -> LibResult<MockUnit> {
        self.write("make", args.get("serial").map_or("", String::as_str))?;
        self.state().open += 1;
        Ok(MockUnit(self.clone()))
    }
}

/// An open mock unit.
pub(crate) struct MockUnit(MockLibrary);

impl SoapyUnit for MockUnit {
    fn receive_channels(&self) -> LibResult<usize> {
        Ok(self.0.state().channels)
    }
    fn stream_formats(&self) -> LibResult<Vec<String>> {
        self.0.answer("getStreamFormats", |a| a.formats.clone())
    }
    fn frequency_ranges(&self) -> LibResult<Vec<RawRange>> {
        self.0
            .answer("getFrequencyRange", |a| a.frequencies.clone())
    }
    fn sample_rate_ranges(&self) -> LibResult<Vec<RawRange>> {
        self.0
            .answer("getSampleRateRange", |a| a.sample_rates.clone())
    }
    fn bandwidth_ranges(&self) -> LibResult<Vec<RawRange>> {
        self.0.answer("getBandwidthRange", |a| a.bandwidths.clone())
    }
    fn gain_elements(&self) -> LibResult<Vec<(String, RawRange)>> {
        self.0.answer("listGains", |a| a.gain_elements.clone())
    }
    fn gain_range(&self) -> LibResult<RawRange> {
        self.0.answer("getGainRange", |a| a.gain)
    }
    fn has_gain_mode(&self) -> LibResult<bool> {
        self.0.answer("hasGainMode", |a| a.gain_mode)
    }
    fn settings(&self) -> LibResult<Vec<SettingInfo>> {
        self.0.answer("getSettingInfo", |a| a.settings.clone())
    }

    fn set_frequency(&mut self, hz: f64) -> LibResult<()> {
        self.0.set("setFrequency", "setFrequency", hz)
    }
    fn frequency(&self) -> LibResult<f64> {
        self.0.get("getFrequency", "setFrequency")
    }
    fn set_sample_rate(&mut self, rate: f64) -> LibResult<()> {
        self.0.set("setSampleRate", "setSampleRate", rate)
    }
    fn sample_rate(&self) -> LibResult<f64> {
        self.0.get("getSampleRate", "setSampleRate")
    }
    fn set_bandwidth(&mut self, hz: f64) -> LibResult<()> {
        self.0.set("setBandwidth", "setBandwidth", hz)
    }
    fn bandwidth(&self) -> LibResult<f64> {
        self.0.get("getBandwidth", "setBandwidth")
    }
    fn set_gain(&mut self, db: f64) -> LibResult<()> {
        self.0.set("setGain", "setGain", db)
    }
    fn gain(&self) -> LibResult<f64> {
        self.0.get("getGain", "setGain")
    }
    fn set_gain_element(&mut self, name: &str, db: f64) -> LibResult<()> {
        self.0.set("setGainElement", name, db)
    }
    fn gain_element(&self, name: &str) -> LibResult<f64> {
        self.0.get("getGainElement", name)
    }
    fn set_gain_mode(&mut self, automatic: bool) -> LibResult<()> {
        self.0.write("setGainMode", &automatic.to_string())
    }
    fn write_bool_setting(&mut self, setting: &SettingInfo, value: bool) -> LibResult<()> {
        self.0
            .write("writeSetting", &format!("{}={value}", setting.key))
    }

    fn setup_stream(&mut self, format: WireFormat) -> LibResult<Box<dyn SoapyStream>> {
        self.0.write("setupStream", format.name())?;
        self.0.state().streams += 1;
        Ok(Box::new(MockStream {
            library: self.0.clone(),
            format,
            next: 0,
        }))
    }
}

impl Drop for MockUnit {
    fn drop(&mut self) {
        let mut state = self.0.state();
        assert_eq!(state.streams, 0, "a unit is closed after its streams");
        state.open -= 1;
    }
}

struct MockStream {
    library: MockLibrary,
    format: WireFormat,
    /// Next value of the ramp a stream produces by itself.
    next: i16,
}

/// Writes one sample per value; returns how many fitted.
fn write_values(format: WireFormat, buffer: SampleBuffer<'_>, values: &[i16]) -> usize {
    match buffer {
        SampleBuffer::Cf32(out) => {
            assert_eq!(format, WireFormat::Cf32);
            for (out, &v) in out.iter_mut().zip(values) {
                (out.re, out.im) = (f32::from(v), f32::from(v));
            }
            out.len().min(values.len())
        }
        SampleBuffer::Cs16(out) => {
            assert_eq!(format, WireFormat::Cs16);
            for (out, &v) in out.iter_mut().zip(values) {
                (out.i, out.q) = (v, v);
            }
            out.len().min(values.len())
        }
        SampleBuffer::Cu8(out) => {
            assert!(matches!(format, WireFormat::Cu8 | WireFormat::Cs8));
            for (out, &v) in out.iter_mut().zip(values) {
                // The low byte: a signed byte keeps its two's complement form.
                let byte = v.to_le_bytes()[0];
                (out.i, out.q) = (byte, byte);
            }
            out.len().min(values.len())
        }
    }
}

impl SoapyStream for MockStream {
    fn mtu(&self) -> Option<usize> {
        self.library.state().mtu
    }

    fn activate(&mut self) -> LibResult<()> {
        self.library.write("activateStream", "")?;
        self.library.state().active = true;
        Ok(())
    }

    fn read(&mut self, buffer: SampleBuffer<'_>, timeout: Duration) -> LibResult<ReadOutcome> {
        let deadline = Instant::now() + timeout;
        let mut state = self.library.state();
        assert!(state.active, "a stream is read only while active");
        loop {
            if let Some(feed) = state.feed.pop_front() {
                drop(state);
                return match feed {
                    Feed::Samples(values, overflow_after) => {
                        let count = write_values(self.format, buffer, &values);
                        assert_eq!(count, values.len(), "a read fits one block");
                        Ok(ReadOutcome::Samples {
                            count,
                            overflow_after,
                        })
                    }
                    Feed::Overflow => Ok(ReadOutcome::Overflow),
                    Feed::Corruption => Ok(ReadOutcome::Corruption),
                    Feed::Fail(code) => Err(LibError::new("readStream", code, "scripted")),
                    Feed::Panic => panic!("scripted panic of the reading thread"),
                };
            }
            if !state.present {
                return Err(LibError::new("readStream", LibCode::StreamError, "gone"));
            }
            if let Some((samples, interval)) = state.auto {
                drop(state);
                std::thread::sleep(interval);
                let values: Vec<i16> = (0..samples)
                    .map(|_| {
                        self.next = self.next.wrapping_add(1);
                        self.next
                    })
                    .collect();
                return Ok(ReadOutcome::Samples {
                    count: write_values(self.format, buffer, &values),
                    overflow_after: false,
                });
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(ReadOutcome::Timeout);
            }
            state = self
                .library
                .state
                .1
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn deactivate(&mut self) -> LibResult<()> {
        self.library.state().active = false;
        self.library.write("deactivateStream", "")
    }
}

impl Drop for MockStream {
    fn drop(&mut self) {
        self.library.state().streams -= 1;
    }
}
