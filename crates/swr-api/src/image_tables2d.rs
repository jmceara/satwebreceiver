// SPDX-License-Identifier: GPL-3.0-or-later

//! The two-dimensional false colour tables (task 105): `GET /api/v1/image-tables-2d` lists the
//! built-in ones (with their credit) and the imported ones, `POST` imports a table from a PNG (and
//! optionally a channel 02 curve), `DELETE /api/v1/image-tables-2d/{id}` removes an imported one. The
//! rules are those of [`swr_image::table2d`]: 256 x 256 RGB or RGBA at 8 bits, at most 512 KiB, an
//! identifier of lower case letters, digits and single dashes, built-in identifiers never taken.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use swr_core::{ErrorClass, FieldError};
use swr_image::table2d::{self, Library, Table2dError};
use swr_image_proc::false_colour;

use crate::image_tables::base64_decode;
use crate::json::JsonBody;
use crate::response::{ApiFailure, json_response};
use crate::system::ApiContext;

/// The collection.
pub const IMAGE_TABLES_2D_PATH: &str = "/api/v1/image-tables-2d";
/// One imported table.
pub const IMAGE_TABLE_2D_PATH: &str = "/api/v1/image-tables-2d/{id}";

fn failure(code: &'static str, class: ErrorClass, message: &str) -> ApiFailure {
    ApiFailure::from(swr_core::Error::new("image", code, class, message))
}

fn field_failure(field: &str, code: &'static str, message: &str) -> ApiFailure {
    ApiFailure::from(
        swr_core::Error::new(
            "image",
            code,
            ErrorClass::InvalidInput,
            "The table is not valid.",
        )
        .with_field(FieldError {
            field: field.to_owned(),
            code,
            message: message.to_owned(),
        }),
    )
}

fn library(context: &ApiContext) -> Result<Library, ApiFailure> {
    context
        .storage()
        .map(|storage| Library::new(storage.data_dir.join(table2d::FOLDER)))
        .ok_or_else(|| ApiFailure::api(crate::error::ApiError::NotImplemented))
}

fn refusal(error: Table2dError, field: &str) -> ApiFailure {
    match error {
        Table2dError::InvalidId => field_failure(
            "id",
            "image.invalid_table",
            "Use 1 to 48 lower case letters, digits and single dashes.",
        ),
        Table2dError::InvalidTitle => field_failure(
            "title",
            "image.invalid_table",
            "Use 1 to 80 printable characters.",
        ),
        Table2dError::TooLarge => field_failure(
            field,
            "image.invalid_table",
            "The PNG is larger than 512 KiB.",
        ),
        Table2dError::Unreadable => field_failure(
            field,
            "image.invalid_table",
            "The file is not a PNG this build can read.",
        ),
        Table2dError::WrongSize => field_failure(
            field,
            "image.invalid_table",
            "A table is 256 x 256 pixels and a curve 256 x 1.",
        ),
        Table2dError::WrongFormat => field_failure(
            field,
            "image.invalid_table",
            "A table is 8-bit RGB or RGBA and a curve 8-bit grayscale.",
        ),
        Table2dError::Exists => failure(
            "image.table_exists",
            ErrorClass::Conflict,
            "A table with this identifier already exists.",
        ),
        Table2dError::Full => failure(
            "image.table_library_full",
            ErrorClass::Conflict,
            "The library holds the most tables it can.",
        ),
        Table2dError::NotFound => failure(
            "image.table_not_found",
            ErrorClass::NotFound,
            "There is no imported table with this identifier.",
        ),
        Table2dError::Unavailable => failure(
            "image.table_unavailable",
            ErrorClass::TemporarilyUnavailable,
            "The tables cannot be read or written now.",
        ),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CreditBody {
    source: &'static str,
    author: &'static str,
    license: &'static str,
    url: &'static str,
    note: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct BuiltinBody {
    id: &'static str,
    title: &'static str,
    /// The curve of the rows it is meant to be used with (empty when it has none).
    curve: &'static str,
    /// The curve of the columns it is meant to be used with (empty when it has none).
    column_curve: &'static str,
    credit: CreditBody,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ImportedBody {
    id: String,
    title: String,
    has_curve: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ListBody {
    builtin: Vec<BuiltinBody>,
    imported: Vec<ImportedBody>,
    max_tables: usize,
    max_png_bytes: usize,
}

pub(crate) async fn list(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let library = library(&context)?;
    let imported = tokio::task::spawn_blocking(move || library.list())
        .await
        .map_err(|_| ApiFailure::api(crate::error::ApiError::Internal))?;
    let builtin = false_colour::entries()
        .iter()
        .map(|e| BuiltinBody {
            id: e.id,
            title: e.title,
            curve: e.curve,
            column_curve: e.column_curve,
            credit: CreditBody {
                source: e.credit.source,
                author: e.credit.author,
                license: e.credit.license,
                url: e.credit.url,
                note: e.credit.note,
            },
        })
        .collect();
    Ok(json_response(
        StatusCode::OK,
        &ListBody {
            builtin,
            imported: imported
                .into_iter()
                .map(|i| ImportedBody {
                    id: i.id,
                    title: i.title,
                    has_curve: i.has_curve,
                })
                .collect(),
            max_tables: table2d::MAX_TABLES,
            max_png_bytes: table2d::MAX_PNG_BYTES,
        },
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct ImportRequest {
    /// The identifier a recipe's `merge.table` names.
    id: String,
    /// What the interface shows.
    title: String,
    /// The table, a PNG of 256 x 256 pixels, as standard base64.
    table_png_base64: String,
    /// The curve of the rows, a PNG of 256 x 1 pixels, as standard base64; it is named by the same
    /// identifier as a `merge.curve`.
    curve_png_base64: Option<String>,
    /// Replaces an imported table with the same identifier.
    #[serde(default)]
    replace: bool,
}

pub(crate) async fn import(
    State(context): State<ApiContext>,
    JsonBody(body): JsonBody<ImportRequest>,
) -> Result<Response, ApiFailure> {
    let library = library(&context)?;
    let limit = table2d::MAX_PNG_BYTES;
    let table_png = base64_decode(&body.table_png_base64, limit).ok_or_else(|| {
        field_failure(
            "tablePngBase64",
            "image.invalid_table",
            "The data is not valid base64 of at most 512 KiB.",
        )
    })?;
    let curve_png = match &body.curve_png_base64 {
        Some(text) => Some(base64_decode(text, limit).ok_or_else(|| {
            field_failure(
                "curvePngBase64",
                "image.invalid_table",
                "The data is not valid base64 of at most 512 KiB.",
            )
        })?),
        None => None,
    };
    let table = table2d::parse_table(&table_png).map_err(|e| refusal(e, "tablePngBase64"))?;
    let curve = match &curve_png {
        Some(png) => Some(table2d::parse_curve(png).map_err(|e| refusal(e, "curvePngBase64"))?),
        None => None,
    };
    let (id, title, replace) = (body.id.clone(), body.title.clone(), body.replace);
    let has_curve = curve.is_some();
    let (stored_id, stored_title) = (id.clone(), title.clone());
    tokio::task::spawn_blocking(move || library.save(&id, &title, &table, curve.as_ref(), replace))
        .await
        .map_err(|_| ApiFailure::api(crate::error::ApiError::Internal))?
        .map_err(|e| refusal(e, "id"))?;
    swr_logging::image!(
        info,
        table = stored_id,
        "a two-dimensional table was imported"
    );
    Ok(json_response(
        StatusCode::CREATED,
        &ImportedBody {
            id: stored_id,
            title: stored_title,
            has_curve,
        },
    ))
}

pub(crate) async fn remove(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let library = library(&context)?;
    let id_for_task = id.clone();
    tokio::task::spawn_blocking(move || library.delete(&id_for_task))
        .await
        .map_err(|_| ApiFailure::api(crate::error::ApiError::Internal))?
        .map_err(|e| refusal(e, "id"))?;
    swr_logging::image!(info, table = id, "a two-dimensional table was removed");
    let mut response = Response::new(axum::body::Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    Ok(response)
}
