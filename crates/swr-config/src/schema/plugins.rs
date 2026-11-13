// SPDX-License-Identifier: GPL-3.0-or-later

//! `plugins` section (task 168): the settings of the internal plugins. An option is named after
//! its plugin (`goesHrit…`); the plugin declares the same parameter in its metadata
//! (`configurationParameters`).

use serde::Serialize;

/// `plugins` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plugins {
    /// GOES-R HRIT: store the LRIT files that no product handler processed, as received. Off,
    /// such files are counted and not written.
    pub goes_hrit_store_lrit_files: bool,
}

impl Default for Plugins {
    fn default() -> Self {
        Self {
            goes_hrit_store_lrit_files: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_written_with_their_keys() {
        assert_eq!(
            serde_json::to_value(Plugins::default()).unwrap(),
            serde_json::json!({ "goesHritStoreLritFiles": true })
        );
    }
}
