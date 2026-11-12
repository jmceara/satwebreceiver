// SPDX-License-Identifier: GPL-3.0-or-later

//! `sdr` section: how the device manager discovers receivers (task 037). The options of each
//! receiver are added by the tasks that open and configure devices.

use serde::Serialize;

/// Default interval between two automatic device scans, in seconds.
pub const DEFAULT_SCAN_INTERVAL_SECONDS: u64 = 3;
/// Shortest accepted scan interval, in seconds.
pub const MIN_SCAN_INTERVAL_SECONDS: u64 = 1;
/// Longest accepted scan interval, in seconds.
pub const MAX_SCAN_INTERVAL_SECONDS: u64 = 60;

/// `sdr` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sdr {
    /// Interval between two automatic scans for plugged and removed devices, in seconds
    /// ([`MIN_SCAN_INTERVAL_SECONDS`] to [`MAX_SCAN_INTERVAL_SECONDS`]).
    pub scan_interval_seconds: u64,
    /// Whether the units of the simulated driver are listed (demonstration and tests). Off by
    /// default: a simulated unit is never shown unless the operator asks for it.
    pub simulated_devices_enabled: bool,
}

impl Default for Sdr {
    fn default() -> Self {
        Self {
            scan_interval_seconds: DEFAULT_SCAN_INTERVAL_SECONDS,
            simulated_devices_enabled: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_section_is_written_in_camel_case_with_its_defaults() {
        assert_eq!(
            serde_json::to_value(Sdr::default()).unwrap(),
            serde_json::json!({ "scanIntervalSeconds": 3, "simulatedDevicesEnabled": false })
        );
        assert!(
            (MIN_SCAN_INTERVAL_SECONDS..=MAX_SCAN_INTERVAL_SECONDS)
                .contains(&DEFAULT_SCAN_INTERVAL_SECONDS)
        );
    }
}
