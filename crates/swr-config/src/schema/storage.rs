// SPDX-License-Identifier: GPL-3.0-or-later

//! `storage` section (tasks 233, 087, 171 and 255): where the received products are written, how
//! much free space the volume must keep, which kinds of product are stored, and the retention
//! policies with the interval of their scheduled evaluation.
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
/// Default interval of the automatic backup (task 030), in hours.
pub const DEFAULT_BACKUP_INTERVAL_HOURS: u64 = 24;
/// Longest interval of the automatic backup, in hours (one year).
pub const MAX_BACKUP_INTERVAL_HOURS: u64 = 8760;
/// Default number of automatic backups kept (task 030).
pub const DEFAULT_BACKUP_KEEP: u64 = 7;
/// Largest number of automatic backups kept.
pub const MAX_BACKUP_KEEP: u64 = 100;
/// Default total size of the stored weather bulletins, in MiB (task 212).
pub const DEFAULT_BULLETIN_BUDGET_MIB: u64 = 256;
/// Limits of the bulletin storage budget, in MiB (1 MiB to 64 GiB).
pub const BULLETIN_BUDGET_MIB: (u64, u64) = (1, 65_536);
/// Default days an alert bulletin is kept after its expiry.
pub const DEFAULT_BULLETIN_ALERT_GRACE_DAYS: u64 = 3;
/// Limits of the days an alert bulletin is kept after its expiry.
pub const BULLETIN_ALERT_GRACE_DAYS: (u64, u64) = (0, 90);
/// Default days a followed bulletin is kept.
pub const DEFAULT_BULLETIN_FOLLOW_DAYS: u64 = 30;
/// Limits of the days a followed bulletin is kept.
pub const BULLETIN_FOLLOW_DAYS: (u64, u64) = (1, 365);
/// Default longest life of an alert event, in days.
pub const DEFAULT_BULLETIN_MAX_EVENT_DAYS: u64 = 14;
/// Limits of the longest life of an alert event, in days.
pub const BULLETIN_MAX_EVENT_DAYS: (u64, u64) = (1, 60);
/// Entries of the follow list and of the list of dropped classes.
pub const MAX_BULLETIN_FOLLOW_ENTRIES: usize = 64;
/// Entries of the list of dropped classes.
pub const MAX_BULLETIN_DROP_ENTRIES: usize = 16;
/// Longest entry of either list, in characters.
pub const MAX_BULLETIN_ENTRY_CHARS: usize = 80;
/// Default list of dropped bulletin classes.
pub const DEFAULT_BULLETIN_DROP_CLASSES: &str = "other";
/// Longest text of the follow list, in bytes (entries and their separators).
pub const MAX_BULLETIN_FOLLOW_TEXT_BYTES: usize =
    MAX_BULLETIN_FOLLOW_ENTRIES * (MAX_BULLETIN_ENTRY_CHARS + 2);
/// Longest text of the list of dropped classes, in bytes.
pub const MAX_BULLETIN_DROP_TEXT_BYTES: usize =
    MAX_BULLETIN_DROP_ENTRIES * (MAX_BULLETIN_ENTRY_CHARS + 2);

/// Default of `textIndexEnabled` (task 376): the received text is also recorded in the search database.
pub const DEFAULT_TEXT_INDEX_ENABLED: bool = true;
/// Default seconds between two flushes of the text index buffer to the disk.
pub const DEFAULT_TEXT_INDEX_FLUSH_SECONDS: u64 = 60;
/// Limits of the flush interval, in seconds (5 s to 1 h; 0 is refused).
pub const TEXT_INDEX_FLUSH_SECONDS: (u64, u64) = (5, 3_600);
/// Default records that trigger a flush before the interval.
pub const DEFAULT_TEXT_INDEX_FLUSH_BATCH: u64 = 500;
/// Limits of the flush batch size, in records.
pub const TEXT_INDEX_FLUSH_BATCH: (u64, u64) = (1, 10_000);
/// Default capacity of the text index buffer, in records.
pub const DEFAULT_TEXT_INDEX_BUFFER_RECORDS: u64 = 2_000;
/// Limits of the buffer capacity, in records.
pub const TEXT_INDEX_BUFFER_RECORDS: (u64, u64) = (100, 200_000);
/// Default capacity of the text index buffer, in MiB.
pub const DEFAULT_TEXT_INDEX_BUFFER_MIB: u64 = 16;
/// Limits of the buffer capacity, in MiB.
pub const TEXT_INDEX_BUFFER_MIB: (u64, u64) = (1, 512);
/// Default days a bulletin stays in the text index (0 follows the bulletin retention tiers).
pub const DEFAULT_TEXT_INDEX_BULLETIN_DAYS: u64 = 30;
/// Limits of the days a bulletin stays in the text index.
pub const TEXT_INDEX_BULLETIN_DAYS: (u64, u64) = (0, 3_650);
/// Default days a DCS message stays in the text index.
pub const DEFAULT_TEXT_INDEX_DCS_DAYS: u64 = 30;
/// Limits of the days a DCS message stays in the text index.
pub const TEXT_INDEX_DCS_DAYS: (u64, u64) = (1, 3_650);
/// Default largest size of the text index database, in MiB.
pub const DEFAULT_TEXT_INDEX_MAX_MIB: u64 = 1_024;
/// Limits of the largest size of the text index database, in MiB (1 MiB to 1 TiB).
pub const TEXT_INDEX_MAX_MIB: (u64, u64) = (1, 1_048_576);

/// Default of `textIndexDcsAllPlatforms` (task 377): the messages of every platform are kept.
pub const DEFAULT_TEXT_INDEX_DCS_ALL_PLATFORMS: bool = true;
/// Longest path of the DCS platform filter file, in octets.
pub const MAX_DCS_FILTER_FILE_BYTES: usize = 1_024;

/// The entries of a comma-separated bulletin list: trimmed, empty ones skipped.
#[must_use]
pub fn bulletin_entries(text: &str) -> Vec<String> {
    text.split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `storage` section.
#[allow(clippy::struct_excessive_bools)] // each kind stored is an independent choice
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
    /// Store the satellite images only (task 255; default `true`): every other kind is dropped
    /// before it is decoded, and the `keep*` choices below are not read.
    pub keep_only_images: bool,
    /// With `keep_only_images` off: store the original files of the images. Absent from the file:
    /// the value of `plugins.goesHritStoreLritFiles` (its compatibility alias).
    pub keep_original_image_files: bool,
    /// With `keep_only_images` off: store the EMWIN text products.
    pub keep_emwin_text: bool,
    /// With `keep_only_images` off: store the EMWIN graphics (weather charts).
    pub keep_emwin_graphics: bool,
    /// With `keep_only_images` off: store the text messages and their renditions.
    pub keep_text_messages: bool,
    /// With `keep_only_images` off: store the DCS files. Absent from the file: the value of
    /// `plugins.goesHritStoreLritFiles`.
    pub keep_dcs_files: bool,
    /// With `keep_only_images` off: store the other files (unknown kinds). Absent from the file:
    /// the value of `plugins.goesHritStoreLritFiles`.
    pub keep_other_files: bool,
    /// Interval of the automatic backup of the settings and the database (task 030), in hours;
    /// `0` turns the automatic backup off.
    pub backup_interval_hours: u64,
    /// Automatic backups kept; the oldest beyond it are removed after each automatic backup.
    pub backup_keep: u64,
    /// Total size of the stored weather bulletins (compressed), in MiB (task 212).
    pub bulletin_budget_mib: u64,
    /// Days an alert bulletin is kept after its expiry (task 212).
    pub bulletin_alert_grace_days: u64,
    /// Days a followed bulletin is kept (task 212).
    pub bulletin_follow_days: u64,
    /// Longest life of an alert event, in days, whatever its VTEC end says (task 212).
    pub bulletin_max_event_days: u64,
    /// The products followed (tier B), comma-separated retention keys; an entry ending in `*`
    /// matches by prefix (task 212). Empty: none.
    pub bulletin_follow: String,
    /// The bulletin classes dropped (tier D), comma-separated (task 212).
    pub bulletin_drop_classes: String,
    /// Whether the received text (EMWIN bulletins, DCS messages) is also recorded in the search
    /// database (task 376).
    pub text_index_enabled: bool,
    /// Seconds between two flushes of the memory buffer of the text index to the disk (task 376).
    pub text_index_flush_seconds: u64,
    /// Buffered records that trigger a flush before the interval (task 376).
    pub text_index_flush_batch: u64,
    /// Capacity of the memory buffer of the text index, in records (task 376).
    pub text_index_buffer_records: u64,
    /// Capacity of the memory buffer of the text index, in MiB (task 376).
    pub text_index_buffer_mib: u64,
    /// Days a bulletin stays in the text index; 0 follows the retention tiers of the bulletin
    /// files (task 376).
    pub text_index_bulletin_days: u64,
    /// Days a DCS message stays in the text index (task 376).
    pub text_index_dcs_days: u64,
    /// Largest size of the text index database, in MiB; the oldest rows go first (task 376).
    pub text_index_max_mib: u64,
    /// Keep the GOES DCS messages of every platform; off, only those of the filter file (task 377).
    pub text_index_dcs_all_platforms: bool,
    /// The DCS platform filter file: one eight-digit hexadecimal address per line, `#` comments;
    /// a relative path is taken from the data directory; empty: no file (task 377).
    pub text_index_dcs_filter_file: String,
}

/// The kinds of product a reception stores (task 255), plugin-neutral: the composition root turns
/// them into the choice of each plugin. Satellite images are always stored.
#[allow(clippy::struct_excessive_bools)] // each kind is an independent choice
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptKinds {
    /// The original files of the images.
    pub original_image_files: bool,
    /// EMWIN text products.
    pub emwin_text: bool,
    /// EMWIN graphics.
    pub emwin_graphics: bool,
    /// Text messages and their renditions.
    pub text_messages: bool,
    /// DCS files.
    pub dcs_files: bool,
    /// Every other kind.
    pub other_files: bool,
}

impl KeptKinds {
    /// The images only.
    pub const IMAGES_ONLY: Self = Self {
        original_image_files: false,
        emwin_text: false,
        emwin_graphics: false,
        text_messages: false,
        dcs_files: false,
        other_files: false,
    };
}

impl Default for Storage {
    fn default() -> Self {
        Self {
            products_dir: PathBuf::from(DEFAULT_PRODUCTS_DIR),
            min_free_mib: DEFAULT_MIN_FREE_MIB,
            retention_policies: super::default_composite_policies(),
            retention_interval_minutes: DEFAULT_RETENTION_INTERVAL_MINUTES,
            keep_only_images: true,
            keep_original_image_files: true,
            keep_emwin_text: true,
            keep_emwin_graphics: true,
            keep_text_messages: true,
            keep_dcs_files: true,
            keep_other_files: true,
            backup_interval_hours: DEFAULT_BACKUP_INTERVAL_HOURS,
            backup_keep: DEFAULT_BACKUP_KEEP,
            bulletin_budget_mib: DEFAULT_BULLETIN_BUDGET_MIB,
            bulletin_alert_grace_days: DEFAULT_BULLETIN_ALERT_GRACE_DAYS,
            bulletin_follow_days: DEFAULT_BULLETIN_FOLLOW_DAYS,
            bulletin_max_event_days: DEFAULT_BULLETIN_MAX_EVENT_DAYS,
            bulletin_follow: String::new(),
            bulletin_drop_classes: DEFAULT_BULLETIN_DROP_CLASSES.to_owned(),
            text_index_enabled: DEFAULT_TEXT_INDEX_ENABLED,
            text_index_flush_seconds: DEFAULT_TEXT_INDEX_FLUSH_SECONDS,
            text_index_flush_batch: DEFAULT_TEXT_INDEX_FLUSH_BATCH,
            text_index_buffer_records: DEFAULT_TEXT_INDEX_BUFFER_RECORDS,
            text_index_buffer_mib: DEFAULT_TEXT_INDEX_BUFFER_MIB,
            text_index_bulletin_days: DEFAULT_TEXT_INDEX_BULLETIN_DAYS,
            text_index_dcs_days: DEFAULT_TEXT_INDEX_DCS_DAYS,
            text_index_max_mib: DEFAULT_TEXT_INDEX_MAX_MIB,
            text_index_dcs_all_platforms: DEFAULT_TEXT_INDEX_DCS_ALL_PLATFORMS,
            text_index_dcs_filter_file: String::new(),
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

    /// The kinds stored: the images only when `keep_only_images` is on (it wins over every other
    /// choice), otherwise the `keep*` choices.
    #[must_use]
    pub fn kept_kinds(&self) -> KeptKinds {
        if self.keep_only_images {
            return KeptKinds::IMAGES_ONLY;
        }
        KeptKinds {
            original_image_files: self.keep_original_image_files,
            emwin_text: self.keep_emwin_text,
            emwin_graphics: self.keep_emwin_graphics,
            text_messages: self.keep_text_messages,
            dcs_files: self.keep_dcs_files,
            other_files: self.keep_other_files,
        }
    }

    /// The follow list of the bulletins (tier B) as entries.
    #[must_use]
    pub fn bulletin_follow_entries(&self) -> Vec<String> {
        bulletin_entries(&self.bulletin_follow)
    }

    /// The dropped bulletin classes (tier D) as entries.
    #[must_use]
    pub fn bulletin_drop_entries(&self) -> Vec<String> {
        bulletin_entries(&self.bulletin_drop_classes)
    }

    /// Sets the choices that follow `plugins.goesHritStoreLritFiles` when the file does not give
    /// them (task 255): the original image files, the DCS files and the other files, which that
    /// option stored or dropped before the choices existed. `present` tells whether the document
    /// has the option, by its name in the section.
    pub(crate) fn follow_store_lrit_files(&mut self, store: bool, present: impl Fn(&str) -> bool) {
        if !present("keepOriginalImageFiles") {
            self.keep_original_image_files = store;
        }
        if !present("keepDcsFiles") {
            self.keep_dcs_files = store;
        }
        if !present("keepOtherFiles") {
            self.keep_other_files = store;
        }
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
                "retentionPolicies": serde_json::to_value(crate::schema::default_composite_policies()).unwrap(),
                "retentionIntervalMinutes": 60,
                "keepOnlyImages": true, "keepOriginalImageFiles": true, "keepEmwinText": true,
                "keepEmwinGraphics": true, "keepTextMessages": true, "keepDcsFiles": true,
                "keepOtherFiles": true, "backupIntervalHours": 24, "backupKeep": 7,
                "bulletinBudgetMib": 256, "bulletinAlertGraceDays": 3, "bulletinFollowDays": 30,
                "bulletinMaxEventDays": 14, "bulletinFollow": "", "bulletinDropClasses": "other",
                "textIndexEnabled": true, "textIndexFlushSeconds": 60, "textIndexFlushBatch": 500,
                "textIndexBufferRecords": 2000, "textIndexBufferMib": 16,
                "textIndexBulletinDays": 30, "textIndexDcsDays": 30, "textIndexMaxMib": 1024,
                "textIndexDcsAllPlatforms": true, "textIndexDcsFilterFile": ""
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
    fn keep_only_images_is_the_default_and_wins_over_every_choice() {
        let storage = Storage::default();
        assert!(storage.keep_only_images);
        assert_eq!(storage.kept_kinds(), KeptKinds::IMAGES_ONLY);
        let advanced = Storage {
            keep_only_images: false,
            keep_emwin_graphics: false,
            keep_dcs_files: false,
            ..Storage::default()
        };
        assert_eq!(
            advanced.kept_kinds(),
            KeptKinds {
                original_image_files: true,
                emwin_text: true,
                emwin_graphics: false,
                text_messages: true,
                dcs_files: false,
                other_files: true,
            }
        );
    }

    #[test]
    fn the_old_option_decides_the_choices_the_file_does_not_give() {
        let mut storage = Storage::default();
        storage.follow_store_lrit_files(false, |name| name == "keepDcsFiles");
        assert!(!storage.keep_original_image_files);
        assert!(storage.keep_dcs_files, "given by the file: kept");
        assert!(!storage.keep_other_files);
        assert!(storage.keep_emwin_text && storage.keep_text_messages);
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
