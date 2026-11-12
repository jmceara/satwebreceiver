// SPDX-License-Identifier: GPL-3.0-or-later

//! Native implementation of the library seam over libairspy. Compiled only with the
//! `driver-airspy` feature; the only place of this driver with `unsafe` code
//! (`docs/modules/swr-sdr-hal.md#ffi-isolation-rules`).
//!
//! Declarations written from the public header `libairspy/src/airspy.h` (version 1.0.12, read on
//! 2026-11-11; every function used is exported by the 1.0.10 Windows build too), declaring only
//! what the driver calls. Layout of `airspy_transfer_t` checked by the tests below against the
//! values recorded in `docs/hardware/airspy.md#library`.

#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_int, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::{self, NonNull};
use std::slice;
use std::sync::Arc;

use swr_core::{Cf32, Cs16};

use super::library::{
    AirspyLibrary, AirspyUnit, LibCode, LibError, LibResult, SampleType, StreamProbe, Transfer,
    TransferSamples, TransferSink,
};
use super::model::MAX_TEXT;

/// `struct airspy_device`: opaque.
#[repr(C)]
struct RawDevice {
    _private: [u8; 0],
}

/// `airspy_transfer_t`.
#[repr(C)]
struct RawTransfer {
    device: *mut RawDevice,
    ctx: *mut c_void,
    samples: *mut c_void,
    sample_count: c_int,
    dropped_samples: u64,
    sample_type: c_int,
}

/// `airspy_sample_block_cb_fn`.
type RawCallback = extern "C" fn(*mut RawTransfer) -> c_int;

const AIRSPY_SUCCESS: c_int = 0;
const AIRSPY_TRUE: c_int = 1;
const AIRSPY_SAMPLE_FLOAT32_IQ: c_int = 0;
const AIRSPY_SAMPLE_INT16_IQ: c_int = 2;

/// Most units and sample rates read from the library (bounds the reply buffers).
const MAX_UNITS: usize = 64;
const MAX_RATES: usize = 64;

#[link(name = "airspy")]
// SAFETY: the declarations match the prototypes of airspy.h 1.0.12 (C calling convention on every
// platform: `ADDCALL` is `__cdecl` on Windows and empty elsewhere).
unsafe extern "C" {
    fn airspy_list_devices(serials: *mut u64, count: c_int) -> c_int;
    fn airspy_open_sn(device: *mut *mut RawDevice, serial_number: u64) -> c_int;
    fn airspy_close(device: *mut RawDevice) -> c_int;
    fn airspy_get_samplerates(device: *mut RawDevice, buffer: *mut u32, len: u32) -> c_int;
    fn airspy_set_samplerate(device: *mut RawDevice, samplerate: u32) -> c_int;
    fn airspy_start_rx(device: *mut RawDevice, callback: RawCallback, rx_ctx: *mut c_void)
    -> c_int;
    fn airspy_stop_rx(device: *mut RawDevice) -> c_int;
    fn airspy_is_streaming(device: *mut RawDevice) -> c_int;
    fn airspy_board_id_read(device: *mut RawDevice, value: *mut u8) -> c_int;
    fn airspy_version_string_read(
        device: *mut RawDevice,
        version: *mut c_char,
        length: u8,
    ) -> c_int;
    fn airspy_set_sample_type(device: *mut RawDevice, sample_type: c_int) -> c_int;
    fn airspy_set_freq(device: *mut RawDevice, freq_hz: u32) -> c_int;
    fn airspy_set_lna_gain(device: *mut RawDevice, value: u8) -> c_int;
    fn airspy_set_mixer_gain(device: *mut RawDevice, value: u8) -> c_int;
    fn airspy_set_vga_gain(device: *mut RawDevice, value: u8) -> c_int;
    fn airspy_set_lna_agc(device: *mut RawDevice, value: u8) -> c_int;
    fn airspy_set_mixer_agc(device: *mut RawDevice, value: u8) -> c_int;
    fn airspy_set_linearity_gain(device: *mut RawDevice, value: u8) -> c_int;
    fn airspy_set_sensitivity_gain(device: *mut RawDevice, value: u8) -> c_int;
    fn airspy_set_rf_bias(device: *mut RawDevice, value: u8) -> c_int;
    fn airspy_set_packing(device: *mut RawDevice, value: u8) -> c_int;
    fn airspy_board_id_name(board_id: c_int) -> *const c_char;
}

/// Maps a return code of `enum airspy_error`.
fn lib_code(code: c_int) -> LibCode {
    match code {
        -2 => LibCode::InvalidParam,
        -5 => LibCode::NotFound,
        -6 => LibCode::Busy,
        -11 => LibCode::NoMemory,
        -12 => LibCode::Unsupported,
        -1000 => LibCode::Usb,
        -1001 => LibCode::Thread,
        -1002 => LibCode::StreamingThread,
        -1003 => LibCode::StreamingStopped,
        -9999 => LibCode::Other,
        other => LibCode::Unknown(other),
    }
}

fn check(call: &'static str, code: c_int) -> LibResult<()> {
    if code == AIRSPY_SUCCESS {
        Ok(())
    } else {
        Err(LibError::new(call, lib_code(code)))
    }
}

/// The installed libairspy.
pub(crate) struct NativeLibrary;

impl AirspyLibrary for NativeLibrary {
    type Unit = NativeUnit;

    fn list_serials(&self) -> LibResult<Vec<u64>> {
        // SAFETY: a null buffer with a count of 0 only returns the number of units.
        let count = unsafe { airspy_list_devices(ptr::null_mut(), 0) };
        if count < 0 {
            return Err(LibError::new("airspy_list_devices", lib_code(count)));
        }
        let count = usize::try_from(count).unwrap_or(0).min(MAX_UNITS);
        if count == 0 {
            return Ok(Vec::new());
        }
        let mut serials = vec![0u64; count];
        let capacity = c_int::try_from(count).unwrap_or(0);
        // SAFETY: the buffer holds `capacity` serials; the library writes at most that many.
        let filled = unsafe { airspy_list_devices(serials.as_mut_ptr(), capacity) };
        if filled < 0 {
            return Err(LibError::new("airspy_list_devices", lib_code(filled)));
        }
        serials.truncate(usize::try_from(filled).unwrap_or(0).min(count));
        Ok(serials)
    }

    fn open(&self, serial: u64) -> LibResult<NativeUnit> {
        let mut raw: *mut RawDevice = ptr::null_mut();
        // SAFETY: `raw` is a valid out-pointer; the library writes the handle only on success.
        let code = unsafe { airspy_open_sn(&raw mut raw, serial) };
        check("airspy_open_sn", code)?;
        let raw = NonNull::new(raw).ok_or(LibError::new("airspy_open_sn", LibCode::Other))?;
        Ok(NativeUnit { raw, sink: None })
    }
}

/// The context handed to the library callback: the sink, boxed so that its address is stable.
type SinkBox = Arc<dyn TransferSink>;

/// An open unit: owns the library handle and the sink of a running stream.
pub(crate) struct NativeUnit {
    raw: NonNull<RawDevice>,
    /// Kept alive while the library may call the callback, released after `airspy_stop_rx`.
    sink: Option<Box<SinkBox>>,
}

// SAFETY: the handle is used by one thread at a time (`&mut self` for control calls, enforced by
// the driver); libairspy allows a handle to be driven from any thread.
unsafe impl Send for NativeUnit {}

impl NativeUnit {
    fn raw(&self) -> *mut RawDevice {
        self.raw.as_ptr()
    }

    fn set_u8(
        &mut self,
        call: &'static str,
        // SAFETY: only the byte setters of the extern block above are passed here.
        f: unsafe extern "C" fn(*mut RawDevice, u8) -> c_int,
        value: u8,
    ) -> LibResult<()> {
        // SAFETY: `raw` is an open handle owned by this unit; the setters take a plain byte.
        check(call, unsafe { f(self.raw(), value) })
    }
}

impl AirspyUnit for NativeUnit {
    fn board_id(&mut self) -> LibResult<u8> {
        let mut value = 0u8;
        // SAFETY: open handle and a valid out-pointer to one byte.
        check("airspy_board_id_read", unsafe {
            airspy_board_id_read(self.raw(), &raw mut value)
        })?;
        Ok(value)
    }

    fn board_name(&self, board_id: u8) -> String {
        // SAFETY: the library returns a pointer to a static, NUL-terminated name for any value.
        let name = unsafe { airspy_board_id_name(c_int::from(board_id)) };
        if name.is_null() {
            return String::new();
        }
        // SAFETY: non-null, NUL-terminated and static (checked above, documented by the library).
        let text = unsafe { CStr::from_ptr(name) };
        text.to_string_lossy().chars().take(MAX_TEXT).collect()
    }

    fn firmware_version(&mut self) -> LibResult<String> {
        // The header asks for at least 128 bytes; one more keeps a terminating NUL in any case.
        let mut buffer = [0u8; 129];
        // SAFETY: open handle; the library writes at most 128 bytes into the 129-byte buffer.
        check("airspy_version_string_read", unsafe {
            airspy_version_string_read(self.raw(), buffer.as_mut_ptr().cast::<c_char>(), 128)
        })?;
        let text = CStr::from_bytes_until_nul(&buffer)
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(text)
    }

    fn sample_rates(&mut self) -> LibResult<Vec<u32>> {
        let mut count = [0u32; 1];
        // SAFETY: with a length of 0 the library writes the number of rates into the first
        // element of the one-element buffer.
        check("airspy_get_samplerates", unsafe {
            airspy_get_samplerates(self.raw(), count.as_mut_ptr(), 0)
        })?;
        let n = usize::try_from(count[0]).unwrap_or(0).min(MAX_RATES);
        if n == 0 {
            return Ok(Vec::new());
        }
        let mut rates = vec![0u32; n];
        let len = u32::try_from(n).unwrap_or(0);
        // SAFETY: the buffer holds `len` rates; the library writes exactly `len`.
        check("airspy_get_samplerates", unsafe {
            airspy_get_samplerates(self.raw(), rates.as_mut_ptr(), len)
        })?;
        Ok(rates)
    }

    fn set_sample_rate(&mut self, rate: u32) -> LibResult<()> {
        // SAFETY: open handle; the rate is a plain value.
        check("airspy_set_samplerate", unsafe {
            airspy_set_samplerate(self.raw(), rate)
        })
    }

    fn set_sample_type(&mut self, sample_type: SampleType) -> LibResult<()> {
        let value = match sample_type {
            SampleType::Float32Iq => AIRSPY_SAMPLE_FLOAT32_IQ,
            SampleType::Int16Iq => AIRSPY_SAMPLE_INT16_IQ,
        };
        // SAFETY: open handle; the value is one of the header's sample types.
        check("airspy_set_sample_type", unsafe {
            airspy_set_sample_type(self.raw(), value)
        })
    }

    fn set_frequency(&mut self, hz: u32) -> LibResult<()> {
        // SAFETY: open handle; the frequency is a plain value.
        check("airspy_set_freq", unsafe {
            airspy_set_freq(self.raw(), hz)
        })
    }

    fn set_lna_gain(&mut self, value: u8) -> LibResult<()> {
        self.set_u8("airspy_set_lna_gain", airspy_set_lna_gain, value)
    }

    fn set_mixer_gain(&mut self, value: u8) -> LibResult<()> {
        self.set_u8("airspy_set_mixer_gain", airspy_set_mixer_gain, value)
    }

    fn set_vga_gain(&mut self, value: u8) -> LibResult<()> {
        self.set_u8("airspy_set_vga_gain", airspy_set_vga_gain, value)
    }

    fn set_lna_agc(&mut self, enabled: bool) -> LibResult<()> {
        self.set_u8("airspy_set_lna_agc", airspy_set_lna_agc, u8::from(enabled))
    }

    fn set_mixer_agc(&mut self, enabled: bool) -> LibResult<()> {
        self.set_u8(
            "airspy_set_mixer_agc",
            airspy_set_mixer_agc,
            u8::from(enabled),
        )
    }

    fn set_linearity_gain(&mut self, value: u8) -> LibResult<()> {
        self.set_u8(
            "airspy_set_linearity_gain",
            airspy_set_linearity_gain,
            value,
        )
    }

    fn set_sensitivity_gain(&mut self, value: u8) -> LibResult<()> {
        self.set_u8(
            "airspy_set_sensitivity_gain",
            airspy_set_sensitivity_gain,
            value,
        )
    }

    fn set_rf_bias(&mut self, enabled: bool) -> LibResult<()> {
        self.set_u8("airspy_set_rf_bias", airspy_set_rf_bias, u8::from(enabled))
    }

    fn set_packing(&mut self, enabled: bool) -> LibResult<()> {
        self.set_u8("airspy_set_packing", airspy_set_packing, u8::from(enabled))
    }

    fn start_rx(&mut self, sink: Arc<dyn TransferSink>) -> LibResult<()> {
        // A stream that ended on the library side is stopped first (its threads joined), so the
        // previous sink is never released while the library could still call it.
        if self.sink.is_some() {
            self.stop_rx()?;
        }
        let boxed: Box<SinkBox> = Box::new(sink);
        let ctx = ptr::from_ref::<SinkBox>(&boxed).cast_mut().cast::<c_void>();
        // SAFETY: open handle; `ctx` points to the boxed sink, which this unit keeps until
        // `airspy_stop_rx` has joined the library threads (`stop_rx`, `Drop`).
        let code = unsafe { airspy_start_rx(self.raw(), rx_callback, ctx) };
        self.sink = Some(boxed);
        if code != AIRSPY_SUCCESS {
            // The library may have started a thread before failing: stop before releasing.
            let _ = self.stop_rx();
            return Err(LibError::new("airspy_start_rx", lib_code(code)));
        }
        Ok(())
    }

    fn stop_rx(&mut self) -> LibResult<()> {
        // SAFETY: open handle; the call returns after the transfer and consumer threads ended.
        let code = unsafe { airspy_stop_rx(self.raw()) };
        // No callback can run any more: the sink may be released.
        self.sink = None;
        check("airspy_stop_rx", code)
    }

    fn is_streaming(&self) -> bool {
        // SAFETY: open handle; the call only reads the stream flags.
        unsafe { airspy_is_streaming(self.raw()) == AIRSPY_TRUE }
    }

    fn probe(&self) -> Box<dyn StreamProbe> {
        Box::new(NativeProbe(self.raw))
    }
}

impl Drop for NativeUnit {
    fn drop(&mut self) {
        if self.sink.is_some() {
            let _ = self.stop_rx();
        }
        // SAFETY: the handle is open, owned by this unit and not used after this call; no stream
        // runs (stopped above).
        let _ = unsafe { airspy_close(self.raw()) };
    }
}

/// `airspy_is_streaming` for the reader.
struct NativeProbe(NonNull<RawDevice>);

// SAFETY: the probe only calls `airspy_is_streaming`, which reads two flags that the library's own
// threads update, as the library's `airspy_rx` tool does from its main thread. The driver revokes
// the probe (under a write lock) before it stops the stream or closes the handle.
unsafe impl Send for NativeProbe {}
// SAFETY: as above; the probe has no state of its own.
unsafe impl Sync for NativeProbe {}

impl StreamProbe for NativeProbe {
    fn is_streaming(&self) -> bool {
        // SAFETY: the handle is open while the probe is reachable (see the `Send` justification).
        unsafe { airspy_is_streaming(self.0.as_ptr()) == AIRSPY_TRUE }
    }
}

/// The samples of a transfer, typed; `None` for an unexpected type, a null or misaligned buffer.
///
/// # Safety
///
/// `transfer.samples` points to `transfer.sample_count` complex samples of `transfer.sample_type`
/// that stay valid during the callback (the library's consumer buffer).
// SAFETY: the only caller, `rx_callback`, passes the transfer the library handed to it.
unsafe fn samples_of(transfer: &RawTransfer) -> Option<TransferSamples<'_>> {
    let count = usize::try_from(transfer.sample_count).ok()?;
    if transfer.samples.is_null() {
        return None;
    }
    match transfer.sample_type {
        AIRSPY_SAMPLE_INT16_IQ => {
            let data = transfer.samples.cast::<Cs16>().cast_const();
            // SAFETY: non-null and aligned (checked), `count` interleaved I/Q pairs of 16-bit
            // integers, layout of `Cs16` (`repr(C)`, I then Q); valid per the function contract.
            data.is_aligned()
                .then(|| TransferSamples::Cs16(unsafe { slice::from_raw_parts(data, count) }))
        }
        AIRSPY_SAMPLE_FLOAT32_IQ => {
            let data = transfer.samples.cast::<Cf32>().cast_const();
            // SAFETY: non-null and aligned (checked), `count` interleaved I/Q pairs of 32-bit
            // floats, layout of `Cf32` (`repr(C)`, re then im); valid per the function contract.
            data.is_aligned()
                .then(|| TransferSamples::Cf32(unsafe { slice::from_raw_parts(data, count) }))
        }
        _ => None,
    }
}

/// The library callback (acquisition context). Never unwinds into C: a panic faults the stream
/// and asks the library to stop (non-zero return).
extern "C" fn rx_callback(transfer: *mut RawTransfer) -> c_int {
    // SAFETY: the library passes a valid transfer for the duration of the call (or null, refused).
    let Some(transfer) = (unsafe { transfer.as_ref() }) else {
        return 1;
    };
    if transfer.ctx.is_null() {
        return 1;
    }
    // SAFETY: `ctx` is the boxed sink of `start_rx`, alive until `stop_rx` joined this thread.
    let sink: &SinkBox = unsafe { &*transfer.ctx.cast_const().cast::<SinkBox>() };
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the library's consumer buffer holds `sample_count` samples of `sample_type`.
        let Some(samples) = (unsafe { samples_of(transfer) }) else {
            sink.on_panic();
            return false;
        };
        sink.on_transfer(&Transfer {
            samples,
            dropped_samples: transfer.dropped_samples,
        })
    }));
    match outcome {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(_) => {
            sink.on_panic();
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;

    /// Values recorded in `docs/hardware/airspy.md#library` for 64-bit targets.
    #[test]
    fn the_transfer_layout_matches_the_header() {
        assert_eq!(size_of::<RawTransfer>(), 48);
        assert_eq!(align_of::<RawTransfer>(), 8);
        assert_eq!(std::mem::offset_of!(RawTransfer, sample_count), 24);
        assert_eq!(std::mem::offset_of!(RawTransfer, dropped_samples), 32);
        assert_eq!(std::mem::offset_of!(RawTransfer, sample_type), 40);
        assert_eq!(size_of::<Cs16>(), 4);
        assert_eq!(size_of::<Cf32>(), 8);
    }

    #[derive(Default)]
    struct Recorder {
        samples: AtomicUsize,
        dropped: AtomicUsize,
        first: Mutex<Option<(f32, f32)>>,
        panicked: AtomicBool,
        explode: AtomicBool,
        refuse: AtomicBool,
    }

    impl TransferSink for Recorder {
        fn on_transfer(&self, transfer: &Transfer<'_>) -> bool {
            assert!(!self.explode.load(Ordering::Relaxed), "planted panic");
            let (count, first) = match transfer.samples {
                TransferSamples::Cs16(s) => {
                    (s.len(), s.first().map(|c| (f32::from(c.i), f32::from(c.q))))
                }
                TransferSamples::Cf32(s) => (s.len(), s.first().map(|c| (c.re, c.im))),
            };
            self.samples.fetch_add(count, Ordering::Relaxed);
            self.dropped.fetch_add(
                usize::try_from(transfer.dropped_samples).unwrap_or(0),
                Ordering::Relaxed,
            );
            *self
                .first
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = first;
            !self.refuse.load(Ordering::Relaxed)
        }

        fn on_panic(&self) {
            self.panicked.store(true, Ordering::Relaxed);
        }
    }

    fn transfer(
        ctx: &SinkBox,
        samples: *mut c_void,
        count: c_int,
        sample_type: c_int,
    ) -> RawTransfer {
        RawTransfer {
            device: ptr::null_mut(),
            ctx: ptr::from_ref(ctx).cast_mut().cast(),
            samples,
            sample_count: count,
            dropped_samples: 7,
            sample_type,
        }
    }

    /// Exercises the `unsafe` code of the callback path (the context and slice casts) without the
    /// device: the callback is called as the library calls it.
    #[test]
    fn the_callback_hands_typed_samples_to_the_sink() {
        let recorder = Arc::new(Recorder::default());
        let sink: SinkBox = recorder.clone();
        let mut int16 = [Cs16 { i: 3, q: -4 }; 10];
        let mut raw = transfer(&sink, int16.as_mut_ptr().cast(), 10, AIRSPY_SAMPLE_INT16_IQ);
        assert_eq!(rx_callback(&raw mut raw), 0);
        assert_eq!(recorder.samples.load(Ordering::Relaxed), 10);
        assert_eq!(recorder.dropped.load(Ordering::Relaxed), 7);
        assert_eq!(
            *recorder
                .first
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            Some((3.0, -4.0))
        );

        let mut float = [Cf32::new(0.5, -0.25); 4];
        let mut raw = transfer(
            &sink,
            float.as_mut_ptr().cast(),
            4,
            AIRSPY_SAMPLE_FLOAT32_IQ,
        );
        assert_eq!(rx_callback(&raw mut raw), 0);
        assert_eq!(recorder.samples.load(Ordering::Relaxed), 14);
        assert_eq!(
            *recorder
                .first
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            Some((0.5, -0.25))
        );

        recorder.refuse.store(true, Ordering::Relaxed);
        let mut raw = transfer(
            &sink,
            float.as_mut_ptr().cast(),
            4,
            AIRSPY_SAMPLE_FLOAT32_IQ,
        );
        assert_eq!(
            rx_callback(&raw mut raw),
            1,
            "a refusing sink stops the stream"
        );
    }

    #[test]
    fn a_panic_or_a_bad_transfer_faults_the_stream_without_unwinding() {
        let recorder = Arc::new(Recorder::default());
        let sink: SinkBox = recorder.clone();
        let mut float = [Cf32::default(); 2];
        recorder.explode.store(true, Ordering::Relaxed);
        let mut raw = transfer(
            &sink,
            float.as_mut_ptr().cast(),
            2,
            AIRSPY_SAMPLE_FLOAT32_IQ,
        );
        assert_eq!(rx_callback(&raw mut raw), 1);
        assert!(recorder.panicked.swap(false, Ordering::Relaxed));

        recorder.explode.store(false, Ordering::Relaxed);
        let mut raw = transfer(&sink, float.as_mut_ptr().cast(), 2, 5); // AIRSPY_SAMPLE_RAW
        assert_eq!(rx_callback(&raw mut raw), 1);
        assert!(recorder.panicked.swap(false, Ordering::Relaxed));

        let mut raw = transfer(&sink, ptr::null_mut(), 2, AIRSPY_SAMPLE_FLOAT32_IQ);
        assert_eq!(rx_callback(&raw mut raw), 1);
        assert_eq!(rx_callback(ptr::null_mut()), 1);
        assert_eq!(recorder.samples.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn return_codes_map_to_the_header_values() {
        assert_eq!(lib_code(-5), LibCode::NotFound);
        assert_eq!(lib_code(-6), LibCode::Busy);
        assert_eq!(lib_code(-1000), LibCode::Usb);
        assert_eq!(lib_code(-1003), LibCode::StreamingStopped);
        assert_eq!(lib_code(-42), LibCode::Unknown(-42));
        assert!(check("airspy_set_freq", AIRSPY_SUCCESS).is_ok());
    }

    /// Calls the library without a unit: enumeration works (and finds no unit, or the units
    /// plugged into the machine running the test).
    #[test]
    fn the_installed_library_lists_units() {
        let serials = NativeLibrary.list_serials();
        assert!(serials.is_ok(), "{serials:?}");
        assert_eq!(
            NativeLibrary
                .open(0xFFFF_FFFF_FFFF_FFFE)
                .err()
                .map(|e| e.code),
            Some(LibCode::NotFound)
        );
    }
}
