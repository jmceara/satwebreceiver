// SPDX-License-Identifier: GPL-3.0-or-later

//! Native implementation of the library seam over the C API of SoapySDR. Compiled only with the
//! `driver-soapysdr` feature; the only place of this driver with `unsafe` code
//! (`docs/modules/swr-sdr-hal.md#ffi-isolation-rules`).
//!
//! Declarations written from the public headers `SoapySDR/Device.h`, `Types.h`, `Errors.h`,
//! `Constants.h` and `Version.h` (version 0.8.1, read on 2026-12-23), declaring only what the
//! driver calls. The C API catches every C++ exception and reports it through `lastStatus` and
//! `lastError`, which belong to the calling thread and are cleared by the next call.

#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_int, c_long, c_longlong, c_void};
use std::ptr::{self, NonNull};
use std::slice;
use std::sync::Arc;
use std::time::Duration;

use crate::contract::SampleBuffer;

use super::library::{
    Args, LibCode, LibError, LibResult, RawRange, ReadOutcome, SettingInfo, SoapyLibrary,
    SoapyStream, SoapyUnit, WireFormat,
};

/// `SoapySDRDevice`: opaque.
#[repr(C)]
struct RawDevice {
    _private: [u8; 0],
}

/// `SoapySDRStream`: opaque.
#[repr(C)]
struct RawStream {
    _private: [u8; 0],
}

/// `SoapySDRRange`.
#[repr(C)]
#[derive(Clone, Copy)]
struct CRange {
    minimum: f64,
    maximum: f64,
    step: f64,
}

/// `SoapySDRKwargs`.
#[repr(C)]
struct CKwargs {
    size: usize,
    keys: *mut *mut c_char,
    vals: *mut *mut c_char,
}

/// `SoapySDRArgInfo`.
#[repr(C)]
struct CArgInfo {
    key: *mut c_char,
    value: *mut c_char,
    name: *mut c_char,
    description: *mut c_char,
    units: *mut c_char,
    kind: c_int,
    range: CRange,
    num_options: usize,
    options: *mut *mut c_char,
    option_names: *mut *mut c_char,
}

/// `SOAPY_SDR_RX`.
const RX: c_int = 1;
/// The receive channel the driver uses.
const CHANNEL: usize = 0;
/// `SOAPY_SDR_ARG_INFO_BOOL`.
const ARG_BOOL: c_int = 0;
/// `SOAPY_SDR_END_ABRUPT`.
const END_ABRUPT: c_int = 1 << 3;
/// `SOAPY_SDR_ABI_VERSION` of the headers the declarations were written from.
const ABI_VERSION: &str = "0.8";
/// Most entries taken from one list and longest text taken from the library.
const MAX_ITEMS: usize = 1_024;
const MAX_TEXT: usize = 1_024;

#[link(name = "SoapySDR")]
// SAFETY: the declarations match the prototypes of the 0.8.1 headers (C calling convention on
// every platform; `long` is `c_long`, 32 bits on Windows).
unsafe extern "C" {
    fn SoapySDR_getABIVersion() -> *const c_char;
    fn SoapySDR_free(ptr: *mut c_void);
    fn SoapySDRStrings_clear(elems: *mut *mut *mut c_char, length: usize);
    fn SoapySDRKwargs_set(args: *mut CKwargs, key: *const c_char, val: *const c_char) -> c_int;
    fn SoapySDRKwargs_clear(args: *mut CKwargs);
    fn SoapySDRKwargsList_clear(args: *mut CKwargs, length: usize);
    fn SoapySDRArgInfoList_clear(info: *mut CArgInfo, length: usize);
    fn SoapySDRDevice_lastStatus() -> c_int;
    fn SoapySDRDevice_lastError() -> *const c_char;
    fn SoapySDRDevice_enumerate(args: *const CKwargs, length: *mut usize) -> *mut CKwargs;
    fn SoapySDRDevice_make(args: *const CKwargs) -> *mut RawDevice;
    fn SoapySDRDevice_unmake(device: *mut RawDevice) -> c_int;
    fn SoapySDRDevice_getNumChannels(device: *const RawDevice, direction: c_int) -> usize;
    fn SoapySDRDevice_getStreamFormats(
        device: *const RawDevice,
        direction: c_int,
        channel: usize,
        length: *mut usize,
    ) -> *mut *mut c_char;
    fn SoapySDRDevice_setupStream(
        device: *mut RawDevice,
        direction: c_int,
        format: *const c_char,
        channels: *const usize,
        num_chans: usize,
        args: *const CKwargs,
    ) -> *mut RawStream;
    fn SoapySDRDevice_closeStream(device: *mut RawDevice, stream: *mut RawStream) -> c_int;
    fn SoapySDRDevice_getStreamMTU(device: *const RawDevice, stream: *mut RawStream) -> usize;
    fn SoapySDRDevice_activateStream(
        device: *mut RawDevice,
        stream: *mut RawStream,
        flags: c_int,
        time_ns: c_longlong,
        num_elems: usize,
    ) -> c_int;
    fn SoapySDRDevice_deactivateStream(
        device: *mut RawDevice,
        stream: *mut RawStream,
        flags: c_int,
        time_ns: c_longlong,
    ) -> c_int;
    fn SoapySDRDevice_readStream(
        device: *mut RawDevice,
        stream: *mut RawStream,
        buffs: *const *mut c_void,
        num_elems: usize,
        flags: *mut c_int,
        time_ns: *mut c_longlong,
        timeout_us: c_long,
    ) -> c_int;
    fn SoapySDRDevice_listGains(
        device: *const RawDevice,
        direction: c_int,
        channel: usize,
        length: *mut usize,
    ) -> *mut *mut c_char;
    fn SoapySDRDevice_hasGainMode(
        device: *const RawDevice,
        direction: c_int,
        channel: usize,
    ) -> bool;
    fn SoapySDRDevice_setGainMode(
        device: *mut RawDevice,
        direction: c_int,
        channel: usize,
        automatic: bool,
    ) -> c_int;
    fn SoapySDRDevice_setGain(
        device: *mut RawDevice,
        direction: c_int,
        channel: usize,
        value: f64,
    ) -> c_int;
    fn SoapySDRDevice_setGainElement(
        device: *mut RawDevice,
        direction: c_int,
        channel: usize,
        name: *const c_char,
        value: f64,
    ) -> c_int;
    fn SoapySDRDevice_getGain(device: *const RawDevice, direction: c_int, channel: usize) -> f64;
    fn SoapySDRDevice_getGainElement(
        device: *const RawDevice,
        direction: c_int,
        channel: usize,
        name: *const c_char,
    ) -> f64;
    fn SoapySDRDevice_getGainRange(
        device: *const RawDevice,
        direction: c_int,
        channel: usize,
    ) -> CRange;
    fn SoapySDRDevice_getGainElementRange(
        device: *const RawDevice,
        direction: c_int,
        channel: usize,
        name: *const c_char,
    ) -> CRange;
    fn SoapySDRDevice_setFrequency(
        device: *mut RawDevice,
        direction: c_int,
        channel: usize,
        frequency: f64,
        args: *const CKwargs,
    ) -> c_int;
    fn SoapySDRDevice_getFrequency(
        device: *const RawDevice,
        direction: c_int,
        channel: usize,
    ) -> f64;
    fn SoapySDRDevice_getFrequencyRange(
        device: *const RawDevice,
        direction: c_int,
        channel: usize,
        length: *mut usize,
    ) -> *mut CRange;
    fn SoapySDRDevice_setSampleRate(
        device: *mut RawDevice,
        direction: c_int,
        channel: usize,
        rate: f64,
    ) -> c_int;
    fn SoapySDRDevice_getSampleRate(
        device: *const RawDevice,
        direction: c_int,
        channel: usize,
    ) -> f64;
    fn SoapySDRDevice_getSampleRateRange(
        device: *const RawDevice,
        direction: c_int,
        channel: usize,
        length: *mut usize,
    ) -> *mut CRange;
    fn SoapySDRDevice_setBandwidth(
        device: *mut RawDevice,
        direction: c_int,
        channel: usize,
        bw: f64,
    ) -> c_int;
    fn SoapySDRDevice_getBandwidth(
        device: *const RawDevice,
        direction: c_int,
        channel: usize,
    ) -> f64;
    fn SoapySDRDevice_getBandwidthRange(
        device: *const RawDevice,
        direction: c_int,
        channel: usize,
        length: *mut usize,
    ) -> *mut CRange;
    fn SoapySDRDevice_getSettingInfo(device: *const RawDevice, length: *mut usize)
    -> *mut CArgInfo;
    fn SoapySDRDevice_getChannelSettingInfo(
        device: *const RawDevice,
        direction: c_int,
        channel: usize,
        length: *mut usize,
    ) -> *mut CArgInfo;
    fn SoapySDRDevice_writeSetting(
        device: *mut RawDevice,
        key: *const c_char,
        value: *const c_char,
    ) -> c_int;
    fn SoapySDRDevice_writeChannelSetting(
        device: *mut RawDevice,
        direction: c_int,
        channel: usize,
        key: *const c_char,
        value: *const c_char,
    ) -> c_int;
}

/// Maps a code of `Errors.h`.
fn lib_code(code: c_int) -> LibCode {
    match code {
        -1 => LibCode::Timeout,
        -2 => LibCode::StreamError,
        -3 => LibCode::Corruption,
        -4 => LibCode::Overflow,
        -5 => LibCode::NotSupported,
        -6 => LibCode::TimeError,
        -7 => LibCode::Underflow,
        other => LibCode::Unknown(other),
    }
}

/// Copies a text of the library, bounded; empty for a null pointer.
///
/// # Safety
///
/// `text` is null or points to a NUL-terminated string valid during the call.
// SAFETY: the caller keeps the condition above.
unsafe fn text(text: *const c_char) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: not null; NUL-terminated and valid by the contract of this function.
    let text = unsafe { CStr::from_ptr(text) };
    text.to_string_lossy().chars().take(MAX_TEXT).collect()
}

/// The exception the last call on this thread caught, if any.
fn exception(call: &'static str) -> LibResult<()> {
    // SAFETY: no arguments; reads a value of the calling thread.
    if unsafe { SoapySDRDevice_lastStatus() } == 0 {
        return Ok(());
    }
    // SAFETY: the library returns a NUL-terminated buffer of the calling thread, valid until its
    // next call, which comes after the copy.
    let message = unsafe { text(SoapySDRDevice_lastError()) };
    Err(LibError::new(call, LibCode::CallFailed, message))
}

/// Result of a call that returns 0 or a code; an exception has the library's text.
fn check(call: &'static str, code: c_int) -> LibResult<()> {
    exception(call)?;
    if code == 0 {
        Ok(())
    } else {
        Err(LibError::new(call, lib_code(code), ""))
    }
}

/// A returned number, unless the call caught an exception.
fn number(call: &'static str, value: f64) -> LibResult<f64> {
    exception(call).map(|()| value)
}

fn c_text(call: &'static str, text: &str) -> LibResult<CString> {
    CString::new(text)
        .map_err(|_| LibError::new(call, LibCode::InvalidReply, "a text with a NUL character"))
}

fn raw_range(range: CRange) -> RawRange {
    RawRange {
        min: range.minimum,
        max: range.maximum,
        step: range.step,
    }
}

/// Takes a list of strings returned by the library and frees it.
///
/// # Safety
///
/// `list` is null or an array of `length` strings allocated by the library and owned by the caller.
// SAFETY: the caller keeps the condition above.
unsafe fn take_strings(mut list: *mut *mut c_char, length: usize) -> Vec<String> {
    if list.is_null() {
        return Vec::new();
    }
    // SAFETY: `length` initialized pointers, by the contract of this function.
    let items = unsafe { slice::from_raw_parts(list, length) };
    let taken = items
        .iter()
        .take(MAX_ITEMS)
        // SAFETY: each element is a NUL-terminated string of the library.
        .map(|&item| unsafe { text(item) })
        .collect();
    // SAFETY: frees the strings and the array once; neither is used afterwards.
    unsafe { SoapySDRStrings_clear(&raw mut list, length) };
    taken
}

/// Takes a list of ranges returned by the library and frees it.
///
/// # Safety
///
/// `list` is null or an array of `length` ranges allocated by the library and owned by the caller.
// SAFETY: the caller keeps the condition above.
unsafe fn take_ranges(list: *mut CRange, length: usize) -> Vec<RawRange> {
    if list.is_null() {
        return Vec::new();
    }
    // SAFETY: `length` initialized ranges, by the contract of this function.
    let items = unsafe { slice::from_raw_parts(list, length) };
    let taken = items
        .iter()
        .take(MAX_ITEMS)
        .copied()
        .map(raw_range)
        .collect();
    // SAFETY: an array of the library, freed once and not used afterwards.
    unsafe { SoapySDR_free(list.cast()) };
    taken
}

/// Takes a list of settings returned by the library and frees it.
///
/// # Safety
///
/// `list` is null or an array of `length` entries allocated by the library and owned by the caller.
// SAFETY: the caller keeps the condition above.
unsafe fn take_settings(list: *mut CArgInfo, length: usize, channel: bool) -> Vec<SettingInfo> {
    if list.is_null() {
        return Vec::new();
    }
    // SAFETY: `length` initialized entries, by the contract of this function.
    let items = unsafe { slice::from_raw_parts(list, length) };
    let taken = items
        .iter()
        .take(MAX_ITEMS)
        .map(|item| SettingInfo {
            // SAFETY: the key is null or a NUL-terminated string of the library.
            key: unsafe { text(item.key) },
            is_bool: item.kind == ARG_BOOL,
            channel,
        })
        .collect();
    // SAFETY: frees the entries and the array once; neither is used afterwards.
    unsafe { SoapySDRArgInfoList_clear(list, length) };
    taken
}

/// Arguments built with the library's own allocator, freed on drop.
struct OwnedKwargs(CKwargs);

impl OwnedKwargs {
    fn new(args: &Args) -> LibResult<Self> {
        let mut owned = Self(CKwargs {
            size: 0,
            keys: ptr::null_mut(),
            vals: ptr::null_mut(),
        });
        for (key, value) in args {
            let key = c_text("SoapySDRKwargs_set", key)?;
            let value = c_text("SoapySDRKwargs_set", value)?;
            // SAFETY: a valid structure (empty, or as the library left it) and two valid strings,
            // which the library copies.
            let code =
                unsafe { SoapySDRKwargs_set(&raw mut owned.0, key.as_ptr(), value.as_ptr()) };
            if code != 0 {
                return Err(LibError::new(
                    "SoapySDRKwargs_set",
                    LibCode::CallFailed,
                    "out of memory",
                ));
            }
        }
        Ok(owned)
    }
}

impl Drop for OwnedKwargs {
    fn drop(&mut self) {
        // SAFETY: a structure filled only by the library; cleared once.
        unsafe { SoapySDRKwargs_clear(&raw mut self.0) };
    }
}

/// The installed SoapySDR library with its modules.
pub(crate) struct NativeLibrary;

/// Refuses a library with another ABI before anything else of it is used.
fn check_abi() -> LibResult<()> {
    // SAFETY: returns a static string of the library.
    let found = unsafe { text(SoapySDR_getABIVersion()) };
    if found == ABI_VERSION {
        Ok(())
    } else {
        Err(LibError::new(
            "SoapySDR_getABIVersion",
            LibCode::AbiMismatch,
            format!(
                "the installed library has ABI {found}, the driver was built for {ABI_VERSION}"
            ),
        ))
    }
}

impl SoapyLibrary for NativeLibrary {
    type Unit = NativeUnit;

    fn enumerate(&self) -> LibResult<Vec<Args>> {
        check_abi()?;
        let mut length = 0;
        // SAFETY: null arguments mean no filter; `length` outlives the call.
        let list = unsafe { SoapySDRDevice_enumerate(ptr::null(), &raw mut length) };
        exception("enumerate")?;
        if list.is_null() {
            return Ok(Vec::new());
        }
        // SAFETY: the library returned `length` initialized entries.
        let items = unsafe { slice::from_raw_parts(list, length) };
        let mut found = Vec::new();
        for item in items.iter().take(MAX_ITEMS) {
            let mut args = Args::new();
            if !item.keys.is_null() && !item.vals.is_null() {
                for index in 0..item.size.min(MAX_ITEMS) {
                    // SAFETY: `keys` and `vals` hold `size` NUL-terminated strings each.
                    let (key, value) =
                        unsafe { (text(*item.keys.add(index)), text(*item.vals.add(index))) };
                    args.insert(key, value);
                }
            }
            found.push(args);
        }
        // SAFETY: frees the entries and the array once; neither is used afterwards.
        unsafe { SoapySDRKwargsList_clear(list, length) };
        Ok(found)
    }

    fn open(&self, args: &Args) -> LibResult<NativeUnit> {
        check_abi()?;
        let args = OwnedKwargs::new(args)?;
        // SAFETY: valid arguments, which the library only reads.
        let raw = unsafe { SoapySDRDevice_make(&raw const args.0) };
        exception("make")?;
        NonNull::new(raw)
            .map(|raw| NativeUnit(Arc::new(Handle(raw))))
            .ok_or_else(|| LibError::new("make", LibCode::InvalidReply, "no device returned"))
    }
}

/// An open device, closed when the unit and its streams are gone.
struct Handle(NonNull<RawDevice>);

// SAFETY: a SoapySDR device belongs to no thread: `make`, the calls and `unmake` may come from
// different threads.
unsafe impl Send for Handle {}
// SAFETY: used by two threads in one way only, `readStream` beside serialized control calls, which
// is how clients of the library use every module (docs/hardware/soapysdr.md#thread-safety).
unsafe impl Sync for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: made once by `make` and unmade once here, after its last stream was closed.
        unsafe { SoapySDRDevice_unmake(self.0.as_ptr()) };
    }
}

/// An open unit of the library.
pub(crate) struct NativeUnit(Arc<Handle>);

/// Getter of a list of ranges of a channel.
// SAFETY: the types of the functions declared above; called with an open device only.
type RangesFn = unsafe extern "C" fn(*const RawDevice, c_int, usize, *mut usize) -> *mut CRange;
/// Setter of a number of a channel.
// SAFETY: as above.
type SetFn = unsafe extern "C" fn(*mut RawDevice, c_int, usize, f64) -> c_int;
/// Getter of a number of a channel.
// SAFETY: as above.
type GetFn = unsafe extern "C" fn(*const RawDevice, c_int, usize) -> f64;

impl NativeUnit {
    fn raw(&self) -> *mut RawDevice {
        self.0.0.as_ptr()
    }

    fn ranges(&self, call: &'static str, getter: RangesFn) -> LibResult<Vec<RawRange>> {
        let mut length = 0;
        // SAFETY: open device; `getter` is one of the declared functions; the returned array is
        // owned by the caller and taken once.
        unsafe {
            let list = getter(self.raw(), RX, CHANNEL, &raw mut length);
            exception(call).map(|()| take_ranges(list, length))
        }
    }

    fn set(&self, call: &'static str, setter: SetFn, value: f64) -> LibResult<()> {
        // SAFETY: open device; `setter` is one of the declared functions.
        check(call, unsafe { setter(self.raw(), RX, CHANNEL, value) })
    }

    fn get(&self, call: &'static str, getter: GetFn) -> LibResult<f64> {
        // SAFETY: open device; `getter` is one of the declared functions.
        number(call, unsafe { getter(self.raw(), RX, CHANNEL) })
    }
}

impl SoapyUnit for NativeUnit {
    fn receive_channels(&self) -> LibResult<usize> {
        // SAFETY: open device.
        let count = unsafe { SoapySDRDevice_getNumChannels(self.raw(), RX) };
        exception("getNumChannels").map(|()| count)
    }

    fn stream_formats(&self) -> LibResult<Vec<String>> {
        let mut length = 0;
        // SAFETY: open device; `length` outlives the call.
        let list =
            unsafe { SoapySDRDevice_getStreamFormats(self.raw(), RX, CHANNEL, &raw mut length) };
        exception("getStreamFormats")?;
        // SAFETY: a list of the library, owned by the caller and taken once.
        Ok(unsafe { take_strings(list, length) })
    }

    fn frequency_ranges(&self) -> LibResult<Vec<RawRange>> {
        self.ranges("getFrequencyRange", SoapySDRDevice_getFrequencyRange)
    }

    fn sample_rate_ranges(&self) -> LibResult<Vec<RawRange>> {
        self.ranges("getSampleRateRange", SoapySDRDevice_getSampleRateRange)
    }

    fn bandwidth_ranges(&self) -> LibResult<Vec<RawRange>> {
        self.ranges("getBandwidthRange", SoapySDRDevice_getBandwidthRange)
    }

    fn gain_elements(&self) -> LibResult<Vec<(String, RawRange)>> {
        let mut length = 0;
        // SAFETY: open device; `length` outlives the call.
        let list = unsafe { SoapySDRDevice_listGains(self.raw(), RX, CHANNEL, &raw mut length) };
        exception("listGains")?;
        // SAFETY: a list of the library, owned by the caller and taken once.
        let names = unsafe { take_strings(list, length) };
        names
            .into_iter()
            .map(|name| {
                let call = "getGainElementRange";
                let c_name = c_text(call, &name)?;
                // SAFETY: open device and a valid string.
                let range = unsafe {
                    SoapySDRDevice_getGainElementRange(self.raw(), RX, CHANNEL, c_name.as_ptr())
                };
                exception(call).map(|()| (name, raw_range(range)))
            })
            .collect()
    }

    fn gain_range(&self) -> LibResult<RawRange> {
        // SAFETY: open device.
        let range = unsafe { SoapySDRDevice_getGainRange(self.raw(), RX, CHANNEL) };
        exception("getGainRange").map(|()| raw_range(range))
    }

    fn has_gain_mode(&self) -> LibResult<bool> {
        // SAFETY: open device.
        let has = unsafe { SoapySDRDevice_hasGainMode(self.raw(), RX, CHANNEL) };
        exception("hasGainMode").map(|()| has)
    }

    fn settings(&self) -> LibResult<Vec<SettingInfo>> {
        let mut length = 0;
        // SAFETY: open device; `length` outlives the call.
        let list = unsafe { SoapySDRDevice_getSettingInfo(self.raw(), &raw mut length) };
        exception("getSettingInfo")?;
        // SAFETY: a list of the library, owned by the caller and taken once.
        let mut settings = unsafe { take_settings(list, length, false) };
        length = 0;
        // SAFETY: as above.
        let list = unsafe {
            SoapySDRDevice_getChannelSettingInfo(self.raw(), RX, CHANNEL, &raw mut length)
        };
        exception("getChannelSettingInfo")?;
        // SAFETY: as above.
        settings.extend(unsafe { take_settings(list, length, true) });
        Ok(settings)
    }

    fn set_frequency(&mut self, hz: f64) -> LibResult<()> {
        // SAFETY: open device; null arguments mean the defaults.
        let code = unsafe { SoapySDRDevice_setFrequency(self.raw(), RX, CHANNEL, hz, ptr::null()) };
        check("setFrequency", code)
    }

    fn frequency(&self) -> LibResult<f64> {
        self.get("getFrequency", SoapySDRDevice_getFrequency)
    }

    fn set_sample_rate(&mut self, rate: f64) -> LibResult<()> {
        self.set("setSampleRate", SoapySDRDevice_setSampleRate, rate)
    }

    fn sample_rate(&self) -> LibResult<f64> {
        self.get("getSampleRate", SoapySDRDevice_getSampleRate)
    }

    fn set_bandwidth(&mut self, hz: f64) -> LibResult<()> {
        self.set("setBandwidth", SoapySDRDevice_setBandwidth, hz)
    }

    fn bandwidth(&self) -> LibResult<f64> {
        self.get("getBandwidth", SoapySDRDevice_getBandwidth)
    }

    fn set_gain(&mut self, db: f64) -> LibResult<()> {
        self.set("setGain", SoapySDRDevice_setGain, db)
    }

    fn gain(&self) -> LibResult<f64> {
        self.get("getGain", SoapySDRDevice_getGain)
    }

    fn set_gain_element(&mut self, name: &str, db: f64) -> LibResult<()> {
        let call = "setGainElement";
        let name = c_text(call, name)?;
        // SAFETY: open device and a valid string.
        check(call, unsafe {
            SoapySDRDevice_setGainElement(self.raw(), RX, CHANNEL, name.as_ptr(), db)
        })
    }

    fn gain_element(&self, name: &str) -> LibResult<f64> {
        let call = "getGainElement";
        let name = c_text(call, name)?;
        // SAFETY: open device and a valid string.
        number(call, unsafe {
            SoapySDRDevice_getGainElement(self.raw(), RX, CHANNEL, name.as_ptr())
        })
    }

    fn set_gain_mode(&mut self, automatic: bool) -> LibResult<()> {
        // SAFETY: open device.
        check("setGainMode", unsafe {
            SoapySDRDevice_setGainMode(self.raw(), RX, CHANNEL, automatic)
        })
    }

    fn write_bool_setting(&mut self, setting: &SettingInfo, value: bool) -> LibResult<()> {
        // `SOAPY_SDR_TRUE` and `SOAPY_SDR_FALSE`.
        let value = if value { c"true" } else { c"false" };
        let key = c_text("writeSetting", &setting.key)?;
        if setting.channel {
            // SAFETY: open device and two valid strings.
            check("writeChannelSetting", unsafe {
                SoapySDRDevice_writeChannelSetting(
                    self.raw(),
                    RX,
                    CHANNEL,
                    key.as_ptr(),
                    value.as_ptr(),
                )
            })
        } else {
            // SAFETY: open device and two valid strings.
            check("writeSetting", unsafe {
                SoapySDRDevice_writeSetting(self.raw(), key.as_ptr(), value.as_ptr())
            })
        }
    }

    fn setup_stream(&mut self, format: WireFormat) -> LibResult<Box<dyn SoapyStream>> {
        let name = c_text("setupStream", format.name())?;
        let channels = [CHANNEL];
        // SAFETY: open device, a valid string, one channel, null arguments for the defaults.
        let raw = unsafe {
            SoapySDRDevice_setupStream(
                self.raw(),
                RX,
                name.as_ptr(),
                channels.as_ptr(),
                channels.len(),
                ptr::null(),
            )
        };
        exception("setupStream")?;
        let raw = NonNull::new(raw).ok_or_else(|| {
            LibError::new("setupStream", LibCode::NotSupported, "no stream returned")
        })?;
        Ok(Box::new(NativeStream {
            raw,
            device: Arc::clone(&self.0),
            format,
        }))
    }
}

/// A stream of an open device, closed on drop, before the device it keeps open.
struct NativeStream {
    raw: NonNull<RawStream>,
    device: Arc<Handle>,
    format: WireFormat,
}

// SAFETY: a stream handle belongs to no thread, and the library asks only that two threads do not
// use it at once, which `&mut self` ensures (`mtu` is called before the stream is handed over).
unsafe impl Send for NativeStream {}

impl NativeStream {
    fn device(&self) -> *mut RawDevice {
        self.device.0.as_ptr()
    }
}

/// The buffer as the library takes it, when its elements have the size of the format.
fn target(format: WireFormat, buffer: SampleBuffer<'_>) -> Option<(*mut c_void, usize)> {
    match (format, buffer) {
        (WireFormat::Cf32, SampleBuffer::Cf32(b)) => Some((b.as_mut_ptr().cast(), b.len())),
        (WireFormat::Cs16, SampleBuffer::Cs16(b)) => Some((b.as_mut_ptr().cast(), b.len())),
        (WireFormat::Cu8 | WireFormat::Cs8, SampleBuffer::Cu8(b)) => {
            Some((b.as_mut_ptr().cast(), b.len()))
        }
        _ => None,
    }
}

impl SoapyStream for NativeStream {
    fn mtu(&self) -> Option<usize> {
        // SAFETY: open device and stream.
        let mtu = unsafe { SoapySDRDevice_getStreamMTU(self.device(), self.raw.as_ptr()) };
        exception("getStreamMTU").ok()?;
        (mtu > 0).then_some(mtu)
    }

    fn activate(&mut self) -> LibResult<()> {
        // SAFETY: open device and stream; no flags, time or burst.
        check("activateStream", unsafe {
            SoapySDRDevice_activateStream(self.device(), self.raw.as_ptr(), 0, 0, 0)
        })
    }

    fn read(&mut self, buffer: SampleBuffer<'_>, timeout: Duration) -> LibResult<ReadOutcome> {
        let call = "readStream";
        let Some((data, length)) = target(self.format, buffer) else {
            return Err(LibError::new(
                call,
                LibCode::InvalidReply,
                "a buffer of another format",
            ));
        };
        let buffers = [data];
        let (mut flags, mut time_ns) = (0, 0);
        let timeout = c_long::try_from(timeout.as_micros()).unwrap_or(c_long::MAX);
        // SAFETY: open device and stream; one buffer of `length` elements of the stream's format,
        // borrowed for the whole call; the library writes at most `length` elements.
        let code = unsafe {
            SoapySDRDevice_readStream(
                self.device(),
                self.raw.as_ptr(),
                buffers.as_ptr(),
                length,
                &raw mut flags,
                &raw mut time_ns,
                timeout,
            )
        };
        exception(call)?;
        match (usize::try_from(code), lib_code(code)) {
            (Ok(0), _) | (Err(_), LibCode::Timeout) => Ok(ReadOutcome::Timeout),
            (Ok(count), _) if count <= length => Ok(ReadOutcome::Samples {
                count,
                overflow_after: flags & END_ABRUPT != 0,
            }),
            (Ok(_), _) => Err(LibError::new(
                call,
                LibCode::InvalidReply,
                "more samples than the buffer holds",
            )),
            (Err(_), LibCode::Overflow) => Ok(ReadOutcome::Overflow),
            (Err(_), LibCode::Corruption) => Ok(ReadOutcome::Corruption),
            (Err(_), code) => Err(LibError::new(call, code, "")),
        }
    }

    fn deactivate(&mut self) -> LibResult<()> {
        // SAFETY: open device and stream; no flags or time.
        check("deactivateStream", unsafe {
            SoapySDRDevice_deactivateStream(self.device(), self.raw.as_ptr(), 0, 0)
        })
    }
}

impl Drop for NativeStream {
    fn drop(&mut self) {
        // SAFETY: set up once by `setupStream` and closed once here, on a device still open.
        unsafe { SoapySDRDevice_closeStream(self.device(), self.raw.as_ptr()) };
    }
}

/// Tests against the installed library, without a device: its own null device answers.
#[cfg(test)]
mod tests {
    use std::mem::{offset_of, size_of};

    use super::*;

    #[test]
    fn structures_have_the_layout_of_the_headers() {
        // 64-bit platforms only (AGENTS.md section 1).
        assert_eq!(size_of::<CRange>(), 24);
        assert_eq!(size_of::<CKwargs>(), 24);
        assert_eq!(offset_of!(CArgInfo, kind), 40);
        assert_eq!(offset_of!(CArgInfo, range), 48);
        assert_eq!(offset_of!(CArgInfo, num_options), 72);
        assert_eq!(size_of::<CArgInfo>(), 96);
    }

    fn null_device() -> NativeUnit {
        let args = [("driver", "null"), ("type", "null")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .into();
        NativeLibrary.open(&args).expect("the null device opens")
    }

    #[test]
    fn the_null_device_answers_every_query() {
        assert_eq!(check_abi(), Ok(()));
        let mut unit = null_device();
        assert_eq!(unit.receive_channels(), Ok(0));
        assert_eq!(unit.stream_formats(), Ok(Vec::new()));
        assert_eq!(unit.frequency_ranges(), Ok(Vec::new()));
        assert_eq!(unit.sample_rate_ranges(), Ok(Vec::new()));
        assert_eq!(unit.bandwidth_ranges(), Ok(Vec::new()));
        assert_eq!(unit.gain_elements(), Ok(Vec::new()));
        assert!(unit.gain_range().is_ok());
        assert_eq!(unit.has_gain_mode(), Ok(false));
        assert_eq!(unit.settings(), Ok(Vec::new()));
        assert_eq!(unit.set_sample_rate(1e6), Ok(()));
        assert!(unit.sample_rate().is_ok());
        let error = unit.setup_stream(WireFormat::Cf32).err().unwrap();
        assert_eq!(error.code, LibCode::NotSupported);
    }

    #[test]
    fn an_exception_of_the_library_keeps_its_text() {
        let args = [("driver".to_owned(), "swr-no-such-module".to_owned())].into();
        let error = NativeLibrary.open(&args).err().unwrap();
        assert_eq!(error.code, LibCode::CallFailed);
        assert!(!error.message.is_empty());
    }
}
