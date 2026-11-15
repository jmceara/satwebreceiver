// SPDX-License-Identifier: GPL-3.0-or-later

//! `storage` section (task 233): where the received products are written. Retention and storage
//! limits join it with the tasks that implement them.

use std::path::{Path, PathBuf};

use serde::Serialize;

/// Default products directory: relative to the data directory (the location the product store
/// has always used).
pub const DEFAULT_PRODUCTS_DIR: &str = "products";

/// `storage` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Storage {
    /// Directory of the received products: absolute, or relative to the data directory.
    pub products_dir: PathBuf,
}

impl Default for Storage {
    fn default() -> Self {
        Self {
            products_dir: PathBuf::from(DEFAULT_PRODUCTS_DIR),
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_written_with_its_key_and_stays_in_the_data_directory() {
        assert_eq!(
            serde_json::to_value(Storage::default()).unwrap(),
            serde_json::json!({ "productsDir": "products" })
        );
        let data = Path::new("/srv/swr");
        assert_eq!(
            Storage::default().resolved_products_dir(data),
            data.join("products")
        );
    }

    #[test]
    fn an_absolute_directory_replaces_the_data_directory() {
        let absolute = std::env::temp_dir().join("swr-products");
        let storage = Storage {
            products_dir: absolute.clone(),
        };
        assert_eq!(storage.resolved_products_dir(Path::new("data")), absolute);
    }
}
