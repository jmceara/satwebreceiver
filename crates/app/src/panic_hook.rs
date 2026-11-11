// SPDX-License-Identifier: GPL-3.0-or-later

//! Last-resort panic handling: no failure is silent.
//!
//! The hook only records the panic as an error event and then delegates to the previous hook
//! (which prints to standard error). It does not try to continue execution.

use std::panic::{self, PanicHookInfo};

/// Installs the hook. Called first in the composition root.
pub fn install() {
    let previous = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        record(info);
        previous(info);
    }));
}

fn record(info: &PanicHookInfo<'_>) {
    let location = info.location().map_or_else(
        || "unknown location".to_owned(),
        |l| format!("{}:{}:{}", l.file(), l.line(), l.column()),
    );
    let message = if let Some(text) = info.payload().downcast_ref::<&str>() {
        (*text).to_owned()
    } else if let Some(text) = info.payload().downcast_ref::<String>() {
        text.clone()
    } else {
        "non-text panic payload".to_owned()
    };
    let thread = std::thread::current();
    swr_logging::system!(
        error,
        thread = thread.name().unwrap_or("unnamed"),
        location,
        message,
        "panic"
    );
}
