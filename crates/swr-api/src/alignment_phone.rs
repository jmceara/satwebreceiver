// SPDX-License-Identifier: GPL-3.0-or-later

//! Whether a phone is pointing the antenna now (task 441, ADR-046).
//!
//! The alignment page of the phone says it is open with `POST /api/v1/antenna/alignment/phone` every few seconds; the page on
//! the computer, which shows the QR code, asks with `GET`. Only the moment of the last word is kept, in memory: nothing about
//! the phone, the person or the readings of its sensors.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use crate::response::json_response;
use crate::system::ApiContext;

/// Path of the resource.
pub const ALIGNMENT_PHONE_PATH: &str = "/api/v1/antenna/alignment/phone";

/// The phone speaks every four seconds: two words may be lost before it counts as gone.
const PRESENT_FOR: Duration = Duration::from_secs(12);

/// The last word of the phone.
#[derive(Debug, Clone, Default)]
pub(crate) struct AlignmentPhone(Arc<Mutex<Option<Instant>>>);

impl AlignmentPhone {
    fn seen(&self, now: Instant) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(now);
    }

    fn connected(&self, now: Instant) -> bool {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some_and(|last| now.saturating_duration_since(last) < PRESENT_FOR)
    }
}

#[derive(Debug, Serialize)]
struct PhoneBody {
    connected: bool,
}

/// `GET /api/v1/antenna/alignment/phone`.
pub(crate) async fn get(State(context): State<ApiContext>) -> Response {
    let connected = context.alignment_phone().connected(Instant::now());
    json_response(StatusCode::OK, &PhoneBody { connected })
}

/// `POST /api/v1/antenna/alignment/phone`.
pub(crate) async fn post(State(context): State<ApiContext>) -> Response {
    context.alignment_phone().seen(Instant::now());
    StatusCode::NO_CONTENT.into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_is_there_until_it_stays_quiet() {
        let phone = AlignmentPhone::default();
        let start = Instant::now();
        assert!(!phone.connected(start));
        phone.seen(start);
        assert!(phone.connected(start + Duration::from_secs(11)));
        assert!(!phone.connected(start + Duration::from_secs(12)));
        phone.seen(start + Duration::from_secs(20));
        assert!(phone.connected(start + Duration::from_secs(21)));
    }
}
