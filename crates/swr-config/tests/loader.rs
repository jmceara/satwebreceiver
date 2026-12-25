// SPDX-License-Identifier: GPL-3.0-or-later

//! Behavior of the read-only configuration loader.

// Test helpers outside `#[test]` functions may unwrap and panic; sizes here are small.
#![allow(clippy::unwrap_used, clippy::panic, clippy::cast_possible_truncation)]

use std::fs;
use std::path::{Path, PathBuf};

use swr_config::{
    CommandLine, ConfigError, DEFAULT_PORT, Environment, HttpsMode, LoadInput, Loaded, LogLevel,
    Origin, Severity, env_names, load, locate, read_file,
};

const FILE: &str = "/cfg/satwebreceiver.json";

fn env(pairs: &[(&str, &str)]) -> Environment {
    Environment::from_pairs(
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
    )
}

fn run(file: Option<&str>, cli: &CommandLine, env: &Environment) -> Result<Loaded, ConfigError> {
    load(&LoadInput {
        file,
        path: Path::new(FILE),
        cli,
        env,
    })
}

fn from_file(text: &str) -> Result<Loaded, ConfigError> {
    run(Some(text), &CommandLine::default(), &Environment::default())
}

#[test]
fn missing_file_uses_defaults_and_says_so() {
    let loaded = run(None, &CommandLine::default(), &Environment::default()).unwrap();
    assert_eq!(
        loaded.settings.network.listen_address.to_string(),
        "0.0.0.0"
    );
    assert_eq!(loaded.settings.network.port, DEFAULT_PORT);
    assert_eq!(loaded.settings.general.log_level, LogLevel::Information);
    assert!(loaded.origins.iter().all(|(_, o)| *o == Origin::Default));
    assert!(
        loaded
            .notes
            .iter()
            .any(|n| n.message.contains("using defaults"))
    );
}

#[test]
fn only_general_only_network_both_and_other_sections() {
    let general = from_file(r#"{"general": {"logLevel": "debug"}}"#).unwrap();
    assert_eq!(general.settings.general.log_level, LogLevel::Debug);
    assert_eq!(general.settings.network.port, DEFAULT_PORT);
    assert_eq!(general.origin("general.logLevel"), Some(Origin::File));
    assert_eq!(general.origin("network.port"), Some(Origin::Default));

    let network = from_file(r#"{"network": {"listenAddress": "::1", "port": 9000}}"#).unwrap();
    assert_eq!(network.settings.network.listen_address.to_string(), "::1");
    assert_eq!(network.settings.network.port, 9000);

    let all = from_file(
        r#"{"schemaVersion": 1,
            "general": {"dataDir": "/var/swr", "logLevel": "warning"},
            "network": {"port": 1},
            "interface": {}, "security": {}, "sdr": {}, "satellites": {}, "antenna": {},
            "pipelines": {}, "processing": {}, "storage": {}, "images": {}, "monitoring": {},
            "plugins": {}}"#,
    )
    .unwrap();
    assert_eq!(all.settings.general.data_dir, PathBuf::from("/var/swr"));
    assert_eq!(all.settings.network.port, 1);
    assert!(
        all.notes.iter().all(|n| n.severity != Severity::Warning),
        "{:?}",
        all.notes
    );
}

#[test]
fn precedence_is_command_line_environment_file_default() {
    let file = r#"{"general": {"dataDir": "from-file"}, "network": {"port": 1111}}"#;
    let no_cli = CommandLine::default();

    let loaded = run(Some(file), &no_cli, &Environment::default()).unwrap();
    assert_eq!(loaded.origin("network.port"), Some(Origin::File));
    assert_eq!(loaded.settings.network.port, 1111);

    let with_env = env(&[(env_names::PORT, "2222"), (env_names::DATA_DIR, "from-env")]);
    let loaded = run(Some(file), &no_cli, &with_env).unwrap();
    assert_eq!(loaded.settings.network.port, 2222);
    assert_eq!(loaded.origin("network.port"), Some(Origin::Environment));
    assert_eq!(loaded.settings.general.data_dir, PathBuf::from("from-env"));

    let cli = CommandLine {
        data_dir: Some(PathBuf::from("from-cli")),
        config: None,
    };
    let loaded = run(Some(file), &cli, &with_env).unwrap();
    assert_eq!(loaded.settings.general.data_dir, PathBuf::from("from-cli"));
    assert_eq!(loaded.origin("general.dataDir"), Some(Origin::CommandLine));
}

#[test]
fn relative_data_dir_from_the_file_is_relative_to_the_file() {
    let loaded = from_file(r#"{"general": {"dataDir": "store"}}"#).unwrap();
    assert_eq!(
        loaded.settings.general.data_dir,
        Path::new("/cfg").join("store")
    );
}

#[test]
fn every_setting_has_an_environment_variable() {
    let vars = env(&[
        (env_names::LOG_LEVEL, "TRACE"),
        (env_names::LISTEN_ADDRESS, "0.0.0.0"),
        (env_names::PORT, "65535"),
    ]);
    let loaded = run(None, &CommandLine::default(), &vars).unwrap();
    assert_eq!(loaded.settings.general.log_level, LogLevel::Trace);
    assert_eq!(
        loaded.settings.network.listen_address.to_string(),
        "0.0.0.0"
    );
    assert_eq!(loaded.settings.network.port, 65535);
}

#[test]
fn profile_overrides_come_from_the_file_or_the_environment() {
    use swr_core::Parameter;
    let loaded = from_file(
        r#"{"processing": {"profileOverrides": {"fftMaxSize": 2048, "mergePipelineSegments": true}}}"#,
    )
    .unwrap();
    let overrides = &loaded.settings.processing.profile_overrides;
    assert_eq!(overrides.get(Parameter::FftMaxSize), Some(2048));
    assert_eq!(overrides.get(Parameter::MergePipelineSegments), Some(1));
    assert!(
        loaded
            .origins
            .contains(&("processing.profileOverrides", Origin::File))
    );

    // The environment replaces the whole object of the file.
    let vars = env(&[(
        env_names::PROFILE_OVERRIDES,
        "poolBlockCount=48, mergePipelineSegments=false",
    )]);
    let loaded = run(
        Some(r#"{"processing": {"profileOverrides": {"fftMaxSize": 2048}}}"#),
        &CommandLine::default(),
        &vars,
    )
    .unwrap();
    let overrides = &loaded.settings.processing.profile_overrides;
    assert_eq!(overrides.get(Parameter::PoolBlockCount), Some(48));
    assert_eq!(overrides.get(Parameter::MergePipelineSegments), Some(0));
    assert_eq!(overrides.get(Parameter::FftMaxSize), None);
    assert!(
        loaded
            .origins
            .contains(&("processing.profileOverrides", Origin::Environment))
    );

    let loaded = run(
        None,
        &CommandLine::default(),
        &env(&[(env_names::PROFILE_OVERRIDES, "")]),
    )
    .unwrap();
    assert!(loaded.settings.processing.profile_overrides.is_empty());
}

#[test]
fn invalid_profile_overrides_in_the_environment_are_refused() {
    for bad in [
        "fftMaxSize",
        "fftSize=4096",
        "fftMaxSize=3000",
        "fftMaxSize=128",
        "poolBlockCount=-1",
        "mergePipelineSegments=1",
        "fftMaxSize=2048,fftMaxSize=4096",
        "fftMaxSize=2048,",
    ] {
        let (key, source) = invalid_key(run(
            None,
            &CommandLine::default(),
            &env(&[(env_names::PROFILE_OVERRIDES, bad)]),
        ));
        assert_eq!(key, "processing.profileOverrides", "{bad}");
        assert!(source.contains(env_names::PROFILE_OVERRIDES), "{bad}");
    }
}

/// The key and the source of a rejected value: environment and command-line values are reported
/// one at a time, values of the file by the validation of the document (path of the first error).
fn invalid_key(result: Result<Loaded, ConfigError>) -> (String, String) {
    match result {
        Err(ConfigError::InvalidValue {
            key, source_name, ..
        }) => (key.to_owned(), source_name),
        Err(ConfigError::Validation(report)) => {
            let first = report.errors().next().unwrap();
            (first.path.clone(), "configuration file".to_owned())
        }
        other => panic!("expected an invalid value, got {other:?}"),
    }
}

#[test]
fn invalid_values_name_the_key_and_the_accepted_values() {
    for bad in ["0", "65536", "-1", "abc", ""] {
        let (key, _) = invalid_key(run(
            None,
            &CommandLine::default(),
            &env(&[(env_names::PORT, bad)]),
        ));
        assert_eq!(key, "network.port", "{bad}");
    }
    let (key, source) = invalid_key(from_file(r#"{"network": {"listenAddress": "localhost"}}"#));
    assert_eq!(
        (key.as_str(), source.as_str()),
        ("network.listenAddress", "configuration file")
    );
    let (key, _) = invalid_key(from_file(r#"{"general": {"logLevel": "loud"}}"#));
    assert_eq!(key, "general.logLevel");
    let (key, _) = invalid_key(from_file(r#"{"network": {"port": "8787"}}"#));
    assert_eq!(key, "network.port");
    let (key, _) = invalid_key(from_file(r#"{"general": {"dataDir": ""}}"#));
    assert_eq!(key, "general.dataDir");
    let (_, source) = invalid_key(run(
        None,
        &CommandLine::default(),
        &env(&[(env_names::LOG_LEVEL, "x")]),
    ));
    assert!(source.contains(env_names::LOG_LEVEL));
    let message = invalid_key_message(r#"{"network": {"port": 70000}}"#);
    assert!(message.contains("network.port") && message.contains("65535"));
}

fn invalid_key_message(text: &str) -> String {
    from_file(text).unwrap_err().to_string()
}

#[test]
fn malformed_input_is_rejected_with_a_position() {
    for text in [
        "",
        "   ",
        "{",
        "[1,2]",
        "42",
        "null",
        "{\"general\": 5}",
        "{\"network\": []}",
    ] {
        let error = from_file(text).unwrap_err();
        assert!(
            matches!(error, ConfigError::Malformed { .. }),
            "{text}: {error}"
        );
        assert!(error.to_string().contains("satwebreceiver.json"));
    }
    let error = from_file("{\n  \"general\": ,\n}").unwrap_err();
    assert!(error.to_string().contains("line 2"), "{error}");
}

#[test]
fn newer_schema_version_is_refused_and_bad_version_is_malformed() {
    let error = from_file(r#"{"schemaVersion": 3}"#).unwrap_err();
    assert!(matches!(
        error,
        ConfigError::UnsupportedVersion {
            found: 3,
            supported: 2,
            ..
        }
    ));
    assert!(matches!(
        from_file(r#"{"schemaVersion": "1"}"#),
        Err(ConfigError::Malformed { .. })
    ));
    assert!(matches!(
        from_file(r#"{"schemaVersion": 0}"#),
        Err(ConfigError::Malformed { .. })
    ));
}

#[test]
fn unknown_file_keys_are_errors_and_unknown_variables_are_warnings() {
    let error =
        from_file(r#"{"general": {"colour": "blue"}, "network": {"port": 8000}}"#).unwrap_err();
    assert_eq!(error.code(), "config.validation_failed");
    let report = error.report().unwrap();
    assert_eq!(
        report.at("general.colour").unwrap().code,
        "config.unknown_key"
    );

    let vars = env(&[("SATWEBRECEIVER_NOT_A_SETTING", "1")]);
    let loaded = run(
        Some(r#"{"network": {"port": 8000}}"#),
        &CommandLine::default(),
        &vars,
    )
    .unwrap();
    let warnings: Vec<_> = loaded
        .notes
        .iter()
        .filter(|n| n.severity == Severity::Warning)
        .map(|n| n.message.as_str())
        .collect();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("SATWEBRECEIVER_NOT_A_SETTING"));
}

#[test]
fn byte_order_mark_is_accepted() {
    let loaded = from_file("\u{feff}{\"network\": {\"port\": 5}}").unwrap();
    assert_eq!(loaded.settings.network.port, 5);
}

#[test]
fn locations_follow_the_documented_order() {
    let none = locate(&CommandLine::default(), &Environment::default());
    assert_eq!(none.data_dir, PathBuf::from("data"));
    assert_eq!(none.config, Path::new("data").join("satwebreceiver.json"));

    let from_env = locate(
        &CommandLine::default(),
        &env(&[(env_names::DATA_DIR, "d"), (env_names::CONFIG, "c.json")]),
    );
    assert_eq!(
        (from_env.data_dir, from_env.config),
        (PathBuf::from("d"), PathBuf::from("c.json"))
    );

    let cli = CommandLine {
        data_dir: Some(PathBuf::from("x")),
        config: None,
    };
    let from_cli = locate(&cli, &env(&[(env_names::DATA_DIR, "d")]));
    assert_eq!(from_cli.config, Path::new("x").join("satwebreceiver.json"));
}

#[test]
fn reading_never_modifies_the_file_and_limits_its_size() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("satwebreceiver.json");
    let content = br#"{"network": {"port": 4000}}"#;
    fs::write(&path, content).unwrap();
    let before = fs::metadata(&path).unwrap().modified().unwrap();
    let text = read_file(&path).unwrap().unwrap();
    from_file(&text).unwrap();
    assert_eq!(fs::read(&path).unwrap(), content);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);

    assert_eq!(read_file(&dir.path().join("missing.json")).unwrap(), None);

    let big = dir.path().join("big.json");
    fs::write(&big, vec![b' '; (swr_config::MAX_FILE_BYTES + 1) as usize]).unwrap();
    assert!(matches!(read_file(&big), Err(ConfigError::TooLarge { .. })));

    let binary = dir.path().join("bin.json");
    fs::write(&binary, [0xff, 0xfe, 0x00]).unwrap();
    assert!(matches!(
        read_file(&binary),
        Err(ConfigError::Malformed { .. })
    ));

    assert!(matches!(
        read_file(dir.path()),
        Err(ConfigError::Read { .. })
    ));
}

/// Deterministic pseudo-random inputs: the loader must never panic and must stay fast.
#[test]
fn arbitrary_input_never_panics() {
    let seed_doc = r#"{"schemaVersion":1,"general":{"dataDir":"d","logLevel":"debug"},"network":{"listenAddress":"::1","port":80}}"#;
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let started = std::time::Instant::now();
    for _ in 0..5000 {
        let mut bytes = seed_doc.as_bytes().to_vec();
        for _ in 0..(next() % 6) {
            let at = (next() as usize) % bytes.len();
            match next() % 3 {
                0 => bytes[at] = (next() % 256) as u8,
                1 => {
                    bytes.remove(at);
                }
                _ => bytes.insert(at, (next() % 128) as u8),
            }
        }
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let _ = from_file(&text);
        let random: String = (0..(next() % 64))
            .map(|_| char::from((next() % 128) as u8))
            .collect();
        let _ = from_file(&random);
        let _ = run(
            None,
            &CommandLine::default(),
            &env(&[
                (env_names::PORT, &random),
                (env_names::LISTEN_ADDRESS, &random),
            ]),
        );
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(20));
}

#[test]
fn accepted_hosts_default_to_none() {
    let loaded = run(None, &CommandLine::default(), &Environment::default()).unwrap();
    let network = &loaded.settings.network;
    assert!(network.listen_address.is_unspecified());
    assert_eq!(network.allowed_hosts.len(), 0);
}

#[test]
fn accepted_hosts_come_from_the_file() {
    let loaded =
        from_file(r#"{"schemaVersion": 2, "network": {"allowedHosts": ["Receiver.Local", "pi"]}}"#)
            .unwrap();
    assert_eq!(
        loaded.settings.network.allowed_hosts,
        ["receiver.local", "pi"]
    );
    assert_eq!(loaded.origin("network.allowedHosts"), Some(Origin::File));
}

#[test]
fn accepted_hosts_have_an_environment_variable_that_wins_over_the_file() {
    let vars = env(&[(env_names::ALLOWED_HOSTS, "a.example,b.example")]);
    let loaded = run(
        Some(r#"{"network": {"allowedHosts": ["x"]}}"#),
        &CommandLine::default(),
        &vars,
    )
    .unwrap();
    assert_eq!(
        loaded.settings.network.allowed_hosts,
        ["a.example", "b.example"]
    );
    assert_eq!(
        loaded.origin("network.allowedHosts"),
        Some(Origin::Environment)
    );
}

#[test]
fn https_and_trusted_proxies_default_to_off_and_come_only_from_the_file() {
    let loaded = run(None, &CommandLine::default(), &Environment::default()).unwrap();
    let network = &loaded.settings.network;
    assert_eq!(network.https, HttpsMode::Off);
    assert_eq!(network.http_redirect_port, 0);
    assert_eq!(network.phone_https_port, 8791);
    assert!(network.trusted_proxies.is_empty());
    assert_eq!(loaded.origin("network.https"), Some(Origin::Default));
    let loaded = from_file(
        r#"{"network": {"https": "files", "certificateFile": "/etc/swr/cert.pem",
            "privateKeyFile": "/etc/swr/key.pem", "httpRedirectPort": 8080, "phoneHttpsPort": 0,
            "trustedProxies": ["127.0.0.1", "10.0.0.0/24"]}}"#,
    )
    .unwrap();
    let network = &loaded.settings.network;
    assert_eq!(network.https, HttpsMode::Files);
    assert_eq!(network.certificate_file, "/etc/swr/cert.pem");
    assert_eq!(network.private_key_file, "/etc/swr/key.pem");
    assert_eq!(network.http_redirect_port, 8080);
    assert_eq!(network.phone_https_port, 0);
    assert_eq!(network.trusted_proxies, ["127.0.0.1", "10.0.0.0/24"]);
    assert_eq!(loaded.origin("network.trustedProxies"), Some(Origin::File));
}

#[test]
fn an_empty_list_is_a_valid_list() {
    let loaded = from_file(r#"{"network": {"allowedHosts": []}}"#).unwrap();
    assert_eq!(loaded.settings.network.allowed_hosts.len(), 0);
}

#[test]
fn a_version_1_file_with_the_removed_remote_access_options_loads_without_them() {
    // Even values that version 1 refused: the migration drops the keys before any reading.
    for text in [
        r#"{"schemaVersion": 1, "network": {"listenAddress": "0.0.0.0",
            "allowUnauthenticatedRemote": true,
            "allowedClientNetworks": ["192.168.1.0/24"], "port": 9100}}"#,
        r#"{"network": {"allowUnauthenticatedRemote": "yes",
            "allowedClientNetworks": "bogus", "port": 9100}}"#,
    ] {
        let loaded = from_file(text).unwrap();
        assert_eq!(loaded.settings.network.port, 9100, "{text}");
        assert!(
            loaded
                .origin("network.allowUnauthenticatedRemote")
                .is_none()
        );
        assert!(loaded.notes.iter().all(|n| n.severity != Severity::Warning));
    }
}

#[test]
fn variables_of_removed_options_are_ignored_with_a_warning_that_names_the_option() {
    let vars = env(&[
        (
            "SATWEBRECEIVER_NETWORK_ALLOW_UNAUTHENTICATED_REMOTE",
            "true",
        ),
        (
            "SATWEBRECEIVER_NETWORK_ALLOWED_CLIENT_NETWORKS",
            "not a network",
        ),
    ]);
    let loaded = run(None, &CommandLine::default(), &vars).unwrap();
    assert_eq!(loaded.settings, swr_config::Settings::default());
    let warnings: Vec<&str> = loaded
        .notes
        .iter()
        .filter(|n| n.severity == Severity::Warning)
        .map(|n| n.message.as_str())
        .collect();
    assert_eq!(warnings.len(), 2, "{warnings:?}");
    for (name, option) in env_names::REMOVED {
        let warning = warnings
            .iter()
            .find(|w| w.contains(name))
            .unwrap_or_else(|| panic!("no warning for {name}: {warnings:?}"));
        assert!(warning.contains(option), "{warning}");
        assert!(warning.contains("removed"), "{warning}");
        assert!(warning.contains("authentication"), "{warning}");
        assert!(!warning.contains("unknown"), "{warning}");
    }
}

#[test]
fn invalid_host_values_name_the_key_and_the_accepted_values() {
    let cases = [
        (
            r#"{"network": {"allowedHosts": "receiver.local"}}"#,
            "network.allowedHosts",
        ),
        (
            r#"{"network": {"allowedHosts": [1]}}"#,
            "network.allowedHosts",
        ),
        (
            r#"{"network": {"allowedHosts": ["bad host"]}}"#,
            "network.allowedHosts",
        ),
        (
            r#"{"network": {"allowedHosts": ["http://x"]}}"#,
            "network.allowedHosts",
        ),
        (
            r#"{"network": {"allowedHosts": ["-x"]}}"#,
            "network.allowedHosts",
        ),
    ];
    for (text, expected) in cases {
        let (key, _) = invalid_key(from_file(text));
        assert!(key.starts_with(expected), "{text}: {key}");
    }
    let vars = env(&[(env_names::ALLOWED_HOSTS, "a,,b")]);
    let error = run(None, &CommandLine::default(), &vars).unwrap_err();
    assert!(
        error.to_string().contains("network.allowedHosts"),
        "{error}"
    );
}

#[test]
fn lists_are_bounded() {
    let many = vec!["h"; 65].join(",");
    let vars = env(&[(env_names::ALLOWED_HOSTS, many.as_str())]);
    assert!(run(None, &CommandLine::default(), &vars).is_err());
}

#[test]
fn satellite_options_come_from_the_file_and_default_to_empty() {
    let loaded = from_file(
        r#"{"satellites": {"selection": {"default": "sat-1"},
            "frequencyOverrides": {"sat-1/main": 1694100000}}}"#,
    )
    .unwrap();
    assert_eq!(loaded.settings.satellites.selection["default"], "sat-1");
    assert_eq!(
        loaded.settings.satellites.frequency_overrides["sat-1/main"],
        1_694_100_000
    );
    assert_eq!(loaded.origin("satellites.selection"), Some(Origin::File));
    let empty = from_file("{}").unwrap();
    assert!(empty.settings.satellites.selection.is_empty());
    assert!(empty.settings.satellites.frequency_overrides.is_empty());
    assert_eq!(
        empty.origin("satellites.frequencyOverrides"),
        Some(Origin::Default)
    );
}

#[test]
fn an_invalid_satellite_option_in_the_file_is_refused_at_load() {
    let error =
        from_file(r#"{"satellites": {"frequencyOverrides": {"sat-1/main": 5}}}"#).unwrap_err();
    assert!(matches!(error, ConfigError::Validation(_)), "{error:?}");
}

// ---- sdr section (task 037) ----------------------------------------------------------------

#[test]
fn sdr_options_default_and_come_from_the_file_only() {
    let defaults = run(None, &CommandLine::default(), &Environment::default()).unwrap();
    assert_eq!(defaults.settings.sdr.scan_interval_seconds, 3);
    assert!(!defaults.settings.sdr.simulated_devices_enabled);
    assert!(
        defaults
            .origins
            .contains(&("sdr.scanIntervalSeconds", Origin::Default))
    );

    let loaded =
        from_file(r#"{ "sdr": { "scanIntervalSeconds": 10, "simulatedDevicesEnabled": true } }"#)
            .unwrap();
    assert_eq!(loaded.settings.sdr.scan_interval_seconds, 10);
    assert!(loaded.settings.sdr.simulated_devices_enabled);
    assert!(
        loaded
            .origins
            .contains(&("sdr.scanIntervalSeconds", Origin::File))
    );
    assert!(
        loaded
            .origins
            .contains(&("sdr.simulatedDevicesEnabled", Origin::File))
    );
}

#[test]
fn sdr_options_outside_their_limits_are_refused() {
    for text in [
        r#"{ "sdr": { "scanIntervalSeconds": 0 } }"#,
        r#"{ "sdr": { "scanIntervalSeconds": 61 } }"#,
        r#"{ "sdr": { "scanIntervalSeconds": "5" } }"#,
        r#"{ "sdr": { "simulatedDevicesEnabled": "yes" } }"#,
        r#"{ "sdr": { "unknownOption": 1 } }"#,
    ] {
        assert!(
            matches!(from_file(text), Err(ConfigError::Validation(_))),
            "{text}"
        );
    }
    for interval in [1, 60] {
        let text = format!(r#"{{ "sdr": {{ "scanIntervalSeconds": {interval} }} }}"#);
        assert_eq!(
            from_file(&text).unwrap().settings.sdr.scan_interval_seconds,
            interval
        );
    }
}

/// Task 255: what is stored comes from the file only; images only when the file says nothing (an
/// upgraded station stops storing the other kinds), and the old option decides the choices the
/// file does not give.
#[test]
fn keep_only_images_defaults_to_on_and_the_old_option_is_read_as_its_alias() {
    let defaults = run(None, &CommandLine::default(), &Environment::default()).unwrap();
    assert!(defaults.settings.storage.keep_only_images);
    assert!(
        defaults
            .origins
            .contains(&("storage.keepOnlyImages", Origin::Default))
    );
    // A file written before the option: images only.
    let upgraded = from_file(r#"{ "plugins": { "goesHritStoreLritFiles": true } }"#).unwrap();
    assert!(upgraded.settings.storage.keep_only_images);
    assert_eq!(
        upgraded.settings.storage.kept_kinds(),
        swr_config::KeptKinds::IMAGES_ONLY
    );

    let advanced = from_file(
        r#"{ "storage": { "keepOnlyImages": false, "keepEmwinGraphics": false },
             "plugins": { "goesHritStoreLritFiles": false } }"#,
    )
    .unwrap();
    assert!(
        advanced
            .origins
            .contains(&("storage.keepOnlyImages", Origin::File))
    );
    let kinds = advanced.settings.storage.kept_kinds();
    assert!(!kinds.emwin_graphics, "given by the file");
    assert!(kinds.emwin_text && kinds.text_messages, "defaults");
    assert!(
        !kinds.original_image_files && !kinds.dcs_files && !kinds.other_files,
        "from the old option"
    );
    let given = from_file(
        r#"{ "storage": { "keepOnlyImages": false, "keepOriginalImageFiles": true },
             "plugins": { "goesHritStoreLritFiles": false } }"#,
    )
    .unwrap();
    assert!(given.settings.storage.kept_kinds().original_image_files);
    assert!(from_file(r#"{ "storage": { "keepOnlyImages": "no" } }"#).is_err());
}

/// Task 256: discarding the incomplete images is off by default (the documented behaviour is
/// kept), an older file loads with the defaults, and the origins tell where each value came from.
#[test]
fn discarding_incomplete_images_is_off_by_default_and_read_from_the_file() {
    let defaults = run(None, &CommandLine::default(), &Environment::default()).unwrap();
    let images = &defaults.settings.images;
    assert!(!images.discard_incomplete);
    assert_eq!(images.minimum_complete_percent, 100);
    assert_eq!(images.incomplete_floor(), None);
    for key in ["images.discardIncomplete", "images.minimumCompletePercent"] {
        assert!(defaults.origins.contains(&(key, Origin::Default)), "{key}");
    }
    let older = from_file(r#"{ "images": { "thumbnailSize": 128 } }"#).unwrap();
    assert!(!older.settings.images.discard_incomplete);
    assert_eq!(older.settings.images.incomplete_floor(), None);

    let on = from_file(r#"{ "images": { "discardIncomplete": true } }"#).unwrap();
    assert_eq!(on.settings.images.incomplete_floor(), Some(100));
    assert!(
        on.origins
            .contains(&("images.discardIncomplete", Origin::File))
    );
    let partial =
        from_file(r#"{ "images": { "discardIncomplete": true, "minimumCompletePercent": 85 } }"#)
            .unwrap();
    assert_eq!(partial.settings.images.incomplete_floor(), Some(85));
    assert!(
        partial
            .origins
            .contains(&("images.minimumCompletePercent", Origin::File))
    );
    // The percentage is kept while the switch is off, and applies only when it is on.
    let off =
        from_file(r#"{ "images": { "discardIncomplete": false, "minimumCompletePercent": 60 } }"#)
            .unwrap();
    assert_eq!(off.settings.images.minimum_complete_percent, 60);
    assert_eq!(off.settings.images.incomplete_floor(), None);
}

/// Task 168: the `plugins` section.
#[test]
fn the_plugin_option_defaults_to_on_and_comes_from_the_file_only() {
    let defaults = run(None, &CommandLine::default(), &Environment::default()).unwrap();
    assert!(defaults.settings.plugins.goes_hrit_store_lrit_files);
    assert!(
        defaults
            .origins
            .contains(&("plugins.goesHritStoreLritFiles", Origin::Default))
    );
    let loaded = from_file(r#"{ "plugins": { "goesHritStoreLritFiles": false } }"#).unwrap();
    assert!(!loaded.settings.plugins.goes_hrit_store_lrit_files);
    assert!(
        loaded
            .origins
            .contains(&("plugins.goesHritStoreLritFiles", Origin::File))
    );
    // An empty section, as files written before the option have it, takes the default.
    let empty = from_file(r#"{ "plugins": {} }"#).unwrap();
    assert!(empty.settings.plugins.goes_hrit_store_lrit_files);
    for text in [
        r#"{ "plugins": { "goesHritStoreLritFiles": "no" } }"#,
        r#"{ "plugins": { "goesHritStoreLritFiles": 0 } }"#,
        r#"{ "plugins": { "unknownOption": true } }"#,
    ] {
        assert!(from_file(text).is_err(), "{text}");
    }
}

/// Task 233: the `storage` section.
#[test]
fn the_products_directory_defaults_to_products_and_comes_from_the_file_only() {
    let defaults = run(None, &CommandLine::default(), &Environment::default()).unwrap();
    assert_eq!(
        defaults.settings.storage.products_dir,
        std::path::PathBuf::from("products")
    );
    assert!(
        defaults
            .origins
            .contains(&("storage.productsDir", Origin::Default))
    );
    let loaded = from_file(r#"{ "storage": { "productsDir": "received" } }"#).unwrap();
    assert_eq!(
        loaded.settings.storage.products_dir,
        std::path::PathBuf::from("received")
    );
    assert!(
        loaded
            .origins
            .contains(&("storage.productsDir", Origin::File))
    );
    // Task 087: the minimum free space, default 512 MiB, from the file when present.
    assert_eq!(defaults.settings.storage.min_free_mib, 512);
    assert!(
        defaults
            .origins
            .contains(&("storage.minFreeMib", Origin::Default))
    );
    let limited = from_file(r#"{ "storage": { "minFreeMib": 2048 } }"#).unwrap();
    assert_eq!(limited.settings.storage.min_free_mib, 2048);
    assert!(
        limited
            .origins
            .contains(&("storage.minFreeMib", Origin::File))
    );
    assert!(from_file(r#"{ "storage": { "minFreeMib": -1 } }"#).is_err());
    // Task 171: no retention policy unless the file has one (nothing is ever deleted).
    // Task 431: without the key only the short retention of the four USRG composites applies.
    let policies = &defaults.settings.storage.retention_policies;
    assert_eq!(policies.len(), 4);
    assert!(policies.values().all(|p| p.enabled && p.rule.is_some()));
    assert!(
        policies.values().all(|p| p.criterion
            == swr_config::RetentionCriterion::days(swr_config::COMPOSITE_RETENTION_DAYS))
    );
    // A key, even an empty one, replaces them: the administrator can remove the policy.
    assert!(
        from_file(r#"{ "storage": { "retentionPolicies": {} } }"#)
            .unwrap()
            .settings
            .storage
            .retention_policies
            .is_empty()
    );
    assert!(
        defaults
            .origins
            .contains(&("storage.retentionPolicies", Origin::Default))
    );
    let retained = from_file(
        r#"{ "storage": { "retentionIntervalMinutes": 30, "retentionPolicies": {
            "old": { "name": "Old", "area": "products", "maxAgeDays": 7 } } } }"#,
    )
    .unwrap();
    assert_eq!(retained.settings.storage.retention_interval_minutes, 30);
    assert!(!retained.settings.storage.retention_policies["old"].enabled);
    assert!(
        retained
            .origins
            .contains(&("storage.retentionPolicies", Origin::File))
    );
    assert!(
        from_file(r#"{ "storage": { "retentionPolicies": { "a": { "name": "A", "area": "all", "maxFiles": 0 } } } }"#)
            .is_err()
    );
    // An empty section, as files written before the option have it, takes the default.
    let empty = from_file(r#"{ "storage": {} }"#).unwrap();
    assert_eq!(
        empty.settings.storage.products_dir,
        std::path::PathBuf::from("products")
    );
    for text in [
        r#"{ "storage": { "productsDir": 1 } }"#,
        r#"{ "storage": { "productsDir": "../x" } }"#,
        r#"{ "storage": { "unknownOption": true } }"#,
    ] {
        assert!(from_file(text).is_err(), "{text}");
    }
}

/// Task 219: the rendition options are read from the `images` section of the file, each with its
/// default when the file does not name it.
#[test]
fn the_rendition_options_come_from_the_file_or_their_defaults() {
    let defaults = from_file(r#"{ "images": {} }"#).unwrap();
    let images = &defaults.settings.images;
    assert_eq!(
        (
            images.preview_max_side,
            images.tile_size,
            images.jpeg_quality,
            images.tiles_keep_days
        ),
        (2048, 512, 85, 7)
    );
    assert_eq!(images.animation_max_frames, 96);
    for key in [
        "images.previewMaxSide",
        "images.tileSize",
        "images.jpegQuality",
        "images.tilesKeepDays",
        "images.animationMaxFrames",
    ] {
        assert!(defaults.origins.contains(&(key, Origin::Default)), "{key}");
    }
    let loaded = from_file(
        r#"{ "images": { "previewMaxSide": 1024, "tileSize": 256, "jpegQuality": 70, "tilesKeepDays": 30, "animationMaxFrames": 150 } }"#,
    )
    .unwrap();
    let images = &loaded.settings.images;
    assert_eq!(
        (
            images.preview_max_side,
            images.tile_size,
            images.jpeg_quality,
            images.tiles_keep_days
        ),
        (1024, 256, 70, 30)
    );
    assert_eq!(images.animation_max_frames, 150);
    assert_eq!(images.thumbnail_size, 256);
    for key in [
        "images.previewMaxSide",
        "images.tileSize",
        "images.jpegQuality",
        "images.tilesKeepDays",
        "images.animationMaxFrames",
    ] {
        assert!(loaded.origins.contains(&(key, Origin::File)), "{key}");
    }
    for text in [
        r#"{ "images": { "previewMaxSide": 100 } }"#,
        r#"{ "images": { "tileSize": 384 } }"#,
        r#"{ "images": { "jpegQuality": 100 } }"#,
        r#"{ "images": { "tilesKeepDays": 0 } }"#,
        r#"{ "images": { "animationMaxFrames": 9 } }"#,
    ] {
        assert!(from_file(text).is_err(), "{text}");
    }
}

/// Task 226: `monitoring.qualityHistory` comes from the file only, with its defaults.
#[test]
fn the_quality_history_options_come_from_the_file_or_their_defaults() {
    let defaults = from_file(r#"{ "monitoring": {} }"#).unwrap();
    let history = &defaults.settings.monitoring.quality_history;
    assert!(history.enabled);
    assert_eq!(history.prefixes, ["pipeline.", "reception."]);
    assert_eq!(history.keep_days, 30);
    assert_eq!(
        defaults.origin("monitoring.qualityHistory"),
        Some(Origin::Default)
    );
    let loaded = from_file(
        r#"{ "monitoring": { "qualityHistory": { "enabled": false, "prefixes": ["cpu."], "keepDays": 90 } } }"#,
    )
    .unwrap();
    let history = &loaded.settings.monitoring.quality_history;
    assert!(!history.enabled);
    assert_eq!(history.prefixes, ["cpu."]);
    assert_eq!(history.keep_days, 90);
    assert_eq!(
        loaded.origin("monitoring.qualityHistory"),
        Some(Origin::File)
    );
    // An invalid value in the file is refused at load, naming the key.
    for bad in [
        r#"{ "monitoring": { "qualityHistory": { "keepDays": 0 } } }"#,
        r#"{ "monitoring": { "qualityHistory": { "prefixes": [] } } }"#,
        r#"{ "monitoring": { "qualityHistory": { "enabled": "yes" } } }"#,
        r#"{ "monitoring": { "history": {} } }"#,
    ] {
        assert!(from_file(bad).is_err(), "{bad}");
    }
}

/// Task 222: the export options come from the file or their defaults.
#[test]
fn the_animation_export_options_come_from_the_file_or_their_defaults() {
    let defaults = from_file(r#"{ "images": {} }"#).unwrap();
    assert_eq!(defaults.settings.images.animation_ffmpeg_path, "");
    assert_eq!(defaults.settings.images.animation_max_export_mib, 200);
    for key in ["images.animationFfmpegPath", "images.animationMaxExportMib"] {
        assert!(defaults.origins.contains(&(key, Origin::Default)), "{key}");
    }
    let loaded = from_file(
        r#"{ "images": { "animationFfmpegPath": "/usr/bin/ffmpeg", "animationMaxExportMib": 64 } }"#,
    )
    .unwrap();
    assert_eq!(
        loaded.settings.images.animation_ffmpeg_path,
        "/usr/bin/ffmpeg"
    );
    assert_eq!(loaded.settings.images.animation_max_export_mib, 64);
    for key in ["images.animationFfmpegPath", "images.animationMaxExportMib"] {
        assert!(loaded.origins.contains(&(key, Origin::File)), "{key}");
    }
    assert!(from_file(r#"{ "images": { "animationMaxExportMib": 0 } }"#).is_err());
}

/// Task 274: the public gallery is read from the file, off by default, and an older file without
/// the key loads with it off.
#[test]
fn the_public_gallery_comes_from_the_file_and_is_off_by_default() {
    let defaults = run(None, &CommandLine::default(), &Environment::default()).unwrap();
    assert!(!defaults.settings.images.public_gallery.enabled);
    assert!(
        defaults
            .origins
            .contains(&("images.publicGallery", Origin::Default))
    );
    let older = from_file(r#"{ "images": { "thumbnailSize": 128 } }"#).unwrap();
    assert!(!older.settings.images.public_gallery.enabled);
    let on = from_file(
        r#"{ "images": { "publicGallery": { "enabled": true, "title": "Sky",
            "products": ["rule:false-colour-fc"], "maxAgeDays": 3 } } }"#,
    )
    .unwrap();
    let gallery = &on.settings.images.public_gallery;
    assert!(gallery.enabled);
    assert_eq!(gallery.title, "Sky");
    assert_eq!(gallery.products, ["rule:false-colour-fc"]);
    assert_eq!(gallery.max_age_days, 3);
    assert!(!gallery.show_station_location);
    assert!(on.origins.contains(&("images.publicGallery", Origin::File)));
}

/// Task 394: the watermark is read from the file, off by default, and an older file without the key
/// loads with it off.
#[test]
fn the_watermark_comes_from_the_file_and_is_off_by_default() {
    let older = from_file(r#"{ "images": { "thumbnailSize": 128 } }"#).unwrap();
    assert_eq!(
        older.settings.images.watermark,
        swr_config::Watermark::default()
    );
    assert!(
        older
            .origins
            .contains(&("images.watermark", Origin::Default))
    );
    let on = from_file(
        r#"{ "images": { "watermark": { "scope": "publicGallery", "text": { "content": "Sky" } } } }"#,
    )
    .unwrap();
    let watermark = &on.settings.images.watermark;
    assert!(watermark.scope.covers_public_gallery() && !watermark.scope.covers_exports());
    assert_eq!(watermark.text.content, "Sky");
    assert_eq!(watermark.text.font, "sora");
    assert!(on.origins.contains(&("images.watermark", Origin::File)));
}

/// Task 158: the recovery options come from the file only, with their defaults, and a value out
/// of range is refused.
#[test]
fn the_recovery_options_are_read_from_the_file_with_defaults() {
    let defaults = run(None, &CommandLine::default(), &Environment::default()).unwrap();
    assert!(defaults.settings.general.resume_after_unexpected_shutdown);
    assert_eq!(defaults.settings.general.crash_loop_limit, 3);
    assert_eq!(defaults.settings.general.crash_loop_window_minutes, 30);
    assert!(
        defaults
            .origins
            .contains(&("general.crashLoopLimit", Origin::Default))
    );
    let set = from_file(
        r#"{ "general": { "resumeAfterUnexpectedShutdown": false, "crashLoopLimit": 5,
             "crashLoopWindowMinutes": 120 } }"#,
    )
    .unwrap();
    assert!(!set.settings.general.resume_after_unexpected_shutdown);
    assert_eq!(set.settings.general.crash_loop_limit, 5);
    assert_eq!(set.settings.general.crash_loop_window_minutes, 120);
    assert!(
        set.origins
            .contains(&("general.resumeAfterUnexpectedShutdown", Origin::File))
    );
    assert!(from_file(r#"{ "general": { "crashLoopLimit": 0 } }"#).is_err());
    assert!(from_file(r#"{ "general": { "crashLoopWindowMinutes": 1441 } }"#).is_err());
}

/// Task 311: a file of any schema version without `alerts` gets the default rules, all disabled;
/// a file with the section is read as written, and an invalid rule is refused at load.
#[test]
fn the_alerts_section_comes_from_the_file_or_the_disabled_defaults() {
    for text in [
        "{}",
        r#"{ "schemaVersion": 1 }"#,
        r#"{ "schemaVersion": 2, "alerts": {} }"#,
    ] {
        let loaded = from_file(text).unwrap();
        assert_eq!(
            loaded.settings.alerts,
            swr_config::Alerts::default(),
            "{text}"
        );
        assert!(loaded.settings.alerts.rules.values().all(|r| !r.enabled));
        assert_eq!(loaded.origin("alerts.rules"), Some(Origin::Default));
        assert_eq!(loaded.origin("alerts.noise"), Some(Origin::Default));
        assert_eq!(loaded.origin("alerts.channels"), Some(Origin::Default));
        assert!(!loaded.settings.alerts.channels.webhook.enabled);
    }
    let loaded = from_file(
        r#"{ "alerts": { "rules": { "hot": { "source": "system.temperature", "condition": "above",
            "threshold": 75.5, "forSeconds": 60, "severity": "critical", "enabled": true } },
            "noise": { "groupingSeconds": 0 },
            "channels": { "webhook": { "enabled": true, "url": "https://hooks.example.org/a" } } } }"#,
    )
    .unwrap();
    let webhook = &loaded.settings.alerts.channels.webhook;
    assert!(webhook.enabled && !webhook.allow_private);
    assert_eq!(webhook.url.as_deref(), Some("https://hooks.example.org/a"));
    assert_eq!(webhook.header_name, "Authorization");
    assert_eq!(loaded.origin("alerts.channels"), Some(Origin::File));
    let alerts = &loaded.settings.alerts;
    assert_eq!(alerts.rules.len(), 1);
    assert_eq!(
        alerts.rules["hot"].threshold.unwrap().0.to_bits(),
        75.5_f64.to_bits()
    );
    assert_eq!(alerts.noise.grouping_seconds, 0);
    assert_eq!(alerts.noise.repeat_interval_minutes, 60);
    assert_eq!(loaded.origin("alerts.rules"), Some(Origin::File));
    // An explicit empty object is a station without rules.
    let none = from_file(r#"{ "alerts": { "rules": {} } }"#).unwrap();
    assert!(none.settings.alerts.rules.is_empty());
    let refused = from_file(
        r#"{ "alerts": { "rules": { "hot": { "source": "system.heat", "condition": "above" } } } }"#,
    )
    .unwrap_err();
    assert!(
        refused
            .report()
            .unwrap()
            .at("alerts.rules.hot.source")
            .is_some()
    );
}

/// Task 406: `monitoring.metricsHistory` comes from the file only, with its defaults.
#[test]
fn the_metrics_history_options_come_from_the_file_or_their_defaults() {
    let defaults = from_file(r#"{ "monitoring": {} }"#).unwrap();
    let history = &defaults.settings.monitoring.metrics_history;
    assert!(history.enabled);
    assert_eq!((history.flush_minutes, history.keep_days), (10, 7));
    assert_eq!(
        defaults.origin("monitoring.metricsHistory"),
        Some(Origin::Default)
    );
    let loaded = from_file(
        r#"{ "monitoring": { "metricsHistory": { "enabled": false, "flushMinutes": 60, "keepDays": 3 } } }"#,
    )
    .unwrap();
    let history = &loaded.settings.monitoring.metrics_history;
    assert!(!history.enabled);
    assert_eq!((history.flush_minutes, history.keep_days), (60, 3));
    assert_eq!(
        loaded.origin("monitoring.metricsHistory"),
        Some(Origin::File)
    );
    for bad in [
        r#"{ "monitoring": { "metricsHistory": { "flushMinutes": 1 } } }"#,
        r#"{ "monitoring": { "metricsHistory": { "keepDays": 30 } } }"#,
        r#"{ "monitoring": { "metricsHistory": { "enabled": "yes" } } }"#,
    ] {
        assert!(from_file(bad).is_err(), "{bad}");
    }
}
