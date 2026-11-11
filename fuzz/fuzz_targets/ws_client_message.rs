// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target of the parser of the messages a WebSocket client sends
//! (`swr_api::parse_client_message`): any input must be accepted or refused without a panic, and
//! the result must keep the invariants the server relies on.
//!
//! Run: `cargo +nightly fuzz run ws_client_message` from the repository root's `fuzz/` folder.

#![no_main]

use libfuzzer_sys::fuzz_target;
use swr_api::{
    ClientMessage, DEFAULT_WS_MAX_MESSAGE_BYTES, is_valid_channel_name, parse_client_message,
};

fuzz_target!(|data: &[u8]| {
    match parse_client_message(data, DEFAULT_WS_MAX_MESSAGE_BYTES) {
        Ok(
            ClientMessage::Subscribe { id, channel, .. }
            | ClientMessage::Unsubscribe { id, channel },
        ) => {
            assert!(is_valid_channel_name(&channel));
            assert!(!id.is_empty() && !id.chars().any(char::is_control));
        }
        Err(rejected) => {
            if let Some(id) = rejected.id {
                assert!(!id.is_empty());
            }
        }
    }
});
