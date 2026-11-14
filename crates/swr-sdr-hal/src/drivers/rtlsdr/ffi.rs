// SPDX-License-Identifier: GPL-3.0-or-later

//! Native implementation of the library seam over librtlsdr. Compiled only with the
//! `driver-rtlsdr` feature; the only place of this driver with `unsafe` code
//! (`docs/modules/swr-sdr-hal.md#ffi-isolation-rules`).
//!
//! Declarations written from the public header `include/rtl-sdr.h` of the RTL-SDR Blog library,
//! release V1.4.0 (read on 2026-11-14), declaring only what the driver calls; every one of them is
//! also declared, with the same prototype, by the upstream osmocom header. Behavior facts (return
//! values, threads) from `src/librtlsdr.c` of the same release:
//! `docs/hardware/rtl-sdr.md#library`.

#![allow(unsafe_code)]

use std::ffi::{CStr, c_char, c_int, c_uchar, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::{self, NonNull};
use std::slice;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use swr_core::Cu8;

use super::library::{
    DirectSampling, LibCode, LibError, LibResult, RtlLibrary, RtlUnit, StreamProbe, TransferSink,
    Tuner, UsbStrings,
};
use super::model::clean_text;

/// `struct rtlsdr_dev`: opaque.
#[repr(C)]
struct RawDevice {
    _private: [u8; 0],
}

/// `rtlsdr_read_async_cb_t`.
type RawCallback = extern "C" fn(*mut c_uchar, u32, *mut c_void);

/// Size of each USB string buffer the header asks for.
const USB_STRING_BYTES: usize = 256;
/// Most gain values read from the library (bounds the reply buffer; the largest table has 29).
const MAX_GAINS: usize = 64;
/// Number of USB transfers of the read loop (the library's own default, 15).
const TRANSFERS: u32 = 15;
/// Bytes per USB transfer: 32 768 complex samples. A multiple of 16 384, as the header advises.
pub(crate) const TRANSFER_BYTES: u32 = 65_536;
/// Interval between two cancel requests while a stop waits for the read loop to end.
const CANCEL_RETRY: Duration = Duration::from_millis(1);
/// `EINVAL` (22 on every supported platform: Linux and the Windows C runtime).
const EINVAL: c_int = 22;

#[link(name = "rtlsdr")]
// SAFETY: the declarations match the prototypes of rtl-sdr.h V1.4.0 (C calling convention; the
// header's `RTLSDR_API` only adds the DLL import or export attribute). `enum rtlsdr_tuner` is
// returned as an `int`, the size of a C enumeration on every supported target.
unsafe extern "C" {
    fn rtlsdr_get_device_count() -> u32;
    fn rtlsdr_get_device_usb_strings(
        index: u32,
        manufact: *mut c_char,
        product: *mut c_char,
        serial: *mut c_char,
    ) -> c_int;
    fn rtlsdr_open(dev: *mut *mut RawDevice, index: u32) -> c_int;
    fn rtlsdr_close(dev: *mut RawDevice) -> c_int;
    fn rtlsdr_get_usb_strings(
        dev: *mut RawDevice,
        manufact: *mut c_char,
        product: *mut c_char,
        serial: *mut c_char,
    ) -> c_int;
    fn rtlsdr_read_eeprom(dev: *mut RawDevice, data: *mut u8, offset: u8, len: u16) -> c_int;
    fn rtlsdr_set_center_freq(dev: *mut RawDevice, freq: u32) -> c_int;
    fn rtlsdr_set_freq_correction(dev: *mut RawDevice, ppm: c_int) -> c_int;
    fn rtlsdr_get_tuner_type(dev: *mut RawDevice) -> c_int;
    fn rtlsdr_get_tuner_gains(dev: *mut RawDevice, gains: *mut c_int) -> c_int;
    fn rtlsdr_set_tuner_gain(dev: *mut RawDevice, gain: c_int) -> c_int;
    fn rtlsdr_set_tuner_bandwidth(dev: *mut RawDevice, bw: u32) -> c_int;
    fn rtlsdr_set_tuner_gain_mode(dev: *mut RawDevice, manual: c_int) -> c_int;
    fn rtlsdr_set_sample_rate(dev: *mut RawDevice, rate: u32) -> c_int;
    fn rtlsdr_get_sample_rate(dev: *mut RawDevice) -> u32;
    fn rtlsdr_set_testmode(dev: *mut RawDevice, on: c_int) -> c_int;
    fn rtlsdr_set_agc_mode(dev: *mut RawDevice, on: c_int) -> c_int;
    fn rtlsdr_set_direct_sampling(dev: *mut RawDevice, on: c_int) -> c_int;
    fn rtlsdr_set_offset_tuning(dev: *mut RawDevice, on: c_int) -> c_int;
    fn rtlsdr_reset_buffer(dev: *mut RawDevice) -> c_int;
    fn rtlsdr_read_async(
        dev: *mut RawDevice,
        cb: RawCallback,
        ctx: *mut c_void,
        buf_num: u32,
        buf_len: u32,
    ) -> c_int;
    fn rtlsdr_cancel_async(dev: *mut RawDevice) -> c_int;
    fn rtlsdr_set_bias_tee(dev: *mut RawDevice, on: c_int) -> c_int;
}

/// Maps a value returned by `rtlsdr_open`: the library's `-1` and `-ENOMEM`, or a libusb error.
fn open_code(code: c_int) -> LibCode {
    match code {
        -1 => LibCode::Failed,
        -3 => LibCode::Access,
        -4 => LibCode::NoDevice,
        -5 => LibCode::NotFound,
        -6 => LibCode::Busy,
        -7 => LibCode::Timeout,
        other => LibCode::Unknown(other),
    }
}

/// Maps a value returned by any other call: the library's `-1`, `-2` and `-EINVAL`.
fn call_code(code: c_int) -> LibCode {
    match code {
        -1 => LibCode::Failed,
        -2 => LibCode::Refused,
        c if c == -EINVAL => LibCode::InvalidValue,
        other => LibCode::Unknown(other),
    }
}

fn check(call: &'static str, code: c_int) -> LibResult<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(LibError::new(call, call_code(code)))
    }
}

/// Three zeroed string buffers, one byte longer than the header asks so a terminating NUL stays.
type StringBuffers = [[u8; USB_STRING_BYTES + 1]; 3];

fn strings_of(buffers: &StringBuffers) -> UsbStrings {
    let text = |buffer: &[u8]| {
        CStr::from_bytes_until_nul(buffer)
            .map(|s| clean_text(&s.to_string_lossy()))
            .unwrap_or_default()
    };
    UsbStrings {
        manufacturer: text(&buffers[0]),
        product: text(&buffers[1]),
        serial: text(&buffers[2]),
    }
}

/// The installed librtlsdr.
pub(crate) struct NativeLibrary;

impl RtlLibrary for NativeLibrary {
    type Unit = NativeUnit;

    fn device_count(&self) -> u32 {
        // SAFETY: no argument; the library enumerates with its own libusb context.
        unsafe { rtlsdr_get_device_count() }
    }

    fn usb_strings(&self, index: u32) -> LibResult<UsbStrings> {
        let mut buffers: StringBuffers = [[0; USB_STRING_BYTES + 1]; 3];
        let [m, p, s] = &mut buffers;
        // SAFETY: each buffer holds 257 bytes; the library writes at most 256 into each.
        let code = unsafe {
            rtlsdr_get_device_usb_strings(
                index,
                m.as_mut_ptr().cast(),
                p.as_mut_ptr().cast(),
                s.as_mut_ptr().cast(),
            )
        };
        if code != 0 {
            return Err(LibError::new(
                "rtlsdr_get_device_usb_strings",
                open_code(code),
            ));
        }
        Ok(strings_of(&buffers))
    }

    fn open(&self, index: u32) -> LibResult<NativeUnit> {
        let mut raw: *mut RawDevice = ptr::null_mut();
        // SAFETY: `raw` is a valid out-pointer; the library writes the handle only on success.
        let code = unsafe { rtlsdr_open(&raw mut raw, index) };
        if code != 0 {
            return Err(LibError::new("rtlsdr_open", open_code(code)));
        }
        let raw = NonNull::new(raw).ok_or(LibError::new("rtlsdr_open", LibCode::Failed))?;
        Ok(NativeUnit {
            raw: Handle(raw),
            stream: None,
        })
    }
}

/// The library handle, movable to the stream thread.
#[derive(Clone, Copy)]
struct Handle(NonNull<RawDevice>);

// The driver serializes control calls (`&mut self`); the stream thread only runs the read loop, and
// the callback and the stopping thread only cancel it, as the library's tools do
// (`docs/hardware/rtl-sdr.md#thread-safety`); the handle is closed after the thread is joined.
// SAFETY: librtlsdr lets a handle be driven from any thread under the use described above.
unsafe impl Send for Handle {}
// SAFETY: as above; `Handle` is a plain pointer with no state of its own.
unsafe impl Sync for Handle {}

impl Handle {
    fn as_ptr(self) -> *mut RawDevice {
        self.0.as_ptr()
    }
}

/// State shared by the stream thread, its callback and the unit.
struct StreamContext {
    sink: Arc<dyn TransferSink>,
    /// The handle to cancel from the callback; `None` in the tests of the callback path.
    handle: Option<Handle>,
    /// Set by `stop_rx`: the next callback cancels the read loop.
    stop: AtomicBool,
    /// Set when the callback asked the library to stop (sink refusal, fault or stop).
    cancel_requested: AtomicBool,
}

impl StreamContext {
    fn cancel(&self) {
        self.cancel_requested.store(true, Ordering::Release);
        if let Some(handle) = self.handle {
            // SAFETY: the handle is open while the stream thread runs (it is joined before the
            // unit closes it); cancelling from the callback is what the library's tools do.
            let _ = unsafe { rtlsdr_cancel_async(handle.as_ptr()) };
        }
    }
}

/// A running stream: its thread and the flag the thread clears when the read loop ends.
struct Running {
    thread: JoinHandle<()>,
    context: Arc<StreamContext>,
    active: Arc<AtomicBool>,
}

/// An open unit: owns the library handle and the stream thread.
pub(crate) struct NativeUnit {
    raw: Handle,
    stream: Option<Running>,
}

impl NativeUnit {
    fn raw(&self) -> *mut RawDevice {
        self.raw.as_ptr()
    }

    fn set_int(
        &mut self,
        call: &'static str,
        // SAFETY: only the setters of the extern block above that take one `int` are passed here.
        f: unsafe extern "C" fn(*mut RawDevice, c_int) -> c_int,
        value: c_int,
    ) -> LibResult<()> {
        // SAFETY: `raw` is an open handle owned by this unit; the setters take a plain integer.
        check(call, unsafe { f(self.raw(), value) })
    }

    fn set_u32(
        &mut self,
        call: &'static str,
        // SAFETY: only the setters of the extern block above that take one `uint32_t` are passed.
        f: unsafe extern "C" fn(*mut RawDevice, u32) -> c_int,
        value: u32,
    ) -> LibResult<()> {
        // SAFETY: `raw` is an open handle owned by this unit; the setters take a plain integer.
        check(call, unsafe { f(self.raw(), value) })
    }
}

impl RtlUnit for NativeUnit {
    fn usb_strings(&mut self) -> LibResult<UsbStrings> {
        let mut buffers: StringBuffers = [[0; USB_STRING_BYTES + 1]; 3];
        let [m, p, s] = &mut buffers;
        // SAFETY: open handle; each buffer holds 257 bytes and the library writes at most 256.
        let code = unsafe {
            rtlsdr_get_usb_strings(
                self.raw(),
                m.as_mut_ptr().cast(),
                p.as_mut_ptr().cast(),
                s.as_mut_ptr().cast(),
            )
        };
        check("rtlsdr_get_usb_strings", code)?;
        Ok(strings_of(&buffers))
    }

    fn eeprom_byte(&mut self, offset: u8) -> LibResult<u8> {
        let mut value = 0u8;
        // SAFETY: open handle; the library writes exactly `len` (1) byte into `value`. It returns
        // the result of its last read (a byte count) on success and a negative value on failure.
        let code = unsafe { rtlsdr_read_eeprom(self.raw(), &raw mut value, offset, 1) };
        if code < 0 {
            return Err(LibError::new("rtlsdr_read_eeprom", call_code(code)));
        }
        Ok(value)
    }

    fn tuner(&mut self) -> Tuner {
        // SAFETY: open handle; the call reads one field.
        match unsafe { rtlsdr_get_tuner_type(self.raw()) } {
            1 => Tuner::E4000,
            2 => Tuner::Fc0012,
            3 => Tuner::Fc0013,
            4 => Tuner::Fc2580,
            5 => Tuner::R820t,
            6 => Tuner::R828d,
            _ => Tuner::Unknown,
        }
    }

    fn tuner_gains(&mut self) -> LibResult<Vec<i32>> {
        // SAFETY: open handle; with a null buffer the library only returns the count.
        let count = unsafe { rtlsdr_get_tuner_gains(self.raw(), ptr::null_mut()) };
        if count <= 0 {
            return Err(LibError::new("rtlsdr_get_tuner_gains", call_code(count)));
        }
        let count = usize::try_from(count).unwrap_or(0).min(MAX_GAINS);
        let mut gains = vec![0 as c_int; MAX_GAINS];
        // SAFETY: the buffer holds `MAX_GAINS` values, at least as many as the count above (the
        // tables are fixed per tuner); the library writes its table and returns its length.
        let filled = unsafe { rtlsdr_get_tuner_gains(self.raw(), gains.as_mut_ptr()) };
        if filled <= 0 {
            return Err(LibError::new("rtlsdr_get_tuner_gains", call_code(filled)));
        }
        gains.truncate(usize::try_from(filled).unwrap_or(0).min(count));
        Ok(gains)
    }

    fn set_sample_rate(&mut self, rate: u32) -> LibResult<()> {
        self.set_u32("rtlsdr_set_sample_rate", rtlsdr_set_sample_rate, rate)
    }

    fn sample_rate(&mut self) -> u32 {
        // SAFETY: open handle; the call reads one field.
        unsafe { rtlsdr_get_sample_rate(self.raw()) }
    }

    fn set_center_freq(&mut self, hz: u32) -> LibResult<()> {
        self.set_u32("rtlsdr_set_center_freq", rtlsdr_set_center_freq, hz)
    }

    fn set_freq_correction(&mut self, ppm: i32) -> LibResult<()> {
        // SAFETY: open handle; the correction is a plain integer.
        let code = unsafe { rtlsdr_set_freq_correction(self.raw(), ppm) };
        // `-2`: the correction is already the requested one (nothing was written).
        if code == -2 {
            return Ok(());
        }
        check("rtlsdr_set_freq_correction", code)
    }

    fn set_tuner_bandwidth(&mut self, hz: u32) -> LibResult<()> {
        self.set_u32("rtlsdr_set_tuner_bandwidth", rtlsdr_set_tuner_bandwidth, hz)
    }

    fn set_tuner_gain_mode(&mut self, manual: bool) -> LibResult<()> {
        self.set_int(
            "rtlsdr_set_tuner_gain_mode",
            rtlsdr_set_tuner_gain_mode,
            c_int::from(manual),
        )
    }

    fn set_tuner_gain(&mut self, tenths_db: i32) -> LibResult<()> {
        self.set_int("rtlsdr_set_tuner_gain", rtlsdr_set_tuner_gain, tenths_db)
    }

    fn set_rtl_agc(&mut self, enabled: bool) -> LibResult<()> {
        self.set_int(
            "rtlsdr_set_agc_mode",
            rtlsdr_set_agc_mode,
            c_int::from(enabled),
        )
    }

    fn set_bias_tee(&mut self, enabled: bool) -> LibResult<()> {
        self.set_int(
            "rtlsdr_set_bias_tee",
            rtlsdr_set_bias_tee,
            c_int::from(enabled),
        )
    }

    fn set_direct_sampling(&mut self, mode: DirectSampling) -> LibResult<()> {
        let value = match mode {
            DirectSampling::Off => 0,
            DirectSampling::IBranch => 1,
            DirectSampling::QBranch => 2,
        };
        self.set_int(
            "rtlsdr_set_direct_sampling",
            rtlsdr_set_direct_sampling,
            value,
        )
    }

    fn set_offset_tuning(&mut self, enabled: bool) -> LibResult<()> {
        self.set_int(
            "rtlsdr_set_offset_tuning",
            rtlsdr_set_offset_tuning,
            c_int::from(enabled),
        )
    }

    fn set_test_mode(&mut self, enabled: bool) -> LibResult<()> {
        self.set_int(
            "rtlsdr_set_testmode",
            rtlsdr_set_testmode,
            c_int::from(enabled),
        )
    }

    fn reset_buffer(&mut self) -> LibResult<()> {
        // SAFETY: open handle, no stream running (the driver resets before it starts one).
        check("rtlsdr_reset_buffer", unsafe {
            rtlsdr_reset_buffer(self.raw())
        })
    }

    fn start_rx(&mut self, sink: Arc<dyn TransferSink>) -> LibResult<()> {
        // A stream that ended on the library side is joined first, so its context is released only
        // after its thread is gone.
        self.stop_rx()?;
        let context = Arc::new(StreamContext {
            sink,
            handle: Some(self.raw),
            stop: AtomicBool::new(false),
            cancel_requested: AtomicBool::new(false),
        });
        let active = Arc::new(AtomicBool::new(true));
        let thread = {
            let context = Arc::clone(&context);
            let active = Arc::clone(&active);
            let handle = self.raw;
            thread::Builder::new()
                .name("swr-rtlsdr-rx".to_owned())
                .spawn(move || {
                    let ctx = Arc::as_ptr(&context).cast_mut().cast::<c_void>();
                    // SAFETY: open handle (joined before close); `ctx` points to the context,
                    // which this thread keeps alive until the read loop has returned, so no
                    // callback can see it released. The call blocks until the loop ends.
                    let _ = unsafe {
                        rtlsdr_read_async(
                            handle.as_ptr(),
                            rx_callback,
                            ctx,
                            TRANSFERS,
                            TRANSFER_BYTES,
                        )
                    };
                    active.store(false, Ordering::Release);
                    drop(context);
                })
                .map_err(|_| LibError::new("rtlsdr_read_async", LibCode::Thread))?
        };
        self.stream = Some(Running {
            thread,
            context,
            active,
        });
        Ok(())
    }

    fn stop_rx(&mut self) -> LibResult<()> {
        let Some(running) = self.stream.take() else {
            return Ok(());
        };
        running.context.stop.store(true, Ordering::Release);
        // `rtlsdr_cancel_async` only acts once the loop runs, and the loop notices it within its
        // one-second event timeout: ask until the thread leaves the loop.
        while running.active.load(Ordering::Acquire) {
            // SAFETY: open handle; the call sets two fields that the read loop polls.
            let _ = unsafe { rtlsdr_cancel_async(self.raw()) };
            thread::sleep(CANCEL_RETRY);
        }
        let _ = running.thread.join();
        Ok(())
    }

    fn is_streaming(&self) -> bool {
        self.stream
            .as_ref()
            .is_some_and(|s| s.active.load(Ordering::Acquire))
    }

    fn probe(&self) -> Box<dyn StreamProbe> {
        let active = self.stream.as_ref().map_or_else(
            || Arc::new(AtomicBool::new(false)),
            |s| Arc::clone(&s.active),
        );
        Box::new(NativeProbe(active))
    }
}

impl Drop for NativeUnit {
    fn drop(&mut self) {
        let _ = self.stop_rx();
        // SAFETY: the handle is open, owned by this unit and not used after this call; the stream
        // thread was joined above, so the library's wait for the read loop returns at once.
        let _ = unsafe { rtlsdr_close(self.raw()) };
    }
}

/// Whether the stream thread is still in the read loop.
struct NativeProbe(Arc<AtomicBool>);

impl StreamProbe for NativeProbe {
    fn is_streaming(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// The samples of a buffer; `None` for a null buffer or an odd byte count.
///
/// # Safety
///
/// `buf` points to `len` bytes that stay valid during the callback (the library's transfer
/// buffer).
// SAFETY: the only caller, `rx_callback`, passes the buffer the library handed to it.
unsafe fn samples_of<'a>(buf: *const c_uchar, len: u32) -> Option<&'a [Cu8]> {
    if buf.is_null() || !len.is_multiple_of(2) {
        return None;
    }
    let count = usize::try_from(len / 2).ok()?;
    let data = buf.cast::<Cu8>();
    // SAFETY: non-null, `Cu8` is two `u8` (`repr(C)`, alignment 1), the buffer holds `len` bytes
    // of interleaved I/Q pairs; valid per the function contract.
    Some(unsafe { slice::from_raw_parts(data, count) })
}

/// The library callback (acquisition context, the stream thread). Never unwinds into C: a panic
/// faults the stream and cancels the read loop.
extern "C" fn rx_callback(buf: *mut c_uchar, len: u32, ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is the context of `start_rx`, kept alive by the stream thread until the read
    // loop (the only caller of this callback) has returned.
    let context: &StreamContext = unsafe { &*ctx.cast_const().cast::<StreamContext>() };
    if context.stop.load(Ordering::Acquire) {
        context.cancel();
        return;
    }
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the library's transfer buffer holds `len` bytes during the call.
        let Some(samples) = (unsafe { samples_of(buf, len) }) else {
            context.sink.on_panic();
            return false;
        };
        context.sink.on_transfer(samples)
    }));
    match outcome {
        Ok(true) => {}
        Ok(false) => context.cancel(),
        Err(_) => {
            context.sink.on_panic();
            context.cancel();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::AtomicUsize;

    use super::*;

    #[derive(Default)]
    struct Recorder {
        samples: AtomicUsize,
        first: Mutex<Option<(u8, u8)>>,
        panicked: AtomicBool,
        explode: AtomicBool,
        refuse: AtomicBool,
    }

    impl TransferSink for Recorder {
        fn on_transfer(&self, samples: &[Cu8]) -> bool {
            assert!(!self.explode.load(Ordering::Relaxed), "planted panic");
            self.samples.fetch_add(samples.len(), Ordering::Relaxed);
            *self
                .first
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) =
                samples.first().map(|s| (s.i, s.q));
            !self.refuse.load(Ordering::Relaxed)
        }

        fn on_panic(&self) {
            self.panicked.store(true, Ordering::Relaxed);
        }
    }

    fn context(recorder: &Arc<Recorder>) -> StreamContext {
        StreamContext {
            sink: recorder.clone(),
            handle: None,
            stop: AtomicBool::new(false),
            cancel_requested: AtomicBool::new(false),
        }
    }

    fn call(context: &StreamContext, bytes: &mut [u8], len: u32) {
        rx_callback(
            bytes.as_mut_ptr(),
            len,
            ptr::from_ref(context).cast_mut().cast(),
        );
    }

    #[test]
    fn the_sample_layout_is_two_bytes() {
        assert_eq!(size_of::<Cu8>(), 2);
        assert_eq!(align_of::<Cu8>(), 1);
        assert_eq!(TRANSFER_BYTES % 16_384, 0);
    }

    /// Exercises the `unsafe` code of the callback path (the context and slice casts) without the
    /// device: the callback is called as the library calls it.
    #[test]
    fn the_callback_hands_pairs_to_the_sink() {
        let recorder = Arc::new(Recorder::default());
        let context = context(&recorder);
        let mut bytes = [10u8, 20, 30, 40, 50, 60];
        call(&context, &mut bytes, 6);
        assert_eq!(recorder.samples.load(Ordering::Relaxed), 3);
        assert_eq!(
            *recorder
                .first
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            Some((10, 20))
        );
        assert!(!context.cancel_requested.load(Ordering::Relaxed));

        recorder.refuse.store(true, Ordering::Relaxed);
        call(&context, &mut bytes, 6);
        assert!(
            context.cancel_requested.swap(false, Ordering::Relaxed),
            "a refusing sink cancels the read loop"
        );
    }

    #[test]
    fn a_panic_a_bad_buffer_or_a_stop_cancels_without_unwinding() {
        let recorder = Arc::new(Recorder::default());
        let context = context(&recorder);
        let mut bytes = [1u8; 4];
        recorder.explode.store(true, Ordering::Relaxed);
        call(&context, &mut bytes, 4);
        assert!(recorder.panicked.swap(false, Ordering::Relaxed));
        assert!(context.cancel_requested.swap(false, Ordering::Relaxed));

        recorder.explode.store(false, Ordering::Relaxed);
        call(&context, &mut bytes, 3);
        assert!(
            recorder.panicked.swap(false, Ordering::Relaxed),
            "odd length"
        );
        assert!(context.cancel_requested.swap(false, Ordering::Relaxed));
        rx_callback(
            ptr::null_mut(),
            4,
            ptr::from_ref(&context).cast_mut().cast(),
        );
        assert!(
            recorder.panicked.swap(false, Ordering::Relaxed),
            "null buffer"
        );
        rx_callback(bytes.as_mut_ptr(), 4, ptr::null_mut());

        context.stop.store(true, Ordering::Relaxed);
        call(&context, &mut bytes, 4);
        assert!(context.cancel_requested.load(Ordering::Relaxed));
        assert_eq!(recorder.samples.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn return_values_map_to_the_documented_meanings() {
        assert_eq!(open_code(-1), LibCode::Failed);
        assert_eq!(open_code(-3), LibCode::Access);
        assert_eq!(open_code(-6), LibCode::Busy);
        assert_eq!(open_code(-12), LibCode::Unknown(-12));
        assert_eq!(call_code(-2), LibCode::Refused);
        assert_eq!(call_code(-EINVAL), LibCode::InvalidValue);
        assert_eq!(call_code(-3), LibCode::Unknown(-3));
        assert!(check("rtlsdr_set_center_freq", 0).is_ok());
    }

    #[test]
    fn library_strings_are_bounded_and_cleaned() {
        let mut buffers: StringBuffers = [[0; USB_STRING_BYTES + 1]; 3];
        buffers[0][..7].copy_from_slice(b"Realtek");
        buffers[1][..USB_STRING_BYTES].fill(b'x');
        buffers[2][..4].copy_from_slice(b"00\n1");
        let strings = strings_of(&buffers);
        assert_eq!(strings.manufacturer, "Realtek");
        assert_eq!(strings.product.len(), super::super::model::MAX_TEXT);
        assert_eq!(strings.serial, "001");
    }

    /// Calls the library without a unit: enumeration works (and finds no unit, or the units
    /// plugged into the machine running the test); an index past the list does not open.
    #[test]
    fn the_installed_library_enumerates() {
        let count = NativeLibrary.device_count();
        assert_eq!(
            NativeLibrary.open(count + 100).err().map(|e| e.code),
            Some(LibCode::Failed)
        );
        // Release V1.4.0 answers an index past the list with success and empty strings (its
        // `libusb_init` result replaces the "not found" value); the driver only asks for indices
        // below the count it just read.
        assert!(
            NativeLibrary
                .usb_strings(count + 100)
                .is_ok_and(|s| s.serial.is_empty() && s.product.is_empty())
                || NativeLibrary.usb_strings(count + 100).is_err()
        );
    }
}
