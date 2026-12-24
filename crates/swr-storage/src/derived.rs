// SPDX-License-Identifier: GPL-3.0-or-later

//! Derived versions (task 096): the file an enhancement of an original produces, stored in the
//! `derived/` area beside a database reference whose `parent_id` is the original, and the metadata
//! fields that say how it was made. The original is only named, never touched: this module has no
//! operation on the products area.
//!
//! The write is the safe write of the product store: a hidden partial file in the directory of the
//! file, synchronized, then renamed; the reference is written after the file is complete. A file
//! that is already there with the same content is the same version (nothing is written and the
//! reference is added if it is missing); a name taken by other content is numbered. Operations
//! marked `_blocking` are for a dedicated thread, never a runtime worker.

use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use crate::db::contract::query;
use crate::db::{Database, DbError, DbValue};
use crate::files::{self, FileReference, MAX_DERIVED, checksum_of};
use crate::layout::{
    self, Area, LAYOUT_VERSION, MAX_COMPONENT_BYTES, NO_SATELLITE, PARTIAL_SUFFIX,
};
use crate::metadata::{self, MetadataField};

/// Most names tried (`name`, `name~1`, …) before the write is refused.
const MAX_NUMBERED: u32 = 99;
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// A derived version to store.
#[derive(Clone, Copy, Debug)]
pub struct NewDerived<'a> {
    /// The identifier of the original (`stored_files.id`).
    pub parent_id: &'a str,
    /// The reference of the original, for the satellite, the time and the reception it keeps.
    pub parent: &'a FileReference,
    /// The product type of the derived file (the kind a client is told; one component of the path).
    pub kind: &'a str,
    /// The plugin column: what made it.
    pub maker: &'a str,
    /// The file name; sanitized here.
    pub name: &'a str,
    /// The content.
    pub bytes: &'a [u8],
    /// When it is stored.
    pub now: SystemTime,
}

/// A derived version that is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredDerived {
    /// The identifier of its reference.
    pub id: String,
    /// The reference.
    pub reference: FileReference,
    /// `false` when the same version already existed and nothing was written.
    pub created: bool,
}

/// Why a derived version was not stored.
#[derive(Debug)]
pub enum DerivedError {
    /// The database failed.
    Database(DbError),
    /// The file could not be written (disk full, a missing volume, a permission).
    Io(std::io::ErrorKind),
    /// The original already has [`MAX_DERIVED`] derived versions.
    TooMany,
    /// Every numbered name is taken by other content.
    NameTaken,
}

impl From<DbError> for DerivedError {
    fn from(error: DbError) -> Self {
        Self::Database(error)
    }
}

/// How many derived versions the original `id` has.
///
/// # Errors
///
/// The database error.
pub fn count_blocking(database: &Database, id: &str) -> Result<u64, DbError> {
    let id = id.to_owned();
    database.read_blocking(move |session| {
        let rows = query(
            session,
            "SELECT count(*) FROM stored_files WHERE parent_id = ?",
            &[DbValue::text(id)],
        )?;
        rows.rows
            .first()
            .and_then(|row| row.first())
            .and_then(DbValue::as_i64)
            .and_then(|n| u64::try_from(n).ok())
            .ok_or(DbError::Failed)
    })
}

/// Stores `new` in the derived area `directory`: where the original's satellite, date and the kind
/// put it, under a name that does not clash.
///
/// # Errors
///
/// [`DerivedError`].
pub fn store_blocking(
    database: &Database,
    directory: &Path,
    new: &NewDerived<'_>,
) -> Result<StoredDerived, DerivedError> {
    let satellite = new.parent.satellite.as_deref().map_or_else(
        || NO_SATELLITE.to_owned(),
        |s| layout::sanitize_component(s, MAX_COMPONENT_BYTES),
    );
    let kind = layout::sanitize_component(new.kind, MAX_COMPONENT_BYTES);
    let folder =
        layout::product_directory(&satellite, layout::civil(new.parent.product_time), &kind);
    let name = layout::sanitize_name(new.name);
    let checksum = checksum_of(new.bytes);

    for attempt in 0..=MAX_NUMBERED {
        let candidate = if attempt == 0 {
            name.clone()
        } else {
            layout::numbered(&name, attempt)
        };
        let relative = layout::portable_path(&folder.join(&candidate));
        let target = directory.join(&relative);
        match fs::metadata(&target) {
            Ok(metadata) if metadata.is_file() => {
                let same = metadata.len() == new.bytes.len() as u64
                    && files::checksum_of_file(&target).is_ok_and(|c| c == checksum);
                if !same {
                    continue;
                }
                // The same version: its reference may be missing (a failure after the write).
                let reference = reference_for(new, &relative, &checksum);
                files::record_blocking(database, &reference)?;
                return Ok(StoredDerived {
                    id: reference.id(),
                    reference,
                    created: false,
                });
            }
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(DerivedError::Io(error.kind())),
        }
        if count_blocking(database, new.parent_id)? >= u64::from(MAX_DERIVED) {
            return Err(DerivedError::TooMany);
        }
        write_new(&target, new.bytes).map_err(|e| DerivedError::Io(e.kind()))?;
        let reference = reference_for(new, &relative, &checksum);
        files::record_blocking(database, &reference)?;
        return Ok(StoredDerived {
            id: reference.id(),
            reference,
            created: true,
        });
    }
    Err(DerivedError::NameTaken)
}

/// A derived version that is already a complete file (task 222: an animation too large to hold in
/// memory), written by the caller next to the derived area on the same volume.
#[derive(Clone, Copy, Debug)]
pub struct NewDerivedFile<'a> {
    /// The identifier of the original (`stored_files.id`).
    pub parent_id: &'a str,
    /// The reference of the original, for the satellite, the time and the reception it keeps.
    pub parent: &'a FileReference,
    /// The product type of the derived file.
    pub kind: &'a str,
    /// The plugin column: what made it.
    pub maker: &'a str,
    /// The file name; sanitized here.
    pub name: &'a str,
    /// The finished file. It is moved into the derived area (copied when the volumes differ) and
    /// is gone from here afterwards, also when the same version was already stored.
    pub source: &'a Path,
    /// When it is stored.
    pub now: SystemTime,
}

/// [`store_blocking`] for a finished file instead of bytes in memory: the same place, the same
/// numbering of a name taken by other content, the same read-only mark and reference. The checksum
/// is read in blocks, so the memory does not grow with the file.
///
/// # Errors
///
/// [`DerivedError`]. The source is left where it is when the write fails.
pub fn store_file_blocking(
    database: &Database,
    directory: &Path,
    new: &NewDerivedFile<'_>,
) -> Result<StoredDerived, DerivedError> {
    let satellite = new.parent.satellite.as_deref().map_or_else(
        || NO_SATELLITE.to_owned(),
        |s| layout::sanitize_component(s, MAX_COMPONENT_BYTES),
    );
    let kind = layout::sanitize_component(new.kind, MAX_COMPONENT_BYTES);
    let folder =
        layout::product_directory(&satellite, layout::civil(new.parent.product_time), &kind);
    let name = layout::sanitize_name(new.name);
    let size = fs::metadata(new.source)
        .map_err(|e| DerivedError::Io(e.kind()))?
        .len();
    let checksum = files::checksum_of_file(new.source).map_err(|e| DerivedError::Io(e.kind()))?;
    let parts = Parts {
        parent_id: new.parent_id,
        parent: new.parent,
        kind: new.kind,
        maker: new.maker,
        now: new.now,
    };

    for attempt in 0..=MAX_NUMBERED {
        let candidate = if attempt == 0 {
            name.clone()
        } else {
            layout::numbered(&name, attempt)
        };
        let relative = layout::portable_path(&folder.join(&candidate));
        let target = directory.join(&relative);
        match fs::metadata(&target) {
            Ok(metadata) if metadata.is_file() => {
                let same = metadata.len() == size
                    && files::checksum_of_file(&target).is_ok_and(|c| c == checksum);
                if !same {
                    continue;
                }
                let reference = reference_from(&parts, &relative, size, &checksum);
                files::record_blocking(database, &reference)?;
                let _ = fs::remove_file(new.source);
                return Ok(StoredDerived {
                    id: reference.id(),
                    reference,
                    created: false,
                });
            }
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(DerivedError::Io(error.kind())),
        }
        if count_blocking(database, new.parent_id)? >= u64::from(MAX_DERIVED) {
            return Err(DerivedError::TooMany);
        }
        move_in(new.source, &target).map_err(|e| DerivedError::Io(e.kind()))?;
        let reference = reference_from(&parts, &relative, size, &checksum);
        files::record_blocking(database, &reference)?;
        return Ok(StoredDerived {
            id: reference.id(),
            reference,
            created: true,
        });
    }
    Err(DerivedError::NameTaken)
}

/// Moves the finished file `source` to `target` (renamed, or copied through a hidden partial file
/// when the volumes differ) and marks it read-only (best effort).
fn move_in(source: &Path, target: &Path) -> std::io::Result<()> {
    let parent = target
        .parent()
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    swr_core::permissions::create_data_dirs(parent)?;
    if fs::rename(source, target).is_err() {
        let partial = parent.join(format!(
            ".{}-{}{PARTIAL_SUFFIX}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        let copied = fs::copy(source, &partial).and_then(|_| {
            fs::File::open(&partial)?.sync_all()?;
            fs::rename(&partial, target)
        });
        if let Err(error) = copied {
            let _ = fs::remove_file(&partial);
            return Err(error);
        }
        let _ = fs::remove_file(source);
    }
    if let Ok(metadata) = fs::metadata(target) {
        let mut permissions = metadata.permissions();
        permissions.set_readonly(true);
        let _ = fs::set_permissions(target, permissions);
    }
    Ok(())
}

fn reference_for(new: &NewDerived<'_>, relative: &str, checksum: &str) -> FileReference {
    reference_from(
        &Parts {
            parent_id: new.parent_id,
            parent: new.parent,
            kind: new.kind,
            maker: new.maker,
            now: new.now,
        },
        relative,
        new.bytes.len() as u64,
        checksum,
    )
}

/// What a reference of a derived file takes from the request, whatever the content came as.
struct Parts<'a> {
    parent_id: &'a str,
    parent: &'a FileReference,
    kind: &'a str,
    maker: &'a str,
    now: SystemTime,
}

fn reference_from(parts: &Parts<'_>, relative: &str, size: u64, checksum: &str) -> FileReference {
    FileReference {
        area: Area::Derived,
        path: relative.to_owned(),
        size,
        checksum: checksum.to_owned(),
        layout_version: LAYOUT_VERSION,
        satellite: parts.parent.satellite.clone(),
        plugin: parts.maker.to_owned(),
        product_type: layout::sanitize_component(parts.kind, MAX_COMPONENT_BYTES),
        product_time: parts.parent.product_time,
        time_from_reception: parts.parent.time_from_reception,
        stored_at: parts.now,
        reception: parts.parent.reception.clone(),
        parent_id: Some(parts.parent_id.to_owned()),
    }
}

/// Writes `bytes` to `target` through a hidden partial file, synchronized, then renamed; the file
/// is marked read-only (best effort).
fn write_new(target: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let parent = target
        .parent()
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidInput))?;
    swr_core::permissions::create_data_dirs(parent)?;
    let partial = parent.join(format!(
        ".{}-{}{PARTIAL_SUFFIX}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| {
        let mut file = fs::File::create_new(&partial)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&partial, target)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&partial);
        return result;
    }
    if let Ok(metadata) = fs::metadata(target) {
        let mut permissions = metadata.permissions();
        permissions.set_readonly(true);
        let _ = fs::set_permissions(target, permissions);
    }
    result
}

/// Replaces the metadata fields of the derived file `id`: how it was made (the chain), kept beside
/// the reference like the source headers of a product.
///
/// # Errors
///
/// The database error.
pub fn set_metadata_blocking(
    database: &Database,
    id: &str,
    fields: &[MetadataField],
) -> Result<bool, DbError> {
    metadata::replace_blocking(database, id, fields)
}

/// Whether `id` is the identifier of a derived file whose parent is `parent_id`.
///
/// # Errors
///
/// The database error.
pub fn is_derived_of_blocking(
    database: &Database,
    id: &str,
    parent_id: &str,
) -> Result<bool, DbError> {
    let (id, parent_id) = (id.to_owned(), parent_id.to_owned());
    database.read_blocking(move |session| {
        let rows = query(
            session,
            "SELECT id FROM stored_files WHERE id = ? AND parent_id = ?",
            &[DbValue::text(id), DbValue::text(parent_id)],
        )?;
        Ok(!rows.rows.is_empty())
    })
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use swr_core::{EventBus, ThreadManager};

    use super::*;
    use crate::db::DatabaseOptions;

    struct Station {
        dir: tempfile::TempDir,
        database: Database,
        _threads: ThreadManager,
        parent: FileReference,
    }

    impl Station {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let threads = ThreadManager::new();
            let database = Database::open_config(
                &swr_config::Database::default(),
                dir.path(),
                DatabaseOptions::default(),
                &threads,
                EventBus::new(),
            );
            let parent = FileReference {
                area: Area::Products,
                path: "goes-19/2023/11/14/image-abi/a.png".to_owned(),
                size: 10,
                checksum: checksum_of(b"original"),
                layout_version: 1,
                satellite: Some("goes-19".to_owned()),
                plugin: "goes-hrit".to_owned(),
                product_type: "image-abi".to_owned(),
                product_time: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
                time_from_reception: false,
                stored_at: SystemTime::UNIX_EPOCH + Duration::from_mins(28_333_335),
                reception: Some("reception-1".to_owned()),
                parent_id: None,
            };
            files::record_blocking(&database, &parent).unwrap();
            Self {
                dir,
                database,
                _threads: threads,
                parent,
            }
        }

        fn directory(&self) -> std::path::PathBuf {
            self.dir.path().join("derived")
        }

        fn store(&self, name: &str, bytes: &[u8]) -> Result<StoredDerived, DerivedError> {
            store_blocking(
                &self.database,
                &self.directory(),
                &NewDerived {
                    parent_id: &self.parent.id(),
                    parent: &self.parent,
                    kind: "enhanced",
                    maker: "swr-image-proc",
                    name,
                    bytes,
                    now: SystemTime::UNIX_EPOCH + Duration::from_mins(28_333_350),
                },
            )
        }
    }

    #[test]
    fn a_derived_file_is_stored_under_the_satellite_date_and_kind_of_its_original() {
        let station = Station::new();
        let stored = station.store("a_enh-1234.png", b"derived bytes").unwrap();
        assert!(stored.created);
        let reference = &stored.reference;
        assert_eq!(reference.area, Area::Derived);
        assert_eq!(reference.path, "goes-19/2023/11/14/enhanced/a_enh-1234.png");
        assert_eq!(reference.product_type, "enhanced");
        assert_eq!(reference.plugin, "swr-image-proc");
        assert_eq!(
            reference.parent_id.as_deref(),
            Some(station.parent.id().as_str())
        );
        assert_eq!(reference.satellite, station.parent.satellite);
        assert_eq!(reference.product_time, station.parent.product_time);
        assert_eq!(reference.reception, station.parent.reception);
        assert_eq!(stored.id, reference.id());
        let file = station.directory().join(&reference.path);
        assert_eq!(fs::read(&file).unwrap(), b"derived bytes");
        assert!(fs::metadata(&file).unwrap().permissions().readonly());
        // No partial file is left behind.
        let leftovers: Vec<_> = fs::read_dir(file.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(leftovers, ["a_enh-1234.png"]);
        assert_eq!(
            count_blocking(&station.database, &station.parent.id()).unwrap(),
            1
        );
        assert!(
            is_derived_of_blocking(&station.database, &stored.id, &station.parent.id()).unwrap()
        );
        assert!(!is_derived_of_blocking(&station.database, &stored.id, &"0".repeat(32)).unwrap());
    }

    #[test]
    fn the_same_content_is_the_same_version_and_other_content_gets_a_numbered_name() {
        let station = Station::new();
        let first = station.store("v.png", b"one").unwrap();
        let again = station.store("v.png", b"one").unwrap();
        assert!(first.created && !again.created);
        assert_eq!(first.id, again.id);
        assert_eq!(
            count_blocking(&station.database, &station.parent.id()).unwrap(),
            1
        );
        // The name is taken by other content: numbered, the first file untouched.
        let other = station.store("v.png", b"two").unwrap();
        assert!(other.created);
        assert!(
            other.reference.path.ends_with("v~1.png"),
            "{}",
            other.reference.path
        );
        assert_eq!(
            fs::read(station.directory().join(&first.reference.path)).unwrap(),
            b"one"
        );
        assert_eq!(
            count_blocking(&station.database, &station.parent.id()).unwrap(),
            2
        );
    }

    #[test]
    fn a_file_whose_reference_was_lost_is_referenced_again_by_the_same_request() {
        let station = Station::new();
        let first = station.store("v.png", b"one").unwrap();
        station
            .database
            .write_blocking(|session| {
                crate::db::contract::execute(
                    session,
                    "DELETE FROM stored_files WHERE parent_id IS NOT NULL",
                    &[],
                )
            })
            .unwrap();
        assert_eq!(
            count_blocking(&station.database, &station.parent.id()).unwrap(),
            0
        );
        let again = station.store("v.png", b"one").unwrap();
        assert!(!again.created);
        assert_eq!(again.id, first.id);
        assert_eq!(
            count_blocking(&station.database, &station.parent.id()).unwrap(),
            1
        );
    }

    #[test]
    fn a_hostile_name_stays_inside_the_derived_area_and_the_metadata_is_kept_beside_the_reference()
    {
        let station = Station::new();
        let stored = station.store("../../..//evil name.png", b"x").unwrap();
        assert!(
            stored
                .reference
                .path
                .starts_with("goes-19/2023/11/14/enhanced/")
        );
        assert!(!stored.reference.path.contains(".."));
        assert!(
            station
                .directory()
                .join(&stored.reference.path)
                .starts_with(station.directory())
        );
        let fields = vec![
            MetadataField {
                name: "enhance.parent".to_owned(),
                value: station.parent.id(),
                flags: 0,
            },
            MetadataField {
                name: "enhance.step.1".to_owned(),
                value: "{\"id\":\"invert\"}".to_owned(),
                flags: 0,
            },
        ];
        assert!(set_metadata_blocking(&station.database, &stored.id, &fields).unwrap());
        assert!(!set_metadata_blocking(&station.database, &stored.id, &fields).unwrap());
        assert_eq!(
            metadata::list_blocking(&station.database, &stored.id).unwrap(),
            fields
        );
    }

    #[test]
    fn the_derived_files_that_name_a_file_in_their_metadata_are_found_from_it() {
        let station = Station::new();
        let named = station.store("named.png", b"one").unwrap();
        let other = station.store("other.png", b"two").unwrap();
        let both = station.store("both.png", b"three").unwrap();
        let field = |name: &str, value: &str| MetadataField {
            name: name.to_owned(),
            value: value.to_owned(),
            flags: 0,
        };
        let green = "g".repeat(32);
        set_metadata_blocking(
            &station.database,
            &named.id,
            &[
                field("enhance.parent.green", &green),
                field("enhance.step.1", "{}"),
            ],
        )
        .unwrap();
        set_metadata_blocking(
            &station.database,
            &other.id,
            &[field("enhance.parent.blue", &"b".repeat(32))],
        )
        .unwrap();
        // The same file in two roles is one answer.
        set_metadata_blocking(
            &station.database,
            &both.id,
            &[
                field("enhance.parent.green", &green),
                field("enhance.parent.blue", &green),
            ],
        )
        .unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let find = |names: &[&str], value: &str| -> Vec<String> {
            runtime
                .block_on(files::derived_named_in_metadata(
                    &station.database,
                    names,
                    value,
                ))
                .unwrap()
                .into_iter()
                .map(|(id, reference)| {
                    assert_eq!(reference.area, Area::Derived);
                    id
                })
                .collect()
        };
        let sorted = |mut ids: Vec<String>| {
            ids.sort();
            ids
        };
        let roles = ["enhance.parent.green", "enhance.parent.blue"];
        assert_eq!(
            find(&roles, &green),
            sorted(vec![named.id.clone(), both.id.clone()])
        );
        assert_eq!(
            find(&roles[..1], &green),
            sorted(vec![named.id.clone(), both.id.clone()])
        );
        assert_eq!(find(&roles[1..], &green), vec![both.id.clone()]);
        assert_eq!(find(&roles, &"b".repeat(32)), [other.id]);
        // Another value, another name, no name: nothing. The original is not a derived file.
        assert!(find(&roles, &"x".repeat(32)).is_empty());
        assert!(find(&["enhance.step.1"], &green).is_empty());
        assert!(find(&[], &green).is_empty());
        assert!(find(&roles, &station.parent.id()).is_empty());
    }

    #[test]
    fn an_original_has_a_bounded_number_of_derived_versions() {
        let station = Station::new();
        for n in 0..MAX_DERIVED {
            station
                .store(&format!("v{n}.png"), format!("content {n}").as_bytes())
                .unwrap();
        }
        assert!(matches!(
            station.store("one-more.png", b"one more"),
            Err(DerivedError::TooMany)
        ));
        // The same version as one already stored is still found.
        assert!(!station.store("v3.png", b"content 3").unwrap().created);
    }

    fn store_file(
        station: &Station,
        name: &str,
        bytes: &[u8],
    ) -> (StoredDerived, std::path::PathBuf) {
        let source = station.dir.path().join(format!("{name}.partial-source"));
        fs::write(&source, bytes).unwrap();
        let stored = store_file_blocking(
            &station.database,
            &station.directory(),
            &NewDerivedFile {
                parent_id: &station.parent.id(),
                parent: &station.parent,
                kind: "animation",
                maker: "swr-image",
                name,
                source: &source,
                now: SystemTime::UNIX_EPOCH + Duration::from_mins(28_333_350),
            },
        )
        .unwrap();
        (stored, source)
    }

    #[test]
    fn a_finished_file_is_moved_into_the_derived_area_and_referenced() {
        let station = Station::new();
        let (stored, source) = store_file(&station, "day.gif", b"GIF89a-bytes");
        assert!(stored.created);
        assert!(!source.exists(), "the source is moved, not copied");
        let reference = &stored.reference;
        assert_eq!(reference.area, Area::Derived);
        assert_eq!(reference.path, "goes-19/2023/11/14/animation/day.gif");
        assert_eq!(reference.size, 12);
        assert_eq!(reference.checksum, checksum_of(b"GIF89a-bytes"));
        assert_eq!(
            reference.parent_id.as_deref(),
            Some(station.parent.id().as_str())
        );
        assert_eq!(
            fs::read(station.directory().join(&reference.path)).unwrap(),
            b"GIF89a-bytes"
        );
        assert!(
            is_derived_of_blocking(&station.database, &stored.id, &station.parent.id()).unwrap()
        );
    }

    #[test]
    fn the_same_finished_file_is_the_same_version_and_other_content_is_numbered() {
        let station = Station::new();
        let (first, _) = store_file(&station, "day.gif", b"one");
        let (again, source) = store_file(&station, "day.gif", b"one");
        assert!(!again.created);
        assert_eq!(again.id, first.id);
        assert!(!source.exists(), "a repeated source is removed");
        let (other, _) = store_file(&station, "day.gif", b"two");
        assert!(other.created);
        assert_ne!(other.id, first.id);
        assert_eq!(
            other.reference.path,
            "goes-19/2023/11/14/animation/day~1.gif"
        );
    }

    #[test]
    fn a_missing_source_is_an_error_and_stores_nothing() {
        let station = Station::new();
        let result = store_file_blocking(
            &station.database,
            &station.directory(),
            &NewDerivedFile {
                parent_id: &station.parent.id(),
                parent: &station.parent,
                kind: "animation",
                maker: "swr-image",
                name: "x.gif",
                source: &station.dir.path().join("missing"),
                now: SystemTime::UNIX_EPOCH,
            },
        );
        assert!(matches!(result, Err(DerivedError::Io(_))));
        assert_eq!(
            count_blocking(&station.database, &station.parent.id()).unwrap(),
            0
        );
    }
}
