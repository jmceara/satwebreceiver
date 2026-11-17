// SPDX-License-Identifier: GPL-3.0-or-later

//! `storage` section (tasks 233, 087 and 171): where the received products are written, how much
//! free space the volume must keep, and the retention policies with the interval of their
//! scheduled evaluation.
//!
//! The data root is `general.dataDir` (restart required, and a change never moves files); the
//! products directory is resolved against it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::retention::{DEFAULT_RETENTION_INTERVAL_MINUTES, RetentionPolicy};

/// Default products directory: relative to the data directory (the location the product store
/// has always used).
pub const DEFAULT_PRODUCTS_DIR: &str = "products";
/// Default minimum free space of the volume that holds the products, in MiB: below it the
/// product store refuses new products (task 087).
pub const DEFAULT_MIN_FREE_MIB: u64 = 512;
/// Largest accepted minimum free space, in MiB (1 PiB: a bound for the arithmetic, not a goal).
pub const MAX_MIN_FREE_MIB: u64 = 1 << 30;

/// `storage` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Storage {
    /// Directory of the received products: absolute, or relative to the data directory.
    pub products_dir: PathBuf,
    /// Minimum free space of the volume of the products, in MiB; `0` turns the guard off.
    pub min_free_mib: u64,
    /// Retention policies by identifier (task 171); empty: nothing is ever deleted.
    pub retention_policies: BTreeMap<String, RetentionPolicy>,
    /// Interval of the scheduled evaluation of the enabled policies, in minutes.
    pub retention_interval_minutes: u64,
}

impl Default for Storage {
    fn default() -> Self {
        Self {
            products_dir: PathBuf::from(DEFAULT_PRODUCTS_DIR),
            min_free_mib: DEFAULT_MIN_FREE_MIB,
            retention_policies: BTreeMap::new(),
            retention_interval_minutes: DEFAULT_RETENTION_INTERVAL_MINUTES,
        }
    }
}

impl Storage {
    /// The products directory, absolute when `data_dir` is: `products_dir` itself when it is
    /// absolute, otherwise inside `data_dir`.
    #[must_use]
    pub fn resolved_products_dir(&self, data_dir: &Path) -> PathBuf {
        data_dir.join(&self.products_dir)
    }

    /// The minimum free space in octets.
    #[must_use]
    pub fn min_free_bytes(&self) -> u64 {
        self.min_free_mib.saturating_mul(1 << 20)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_written_with_its_keys_and_stays_in_the_data_directory() {
        assert_eq!(
            serde_json::to_value(Storage::default()).unwrap(),
            serde_json::json!({
                "productsDir": "products", "minFreeMib": 512,
                "retentionPolicies": {}, "retentionIntervalMinutes": 60
            })
        );
        let data = Path::new("/srv/swr");
        assert_eq!(
            Storage::default().resolved_products_dir(data),
            data.join("products")
        );
        assert_eq!(Storage::default().min_free_bytes(), 512 << 20);
    }

    #[test]
    fn an_absolute_directory_replaces_the_data_directory() {
        let absolute = std::env::temp_dir().join("swr-products");
        let storage = Storage {
            products_dir: absolute.clone(),
            ..Storage::default()
        };
        assert_eq!(storage.resolved_products_dir(Path::new("data")), absolute);
    }

    #[test]
    fn the_largest_minimum_does_not_overflow() {
        let storage = Storage {
            min_free_mib: u64::MAX,
            ..Storage::default()
        };
        assert_eq!(storage.min_free_bytes(), u64::MAX);
    }
}
