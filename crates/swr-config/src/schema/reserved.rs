// SPDX-License-Identifier: GPL-3.0-or-later

//! Sections whose consumer is not implemented yet. Each is an empty object until the task that
//! implements its consumer adds options to it (no option is added ahead of its feature).

use serde::Serialize;

macro_rules! reserved_section {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
        pub struct $name {}
    )*};
}

reserved_section!(
    /// `interface` section (web interface defaults).
    Interface,
    /// `security` section (authentication and sessions; never secrets).
    Security,
    /// `sdr` section (receivers and their parameters).
    Sdr,
    /// `satellites` section (satellite profiles).
    Satellites,
    /// `antenna` section (station and antenna alignment).
    Antenna,
    /// `pipelines` section (reception pipelines).
    Pipelines,
    /// `processing` section (decoding and image processing).
    Processing,
    /// `storage` section (retention and storage limits).
    Storage,
    /// `images` section (image products).
    Images,
    /// `monitoring` section (system monitor).
    Monitoring,
    /// `plugins` section (plugin settings).
    Plugins,
);
