// SPDX-License-Identifier: GPL-3.0-or-later

//! Storage: total, used and available space of each volume that holds a configured directory, the
//! space used per data category, and the low-space notification.
//!
//! Paths come only from the composition root (which takes them from the configuration). Nothing is
//! created or deleted: a missing directory is reported as `unavailable`. Symbolic links are never
//! followed, so the walk cannot leave a configured root. The walk of a category is bounded per
//! cycle (entries and time) and resumes on the next cycle; a figure that is not the result of a
//! complete walk is an `estimate`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use swr_core::{EventBus, StorageLevel, StorageThresholdCrossed};
use sysinfo::Disks;

use crate::source::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};

/// Most volumes reported; further volumes are ignored.
pub const MAX_VOLUMES: usize = 4;

/// Points the used space must fall below a threshold before the level goes down, so a volume
/// hovering at a threshold does not send a notification at every sample.
pub const STORAGE_HYSTERESIS_PERCENT: f64 = 2.0;

const VOLUME_MOUNT: [&str; MAX_VOLUMES] = [
    "storage.volume0_mount",
    "storage.volume1_mount",
    "storage.volume2_mount",
    "storage.volume3_mount",
];
const VOLUME_TOTAL: [&str; MAX_VOLUMES] = [
    "storage.volume0_total_bytes",
    "storage.volume1_total_bytes",
    "storage.volume2_total_bytes",
    "storage.volume3_total_bytes",
];
const VOLUME_USED: [&str; MAX_VOLUMES] = [
    "storage.volume0_used_bytes",
    "storage.volume1_used_bytes",
    "storage.volume2_used_bytes",
    "storage.volume3_used_bytes",
];
const VOLUME_AVAILABLE: [&str; MAX_VOLUMES] = [
    "storage.volume0_available_bytes",
    "storage.volume1_available_bytes",
    "storage.volume2_available_bytes",
    "storage.volume3_available_bytes",
];
const VOLUME_PERCENT: [&str; MAX_VOLUMES] = [
    "storage.volume0_used_percent",
    "storage.volume1_used_percent",
    "storage.volume2_used_percent",
    "storage.volume3_used_percent",
];

/// Name of the mount point of a volume slot (`None` beyond [`MAX_VOLUMES`]).
#[must_use]
pub fn volume_mount_name(slot: usize) -> Option<&'static str> {
    VOLUME_MOUNT.get(slot).copied()
}

/// Name of the used-percentage measurement of a volume slot.
#[must_use]
pub fn volume_percent_name(slot: usize) -> Option<&'static str> {
    VOLUME_PERCENT.get(slot).copied()
}

/// What the space is used for. The set is fixed so that measurement names are static; a category
/// is measured only when the composition root gives it a configured directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    /// The whole data directory, every other category included.
    Data,
    /// Application logs.
    Logs,
    /// Configuration backups.
    Backups,
    /// The metadata database.
    Database,
    /// IQ recordings.
    Recordings,
    /// Decoded products (images, files).
    Products,
}

impl Category {
    /// Every category.
    pub const ALL: [Self; 6] = [
        Self::Data,
        Self::Logs,
        Self::Backups,
        Self::Database,
        Self::Recordings,
        Self::Products,
    ];

    /// Stable identifier: `data`, `logs`, `backups`, `database`, `recordings`, `products`.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Data => "data",
            Self::Logs => "logs",
            Self::Backups => "backups",
            Self::Database => "database",
            Self::Recordings => "recordings",
            Self::Products => "products",
        }
    }

    /// Name of the measurement of this category.
    #[must_use]
    pub fn measurement(self) -> &'static str {
        match self {
            Self::Data => "storage.data_bytes",
            Self::Logs => "storage.logs_bytes",
            Self::Backups => "storage.backups_bytes",
            Self::Database => "storage.database_bytes",
            Self::Recordings => "storage.recordings_bytes",
            Self::Products => "storage.products_bytes",
        }
    }
}

/// A category and the configured directory that holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageCategory {
    /// The category.
    pub category: Category,
    /// The directory, absolute, from the configuration.
    pub path: PathBuf,
}

/// Space of one volume.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeInfo {
    /// Where the volume is mounted (`/`, `/mnt/data`, `C:\`).
    pub mount: PathBuf,
    /// Size of the volume, bytes.
    pub total: u64,
    /// Space available to the application, bytes.
    pub available: u64,
}

/// Where the volume statistics come from; tests give recorded ones.
pub trait VolumeReader: Send {
    /// Every volume of the system, refreshed.
    ///
    /// # Errors
    /// The system could not list its volumes.
    fn volumes(&mut self) -> Result<Vec<VolumeInfo>, SourceFailure>;
}

/// The volumes from `sysinfo`.
pub struct SysinfoVolumes {
    disks: Disks,
}

impl SysinfoVolumes {
    /// A reader, or `None` when the system cannot list volumes.
    #[must_use]
    pub fn new() -> Option<Self> {
        Disks::new_with_refreshed_list()
            .ok()
            .map(|disks| Self { disks })
    }
}

impl VolumeReader for SysinfoVolumes {
    fn volumes(&mut self) -> Result<Vec<VolumeInfo>, SourceFailure> {
        self.disks.refresh(true);
        Ok(self
            .disks
            .iter()
            .map(|disk| VolumeInfo {
                mount: disk.mount_point().to_path_buf(),
                total: disk.total_space(),
                available: disk.available_space(),
            })
            .collect())
    }
}

/// The path without the Windows verbatim prefix (`\\?\C:\data` becomes `C:\data`), so it can be
/// compared with a mount point. Other paths are returned unchanged.
#[must_use]
pub fn without_verbatim_prefix(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// The volume that holds `path`: the one with the longest mount point that is a prefix of the
/// canonical path. `None` when the path does not resolve or no volume contains it.
#[must_use]
pub fn volume_of<'a>(path: &Path, volumes: &'a [VolumeInfo]) -> Option<&'a VolumeInfo> {
    let canonical = without_verbatim_prefix(&fs::canonicalize(path).ok()?);
    volumes
        .iter()
        .filter(|volume| canonical.starts_with(&volume.mount))
        .max_by_key(|volume| volume.mount.as_os_str().len())
}

/// The level of a used percentage against the thresholds, with hysteresis on the way down.
#[must_use]
pub fn next_level(
    current: StorageLevel,
    used_percent: f64,
    thresholds: (f64, f64),
) -> StorageLevel {
    let level_for = |value: f64| {
        if value >= thresholds.1.max(thresholds.0) {
            StorageLevel::Error
        } else if value >= thresholds.0 {
            StorageLevel::Warning
        } else {
            StorageLevel::Normal
        }
    };
    let rising = level_for(used_percent);
    if rising > current {
        return rising;
    }
    let falling = level_for(used_percent + STORAGE_HYSTERESIS_PERCENT);
    if falling < current { falling } else { current }
}

/// How much one walk step may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WalkBudget {
    /// Most directory entries examined in one step.
    pub entries: usize,
    /// Longest time one step may take.
    pub time: Duration,
}

impl Default for WalkBudget {
    fn default() -> Self {
        Self {
            entries: 2_000,
            time: Duration::from_millis(50),
        }
    }
}

/// A resumable walk of one directory tree that adds up file sizes.
#[derive(Debug)]
pub struct Walk {
    pending: Vec<PathBuf>,
    current: Option<fs::ReadDir>,
    bytes: u64,
    skipped: u64,
}

impl Walk {
    /// A walk that starts at `root`.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            pending: vec![root.to_path_buf()],
            current: None,
            bytes: 0,
            skipped: 0,
        }
    }

    /// Bytes added up so far.
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Entries or directories that could not be read, so the total is a lower bound.
    #[must_use]
    pub fn skipped(&self) -> u64 {
        self.skipped
    }

    /// Examines entries until the budget is used up. Returns `true` when the walk is complete.
    /// Symbolic links are neither followed nor counted.
    pub fn step(&mut self, budget: WalkBudget) -> bool {
        let started = Instant::now();
        let mut examined = 0_usize;
        loop {
            if examined >= budget.entries || started.elapsed() >= budget.time {
                return false;
            }
            let Some(directory) = self.current.as_mut() else {
                let Some(next) = self.pending.pop() else {
                    return true;
                };
                match fs::read_dir(&next) {
                    Ok(entries) => self.current = Some(entries),
                    Err(_) => self.skipped += 1,
                }
                examined += 1;
                continue;
            };
            let Some(entry) = directory.next() else {
                self.current = None;
                continue;
            };
            examined += 1;
            let Ok(entry) = entry else {
                self.skipped += 1;
                continue;
            };
            // `symlink_metadata` does not follow a link: a link is skipped, never entered.
            match entry.metadata() {
                Ok(meta) if meta.is_symlink() => {}
                Ok(meta) if meta.is_dir() => self.pending.push(entry.path()),
                Ok(meta) if meta.is_file() => self.bytes += meta.len(),
                Ok(_) => {}
                Err(_) => self.skipped += 1,
            }
        }
    }
}

/// Settings of the storage source.
#[derive(Debug, Clone, Copy)]
pub struct StorageSettings {
    /// Warning and error thresholds of the used percentage of a volume.
    pub thresholds: (f64, f64),
    /// Budget of one walk step, per category and cycle.
    pub budget: WalkBudget,
    /// Shortest time between the end of a walk and the start of the next one of a category.
    pub rescan_interval: Duration,
}

impl StorageSettings {
    /// Settings with the default budget and a rescan every minute.
    #[must_use]
    pub fn new(thresholds: (f64, f64)) -> Self {
        Self {
            thresholds,
            budget: WalkBudget::default(),
            rescan_interval: Duration::from_secs(60),
        }
    }
}

struct CategoryState {
    category: StorageCategory,
    walk: Option<Walk>,
    /// The result of the last complete walk and whether it skipped something.
    complete: Option<(u64, bool)>,
    finished_at: Option<Instant>,
}

struct VolumeSlot {
    path: PathBuf,
    level: StorageLevel,
}

/// The storage source.
pub struct StorageSource {
    reader: Box<dyn VolumeReader>,
    settings: StorageSettings,
    slots: Vec<VolumeSlot>,
    categories: Vec<CategoryState>,
    events: Option<EventBus<StorageThresholdCrossed>>,
}

impl StorageSource {
    /// A source over `reader`. `roots` are the configured directories whose volumes are reported
    /// (one slot per distinct volume, at most [`MAX_VOLUMES`]); `categories` are measured by
    /// walking their directories. `events` receives the low-space notifications.
    #[must_use]
    pub fn new(
        mut reader: Box<dyn VolumeReader>,
        roots: &[PathBuf],
        categories: Vec<StorageCategory>,
        settings: StorageSettings,
        events: Option<EventBus<StorageThresholdCrossed>>,
    ) -> Self {
        let volumes = reader.volumes().unwrap_or_default();
        let mut slots: Vec<VolumeSlot> = Vec::new();
        let mut mounts: Vec<&Path> = Vec::new();
        for root in roots {
            if slots.len() == MAX_VOLUMES {
                break;
            }
            match volume_of(root, &volumes) {
                Some(volume) if mounts.contains(&volume.mount.as_path()) => {}
                Some(volume) => {
                    mounts.push(&volume.mount);
                    slots.push(VolumeSlot {
                        path: root.clone(),
                        level: StorageLevel::Normal,
                    });
                }
                None => {}
            }
        }
        // The system could not say which volume holds the roots: keep one slot for the first
        // root, which stays `unavailable` until it can.
        if slots.is_empty()
            && let Some(root) = roots.first()
        {
            slots.push(VolumeSlot {
                path: root.clone(),
                level: StorageLevel::Normal,
            });
        }
        Self {
            reader,
            settings,
            slots,
            categories: categories
                .into_iter()
                .map(|category| CategoryState {
                    category,
                    walk: None,
                    complete: None,
                    finished_at: None,
                })
                .collect(),
            events,
        }
    }

    fn sample_volumes(&mut self, readings: &mut Vec<Reading>) -> Result<(), SourceFailure> {
        let volumes = self.reader.volumes()?;
        for (slot, state) in self.slots.iter_mut().enumerate() {
            let (Some(mount), Some(total), Some(used), Some(available), Some(percent)) = (
                VOLUME_MOUNT.get(slot),
                VOLUME_TOTAL.get(slot),
                VOLUME_USED.get(slot),
                VOLUME_AVAILABLE.get(slot),
                VOLUME_PERCENT.get(slot),
            ) else {
                continue;
            };
            let Some(volume) = volume_of(&state.path, &volumes).filter(|v| v.total > 0) else {
                // The directory is missing or the system does not know its volume.
                readings.extend([
                    Reading::unavailable(mount),
                    Reading::unavailable(total),
                    Reading::unavailable(used),
                    Reading::unavailable(available),
                    Reading::unavailable(percent),
                ]);
                continue;
            };
            let available_bytes = volume.available.min(volume.total);
            let used_bytes = volume.total - available_bytes;
            #[allow(clippy::cast_precision_loss)]
            let used_percent = used_bytes as f64 * 100.0 / volume.total as f64;
            readings.extend([
                Reading::measured(
                    mount,
                    Value::Text(volume.mount.to_string_lossy().into_owned()),
                ),
                Reading::measured(total, Value::Integer(volume.total)),
                Reading::calculated(used, Value::Integer(used_bytes)),
                Reading::measured(available, Value::Integer(available_bytes)),
                Reading::calculated(percent, Value::Number(used_percent)),
            ]);
            let level = next_level(state.level, used_percent, self.settings.thresholds);
            if level != state.level {
                if let Some(bus) = &self.events {
                    bus.publish(StorageThresholdCrossed::new(
                        volume.mount.to_string_lossy().as_ref(),
                        state.level,
                        level,
                        used_percent,
                        available_bytes,
                    ));
                }
                state.level = level;
            }
        }
        Ok(())
    }

    fn sample_categories(&mut self, readings: &mut Vec<Reading>) {
        let settings = self.settings;
        for state in &mut self.categories {
            let name = state.category.category.measurement();
            // A directory that is not there is reported, never created.
            if !fs::metadata(&state.category.path).is_ok_and(|meta| meta.is_dir()) {
                state.walk = None;
                state.complete = None;
                readings.push(Reading::unavailable(name));
                continue;
            }
            if state.walk.is_none() {
                let due = state
                    .finished_at
                    .is_none_or(|finished| finished.elapsed() >= settings.rescan_interval);
                if due {
                    state.walk = Some(Walk::new(&state.category.path));
                }
            }
            if let Some(walk) = state.walk.as_mut()
                && walk.step(settings.budget)
            {
                state.complete = Some((walk.bytes(), walk.skipped() > 0));
                state.finished_at = Some(Instant::now());
                state.walk = None;
            }
            readings.push(match (&state.complete, &state.walk) {
                // The last complete walk, unless it could not read everything.
                (Some((bytes, false)), _) => Reading::measured(name, Value::Integer(*bytes)),
                (Some((bytes, true)), _) => Reading::estimate(name, Value::Integer(*bytes)),
                // No complete walk yet: the part counted so far.
                (None, Some(walk)) => Reading::estimate(name, Value::Integer(walk.bytes())),
                (None, None) => Reading::unavailable(name),
            });
        }
    }
}

impl MeasurementSource for StorageSource {
    fn id(&self) -> &'static str {
        "storage"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Slow
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        let mut specs = Vec::new();
        for slot in 0..self.slots.len() {
            let (Some(mount), Some(total), Some(used), Some(available), Some(percent)) = (
                VOLUME_MOUNT.get(slot),
                VOLUME_TOTAL.get(slot),
                VOLUME_USED.get(slot),
                VOLUME_AVAILABLE.get(slot),
                VOLUME_PERCENT.get(slot),
            ) else {
                continue;
            };
            specs.extend([
                MeasurementSpec::new(mount, "text", false),
                MeasurementSpec::new(total, "bytes", false),
                MeasurementSpec::new(used, "bytes", true),
                MeasurementSpec::new(available, "bytes", true),
                MeasurementSpec::new(percent, "percent", true)
                    .with_thresholds(self.settings.thresholds.0, self.settings.thresholds.1),
            ]);
        }
        specs.extend(self.categories.iter().map(|state| {
            MeasurementSpec::new(state.category.category.measurement(), "bytes", true)
        }));
        specs
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let mut readings = Vec::new();
        // Categories are measured even when the volumes cannot be listed.
        let volumes = self.sample_volumes(&mut readings);
        self.sample_categories(&mut readings);
        volumes.map(|()| readings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Provenance;
    use std::sync::{Arc, Mutex};

    const GIB: u64 = 1024 * 1024 * 1024;

    #[derive(Clone)]
    struct Fake(Arc<Mutex<Result<Vec<VolumeInfo>, SourceFailure>>>);

    impl Fake {
        fn new(volumes: Vec<VolumeInfo>) -> Self {
            Self(Arc::new(Mutex::new(Ok(volumes))))
        }
        fn set(&self, volumes: Vec<VolumeInfo>) {
            *self.0.lock().unwrap() = Ok(volumes);
        }
    }

    impl VolumeReader for Fake {
        fn volumes(&mut self) -> Result<Vec<VolumeInfo>, SourceFailure> {
            self.0.lock().unwrap().clone()
        }
    }

    fn volume(mount: &Path, total: u64, available: u64) -> VolumeInfo {
        VolumeInfo {
            mount: mount.to_path_buf(),
            total,
            available,
        }
    }

    fn settings() -> StorageSettings {
        StorageSettings {
            thresholds: (85.0, 95.0),
            budget: WalkBudget {
                entries: 10_000,
                time: Duration::from_secs(5),
            },
            rescan_interval: Duration::ZERO,
        }
    }

    fn find<'a>(readings: &'a [Reading], name: &str) -> &'a Reading {
        readings.iter().find(|r| r.name == name).unwrap()
    }

    /// A tree: `a` (5 bytes), `sub/b` (7), `sub/deep/c` (11).
    fn tree() -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join("a"), b"12345").unwrap();
        fs::create_dir_all(root.path().join("sub/deep")).unwrap();
        fs::write(root.path().join("sub/b"), b"1234567").unwrap();
        fs::write(root.path().join("sub/deep/c"), b"12345678901").unwrap();
        root
    }

    fn complete(walk: &mut Walk, budget: WalkBudget) -> usize {
        let mut steps = 1;
        while !walk.step(budget) {
            steps += 1;
            assert!(steps < 1000, "the walk does not end");
        }
        steps
    }

    #[test]
    fn names_are_unique_and_well_formed() {
        let mut names: Vec<&str> = [
            &VOLUME_MOUNT,
            &VOLUME_TOTAL,
            &VOLUME_USED,
            &VOLUME_AVAILABLE,
            &VOLUME_PERCENT,
        ]
        .into_iter()
        .flatten()
        .copied()
        .chain(Category::ALL.map(Category::measurement))
        .collect();
        assert!(names.iter().all(|n| crate::is_valid_name(n)));
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total);
        assert_eq!(volume_mount_name(0), Some("storage.volume0_mount"));
        assert_eq!(volume_percent_name(MAX_VOLUMES), None);
    }

    #[test]
    fn a_walk_adds_up_every_file_of_the_tree() {
        let root = tree();
        let mut walk = Walk::new(root.path());
        complete(&mut walk, WalkBudget::default());
        assert_eq!(walk.bytes(), 5 + 7 + 11);
        assert_eq!(walk.skipped(), 0);
    }

    #[test]
    fn a_small_budget_splits_the_walk_over_several_steps_and_the_total_is_the_same() {
        let root = tree();
        let mut walk = Walk::new(root.path());
        let steps = complete(
            &mut walk,
            WalkBudget {
                entries: 2,
                time: Duration::from_secs(5),
            },
        );
        assert!(steps > 2, "{steps}");
        assert_eq!(walk.bytes(), 23);
    }

    #[test]
    fn a_partial_walk_counts_less_than_the_whole() {
        let root = tree();
        let mut walk = Walk::new(root.path());
        let done = walk.step(WalkBudget {
            entries: 1,
            time: Duration::from_secs(5),
        });
        assert!(!done);
        assert!(walk.bytes() < 23);
    }

    #[test]
    fn a_zero_time_budget_does_nothing_and_never_hangs() {
        let root = tree();
        let mut walk = Walk::new(root.path());
        assert!(!walk.step(WalkBudget {
            entries: 100,
            time: Duration::ZERO,
        }));
        assert_eq!(walk.bytes(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_is_not_followed_outside_the_root() {
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("big"), vec![0_u8; 4096]).unwrap();
        let root = tree();
        std::os::unix::fs::symlink(outside.path(), root.path().join("link_dir")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("big"), root.path().join("link_file"))
            .unwrap();
        let mut walk = Walk::new(root.path());
        complete(&mut walk, WalkBudget::default());
        assert_eq!(walk.bytes(), 23);
    }

    #[test]
    fn an_unreadable_root_is_counted_as_skipped() {
        let root = tempfile::tempdir().unwrap();
        let mut walk = Walk::new(&root.path().join("missing"));
        complete(&mut walk, WalkBudget::default());
        assert_eq!(walk.bytes(), 0);
        assert_eq!(walk.skipped(), 1);
    }

    #[test]
    fn the_volume_is_the_one_with_the_longest_mount_point() {
        let root = tempfile::tempdir().unwrap();
        let canonical = without_verbatim_prefix(&fs::canonicalize(root.path()).unwrap());
        let anchor = canonical.ancestors().last().unwrap().to_path_buf();
        let volumes = vec![
            volume(&anchor, 100, 50),
            volume(&canonical, 10, 5),
            volume(&canonical.join("elsewhere"), 1, 1),
        ];
        assert_eq!(volume_of(root.path(), &volumes).unwrap().total, 10);
        assert!(volume_of(&root.path().join("missing"), &volumes).is_none());
        assert!(volume_of(root.path(), &[]).is_none());
    }

    #[test]
    fn the_windows_verbatim_prefix_is_removed() {
        assert_eq!(
            without_verbatim_prefix(Path::new(r"\\?\C:\data\logs")),
            PathBuf::from(r"C:\data\logs")
        );
        assert_eq!(
            without_verbatim_prefix(Path::new(r"\\?\UNC\server\share")),
            PathBuf::from(r"\\?\UNC\server\share")
        );
        assert_eq!(
            without_verbatim_prefix(Path::new("/var/lib")),
            PathBuf::from("/var/lib")
        );
    }

    #[test]
    fn the_level_rises_at_once_and_falls_with_hysteresis() {
        let t = (85.0, 95.0);
        assert_eq!(
            next_level(StorageLevel::Normal, 84.9, t),
            StorageLevel::Normal
        );
        assert_eq!(
            next_level(StorageLevel::Normal, 85.0, t),
            StorageLevel::Warning
        );
        assert_eq!(
            next_level(StorageLevel::Warning, 95.0, t),
            StorageLevel::Error
        );
        // 84 is below the warning threshold but inside the hysteresis band.
        assert_eq!(
            next_level(StorageLevel::Warning, 84.0, t),
            StorageLevel::Warning
        );
        assert_eq!(
            next_level(StorageLevel::Warning, 82.9, t),
            StorageLevel::Normal
        );
        assert_eq!(
            next_level(StorageLevel::Error, 94.0, t),
            StorageLevel::Error
        );
        assert_eq!(
            next_level(StorageLevel::Error, 92.9, t),
            StorageLevel::Warning
        );
        // An inverted pair never makes the error come first.
        assert_eq!(
            next_level(StorageLevel::Normal, 90.0, (90.0, 60.0)),
            StorageLevel::Error
        );
    }

    fn source_for(
        root: &Path,
        fake: &Fake,
        categories: Vec<StorageCategory>,
        events: Option<EventBus<StorageThresholdCrossed>>,
    ) -> StorageSource {
        StorageSource::new(
            Box::new(fake.clone()),
            &[root.to_path_buf()],
            categories,
            settings(),
            events,
        )
    }

    fn fake_for(root: &Path, total: u64, available: u64) -> Fake {
        let canonical = without_verbatim_prefix(&fs::canonicalize(root).unwrap());
        let anchor = canonical.ancestors().last().unwrap().to_path_buf();
        Fake::new(vec![volume(&anchor, total, available)])
    }

    #[test]
    fn reports_the_volume_that_holds_the_directory() {
        let root = tempfile::tempdir().unwrap();
        let fake = fake_for(root.path(), 16 * GIB, 4 * GIB);
        let mut source = source_for(root.path(), &fake, vec![], None);
        let readings = source.sample().unwrap();
        assert_eq!(
            find(&readings, "storage.volume0_total_bytes").value,
            Some(Value::Integer(16 * GIB))
        );
        assert_eq!(
            find(&readings, "storage.volume0_used_bytes").value,
            Some(Value::Integer(12 * GIB))
        );
        assert_eq!(
            find(&readings, "storage.volume0_available_bytes").provenance,
            Provenance::Measured
        );
        assert_eq!(
            find(&readings, "storage.volume0_used_percent").value,
            Some(Value::Number(75.0))
        );
        let specs = source.specs();
        let percent = specs
            .iter()
            .find(|s| s.name == "storage.volume0_used_percent")
            .unwrap();
        let thresholds = percent.thresholds.unwrap();
        assert_eq!((thresholds.warning, thresholds.error), (85.0, 95.0));
        assert_eq!(specs.len(), 5);
    }

    #[test]
    fn two_directories_on_one_volume_are_one_slot() {
        let root = tempfile::tempdir().unwrap();
        let other = root.path().join("logs");
        fs::create_dir(&other).unwrap();
        let fake = fake_for(root.path(), GIB, GIB / 2);
        let source = StorageSource::new(
            Box::new(fake),
            &[root.path().to_path_buf(), other],
            vec![],
            settings(),
            None,
        );
        assert_eq!(source.specs().len(), 5);
    }

    #[test]
    fn a_directory_whose_volume_is_unknown_is_unavailable_not_invented() {
        let root = tempfile::tempdir().unwrap();
        let mut source = source_for(root.path(), &Fake::new(vec![]), vec![], None);
        let readings = source.sample().unwrap();
        assert_eq!(readings.len(), 5);
        assert!(
            readings
                .iter()
                .all(|r| r.provenance == Provenance::Unavailable)
        );
    }

    #[test]
    fn a_reader_that_fails_makes_the_source_fail_but_categories_are_still_read() {
        let root = tree();
        let fake = Fake::new(vec![]);
        *fake.0.lock().unwrap() = Err(SourceFailure::new("no volumes"));
        let categories = vec![StorageCategory {
            category: Category::Data,
            path: root.path().to_path_buf(),
        }];
        let mut source = source_for(root.path(), &fake, categories, None);
        assert!(source.sample().is_err());
    }

    #[test]
    fn category_sizes_come_from_the_tree_and_are_measured_when_complete() {
        let root = tree();
        let fake = fake_for(root.path(), GIB, GIB / 2);
        let categories = vec![
            StorageCategory {
                category: Category::Data,
                path: root.path().to_path_buf(),
            },
            StorageCategory {
                category: Category::Logs,
                path: root.path().join("sub"),
            },
        ];
        let mut source = source_for(root.path(), &fake, categories, None);
        let readings = source.sample().unwrap();
        let data = find(&readings, "storage.data_bytes");
        assert_eq!(data.value, Some(Value::Integer(23)));
        assert_eq!(data.provenance, Provenance::Measured);
        assert_eq!(
            find(&readings, "storage.logs_bytes").value,
            Some(Value::Integer(18))
        );
    }

    #[test]
    fn a_walk_cut_by_the_budget_is_an_estimate_and_resumes_on_the_next_cycle() {
        let root = tree();
        let fake = fake_for(root.path(), GIB, GIB / 2);
        let categories = vec![StorageCategory {
            category: Category::Data,
            path: root.path().to_path_buf(),
        }];
        let mut tight = settings();
        tight.budget = WalkBudget {
            entries: 2,
            time: Duration::from_secs(5),
        };
        let mut source = StorageSource::new(
            Box::new(fake),
            &[root.path().to_path_buf()],
            categories,
            tight,
            None,
        );
        let first = source.sample().unwrap();
        let reading = find(&first, "storage.data_bytes");
        assert_eq!(reading.provenance, Provenance::Estimate);
        let mut last = reading.clone();
        for _ in 0..50 {
            let readings = source.sample().unwrap();
            last = find(&readings, "storage.data_bytes").clone();
            if last.provenance == Provenance::Measured {
                break;
            }
        }
        assert_eq!(last.provenance, Provenance::Measured);
        assert_eq!(last.value, Some(Value::Integer(23)));
    }

    #[test]
    fn a_missing_directory_is_reported_and_not_created() {
        let root = tempfile::tempdir().unwrap();
        let missing = root.path().join("recordings");
        let fake = fake_for(root.path(), GIB, GIB / 2);
        let categories = vec![StorageCategory {
            category: Category::Recordings,
            path: missing.clone(),
        }];
        let mut source = source_for(root.path(), &fake, categories, None);
        let readings = source.sample().unwrap();
        assert_eq!(
            find(&readings, "storage.recordings_bytes").provenance,
            Provenance::Unavailable
        );
        assert!(!missing.exists());
    }

    #[test]
    fn a_directory_that_is_a_file_is_not_a_category() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("db");
        fs::write(&file, b"x").unwrap();
        let fake = fake_for(root.path(), GIB, GIB / 2);
        let categories = vec![StorageCategory {
            category: Category::Database,
            path: file,
        }];
        let mut source = source_for(root.path(), &fake, categories, None);
        let readings = source.sample().unwrap();
        assert_eq!(
            find(&readings, "storage.database_bytes").provenance,
            Provenance::Unavailable
        );
    }

    #[test]
    fn crossing_a_threshold_publishes_one_event_per_change() {
        let root = tempfile::tempdir().unwrap();
        let fake = fake_for(root.path(), 100, 50);
        let bus = EventBus::new();
        let events = bus.subscribe(16);
        let mut source = source_for(root.path(), &fake, vec![], Some(bus));

        // 50 % used: nothing to say.
        source.sample().unwrap();
        assert!(events.try_recv().is_none());

        // 90 %: warning.
        fake.set(vec![volume(&fake_mount(&fake), 100, 10)]);
        source.sample().unwrap();
        source.sample().unwrap();
        let warning = events.try_recv().unwrap().event;
        assert_eq!(warning.from(), StorageLevel::Normal);
        assert_eq!(warning.to(), StorageLevel::Warning);
        assert!(warning.worsened());
        assert_eq!(warning.available_bytes(), 10);
        assert!((warning.used_percent() - 90.0).abs() < f64::EPSILON);
        // The same level again: no second event.
        assert!(events.try_recv().is_none());

        // 97 %: error.
        fake.set(vec![volume(&fake_mount(&fake), 100, 3)]);
        source.sample().unwrap();
        assert_eq!(events.try_recv().unwrap().event.to(), StorageLevel::Error);

        // Back to 50 %: a recovery event straight to normal.
        fake.set(vec![volume(&fake_mount(&fake), 100, 50)]);
        source.sample().unwrap();
        let recovered = events.try_recv().unwrap().event;
        assert_eq!(recovered.to(), StorageLevel::Normal);
        assert!(!recovered.worsened());
    }

    fn fake_mount(fake: &Fake) -> PathBuf {
        fake.0.lock().unwrap().clone().unwrap()[0].mount.clone()
    }

    #[test]
    fn a_volume_that_starts_full_notifies_on_the_first_sample() {
        let root = tempfile::tempdir().unwrap();
        let fake = fake_for(root.path(), 100, 4);
        let bus = EventBus::new();
        let events = bus.subscribe(4);
        let mut source = source_for(root.path(), &fake, vec![], Some(bus));
        source.sample().unwrap();
        let event = events.try_recv().unwrap().event;
        assert_eq!(event.from(), StorageLevel::Normal);
        assert_eq!(event.to(), StorageLevel::Error);
    }

    #[test]
    fn the_real_reader_lists_volumes_and_the_temporary_directory_has_one() {
        let Some(mut reader) = SysinfoVolumes::new() else {
            return;
        };
        let volumes = reader.volumes().unwrap();
        let root = tempfile::tempdir().unwrap();
        if let Some(volume) = volume_of(root.path(), &volumes) {
            assert!(volume.total >= volume.available);
        }
    }
}
