// SPDX-License-Identifier: GPL-3.0-or-later

//! Simulated driver. Compiled only with the `driver-simulated` feature; implemented by task 046.
//!
//! No native library and therefore no `ffi` module: pure Rust, for tests and demonstration.
//! Rules: `docs/modules/swr-sdr-hal.md` (FFI isolation, library seam, linking policy).

use crate::contract::DriverEntryPoint;

/// Entry point handed to the registry; `None` until the driver is implemented.
pub(crate) const ENTRY_POINT: Option<DriverEntryPoint> = None;
