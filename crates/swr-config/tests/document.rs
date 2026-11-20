// SPDX-License-Identifier: GPL-3.0-or-later

//! The complete document: defaults, round trip, historical samples, the newer-version refusal
//! and a generated round-trip property.

// Test helpers outside `#[test]` functions may unwrap and panic; sizes here are small.
#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::print_stdout
)]

use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};

use swr_config::{
    CommandLine, ConfigError, DEFAULT_PORT, Environment, LoadInput, LogLevel, SCHEMA_VERSION,
    Section, Settings, load, read_file,
};

/// A bare file name: a relative `general.dataDir` then reads back unchanged.
const FILE: &str = "satwebreceiver.json";

fn parse(text: &str) -> Settings {
    parse_result(text).unwrap()
}

fn parse_result(text: &str) -> Result<Settings, ConfigError> {
    load(&LoadInput {
        file: Some(text),
        path: Path::new(FILE),
        cli: &CommandLine::default(),
        env: &Environment::default(),
    })
    .map(|loaded| loaded.settings)
}

fn sample(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/config")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn an_absent_file_and_an_empty_object_give_the_complete_default_document() {
    let absent = load(&LoadInput {
        file: None,
        path: Path::new(FILE),
        cli: &CommandLine::default(),
        env: &Environment::default(),
    })
    .unwrap()
    .settings;
    assert_eq!(absent, Settings::default());
    assert_eq!(parse("{}"), Settings::default());
    assert!(absent.network.listen_address.is_unspecified());
    assert_eq!(absent.network.port, DEFAULT_PORT);
}

#[test]
fn the_default_and_a_populated_document_round_trip_without_loss() {
    let defaults = Settings::default();
    assert_eq!(parse(&defaults.to_json().unwrap()), defaults);

    let populated = parse(&sample("v2.json"));
    assert_ne!(populated, defaults);
    assert_eq!(
        populated.changed_sections(&defaults),
        [Section::General, Section::Network]
    );
    assert_eq!(parse(&populated.to_json().unwrap()), populated);
}

#[test]
fn the_written_document_has_the_version_first_and_every_section() {
    let text = Settings::default().to_json().unwrap();
    assert!(
        text.starts_with(&format!("{{\n  \"schemaVersion\": {SCHEMA_VERSION},")),
        "{text}"
    );
    for section in Section::ALL {
        assert!(
            text.contains(&format!("\"{}\":", section.key())),
            "{}",
            section.key()
        );
    }
}

#[test]
fn every_historical_sample_loads_at_the_current_version() {
    let v1 = parse(&sample("v1.json"));
    assert_eq!(v1.general.data_dir, PathBuf::from("/srv/satwebreceiver"));
    assert_eq!(v1.general.log_level, LogLevel::Debug);
    assert_eq!(v1.network.listen_address, IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    assert_eq!(v1.network.port, 9100);
    assert_eq!(v1.network.allowed_hosts, ["receiver.local"]);
    // Version 2 removed the remote access options of ADR-016; the migration drops them and
    // keeps everything else.
    assert_eq!(parse(&sample("v2.json")), v1);

    let unversioned = parse(&sample("v1-unversioned.json"));
    let mut expected = Settings::default();
    expected.general.log_level = LogLevel::Warning;
    expected.network.port = 9200;
    assert_eq!(unversioned, expected);
}

#[test]
fn a_removed_option_in_a_version_2_document_is_an_unknown_key() {
    for key in ["allowUnauthenticatedRemote", "allowedClientNetworks"] {
        let value = if key == "allowedClientNetworks" {
            "[]"
        } else {
            "true"
        };
        let text = format!(r#"{{"schemaVersion": 2, "network": {{"{key}": {value}}}}}"#);
        let error = parse_result(&text).unwrap_err();
        let report = error.report().unwrap();
        let issues: Vec<(&str, &str)> =
            report.errors().map(|i| (i.path.as_str(), i.code)).collect();
        assert_eq!(
            issues,
            [(format!("network.{key}").as_str(), "config.unknown_key")]
        );
    }
}

#[test]
fn a_newer_version_is_refused_and_the_file_is_not_touched() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(FILE);
    let text = format!(
        "{{\"schemaVersion\": {}, \"network\": {{\"port\": 1}}}}",
        SCHEMA_VERSION + 1
    );
    fs::write(&path, &text).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let content = read_file(&path).unwrap().unwrap();
    let error = load(&LoadInput {
        file: Some(&content),
        path: &path,
        cli: &CommandLine::default(),
        env: &Environment::default(),
    })
    .unwrap_err();
    assert_eq!(error.code(), "config.unsupported_version");
    assert_eq!(fs::read_to_string(&path).unwrap(), text);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
}

#[test]
fn reserved_sections_must_be_objects_and_unknown_content_is_rejected() {
    let error = load(&LoadInput {
        file: Some(r#"{"sdr": {"gain": 10}, "weather": {}, "plugins": {}}"#),
        path: Path::new(FILE),
        cli: &CommandLine::default(),
        env: &Environment::default(),
    })
    .unwrap_err();
    let report = error.report().unwrap();
    let paths: Vec<&str> = report.errors().map(|i| i.path.as_str()).collect();
    assert_eq!(paths, ["sdr.gain", "weather"]);
    assert!(report.errors().all(|i| i.code == "config.unknown_key"));
    let loaded = parse(r#"{"sdr": {}, "plugins": {}}"#);
    assert_eq!(loaded, Settings::default());
    assert_eq!(
        parse_result(r#"{"antenna": []}"#).unwrap_err().code(),
        "config.malformed"
    );
}

/// Small deterministic generator (xorshift64*); the seed is printed so a failure can be replayed.
struct Generator(u64);

impl Generator {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    fn flag(&mut self) -> bool {
        self.below(2) == 1
    }

    fn address(&mut self) -> IpAddr {
        if self.flag() {
            IpAddr::V4(Ipv4Addr::from(self.next() as u32))
        } else {
            IpAddr::V6(Ipv6Addr::from(
                (u128::from(self.next()) << 64) | u128::from(self.next()),
            ))
        }
    }

    fn word(&mut self, alphabet: &[u8], first: &[u8]) -> String {
        let length = 1 + self.below(20) as usize;
        (0..length)
            .map(|i| {
                let set = if i == 0 { first } else { alphabet };
                char::from(set[self.below(set.len() as u64) as usize])
            })
            .collect()
    }

    fn settings(&mut self) -> Settings {
        // No dot: a `.` or `..` component is rejected by the validation.
        const PATH: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789-_/";
        const HOST: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789-.";
        const START: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
        let mut settings = Settings::default();
        settings.general.data_dir = PathBuf::from(self.word(PATH, START));
        settings.general.log_level = LogLevel::ALL[self.below(5) as usize];
        settings.network.listen_address = self.address();
        settings.network.port = 1 + self.below(65535) as u16;
        settings.network.allowed_hosts =
            (0..self.below(5)).map(|_| self.word(HOST, START)).collect();
        settings
    }
}

#[test]
fn any_generated_document_parses_back_to_an_equal_value() {
    // Fixed, printed seed (as in the other generated tests): a failure replays exactly.
    let seed: u64 = 0x5eed_c0f1_9027_0001;
    println!("generator seed: {seed}");
    let mut generator = Generator(seed);
    for case in 0..2000 {
        let settings = generator.settings();
        let text = settings.to_json().unwrap();
        let back =
            parse_result(&text).unwrap_or_else(|e| panic!("seed {seed}, case {case}: {e}\n{text}"));
        assert_eq!(back, settings, "seed {seed}, case {case}\n{text}");
    }
}
