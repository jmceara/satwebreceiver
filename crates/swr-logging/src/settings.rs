// SPDX-License-Identifier: GPL-3.0-or-later

//! Logging settings, built by the composition root.

use std::path::PathBuf;

use tracing::Level;

use crate::Category;

/// Smallest file size accepted; keeps a rotated file larger than any single entry.
pub const MIN_FILE_BYTES: u64 = 4096;

/// Settings of the logging system. The defaults bound the log storage to
/// `max_file_bytes * max_files` (5 MiB * 5 = 25 MiB).
#[derive(Debug, Clone)]
pub struct LogSettings {
    /// Global minimum level.
    pub level: Level,
    /// Minimum level per category, overriding the global one.
    pub category_levels: Vec<(Category, Level)>,
    /// Write human-readable lines to the console.
    pub console: bool,
    /// Directory of the log files; `None` disables file output.
    pub directory: Option<PathBuf>,
    /// Size at which the current file is rotated (at least [`MIN_FILE_BYTES`]).
    pub max_file_bytes: u64,
    /// Files kept, the current one included (at least 1).
    pub max_files: usize,
    /// Capacity of the recent-entries buffer.
    pub buffer_capacity: usize,
    /// Capacity of the queue between the callers and the writer thread.
    pub queue_capacity: usize,
}

impl Default for LogSettings {
    fn default() -> Self {
        Self {
            level: Level::INFO,
            category_levels: Vec::new(),
            console: true,
            directory: None,
            max_file_bytes: 5 * 1024 * 1024,
            max_files: 5,
            buffer_capacity: 1000,
            queue_capacity: 1024,
        }
    }
}

impl LogSettings {
    /// Minimum level that applies to `category`.
    #[must_use]
    pub fn level_for(&self, category: Category) -> Level {
        self.category_levels
            .iter()
            .rev()
            .find(|(c, _)| *c == category)
            .map_or(self.level, |(_, level)| *level)
    }

    /// The most verbose level of any category: events above it can be skipped early.
    #[must_use]
    pub fn most_verbose(&self) -> Level {
        Category::ALL
            .into_iter()
            .map(|c| self.level_for(c))
            .max()
            .unwrap_or(self.level)
    }

    pub(crate) fn sanitized(mut self) -> Self {
        self.max_file_bytes = self.max_file_bytes.max(MIN_FILE_BYTES);
        self.max_files = self.max_files.max(1);
        self.buffer_capacity = self.buffer_capacity.max(1);
        self.queue_capacity = self.queue_capacity.max(1);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_override_wins_over_global() {
        let settings = LogSettings {
            level: Level::WARN,
            category_levels: vec![(Category::Sdr, Level::DEBUG)],
            ..LogSettings::default()
        };
        assert_eq!(settings.level_for(Category::Sdr), Level::DEBUG);
        assert_eq!(settings.level_for(Category::Storage), Level::WARN);
        assert_eq!(settings.most_verbose(), Level::DEBUG);
    }

    #[test]
    fn limits_are_clamped() {
        let s = LogSettings {
            max_file_bytes: 1,
            max_files: 0,
            buffer_capacity: 0,
            queue_capacity: 0,
            ..LogSettings::default()
        }
        .sanitized();
        assert_eq!((s.max_file_bytes, s.max_files), (MIN_FILE_BYTES, 1));
        assert_eq!((s.buffer_capacity, s.queue_capacity), (1, 1));
    }
}
