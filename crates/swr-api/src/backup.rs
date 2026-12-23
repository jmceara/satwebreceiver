// SPDX-License-Identifier: GPL-3.0-or-later

//! The backup resources (task 030): the list of the stored backups with the state of the jobs,
//! making a backup, downloading, verifying, restoring and removing one, and uploading a file to
//! verify or restore it. Making, verifying and restoring are jobs of the `swr-backup` thread: the
//! request answers `202` and the list reports how the job ended. A restore needs
//! `{"confirm": true}` (or `?confirm=true` for an upload); one operation runs at a time.
//!
//! An upload is untrusted input: its declared type must be the backup type or
//! `application/octet-stream`, it is refused before being read when it declares a length above the
//! limit, and it is streamed to a file chosen by the storage under `<data>/tmp`, counting the bytes
//! as they arrive; the storage then runs the whole validation chain before anything is applied.

use std::io::{Read, Write};
use std::time::SystemTime;

use axum::body::{Body, Bytes};
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{Value, json};
use swr_storage::backup::{
    BackupError, BackupInfo, Backups, JobKind, JobReport, MEDIA_TYPE, RestoreReport, VerifyReport,
};

use crate::error::ApiError;
use crate::json::JsonBody;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the list (`GET`) and of a new backup (`POST`).
pub const BACKUPS_PATH: &str = "/api/v1/backups";
/// Path of one backup (`DELETE`).
pub const BACKUP_PATH: &str = "/api/v1/backups/{id}";
/// Path of the download of one backup.
pub const BACKUP_DOWNLOAD_PATH: &str = "/api/v1/backups/{id}/download";
/// Path of the verification of one backup.
pub const BACKUP_VERIFY_PATH: &str = "/api/v1/backups/{id}/verify";
/// Path of the restore of one backup.
pub const BACKUP_RESTORE_PATH: &str = "/api/v1/backups/{id}/restore";
/// Path of the upload of a file to verify.
pub const BACKUP_UPLOAD_VERIFY_PATH: &str = "/api/v1/backups/upload/verify";
/// Path of the upload of a file to restore (`?confirm=true`).
pub const BACKUP_UPLOAD_RESTORE_PATH: &str = "/api/v1/backups/upload/restore";

/// The upload paths: their body is a backup file, checked by the handler (type allow-list, size
/// limit while receiving) instead of the JSON rules of the request guard, and they may take longer
/// than the request limit.
pub const UPLOAD_PATHS: [&str; 2] = [BACKUP_UPLOAD_VERIFY_PATH, BACKUP_UPLOAD_RESTORE_PATH];

const CHUNK: usize = 64 * 1024;

fn backups(context: &ApiContext) -> Result<&Backups, ApiFailure> {
    context
        .backups()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

fn failure(error: BackupError) -> ApiFailure {
    ApiFailure::from(swr_core::Error::from(error))
}

fn info_body(info: &BackupInfo) -> Value {
    json!({
        "id": info.id,
        "kind": info.kind.name(),
        "createdAt": format_time(info.created_at),
        "size": info.size,
    })
}

fn verified_body(report: &VerifyReport) -> Value {
    json!({
        "kind": report.kind.name(),
        "application": report.application,
        "createdAt": report.created_at,
        "databaseEngine": report.database_engine,
        "configurationSchemaVersion": report.configuration_schema_version,
        "databaseSchemaVersion": report.database_schema_version,
        "configurationMigrated": report.configuration_migrated,
        "databaseMigrated": report.database_migrated,
        "tables": report.tables,
        "records": report.records,
        "contentBytes": report.content_bytes,
    })
}

fn restored_body(report: &RestoreReport) -> Value {
    json!({
        "safetyBackup": report.safety_backup,
        "restartRequired": report.restart_required,
        "records": report.records,
    })
}

fn time(value: Option<SystemTime>) -> Value {
    value.map_or(Value::Null, |t| Value::String(format_time(t)))
}

fn report_body(report: &JobReport) -> Value {
    json!({
        "kind": report.kind.name(),
        "source": report.source,
        "startedAt": format_time(report.started_at),
        "finishedAt": format_time(report.finished_at),
        "ok": report.error.is_none(),
        "error": report.error.as_ref().map(|(code, detail)| json!({ "code": code, "detail": detail })),
        "created": report.created.as_ref().map(info_body),
        "verified": report.verified.as_ref().map(verified_body),
        "restored": report.restored.as_ref().map(restored_body),
    })
}

/// `GET /api/v1/backups`: the stored backups (newest first), the state of the jobs, the schedule
/// and the upload limit.
pub(crate) async fn list(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let backups = backups(&context)?.clone();
    let list = tokio::task::spawn_blocking({
        let backups = backups.clone();
        move || backups.list()
    })
    .await
    .map_err(|_| ApiFailure::api(ApiError::Internal))?
    .map_err(failure)?;
    let status = backups.status();
    let storage = context
        .config()
        .manager
        .as_ref()
        .map(|m| m.snapshot().settings().storage.clone());
    let body = json!({
        "backups": list.iter().map(info_body).collect::<Vec<_>>(),
        "status": {
            "running": status.running.map(JobKind::name),
            "queued": status.queued.map(JobKind::name),
            "postponed": status.postponed,
            "nextAutomatic": time(status.next_automatic),
            "last": status.last.as_ref().map(report_body),
        },
        "schedule": {
            "intervalHours": storage.as_ref().map(|s| s.backup_interval_hours),
            "keep": storage.as_ref().map(|s| s.backup_keep),
        },
        "limits": { "maxUploadBytes": backups.limits().max_archive_bytes },
    });
    Ok(json_response(StatusCode::OK, &body))
}

fn accepted() -> Response {
    json_response(StatusCode::ACCEPTED, &json!({ "requested": true }))
}

/// `POST /api/v1/backups`: makes a manual backup.
pub(crate) async fn create(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    backups(&context)?.request_create().map_err(failure)?;
    Ok(accepted())
}

/// `POST /api/v1/backups/{id}/verify`: verifies a stored backup without applying it.
pub(crate) async fn verify(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    backups(&context)?.request_verify(&id).map_err(failure)?;
    Ok(accepted())
}

/// `{"confirm": true}`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ConfirmRequest {
    confirm: bool,
}

/// `POST /api/v1/backups/{id}/restore`: restores a stored backup.
pub(crate) async fn restore(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    JsonBody(request): JsonBody<ConfirmRequest>,
) -> Result<Response, ApiFailure> {
    backups(&context)?
        .request_restore(&id, request.confirm)
        .map_err(failure)?;
    Ok(accepted())
}

/// `DELETE /api/v1/backups/{id}`: removes a stored backup.
pub(crate) async fn delete(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let backups = backups(&context)?.clone();
    tokio::task::spawn_blocking(move || backups.delete(&id))
        .await
        .map_err(|_| ApiFailure::api(ApiError::Internal))?
        .map_err(failure)?;
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    Ok(response)
}

/// `GET /api/v1/backups/{id}/download`: the backup file.
pub(crate) async fn download(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let path = backups(&context)?.path_of(&id).map_err(failure)?;
    let file = std::fs::File::open(&path).map_err(|e| failure(e.into()))?;
    let length = file.metadata().map_err(|e| failure(e.into()))?.len();
    let body = Body::from_stream(futures_util::stream::unfold(
        Some(file),
        |file| async move {
            let mut file = file?;
            let read = tokio::task::spawn_blocking(move || {
                let mut chunk = vec![0_u8; CHUNK];
                let result = file.read(&mut chunk).map(|n| {
                    chunk.truncate(n);
                    chunk
                });
                (file, result)
            })
            .await;
            match read {
                Ok((_, Ok(chunk))) if chunk.is_empty() => None,
                Ok((file, Ok(chunk))) => Some((Ok(Bytes::from(chunk)), Some(file))),
                Ok((_, Err(error))) => Some((Err(error), None)),
                Err(_) => Some((Err(std::io::Error::other("the read stopped")), None)),
            }
        },
    ));
    let mut response = Response::new(body);
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(MEDIA_TYPE));
    headers.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
    // The identifier is checked character by character: it is safe in the header.
    if let Ok(value) = HeaderValue::from_str(&format!(
        "attachment; filename=\"{id}.{}\"",
        swr_storage::backup::EXTENSION
    )) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

/// `POST /api/v1/backups/upload/verify`: verifies an uploaded file without applying it.
pub(crate) async fn upload_verify(
    State(context): State<ApiContext>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiFailure> {
    upload(&context, &headers, body, false, true).await
}

/// `POST /api/v1/backups/upload/restore?confirm=true`: restores an uploaded file.
pub(crate) async fn upload_restore(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiFailure> {
    let confirm = match raw.as_deref() {
        Some("confirm=true") => true,
        None | Some("" | "confirm=false") => false,
        Some(_) => return Err(ApiFailure::api(ApiError::MalformedBody)),
    };
    upload(&context, &headers, body, true, confirm).await
}

async fn upload(
    context: &ApiContext,
    headers: &HeaderMap,
    body: Body,
    restore: bool,
    confirm: bool,
) -> Result<Response, ApiFailure> {
    // The declared type, first: a cross-site form never reaches anything else.
    let declared = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        });
    if !matches!(
        declared.as_deref(),
        Some(MEDIA_TYPE | "application/octet-stream")
    ) {
        return Err(ApiFailure::api(ApiError::UnsupportedMediaType));
    }
    if restore && !confirm {
        return Err(failure(BackupError::ConfirmationRequired));
    }
    let backups = backups(context)?;
    // The declared length, before anything is read.
    let limit = backups.limits().max_archive_bytes;
    let declared_length = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok());
    if declared_length.is_some_and(|n| n > limit) {
        return Err(ApiFailure::api(ApiError::BodyTooLarge));
    }
    let slot = backups.begin_upload().map_err(failure)?;
    let file = swr_storage::backup::create_upload_file(slot.path()).map_err(failure)?;
    let mut file = Some(file);
    let mut received: u64 = 0;
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| ApiFailure::api(ApiError::MalformedBody))?;
        received = received.saturating_add(chunk.len() as u64);
        if received > limit {
            // The slot is dropped: the partial file is removed and the reservation freed.
            return Err(ApiFailure::api(ApiError::BodyTooLarge));
        }
        let mut owned = file.take().ok_or(ApiFailure::api(ApiError::Internal))?;
        let written = tokio::task::spawn_blocking(move || owned.write_all(&chunk).map(|()| owned))
            .await
            .map_err(|_| ApiFailure::api(ApiError::Internal))?
            .map_err(|e| failure(e.into()))?;
        file = Some(written);
    }
    if received == 0 {
        return Err(ApiFailure::api(ApiError::MalformedBody));
    }
    if let Some(owned) = file.take() {
        tokio::task::spawn_blocking(move || owned.sync_all())
            .await
            .map_err(|_| ApiFailure::api(ApiError::Internal))?
            .map_err(|e| failure(e.into()))?;
    }
    slot.submit(restore, confirm).map_err(failure)?;
    Ok(accepted())
}
