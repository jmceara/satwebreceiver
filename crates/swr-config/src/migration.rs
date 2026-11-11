// SPDX-License-Identifier: GPL-3.0-or-later

//! Schema migration: ordered, pure steps that turn a document of version N into version N+1,
//! applied in chain when an older file is loaded.
//!
//! A step works on the raw JSON object, before any typed reading, and never touches the file
//! system. Writing the migrated document back is left to the persistence layer (task 029): until
//! then a migrated file is migrated again, in memory, at every startup.
//!
//! Rule (stable contract, `docs/operations/configuration.md`): an additive option with a default
//! needs no step; a rename, a removal or a change of type or meaning increments
//! [`SCHEMA_VERSION`](crate::SCHEMA_VERSION) and adds a step here, with a sample file under
//! `tests/data/config/` and a test.

use serde_json::{Map, Value};

use crate::schema::{SCHEMA_VERSION, SCHEMA_VERSION_KEY};

/// A JSON object, the shape of a configuration document.
pub type Object = Map<String, Value>;

/// One migration step, from version `from` to version `from + 1`.
#[derive(Debug, Clone, Copy)]
pub struct Step {
    /// Version the step reads.
    pub from: u64,
    /// The transformation. It must not set `schemaVersion`: the chain does.
    pub apply: fn(Object) -> Result<Object, String>,
}

/// Steps of this version, oldest first. Version 1 is the first schema, so no step exists yet.
pub const STEPS: &[Step] = &[];

/// Oldest schema version this version reads (a file without `schemaVersion` has it).
pub const OLDEST_VERSION: u64 = 1;

/// Why a document could not be migrated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigrationError {
    /// No step reads this version.
    MissingStep {
        /// Version without a step.
        from: u64,
    },
    /// A step refused the document.
    StepFailed {
        /// Version the failing step reads.
        from: u64,
        /// What is wrong.
        reason: String,
    },
}

impl std::fmt::Display for MigrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingStep { from } => {
                write!(f, "no migration step from schema version {from}")
            }
            Self::StepFailed { from, reason } => write!(
                f,
                "migration from schema version {from} to {} failed: {reason}",
                from + 1
            ),
        }
    }
}

/// Migrates `document`, of version `found`, to the current version with the steps of this
/// version. The caller has already refused a version newer than the current one.
///
/// # Errors
/// Returns an error when a step is missing or refuses the document.
pub fn migrate(document: Object, found: u64) -> Result<Object, MigrationError> {
    migrate_with(document, found, SCHEMA_VERSION, STEPS)
}

/// Migrates `document` from version `found` to version `target` using `steps`, in order. Each
/// step's result has its `schemaVersion` set to the version it produced; a document already at
/// `target` is returned unchanged.
///
/// # Errors
/// Returns an error when a step is missing or refuses the document.
pub fn migrate_with(
    mut document: Object,
    found: u64,
    target: u64,
    steps: &[Step],
) -> Result<Object, MigrationError> {
    let mut version = found;
    while version < target {
        let step = steps
            .iter()
            .find(|step| step.from == version)
            .ok_or(MigrationError::MissingStep { from: version })?;
        document = (step.apply)(document).map_err(|reason| MigrationError::StepFailed {
            from: version,
            reason,
        })?;
        version += 1;
        document.insert(SCHEMA_VERSION_KEY.to_owned(), Value::from(version));
    }
    Ok(document)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn object(value: Value) -> Object {
        match value {
            Value::Object(map) => map,
            _ => Object::new(),
        }
    }

    // Steps have the signature of `Step::apply`, which may fail.
    #[allow(clippy::unnecessary_wraps)]
    /// Version 1 to 2: renames `general.level` to `general.logLevel`.
    fn rename_level(mut document: Object) -> Result<Object, String> {
        if let Some(Value::Object(general)) = document.get_mut("general")
            && let Some(level) = general.remove("level")
        {
            general.insert("logLevel".to_owned(), level);
        }
        Ok(document)
    }

    #[allow(clippy::unnecessary_wraps)]
    /// Version 2 to 3: records the order in which steps ran.
    fn mark(mut document: Object) -> Result<Object, String> {
        let trail = document
            .get("trail")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        document.insert("trail".to_owned(), Value::from(format!("{trail}3")));
        Ok(document)
    }

    fn refuse(_: Object) -> Result<Object, String> {
        Err("unexpected shape".to_owned())
    }

    // Deliberately out of order: the chain must pick steps by version, not by position.
    const CHAIN: &[Step] = &[
        Step {
            from: 2,
            apply: mark,
        },
        Step {
            from: 1,
            apply: rename_level,
        },
    ];

    #[test]
    fn the_chain_applies_every_step_in_version_order() {
        let old = object(json!({"general": {"level": "debug"}, "trail": "1"}));
        let migrated = migrate_with(old, 1, 3, CHAIN).unwrap();
        assert_eq!(
            Value::Object(migrated),
            json!({"schemaVersion": 3, "general": {"logLevel": "debug"}, "trail": "13"})
        );
    }

    #[test]
    fn a_document_at_the_target_version_is_unchanged() {
        let current = object(json!({"schemaVersion": 3, "general": {"level": "x"}}));
        let migrated = migrate_with(current.clone(), 3, 3, CHAIN).unwrap();
        assert_eq!(migrated, current);
    }

    #[test]
    fn a_missing_or_failing_step_is_an_error() {
        assert_eq!(
            migrate_with(Object::new(), 1, 3, &CHAIN[..1]),
            Err(MigrationError::MissingStep { from: 1 })
        );
        let failing = [Step {
            from: 1,
            apply: refuse,
        }];
        let error = migrate_with(Object::new(), 1, 2, &failing).unwrap_err();
        assert_eq!(
            error.to_string(),
            "migration from schema version 1 to 2 failed: unexpected shape"
        );
    }

    #[test]
    fn the_steps_of_this_version_form_a_complete_chain() {
        // Empty while the schema has a single version.
        #[allow(clippy::reversed_empty_ranges)]
        for version in OLDEST_VERSION..SCHEMA_VERSION {
            assert_eq!(
                STEPS.iter().filter(|step| step.from == version).count(),
                1,
                "exactly one step must read version {version}"
            );
        }
        assert!(STEPS.iter().all(|step| step.from < SCHEMA_VERSION));
        assert!(migrate(Object::new(), OLDEST_VERSION).is_ok());
    }
}
