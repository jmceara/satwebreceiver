// SPDX-License-Identifier: GPL-3.0-or-later

//! The text search API (task 378): composite searches over the text database of the received
//! text (EMWIN bulletins and GOES DCS messages, task 376).
//!
//! - `GET /api/v1/text-search/catalog`: the sources, their fields, types and operators, and the
//!   limits. The screen of task 379 is built from it.
//! - `POST /api/v1/text-search/query`: a filter tree of groups (AND/OR, optionally negated) and
//!   conditions, the columns to show, up to three sort keys, a page and, on request, the total.
//! - `GET /api/v1/text-search/{source}/{id}`: one record whole.
//! - `/api/v1/text-search/filters`: the saved filters of the signed-in user.
//! - `POST /api/v1/text-search/export`: the same search as a CSV or JSON download.
//!
//! The routes are internal (a session and a permission); the public API of ADR-041 has no scope
//! for message text, and a later `texts:read` scope would need an amendment of the ADR. A token
//! never reaches them. Reading uses `receptions.view`, the export `images.export` (ADR-040
//! decision 7: no new permission).
//!
//! Safety: the request is parsed into typed values and checked against the fields catalogue (see
//! [`request`]); the engine only gets bound parameters. A search has a time limit that the engine
//! enforces (the statement is cancelled, not merely abandoned), at most two run at once for a
//! user and six in all, and every limit has its own error code. The text of a search is never
//! logged; the metrics count searches and time-outs only.

mod catalog;
mod export;
mod filters;
mod request;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::Extension;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use serde_json::{Map, Value};
use swr_auth::Principal;
use swr_core::ErrorClass;
use swr_storage::db::Database;
use swr_storage::text_index::{
    FieldValue, Filter, Operator, TextError, TextIndex, TextQuery, TextRow, TextSource,
};
use tokio::sync::Semaphore;

use crate::error::ApiError;
use crate::json::JsonBody;
use crate::products::database_failure;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};
use catalog::{FieldSpec, FieldType};
use request::{QueryRequest, Refusal};

pub(crate) use export::export;
pub(crate) use filters::{
    create as create_filter, delete as delete_filter, get as get_filter, list as list_filters,
    replace as replace_filter,
};

/// Path of the catalogue of sources, fields and operators.
pub const TEXT_SEARCH_CATALOG_PATH: &str = "/api/v1/text-search/catalog";
/// Path of the search.
pub const TEXT_SEARCH_QUERY_PATH: &str = "/api/v1/text-search/query";
/// Path of one record.
pub const TEXT_SEARCH_RECORD_PATH: &str = "/api/v1/text-search/{source}/{id}";
/// Path of the saved filters.
pub const TEXT_SEARCH_FILTERS_PATH: &str = "/api/v1/text-search/filters";
/// Path of one saved filter.
pub const TEXT_SEARCH_FILTER_PATH: &str = "/api/v1/text-search/filters/{id}";
/// Path of the download of a search as CSV or JSON.
pub const TEXT_SEARCH_EXPORT_PATH: &str = "/api/v1/text-search/export";

/// The longest text of a cell of the table, in characters; a longer one is cut and flagged. The
/// record route returns the whole text.
pub(crate) const CELL_CHARS: usize = 300;

/// The limits of the text search that a deployment or a test can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextSearchLimits {
    /// Searches at once for one user.
    pub per_user: u32,
    /// Searches at once in all.
    pub total: usize,
    /// Time a search may take before the engine cancels it.
    pub query_timeout: Duration,
    /// Time the count of a total may take; after it the answer has no total.
    pub count_timeout: Duration,
    /// Time one page of an export may take.
    pub export_page_timeout: Duration,
    /// Exports at once.
    pub exports: usize,
}

impl Default for TextSearchLimits {
    fn default() -> Self {
        Self {
            per_user: 2,
            total: 6,
            query_timeout: Duration::from_secs(5),
            count_timeout: Duration::from_secs(2),
            export_page_timeout: Duration::from_secs(15),
            exports: 2,
        }
    }
}

/// Who is searching, counted: the searches of a user and in all.
struct Gate {
    per_user: u32,
    total: usize,
    state: Mutex<(usize, HashMap<i64, u32>)>,
}

/// A place in the gate; leaving it (also when the client has gone) makes room.
pub(crate) struct Permit {
    gate: Arc<Gate>,
    owner: i64,
}

impl Gate {
    fn enter(self: &Arc<Self>, owner: i64) -> Option<Permit> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.0 >= self.total || state.1.get(&owner).copied().unwrap_or(0) >= self.per_user {
            return None;
        }
        state.0 += 1;
        *state.1.entry(owner).or_insert(0) += 1;
        Some(Permit {
            gate: Arc::clone(self),
            owner,
        })
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut state = self
            .gate
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        state.0 = state.0.saturating_sub(1);
        if let Some(count) = state.1.get_mut(&self.owner) {
            *count -= 1;
            if *count == 0 {
                state.1.remove(&self.owner);
            }
        }
    }
}

/// The text index, the database of the saved filters and the limits, for the resources.
#[derive(Clone)]
pub(crate) struct TextSearchServices {
    pub(crate) index: TextIndex,
    pub(crate) database: Database,
    pub(crate) limits: TextSearchLimits,
    gate: Arc<Gate>,
    pub(crate) exports: Arc<Semaphore>,
}

impl TextSearchServices {
    pub(crate) fn new(index: TextIndex, database: Database, limits: TextSearchLimits) -> Self {
        Self {
            index,
            database,
            limits,
            gate: Arc::new(Gate {
                per_user: limits.per_user,
                total: limits.total,
                state: Mutex::new((0, HashMap::new())),
            }),
            exports: Arc::new(Semaphore::new(limits.exports)),
        }
    }

    pub(crate) fn permit(&self, owner: i64) -> Result<Permit, ApiFailure> {
        self.gate.enter(owner).ok_or_else(|| {
            ApiFailure::from(
                swr_core::Error::new(
                    "textsearch",
                    "textsearch.too_many_queries",
                    ErrorClass::ResourceLimitExceeded,
                    "Too many searches are running. Try again in a moment.",
                )
                .with_retry_after_seconds(1),
            )
        })
    }
}

pub(crate) fn services(context: &ApiContext) -> Result<&TextSearchServices, ApiFailure> {
    context
        .text_search()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

/// The owner of the saved filters: the user, or 0 while authentication is not active.
pub(crate) fn owner(principal: Option<&Extension<Principal>>) -> i64 {
    principal.map_or(0, |Extension(p)| p.user_id)
}

fn refusal(code: &'static str, class: ErrorClass, message: &'static str) -> ApiFailure {
    ApiFailure::from(swr_core::Error::new("textsearch", code, class, message))
}

/// The failure for an error of the index.
pub(crate) fn text_failure(error: TextError) -> ApiFailure {
    match error {
        TextError::Timeout => refusal(
            "textsearch.query_timeout",
            ErrorClass::ResourceLimitExceeded,
            "The search took too long and was cancelled. Narrow the filter.",
        ),
        TextError::UnknownField | TextError::InvalidFilter(_) | TextError::InvalidQuery(_) => {
            refusal(
                "textsearch.invalid_filter",
                ErrorClass::InvalidInput,
                "The search is not valid.",
            )
        }
        TextError::Unavailable => refusal(
            "textsearch.unavailable",
            ErrorClass::TemporarilyUnavailable,
            "The text database is not available.",
        ),
        TextError::Database(error) => database_failure(error),
    }
}

/// Runs a blocking read of the index off the runtime workers.
pub(crate) async fn blocking<T, F>(work: F) -> Result<T, ApiFailure>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, TextError> + Send + 'static,
{
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => result.map_err(text_failure),
        Err(_) => Err(ApiFailure::api(ApiError::Internal)),
    }
}

// ---- Values of the answers. ----

/// A value of a field as JSON: times as RFC 3339 in UTC, booleans as booleans, an unknown value
/// as `null`. Text is returned as it is.
pub(crate) fn json_value(spec: &FieldSpec, value: &FieldValue) -> Value {
    match value {
        FieldValue::Null => Value::Null,
        FieldValue::Integer(v) => match spec.field_type {
            FieldType::Datetime => Value::String(format_time(request::time_of(*v))),
            FieldType::Boolean => Value::Bool(*v != 0),
            _ => Value::from(*v),
        },
        FieldValue::Real(v) => serde_json::Number::from_f64(*v).map_or(Value::Null, Value::Number),
        FieldValue::Text(t) => Value::String(t.clone()),
    }
}

/// `text` cut at [`CELL_CHARS`] characters, and whether it was cut.
fn cut_cell(text: &str) -> (String, bool) {
    match text.char_indices().nth(CELL_CHARS) {
        Some((end, _)) => (text[..end].to_owned(), true),
        None => (text.to_owned(), false),
    }
}

// ---- The catalogue. ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // the flags of the catalogue answer, one for each use
struct FieldBody {
    key: &'static str,
    label_key: String,
    #[serde(rename = "type")]
    field_type: &'static str,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    values: &'static [&'static str],
    filterable: bool,
    sortable: bool,
    selectable: bool,
    default_column: bool,
    operators: Vec<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceBody {
    key: &'static str,
    title: &'static str,
    title_key: String,
    record_count: u64,
    record_count_approximate: bool,
    oldest_at: Option<String>,
    newest_at: Option<String>,
    default_columns: Vec<&'static str>,
    fields: Vec<FieldBody>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LimitsBody {
    max_depth: usize,
    max_conditions: usize,
    max_in_values: usize,
    max_value_bytes: usize,
    default_page_size: u32,
    max_page_size: u32,
    max_sort_keys: usize,
    max_offset: u64,
    query_timeout_ms: u64,
    count_timeout_ms: u64,
    cell_chars: usize,
    saved_filters_per_user: u64,
    saved_filter_max_bytes: usize,
    export_max_rows: u64,
    export_max_bytes: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CatalogBody {
    sources: Vec<SourceBody>,
    types: HashMap<&'static str, Vec<&'static str>>,
    operators: Vec<&'static str>,
    export_formats: Vec<&'static str>,
    limits: LimitsBody,
}

/// `GET /api/v1/text-search/catalog`.
pub(crate) async fn catalog_route(
    State(context): State<ApiContext>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let index = services.index.clone();
    let timeout = services.limits.count_timeout;
    let counts = blocking(move || {
        let deadline = Instant::now() + timeout;
        TextSource::ALL
            .into_iter()
            .map(
                |source| match index.count_until(source, None, Some(deadline)) {
                    Ok(n) => Ok((source, Some(n))),
                    Err(TextError::Timeout) => Ok((source, None)),
                    Err(e) => Err(e),
                },
            )
            .collect::<Result<Vec<_>, _>>()
    })
    .await?;
    let current = services.index.status();
    let sources = TextSource::ALL
        .into_iter()
        .map(|source| {
            let stats = match source {
                TextSource::Bulletins => current.store.bulletins,
                TextSource::Dcs => current.store.dcs,
            };
            let counted = counts
                .iter()
                .find(|(s, _)| *s == source)
                .and_then(|(_, n)| *n);
            let time = |ms: Option<i64>| ms.map(|ms| format_time(request::time_of(ms)));
            let fields = catalog::fields(source);
            SourceBody {
                key: source.key(),
                title: source.title(),
                title_key: format!("textSearch.source.{}", source.key()),
                record_count: counted.unwrap_or(stats.rows),
                record_count_approximate: counted.is_none(),
                oldest_at: time(stats.oldest),
                newest_at: time(stats.newest),
                default_columns: catalog::default_selection(source),
                fields: fields
                    .iter()
                    .map(|f| FieldBody {
                        key: f.key(),
                        label_key: f.label_key(source),
                        field_type: f.field_type.name(),
                        values: f.values,
                        filterable: true,
                        sortable: f.def.sortable,
                        selectable: true,
                        default_column: f.default_column,
                        operators: f.operators().iter().map(|o| o.name()).collect(),
                    })
                    .collect(),
            }
        })
        .collect();
    let types = FieldType::ALL
        .into_iter()
        .map(|t| {
            (
                t.name(),
                catalog::type_operators(t)
                    .iter()
                    .map(|o| o.name())
                    .collect(),
            )
        })
        .collect();
    let limits = &services.limits;
    let body = CatalogBody {
        sources,
        types,
        operators: catalog::Op::ALL.iter().map(|o| o.name()).collect(),
        export_formats: vec!["csv", "json"],
        limits: LimitsBody {
            max_depth: request::limit::DEPTH,
            max_conditions: request::limit::CONDITIONS,
            max_in_values: request::limit::IN_VALUES,
            max_value_bytes: request::limit::VALUE_BYTES,
            default_page_size: request::limit::DEFAULT_PAGE_SIZE,
            max_page_size: request::limit::MAX_PAGE_SIZE,
            max_sort_keys: request::limit::SORT_KEYS,
            max_offset: request::limit::MAX_OFFSET,
            query_timeout_ms: u64::try_from(limits.query_timeout.as_millis()).unwrap_or(u64::MAX),
            count_timeout_ms: u64::try_from(limits.count_timeout.as_millis()).unwrap_or(u64::MAX),
            cell_chars: CELL_CHARS,
            saved_filters_per_user: swr_storage::text_filters::MAX_FILTERS_PER_OWNER,
            saved_filter_max_bytes: swr_storage::text_filters::MAX_DEFINITION_BYTES,
            export_max_rows: swr_storage::table::MAX_EXPORT_ROWS,
            export_max_bytes: export::MAX_EXPORT_BYTES,
        },
    };
    Ok(json_response(StatusCode::OK, &body))
}

// ---- The search. ----

#[derive(Serialize)]
struct ColumnBody {
    key: &'static str,
    #[serde(rename = "type")]
    field_type: &'static str,
}

#[derive(Serialize)]
struct RowBody {
    id: i64,
    values: Map<String, Value>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    cut: Vec<&'static str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct QueryBody {
    source: &'static str,
    columns: Vec<ColumnBody>,
    rows: Vec<RowBody>,
    page: u64,
    page_size: u32,
    has_more: bool,
    total: Option<u64>,
    total_approximate: bool,
    source_rows: Option<u64>,
    elapsed_ms: u64,
}

fn row_body(specs: &[FieldSpec], row: &TextRow) -> RowBody {
    let mut values = Map::new();
    let mut cut = Vec::new();
    for (spec, value) in specs.iter().zip(&row.values) {
        let json = match value {
            FieldValue::Text(text) => {
                let (shown, was_cut) = cut_cell(text);
                if was_cut {
                    cut.push(spec.key());
                }
                Value::String(shown)
            }
            other => json_value(spec, other),
        };
        values.insert(spec.key().to_owned(), json);
    }
    RowBody {
        id: row.id,
        values,
        cut,
    }
}

/// `POST /api/v1/text-search/query`.
pub(crate) async fn query(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    JsonBody(body): JsonBody<QueryRequest>,
) -> Result<Response, ApiFailure> {
    let started = Instant::now();
    let services = services(&context)?;
    let search = request::search(
        &body.source,
        body.filter.as_ref(),
        body.columns.as_deref(),
        &body.sort,
    )?;
    let (offset, size) = request::page(body.page, body.page_size)?;
    let permit = services.permit(owner(principal.as_ref()))?;
    let index = services.index.clone();
    let limits = services.limits;
    // One more row than the page tells whether there is a next page.
    let page_query = search.query(offset, size + 1);
    let (source, filter) = (search.source, search.filter.clone());
    let include_total = body.include_total;
    let (mut rows, total) = blocking(move || {
        let _permit = permit;
        let rows = index.query_until(&page_query, Some(started + limits.query_timeout))?;
        let total = if include_total {
            match index.count_until(
                source,
                filter.as_ref(),
                Some(Instant::now() + limits.count_timeout),
            ) {
                Ok(n) => Some(n),
                Err(TextError::Timeout) => None,
                Err(e) => return Err(e),
            }
        } else {
            None
        };
        Ok((rows, total))
    })
    .await?;
    let has_more = rows.len() > size as usize;
    rows.truncate(size as usize);
    let specs: Vec<FieldSpec> = search
        .columns
        .iter()
        .filter_map(|key| catalog::field(search.source, key))
        .collect();
    let source_rows = (include_total && total.is_none()).then(|| {
        let stats = services.index.status().store;
        match search.source {
            TextSource::Bulletins => stats.bulletins.rows,
            TextSource::Dcs => stats.dcs.rows,
        }
    });
    let body = QueryBody {
        source: search.source.key(),
        columns: specs
            .iter()
            .map(|s| ColumnBody {
                key: s.key(),
                field_type: s.field_type.name(),
            })
            .collect(),
        rows: rows.iter().map(|r| row_body(&specs, r)).collect(),
        page: offset / u64::from(size) + 1,
        page_size: size,
        has_more,
        total,
        total_approximate: include_total && total.is_none(),
        source_rows,
        elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    };
    Ok(json_response(StatusCode::OK, &body))
}

// ---- One record. ----

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RecordBody {
    source: &'static str,
    id: i64,
    fields: Map<String, Value>,
    /// The name of the stored file of a bulletin, `null` when it is gone or was never stored.
    file_id: Option<String>,
}

/// `GET /api/v1/text-search/{source}/{id}`.
pub(crate) async fn record(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    Path((source, id)): Path<(String, String)>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let source = request::source_of(&source)?;
    let Some(id) = id.parse::<i64>().ok().filter(|id| *id > 0) else {
        return Err(Refusal::from_parts(
            "textsearch.invalid_identifier",
            "The identifier is a positive number.",
            "id",
        )
        .into());
    };
    let permit = services.permit(owner(principal.as_ref()))?;
    let specs = catalog::fields(source);
    let query = TextQuery {
        source,
        filter: Some(Filter::condition(
            "id",
            Operator::Eq(FieldValue::Integer(id)),
        )),
        columns: specs.iter().map(|s| s.key().to_owned()).collect(),
        sort: Vec::new(),
        offset: 0,
        limit: 1,
    };
    let index = services.index.clone();
    let deadline = Instant::now() + services.limits.query_timeout;
    let rows = blocking(move || {
        let _permit = permit;
        index.query_until(&query, Some(deadline))
    })
    .await?;
    let Some(row) = rows.first() else {
        return Err(refusal(
            "textsearch.not_found",
            ErrorClass::NotFound,
            "There is no such record.",
        ));
    };
    let mut fields = Map::new();
    let mut file_id = None;
    for (spec, value) in specs.iter().zip(&row.values) {
        if spec.key() == "file_id" {
            file_id = value.as_str().map(str::to_owned);
        }
        fields.insert(spec.key().to_owned(), json_value(spec, value));
    }
    Ok(json_response(
        StatusCode::OK,
        &RecordBody {
            source: source.key(),
            id,
            fields,
            file_id,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate(per_user: u32, total: usize) -> Arc<Gate> {
        Arc::new(Gate {
            per_user,
            total,
            state: Mutex::new((0, HashMap::new())),
        })
    }

    #[test]
    fn the_gate_limits_a_user_and_the_total_and_frees_a_place_when_a_permit_is_dropped() {
        let gate = gate(2, 3);
        let a1 = gate.enter(1).unwrap();
        let a2 = gate.enter(1).unwrap();
        // The third of one user is refused; another user still has a place.
        assert!(gate.enter(1).is_none());
        let b1 = gate.enter(2).unwrap();
        // The total is reached.
        assert!(gate.enter(3).is_none());
        drop(a1);
        assert!(gate.enter(3).is_some());
        drop((a2, b1));
        // Everything is released: the state holds nothing for a user who has no search.
        assert!(!gate.state.lock().unwrap().1.contains_key(&1));
        assert!(gate.enter(1).is_some());
    }

    #[test]
    fn a_cell_is_cut_on_a_character_boundary() {
        let long = "é".repeat(CELL_CHARS + 5);
        let (shown, cut) = cut_cell(&long);
        assert!(cut);
        assert_eq!(shown.chars().count(), CELL_CHARS);
        let (shown, cut) = cut_cell("short");
        assert!(!cut && shown == "short");
        let exact = "x".repeat(CELL_CHARS);
        assert!(!cut_cell(&exact).1);
    }
}
