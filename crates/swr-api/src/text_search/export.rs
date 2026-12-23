// SPDX-License-Identifier: GPL-3.0-or-later

//! The download of a text search as CSV or JSON (task 378, ADR-040 decision 2):
//! `POST /api/v1/text-search/export` with the filter, columns and sort of the search and a `format`.
//!
//! It uses the table writer of task 351: the same escaping, the guard against spreadsheet formulas,
//! `null` for unknown and RFC 3339 times, 100 000 rows at most, streamed in pages of 500 so a large
//! result is never in memory. The table is the result as it was when the request arrived: a filter
//! `received_at <= start` is added to the user's one, so records that arrive during the download
//! cannot shift the pages. The answer states the total, the rows promised and the cut in
//! `X-Export-*` headers. At most two exports run at once (another is `429
//! textsearch.too_many_exports`), the route is of the heavy rate class and needs the export
//! permission (`images.export`). Every export is written to the security log with the user, the
//! source, the format and the row count (never the text or the filter values).
//!
//! The columns are those of the request (or the default ones) with the names of the fields of the
//! source; the format names are `swr.text-bulletins` and `swr.text-dcs`, version 1.

use std::io;
use std::time::{Duration, Instant, SystemTime};

use axum::Extension;
use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::Response;
use swr_auth::Principal;
use swr_core::ErrorClass;
use swr_storage::layout::utc_timestamp;
use swr_storage::table::{Cell, Preamble, TableFormat, TableWriter, rows_to_send};
use swr_storage::text_index::{FieldValue, Filter, Operator, TextIndex, TextSource};
use tokio::sync::OwnedSemaphorePermit;

use super::catalog::{self, FieldSpec, FieldType};
use super::request::{self, ExportRequest, Refusal, Search};
use super::{blocking, request::time_of, services};
use crate::json::JsonBody;
use crate::response::ApiFailure;
use crate::system::{ApiContext, format_time};

/// The most octets of one export; a larger one is stopped (the connection is cut, so no file looks
/// complete that is not). Dropping the `text` column, or narrowing the filter, avoids it.
pub(crate) const MAX_EXPORT_BYTES: u64 = 128 << 20;
/// What a client that was refused for the limit is told to wait, in seconds.
const RETRY_SECONDS: u32 = 5;
/// Rows read, and sent, at a time.
const PAGE_ROWS: u32 = 500;

/// The format name of the table of a source (ADR-040 decision 2).
fn table_name(source: TextSource) -> &'static str {
    match source {
        TextSource::Bulletins => "swr.text-bulletins",
        TextSource::Dcs => "swr.text-dcs",
    }
}

/// A value as a cell of the table.
fn cell(spec: &FieldSpec, value: &FieldValue) -> Cell {
    match value {
        FieldValue::Null => Cell::Empty,
        FieldValue::Text(t) => Cell::Text(t.clone()),
        FieldValue::Real(v) => Cell::Real(*v),
        FieldValue::Integer(v) => match spec.field_type {
            FieldType::Datetime => Cell::Time(format_time(time_of(*v))),
            FieldType::Boolean => Cell::Bool(*v != 0),
            _ => Cell::Integer(*v),
        },
    }
}

enum Stage {
    Begin,
    Rows,
    Done,
}

struct Run {
    index: TextIndex,
    search: Search,
    specs: Vec<FieldSpec>,
    writer: TableWriter,
    stage: Stage,
    /// Rows still to send (the answer promised them in `X-Export-Rows`).
    remaining: u64,
    offset: u64,
    bytes: u64,
    page_timeout: Duration,
    actor: String,
    _permit: OwnedSemaphorePermit,
}

impl Run {
    /// The next chunk of the body: `None` at its end.
    async fn next(&mut self) -> Option<Result<Bytes, io::Error>> {
        let mut out = Vec::new();
        match self.stage {
            Stage::Done => return None,
            Stage::Begin => {
                self.writer.begin(&mut out);
                self.stage = Stage::Rows;
            }
            Stage::Rows => {
                let wanted =
                    u32::try_from(self.remaining.min(u64::from(PAGE_ROWS))).unwrap_or(PAGE_ROWS);
                let rows = if wanted == 0 {
                    Vec::new()
                } else {
                    let index = self.index.clone();
                    let query = self.search.query(self.offset, wanted);
                    let deadline = Instant::now() + self.page_timeout;
                    let read = blocking(move || index.query_until(&query, Some(deadline))).await;
                    let Ok(rows) = read else {
                        self.stage = Stage::Done;
                        swr_logging::security!(
                            warn,
                            user = self.actor.as_str(),
                            rows = self.writer.rows(),
                            "a text search export stopped: the database could not be read"
                        );
                        return Some(Err(io::Error::other("the text could not be read")));
                    };
                    rows
                };
                for row in &rows {
                    let cells: Vec<Cell> = self
                        .specs
                        .iter()
                        .zip(&row.values)
                        .map(|(spec, value)| cell(spec, value))
                        .collect();
                    if self.writer.row(&cells, &mut out).is_err() {
                        break;
                    }
                }
                let count = rows.len() as u64;
                self.remaining = self.remaining.saturating_sub(count);
                self.offset += count;
                if rows.is_empty() {
                    // The result ended early (a record was removed meanwhile) or the promised
                    // rows were all sent.
                    self.writer.finish(&mut out);
                    self.stage = Stage::Done;
                    swr_logging::security!(
                        info,
                        user = self.actor.as_str(),
                        rows = self.writer.rows(),
                        bytes = self.bytes,
                        "a text search export finished"
                    );
                }
            }
        }
        self.bytes += out.len() as u64;
        if self.bytes > MAX_EXPORT_BYTES {
            self.stage = Stage::Done;
            swr_logging::security!(
                warn,
                user = self.actor.as_str(),
                rows = self.writer.rows(),
                "a text search export stopped at the size limit"
            );
            return Some(Err(io::Error::other("the export is larger than the limit")));
        }
        if out.is_empty() {
            return match self.stage {
                Stage::Done => None,
                _ => Some(Ok(Bytes::new())),
            };
        }
        Some(Ok(Bytes::from(out)))
    }
}

fn header_value(value: &str) -> HeaderValue {
    HeaderValue::from_str(value).unwrap_or_else(|_| HeaderValue::from_static(""))
}

/// `POST /api/v1/text-search/export`.
#[allow(clippy::too_many_lines)] // one request, step by step
pub(crate) async fn export(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    JsonBody(body): JsonBody<ExportRequest>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let Some(format) = TableFormat::from_name(&body.format) else {
        return Err(
            Refusal::from_parts("textsearch.invalid_format", "Use csv or json.", "format").into(),
        );
    };
    let mut search = request::search(
        &body.source,
        body.filter.as_ref(),
        body.columns.as_deref(),
        &body.sort,
    )?;
    let permit = services.exports.clone().try_acquire_owned().map_err(|_| {
        ApiFailure::from(
            swr_core::Error::new(
                "textsearch",
                "textsearch.too_many_exports",
                ErrorClass::ResourceLimitExceeded,
                "Too many exports are running. Try again in a moment.",
            )
            .with_retry_after_seconds(RETRY_SECONDS),
        )
    })?;
    // The table is the result as it is now: a record that arrives later is not in it.
    let now = SystemTime::now();
    let start_ms = i64::try_from(
        now.duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis()),
    )
    .unwrap_or(i64::MAX);
    let until = Filter::condition("received_at", Operator::Le(FieldValue::Integer(start_ms)));
    search.filter = Some(match search.filter.take() {
        Some(user) => Filter::And(vec![user, until]),
        None => until,
    });
    let source = search.source;
    let index = services.index.clone();
    let filter = search.filter.clone();
    let deadline = Instant::now() + services.limits.export_page_timeout;
    let total =
        blocking(move || index.count_until(source, filter.as_ref(), Some(deadline))).await?;
    let (rows, truncated) = rows_to_send(total);
    let generated = utc_timestamp(now);
    let specs: Vec<FieldSpec> = search
        .columns
        .iter()
        .filter_map(|key| catalog::field(source, key))
        .collect();
    let writer = TableWriter::with_columns(
        table_name(source),
        1,
        specs.iter().map(FieldSpec::key).collect(),
        format,
        Preamble {
            generated_at_utc: generated.clone(),
            total,
            truncated,
        },
    );
    let actor = principal
        .as_ref()
        .map_or_else(|| "-".to_owned(), |Extension(p)| p.name.clone());
    swr_logging::security!(
        info,
        user = actor.as_str(),
        source = source.key(),
        format = format.name(),
        rows,
        columns = specs.len(),
        "a text search export started"
    );
    let run = Run {
        index: services.index.clone(),
        search,
        specs,
        writer,
        stage: Stage::Begin,
        remaining: rows,
        offset: 0,
        bytes: 0,
        page_timeout: services.limits.export_page_timeout,
        actor,
        _permit: permit,
    };
    let stream = futures_util::stream::unfold(run, |mut run| async move {
        let chunk = run.next().await?;
        Some((chunk, run))
    });
    let stamp: String = generated
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let name = format!("swr-text-{}-{stamp}.{}", source.key(), format.name());
    let mut response = Response::new(Body::from_stream(stream));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(format.content_type()),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        header_value(&format!("attachment; filename=\"{name}\"")),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    for (name, value) in [
        ("x-export-total", total.to_string()),
        ("x-export-rows", rows.to_string()),
        ("x-export-truncated", truncated.to_string()),
        (
            "x-export-format",
            format!("{}; version=1", table_name(source)),
        ),
    ] {
        headers.insert(HeaderName::from_static(name), header_value(&value));
    }
    Ok(response)
}
