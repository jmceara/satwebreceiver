// SPDX-License-Identifier: GPL-3.0-or-later

//! The processing history of the Web API (task 106): the derived versions made from an original with
//! the chain (operations, versions and parameters) or the recipe, the date and the software version
//! of each; the chain of one version; a chain applied again to another original; and the deletion of
//! a derived version. An original is never deleted through these resources.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;
use swr_core::ErrorClass;
use swr_image::processing::{ProcessingEntry, ReapplyError};
use swr_storage::processing::DeleteError;

use crate::enhance::VersionBody;
use crate::enhance::{blocking_failed, chain_failure, enhance_failure, failure, version_body};
use crate::products::{database_failure, find, services};
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the processing history of an original (`GET`).
pub const PRODUCT_PROCESSING_PATH: &str = "/api/v1/products/{id}/processing";
/// Path of the processing record of one derived version (`GET`).
pub const PRODUCT_PROCESSING_VERSION_PATH: &str = "/api/v1/products/{id}/processing/{version}";
/// Path that applies the chain of a derived version to the product `id` (`POST`).
pub const PRODUCT_PROCESSING_REAPPLY_PATH: &str =
    "/api/v1/products/{id}/processing/{version}/reapply";
/// Path of a derived version of a product (`DELETE`).
pub const PRODUCT_DERIVED_PATH: &str = "/api/v1/products/{id}/enhancements/{version}";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ParentBody {
    /// The role (red, green, blue) or the slot of a composite; absent for a chain.
    #[serde(skip_serializing_if = "String::is_empty")]
    role: String,
    id: String,
    /// The original is still in the index.
    available: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct EntryBody {
    id: String,
    /// `chain`, `composition` or `composite`.
    kind: String,
    /// The steps: `{id, version, parameters}`; empty for a recipe.
    chain: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    recipe: Option<Value>,
    created_at: String,
    software_version: String,
    parents: Vec<ParentBody>,
    /// Whether this build can apply the chain again (every operation and version is known).
    reapplicable: bool,
}

fn entry_body(entry: ProcessingEntry) -> EntryBody {
    let reapplicable = entry.kind == swr_image::processing::CHAIN
        && swr_image::ImageIndex::enhancement_chain(&entry.chain).is_ok();
    EntryBody {
        id: entry.id,
        kind: entry.kind,
        chain: entry.chain,
        recipe: entry.recipe,
        created_at: format_time(entry.created_at),
        software_version: entry.software_version,
        parents: entry
            .parents
            .into_iter()
            .map(|(role, id, available)| ParentBody {
                role,
                id,
                available,
            })
            .collect(),
        reapplicable,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryBody {
    items: Vec<EntryBody>,
}

/// `GET /api/v1/products/{id}/processing`: every derived version made from the original, alone or
/// with other originals, oldest first, each with its chain or recipe, its parents, its date and the
/// software version that made it.
pub(crate) async fn history(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let product = find(&context, &id).await?;
    let index = services(&context)?.index.clone();
    let items = tokio::task::spawn_blocking(move || {
        index
            .processing_history(&product.entry.id)
            .into_iter()
            .map(entry_body)
            .collect::<Vec<_>>()
    })
    .await
    .map_err(blocking_failed)?;
    Ok(json_response(StatusCode::OK, &HistoryBody { items }))
}

fn not_found() -> ApiFailure {
    ApiFailure::from(failure(
        "image.version_not_found",
        ErrorClass::NotFound,
        "This product has no such version.",
    ))
}

/// The record of `version` when it is a version made from `id`.
async fn record_of(
    context: &ApiContext,
    id: &str,
    version: &str,
) -> Result<ProcessingEntry, ApiFailure> {
    let product = find(context, id).await?;
    if !swr_image::export::is_version_id(version) {
        return Err(not_found());
    }
    let index = services(context)?.index.clone();
    let version = version.to_owned();
    tokio::task::spawn_blocking(move || {
        index.processing_of(&version).filter(|entry| {
            entry
                .parents
                .iter()
                .any(|(_, parent, _)| *parent == product.entry.id)
        })
    })
    .await
    .map_err(blocking_failed)?
    .ok_or_else(not_found)
}

/// `GET /api/v1/products/{id}/processing/{version}`: the record of one version of the product.
pub(crate) async fn version(
    State(context): State<ApiContext>,
    Path((id, version)): Path<(String, String)>,
) -> Result<Response, ApiFailure> {
    let entry = record_of(&context, &id, &version).await?;
    Ok(json_response(StatusCode::OK, &entry_body(entry)))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReappliedBody {
    created: bool,
    version: VersionBody,
}

/// `POST /api/v1/products/{id}/processing/{version}/reapply`: applies the chain recorded for the
/// version `version` (of any original) to the product `id` and stores the result as a derived
/// version of it. `201` for a new version, `200` when the same chain had been stored on this original.
/// A chain whose operation or version is no longer available is refused (`image.invalid_chain` with
/// the step); a version made by a recipe is refused (`image.not_a_chain`); an unknown version is
/// `404 image.version_not_found`.
pub(crate) async fn reapply(
    State(context): State<ApiContext>,
    Path((id, version)): Path<(String, String)>,
) -> Result<Response, ApiFailure> {
    let target = find(&context, &id).await?;
    if !swr_image::export::is_version_id(&version) {
        return Err(not_found());
    }
    let index = services(&context)?.index.clone();
    let result = tokio::task::spawn_blocking(move || {
        let saved = index.processing_reapply(&version, &target)?;
        let body = version_body(&index, &target, &saved.id, &saved.reference);
        Ok::<_, ReapplyError>((saved.created, body))
    })
    .await
    .map_err(blocking_failed)?;
    let (created, version) = match result {
        Ok(done) => done,
        Err(ReapplyError::NoRecord) => return Err(not_found()),
        Err(ReapplyError::NotAChain) => {
            return Err(ApiFailure::from(failure(
                "image.not_a_chain",
                ErrorClass::InvalidInput,
                "This version was made from a recipe, not a chain: apply the recipe through the compositions.",
            )));
        }
        Err(ReapplyError::Unavailable(error)) => return Err(chain_failure(&error)),
        Err(ReapplyError::Enhance(error)) => return Err(enhance_failure(error, &id)),
    };
    Ok(json_response(
        if created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        &ReappliedBody { created, version },
    ))
}

/// `DELETE /api/v1/products/{id}/enhancements/{version}`: deletes a derived version of the product:
/// its file and its rows together. `204`. The originals are untouched; an identifier that is not a
/// derived version of the product is `404 image.version_not_found`, and an original is refused
/// (`409 image.not_a_derived_version`).
pub(crate) async fn delete_derived(
    State(context): State<ApiContext>,
    Path((id, version)): Path<(String, String)>,
) -> Result<Response, ApiFailure> {
    find(&context, &id).await?;
    if !swr_image::export::is_version_id(&version) {
        return Err(not_found());
    }
    let services = services(&context)?;
    let listed = crate::enhance::versions_of(services, &id).await?;
    if !listed.iter().any(|(known, _)| *known == version) {
        // An original, or a version of another product.
        let original = swr_storage::index::get(&services.database, &version)
            .await
            .map_err(database_failure)?
            .is_some_and(|product| product.parent_id.is_none());
        return Err(if original { not_derived() } else { not_found() });
    }
    let index = services.index.clone();
    let owned = version.clone();
    let result = tokio::task::spawn_blocking(move || index.processing_delete(&owned))
        .await
        .map_err(blocking_failed)?;
    match result {
        Ok(true) => {
            swr_logging::image!(
                info,
                product = id,
                version = version,
                "a derived version was deleted"
            );
            let mut response = Response::new(axum::body::Body::empty());
            *response.status_mut() = StatusCode::NO_CONTENT;
            Ok(response)
        }
        Ok(false) => Err(not_found()),
        Err(DeleteError::NotDerived) => Err(not_derived()),
        Err(DeleteError::HasDependants) => Err(ApiFailure::from(failure(
            "image.version_in_use",
            ErrorClass::Conflict,
            "Another version is made from this one.",
        ))),
        Err(DeleteError::Database(error)) => Err(database_failure(error)),
        Err(DeleteError::Io(_)) => Err(ApiFailure::from(failure(
            "image.file_unreadable",
            ErrorClass::Internal,
            "The file of the version could not be removed.",
        ))),
    }
}

fn not_derived() -> ApiFailure {
    ApiFailure::from(failure(
        "image.not_a_derived_version",
        ErrorClass::Conflict,
        "Only derived versions can be deleted here: an original is never deleted through this resource.",
    ))
}
