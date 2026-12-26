// SPDX-License-Identifier: GPL-3.0-or-later

//! The validation gate (task 028): one sample per rule, all errors at once, all-or-nothing
//! application, registered validators, a generated property and hostile input.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::print_stdout
)]
#![allow(clippy::too_many_lines)]

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use swr_config::{
    AlertCondition, AlertSeverity, AlertSource, Applied, ConfigError, ConfigManager, ISSUE_CODES,
    IssueSeverity, MAX_FILE_BYTES, MAX_ISSUES, Section, SectionValidator, Settings,
    ValidationContext, ValidationIssue, ValidationReport, Validator, issue_code, rules,
};
use swr_core::EventBus;

fn data(dir: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/config")
        .join(dir)
}

/// An absolute directory on every platform.
fn absolute_dir() -> String {
    std::env::temp_dir()
        .join("swr-validation")
        .to_string_lossy()
        .into_owned()
}

fn validator() -> Validator {
    Validator::default()
}

fn report_of(document: &Value) -> ValidationReport {
    validator().dry_run(document)
}

fn code_at(report: &ValidationReport, path: &str) -> &'static str {
    report
        .at(path)
        .unwrap_or_else(|| panic!("no issue at `{path}`: {report:?}"))
        .code
}

// ---- one rejected sample per rule -------------------------------------------------------

/// File of `tests/data/config/invalid`, the path of the error and its code.
const REJECTED: &[(&str, &str, &str)] = &[
    ("not-an-object.json", "", issue_code::INVALID_TYPE),
    (
        "alert-condition.json",
        "alerts.rules.hot.condition",
        issue_code::NOT_ALLOWED_VALUE,
    ),
    ("malformed.json", "", issue_code::MALFORMED_JSON),
    ("unknown-section.json", "weather", issue_code::UNKNOWN_KEY),
    ("unknown-key.json", "network.prot", issue_code::UNKNOWN_KEY),
    (
        "section-not-an-object.json",
        "sdr",
        issue_code::INVALID_TYPE,
    ),
    (
        "future-schema-version.json",
        "schemaVersion",
        issue_code::UNSUPPORTED_VERSION,
    ),
    (
        "schema-version-wrong-type.json",
        "schemaVersion",
        issue_code::INVALID_TYPE,
    ),
    (
        "port-wrong-type.json",
        "network.port",
        issue_code::INVALID_TYPE,
    ),
    ("port-zero.json", "network.port", issue_code::OUT_OF_RANGE),
    (
        "port-too-big.json",
        "network.port",
        issue_code::OUT_OF_RANGE,
    ),
    (
        "port-fraction.json",
        "network.port",
        issue_code::INVALID_TYPE,
    ),
    (
        "flag-wrong-type.json",
        "sdr.simulatedDevicesEnabled",
        issue_code::INVALID_TYPE,
    ),
    (
        "log-level-unknown.json",
        "general.logLevel",
        issue_code::NOT_ALLOWED_VALUE,
    ),
    (
        "address-not-an-ip.json",
        "network.listenAddress",
        issue_code::INVALID_FORMAT,
    ),
    (
        "hosts-not-a-list.json",
        "network.allowedHosts",
        issue_code::INVALID_TYPE,
    ),
    (
        "host-bad.json",
        "network.allowedHosts[1]",
        issue_code::INVALID_FORMAT,
    ),
    (
        "host-entry-wrong-type.json",
        "network.allowedHosts[0]",
        issue_code::INVALID_TYPE,
    ),
    (
        "data-dir-empty.json",
        "general.dataDir",
        issue_code::INVALID_FORMAT,
    ),
    (
        "data-dir-traversal.json",
        "general.dataDir",
        issue_code::PATH_TRAVERSAL,
    ),
    (
        "data-dir-not-normalized.json",
        "general.dataDir",
        issue_code::PATH_NOT_NORMALIZED,
    ),
    (
        "data-dir-relative.json",
        "general.dataDir",
        issue_code::PATH_NOT_ABSOLUTE,
    ),
    (
        "overrides-not-an-object.json",
        "processing.profileOverrides",
        issue_code::INVALID_TYPE,
    ),
    (
        "override-unknown-parameter.json",
        "processing.profileOverrides.fftSize",
        issue_code::UNKNOWN_KEY,
    ),
    (
        "override-out-of-range.json",
        "processing.profileOverrides.poolBlockCount",
        issue_code::OUT_OF_RANGE,
    ),
    (
        "override-not-power-of-two.json",
        "processing.profileOverrides.fftMaxSize",
        issue_code::NOT_POWER_OF_TWO,
    ),
    (
        "override-flag-wrong-type.json",
        "processing.profileOverrides.mergePipelineSegments",
        issue_code::INVALID_TYPE,
    ),
];

// ---- profile overrides (task 153) ---------------------------------------------------------

#[test]
fn profile_overrides_inside_the_limits_are_accepted_and_typed() {
    let document = json!({
        "schemaVersion": 2,
        "processing": { "profileOverrides": {
            "fftMaxSize": 2048,
            "poolBlockCount": 8,
            "runtimeBlockingThreads": 512,
            "mergePipelineSegments": false
        }}
    });
    let valid = validator().validate(&document).unwrap();
    let overrides = &valid.settings.processing.profile_overrides;
    assert_eq!(overrides.len(), 4);
    assert_eq!(overrides.get(swr_core::Parameter::FftMaxSize), Some(2048));
    assert_eq!(
        overrides.get(swr_core::Parameter::MergePipelineSegments),
        Some(0)
    );
    // The typed document writes back the same object.
    assert_eq!(
        valid.settings.to_value().unwrap()["processing"],
        document["processing"]
    );
}

#[test]
fn every_parameter_accepts_its_limits_and_refuses_one_beyond() {
    for parameter in swr_core::Parameter::ALL {
        let key = parameter.key();
        let document =
            |value: Value| json!({ "processing": { "profileOverrides": { key: value } } });
        if parameter.kind() == swr_core::ParameterKind::Flag {
            assert!(!report_of(&document(json!(true))).has_errors(), "{key}");
            assert!(report_of(&document(json!(0))).has_errors(), "{key}");
            continue;
        }
        let path = format!("processing.profileOverrides.{key}");
        for inside in [parameter.minimum(), parameter.maximum()] {
            let report = report_of(&document(json!(inside)));
            assert!(!report.has_errors(), "{key} = {inside}: {report:?}");
        }
        for outside in [
            i64::from(parameter.minimum()) - 1,
            i64::from(parameter.maximum()) + 1,
            -5,
            i64::from(u32::MAX) + 1,
        ] {
            let report = report_of(&document(json!(outside)));
            assert_eq!(
                code_at(&report, &path),
                issue_code::OUT_OF_RANGE,
                "{key} = {outside}"
            );
            let issue = report.at(&path).unwrap();
            assert_eq!(issue.params["minimum"], parameter.minimum());
            assert_eq!(issue.params["maximum"], parameter.maximum());
        }
        assert_eq!(
            code_at(&report_of(&document(json!(1.5))), &path),
            issue_code::INVALID_TYPE
        );
        assert_eq!(
            code_at(&report_of(&document(json!("64"))), &path),
            issue_code::INVALID_TYPE
        );
    }
}

#[test]
fn every_rejected_sample_yields_the_expected_path_and_code() {
    for (file, path, code) in REJECTED {
        let text = fs::read_to_string(data("invalid").join(file)).unwrap();
        let report = validator().dry_run_text(&text);
        assert!(report.has_errors(), "{file}");
        assert_eq!(code_at(&report, path), *code, "{file}: {report:?}");
        assert_eq!(report.at(path).unwrap().severity, IssueSeverity::Error);
    }
}

#[test]
fn every_sample_file_is_in_the_table() {
    let listed: BTreeSet<&str> = REJECTED
        .iter()
        .map(|(file, ..)| *file)
        .chain(["several-errors.json"])
        .collect();
    let files: BTreeSet<String> = fs::read_dir(data("invalid"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    let files: BTreeSet<&str> = files.iter().map(String::as_str).collect();
    assert_eq!(files, listed);
}

#[test]
fn a_document_with_several_independent_errors_returns_all_of_them() {
    let text = fs::read_to_string(data("invalid").join("several-errors.json")).unwrap();
    let report = validator().dry_run_text(&text);
    let found: Vec<(&str, &str)> = report.errors().map(|i| (i.path.as_str(), i.code)).collect();
    assert_eq!(
        found,
        [
            // Structure first, then the options in schema order.
            ("network.bogus", issue_code::UNKNOWN_KEY),
            ("sdr.gain", issue_code::UNKNOWN_KEY),
            ("general.logLevel", issue_code::NOT_ALLOWED_VALUE),
            ("network.listenAddress", issue_code::INVALID_FORMAT),
            ("network.port", issue_code::OUT_OF_RANGE),
        ]
    );
}

#[test]
fn errors_carry_the_parameters_of_the_rule_and_never_the_value() {
    let report =
        report_of(&json!({"network": {"port": 70000}, "general": {"logLevel": "secret-x"}}));
    let port = report.at("network.port").unwrap();
    assert_eq!(port.params["minimum"], 1);
    assert_eq!(port.params["maximum"], 65535);
    let level = report.at("general.logLevel").unwrap();
    assert_eq!(level.params["allowed"][2], "information");
    let all = serde_json::to_string(&report).unwrap();
    assert!(!all.contains("secret-x") && !all.contains("70000"), "{all}");
    // Serializable for the API.
    assert!(all.contains(r#""code":"config.out_of_range""#));
    assert!(all.contains(r#""severity":"error""#));
}

// ---- accepted documents ------------------------------------------------------------------

#[test]
fn accepted_documents() {
    let valid = |document: Value| {
        let result = validator().validate(&document);
        assert!(result.is_ok(), "{document}: {result:?}");
        result.unwrap().settings
    };
    assert_eq!(valid(json!({})), Settings::default());
    assert_eq!(
        valid(Settings::default().to_value().unwrap()),
        Settings::default()
    );
    valid(
        serde_json::from_str(&fs::read_to_string(data("").join("v1-unversioned.json")).unwrap())
            .unwrap(),
    );
    let settings = valid(json!({
        "schemaVersion": 2,
        "general": {"dataDir": absolute_dir(), "logLevel": "DEBUG"},
        "network": {"listenAddress": "::1", "port": 65535,
                    "allowedHosts": ["Receiver.Local"]}
    }));
    assert_eq!(settings.network.allowed_hosts, ["receiver.local"]);
    assert_eq!(settings.general.log_level.name(), "debug");
}

#[test]
fn any_listening_address_is_valid_and_the_removed_remote_options_are_unknown() {
    // The server decides at run time whether it listens on an address that is not a loopback
    // address (authentication active); the document accepts every IP address, without warning.
    for address in [
        "0.0.0.0",
        "192.168.1.20",
        "::",
        "fe80::1",
        "127.0.0.1",
        "::1",
    ] {
        let report = report_of(&json!({"network": {"listenAddress": address}}));
        assert!(report.issues().is_empty(), "{address}: {report:?}");
    }
    // Schema version 2 removed the options of ADR-016: a candidate that carries them is refused.
    for (key, value) in [
        ("allowUnauthenticatedRemote", json!(true)),
        ("allowedClientNetworks", json!(["192.168.1.0/24"])),
    ] {
        let report = report_of(&json!({"schemaVersion": 2, "network": { key: value }}));
        assert_eq!(
            code_at(&report, &format!("network.{key}")),
            issue_code::UNKNOWN_KEY
        );
    }
}

// ---- limits ------------------------------------------------------------------------------

#[test]
fn oversized_document_string_and_array_are_rejected() {
    // Document: text over the limit is refused before parsing.
    let big = format!(
        r#"{{"general": {{"dataDir": "{}"}}}}"#,
        "a".repeat(MAX_FILE_BYTES as usize)
    );
    let report = validator().dry_run_text(&big);
    assert_eq!(code_at(&report, ""), issue_code::DOCUMENT_TOO_LARGE);
    // The same limit applies to a value that did not come as text.
    let report = report_of(&json!({"general": {"dataDir": "a".repeat(MAX_FILE_BYTES as usize)}}));
    assert_eq!(code_at(&report, ""), issue_code::DOCUMENT_TOO_LARGE);
    // String.
    let report = report_of(&json!({"general": {"dataDir": "a".repeat(4097)}}));
    assert_eq!(code_at(&report, "general.dataDir"), issue_code::TOO_LONG);
    assert_eq!(
        report.at("general.dataDir").unwrap().params["maxLength"],
        4096
    );
    let report = report_of(&json!({"network": {"allowedHosts": ["a".repeat(254)]}}));
    assert_eq!(
        code_at(&report, "network.allowedHosts[0]"),
        issue_code::TOO_LONG
    );
    // Array.
    let hosts: Vec<String> = (0..65).map(|i| format!("h{i}")).collect();
    let report = report_of(&json!({"network": {"allowedHosts": hosts}}));
    assert_eq!(
        code_at(&report, "network.allowedHosts"),
        issue_code::TOO_MANY_ITEMS
    );
    let hosts: Vec<String> = (0..64).map(|i| format!("h{i}")).collect();
    assert!(!report_of(&json!({"network": {"allowedHosts": hosts}})).has_errors());
}

#[test]
fn the_number_of_issues_is_bounded_and_an_error_is_never_lost() {
    let mut network = serde_json::Map::new();
    for i in 0..500 {
        network.insert(format!("bogus{i}"), json!(1));
    }
    let report = report_of(&json!({ "network": network }));
    assert!(report.has_errors());
    assert!(report.is_truncated());
    assert_eq!(report.issues().len(), MAX_ISSUES);
    // Warnings cannot push errors out of the verdict.
    let mut full = ValidationReport::new();
    for _ in 0..MAX_ISSUES {
        full.push(ValidationIssue::warning("x", issue_code::THRESHOLD_ORDER));
    }
    full.push(ValidationIssue::error("y", issue_code::INVALID_TYPE));
    assert!(full.has_errors());
}

#[test]
fn deep_nesting_is_malformed_not_a_crash() {
    let text = format!("{}1{}", "[".repeat(100_000), "]".repeat(100_000));
    let report = validator().dry_run_text(&text);
    assert_eq!(code_at(&report, ""), issue_code::MALFORMED_JSON);
}

// ---- path rules --------------------------------------------------------------------------

#[test]
fn path_rules() {
    let path_issue = |value: &str, context: &ValidationContext| {
        let validator = Validator::new(context.clone());
        let report = validator.dry_run(&json!({"general": {"dataDir": value}}));
        report
            .at("general.dataDir")
            .map(|issue| (issue.code, issue.params.clone()))
    };
    let none = ValidationContext::default();
    let dir = absolute_dir();
    assert_eq!(path_issue(&dir, &none), None);
    assert_eq!(
        path_issue("data", &none),
        None,
        "the built-in default is accepted"
    );
    assert_eq!(
        path_issue("other/relative", &none).unwrap().0,
        issue_code::PATH_NOT_ABSOLUTE
    );
    assert_eq!(
        path_issue(&format!("{dir}/../x"), &none).unwrap().0,
        issue_code::PATH_TRAVERSAL
    );
    assert_eq!(
        path_issue(&format!("{dir}/./x"), &none).unwrap().0,
        issue_code::PATH_NOT_NORMALIZED
    );
    assert_eq!(
        path_issue("a\u{0}b", &none).unwrap().0,
        issue_code::INVALID_FORMAT
    );
    // The file system root.
    let root = std::env::temp_dir().ancestors().last().unwrap().to_owned();
    let (code, params) = path_issue(root.to_str().unwrap(), &none).unwrap();
    assert_eq!(code, issue_code::PATH_FORBIDDEN);
    assert_eq!(params["reason"], "file_system_root");
    // The directory that holds the executable.
    let with_exe = ValidationContext {
        executable_dir: Some(PathBuf::from(&dir)),
    };
    let (code, params) = path_issue(&dir, &with_exe).unwrap();
    assert_eq!(code, issue_code::PATH_FORBIDDEN);
    assert_eq!(params["reason"], "executable_directory");
    assert_eq!(path_issue(&format!("{dir}-other"), &with_exe), None);
}

// ---- cross-field building blocks ---------------------------------------------------------

#[test]
fn threshold_unique_and_reference_rules() {
    use rules::Direction::{HigherIsWorse, LowerIsWorse};
    let check = |warning, critical, direction| {
        let mut report = ValidationReport::new();
        rules::thresholds_ordered(
            &mut report,
            "m.warn",
            warning,
            "m.crit",
            critical,
            direction,
        );
        report
    };
    assert!(!check(70.0, 85.0, HigherIsWorse).has_errors());
    assert!(!check(20.0, 10.0, LowerIsWorse).has_errors());
    for report in [
        check(85.0, 70.0, HigherIsWorse),
        check(70.0, 70.0, HigherIsWorse),
        check(10.0, 20.0, LowerIsWorse),
    ] {
        let issue = report.at("m.crit").unwrap();
        assert_eq!(issue.code, issue_code::THRESHOLD_ORDER);
        assert_eq!(issue.params["warningPath"], "m.warn");
    }

    let mut report = ValidationReport::new();
    rules::unique_identifiers(&mut report, "sdr.devices", ["a", "b", "a", "c", "b"]);
    let found: Vec<(&str, u64)> = report
        .errors()
        .map(|i| (i.path.as_str(), i.params["firstIndex"].as_u64().unwrap()))
        .collect();
    assert_eq!(found, [("sdr.devices[2]", 0), ("sdr.devices[4]", 1)]);
    let mut report = ValidationReport::new();
    rules::unique_identifiers(&mut report, "x", ["a", "b"]);
    assert!(!report.has_errors());

    let mut report = ValidationReport::new();
    rules::reference_exists(
        &mut report,
        "pipelines.profile",
        "noaa-19",
        ["noaa-18", "noaa-19"],
    );
    assert!(!report.has_errors());
    rules::reference_exists(&mut report, "pipelines.profile", "meteor", ["noaa-18"]);
    assert_eq!(
        code_at(&report, "pipelines.profile"),
        issue_code::UNKNOWN_REFERENCE
    );
}

// ---- registered validators ---------------------------------------------------------------

#[derive(Debug)]
struct Registered {
    section: Section,
    reject_when: &'static str,
}

impl SectionValidator for Registered {
    fn section(&self) -> Section {
        self.section
    }

    fn validate(&self, document: &Value, report: &mut ValidationReport) {
        let key = self.section.key();
        if document[key].get(self.reject_when).is_some() {
            report.push(ValidationIssue::error(
                format!("{key}.{}", self.reject_when),
                "config.not_allowed_value",
            ));
        } else {
            report.push(ValidationIssue::warning(key, issue_code::THRESHOLD_ORDER));
        }
    }
}

#[test]
fn a_registered_validator_can_reject_a_document_and_its_error_is_merged() {
    let mut validator = Validator::default();
    validator.register(Arc::new(Registered {
        section: Section::Network,
        reject_when: "port",
    }));
    let report = validator.dry_run(&json!({"network": {"port": 0}}));
    // The built-in error and the registered one, in one list.
    assert_eq!(code_at(&report, "network.port"), issue_code::OUT_OF_RANGE);
    assert_eq!(report.errors().count(), 2, "{report:?}");
    let report = validator.dry_run(&json!({"network": {"port": 8000}}));
    let found = validator.validate(&json!({"network": {"port": 8000}}));
    assert!(report.has_errors() && found.is_err());
    // Without the rejecting condition the registered validator only warns, and the document
    // is accepted with the warning returned.
    let valid = validator.validate(&json!({"network": {}})).unwrap();
    assert_eq!(valid.warnings.len(), 1);
    assert_eq!(valid.warnings[0].path, "network");
}

// ---- all or nothing ----------------------------------------------------------------------

fn manager(
    validator: Validator,
) -> (
    ConfigManager,
    swr_core::Subscription<swr_core::ConfigurationChanged>,
) {
    let bus = EventBus::new();
    let events = bus.subscribe(8);
    (
        ConfigManager::with_validator(Settings::default(), bus, validator),
        events,
    )
}

#[test]
fn a_rejected_candidate_changes_nothing() {
    let (manager, events) = manager(Validator::default());
    let before = manager.snapshot();
    let revision = before.revision();
    for candidate in [
        json!({"network": {"port": 0}}),
        json!({"network": {"listenAddress": "host.example"}}),
        // A valid section next to an invalid one: nothing of the valid one is applied either.
        json!({"general": {"logLevel": "debug"}, "network": {"port": 99999}}),
        json!({"unknown": 1}),
    ] {
        let error = manager.apply_document(revision, &candidate).unwrap_err();
        assert_eq!(error.code(), "config.validation_failed", "{candidate}");
        assert!(matches!(error, ConfigError::Validation(_)));
        assert!(Arc::ptr_eq(&before, &manager.snapshot()));
        assert_eq!(manager.snapshot().revision(), revision);
        assert_eq!(manager.snapshot().settings(), &Settings::default());
        assert!(events.try_recv().is_none(), "no change event");
    }
    // The typed entry point has the same gate.
    let mut typed = Settings::default();
    typed.network.port = 0;
    assert_eq!(
        manager.apply(revision, typed).unwrap_err().code(),
        "config.validation_failed"
    );
    assert!(Arc::ptr_eq(&before, &manager.snapshot()));
    assert!(events.try_recv().is_none());
    // A dry run is not an application either.
    let report = manager.dry_run(&json!({"network": {"port": 0}}));
    assert!(report.has_errors());
    assert!(Arc::ptr_eq(&before, &manager.snapshot()));
}

#[test]
fn a_valid_candidate_is_applied_and_warnings_are_returned() {
    // The built-in rules have no warning; a registered validator gives one.
    let mut validator = Validator::default();
    validator.register(Arc::new(Registered {
        section: Section::Network,
        reject_when: "bogus",
    }));
    let (manager, events) = manager(validator);
    let revision = manager.snapshot().revision();
    let candidate = json!({
        "general": {"logLevel": "trace"},
        "network": {"listenAddress": "127.0.0.1"}
    });
    let Applied::Changed {
        sections, warnings, ..
    } = manager.apply_document(revision, &candidate).unwrap()
    else {
        panic!("expected a change");
    };
    assert_eq!(sections, [Section::General, Section::Network]);
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].code, issue_code::THRESHOLD_ORDER);
    assert_eq!(
        manager.snapshot().settings().general.log_level.name(),
        "trace"
    );
    assert_eq!(
        events.try_recv().unwrap().event.sections(),
        ["general", "network"]
    );
    // A stale revision is still refused, after a valid document.
    assert_eq!(
        manager
            .apply_document(revision, &candidate)
            .unwrap_err()
            .code(),
        "config.stale_revision"
    );
}

// ---- error codes -------------------------------------------------------------------------

#[test]
fn issue_codes_are_valid_unique_and_documented() {
    let documentation = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/modules/swr-config.md"),
    )
    .unwrap();
    let unique: BTreeSet<&&str> = ISSUE_CODES.iter().collect();
    assert_eq!(unique.len(), ISSUE_CODES.len());
    for code in ISSUE_CODES {
        assert!(swr_core::is_valid_code("config", code), "{code}");
        assert!(!swr_config::ERROR_CODES.contains(code), "{code}");
        assert!(
            documentation.contains(&format!("`{code}`")),
            "{code} is not documented"
        );
        assert_ne!(
            ValidationIssue::error("x", code).message(),
            "The value is not valid.",
            "{code} has no message"
        );
    }
}

// ---- generated documents -----------------------------------------------------------------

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

    fn word(&mut self) -> String {
        const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
        (0..=self.below(11))
            .map(|_| char::from(ALPHABET[self.below(ALPHABET.len() as u64) as usize]))
            .collect()
    }

    fn address(&mut self) -> String {
        if self.flag() {
            std::net::Ipv4Addr::from(self.next() as u32).to_string()
        } else {
            std::net::Ipv6Addr::from((u128::from(self.next()) << 64) | u128::from(self.next()))
                .to_string()
        }
    }

    /// A document that satisfies every rule.
    fn valid_document(&mut self) -> Value {
        // Any address: whether the server listens on it is decided at run time.
        let address = self.address();
        let hosts: Vec<String> = (0..self.below(5)).map(|_| self.word()).collect();
        json!({
            "schemaVersion": 2,
            "general": {
                "dataDir": format!("{}/{}", absolute_dir(), self.word()),
                "logLevel": swr_config::LogLevel::NAMES[self.below(5) as usize],
            },
            "network": {
                "listenAddress": address,
                "port": 1 + self.below(65535),
                "allowedHosts": hosts,
            },
        })
    }
}

fn set(document: &mut Value, section: &str, option: &str, value: Value) {
    document[section][option] = value;
}

#[test]
fn generated_valid_documents_pass_and_one_field_beyond_its_limit_fails_with_its_path() {
    let seed: u64 = 0x5eed_c0f1_9028_0001;
    println!("generator seed: {seed}");
    let mut generator = Generator(seed);
    let validator = validator();
    // (section, option, a value beyond the limit, the path of the error)
    let mutations: Vec<(&str, &str, Value, &str)> = vec![
        ("network", "port", json!(0), "network.port"),
        ("network", "port", json!(65536), "network.port"),
        ("network", "port", json!(-1), "network.port"),
        ("network", "port", json!("8790"), "network.port"),
        (
            "network",
            "listenAddress",
            json!("host.example"),
            "network.listenAddress",
        ),
        (
            "network",
            "allowedHosts",
            json!((0..65).map(|i| format!("h{i}")).collect::<Vec<_>>()),
            "network.allowedHosts",
        ),
        (
            "network",
            "allowedHosts",
            json!(["-bad"]),
            "network.allowedHosts[0]",
        ),
        ("general", "logLevel", json!("verbose"), "general.logLevel"),
        (
            "general",
            "dataDir",
            json!("a".repeat(4097)),
            "general.dataDir",
        ),
        (
            "general",
            "dataDir",
            json!(format!("{}/..", absolute_dir())),
            "general.dataDir",
        ),
    ];
    for case in 0..500 {
        let document = generator.valid_document();
        let result = validator.validate(&document);
        assert!(
            result.is_ok(),
            "seed {seed}, case {case}: {document}\n{result:?}"
        );
        // The typed document writes back as the same options.
        let typed = result.unwrap().settings;
        assert_eq!(
            validator.validate_settings(&typed).unwrap().settings,
            typed,
            "seed {seed}, case {case}"
        );
        let (section, option, bad, path) = &mutations[case % mutations.len()];
        let mut mutated = document.clone();
        set(&mut mutated, section, option, bad.clone());
        let report = validator.dry_run(&mutated);
        assert!(
            report.has_errors(),
            "seed {seed}, case {case}: {section}.{option}"
        );
        assert!(
            report.at(path).is_some_and(ValidationIssue::is_error),
            "seed {seed}, case {case}: expected an error at {path}: {report:?}"
        );
    }
}

#[test]
fn hostile_input_never_panics_and_stays_bounded() {
    let seed: u64 = 0x5eed_c0f1_9028_0002;
    println!("generator seed: {seed}");
    let mut generator = Generator(seed);
    let validator = validator();
    for case in 0..3000 {
        let mut text = generator.valid_document().to_string().into_bytes();
        // Damage: flip, delete or insert a few bytes (the text stays valid UTF-8 by lossy
        // conversion), or cut it short.
        for _ in 0..=generator.below(3) {
            if text.is_empty() {
                break;
            }
            let at = generator.below(text.len() as u64) as usize;
            match generator.below(4) {
                0 => text[at] = generator.next() as u8,
                1 => {
                    text.remove(at);
                }
                2 => text.insert(at, b"{}[]\",:\\"[generator.below(8) as usize]),
                _ => text.truncate(at),
            }
        }
        let text = String::from_utf8_lossy(&text).into_owned();
        let report = validator.dry_run_text(&text);
        assert!(
            report.issues().len() <= MAX_ISSUES,
            "seed {seed}, case {case}"
        );
        // A document that validates must be applicable: the typed document exists.
        if !report.has_errors() {
            let value: Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap();
            assert!(
                validator.validate(&value).is_ok(),
                "seed {seed}, case {case}: {text}"
            );
        }
    }
    // Raw random text.
    for _ in 0..2000 {
        let text: String = (0..generator.below(200))
            .map(|_| char::from_u32(generator.below(0x250) as u32).unwrap_or('?'))
            .collect();
        let _ = validator.dry_run_text(&text);
    }
}

// ---- satellites section (task 165) --------------------------------------------------------

#[test]
fn satellite_options_inside_the_limits_are_accepted_and_typed() {
    let document = json!({
        "schemaVersion": 2,
        "satellites": {
            "selection": { "default": "sat-1", "second": "sat-2" },
            "frequencyOverrides": { "sat-1/main": 1_694_100_000_u64 }
        }
    });
    let valid = validator().validate(&document).unwrap();
    let satellites = &valid.settings.satellites;
    assert_eq!(satellites.selection["default"], "sat-1");
    assert_eq!(satellites.frequency_overrides["sat-1/main"], 1_694_100_000);
    assert_eq!(
        valid.settings.to_value().unwrap()["satellites"],
        document["satellites"]
    );
}

#[test]
fn satellite_options_report_each_problem_at_its_own_path() {
    let report = report_of(&json!({
        "satellites": {
            "selection": { "Bad Pipeline": "sat-1", "default": 7, "other": "NOT OK" },
            "frequencyOverrides": {
                "no-slash": 1_700_000_000_u64,
                "sat-1/main": 5,
                "sat-1/low": -3,
                "sat-1/text": "1.7e9",
                "sat-1/high": 50_000_000_000_u64
            }
        }
    }));
    assert_eq!(
        code_at(&report, "satellites.selection.Bad Pipeline"),
        issue_code::INVALID_FORMAT
    );
    assert_eq!(
        code_at(&report, "satellites.selection.default"),
        issue_code::INVALID_TYPE
    );
    assert_eq!(
        code_at(&report, "satellites.selection.other"),
        issue_code::INVALID_FORMAT
    );
    assert_eq!(
        code_at(&report, "satellites.frequencyOverrides.no-slash"),
        issue_code::INVALID_FORMAT
    );
    for key in ["sat-1/main", "sat-1/low", "sat-1/high"] {
        assert_eq!(
            code_at(&report, &format!("satellites.frequencyOverrides.{key}")),
            issue_code::OUT_OF_RANGE
        );
    }
    assert_eq!(
        code_at(&report, "satellites.frequencyOverrides.sat-1/text"),
        issue_code::INVALID_TYPE
    );
}

#[test]
fn satellite_options_must_be_bounded_objects() {
    let report = report_of(&json!({ "satellites": { "selection": [], "frequencyOverrides": 3 } }));
    assert_eq!(
        code_at(&report, "satellites.selection"),
        issue_code::INVALID_TYPE
    );
    assert_eq!(
        code_at(&report, "satellites.frequencyOverrides"),
        issue_code::INVALID_TYPE
    );
    let many: serde_json::Map<String, Value> = (0..=swr_config::MAX_SATELLITE_ENTRIES)
        .map(|i| (format!("p{i}"), json!("sat-1")))
        .collect();
    let report = report_of(&json!({ "satellites": { "selection": many } }));
    assert_eq!(
        code_at(&report, "satellites.selection"),
        issue_code::TOO_MANY_ITEMS
    );
    let report = report_of(&json!({ "satellites": { "unknown": 1 } }));
    assert_eq!(
        code_at(&report, "satellites.unknown"),
        issue_code::UNKNOWN_KEY
    );
}

// ---- sdr section (task 037) ----------------------------------------------------------------

#[test]
fn sdr_options_are_typed_and_their_limits_reported() {
    let document = json!({
        "schemaVersion": 2,
        "sdr": {
            "scanIntervalSeconds": 30,
            "simulatedDevicesEnabled": true,
            "maxConnectedDevices": 2,
            "devices": {
                "airspy:sn:A1B2": {
                    "connectAtStartup": true,
                    "reconnect": { "enabled": false, "initialIntervalMs": 500, "maxIntervalMs": 8000 },
                    "biasTee": true,
                    "recordAtStartup": true,
                    "settings": {
                        "frequencyHz": 1_694_100_000_u64,
                        "sampleRate": 3_000_000,
                        "bandwidthHz": null,
                        "gain": { "mode": "overall", "db": 21.5 },
                        "agc": null,
                        "format": "cs16",
                        "deviceSettings": { "packing": false, "ratio": 0.5 }
                    }
                }
            },
            "playbackFiles": {
                "noaa19.raw": {
                    "path": "playback/noaa19.raw", "format": "cs16",
                    "sampleRate": 2_048_000, "frequencyHz": 137_100_000_u64
                }
            },
            "remoteSources": []
        }
    });
    let valid = validator().validate(&document).unwrap();
    assert_eq!(valid.settings.sdr.scan_interval_seconds, 30);
    assert!(valid.settings.sdr.simulated_devices_enabled);
    assert_eq!(valid.settings.sdr.max_connected_devices, 2);
    let entry = &valid.settings.sdr.devices["airspy:sn:A1B2"];
    assert!(entry.connect_at_startup && !entry.reconnect.enabled);
    assert!(entry.bias_tee);
    assert!(entry.record_at_startup);
    assert_eq!(entry.settings.as_ref().unwrap().format, "cs16");
    let raw = &valid.settings.sdr.playback_files["noaa19.raw"];
    assert_eq!((raw.format.as_str(), raw.sample_rate), ("cs16", 2_048_000));
    assert_eq!(valid.settings.to_value().unwrap()["sdr"], document["sdr"]);

    let report = report_of(&json!({
        "sdr": {
            "scanIntervalSeconds": 0,
            "simulatedDevicesEnabled": 1,
            "maxConnectedDevices": 9,
            "devices": { "airspy:sn:A1": { "settings": { "format": "cs16" } } }
        }
    }));
    assert_eq!(
        code_at(&report, "sdr.scanIntervalSeconds"),
        issue_code::OUT_OF_RANGE
    );
    assert_eq!(
        code_at(&report, "sdr.simulatedDevicesEnabled"),
        issue_code::INVALID_TYPE
    );
    assert_eq!(
        code_at(&report, "sdr.maxConnectedDevices"),
        issue_code::OUT_OF_RANGE
    );
    assert_eq!(
        code_at(&report, "sdr.devices.airspy:sn:A1.settings.frequencyHz"),
        issue_code::INVALID_TYPE
    );
    let many: serde_json::Map<String, Value> = (0..=swr_config::MAX_DEVICE_ENTRIES)
        .map(|i| (format!("rtlsdr:path:{i}"), json!({})))
        .collect();
    let report = report_of(&json!({ "sdr": { "devices": many } }));
    assert_eq!(code_at(&report, "sdr.devices"), issue_code::TOO_MANY_ITEMS);
}

#[test]
fn declared_raw_files_are_validated_with_their_limits() {
    let report = report_of(&json!({
        "sdr": { "playbackFiles": {
            "bad name": { "path": "x", "format": "cu8", "sampleRate": 1, "frequencyHz": 1 },
            "a": { "path": "x", "format": "cs8", "sampleRate": 0, "frequencyHz": 1, "extra": true }
        } }
    }));
    assert_eq!(
        code_at(&report, "sdr.playbackFiles.bad name"),
        issue_code::INVALID_FORMAT
    );
    assert_eq!(
        code_at(&report, "sdr.playbackFiles.a.format"),
        issue_code::NOT_ALLOWED_VALUE
    );
    assert_eq!(
        code_at(&report, "sdr.playbackFiles.a.sampleRate"),
        issue_code::OUT_OF_RANGE
    );
    assert_eq!(
        code_at(&report, "sdr.playbackFiles.a.extra"),
        issue_code::UNKNOWN_KEY
    );
    let many: serde_json::Map<String, Value> = (0..=swr_config::MAX_PLAYBACK_FILES)
        .map(|i| (format!("f{i}"), json!({})))
        .collect();
    let report = report_of(&json!({ "sdr": { "playbackFiles": many } }));
    assert_eq!(
        code_at(&report, "sdr.playbackFiles"),
        issue_code::TOO_MANY_ITEMS
    );
    // Absent, the option is empty.
    let valid = validator().validate(&json!({})).unwrap();
    assert!(valid.settings.sdr.playback_files.is_empty());
}

#[test]
fn the_bias_tee_choice_of_a_device_is_a_boolean_that_defaults_to_off() {
    let valid = validator()
        .validate(&json!({ "sdr": { "devices": { "airspy:sn:A1": {}, "airspy:sn:A2": { "biasTee": true } } } }))
        .unwrap();
    assert!(!valid.settings.sdr.devices["airspy:sn:A1"].bias_tee);
    assert!(valid.settings.sdr.devices["airspy:sn:A2"].bias_tee);
    // The default is written out, so the operator sees the choice that is in force.
    assert_eq!(
        valid.settings.to_value().unwrap()["sdr"]["devices"]["airspy:sn:A1"]["biasTee"],
        false
    );

    let report =
        report_of(&json!({ "sdr": { "devices": { "airspy:sn:A1": { "biasTee": "yes" } } } }));
    assert_eq!(
        code_at(&report, "sdr.devices.airspy:sn:A1.biasTee"),
        issue_code::INVALID_TYPE
    );
}

// ---- pipelines section (task 074) -----------------------------------------------------------

#[test]
fn pipeline_instances_are_typed_and_round_trip() {
    let document = json!({
        "schemaVersion": 2,
        "pipelines": { "instances": {
            "main": {
                "plugin": "example", "pipeline": "chain", "satellite": "sat-a",
                "source": { "device": "airspy:sn:A1" },
                "parameters": { "filter": { "passband_hz": 50000.0, "taps": 31 } },
                "autostart": true
            },
            "replay": {
                "plugin": "p", "pipeline": "q", "satellite": null,
                "source": { "file": "noaa19.raw" }, "parameters": {}, "autostart": false
            }
        } }
    });
    let valid = validator().validate(&document).unwrap();
    let goes = &valid.settings.pipelines.instances["main"];
    assert!(goes.autostart);
    assert_eq!(goes.source.device_id(), "airspy:sn:A1");
    assert_eq!(
        valid.settings.pipelines.instances["replay"]
            .source
            .device_id(),
        "file:sn:noaa19.raw"
    );
    assert_eq!(
        valid.settings.to_value().unwrap()["pipelines"],
        document["pipelines"]
    );
    let report = report_of(&json!({ "pipelines": { "instances": {
        "a": { "plugin": "p", "pipeline": "q", "source": { "device": "bad" } },
        "b": { "plugin": "p" }
    } } }));
    assert_eq!(
        code_at(&report, "pipelines.instances.a.source.device"),
        issue_code::INVALID_FORMAT
    );
    assert_eq!(
        code_at(&report, "pipelines.instances.b.pipeline"),
        issue_code::INVALID_TYPE
    );
    assert_eq!(
        code_at(&report, "pipelines.instances.b.source"),
        issue_code::INVALID_TYPE
    );
}

/// Task 168: the `plugins` section through the validation gate of a candidate document.
#[test]
fn the_plugin_option_is_a_boolean_and_round_trips() {
    let valid = validator()
        .validate(&json!({ "plugins": { "goesHritStoreLritFiles": false } }))
        .unwrap();
    assert!(!valid.settings.plugins.goes_hrit_store_lrit_files);
    assert_eq!(
        valid.settings.to_value().unwrap()["plugins"],
        json!({ "goesHritStoreLritFiles": false })
    );
    let defaults = validator().validate(&json!({})).unwrap();
    assert!(defaults.settings.plugins.goes_hrit_store_lrit_files);
    let report = report_of(&json!({ "plugins": { "goesHritStoreLritFiles": "false" } }));
    assert_eq!(
        code_at(&report, "plugins.goesHritStoreLritFiles"),
        issue_code::INVALID_TYPE
    );
}

/// Task 255: what is stored, through the validation gate of a candidate document: images only by
/// default, the choices are booleans, and the old option decides the choices the document does
/// not give.
#[test]
fn keep_only_images_defaults_to_on_and_the_old_option_is_an_alias() {
    let defaults = validator().validate(&json!({})).unwrap();
    assert!(defaults.settings.storage.keep_only_images);
    assert_eq!(
        defaults.settings.storage.kept_kinds(),
        swr_config::KeptKinds::IMAGES_ONLY
    );

    // The switch off: every kind, as before the task.
    let off = validator()
        .validate(&json!({ "storage": { "keepOnlyImages": false } }))
        .unwrap();
    let kinds = off.settings.storage.kept_kinds();
    assert!(kinds.original_image_files && kinds.emwin_text && kinds.dcs_files);

    // The old option off decides the original image files, the DCS files and the other files.
    let alias = validator()
        .validate(&json!({
            "storage": { "keepOnlyImages": false },
            "plugins": { "goesHritStoreLritFiles": false }
        }))
        .unwrap();
    let kinds = alias.settings.storage.kept_kinds();
    assert!(!kinds.original_image_files && !kinds.dcs_files && !kinds.other_files);
    assert!(kinds.emwin_text && kinds.emwin_graphics && kinds.text_messages);

    // A choice given in the document wins over the old option.
    let given = validator()
        .validate(&json!({
            "storage": { "keepOnlyImages": false, "keepDcsFiles": true },
            "plugins": { "goesHritStoreLritFiles": false }
        }))
        .unwrap();
    assert!(given.settings.storage.kept_kinds().dcs_files);

    // Both on: keep only images wins.
    let both = validator()
        .validate(&json!({
            "storage": { "keepOnlyImages": true },
            "plugins": { "goesHritStoreLritFiles": true }
        }))
        .unwrap();
    assert_eq!(
        both.settings.storage.kept_kinds(),
        swr_config::KeptKinds::IMAGES_ONLY
    );

    for key in [
        "keepOnlyImages",
        "keepOriginalImageFiles",
        "keepEmwinText",
        "keepEmwinGraphics",
        "keepTextMessages",
        "keepDcsFiles",
        "keepOtherFiles",
    ] {
        let report = report_of(&json!({ "storage": { key: "yes" } }));
        assert_eq!(
            code_at(&report, &format!("storage.{key}")),
            issue_code::INVALID_TYPE,
            "{key}"
        );
    }
}

/// Task 233: `storage.productsDir` through the validation gate of a candidate document.
#[test]
fn the_products_directory_defaults_to_products_and_accepts_relative_and_absolute_paths() {
    let defaults = validator().validate(&json!({})).unwrap();
    assert_eq!(
        defaults.settings.storage.products_dir,
        PathBuf::from("products")
    );
    assert_eq!(
        defaults.settings.to_value().unwrap()["storage"],
        json!({
            "productsDir": "products", "minFreeMib": 512,
            "retentionPolicies": serde_json::to_value(swr_config::default_composite_policies()).unwrap(), "retentionIntervalMinutes": 60,
            "keepOnlyImages": true, "keepOriginalImageFiles": true, "keepEmwinText": true,
            "keepEmwinGraphics": true, "keepTextMessages": true, "keepDcsFiles": true,
            "keepOtherFiles": true, "backupIntervalHours": 24, "backupKeep": 7,
            "bulletinBudgetMib": 256, "bulletinAlertGraceDays": 3, "bulletinFollowDays": 30,
            "bulletinMaxEventDays": 14, "bulletinFollow": "", "bulletinDropClasses": "other",
            "textIndexEnabled": true, "textIndexFlushSeconds": 60, "textIndexFlushBatch": 500,
            "textIndexBufferRecords": 2000, "textIndexBufferMib": 16,
            "textIndexBulletinDays": 30, "textIndexDcsDays": 30, "textIndexMaxMib": 1024,
            "textIndexDcsAllPlatforms": true, "textIndexDcsFilterFile": ""
        })
    );
    let relative = validator()
        .validate(&json!({ "storage": { "productsDir": "received/weather" } }))
        .unwrap();
    assert_eq!(
        relative.settings.storage.products_dir,
        PathBuf::from("received/weather")
    );
    let absolute = format!("{}/products", absolute_dir());
    let valid = validator()
        .validate(&json!({ "storage": { "productsDir": absolute } }))
        .unwrap();
    assert_eq!(
        valid.settings.storage.products_dir,
        PathBuf::from(&absolute)
    );
}

/// Task 087: `storage.minFreeMib` defaults to 512, accepts 0 (guard off) up to its bound and
/// refuses a negative, fractional, oversized or non-numeric value.
#[test]
fn the_minimum_free_space_has_a_default_a_range_and_a_type() {
    let defaults = validator().validate(&json!({})).unwrap();
    assert_eq!(defaults.settings.storage.min_free_mib, 512);
    for good in [0_u64, 1, 4096, 1 << 30] {
        let valid = validator()
            .validate(&json!({ "storage": { "minFreeMib": good } }))
            .unwrap();
        assert_eq!(valid.settings.storage.min_free_mib, good);
    }
    for bad in [json!(-1), json!((1_u64 << 30) + 1), json!(1.5), json!("5")] {
        let report = report_of(&json!({ "storage": { "minFreeMib": bad } }));
        assert!(report.at("storage.minFreeMib").is_some(), "{bad}");
    }
}

/// Task 171: without the key there is no policy (nothing is ever deleted); a valid policy reads back
/// typed and equal; invalid policies, a zero or negative limit, an unknown target, a reserved
/// action and two contradictory policies are refused before saving; the interval is bounded.
#[test]
fn retention_policies_default_to_none_and_are_validated_before_saving() {
    let defaults = validator().validate(&json!({})).unwrap();
    // Task 431: only the short retention of the four USRG composites, none other.
    assert_eq!(defaults.settings.storage.retention_policies.len(), 4);
    assert!(
        defaults
            .settings
            .storage
            .retention_policies
            .values()
            .all(|p| p.rule.is_some())
    );
    assert_eq!(defaults.settings.storage.retention_interval_minutes, 60);

    let policies = json!({
        "old": { "name": "Old images", "enabled": false, "action": "delete", "area": "products",
                 "satellite": "goes-19", "productType": "image", "maxAgeDays": 30 },
        "cap": { "name": "Cap", "enabled": false, "action": "delete", "area": "all",
                 "satellite": null, "productType": null, "maxTotalMib": 2048 }
    });
    let valid = validator()
        .validate(
            &json!({ "storage": { "retentionPolicies": policies, "retentionIntervalMinutes": 5 } }),
        )
        .unwrap();
    let typed = &valid.settings.storage.retention_policies;
    assert_eq!(typed.len(), 2);
    assert_eq!(
        typed["old"].criterion,
        swr_config::RetentionCriterion::days(30)
    );
    // The shape before task 257 is read and written in the new one (selector sets, `maxAge`).
    let written = valid.settings.to_value().unwrap()["storage"]["retentionPolicies"].clone();
    assert_eq!(written["old"]["satellites"], json!(["goes-19"]));
    assert_eq!(written["old"]["productTypes"], json!(["image"]));
    assert_eq!(
        written["old"]["maxAge"],
        json!({ "value": 30, "unit": "days" })
    );
    assert_eq!(written["cap"]["satellites"], json!([]));
    assert_eq!(written["cap"]["maxTotalMib"], json!(2048));
    let again = validator()
        .validate(&json!({ "storage": { "retentionPolicies": written } }))
        .unwrap();
    assert_eq!(again.settings.storage.retention_policies, *typed);

    for (entry, path) in [
        (
            json!({ "name": "A", "area": "all", "maxFiles": 0 }),
            "storage.retentionPolicies.a.maxFiles",
        ),
        (
            json!({ "name": "A", "area": "all", "maxAgeDays": -1 }),
            "storage.retentionPolicies.a.maxAgeDays",
        ),
        (
            json!({ "name": "A", "area": "tmp", "maxFiles": 1 }),
            "storage.retentionPolicies.a.area",
        ),
        (
            json!({ "name": "A", "area": "all" }),
            "storage.retentionPolicies.a.criterion",
        ),
        (
            json!({ "name": "A", "area": "all", "maxFiles": 1, "action": "shred" }),
            "storage.retentionPolicies.a.action",
        ),
        (
            json!({ "name": "A", "area": "all", "maxAgeDays": 1, "action": "compactLossless" }),
            "storage.retentionPolicies.a.area",
        ),
        (
            json!({ "name": "A", "area": "products", "maxFiles": 1, "action": "compactLossless" }),
            "storage.retentionPolicies.a.maxFiles",
        ),
    ] {
        let report = report_of(&json!({ "storage": { "retentionPolicies": { "a": entry } } }));
        assert!(report.at(path).is_some(), "{path}");
    }

    // The compaction (task 223): products area, by age, disabled until its preview.
    let compaction = validator()
        .validate(&json!({ "storage": { "retentionPolicies": { "c": {
            "name": "Compact", "action": "compactLossless", "area": "products", "maxAgeDays": 30
        } } } }))
        .unwrap();
    let typed = &compaction.settings.storage.retention_policies["c"];
    assert_eq!(typed.action, swr_config::RetentionAction::CompactLossless);
    assert!(!typed.enabled);

    let report = report_of(&json!({ "storage": { "retentionPolicies": {
        "a": { "name": "A", "area": "products", "maxFiles": 10 },
        "b": { "name": "B", "area": "products", "maxFiles": 20 }
    } } }));
    let issue = report.at("storage.retentionPolicies.b").unwrap();
    assert_eq!(issue.code, swr_config::issue_code::RETENTION_CONFLICT);

    for bad in [json!(4), json!(10_081), json!("60")] {
        let report = report_of(&json!({ "storage": { "retentionIntervalMinutes": bad } }));
        assert!(
            report.at("storage.retentionIntervalMinutes").is_some(),
            "{bad}"
        );
    }
}

#[test]
fn the_products_directory_refuses_traversal_unnormalized_and_forbidden_paths() {
    let issue = |value: &str, context: &ValidationContext| {
        Validator::new(context.clone())
            .dry_run(&json!({ "storage": { "productsDir": value } }))
            .at("storage.productsDir")
            .map(|i| (i.code, i.params.clone()))
    };
    let none = ValidationContext::default();
    let dir = absolute_dir();
    assert_eq!(
        issue("../elsewhere", &none).unwrap().0,
        issue_code::PATH_TRAVERSAL
    );
    assert_eq!(
        issue(&format!("{dir}/../x"), &none).unwrap().0,
        issue_code::PATH_TRAVERSAL
    );
    assert_eq!(
        issue("a/./b", &none).unwrap().0,
        issue_code::PATH_NOT_NORMALIZED
    );
    assert_eq!(issue("", &none).unwrap().0, issue_code::INVALID_FORMAT);
    assert_eq!(
        issue("a\u{0}b", &none).unwrap().0,
        issue_code::INVALID_FORMAT
    );
    // The file system root and the directory of the executable.
    let root = std::env::temp_dir().ancestors().last().unwrap().to_owned();
    let (code, params) = issue(root.to_str().unwrap(), &none).unwrap();
    assert_eq!(code, issue_code::PATH_FORBIDDEN);
    assert_eq!(params["reason"], "file_system_root");
    let with_exe = ValidationContext {
        executable_dir: Some(PathBuf::from(&dir)),
    };
    assert_eq!(
        issue(&dir, &with_exe).unwrap().1["reason"],
        "executable_directory"
    );
    // System directories, whatever the platform of the absolute form that reaches the check.
    let system = if cfg!(windows) {
        [r"C:\Windows\System32", r"C:\Program Files\x", r"c:\windows"]
    } else {
        ["/etc/swr", "/usr/local/products", "/proc"]
    };
    for path in system {
        let (code, params) = issue(path, &none).unwrap_or_else(|| panic!("{path} accepted"));
        assert_eq!(code, issue_code::PATH_FORBIDDEN, "{path}");
        assert_eq!(params["reason"], "system_directory", "{path}");
    }
    // A sibling whose name only starts like a system directory is allowed.
    let allowed = if cfg!(windows) {
        r"C:\Windows-products"
    } else {
        "/etcetera/products"
    };
    assert_eq!(issue(allowed, &none), None);
    // A rooted or drive-relative path of Windows would escape the data directory when joined.
    if cfg!(windows) {
        for path in [r"\products", "C:products"] {
            assert_eq!(
                issue(path, &none).unwrap().1["reason"],
                "not_plain_relative",
                "{path}"
            );
        }
    }
    // The wrong type is refused.
    let report = report_of(&json!({ "storage": { "productsDir": 5 } }));
    assert_eq!(
        code_at(&report, "storage.productsDir"),
        issue_code::INVALID_TYPE
    );
}

/// Task 154: the `database` section defaults to SQLite and needs nothing.
#[test]
fn the_database_section_defaults_to_sqlite_in_the_data_directory() {
    let defaults = validator().validate(&json!({})).unwrap();
    let database = &defaults.settings.database;
    assert_eq!(database.backend, swr_config::DatabaseBackend::Sqlite);
    assert_eq!(database.sqlite_file, PathBuf::from("metadata.sqlite"));
    assert_eq!(
        defaults.settings.to_value().unwrap()["database"]["backend"],
        "sqlite"
    );
    let custom = validator()
        .validate(&json!({ "database": { "sqliteFile": "db/station.sqlite", "connectTimeoutSeconds": 30 } }))
        .unwrap();
    assert_eq!(
        custom.settings.database.sqlite_file,
        PathBuf::from("db/station.sqlite")
    );
    assert_eq!(custom.settings.database.connect_timeout_seconds, 30);
}

#[test]
fn the_database_section_rejects_an_unknown_backend_and_a_password_option() {
    let report = report_of(&json!({ "database": { "backend": "mysql" } }));
    assert_eq!(
        code_at(&report, "database.backend"),
        issue_code::NOT_ALLOWED_VALUE
    );
    for key in ["password", "passwordEnv", "passwordFile"] {
        let report = report_of(&json!({ "database": { key: "s3cret-value" } }));
        let issue = report
            .issues()
            .iter()
            .find(|i| i.code == issue_code::UNKNOWN_KEY)
            .unwrap_or_else(|| panic!("`{key}` must be refused: {report:?}"));
        // The refused value is never echoed back.
        assert!(!format!("{issue:?}").contains("s3cret-value"));
    }
    let report = report_of(&json!({ "database": { "sqliteFile": "AUTH.sqlite" } }));
    assert_eq!(
        code_at(&report, "database.sqliteFile"),
        issue_code::PATH_FORBIDDEN
    );
    let report = report_of(
        &json!({ "database": { "tlsMode": "maybe", "port": 70000, "connectTimeoutSeconds": 0 } }),
    );
    assert_eq!(
        code_at(&report, "database.tlsMode"),
        issue_code::NOT_ALLOWED_VALUE
    );
    assert_eq!(code_at(&report, "database.port"), issue_code::OUT_OF_RANGE);
    assert_eq!(
        code_at(&report, "database.connectTimeoutSeconds"),
        issue_code::OUT_OF_RANGE
    );
}

/// A server backend does not exist before tasks 235 and 236: it is refused, and its connection
/// options are checked so the operator sees every problem at once.
#[test]
fn a_server_backend_is_not_implemented_and_needs_its_connection_options() {
    for backend in ["postgresql", "mariadb"] {
        let report = report_of(&json!({ "database": { "backend": backend } }));
        assert_eq!(
            code_at(&report, "database.backend"),
            issue_code::NOT_IMPLEMENTED
        );
        for key in ["database.host", "database.user"] {
            let issue = report.at(key).unwrap();
            assert_eq!(issue.code, issue_code::REQUIRED);
            assert_eq!(issue.params["when"], "server_backend");
        }
        let report = report_of(&json!({ "database": {
            "backend": backend, "host": "db .example", "name": "1-bad", "user": "swr; drop"
        } }));
        assert_eq!(
            code_at(&report, "database.host"),
            issue_code::INVALID_FORMAT
        );
        assert_eq!(
            code_at(&report, "database.name"),
            issue_code::INVALID_FORMAT
        );
        assert_eq!(
            code_at(&report, "database.user"),
            issue_code::INVALID_FORMAT
        );
        let report = report_of(&json!({ "database": {
            "backend": backend, "host": "db.example.org", "user": "swr"
        } }));
        assert_eq!(report.issues().len(), 1, "{report:?}");
    }
}

/// Task 219: the rendition options of `images` have their defaults, ranges and types, and the tile
/// size is one of the accepted sizes.
#[test]
fn the_rendition_options_have_defaults_ranges_and_types() {
    let defaults = validator().validate(&json!({})).unwrap();
    let mut images = defaults.settings.to_value().unwrap()["images"].clone();
    let rules = images
        .as_object_mut()
        .unwrap()
        .remove("enhancementRules")
        .unwrap();
    assert_eq!(
        rules,
        serde_json::to_value(swr_config::default_rules()).unwrap()
    );
    let watermark = images.as_object_mut().unwrap().remove("watermark").unwrap();
    assert_eq!(
        watermark,
        serde_json::to_value(swr_config::Watermark::default()).unwrap()
    );
    // A new installation has the Animations group of the public gallery selected (task 400).
    let products = images["publicGallery"]
        .as_object_mut()
        .unwrap()
        .remove("products")
        .unwrap();
    let expected: Vec<String> = swr_config::default_rules()
        .keys()
        .map(|id| format!("animation:{id}"))
        .collect();
    assert_eq!(products, json!(expected));
    assert_eq!(
        images,
        json!({
            "thumbnailSize": 256, "previewMaxSide": 2048, "tileSize": 512, "jpegQuality": 85,
            "tilesKeepDays": 7, "animationMaxFrames": 96,
            "animationFfmpegPath": "", "animationMaxExportMib": 200,
            "colourFalseColour": false, "colourInfrared": false, "colourRegionFd": true,
            "colourRegionM1": true, "colourRegionM2": true, "colourWaitMinutes": 5,
            "discardIncomplete": false, "minimumCompletePercent": 100,
            "enhancedProducts": false,
            "simpleTypeColour": true, "simpleTypeClouds": true, "simpleTypeMoisture": true,
            "simpleTypeStorms": false, "simpleTypeSeaTemperature": false,
            "simpleTypeGroundTemperature": false, "simpleTypeCloudHeight": false,
            "publicGallery": {
                "enabled": false, "title": "", "maxAgeDays": 7,
                "showStationLocation": false
            }
        })
    );
    let valid = validator()
        .validate(&json!({ "images": {
            "previewMaxSide": 512, "tileSize": 256, "jpegQuality": 95, "tilesKeepDays": 365,
            "animationMaxFrames": 300
        } }))
        .unwrap();
    let images = &valid.settings.images;
    assert_eq!(
        (
            images.preview_max_side,
            images.tile_size,
            images.jpeg_quality,
            images.tiles_keep_days
        ),
        (512, 256, 95, 365)
    );
    assert_eq!(images.animation_max_frames, 300);
    assert_eq!(
        images.thumbnail_size, 256,
        "the other options keep their defaults"
    );
    for (key, good) in [
        ("previewMaxSide", vec![512, 2048, 4096]),
        ("tileSize", vec![256, 512]),
        ("jpegQuality", vec![50, 85, 95]),
        ("tilesKeepDays", vec![1, 7, 365]),
        ("animationMaxFrames", vec![10, 96, 300]),
        ("animationMaxExportMib", vec![1, 200, 2048]),
    ] {
        for value in good {
            assert!(
                validator()
                    .validate(&json!({ "images": { key: value } }))
                    .is_ok(),
                "{key} = {value}"
            );
        }
    }
    for (key, bad) in [
        (
            "previewMaxSide",
            vec![
                json!(511),
                json!(4097),
                json!(-1),
                json!(1024.5),
                json!("2048"),
            ],
        ),
        (
            "tileSize",
            vec![
                json!(255),
                json!(513),
                json!(0),
                json!("512"),
                json!(256.0001),
            ],
        ),
        (
            "jpegQuality",
            vec![json!(49), json!(96), json!(100), json!(true)],
        ),
        (
            "tilesKeepDays",
            vec![json!(0), json!(366), json!(-7), json!(null)],
        ),
        (
            "animationMaxFrames",
            vec![json!(9), json!(301), json!(0), json!(96.5), json!("96")],
        ),
        (
            "animationMaxExportMib",
            vec![json!(0), json!(2049), json!(-1), json!("200"), json!(null)],
        ),
        (
            "animationFfmpegPath",
            vec![
                json!(5),
                json!(true),
                json!("a\u{0}b"),
                json!("x".repeat(4097)),
            ],
        ),
    ] {
        for value in bad {
            let report = report_of(&json!({ "images": { key: value } }));
            assert!(
                report.at(&format!("images.{key}")).is_some(),
                "{key} = {value}"
            );
        }
    }
    // A tile size between the two accepted ones passes the range and is refused by its own rule.
    let report = report_of(&json!({ "images": { "tileSize": 384 } }));
    let issue = report.at("images.tileSize").unwrap();
    assert_eq!(issue.code, "config.not_allowed_value");
    assert_eq!(issue.params["allowed"], json!([256, 512]));
    // An unknown option of the section is still refused (the old nested form included).
    let report = report_of(&json!({ "images": { "renditions": { "tileSize": 512 } } }));
    assert!(report.at("images.renditions").is_some());
}

/// Task 252: the easy mode of the colour images is off by default, every region is on, a document
/// without the keys (an older file) takes the defaults, and a wrong type or a wait outside 1 to 60
/// minutes is refused at its own path.
#[test]
fn the_colour_images_easy_mode_is_off_by_default_and_validated() {
    let defaults = validator().validate(&json!({})).unwrap();
    let images = &defaults.settings.images;
    assert!(!images.colour_false_colour && !images.colour_infrared);
    assert!(images.colour_region_fd && images.colour_region_m1 && images.colour_region_m2);
    assert_eq!(images.colour_wait_minutes, 5);
    // An older file with only the previous options of the section loads with the defaults.
    let older = validator()
        .validate(&json!({ "images": { "thumbnailSize": 128, "jpegQuality": 90 } }))
        .unwrap();
    assert_eq!(older.settings.images.thumbnail_size, 128);
    assert!(!older.settings.images.colour_false_colour);
    assert_eq!(older.settings.images.colour_wait_minutes, 5);

    let on = validator()
        .validate(&json!({ "images": {
            "colourFalseColour": true, "colourInfrared": true, "colourRegionFd": true,
            "colourRegionM1": false, "colourRegionM2": false, "colourWaitMinutes": 60
        } }))
        .unwrap();
    let images = &on.settings.images;
    assert!(images.colour_false_colour && images.colour_infrared && images.colour_region_fd);
    assert!(!images.colour_region_m1 && !images.colour_region_m2);
    assert_eq!(images.colour_wait_minutes, 60);
    assert!(
        validator()
            .validate(&json!({ "images": { "colourWaitMinutes": 1 } }))
            .is_ok()
    );
    for (key, bad) in [
        (
            "colourFalseColour",
            vec![json!("true"), json!(1), json!(null)],
        ),
        ("colourInfrared", vec![json!("yes"), json!(0)]),
        ("colourRegionFd", vec![json!("fd")]),
        ("colourRegionM1", vec![json!(2)]),
        ("colourRegionM2", vec![json!([true])]),
        (
            "colourWaitMinutes",
            vec![json!(0), json!(61), json!(-1), json!(5.5), json!("5")],
        ),
    ] {
        for value in bad {
            let report = report_of(&json!({ "images": { key: value } }));
            assert!(
                report.at(&format!("images.{key}")).is_some(),
                "{key} = {value}"
            );
        }
    }
}

/// Task 256: discarding incomplete images is off by default with a floor of 100 percent, and a wrong
/// type or a floor outside 1 to 100 is refused at its own path.
#[test]
fn discarding_incomplete_images_has_its_defaults_range_and_types() {
    let defaults = validator().validate(&json!({})).unwrap();
    let images = &defaults.settings.images;
    assert!(!images.discard_incomplete);
    assert_eq!(images.minimum_complete_percent, 100);
    for percent in [1, 50, 85, 100] {
        let valid = validator()
            .validate(&json!({ "images": {
                "discardIncomplete": true, "minimumCompletePercent": percent
            } }))
            .unwrap();
        assert_eq!(
            valid.settings.images.incomplete_floor(),
            Some(u8::try_from(percent).unwrap())
        );
    }
    for (key, bad) in [
        (
            "discardIncomplete",
            vec![json!("true"), json!(1), json!(null)],
        ),
        (
            "minimumCompletePercent",
            vec![
                json!(0),
                json!(101),
                json!(-1),
                json!(85.5),
                json!("85"),
                json!(null),
            ],
        ),
    ] {
        for value in bad {
            let report = report_of(&json!({ "images": { key: value } }));
            assert!(
                report.at(&format!("images.{key}")).is_some(),
                "{key} = {value}"
            );
        }
    }
}

/// Task 226: `monitoring.qualityHistory` has its defaults, limits and types, and a missing key
/// keeps its default.
#[test]
fn the_quality_history_options_have_defaults_limits_and_types() {
    let defaults = validator().validate(&json!({})).unwrap();
    assert_eq!(
        defaults.settings.to_value().unwrap()["monitoring"],
        json!({
            "qualityHistory": {
                "enabled": true, "prefixes": ["pipeline.", "reception."], "keepDays": 30
            },
            "metricsHistory": { "enabled": true, "flushMinutes": 10, "keepDays": 7 }
        })
    );
    let valid = validator()
        .validate(&json!({ "monitoring": { "qualityHistory": {
            "enabled": false, "prefixes": ["cpu.", "x"], "keepDays": 365
        } } }))
        .unwrap();
    let history = &valid.settings.monitoring.quality_history;
    assert!(!history.enabled);
    assert_eq!(history.prefixes, ["cpu.", "x"]);
    assert_eq!(history.keep_days, 365);
    let partial = validator()
        .validate(&json!({ "monitoring": { "qualityHistory": { "keepDays": 1 } } }))
        .unwrap();
    let history = &partial.settings.monitoring.quality_history;
    assert_eq!(history.keep_days, 1);
    assert!(history.enabled);
    assert_eq!(history.prefixes, ["pipeline.", "reception."]);

    let sixteen: Vec<String> = (0..16).map(|n| format!("p{n}.")).collect();
    assert!(
        validator()
            .validate(&json!({ "monitoring": { "qualityHistory": { "prefixes": sixteen } } }))
            .is_ok()
    );
    let seventeen: Vec<String> = (0..17).map(|n| format!("p{n}.")).collect();
    let longest = "x".repeat(64);
    let too_long = "x".repeat(65);
    for (value, path, code) in [
        (
            json!({ "keepDays": 0 }),
            "monitoring.qualityHistory.keepDays",
            "config.out_of_range",
        ),
        (
            json!({ "keepDays": 366 }),
            "monitoring.qualityHistory.keepDays",
            "config.out_of_range",
        ),
        (
            json!({ "keepDays": "30" }),
            "monitoring.qualityHistory.keepDays",
            "config.invalid_type",
        ),
        (
            json!({ "enabled": "yes" }),
            "monitoring.qualityHistory.enabled",
            "config.invalid_type",
        ),
        (
            json!({ "prefixes": [] }),
            "monitoring.qualityHistory.prefixes",
            "config.required",
        ),
        (
            json!({ "prefixes": "pipeline." }),
            "monitoring.qualityHistory.prefixes",
            "config.invalid_type",
        ),
        (
            json!({ "prefixes": seventeen }),
            "monitoring.qualityHistory.prefixes",
            "config.too_many_items",
        ),
        (
            json!({ "prefixes": [""] }),
            "monitoring.qualityHistory.prefixes[0]",
            "config.invalid_format",
        ),
        (
            json!({ "prefixes": [too_long] }),
            "monitoring.qualityHistory.prefixes[0]",
            "config.too_long",
        ),
        (
            json!({ "prefixes": ["caf\u{e9}"] }),
            "monitoring.qualityHistory.prefixes[0]",
            "config.invalid_format",
        ),
        (
            json!({ "prefixes": ["a", "a"] }),
            "monitoring.qualityHistory.prefixes[1]",
            "config.duplicate_entry",
        ),
        (
            json!({ "prefixes": [1] }),
            "monitoring.qualityHistory.prefixes[0]",
            "config.invalid_type",
        ),
        (
            json!({ "interval": 1 }),
            "monitoring.qualityHistory.interval",
            "config.unknown_key",
        ),
    ] {
        let report = report_of(&json!({ "monitoring": { "qualityHistory": value } }));
        assert_eq!(code_at(&report, path), code, "{path}");
    }
    assert!(
        validator()
            .validate(&json!({ "monitoring": { "qualityHistory": { "prefixes": [longest] } } }))
            .is_ok()
    );
    let report = report_of(&json!({ "monitoring": { "qualityHistory": [] } }));
    assert_eq!(
        code_at(&report, "monitoring.qualityHistory"),
        "config.invalid_type"
    );
    let report = report_of(&json!({ "monitoring": { "history": {} } }));
    assert!(report.at("monitoring.history").is_some());
}

/// Task 249: without the keys, the master switch and the rules of automatic enhanced products follow
/// the switches of the easy mode of task 252; with them, the file decides; an invalid rule is refused
/// with its path.
#[test]
fn the_enhancement_rules_follow_the_easy_mode_and_are_validated() {
    let defaults = validator().validate(&json!({})).unwrap();
    assert!(!defaults.settings.images.enhanced_products);
    assert_eq!(
        defaults.settings.images.enhancement_rules,
        swr_config::default_rules()
    );
    let legacy = validator()
        .validate(&json!({ "images": { "colourFalseColour": true, "colourRegionM1": false } }))
        .unwrap();
    let images = &legacy.settings.images;
    assert!(
        images.enhanced_products,
        "the easy mode was on: the master switch follows it"
    );
    assert!(images.enhancement_rules["fc"].enabled);
    assert_eq!(images.enhancement_rules["fc"].regions, ["FD", "M2"]);
    assert!(!images.enhancement_rules["ch13-enhanced"].enabled);
    let given = validator()
        .validate(&json!({ "images": { "colourFalseColour": true, "enhancedProducts": false,
            "enhancementRules": { "mine": { "name": "Mine", "enabled": true, "kind": "enhanced",
                "channels": ["13"], "recipe": { "type": "chain", "steps": [ { "id": "invert" } ] } } } } }))
        .unwrap();
    let images = &given.settings.images;
    assert!(!images.enhanced_products);
    assert_eq!(images.enhancement_rules.len(), 1);
    assert_eq!(images.enhancement_rules["mine"].channels, ["13"]);
    let report = report_of(&json!({ "images": { "enhancementRules": { "bad": {
        "name": "Bad", "kind": "enhanced", "recipe": { "type": "nothing" } } } } }));
    assert_eq!(
        code_at(&report, "images.enhancementRules.bad.recipe.type"),
        issue_code::NOT_ALLOWED_VALUE
    );
}

/// Task 222: the program of the MP4 export is empty (none) or an absolute path without `..`.
#[test]
fn the_ffmpeg_path_of_the_animation_export_is_empty_or_absolute() {
    let none = validator()
        .validate(&json!({ "images": { "animationFfmpegPath": "" } }))
        .unwrap();
    assert_eq!(none.settings.images.animation_ffmpeg_path, "");
    let (absolute, relative) = if cfg!(windows) {
        (r"C:\Tools\ffmpeg\bin\ffmpeg.exe", r"ffmpeg\ffmpeg.exe")
    } else {
        ("/usr/bin/ffmpeg", "bin/ffmpeg")
    };
    let valid = validator()
        .validate(&json!({ "images": { "animationFfmpegPath": absolute } }))
        .unwrap();
    assert_eq!(valid.settings.images.animation_ffmpeg_path, absolute);
    for bad in [relative, "ffmpeg", "/usr/../bin/ffmpeg"] {
        let report = report_of(&json!({ "images": { "animationFfmpegPath": bad } }));
        assert!(report.at("images.animationFfmpegPath").is_some(), "{bad}");
    }
}

/// The session expiry (task 118) is accepted within its bounds and refused outside them: never
/// clamped, so expiry can never be turned off.
#[test]
fn session_expiry_bounds_are_enforced() {
    let defaults = validator().validate(&json!({ "security": {} })).unwrap();
    assert_eq!(defaults.settings.security.session_idle_minutes, 480);
    assert_eq!(defaults.settings.security.session_lifetime_days, 7);
    let edges = validator()
        .validate(&json!({ "security": { "sessionIdleMinutes": 15, "sessionLifetimeDays": 30 } }))
        .unwrap();
    assert_eq!(edges.settings.security.session_idle_minutes, 15);
    assert_eq!(edges.settings.security.session_lifetime_days, 30);
    for bad in [
        json!(0),
        json!(14),
        json!(1441),
        json!(-1),
        json!("480"),
        json!(null),
    ] {
        let report = report_of(&json!({ "security": { "sessionIdleMinutes": bad } }));
        assert!(report.at("security.sessionIdleMinutes").is_some(), "{bad}");
    }
    for bad in [json!(0), json!(31), json!(1.5)] {
        let report = report_of(&json!({ "security": { "sessionLifetimeDays": bad } }));
        assert!(report.at("security.sessionLifetimeDays").is_some(), "{bad}");
    }
    let report = report_of(&json!({ "security": { "sessionToken": "x" } }));
    assert!(report.at("security.sessionToken").is_some());
}

/// The WebSocket connection limits (task 120): accepted within their bounds, refused outside.
#[test]
fn websocket_connection_limit_bounds_are_enforced() {
    let defaults = validator().validate(&json!({ "security": {} })).unwrap();
    let security = &defaults.settings.security;
    assert_eq!(security.ws_max_connections, 0, "the profile's value");
    assert_eq!(security.ws_max_connections_per_user, 8);
    assert_eq!(security.ws_max_connections_per_address, 8);
    let edges = validator()
        .validate(&json!({ "security": {
            "wsMaxConnections": 64,
            "wsMaxConnectionsPerUser": 1,
            "wsMaxConnectionsPerAddress": 64
        } }))
        .unwrap();
    assert_eq!(edges.settings.security.ws_max_connections, 64);
    assert_eq!(edges.settings.security.ws_max_connections_per_user, 1);
    assert_eq!(edges.settings.security.ws_max_connections_per_address, 64);
    for bad in [json!(-1), json!(65), json!(2.5), json!("8")] {
        let report = report_of(&json!({ "security": { "wsMaxConnections": bad } }));
        assert!(report.at("security.wsMaxConnections").is_some(), "{bad}");
    }
    for key in ["wsMaxConnectionsPerUser", "wsMaxConnectionsPerAddress"] {
        for bad in [json!(0), json!(65)] {
            let report = report_of(&json!({ "security": { key: bad } }));
            assert!(
                report.at(&format!("security.{key}")).is_some(),
                "{key} {bad}"
            );
        }
    }
}

/// The request rate limits (task 121): `0` is the profile's value, other values within their
/// bounds; the limiter cannot be turned off on an address that is not loopback.
#[test]
fn rate_limit_bounds_are_enforced_and_disabling_needs_a_loopback_address() {
    let defaults = validator().validate(&json!({ "security": {} })).unwrap();
    let security = &defaults.settings.security;
    assert!(security.rate_limit_enabled);
    assert_eq!(
        security.rate_limit_read_per_minute, 0,
        "the profile's value"
    );
    assert_eq!(security.rate_limit_write_per_minute, 0);
    assert_eq!(security.rate_limit_heavy_per_minute, 0);
    assert_eq!(security.rate_limit_burst_seconds, 20);
    let edges = validator()
        .validate(&json!({ "security": {
            "rateLimitReadPerMinute": 600,
            "rateLimitWritePerMinute": 3000,
            "rateLimitHeavyPerMinute": 6,
            "rateLimitBurstSeconds": 60
        } }))
        .unwrap();
    assert_eq!(edges.settings.security.rate_limit_read_per_minute, 600);
    assert_eq!(edges.settings.security.rate_limit_write_per_minute, 3000);
    assert_eq!(edges.settings.security.rate_limit_heavy_per_minute, 6);
    assert_eq!(edges.settings.security.rate_limit_burst_seconds, 60);
    for (key, bad) in [
        ("rateLimitReadPerMinute", json!(599)),
        ("rateLimitReadPerMinute", json!(12_001)),
        ("rateLimitReadPerMinute", json!(-1)),
        ("rateLimitWritePerMinute", json!(59)),
        ("rateLimitWritePerMinute", json!(3001)),
        ("rateLimitHeavyPerMinute", json!(5)),
        ("rateLimitHeavyPerMinute", json!(601)),
        ("rateLimitBurstSeconds", json!(4)),
        ("rateLimitBurstSeconds", json!(61)),
        ("rateLimitBurstSeconds", json!(0)),
        ("rateLimitEnabled", json!("no")),
    ] {
        let report = report_of(&json!({ "security": { key: bad } }));
        assert!(
            report.at(&format!("security.{key}")).is_some(),
            "{key} {bad}"
        );
    }
    // Off: refused on every interface (the default listening address), accepted on loopback.
    let report = report_of(&json!({ "security": { "rateLimitEnabled": false } }));
    assert_eq!(
        code_at(&report, "security.rateLimitEnabled"),
        issue_code::NOT_ALLOWED_VALUE
    );
    let report = report_of(&json!({
        "network": { "listenAddress": "192.168.1.20" },
        "security": { "rateLimitEnabled": false }
    }));
    assert!(report.at("security.rateLimitEnabled").is_some());
    let local = validator()
        .validate(&json!({
            "network": { "listenAddress": "127.0.0.1" },
            "security": { "rateLimitEnabled": false }
        }))
        .unwrap();
    assert!(!local.settings.security.rate_limit_enabled);
}

// ---- HTTPS and trusted proxies (task 124) -------------------------------------------------

fn absolute_file(name: &str) -> String {
    Path::new(&absolute_dir())
        .join(name)
        .to_string_lossy()
        .into_owned()
}

#[test]
fn https_files_mode_needs_both_files_as_absolute_paths() {
    let report = report_of(&json!({"network": {"https": "files"}}));
    assert_eq!(
        code_at(&report, "network.certificateFile"),
        issue_code::REQUIRED
    );
    assert_eq!(
        code_at(&report, "network.privateKeyFile"),
        issue_code::REQUIRED
    );
    let report = report_of(&json!({"network": {
        "https": "files", "certificateFile": "cert.pem", "privateKeyFile": absolute_file("key.pem")}}));
    assert_eq!(
        code_at(&report, "network.certificateFile"),
        issue_code::PATH_NOT_ABSOLUTE
    );
    assert!(report.at("network.privateKeyFile").is_none());
    let report = report_of(&json!({"network": {
        "https": "files",
        "certificateFile": format!("{}/../x.pem", absolute_dir()),
        "privateKeyFile": absolute_file("key.pem")}}));
    assert_eq!(
        code_at(&report, "network.certificateFile"),
        issue_code::PATH_TRAVERSAL
    );
    let report = report_of(&json!({"network": {
        "https": "files",
        "certificateFile": absolute_file("cert.pem"),
        "privateKeyFile": absolute_file("key.pem")}}));
    assert!(!report.has_errors(), "{report:?}");
    // The generated mode and plain HTTP need no file.
    for mode in ["off", "generated"] {
        assert!(!report_of(&json!({"network": {"https": mode}})).has_errors());
    }
    let report = report_of(&json!({"network": {"https": "on"}}));
    assert_eq!(
        code_at(&report, "network.https"),
        issue_code::NOT_ALLOWED_VALUE
    );
}

#[test]
fn the_redirect_listener_needs_https_and_a_port_of_its_own() {
    let report = report_of(&json!({"network": {"httpRedirectPort": 8080}}));
    assert_eq!(
        code_at(&report, "network.httpRedirectPort"),
        issue_code::NOT_ALLOWED_VALUE
    );
    assert_eq!(
        report.at("network.httpRedirectPort").unwrap().params["reason"],
        "requires_https"
    );
    let report = report_of(
        &json!({"network": {"https": "generated", "port": 8443, "httpRedirectPort": 8443}}),
    );
    assert_eq!(
        report.at("network.httpRedirectPort").unwrap().params["reason"],
        "same_as_port"
    );
    assert!(
        !report_of(&json!({"network": {"https": "generated", "httpRedirectPort": 8080}}))
            .has_errors()
    );
    assert_eq!(
        code_at(
            &report_of(&json!({"network": {"httpRedirectPort": 70000}})),
            "network.httpRedirectPort"
        ),
        issue_code::OUT_OF_RANGE
    );
}

#[test]
fn trusted_proxies_are_networks_and_never_every_address() {
    assert!(
        !report_of(
            &json!({"network": {"trustedProxies": ["127.0.0.1", "10.0.0.0/8", "::1", "fd00::/8"]}})
        )
        .has_errors()
    );
    let report = report_of(&json!({"network": {"trustedProxies": ["proxy.lan"]}}));
    assert_eq!(
        code_at(&report, "network.trustedProxies[0]"),
        issue_code::INVALID_FORMAT
    );
    for every in ["0.0.0.0/0", "::/0"] {
        let report = report_of(&json!({"network": {"trustedProxies": ["10.0.0.1", every]}}));
        assert_eq!(
            code_at(&report, "network.trustedProxies[1]"),
            issue_code::NOT_ALLOWED_VALUE
        );
        assert_eq!(
            report.at("network.trustedProxies[1]").unwrap().params["reason"],
            "trusts_every_address"
        );
    }
}

// ---- remote SDR sources (task 280) ---------------------------------------------------------

fn remote_source(id: &str, protocol: &str, host: &str) -> Value {
    json!({ "id": id, "name": format!("Source {id}"), "protocol": protocol, "host": host, "port": 1234 })
}

#[test]
fn remote_sources_take_their_defaults_and_round_trip() {
    let document = json!({
        "schemaVersion": 2,
        "sdr": {
            "remoteSources": [
                remote_source("roof", "rtltcp", "pi.lan"),
                {
                    "id": "mast-2", "name": "Mast", "protocol": "spyserver", "host": "[::1]",
                    "port": 5555, "connectTimeoutMs": 30_000, "inactivityTimeoutMs": 1_000,
                    "reconnect": { "enabled": false, "initialIntervalMs": 500, "maxIntervalMs": 3_600_000 },
                    "options": { "spyserver.format": "cu8" }
                }
            ],
            "devices": {
                "rtltcp:net:roof": {
                    "connectAtStartup": true,
                    "remoteIdentity": { "manufacturer": "", "model": "R820T", "serial": "gains-29" }
                }
            }
        }
    });
    let valid = validator().validate(&document).unwrap();
    let sources = &valid.settings.sdr.remote_sources;
    assert_eq!(sources.len(), 2);
    assert_eq!(
        sources[0],
        swr_config::SdrRemoteSource::new("roof", "Source roof", "rtltcp", "pi.lan", 1234)
    );
    assert_eq!(sources[0].connect_timeout_ms, 5_000);
    assert_eq!(sources[0].inactivity_timeout_ms, 5_000);
    assert_eq!(
        (
            sources[0].reconnect.enabled,
            sources[0].reconnect.initial_interval_ms,
            sources[0].reconnect.max_interval_ms
        ),
        (true, 2_000, 60_000)
    );
    assert_eq!(sources[1].reconnect.max_interval_ms, 3_600_000);
    assert_eq!(sources[1].device_id(), "spyserver:net:mast-2");
    let entry = &valid.settings.sdr.devices["rtltcp:net:roof"];
    assert_eq!(entry.remote_identity.as_ref().unwrap().model, "R820T");

    // Written and read back unchanged; a remote entry is written without `reconnect`.
    let text = valid.settings.to_json().unwrap();
    let written: Value = serde_json::from_str(&text).unwrap();
    assert!(
        written["sdr"]["devices"]["rtltcp:net:roof"]
            .get("reconnect")
            .is_none()
    );
    let again = validator().validate(&written).unwrap();
    assert_eq!(again.settings, valid.settings);
    let empty = validator()
        .validate(&json!({ "schemaVersion": 2 }))
        .unwrap();
    assert_eq!(
        empty.settings.to_value().unwrap()["sdr"]["remoteSources"],
        json!([])
    );
}

#[test]
fn invalid_remote_sources_are_refused_with_their_path() {
    let report = report_of(&json!({
        "sdr": {
            "remoteSources": [
                remote_source("Bad_Id", "rtltcp", "pi.lan"),
                remote_source("a", "soapyremote", "pi.lan"),
                remote_source("b", "rtltcp", "http://pi.lan"),
                remote_source("c", "rtltcp", "pi.lan:1234"),
                { "id": "d", "name": "", "protocol": "rtltcp", "host": "pi", "port": 0 },
                { "id": "e", "name": "E", "protocol": "rtltcp", "host": "pi", "port": 65_536 },
                {
                    "id": "f", "name": "F", "protocol": "rtltcp", "host": "pi", "port": 1,
                    "connectTimeoutMs": 999, "inactivityTimeoutMs": 60_001,
                    "reconnect": { "initialIntervalMs": 400, "maxIntervalMs": 3_600_001 }
                },
                {
                    "id": "g", "name": "G", "protocol": "rtltcp", "host": "pi", "port": 1,
                    "reconnect": { "initialIntervalMs": 5_000, "maxIntervalMs": 1_000 },
                    "options": { "spyserver.format": "cu8", "rtltcp.biasTeeFork": "yes" }
                },
                {
                    "id": "h", "name": "H", "protocol": "spyserver", "host": "pi", "port": 1,
                    "options": { "spyserver.format": "float" }, "user": "x"
                },
                remote_source("a", "rtltcp", "10.0.0.1"),
                { "id": "i", "name": "I", "protocol": "rtltcp", "port": 1 }
            ],
            "devices": {
                "rtltcp:net:a": { "reconnect": { "enabled": false } },
                "rtlsdr:sn:1": { "remoteIdentity": { "manufacturer": "", "model": "" } }
            }
        }
    }));
    let at = |path: &str| code_at(&report, &format!("sdr.remoteSources.{path}"));
    assert_eq!(at("0.id"), issue_code::INVALID_FORMAT);
    assert_eq!(at("1.protocol"), issue_code::NOT_ALLOWED_VALUE);
    assert_eq!(at("2.host"), issue_code::INVALID_FORMAT);
    assert_eq!(at("3.host"), issue_code::INVALID_FORMAT);
    assert_eq!(at("4.name"), issue_code::INVALID_FORMAT);
    assert_eq!(at("4.port"), issue_code::OUT_OF_RANGE);
    assert_eq!(at("5.port"), issue_code::OUT_OF_RANGE);
    assert_eq!(at("6.connectTimeoutMs"), issue_code::OUT_OF_RANGE);
    assert_eq!(at("6.inactivityTimeoutMs"), issue_code::OUT_OF_RANGE);
    assert_eq!(
        at("6.reconnect.initialIntervalMs"),
        issue_code::OUT_OF_RANGE
    );
    assert_eq!(at("6.reconnect.maxIntervalMs"), issue_code::OUT_OF_RANGE);
    assert_eq!(at("7.reconnect.maxIntervalMs"), issue_code::OUT_OF_RANGE);
    assert_eq!(at("7.options.spyserver.format"), issue_code::UNKNOWN_KEY);
    assert_eq!(at("7.options.rtltcp.biasTeeFork"), issue_code::INVALID_TYPE);
    assert_eq!(
        at("8.options.spyserver.format"),
        issue_code::NOT_ALLOWED_VALUE
    );
    assert_eq!(at("8.user"), issue_code::UNKNOWN_KEY);
    assert_eq!(at("9.id"), issue_code::DUPLICATE_ENTRY);
    assert_eq!(at("10.host"), issue_code::REQUIRED);
    // The policy of a remote source lives only in its entry.
    assert_eq!(
        code_at(&report, "sdr.devices.rtltcp:net:a.reconnect"),
        issue_code::NOT_ALLOWED_VALUE
    );
    assert_eq!(
        code_at(&report, "sdr.devices.rtlsdr:sn:1.remoteIdentity"),
        issue_code::UNKNOWN_KEY
    );

    let many: Vec<Value> = (0..=swr_config::MAX_REMOTE_SOURCES)
        .map(|i| remote_source(&format!("s{i}"), "rtltcp", "pi"))
        .collect();
    let report = report_of(&json!({ "sdr": { "remoteSources": many } }));
    assert_eq!(
        code_at(&report, "sdr.remoteSources"),
        issue_code::TOO_MANY_ITEMS
    );
    let report = report_of(&json!({ "sdr": { "remoteSources": {} } }));
    assert_eq!(
        code_at(&report, "sdr.remoteSources"),
        issue_code::INVALID_TYPE
    );
}

/// Task 394 (ADR-043): the watermark is off by default, every key is checked, and a scope needs what
/// its mode draws.
#[test]
fn the_watermark_is_checked_and_read() {
    let of = |value: serde_json::Value| json!({ "images": { "watermark": value } });
    let defaults = validator().validate(&json!({})).unwrap();
    assert_eq!(
        defaults.settings.images.watermark,
        swr_config::Watermark::default()
    );
    let valid = validator()
        .validate(&of(json!({
            "scope": "all", "mode": "textAndLogo",
            "text": {
                "content": "{station} {{c}}\n{satellite} {time}", "font": "jetbrainsMono",
                "bold": false, "size": 0.03, "colour": "#FFcc00", "opacity": 1, "align": "right",
                "wrap": false, "outline": { "enabled": true, "width": 0.1, "colour": "#000000" }
            },
            "shadow": { "enabled": true, "offsetX": -0.1, "offsetY": 0, "blur": 0.2,
                "colour": "#112233", "opacity": 0.5 },
            "logo": { "file": "logo-0123456789abcdef.png", "scale": 2, "opacity": 0.5,
                "position": "above", "spacing": 1 },
            "placement": { "x": 0, "y": 0.5, "width": 1, "height": 0.02, "anchor": "topLeft",
                "margin": 0.1 },
            "repeat": { "enabled": true, "gap": 0.2 }
        })))
        .unwrap();
    let mark = &valid.settings.images.watermark;
    assert!(mark.scope.covers_exports() && mark.repeat.enabled && !mark.text.bold);
    assert_eq!(mark.placement.anchor.cell(), (0, 0));
    // Each wrong value is named by its path.
    let report = report_of(&of(json!({
        "scope": "everywhere", "mode": 3, "extra": 1,
        "text": { "content": "{latitude}", "font": "arial", "bold": "yes", "size": 0.001,
            "colour": "red", "opacity": 0, "outline": { "width": 0.5 } },
        "shadow": { "blur": "wide", "offsetX": 2 },
        "logo": { "file": "https://example.org/logo.png", "scale": 11 },
        "placement": { "x": -0.1, "width": 0, "anchor": "middle", "margin": 0.3 },
        "repeat": { "gap": 1.5 }
    })));
    for (path, code) in [
        ("scope", issue_code::NOT_ALLOWED_VALUE),
        ("mode", issue_code::INVALID_TYPE),
        ("extra", issue_code::UNKNOWN_KEY),
        ("text.content", issue_code::NOT_ALLOWED_VALUE),
        ("text.font", issue_code::NOT_ALLOWED_VALUE),
        ("text.bold", issue_code::INVALID_TYPE),
        ("text.size", issue_code::OUT_OF_RANGE),
        ("text.colour", issue_code::INVALID_FORMAT),
        ("text.opacity", issue_code::OUT_OF_RANGE),
        ("text.outline.width", issue_code::OUT_OF_RANGE),
        ("shadow.blur", issue_code::INVALID_TYPE),
        ("shadow.offsetX", issue_code::OUT_OF_RANGE),
        ("logo.file", issue_code::INVALID_FORMAT),
        ("logo.scale", issue_code::OUT_OF_RANGE),
        ("placement.x", issue_code::OUT_OF_RANGE),
        ("placement.width", issue_code::OUT_OF_RANGE),
        ("placement.anchor", issue_code::NOT_ALLOWED_VALUE),
        ("placement.margin", issue_code::OUT_OF_RANGE),
        ("repeat.gap", issue_code::OUT_OF_RANGE),
    ] {
        assert_eq!(
            code_at(&report, &format!("images.watermark.{path}")),
            code,
            "{path}"
        );
    }
    // The text on its own: braces, length, lines, control characters.
    for (text, code) in [
        ("{time".to_owned(), issue_code::INVALID_FORMAT),
        ("time}".to_owned(), issue_code::INVALID_FORMAT),
        ("a\tb".to_owned(), issue_code::INVALID_FORMAT),
        ("{}".to_owned(), issue_code::NOT_ALLOWED_VALUE),
        ("x".repeat(201), issue_code::TOO_LONG),
        ("x\n".repeat(6), issue_code::TOO_MANY_ITEMS),
    ] {
        let report = report_of(&of(json!({ "text": { "content": text } })));
        assert_eq!(
            code_at(&report, "images.watermark.text.content"),
            code,
            "{text}"
        );
    }
    // A scope with nothing to draw is refused; the same document switched off is kept.
    for (mode, path) in [("text", "text.content"), ("logo", "logo.file")] {
        let report = report_of(&of(json!({ "scope": "publicGallery", "mode": mode })));
        assert_eq!(
            code_at(&report, &format!("images.watermark.{path}")),
            issue_code::REQUIRED
        );
        assert!(
            validator()
                .validate(&of(json!({ "scope": "off", "mode": mode })))
                .is_ok()
        );
    }
    let report = report_of(&of(
        json!({ "scope": "all", "mode": "textAndLogo", "text": { "content": "  " } }),
    ));
    assert_eq!(report.errors().count(), 2);
}

/// Task 274: the public gallery is off by default, and its object is checked key by key.
#[test]
fn the_public_gallery_is_checked_and_read() {
    let defaults = validator().validate(&json!({})).unwrap();
    assert!(!defaults.settings.images.public_gallery.enabled);
    let valid = validator()
        .validate(&json!({ "images": { "publicGallery": {
            "enabled": true, "title": "Station gallery",
            "products": ["rule:false-colour-fc", "channel:C13", "title:Rainfall rate"],
            "maxAgeDays": 30, "showStationLocation": true
        } } }))
        .unwrap();
    let gallery = &valid.settings.images.public_gallery;
    assert!(gallery.enabled && gallery.show_station_location);
    assert_eq!(gallery.max_age_days, 30);
    assert_eq!(gallery.selectors().len(), 3);
    let report = report_of(&json!({ "images": { "publicGallery": {
        "enabled": "yes", "title": "x".repeat(81),
        "products": ["rule:a", "rule:a", "other:b", 3], "maxAgeDays": 0, "extra": 1
    } } }));
    assert_eq!(
        code_at(&report, "images.publicGallery.enabled"),
        issue_code::INVALID_TYPE
    );
    assert_eq!(
        code_at(&report, "images.publicGallery.title"),
        issue_code::TOO_LONG
    );
    assert_eq!(
        code_at(&report, "images.publicGallery.maxAgeDays"),
        issue_code::OUT_OF_RANGE
    );
    assert_eq!(
        code_at(&report, "images.publicGallery.extra"),
        issue_code::UNKNOWN_KEY
    );
    assert_eq!(
        code_at(&report, "images.publicGallery.products[1]"),
        issue_code::DUPLICATE_ENTRY
    );
    assert_eq!(
        code_at(&report, "images.publicGallery.products[2]"),
        issue_code::INVALID_FORMAT
    );
    assert_eq!(
        code_at(&report, "images.publicGallery.products[3]"),
        issue_code::INVALID_TYPE
    );
    let many: Vec<String> = (0..=swr_config::MAX_PUBLIC_GALLERY_PRODUCTS)
        .map(|n| format!("channel:C{n}"))
        .collect();
    let report = report_of(&json!({ "images": { "publicGallery": { "products": many } } }));
    assert_eq!(
        code_at(&report, "images.publicGallery.products"),
        issue_code::TOO_MANY_ITEMS
    );
}

/// Task 030: the automatic backup options and their ranges.
#[test]
fn the_backup_options_have_defaults_and_ranges() {
    let defaults = validator().validate(&json!({})).unwrap();
    assert_eq!(defaults.settings.storage.backup_interval_hours, 24);
    assert_eq!(defaults.settings.storage.backup_keep, 7);
    let off = validator()
        .validate(&json!({ "storage": { "backupIntervalHours": 0, "backupKeep": 1 } }))
        .unwrap();
    assert_eq!(off.settings.storage.backup_interval_hours, 0);
    assert_eq!(off.settings.storage.backup_keep, 1);
    for (key, value) in [
        ("backupIntervalHours", json!(8761)),
        ("backupKeep", json!(0)),
        ("backupKeep", json!(101)),
        ("backupKeep", json!("seven")),
    ] {
        let report = report_of(&json!({ "storage": { key: value } }));
        assert!(report.at(&format!("storage.{key}")).is_some(), "{key}");
    }
}

/// Task 212: the weather bulletin retention options, their ranges and the lists.
#[test]
fn the_bulletin_retention_options_have_defaults_ranges_and_lists() {
    let defaults = validator().validate(&json!({})).unwrap();
    let storage = &defaults.settings.storage;
    assert_eq!(storage.bulletin_budget_mib, 256);
    assert_eq!(storage.bulletin_alert_grace_days, 3);
    assert_eq!(storage.bulletin_follow_days, 30);
    assert_eq!(storage.bulletin_max_event_days, 14);
    assert!(storage.bulletin_follow_entries().is_empty());
    assert_eq!(storage.bulletin_drop_entries(), ["other"]);
    let set = validator()
        .validate(&json!({ "storage": {
            "bulletinBudgetMib": 1, "bulletinAlertGraceDays": 0, "bulletinFollowDays": 365,
            "bulletinMaxEventDays": 60,
            "bulletinFollow": "station:KSEA, product:KHNX:WSW*,, ", "bulletinDropClasses": ""
        } }))
        .unwrap();
    let storage = &set.settings.storage;
    assert_eq!(storage.bulletin_budget_mib, 1);
    assert_eq!(storage.bulletin_alert_grace_days, 0);
    assert_eq!(
        storage.bulletin_follow_entries(),
        ["station:KSEA", "product:KHNX:WSW*"]
    );
    assert!(storage.bulletin_drop_entries().is_empty());
    let long_entry = "x".repeat(81);
    let many = vec!["a"; 65].join(",");
    for (key, value) in [
        ("bulletinBudgetMib", json!(0)),
        ("bulletinBudgetMib", json!(65_537)),
        ("bulletinAlertGraceDays", json!(91)),
        ("bulletinFollowDays", json!(0)),
        ("bulletinFollowDays", json!(366)),
        ("bulletinMaxEventDays", json!(0)),
        ("bulletinMaxEventDays", json!(61)),
        ("bulletinBudgetMib", json!("big")),
        ("bulletinFollow", json!(7)),
        ("bulletinFollow", json!(long_entry)),
        ("bulletinFollow", json!(many)),
        ("bulletinFollow", json!("station:K SEA")),
        ("bulletinDropClasses", json!(vec!["a"; 17].join(","))),
    ] {
        let report = report_of(&json!({ "storage": { key: value.clone() } }));
        assert!(
            report.at(&format!("storage.{key}")).is_some(),
            "{key} {value}"
        );
    }
}

/// Task 376: the options of the text index, their defaults and ranges; a flush interval of 0 is
/// refused.
#[test]
fn the_text_index_options_have_defaults_and_ranges() {
    let defaults = validator().validate(&json!({})).unwrap();
    let storage = &defaults.settings.storage;
    assert!(storage.text_index_enabled);
    assert_eq!(storage.text_index_flush_seconds, 60);
    assert_eq!(storage.text_index_flush_batch, 500);
    assert_eq!(storage.text_index_buffer_records, 2_000);
    assert_eq!(storage.text_index_buffer_mib, 16);
    assert_eq!(storage.text_index_bulletin_days, 30);
    assert_eq!(storage.text_index_dcs_days, 30);
    assert_eq!(storage.text_index_max_mib, 1_024);
    let set = validator()
        .validate(&json!({ "storage": {
            "textIndexEnabled": false, "textIndexFlushSeconds": 5, "textIndexFlushBatch": 10_000,
            "textIndexBufferRecords": 100, "textIndexBufferMib": 512, "textIndexBulletinDays": 0,
            "textIndexDcsDays": 3_650, "textIndexMaxMib": 1
        } }))
        .unwrap();
    let storage = &set.settings.storage;
    assert!(!storage.text_index_enabled);
    assert_eq!(storage.text_index_flush_seconds, 5);
    assert_eq!(
        storage.text_index_bulletin_days, 0,
        "0 follows the bulletin tiers"
    );
    for (key, value) in [
        ("textIndexFlushSeconds", json!(0)),
        ("textIndexFlushSeconds", json!(4)),
        ("textIndexFlushSeconds", json!(3_601)),
        ("textIndexFlushBatch", json!(0)),
        ("textIndexFlushBatch", json!(10_001)),
        ("textIndexBufferRecords", json!(99)),
        ("textIndexBufferRecords", json!(200_001)),
        ("textIndexBufferMib", json!(0)),
        ("textIndexBufferMib", json!(513)),
        ("textIndexBulletinDays", json!(3_651)),
        ("textIndexDcsDays", json!(0)),
        ("textIndexDcsDays", json!(3_651)),
        ("textIndexMaxMib", json!(0)),
        ("textIndexEnabled", json!("yes")),
        ("textIndexFlushSeconds", json!("often")),
    ] {
        let report = report_of(&json!({ "storage": { key: value.clone() } }));
        assert!(
            report.at(&format!("storage.{key}")).is_some(),
            "{key} {value}"
        );
    }
}

/// Task 377: the DCS platform filter options keep every platform by default, accept a path and
/// refuse wrong types and a path that is too long.
#[test]
fn the_dcs_filter_options_have_defaults_and_limits() {
    let defaults = validator().validate(&json!({})).unwrap();
    assert!(defaults.settings.storage.text_index_dcs_all_platforms);
    assert_eq!(defaults.settings.storage.text_index_dcs_filter_file, "");
    let set = validator()
        .validate(&json!({ "storage": {
            "textIndexDcsAllPlatforms": false, "textIndexDcsFilterFile": "dcs/platforms.txt"
        } }))
        .unwrap();
    assert!(!set.settings.storage.text_index_dcs_all_platforms);
    assert_eq!(
        set.settings.storage.text_index_dcs_filter_file,
        "dcs/platforms.txt"
    );
    for (key, value) in [
        ("textIndexDcsAllPlatforms", json!("no")),
        ("textIndexDcsFilterFile", json!(7)),
        ("textIndexDcsFilterFile", json!("x".repeat(1_025))),
    ] {
        let report = report_of(&json!({ "storage": { key: value.clone() } }));
        assert!(
            report.at(&format!("storage.{key}")).is_some(),
            "{key} {value}"
        );
    }
}

// ---- alerts (task 311) ------------------------------------------------------------------

/// A valid rule on `source`: its first condition and, when it takes one, its largest threshold.
fn alert_rule(source: AlertSource) -> Value {
    let spec = source.spec();
    let condition = spec.conditions[0];
    let mut rule = json!({ "source": source.name(), "condition": condition.name() });
    if condition.has_threshold() {
        rule["threshold"] = json!(spec.maximum);
    }
    rule
}

fn alert_report(rule: &Value) -> ValidationReport {
    report_of(&json!({ "alerts": { "rules": { "r": rule } } }))
}

#[test]
fn every_alert_source_accepts_its_conditions_and_thresholds_and_refuses_the_others() {
    for source in AlertSource::ALL {
        let name = source.name();
        let spec = source.spec();
        let good = alert_rule(source);
        let document = json!({ "alerts": { "rules": { "r": good } } });
        let set = validator().validate(&document).unwrap();
        let rule = &set.settings.alerts.rules["r"];
        assert_eq!(rule.source, source);
        assert_eq!(rule.threshold.is_some(), spec.unit.is_some(), "{name}");
        assert!(!rule.enabled, "{name}");
        assert_eq!(rule.for_seconds, 0, "{name}");

        for condition in AlertCondition::ALL {
            if !spec.conditions.contains(&condition) {
                let mut bad = good.clone();
                bad["condition"] = json!(condition.name());
                let report = alert_report(&bad);
                assert_eq!(
                    code_at(&report, "alerts.rules.r.condition"),
                    issue_code::NOT_ALLOWED_VALUE,
                    "{name} {}",
                    condition.name()
                );
            }
        }
        let threshold = "alerts.rules.r.threshold";
        let mut bad = good.clone();
        if spec.unit.is_some() {
            for value in [spec.minimum - 1.0, spec.maximum * 2.0] {
                bad["threshold"] = json!(value);
                assert_eq!(
                    code_at(&alert_report(&bad), threshold),
                    issue_code::OUT_OF_RANGE,
                    "{name}"
                );
            }
            bad["threshold"] = json!("high");
            assert_eq!(
                code_at(&alert_report(&bad), threshold),
                issue_code::INVALID_TYPE,
                "{name}"
            );
            bad["threshold"] = Value::Null;
            assert_eq!(
                code_at(&alert_report(&bad), threshold),
                issue_code::REQUIRED,
                "{name}"
            );
        } else {
            bad["threshold"] = json!(1);
            assert_eq!(
                code_at(&alert_report(&bad), threshold),
                issue_code::NOT_ALLOWED_VALUE,
                "{name}"
            );
        }
        let mut lasting = good.clone();
        lasting["forSeconds"] = json!(1);
        let report = alert_report(&lasting);
        if spec.conditions[0].has_duration() {
            assert!(!report.has_errors(), "{name}");
        } else {
            assert_eq!(
                code_at(&report, "alerts.rules.r.forSeconds"),
                issue_code::OUT_OF_RANGE,
                "{name}"
            );
        }
    }
}

#[test]
fn an_alert_rule_is_refused_with_the_place_and_the_reason() {
    let good = json!({ "source": "system.cpu", "condition": "above", "threshold": 90 });
    assert!(!alert_report(&good).has_errors());
    for (key, value, code) in [
        (
            "source",
            json!("weather.rain"),
            issue_code::NOT_ALLOWED_VALUE,
        ),
        ("source", json!(1), issue_code::INVALID_TYPE),
        (
            "condition",
            json!("sometimes"),
            issue_code::NOT_ALLOWED_VALUE,
        ),
        ("forSeconds", json!(86_401), issue_code::OUT_OF_RANGE),
        ("forSeconds", json!(-1), issue_code::OUT_OF_RANGE),
        ("forSeconds", json!(1.5), issue_code::INVALID_TYPE),
        ("severity", json!("fatal"), issue_code::NOT_ALLOWED_VALUE),
        ("enabled", json!("yes"), issue_code::INVALID_TYPE),
        ("action", json!("restart"), issue_code::UNKNOWN_KEY),
    ] {
        let mut bad = good.clone();
        bad[key] = value;
        assert_eq!(
            code_at(&alert_report(&bad), &format!("alerts.rules.r.{key}")),
            code,
            "{key}"
        );
    }
    let empty = alert_report(&json!({}));
    assert_eq!(
        code_at(&empty, "alerts.rules.r.source"),
        issue_code::REQUIRED
    );
    assert_eq!(
        code_at(&empty, "alerts.rules.r.condition"),
        issue_code::REQUIRED
    );
    let named = report_of(&json!({ "alerts": { "rules": { "Not valid": good } } }));
    assert_eq!(
        code_at(&named, "alerts.rules.Not valid"),
        issue_code::INVALID_FORMAT
    );
    let many: serde_json::Map<String, Value> =
        (0..65).map(|i| (format!("r{i}"), good.clone())).collect();
    let many = report_of(&json!({ "alerts": { "rules": many } }));
    assert_eq!(code_at(&many, "alerts.rules"), issue_code::TOO_MANY_ITEMS);
}

#[test]
fn an_enabled_alert_rule_has_a_warning_only_while_nothing_reads_its_source() {
    for source in AlertSource::ALL {
        let mut rule = alert_rule(source);
        rule["enabled"] = json!(true);
        let valid = validator()
            .validate(&json!({ "alerts": { "rules": { "r": rule } } }))
            .unwrap();
        assert!(valid.settings.alerts.rules["r"].enabled);
        let warnings: Vec<_> = valid
            .warnings
            .iter()
            .map(|w| (w.path.as_str(), w.code))
            .collect();
        let expected: &[(&str, &str)] = if source.is_connected() {
            &[]
        } else {
            &[("alerts.rules.r.enabled", issue_code::NOT_IMPLEMENTED)]
        };
        assert_eq!(warnings, expected, "{}", source.name());
    }
}

#[test]
fn the_alert_noise_settings_have_limits_and_quiet_periods_are_checked() {
    let noise = |value: Value| report_of(&json!({ "alerts": { "noise": value } }));
    let set = validator()
        .validate(&json!({ "alerts": { "noise": {
            "repeatIntervalMinutes": 0,
            "quietPeriods": [
                { "from": "22:00", "to": "07:00" },
                { "from": "12:00", "to": "13:00", "days": ["sat", "sun"] }
            ]
        } } }))
        .unwrap();
    let read = &set.settings.alerts.noise;
    assert_eq!(
        (read.repeat_interval_minutes, read.grouping_seconds),
        (0, 30)
    );
    assert_eq!(read.quiet_periods[0].days.len(), 7);
    assert_eq!(read.quiet_periods[1].days, ["sat", "sun"]);
    assert_eq!(read.quiet_minimum_severity, AlertSeverity::Critical);

    let period = |value: Value| json!({ "quietPeriods": [value] });
    let at = "alerts.noise.quietPeriods[0]";
    for (value, path, code) in [
        (
            json!({ "repeatIntervalMinutes": 10_081 }),
            "alerts.noise.repeatIntervalMinutes".to_owned(),
            issue_code::OUT_OF_RANGE,
        ),
        (
            json!({ "groupingSeconds": 3_601 }),
            "alerts.noise.groupingSeconds".to_owned(),
            issue_code::OUT_OF_RANGE,
        ),
        (
            json!({ "quietMinimumSeverity": "all" }),
            "alerts.noise.quietMinimumSeverity".to_owned(),
            issue_code::NOT_ALLOWED_VALUE,
        ),
        (
            json!({ "mute": true }),
            "alerts.noise.mute".to_owned(),
            issue_code::UNKNOWN_KEY,
        ),
        (
            json!({ "quietPeriods": vec![json!({}); 9] }),
            "alerts.noise.quietPeriods".to_owned(),
            issue_code::TOO_MANY_ITEMS,
        ),
        (
            period(json!({ "to": "07:00" })),
            format!("{at}.from"),
            issue_code::REQUIRED,
        ),
        (
            period(json!({ "from": "24:00", "to": "07:00" })),
            format!("{at}.from"),
            issue_code::INVALID_FORMAT,
        ),
        (
            period(json!({ "from": "07:00", "to": "07:00" })),
            format!("{at}.to"),
            issue_code::NOT_ALLOWED_VALUE,
        ),
        (
            period(json!({ "from": "07:00", "to": "08:00", "days": [] })),
            format!("{at}.days"),
            issue_code::REQUIRED,
        ),
        (
            period(json!({ "from": "07:00", "to": "08:00", "days": ["mon", "mon"] })),
            format!("{at}.days[1]"),
            issue_code::DUPLICATE_ENTRY,
        ),
        (
            period(json!({ "from": "07:00", "to": "08:00", "days": ["monday"] })),
            format!("{at}.days[0]"),
            issue_code::NOT_ALLOWED_VALUE,
        ),
    ] {
        assert_eq!(code_at(&noise(value), &path), code, "{path}");
    }
}

/// Task 318: a delivery channel is off by default, needs an address to be on, and takes no
/// credentials in the address and no unknown key (a secret written in the file is refused).
#[test]
fn the_alert_channels_are_checked() {
    let channels = |value: Value| json!({ "alerts": { "channels": { "webhook": value } } });
    let set = validator()
        .validate(&channels(json!({
            "enabled": true, "url": "http://192.168.1.5:8123/hook", "allowPrivate": true,
            "minimumSeverity": "information", "headerName": "X-Secret"
        })))
        .unwrap();
    let webhook = &set.settings.alerts.channels.webhook;
    assert!(webhook.enabled && webhook.allow_private);
    assert_eq!(webhook.minimum_severity, AlertSeverity::Information);
    assert_eq!(webhook.header_name, "X-Secret");

    for (value, key, code) in [
        (json!({ "enabled": true }), "url", issue_code::REQUIRED),
        (
            json!({ "enabled": "yes" }),
            "enabled",
            issue_code::INVALID_TYPE,
        ),
        (json!({ "url": 5 }), "url", issue_code::INVALID_TYPE),
        (
            json!({ "url": "https://user:word@host/" }),
            "url",
            issue_code::INVALID_FORMAT,
        ),
        (
            json!({ "url": "file:///etc/passwd" }),
            "url",
            issue_code::INVALID_FORMAT,
        ),
        (
            json!({ "url": format!("https://a/{}", "x".repeat(2_048)) }),
            "url",
            issue_code::TOO_LONG,
        ),
        (
            json!({ "allowPrivate": 1 }),
            "allowPrivate",
            issue_code::INVALID_TYPE,
        ),
        (
            json!({ "minimumSeverity": "all" }),
            "minimumSeverity",
            issue_code::NOT_ALLOWED_VALUE,
        ),
        (
            json!({ "headerName": "Host" }),
            "headerName",
            issue_code::INVALID_FORMAT,
        ),
        (json!({ "secret": "x" }), "secret", issue_code::UNKNOWN_KEY),
    ] {
        let path = format!("alerts.channels.webhook.{key}");
        assert_eq!(code_at(&report_of(&channels(value)), &path), code, "{path}");
    }
}

/// Task 320: the Telegram channel is off by default, needs a chat to be on and takes no token in
/// the document (the token is in the credential store).
#[test]
fn the_telegram_channel_is_checked() {
    let channels = |value: Value| json!({ "alerts": { "channels": { "telegram": value } } });
    let set = validator()
        .validate(&channels(json!({
            "enabled": true, "chatId": "-1001234567890", "minimumSeverity": "warning"
        })))
        .unwrap();
    let telegram = &set.settings.alerts.channels.telegram;
    assert!(telegram.enabled);
    assert_eq!(telegram.chat_id.as_deref(), Some("-1001234567890"));
    assert!(!set.settings.alerts.channels.webhook.enabled);
    assert!(
        validator()
            .validate(&channels(json!({ "chatId": "@weather_group" })))
            .is_ok()
    );

    for (value, key, code) in [
        (json!({ "enabled": true }), "chatId", issue_code::REQUIRED),
        (json!({ "chatId": 5 }), "chatId", issue_code::INVALID_TYPE),
        (
            json!({ "chatId": "abc" }),
            "chatId",
            issue_code::INVALID_FORMAT,
        ),
        (
            json!({ "chatId": "@a b" }),
            "chatId",
            issue_code::INVALID_FORMAT,
        ),
        (
            json!({ "chatId": "1".repeat(65) }),
            "chatId",
            issue_code::TOO_LONG,
        ),
        (
            json!({ "minimumSeverity": "all" }),
            "minimumSeverity",
            issue_code::NOT_ALLOWED_VALUE,
        ),
        (
            json!({ "token": "123:abc" }),
            "token",
            issue_code::UNKNOWN_KEY,
        ),
    ] {
        let path = format!("alerts.channels.telegram.{key}");
        assert_eq!(code_at(&report_of(&channels(value)), &path), code, "{path}");
    }
}

/// Task 321: the ntfy channel needs a server and a topic to be on and takes no token in the
/// document (the token is in the credential store).
#[test]
fn the_ntfy_channel_is_checked() {
    let channels = |value: Value| json!({ "alerts": { "channels": { "ntfy": value } } });
    let set = validator()
        .validate(&channels(json!({
            "enabled": true, "url": "https://ntfy.example/base", "topic": "my_topic-1",
            "allowPrivate": false, "minimumSeverity": "critical"
        })))
        .unwrap();
    let ntfy = &set.settings.alerts.channels.ntfy;
    assert!(ntfy.enabled);
    assert_eq!(ntfy.topic.as_deref(), Some("my_topic-1"));
    assert_eq!(ntfy.url.as_deref(), Some("https://ntfy.example/base"));
    assert!(!set.settings.alerts.channels.telegram.enabled);

    for (value, key, code) in [
        (
            json!({ "enabled": true, "topic": "t" }),
            "url",
            issue_code::REQUIRED,
        ),
        (
            json!({ "enabled": true, "url": "https://n.example" }),
            "topic",
            issue_code::REQUIRED,
        ),
        (
            json!({ "url": "ftp://n.example" }),
            "url",
            issue_code::INVALID_FORMAT,
        ),
        (
            json!({ "url": "https://n.example/?auth=1" }),
            "url",
            issue_code::INVALID_FORMAT,
        ),
        (
            json!({ "topic": "a b" }),
            "topic",
            issue_code::INVALID_FORMAT,
        ),
        (
            json!({ "topic": "a/b" }),
            "topic",
            issue_code::INVALID_FORMAT,
        ),
        (
            json!({ "topic": "t".repeat(65) }),
            "topic",
            issue_code::TOO_LONG,
        ),
        (json!({ "topic": 5 }), "topic", issue_code::INVALID_TYPE),
        (
            json!({ "minimumSeverity": "all" }),
            "minimumSeverity",
            issue_code::NOT_ALLOWED_VALUE,
        ),
        (json!({ "token": "tk_x" }), "token", issue_code::UNKNOWN_KEY),
    ] {
        let path = format!("alerts.channels.ntfy.{key}");
        assert_eq!(code_at(&report_of(&channels(value)), &path), code, "{path}");
    }
}

/// Task 319: the e-mail channel needs a server, a sender and a recipient to be on, takes no password
/// in the document, and goes without TLS only to an inside relay without a sign-in.
#[test]
fn the_email_channel_is_checked() {
    let channels = |value: Value| json!({ "alerts": { "channels": { "email": value } } });
    let set = validator()
        .validate(&channels(json!({
            "enabled": true, "host": "mail.example", "port": 587, "security": "starttls",
            "username": "station", "from": "station@mail.example",
            "to": ["a@mail.example", "b@other.example"], "minimumSeverity": "critical"
        })))
        .unwrap();
    let email = &set.settings.alerts.channels.email;
    assert!(email.enabled && !email.allow_private);
    assert_eq!(
        (email.port, email.security),
        (587, swr_config::SmtpSecurity::StartTls)
    );
    assert_eq!(email.to.len(), 2);
    let value = set.settings.to_value().unwrap();
    assert_eq!(value["alerts"]["channels"]["email"]["security"], "starttls");
    assert!(
        validator()
            .validate(&channels(
                json!({ "security": "none", "allowPrivate": true, "host": "10.0.0.5", "port": 25 })
            ))
            .is_ok()
    );

    for (value, key, code) in [
        (
            json!({ "enabled": true, "from": "a@b.example", "to": ["a@b.example"] }),
            "host",
            issue_code::REQUIRED,
        ),
        (
            json!({ "enabled": true, "host": "h.example", "to": ["a@b.example"] }),
            "from",
            issue_code::REQUIRED,
        ),
        (
            json!({ "enabled": true, "host": "h.example", "from": "a@b.example" }),
            "to",
            issue_code::REQUIRED,
        ),
        (
            json!({ "host": "http://h.example" }),
            "host",
            issue_code::INVALID_FORMAT,
        ),
        (json!({ "port": 0 }), "port", issue_code::OUT_OF_RANGE),
        (
            json!({ "security": "ssl" }),
            "security",
            issue_code::NOT_ALLOWED_VALUE,
        ),
        (
            json!({ "security": "none" }),
            "security",
            issue_code::NOT_ALLOWED_VALUE,
        ),
        (
            json!({ "security": "none", "allowPrivate": true, "username": "u" }),
            "username",
            issue_code::INVALID_FORMAT,
        ),
        (
            json!({ "username": "a\r\nb" }),
            "username",
            issue_code::INVALID_FORMAT,
        ),
        (
            json!({ "from": "Station <a@b.example>" }),
            "from",
            issue_code::INVALID_FORMAT,
        ),
        (
            json!({ "to": "a@b.example" }),
            "to",
            issue_code::INVALID_TYPE,
        ),
        (
            json!({ "to": ["a@b.example", "a@b\r\nDATA"] }),
            "to[1]",
            issue_code::INVALID_FORMAT,
        ),
        (
            json!({ "to": vec!["a@b.example"; 11] }),
            "to",
            issue_code::TOO_MANY_ITEMS,
        ),
        (
            json!({ "password": "x" }),
            "password",
            issue_code::UNKNOWN_KEY,
        ),
    ] {
        let path = format!("alerts.channels.email.{key}");
        assert_eq!(code_at(&report_of(&channels(value)), &path), code, "{path}");
    }
}

/// Task 406: `monitoring.metricsHistory` has its defaults, limits and types, and a missing key
/// keeps its default.
#[test]
fn the_metrics_history_options_have_defaults_limits_and_types() {
    let valid = validator()
        .validate(&json!({ "monitoring": { "metricsHistory": {
            "enabled": false, "flushMinutes": 1440, "keepDays": 1
        } } }))
        .unwrap();
    let history = &valid.settings.monitoring.metrics_history;
    assert!(!history.enabled);
    assert_eq!((history.flush_minutes, history.keep_days), (1_440, 1));
    let partial = validator()
        .validate(&json!({ "monitoring": { "metricsHistory": { "flushMinutes": 5 } } }))
        .unwrap();
    let history = &partial.settings.monitoring.metrics_history;
    assert!(history.enabled);
    assert_eq!((history.flush_minutes, history.keep_days), (5, 7));
    for (value, path) in [
        (
            json!({ "flushMinutes": 4 }),
            "monitoring.metricsHistory.flushMinutes",
        ),
        (
            json!({ "flushMinutes": 1441 }),
            "monitoring.metricsHistory.flushMinutes",
        ),
        (
            json!({ "flushMinutes": "10" }),
            "monitoring.metricsHistory.flushMinutes",
        ),
        (
            json!({ "keepDays": 0 }),
            "monitoring.metricsHistory.keepDays",
        ),
        (
            json!({ "keepDays": 8 }),
            "monitoring.metricsHistory.keepDays",
        ),
        (json!({ "enabled": 1 }), "monitoring.metricsHistory.enabled"),
        (
            json!({ "interval": 5 }),
            "monitoring.metricsHistory.interval",
        ),
        (json!({ "series": [] }), "monitoring.metricsHistory.series"),
        (
            json!({ "series": "cpu." }),
            "monitoring.metricsHistory.series",
        ),
        (
            json!({ "series": ["a", "a"] }),
            "monitoring.metricsHistory.series[1]",
        ),
        (
            json!({ "series": ["CPU"] }),
            "monitoring.metricsHistory.series[0]",
        ),
        (
            json!({ "series": ["."] }),
            "monitoring.metricsHistory.series[0]",
        ),
        (
            json!({ "series": ["a".repeat(65)] }),
            "monitoring.metricsHistory.series[0]",
        ),
        (
            json!({ "series": (0..97).map(|n| format!("m{n}")).collect::<Vec<_>>() }),
            "monitoring.metricsHistory.series",
        ),
    ] {
        let report = report_of(&json!({ "monitoring": { "metricsHistory": value } }));
        let _ = code_at(&report, path);
    }
    // Task 425: the choice of the series, absent by default and kept as written.
    assert_eq!(partial.settings.monitoring.metrics_history.series, None);
    let mut names: Vec<String> = (0..95).map(|n| format!("m{n}")).collect();
    names.push("pipeline.".to_owned());
    let chosen = validator()
        .validate(&json!({ "monitoring": { "metricsHistory": { "series": names } } }))
        .unwrap();
    assert_eq!(
        chosen.settings.monitoring.metrics_history.series,
        Some(names)
    );
    let report = report_of(&json!({ "monitoring": { "metricsHistory": [] } }));
    let _ = code_at(&report, "monitoring.metricsHistory");
}
