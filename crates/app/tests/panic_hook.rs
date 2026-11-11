// SPDX-License-Identifier: GPL-3.0-or-later

//! The panic hook records an error event with location and message before the process goes on.
//! This file is its own test process, so replacing the global hook affects nothing else.

#[path = "../src/panic_hook.rs"]
mod panic_hook;

use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl io::Write for Capture {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Ok(mut bytes) = self.0.lock() {
            bytes.extend_from_slice(buf);
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
    type Writer = Capture;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

#[test]
fn panic_is_recorded_as_an_error_event() {
    let capture = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(capture.clone())
        .with_ansi(false)
        .finish();
    panic_hook::install();
    let result = tracing::subscriber::with_default(subscriber, || {
        panic::catch_unwind(AssertUnwindSafe(|| {
            panic!("deliberate test panic");
        }))
    });
    assert!(result.is_err());
    let log = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("ERROR"), "{log}");
    assert!(log.contains("deliberate test panic"), "{log}");
    assert!(log.contains("panic_hook.rs"), "{log}");
}
