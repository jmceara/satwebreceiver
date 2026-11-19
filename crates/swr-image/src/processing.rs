// SPDX-License-Identifier: GPL-3.0-or-later

//! The processing history (task 106): how every derived version was made, kept in the database
//! ([`swr_storage::processing`]) and read here as the tree of an original, the chain of one version,
//! the re-application of a chain to another original, and the deletion of a derived version.
//!
//! The record is written by the enhancement framework on every save (a chain, a composition or a
//! composite), after the file is stored; a version found again that has no record gets one. A
//! record holds the chain with the version of each operation and every parameter, so it can be read
//! and applied again without the original it came from. Nothing here touches an original.

use std::time::SystemTime;

use serde_json::{Value, json};
use swr_image_proc::{Chain, ChainError};
use swr_storage::Area;
use swr_storage::index::IndexedProduct;
use swr_storage::processing::{self, DeleteError, NewProcessing, Record};

use crate::enhance::{EnhanceError, SavedEnhancement};
use crate::manager::Shared;

/// The version of the software that makes the records.
pub const SOFTWARE_VERSION: &str = env!("CARGO_PKG_VERSION");
/// The kind of a version made by a chain.
pub const CHAIN: &str = "chain";

/// A processing record, as the API tells it.
#[derive(Clone, Debug, PartialEq)]
pub struct ProcessingEntry {
    /// The identifier of the derived version.
    pub id: String,
    /// `chain`, `composition` or `composite`.
    pub kind: String,
    /// The chain: `[{id, version, parameters}]`; empty for a recipe.
    pub chain: Value,
    /// The recipe of a composition or composite.
    pub recipe: Option<Value>,
    /// When it was made.
    pub created_at: SystemTime,
    /// The software version that made it.
    pub software_version: String,
    /// The parents: role (or slot), identifier, and whether the original is still in the index.
    pub parents: Vec<(String, String, bool)>,
}

/// Why a chain could not be applied to another original.
#[derive(Clone, Debug, PartialEq)]
pub enum ReapplyError {
    /// The version has no processing record.
    NoRecord,
    /// The version was made from a recipe: it is applied again through the composition resources.
    NotAChain,
    /// An operation or version of the chain is not in this build, or a parameter no longer holds.
    Unavailable(ChainError),
    /// The enhancement itself failed.
    Enhance(EnhanceError),
}

/// Writes the record of a saved chain version.
pub(crate) fn record_chain(
    shared: &Shared,
    product: &IndexedProduct,
    chain: &Chain,
    id: &str,
    now: SystemTime,
) -> Result<(), EnhanceError> {
    let text = serde_json::to_string(&chain.to_json()).unwrap_or_default();
    record(
        shared,
        &NewProcessing {
            derived_id: id,
            kind: CHAIN,
            chain: &text,
            recipe: None,
            parents: &[("", product.entry.id.as_str())],
            created_at: now,
            software_version: SOFTWARE_VERSION,
        },
    )
}

/// Writes the record of a saved composition or composite: `parents` are the role (or slot) and the
/// identifier of every source, in order; `recipe` is the recipe as JSON.
pub(crate) fn record_recipe(
    shared: &Shared,
    kind: &str,
    recipe: &Value,
    parents: &[(String, String)],
    id: &str,
    now: SystemTime,
) -> Result<(), EnhanceError> {
    let text = serde_json::to_string(recipe).unwrap_or_default();
    let parents: Vec<(&str, &str)> = parents
        .iter()
        .map(|(role, parent)| (role.as_str(), parent.as_str()))
        .collect();
    record(
        shared,
        &NewProcessing {
            derived_id: id,
            kind,
            chain: "[]",
            recipe: Some(&text),
            parents: &parents,
            created_at: now,
            software_version: SOFTWARE_VERSION,
        },
    )
}

fn record(shared: &Shared, new: &NewProcessing<'_>) -> Result<(), EnhanceError> {
    processing::record_blocking(&shared.database, new)
        .map_err(|_| EnhanceError::NotStored("the processing history could not be stored"))
}

impl crate::ImageIndex {
    fn entry_of(&self, record: Record) -> ProcessingEntry {
        let parents = record
            .parents
            .into_iter()
            .map(|parent| {
                let present = swr_storage::index::get_blocking(&self.shared.database, &parent.id)
                    .ok()
                    .flatten()
                    .is_some();
                (parent.role, parent.id, present)
            })
            .collect();
        ProcessingEntry {
            id: record.derived_id,
            kind: record.kind,
            chain: serde_json::from_str(&record.chain).unwrap_or_else(|_| json!([])),
            recipe: record.recipe.and_then(|r| serde_json::from_str(&r).ok()),
            created_at: record.created_at,
            software_version: record.software_version,
            parents,
        }
    }

    /// The processing history of the original `id`: every derived version made from it (alone or
    /// with other originals), oldest first. Reads the database: meant for a thread that may block.
    #[must_use]
    pub fn processing_history(&self, id: &str) -> Vec<ProcessingEntry> {
        processing::for_original_blocking(&self.shared.database, id)
            .unwrap_or_default()
            .into_iter()
            .map(|record| self.entry_of(record))
            .collect()
    }

    /// The record of the derived version `id`, when it has one. Reads the database.
    #[must_use]
    pub fn processing_of(&self, id: &str) -> Option<ProcessingEntry> {
        processing::get_blocking(&self.shared.database, id)
            .ok()
            .flatten()
            .map(|record| self.entry_of(record))
    }

    /// Applies the chain of the derived version `version` to the original `product` and stores the
    /// result as a derived version of it. The chain is read again against the operations of this
    /// build: an operation or version that is no longer available refuses it with the step.
    /// Blocks until the worker has finished: meant for a thread that may block.
    ///
    /// # Errors
    ///
    /// [`ReapplyError`].
    pub fn processing_reapply(
        &self,
        version: &str,
        product: &IndexedProduct,
    ) -> Result<SavedEnhancement, ReapplyError> {
        let record = self.processing_of(version).ok_or(ReapplyError::NoRecord)?;
        if record.kind != CHAIN {
            return Err(ReapplyError::NotAChain);
        }
        let chain = Self::enhancement_chain(&record.chain).map_err(ReapplyError::Unavailable)?;
        self.enhance_save(product, &chain)
            .map_err(ReapplyError::Enhance)
    }

    /// Deletes the derived version `id`: its file and its rows together. An original is refused.
    /// Returns `false` when there is no such version.
    ///
    /// # Errors
    ///
    /// [`DeleteError`].
    pub fn processing_delete(&self, id: &str) -> Result<bool, DeleteError> {
        let parents = self.processing_of(id).map(|entry| entry.parents);
        let deleted = processing::delete_derived_blocking(
            &self.shared.database,
            &(self.shared.directories)(Area::Derived),
            id,
        )?;
        if deleted {
            let now = SystemTime::now();
            let mut seen: Vec<&str> = Vec::new();
            for (_, parent, _) in parents.iter().flatten() {
                if !seen.contains(&parent.as_str()) {
                    seen.push(parent);
                    let _ = self.shared.history.append(
                        parent,
                        now,
                        "derived_deleted",
                        &json!({"version": id}),
                    );
                }
            }
        }
        Ok(deleted)
    }
}
