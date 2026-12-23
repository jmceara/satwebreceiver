// SPDX-License-Identifier: GPL-3.0-or-later

//! The delivery channels of the alerts (task 318, ADR-039): what each channel did, its secret and
//! a test. The settings of a channel change through the configuration (section `alerts`), so no
//! request here carries an address. A secret is write-only: it is stored in the credential store
//! by the application ([`AlertDelivery`]) and an answer only says whether one is set.

use std::sync::Arc;

use axum::Extension;
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use swr_alert::delivery::{Channel, ChannelStatus, DeliveryError, Outcome};
use swr_auth::{AuthError, Principal};
use swr_core::{ErrorClass, FieldError, Sensitive};

use crate::alerts::{LOCAL_USER, no_parameters};
use crate::error::ApiError;
use crate::json::JsonBody;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the state of the channels.
pub const ALERT_CHANNELS_PATH: &str = "/api/v1/alerts/channels";
/// Path of the secret of a channel.
pub const ALERT_CHANNEL_SECRET_PATH: &str = "/api/v1/alerts/channels/{channel}/secret";
/// Path of the test of a channel.
pub const ALERT_CHANNEL_TEST_PATH: &str = "/api/v1/alerts/channels/{channel}/test";

/// Longest secret, in bytes.
const MAX_SECRET_BYTES: usize = 1_024;

/// Why a test was not made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TestRefused {
    /// The channel has no address.
    NotConfigured,
    /// Another test of the channel is running.
    Running,
}

/// The channels, as the application runs them. Every function may block (the credential store, the
/// network) and is called on a blocking thread.
pub trait AlertDelivery: Send + Sync + 'static {
    /// The state of a channel.
    fn status(&self, channel: Channel) -> ChannelStatus;

    /// Sends one test message, once, to the saved destination.
    ///
    /// # Errors
    ///
    /// The reason when nothing was sent; a test that was sent and failed is an [`Outcome`].
    fn test(&self, channel: Channel) -> Result<Outcome, TestRefused>;

    /// Stores the secret of a channel, or removes it with `None`.
    ///
    /// # Errors
    ///
    /// The error of the credential store.
    fn set_secret(
        &self,
        channel: Channel,
        secret: Option<Sensitive<String>>,
    ) -> Result<(), AuthError>;
}

fn delivery(context: &ApiContext) -> Result<Arc<dyn AlertDelivery>, ApiFailure> {
    context
        .alert_delivery()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

fn failure(code: &'static str, class: ErrorClass, message: &str) -> swr_core::Error {
    swr_core::Error::new("alert", code, class, message)
}

fn channel_of(name: &str) -> Result<Channel, ApiFailure> {
    Channel::from_name(name).ok_or_else(|| {
        ApiFailure::from(failure(
            "alert.channel_not_found",
            ErrorClass::NotFound,
            "There is no alert channel with this name.",
        ))
    })
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiFailure> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| ApiFailure::api(ApiError::Internal))
}

/// The end of a delivery. `error` is a stable code, `null` when it was delivered; `status` is the
/// HTTP status, when the server refused it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OutcomeBody {
    at: String,
    delivered: bool,
    error: Option<&'static str>,
    status: Option<u16>,
    attempts: u32,
    test: bool,
}

impl From<Outcome> for OutcomeBody {
    fn from(outcome: Outcome) -> Self {
        Self {
            at: format_time(outcome.at),
            delivered: outcome.error.is_none(),
            error: outcome.error.map(DeliveryError::code),
            status: outcome.error.and_then(DeliveryError::status),
            attempts: outcome.attempts,
            test: outcome.test,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChannelBody {
    channel: &'static str,
    enabled: bool,
    configured: bool,
    /// `null` when the credential store cannot be read.
    secret_set: Option<bool>,
    queued: u64,
    delivered: u64,
    failed: u64,
    dropped: u64,
    last: Option<OutcomeBody>,
}

impl ChannelBody {
    fn new(channel: Channel, status: &ChannelStatus) -> Self {
        Self {
            channel: channel.name(),
            enabled: status.enabled,
            configured: status.configured,
            secret_set: status.secret_set,
            queued: status.queued,
            delivered: status.delivered,
            failed: status.failed,
            dropped: status.dropped,
            last: status.last.map(OutcomeBody::from),
        }
    }
}

#[derive(Debug, Serialize)]
struct ChannelsBody {
    items: Vec<ChannelBody>,
}

/// `GET /api/v1/alerts/channels`: what each channel did since the start. No parameter.
pub(crate) async fn list(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let delivery = delivery(&context)?;
    no_parameters(raw.as_deref())?;
    let items = blocking(move || {
        Channel::ALL
            .into_iter()
            .map(|channel| ChannelBody::new(channel, &delivery.status(channel)))
            .collect()
    })
    .await?;
    Ok(json_response(StatusCode::OK, &ChannelsBody { items }))
}

/// `POST /api/v1/alerts/channels/{channel}/test`: sends one test message to the saved destination,
/// also while the channel is off, and answers how it ended. A failed test is a `200` with
/// `delivered` `false`.
pub(crate) async fn test(
    State(context): State<ApiContext>,
    Path(channel): Path<String>,
) -> Result<Response, ApiFailure> {
    let delivery = delivery(&context)?;
    let channel = channel_of(&channel)?;
    let outcome = blocking(move || delivery.test(channel))
        .await?
        .map_err(|refused| {
            ApiFailure::from(match refused {
                TestRefused::NotConfigured => failure(
                    "alert.channel_not_configured",
                    ErrorClass::Conflict,
                    "The channel has no address. Save one first.",
                ),
                TestRefused::Running => failure(
                    "alert.channel_test_running",
                    ErrorClass::Conflict,
                    "A test of this channel is already running.",
                ),
            })
        })?;
    Ok(json_response(StatusCode::OK, &OutcomeBody::from(outcome)))
}

/// Body of `PUT …/secret`. Its debug output never shows the secret, and neither does an error.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SecretRequest {
    secret: crate::auth::Secret,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SecretBody {
    channel: &'static str,
    secret_set: bool,
}

/// Whether the secret can be the value of a header: visible ASCII, with spaces only inside.
fn is_valid_secret(secret: &str) -> bool {
    !secret.is_empty()
        && secret.len() <= MAX_SECRET_BYTES
        && secret.bytes().all(|b| b.is_ascii_graphic() || b == b' ')
        && secret.trim() == secret
}

async fn change_secret(
    context: &ApiContext,
    channel: &str,
    secret: Option<Sensitive<String>>,
    principal: Option<Extension<Principal>>,
) -> Result<Response, ApiFailure> {
    let delivery = delivery(context)?;
    let channel = channel_of(channel)?;
    let secret_set = secret.is_some();
    blocking(move || delivery.set_secret(channel, secret))
        .await?
        .map_err(|error| ApiFailure::from(swr_core::Error::from(error)))?;
    let user = principal.map_or_else(|| LOCAL_USER.to_owned(), |Extension(p)| p.name);
    swr_logging::security!(
        info,
        user,
        channel = channel.name(),
        "the secret of an alert channel was {}",
        if secret_set { "set" } else { "removed" }
    );
    Ok(json_response(
        StatusCode::OK,
        &SecretBody {
            channel: channel.name(),
            secret_set,
        },
    ))
}

/// `PUT /api/v1/alerts/channels/{channel}/secret`: stores the secret in place of the previous one.
pub(crate) async fn put_secret(
    State(context): State<ApiContext>,
    Path(channel): Path<String>,
    principal: Option<Extension<Principal>>,
    JsonBody(request): JsonBody<SecretRequest>,
) -> Result<Response, ApiFailure> {
    let secret = request.secret.into_sensitive();
    if !is_valid_secret(secret.expose()) {
        return Err(ApiFailure::from(
            failure(
                "alert.invalid_secret",
                ErrorClass::InvalidInput,
                "The secret is not valid.",
            )
            .with_field(FieldError {
                field: "secret".to_owned(),
                code: "alert.invalid_secret",
                message: "Use 1 to 1024 visible ASCII characters, with spaces only inside."
                    .to_owned(),
            }),
        ));
    }
    change_secret(&context, &channel, Some(secret), principal).await
}

/// `DELETE /api/v1/alerts/channels/{channel}/secret`: removes the secret. Idempotent.
pub(crate) async fn delete_secret(
    State(context): State<ApiContext>,
    Path(channel): Path<String>,
    principal: Option<Extension<Principal>>,
) -> Result<Response, ApiFailure> {
    change_secret(&context, &channel, None, principal).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_is_the_value_of_a_header() {
        for good in ["x", "Bearer abc.def-123", "a\"b"] {
            assert!(is_valid_secret(good), "{good}");
        }
        let long = "x".repeat(MAX_SECRET_BYTES + 1);
        for bad in ["", " a", "a ", "a\r\nHost: b", "a\tb", "é", long.as_str()] {
            assert!(!is_valid_secret(bad), "{bad:?}");
        }
    }
}
