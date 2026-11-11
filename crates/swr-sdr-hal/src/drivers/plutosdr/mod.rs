// SPDX-License-Identifier: GPL-3.0-or-later

//! `PlutoSDR` driver. Compiled only with the `driver-plutosdr` feature; implemented by task 043.
//!
//! Native library: libiio (LGPL-2.1-or-later, always linked dynamically). Bindings go to `ffi`, behind a library seam with a mock.
//! Rules: `docs/modules/swr-sdr-hal.md` (FFI isolation, library seam, linking policy).

use crate::contract::DriverEntryPoint;

/// Entry point handed to the registry; `None` until the driver is implemented.
#[cfg_attr(not(feature = "driver-plutosdr"), allow(dead_code))] // read only with the feature
pub(crate) const ENTRY_POINT: Option<DriverEntryPoint> = None;
