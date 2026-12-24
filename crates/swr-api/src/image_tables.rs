// SPDX-License-Identifier: GPL-3.0-or-later

//! The tables of the colour operations (task 103): the built-in catalog with the credit of every
//! entry, and the library of tables the operator imported.
//!
//! An imported file is untrusted input. It is limited in size (`MAX_BYTES`), read by
//! [`swr_image::table_import`] (text, a Goestools gradient block or a PNG strip), validated to the
//! last value, and stored as its canonical **text** in one small JSON file of
//! `<data directory>/image-tables/`: never as the uploaded bytes, never executed, never served
//! back as a file. The name given is reduced to an identifier of lowercase letters, digits and
//! `-` before it is used in a path. A table in the library is used by copying its `definition` into
//! the `custom` parameter of a step, so a chain holds the whole table and does not depend on the
//! library afterwards.

use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path as FsPath, PathBuf};
use std::time::SystemTime;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use swr_core::{ErrorClass, FieldError};
use swr_image::table_import::{self, Format, ImportError, Request, Table};
use swr_image_proc::catalog::{self, Credit, Entry, Kind};
use swr_image_proc::format::MAX_TEXT_BYTES;

use crate::json::JsonBody;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the tables (`GET` lists, `POST` imports).
pub const IMAGE_TABLES_PATH: &str = "/api/v1/image-tables";
/// Path of one imported table (`DELETE`).
pub const IMAGE_TABLE_PATH: &str = "/api/v1/image-tables/{id}";

/// The folder of the library, under the data directory.
const FOLDER: &str = "image-tables";
/// Most tables the library holds.
pub const MAX_IMPORTED: usize = 64;
/// Longest name, in characters.
const MAX_NAME: usize = 40;
/// Largest file the library reads back, in octets (a stored table is at most about 10 KiB).
const MAX_STORED_BYTES: u64 = 32 * 1024;

fn failure(code: &'static str, class: ErrorClass, message: impl Into<String>) -> swr_core::Error {
    swr_core::Error::new("image", code, class, message)
}

fn invalid(field: &str, message: &str) -> ApiFailure {
    ApiFailure::from(
        failure(
            "image.invalid_table",
            ErrorClass::InvalidInput,
            "The table is not valid.",
        )
        .with_field(FieldError {
            field: field.to_owned(),
            code: "image.invalid_table",
            message: message.to_owned(),
        }),
    )
}

fn unavailable() -> ApiFailure {
    ApiFailure::from(failure(
        "image.tables_unavailable",
        ErrorClass::TemporarilyUnavailable,
        "The tables cannot be read or written now.",
    ))
}

fn folder(context: &ApiContext) -> Result<PathBuf, ApiFailure> {
    context
        .storage()
        .map(|storage| storage.data_dir.join(FOLDER))
        .ok_or_else(|| ApiFailure::api(crate::error::ApiError::NotImplemented))
}

// ---- what is stored ----------------------------------------------------------------------------

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Stored {
    version: u32,
    id: String,
    kind: String,
    name: String,
    unit: String,
    definition: String,
    entries: usize,
    range_milli: Option<(i64, i64)>,
    transparent: bool,
    format: String,
    created_at: String,
}

fn kind_of(name: &str) -> Option<Kind> {
    match name {
        "lut" => Some(Kind::Lut),
        "colormap" => Some(Kind::ColorMap),
        "gradient" => Some(Kind::Gradient),
        _ => None,
    }
}

/// A name reduced to an identifier: lowercase letters, digits and `-`, one `-` between words.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_owned()
}

fn read_all(dir: &FsPath) -> Vec<Stored> {
    let Ok(listing) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<Stored> = listing
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .take(MAX_IMPORTED * 2)
        .filter_map(|entry| {
            let file = fs::File::open(entry.path()).ok()?;
            let mut bytes = Vec::new();
            std::io::Read::take(file, MAX_STORED_BYTES + 1)
                .read_to_end(&mut bytes)
                .ok()?;
            if bytes.len() as u64 > MAX_STORED_BYTES {
                return None;
            }
            let stored: Stored = serde_json::from_slice(&bytes).ok()?;
            // The identifier is the name of the file: a file that says otherwise is not read.
            let file_id = entry.path().file_stem()?.to_str()?.to_owned();
            (stored.version == 1 && stored.id == file_id && slug(&stored.id) == stored.id)
                .then_some(stored)
        })
        .collect();
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found
}

/// Writes `stored` as a new file, atomically: a temporary file is written and renamed, and an
/// existing table of the same identifier is never replaced.
fn write_new(dir: &FsPath, stored: &Stored) -> Result<(), ApiFailure> {
    swr_core::permissions::create_data_dirs(dir).map_err(|_| unavailable())?;
    let target = dir.join(format!("{}.json", stored.id));
    if target.exists() {
        return Err(ApiFailure::from(failure(
            "image.table_exists",
            ErrorClass::Conflict,
            "A table with this name already exists.",
        )));
    }
    let temporary = dir.join(format!("{}.json.tmp", stored.id));
    let bytes = serde_json::to_vec_pretty(stored).map_err(|_| unavailable())?;
    let mut file = fs::File::create(&temporary).map_err(|_| unavailable())?;
    file.write_all(&bytes)
        .and_then(|()| file.sync_all())
        .map_err(|_| {
            let _ = fs::remove_file(&temporary);
            unavailable()
        })?;
    fs::rename(&temporary, &target).map_err(|_| {
        let _ = fs::remove_file(&temporary);
        unavailable()
    })
}

// ---- the list ----------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CreditBody {
    source: &'static str,
    author: &'static str,
    license: &'static str,
    url: &'static str,
    note: &'static str,
}

impl From<&Credit> for CreditBody {
    fn from(credit: &Credit) -> Self {
        Self {
            source: credit.source,
            author: credit.author,
            license: credit.license,
            url: credit.url,
            note: credit.note,
        }
    }
}

#[derive(Debug, Serialize)]
struct Range {
    min: f64,
    max: f64,
}

#[allow(clippy::cast_precision_loss)]
fn range_of(milli: Option<(i64, i64)>) -> Option<Range> {
    milli.map(|(a, b)| Range {
        min: a as f64 / 1000.0,
        max: b as f64 / 1000.0,
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BuiltinBody {
    id: &'static str,
    kind: &'static str,
    title: &'static str,
    description: &'static str,
    unit: &'static str,
    range: Option<Range>,
    transparent: bool,
    credit: CreditBody,
}

fn builtin_body(entry: &Entry) -> BuiltinBody {
    BuiltinBody {
        id: entry.id,
        kind: entry.kind.name(),
        title: entry.title,
        description: entry.description,
        unit: entry.unit,
        range: range_of(entry.range),
        transparent: entry.transparent,
        credit: CreditBody::from(entry.credit),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ImportedBody {
    id: String,
    kind: String,
    name: String,
    unit: String,
    /// The table as text: the value of the `custom` parameter of the step that uses it.
    definition: String,
    entries: usize,
    range: Option<Range>,
    transparent: bool,
    format: String,
    created_at: String,
}

fn imported_body(stored: Stored) -> ImportedBody {
    ImportedBody {
        id: stored.id,
        kind: stored.kind,
        name: stored.name,
        unit: stored.unit,
        definition: stored.definition,
        entries: stored.entries,
        range: range_of(stored.range_milli),
        transparent: stored.transparent,
        format: stored.format,
        created_at: stored.created_at,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_field_names)] // The JSON names of the API contract.
struct Limits {
    /// Largest file an import reads, in octets.
    max_bytes: usize,
    /// Most pixels of a PNG strip.
    max_strip: usize,
    /// Most imported tables.
    max_imported: usize,
    /// Longest text a step can carry, in octets: the limit of a stored table.
    max_text_bytes: usize,
    /// Longest name.
    max_name: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TablesBody {
    builtin: Vec<BuiltinBody>,
    imported: Vec<ImportedBody>,
    limits: Limits,
}

/// `GET /api/v1/image-tables`: the built-in lookup tables, colour maps and gradients, each with its
/// origin and license, and the tables the operator imported. No parameter is accepted.
pub(crate) async fn list(
    State(context): State<ApiContext>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Result<Response, ApiFailure> {
    if raw.as_deref().is_some_and(|q| !q.is_empty()) {
        return Err(invalid("query", "The list takes no parameter."));
    }
    let dir = folder(&context)?;
    let imported = tokio::task::spawn_blocking(move || read_all(&dir))
        .await
        .map_err(|_| ApiFailure::api(crate::error::ApiError::Internal))?;
    Ok(json_response(
        StatusCode::OK,
        &TablesBody {
            builtin: catalog::entries().iter().map(builtin_body).collect(),
            imported: imported.into_iter().map(imported_body).collect(),
            limits: Limits {
                max_bytes: table_import::MAX_BYTES,
                max_strip: table_import::MAX_STRIP,
                max_imported: MAX_IMPORTED,
                max_text_bytes: MAX_TEXT_BYTES,
                max_name: MAX_NAME,
            },
        },
    ))
}

// ---- the import --------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct ImportRequest {
    /// `lut`, `colormap` or `gradient`.
    kind: String,
    /// The name; reduced to the identifier of the table.
    name: String,
    /// `text`, `goestools` or `png-strip`.
    format: String,
    /// The file as text (the `text` and `goestools` formats).
    data: Option<String>,
    /// The file as standard base64 (any format; the one of a PNG strip).
    data_base64: Option<String>,
    /// The unit of a gradient the file does not give.
    unit: Option<String>,
    /// The value of the first pixel of a PNG strip gradient.
    min: Option<f64>,
    /// The value of the last pixel of a PNG strip gradient.
    max: Option<f64>,
}

/// Decodes standard base64 (padding optional, no line breaks), refusing anything else and more than
/// `limit` octets.
pub(crate) fn base64_decode(text: &str, limit: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0_u32, 0_u32);
    for byte in text.trim_end_matches('=').bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push(u8::try_from((bits >> count) & 0xff).ok()?);
            if out.len() > limit {
                return None;
            }
        }
    }
    Some(out)
}

fn import_failure(error: ImportError) -> ApiFailure {
    let class = match error {
        ImportError::TooLarge => ErrorClass::ResourceLimitExceeded,
        ImportError::Unsupported(_) => ErrorClass::Unsupported,
        ImportError::Malformed(_) | ImportError::MissingRange => ErrorClass::InvalidInput,
    };
    ApiFailure::from(
        failure(
            "image.invalid_table",
            class,
            format!("The table was not imported: {}.", error.reason()),
        )
        .with_field(FieldError {
            field: "data".to_owned(),
            code: "image.invalid_table",
            message: error.reason().to_owned(),
        }),
    )
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ImportedBodies {
    items: Vec<ImportedBody>,
}

/// `POST /api/v1/image-tables`, body `{"kind", "name", "format", "data" | "dataBase64", "unit"?,
/// "min"?, "max"?}`: reads the file, validates every value and stores the table in the library
/// under the identifier made of the name (a Goestools file with several gradients stores one table
/// per block, named `<name>-<block>`). `201` with the stored tables; `400 image.invalid_table`
/// names what is wrong, `409 image.table_exists` for a name taken, `429` when the library is full.
#[allow(clippy::too_many_lines)] // One linear sequence; splitting it would scatter the steps.
pub(crate) async fn import(
    State(context): State<ApiContext>,
    JsonBody(body): JsonBody<ImportRequest>,
) -> Result<Response, ApiFailure> {
    let dir = folder(&context)?;
    let kind =
        kind_of(&body.kind).ok_or_else(|| invalid("kind", "Use lut, colormap or gradient."))?;
    let format = Format::from_name(&body.format)
        .ok_or_else(|| invalid("format", "Use text, goestools or png-strip."))?;
    let name = body.name.trim().to_owned();
    if name.is_empty()
        || name.chars().count() > MAX_NAME
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-'))
        || slug(&name).is_empty()
    {
        return Err(invalid(
            "name",
            "Use 1 to 40 letters, digits, spaces, dots, dashes or underscores.",
        ));
    }
    let bytes = match (&body.data, &body.data_base64) {
        (Some(text), None) => text.clone().into_bytes(),
        (None, Some(encoded)) => {
            base64_decode(encoded, table_import::MAX_BYTES).ok_or_else(|| {
                invalid(
                    "dataBase64",
                    "The data is not valid base64 of at most 64 KiB.",
                )
            })?
        }
        _ => return Err(invalid("data", "Give the file as data or as dataBase64.")),
    };
    let unit = body.unit.clone().unwrap_or_else(|| {
        if kind == Kind::Gradient {
            "K".to_owned()
        } else {
            String::new()
        }
    });
    let range = match (body.min, body.max) {
        (Some(a), Some(b)) => Some((
            swr_image_proc::to_milli(a)
                .ok_or_else(|| invalid("min", "The value is out of range."))?,
            swr_image_proc::to_milli(b)
                .ok_or_else(|| invalid("max", "The value is out of range."))?,
        )),
        (None, None) => None,
        _ => return Err(invalid("min", "Give both min and max, or neither.")),
    };
    let created_at = format_time(SystemTime::now());
    let format_name = format.name().to_owned();
    let stored = tokio::task::spawn_blocking(move || -> Result<Vec<Stored>, ApiFailure> {
        let tables: Vec<Table> = table_import::import(&Request {
            kind,
            format,
            bytes: &bytes,
            unit: &unit,
            range,
        })
        .map_err(import_failure)?;
        let existing = read_all(&dir);
        if existing.len() + tables.len() > MAX_IMPORTED {
            return Err(ApiFailure::from(failure(
                "image.too_many_tables",
                ErrorClass::ResourceLimitExceeded,
                "The library already holds the most tables it can.",
            )));
        }
        let several = tables.len() > 1;
        let mut made = Vec::with_capacity(tables.len());
        for table in tables {
            let label = match (&table.name, several) {
                (Some(block), true) => format!("{name}-{block}"),
                _ => name.clone(),
            };
            let id = slug(&label);
            if id.is_empty() || id.len() > MAX_NAME + 8 {
                return Err(invalid("name", "The name gives no identifier."));
            }
            made.push(Stored {
                version: 1,
                id,
                kind: table.kind.name().to_owned(),
                name: label,
                unit: table.unit,
                definition: table.definition,
                entries: table.entries,
                range_milli: table.range,
                transparent: table.transparent,
                format: format_name.clone(),
                created_at: created_at.clone(),
            });
        }
        // The identifiers are checked before any file is written, so a refused import leaves
        // nothing behind.
        for (i, item) in made.iter().enumerate() {
            if existing.iter().any(|e| e.id == item.id) || made[..i].iter().any(|e| e.id == item.id)
            {
                return Err(ApiFailure::from(failure(
                    "image.table_exists",
                    ErrorClass::Conflict,
                    "A table with this name already exists.",
                )));
            }
        }
        for item in &made {
            write_new(&dir, item)?;
        }
        Ok(made)
    })
    .await
    .map_err(|_| ApiFailure::api(crate::error::ApiError::Internal))??;
    for table in &stored {
        swr_logging::image!(
            info,
            table = table.id,
            kind = table.kind,
            entries = table.entries,
            "an image table was imported"
        );
    }
    Ok(json_response(
        StatusCode::CREATED,
        &ImportedBodies {
            items: stored.into_iter().map(imported_body).collect(),
        },
    ))
}

/// `DELETE /api/v1/image-tables/{id}`: removes an imported table from the library (never a built-in
/// one, never an image or a stored version: a step keeps the table it carries).
pub(crate) async fn remove(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let dir = folder(&context)?;
    if id.is_empty() || id.len() > MAX_NAME + 8 || slug(&id) != id {
        return Err(not_found());
    }
    let id_for_task = id.clone();
    tokio::task::spawn_blocking(move || {
        let path = dir.join(format!("{id_for_task}.json"));
        if !path.is_file() {
            return Err(not_found());
        }
        fs::remove_file(&path).map_err(|_| unavailable())
    })
    .await
    .map_err(|_| ApiFailure::api(crate::error::ApiError::Internal))??;
    swr_logging::image!(info, table = id, "an image table was removed");
    let mut response = Response::new(axum::body::Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    Ok(response)
}

fn not_found() -> ApiFailure {
    ApiFailure::from(failure(
        "image.table_not_found",
        ErrorClass::NotFound,
        "There is no imported table with this identifier.",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_becomes_an_identifier_of_letters_digits_and_dashes() {
        assert_eq!(slug("My CH13 map"), "my-ch13-map");
        assert_eq!(slug("  --a__b.. "), "a-b");
        assert_eq!(slug("../../etc/passwd"), "etc-passwd");
        assert_eq!(slug("..."), "");
        assert_eq!(slug("Café"), "caf");
    }

    #[test]
    fn base64_is_decoded_strictly_and_within_a_limit() {
        assert_eq!(base64_decode("aGVsbG8=", 100).unwrap(), b"hello");
        assert_eq!(base64_decode("aGVsbG8", 100).unwrap(), b"hello");
        assert_eq!(base64_decode("", 100).unwrap(), b"");
        assert!(base64_decode("aGVs bG8=", 100).is_none());
        assert!(base64_decode("aGVsbG8*", 100).is_none());
        assert!(base64_decode("aGVsbG8=", 3).is_none());
    }
}
