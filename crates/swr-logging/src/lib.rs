// SPDX-License-Identifier: GPL-3.0-or-later

//! Logging (layer 1).
//!
//! Exclusive resource: the log files and the subscriber that stores log records.
//!
//! Built on `tracing`: every event has a level and one of the twelve [`Category`] values, goes to
//! the console and to size-rotated JSON Lines files through a dedicated writer, and the latest
//! entries are kept in a bounded [`RecentBuffer`]. Callers are never delayed: when the writer
//! queue is full the entry is dropped and counted.

mod buffer;
mod category;
mod error;
mod layer;
mod macros;
pub mod query;
mod settings;
mod writer;

#[doc(hidden)]
pub use tracing as __tracing;

pub use buffer::{
    Entry, MAX_FIELD_CHARS, MAX_FIELDS, MAX_MESSAGE_CHARS, RecentBuffer, Subscription, TRUNCATED,
    level_from_name, level_name,
};
pub use category::Category;
pub use error::{ERROR_CODES, LoggingError};
pub use layer::{LogHandle, LogLayer, build, init};
pub use settings::{LogSettings, MIN_FILE_BYTES};
pub use writer::{FILE_STEM, console_line, json_line};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new("swr-logging", "Logging", 1, StandardState::Available)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_available() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-logging");
        assert_eq!(d.layer(), 1);
        assert_eq!(d.state(), &StandardState::Available);
    }
}
