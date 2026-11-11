// SPDX-License-Identifier: GPL-3.0-or-later

//! Configuration Manager (layer 1).
//!
//! Exclusive resource: the `satwebreceiver.json` file (the only reader and writer).
//!
//! Delivered so far: read-only loading of the General and Network sections with defaults,
//! environment and command-line overrides, and origin tracking. The complete schema, validation
//! rules, writing, recovery and backup belong to later tasks.

mod error;
mod loader;
mod settings;

pub use error::{ConfigError, ERROR_CODES};
pub use loader::{
    CommandLine, ENV_PREFIX, Environment, LoadInput, Locations, MAX_FILE_BYTES, SCHEMA_VERSION,
    env_names, load, locate, read_file,
};
pub use settings::{
    DEFAULT_CONFIG_FILE, DEFAULT_DATA_DIR, DEFAULT_PORT, General, Loaded, LogLevel, Network, Note,
    Origin, Settings, Severity,
};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-config",
        "Configuration Manager",
        1,
        StandardState::Available,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_available() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-config");
        assert_eq!(d.layer(), 1);
        assert_eq!(d.state(), &StandardState::Available);
    }
}
