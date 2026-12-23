// SPDX-License-Identifier: GPL-3.0-or-later

//! The download of the reception history as CSV or JSON (task 351, ADR-040 decision 2):
//! `GET /api/v1/receptions/export?format=csv|json` with the filters of the list.
//!
//! The rows are read from the database in pages of [`PAGE_ROWS`] and written as they are read, one
//! chunk of the answer for each page and only when the client has taken the previous one, so a
//! history of any size is never in memory. The export holds the receptions that started before the
//! request, so a reception that opens while it runs does not shift the pages. At most
//! [`MAX_EXPORTS`] exports run at once (one more is refused with `429`), and the route is in the
//! heavy rate class. It only reads: a download never delays reception or the recorder.
//!
//! The answer states the total, the rows sent and whether the table was cut at
//! [`swr_storage::table::MAX_EXPORT_ROWS`] in `X-Export-*` headers, so a CSV has no line that is not
//! data. The serial of a device is masked as everywhere in the API; the location of the station
//! is never in the file.

use std::io;
use std::time::SystemTime;

use axum::body::{Body, Bytes};
use axum::extract::{RawQuery, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::Response;
use swr_core::ErrorClass;
use swr_storage::layout::utc_timestamp;
use swr_storage::receptions::{self, MAX_PAGE, ReceptionQuery};
use swr_storage::receptions_export::{RECEPTIONS_TABLE, reception_row};
use swr_storage::table::{Preamble, TableFormat, TableWriter, rows_to_send};
use tokio::sync::OwnedSemaphorePermit;

use crate::products::database_failure;
use crate::receptions::{invalid, parameters, parse_filters, services};
use crate::response::ApiFailure;
use crate::sdr::body::mask_serial;
use crate::system::ApiContext;

/// Most exports that run at once.
pub(crate) const MAX_EXPORTS: usize = 2;
/// What a client that was refused for the limit is told to wait, in seconds.
const RETRY_SECONDS: u32 = 5;
/// Rows read, and sent, at a time.
const PAGE_ROWS: u32 = MAX_PAGE;

/// The format of the table, from the `format` parameter, and the filters of the others.
fn parse(raw: Option<&str>) -> Result<(TableFormat, ReceptionQuery), ApiFailure> {
    let mut format = None;
    let mut rest = Vec::new();
    for (name, value) in parameters(raw)? {
        if name == "format" {
            let repeated = format.is_some();
            format = TableFormat::from_name(&value);
            if repeated || format.is_none() {
                return Err(invalid(vec![(
                    "format",
                    "reception.invalid_format",
                    "Use csv or json.",
                )]));
            }
        } else {
            rest.push((name, value));
        }
    }
    let Some(format) = format else {
        return Err(invalid(vec![(
            "format",
            "reception.invalid_format",
            "Use csv or json.",
        )]));
    };
    Ok((format, parse_filters(rest, false)?))
}

enum Stage {
    Begin,
    Rows,
    Done,
}

struct Run {
    database: swr_storage::db::Database,
    query: ReceptionQuery,
    writer: TableWriter,
    stage: Stage,
    /// Rows still to send (the answer promised them in `X-Export-Rows`).
    remaining: u64,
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
                let items = if wanted == 0 {
                    Vec::new()
                } else {
                    self.query.limit = wanted;
                    let Ok(page) = receptions::list(&self.database, &self.query).await else {
                        self.stage = Stage::Done;
                        return Some(Err(io::Error::other("the history could not be read")));
                    };
                    page.items
                };
                for reception in &items {
                    let row = reception_row(reception, &mask_serial);
                    if self.writer.row(&row, &mut out).is_err() {
                        break;
                    }
                }
                let count = items.len() as u64;
                self.remaining = self.remaining.saturating_sub(count);
                self.query.offset += count;
                if items.is_empty() {
                    // The history ended early (a record was removed meanwhile) or the promised rows
                    // were all sent.
                    self.writer.finish(&mut out);
                    self.stage = Stage::Done;
                }
            }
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

/// `GET /api/v1/receptions/export`: every reception that matches the filters of the list (`satellite`,
/// `pipeline`, `end`, `from`, `to`, `order`), as `format=csv` or `format=json`, at most 100 000.
pub(crate) async fn export(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let (format, mut query) = parse(raw.as_deref())?;
    let permit = services.exports.clone().try_acquire_owned().map_err(|_| {
        ApiFailure::from(
            swr_core::Error::new(
                "reception",
                "reception.too_many_exports",
                ErrorClass::ResourceLimitExceeded,
                "Too many exports are running. Try again in a moment.",
            )
            .with_retry_after_seconds(RETRY_SECONDS),
        )
    })?;
    // The table is the history as it is now: a reception that starts later is not in it, and so
    // cannot shift the pages of one that is.
    let now = SystemTime::now();
    query.to = Some(query.to.map_or(now, |to| to.min(now)));
    query.limit = 1;
    query.offset = 0;
    let total = receptions::list(&services.database, &query)
        .await
        .map_err(database_failure)?
        .total;
    let (rows, truncated) = rows_to_send(total);
    let generated = utc_timestamp(now);
    let writer = TableWriter::new(
        RECEPTIONS_TABLE,
        format,
        Preamble {
            generated_at_utc: generated.clone(),
            total,
            truncated,
        },
    );
    let run = Run {
        database: services.database.clone(),
        query,
        writer,
        stage: Stage::Begin,
        remaining: rows,
        _permit: permit,
    };
    let body = Body::from_stream(futures_util::stream::unfold(run, |mut run| async move {
        let chunk = run.next().await?;
        Some((chunk, run))
    }));
    let stamp: String = generated
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let name = format!("swr-receptions-{stamp}.{}", format.name());
    let mut response = Response::new(body);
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
            format!(
                "{}; version={}",
                RECEPTIONS_TABLE.format, RECEPTIONS_TABLE.version
            ),
        ),
    ] {
        headers.insert(HeaderName::from_static(name), header_value(&value));
    }
    Ok(response)
}
