// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic fuzzing of the parser of client messages, run with the normal test suite: random
//! bytes, mutations of valid messages and hostile structures, from a fixed and printed seed.
//! The same properties are checked by the libFuzzer target in `fuzz/` (`ws_client_message`).
//!
//! Properties: no panic; accepted messages satisfy the invariants the server relies on; refused
//! messages never echo any part of the input; memory and time stay bounded.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::expect_used,
    clippy::print_stdout
)]

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use swr_api::{
    ClientMessage, DEFAULT_WS_MAX_MESSAGE_BYTES, WsError, is_valid_channel_name,
    parse_client_message,
};

const SEED: u64 = 0x5EED_2026_1111_0025;
const ROUNDS: usize = 60_000;

/// xorshift64*: small, deterministic, good enough to explore inputs.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, bound: usize) -> usize {
        usize::try_from(self.next() % bound as u64).unwrap()
    }

    fn byte(&mut self) -> u8 {
        self.next().to_le_bytes()[0]
    }
}

const VALID: &[&str] = &[
    r#"{"type":"subscribe","id":"a1","channel":"system.status"}"#,
    r#"{"type":"unsubscribe","id":"a2","channel":"system.status"}"#,
    r#"{"type":"subscribe","id":"p","channel":"devices.rtl-sdr_0.status","params":{"k":[1,2,{"z":null}]}}"#,
    r#"{"id":"b","channel":"a.b","type":"subscribe","params":{"deep":[[[[[1]]]]]}}"#,
];

const TOKENS: &[&str] = &[
    "{",
    "}",
    "[",
    "]",
    ":",
    ",",
    "\"",
    "\\",
    "\\u0000",
    "\\ud800",
    "null",
    "true",
    "1e999",
    "-0",
    "type",
    "subscribe",
    "unsubscribe",
    "id",
    "channel",
    "params",
    ".",
    "..",
    "\u{0}",
    "\u{feff}",
    "é",
    "\u{1F4A5}",
];

fn mutate(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    let mut data = seed.to_vec();
    for _ in 0..=rng.below(6) {
        match rng.below(6) {
            0 if !data.is_empty() => {
                let at = rng.below(data.len());
                data[at] = rng.byte();
            }
            1 if !data.is_empty() => {
                let at = rng.below(data.len());
                data.remove(at);
            }
            2 => {
                let at = rng.below(data.len() + 1);
                data.insert(at, rng.byte());
            }
            3 => {
                let at = rng.below(data.len() + 1);
                let token = TOKENS[rng.below(TOKENS.len())].as_bytes();
                data.splice(at..at, token.iter().copied());
            }
            4 if !data.is_empty() => {
                let cut = rng.below(data.len());
                data.truncate(cut);
            }
            _ => {
                let from = rng.below(data.len() + 1);
                let to = (from + rng.below(32)).min(data.len());
                let copy = data[from..to].to_vec();
                let at = rng.below(data.len() + 1);
                data.splice(at..at, copy);
            }
        }
    }
    data
}

fn check(input: &[u8]) {
    match parse_client_message(input, DEFAULT_WS_MAX_MESSAGE_BYTES) {
        Ok(
            ClientMessage::Subscribe { id, channel, .. }
            | ClientMessage::Unsubscribe { id, channel },
        ) => {
            assert!(is_valid_channel_name(&channel), "{channel:?}");
            assert!(!id.is_empty() && id.chars().count() <= 64);
            assert!(!id.chars().any(char::is_control));
        }
        Err(rejected) => {
            if let Some(id) = &rejected.id {
                assert!(!id.is_empty() && id.chars().count() <= 64);
            }
            // Only size is reported as such; everything else is a malformed or unknown request.
            assert!(
                input.len() <= DEFAULT_WS_MAX_MESSAGE_BYTES
                    || rejected.error == WsError::MessageTooBig
            );
        }
    }
}

#[test]
fn random_and_mutated_input_never_panics_and_stays_bounded() {
    println!("seed {SEED:#x}");
    let mut rng = Rng(SEED);
    let started = Instant::now();
    for round in 0..ROUNDS {
        let input: Vec<u8> = if round % 3 == 0 {
            // Pure noise of every length up to a few KiB.
            let length = rng.below(4096);
            (0..length).map(|_| rng.byte()).collect()
        } else {
            let seed = VALID[rng.below(VALID.len())];
            mutate(&mut rng, seed.as_bytes())
        };
        check(&input);
    }
    assert!(
        started.elapsed() < Duration::from_secs(300),
        "{ROUNDS} inputs took {:?}",
        started.elapsed()
    );
}

#[test]
fn hostile_structures_are_refused_in_bounded_time() {
    let started = Instant::now();
    let limit = DEFAULT_WS_MAX_MESSAGE_BYTES;
    // Nesting as deep as the size limit allows, in arrays and in objects.
    let depth = limit / 2 - 1;
    let arrays = format!("{}{}", "[".repeat(depth), "]".repeat(depth));
    let objects = format!("{}1{}", "{\"a\":".repeat(limit / 8), "}".repeat(limit / 8));
    // Many keys, long strings, huge numbers, repeated keys, invalid escapes.
    let keys: String = (0..limit / 12).fold(String::new(), |mut keys, i| {
        let _ = write!(keys, "\"k{i}\":1,");
        keys
    });
    let many_keys = format!("{{{keys}\"type\":\"subscribe\"}}");
    let long_string = format!(
        r#"{{"type":"subscribe","id":"{}"}}"#,
        "x".repeat(limit - 40)
    );
    let repeated = r#"{"type":"subscribe","type":"unsubscribe","id":"a","id":"b","channel":"a.b"}"#;
    let escapes = r#"{"type":"subscribe","id":"\q","channel":"\ud800"}"#;
    let numbers = format!(r#"{{"type":"subscribe","id":{}}}"#, "9".repeat(limit - 40));
    let inputs: [&[u8]; 8] = [
        arrays.as_bytes(),
        objects.as_bytes(),
        many_keys.as_bytes(),
        long_string.as_bytes(),
        repeated.as_bytes(),
        escapes.as_bytes(),
        numbers.as_bytes(),
        &[0xff; 4096],
    ];
    for input in inputs {
        assert!(input.len() <= limit, "test input of {} bytes", input.len());
        check(input);
    }
    // The last of repeated keys wins, and nothing else is guessed.
    assert!(matches!(
        parse_client_message(repeated.as_bytes(), limit),
        Ok(ClientMessage::Unsubscribe { ref id, .. }) if id == "b"
    ));
    // An input over the limit is refused before parsing, whatever it is.
    let over = vec![b'['; limit + 1];
    assert_eq!(
        parse_client_message(&over, limit).unwrap_err().error,
        WsError::MessageTooBig
    );
    assert!(
        started.elapsed() < Duration::from_secs(120),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn refused_messages_never_echo_the_input() {
    let marker = "ZZ-secret-marker-ZZ";
    for template in [
        r#"{"type":"MARK","id":"a","channel":"a.b"}"#,
        r#"{"type":"subscribe","id":"a","channel":"MARK"}"#,
        r#"{"type":"subscribe","id":"MARK\u0000","channel":"a.b"}"#,
        r#"{"type":["MARK"]}"#,
        r"MARK",
    ] {
        let input = template.replace("MARK", marker);
        let rejected = parse_client_message(input.as_bytes(), 1024);
        if let Err(rejected) = rejected {
            let shown = swr_api::WsError::code(&rejected.error);
            assert!(!shown.contains(marker));
            assert!(!format!("{:?}", rejected.error).contains(marker));
        }
    }
}
