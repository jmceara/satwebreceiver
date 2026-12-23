// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic fuzzing of the API inputs, from the route registry: for every route, as the
//! administrator (the widest access), random and hostile bodies, query strings and path
//! parameters. Properties: no panic, no unintended `5xx`, no stack trace or file content in an
//! answer, bounded time. The libFuzzer targets of the parsers are in `fuzz/` (task 125).

use std::time::{Duration, Instant};

use axum::http::{Method, StatusCode};
use swr_api::api_routes;

use crate::common::{Station, call, concrete};

const SEED: u64 = 0x5EED_2026_1212_0125;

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
}

/// Values a path parameter must survive.
const HOSTILE_SEGMENTS: [&str; 14] = [
    "..",
    "%2e%2e",
    "..%2f..%2f..%2fetc%2fpasswd",
    "..%5c..%5cwindows%5cwin.ini",
    "%00",
    "a%00b",
    "%ff%fe",
    "999999999999999999999999999999",
    "-1",
    "%E2%80%AE",
    "a%20b%0d%0aX-Injected:1",
    "~",
    "%24%7Bjndi:ldap:%2f%2fx%7D",
    "'%20OR%201=1--",
];

const HOSTILE_QUERIES: [&str; 8] = [
    "limit=-1",
    "limit=99999999999999999999",
    "offset=%00",
    "q=%ff%fe",
    "format=../../etc/passwd",
    "from=not-a-date&to=also-not",
    "sort=%27%3B%20DROP%20TABLE%20users%3B--",
    "a=1&a=2&a[]=3&%00=4",
];

fn random_value(rng: &mut Rng, depth: usize) -> String {
    match rng.below(if depth > 3 { 6 } else { 9 }) {
        0 => "null".to_owned(),
        1 => "true".to_owned(),
        2 => format!("{}", rng.next() as i64),
        3 => format!("{}e{}", rng.next() % 1000, rng.next() % 600),
        4 => "\"".to_owned() + &"A".repeat(rng.below(600)) + "\"",
        5 => format!(
            "\"{}\"",
            ["../../x", "\\u0000", "\\ud800", "' OR 1=1", ""][rng.below(5)]
        ),
        6 => format!("[{}]", random_value(rng, depth + 1)),
        7 => {
            let key = ["id", "name", "enabled", "value", "path", "limit", "x"][rng.below(7)];
            format!("{{\"{key}\":{}}}", random_value(rng, depth + 1))
        }
        _ => {
            let mut text = String::from("[");
            for i in 0..rng.below(8) {
                if i > 0 {
                    text.push(',');
                }
                text.push_str(&random_value(rng, depth + 1));
            }
            text + "]"
        }
    }
}

fn bodies(rng: &mut Rng) -> Vec<String> {
    let mut out = vec![
        String::new(),
        "{".to_owned(),
        "null".to_owned(),
        "[]".to_owned(),
        "{\"a\":".repeat(300) + "1" + &"}".repeat(300),
        "[".repeat(5000),
        "\u{feff}{}".to_owned(),
        "{\"__proto__\":{\"admin\":true},\"constructor\":1}".to_owned(),
        "{\"id\":\"\\u0000\"}".to_owned(),
    ];
    for _ in 0..6 {
        out.push(random_value(rng, 0));
    }
    let mut raw: Vec<u8> = (0..rng.below(200)).map(|_| rng.next() as u8).collect();
    raw.retain(|b| *b != 0);
    out.push(String::from_utf8_lossy(&raw).into_owned());
    out
}

fn leaks(text: &str) -> Option<&'static str> {
    [
        ("root:x:0:0", "the password file"),
        ("[fonts]", "win.ini"),
        ("stack backtrace", "a backtrace"),
        ("panicked at", "a panic message"),
        ("thread '", "a panic message"),
        ("src\\", "a source path"),
        ("src/", "a source path"),
        (".rs:", "a source location"),
    ]
    .into_iter()
    .find(|(needle, _)| text.contains(needle))
    .map(|(_, what)| what)
}

fn is_crash(status: StatusCode) -> bool {
    status.is_server_error()
        && status != StatusCode::NOT_IMPLEMENTED
        && status != StatusCode::SERVICE_UNAVAILABLE
}

#[tokio::test(flavor = "multi_thread")]
async fn hostile_inputs_never_crash_a_route_or_leak_internals() {
    println!("api fuzz seed: {SEED:#x}");
    let s = Station::start().await;
    let mut rng = Rng(SEED);
    let started = Instant::now();
    let mut requests = 0usize;
    let mut failures = Vec::new();
    for decl in api_routes().table().entries() {
        // The cookie of the administrator is kept: these routes end it.
        if decl.path.contains("sign-out") || decl.path.contains("/sessions") {
            continue;
        }
        let method = Method::from_bytes(decl.method.as_bytes()).unwrap();
        let mut cases: Vec<(String, Option<String>)> = Vec::new();
        if method == Method::GET || method == Method::DELETE {
            for query in HOSTILE_QUERIES {
                cases.push((format!("{}?{query}", concrete(decl.path)), None));
            }
        } else {
            for body in bodies(&mut rng) {
                cases.push((concrete(decl.path), Some(body)));
            }
        }
        if decl.path.contains('{') {
            for segment in HOSTILE_SEGMENTS {
                let mut path = String::new();
                let mut inside = false;
                for c in decl.path.chars() {
                    match c {
                        '{' => {
                            inside = true;
                            path.push_str(segment);
                        }
                        '}' => inside = false,
                        _ if !inside => path.push(c),
                        _ => {}
                    }
                }
                let body =
                    (method != Method::GET && method != Method::DELETE).then(|| "{}".to_owned());
                cases.push((path, body));
            }
        }
        for (path, body) in cases {
            let begun = Instant::now();
            let reply = call(&s.app, method.clone(), &path, body.clone(), Some(&s.admin)).await;
            requests += 1;
            let text = reply.text();
            let label = format!("{} {path}", decl.method);
            if is_crash(reply.status) {
                failures.push(format!("{label}: {} {}", reply.status, truncate(&text)));
            }
            if let Some(what) = leaks(&text) {
                failures.push(format!(
                    "{label}: the answer shows {what}: {}",
                    truncate(&text)
                ));
            }
            if begun.elapsed() > Duration::from_secs(5) {
                failures.push(format!("{label}: took {:?}", begun.elapsed()));
            }
        }
    }
    println!("api fuzz: {requests} requests in {:?}", started.elapsed());
    assert!(requests > 3000, "{requests} requests");
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn truncate(text: &str) -> String {
    text.chars().take(160).collect()
}
