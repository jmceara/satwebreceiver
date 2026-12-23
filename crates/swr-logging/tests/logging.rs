// SPDX-License-Identifier: GPL-3.0-or-later

//! End-to-end behavior of the logging system through `tracing` events.

use std::fs;
use std::time::Duration;

use swr_core::Sensitive;
use swr_logging::{Category, LogSettings, build, console_line};
use tracing::Level;
use tracing::subscriber::with_default;
use tracing_subscriber::layer::SubscriberExt;

/// How long a shutdown may take to flush: returns as soon as it is done, so this only has to
/// survive a loaded machine.
const TIMEOUT: Duration = Duration::from_secs(60);

fn quiet(directory: Option<std::path::PathBuf>) -> LogSettings {
    LogSettings {
        console: false,
        directory,
        ..LogSettings::default()
    }
}

#[test]
fn each_category_macro_tags_its_category() {
    let (layer, handle) = build(quiet(None)).unwrap();
    with_default(tracing_subscriber::registry().with(layer), || {
        swr_logging::system!(info, "m");
        swr_logging::sdr!(info, "m");
        swr_logging::acquisition!(info, "m");
        swr_logging::processing!(info, "m");
        swr_logging::decoder!(info, "m");
        swr_logging::satellite!(info, "m");
        swr_logging::pipeline!(info, "m");
        swr_logging::storage!(info, "m");
        swr_logging::image!(info, "m");
        swr_logging::network!(info, "m");
        swr_logging::security!(info, "m");
        swr_logging::frontend!(info, "m");
    });
    let categories: Vec<_> = handle
        .buffer()
        .latest(20)
        .iter()
        .map(|e| e.category)
        .collect();
    assert_eq!(categories, Category::ALL);
    assert!(handle.shutdown(TIMEOUT));
}

#[test]
fn event_without_category_is_system_and_fields_are_kept() {
    let (layer, handle) = build(quiet(None)).unwrap();
    with_default(tracing_subscriber::registry().with(layer), || {
        tracing::warn!(device = "airspy", count = 3, "from a library");
    });
    let entries = handle.buffer().latest(5);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].category, Category::System);
    assert_eq!(entries[0].level, Level::WARN);
    assert_eq!(entries[0].message, "from a library");
    assert_eq!(
        entries[0].fields,
        [
            ("device".to_owned(), "airspy".to_owned()),
            ("count".to_owned(), "3".to_owned())
        ]
    );
    handle.shutdown(TIMEOUT);
}

#[test]
fn level_filtering_global_and_per_category() {
    let settings = LogSettings {
        level: Level::WARN,
        category_levels: vec![(Category::Sdr, Level::DEBUG)],
        ..quiet(None)
    };
    let (layer, handle) = build(settings).unwrap();
    with_default(tracing_subscriber::registry().with(layer), || {
        swr_logging::storage!(info, "dropped: below global minimum");
        swr_logging::storage!(warn, "kept storage warning");
        swr_logging::sdr!(debug, "kept sdr debug");
        swr_logging::sdr!(trace, "dropped sdr trace");
        tracing::info!("dropped uncategorized info");
    });
    let messages: Vec<_> = handle
        .buffer()
        .latest(10)
        .iter()
        .map(|e| e.message.clone())
        .collect();
    assert_eq!(messages, ["kept storage warning", "kept sdr debug"]);
    handle.shutdown(TIMEOUT);
}

#[test]
fn sensitive_values_are_redacted_in_buffer_console_and_file() {
    let dir = tempfile::tempdir().unwrap();
    let (layer, handle) = build(quiet(Some(dir.path().join("logs")))).unwrap();
    with_default(tracing_subscriber::registry().with(layer), || {
        let wrapped = Sensitive::new("hunter2".to_owned());
        swr_logging::security!(info, login = %wrapped, "wrapped value");
        swr_logging::security!(info, password = "hunter2", "sensitive field name");
        swr_logging::security!(info, api_token = "hunter2", "sensitive field name");
    });
    assert!(handle.shutdown(TIMEOUT));
    for entry in handle.buffer().latest(10) {
        assert!(!console_line(&entry).contains("hunter2"));
    }
    let file = fs::read_to_string(dir.path().join("logs").join("satwebreceiver.log")).unwrap();
    assert!(!file.contains("hunter2"), "{file}");
    assert!(file.contains("[redacted]"));
    assert_eq!(file.lines().count(), 3);
}

#[test]
fn an_api_token_in_a_path_or_a_message_is_hidden_whatever_the_field() {
    let dir = tempfile::tempdir().unwrap();
    let (layer, handle) = build(quiet(Some(dir.path().join("logs")))).unwrap();
    let token = format!("swrt_{}", "0123456789abcdef".repeat(4));
    with_default(tracing_subscriber::registry().with(layer), || {
        swr_logging::network!(info, path = %format!("/api/external/{token}"), "request");
        swr_logging::security!(info, "refused {token} from a client");
    });
    assert!(handle.shutdown(TIMEOUT));
    for entry in handle.buffer().latest(10) {
        assert!(!console_line(&entry).contains("swrt_"));
        let again = swr_logging::query::redacted((*entry).clone());
        assert!(!console_line(&again).contains("swrt_"));
    }
    let file = fs::read_to_string(dir.path().join("logs").join("satwebreceiver.log")).unwrap();
    assert!(!file.contains("swrt_"), "{file}");
    assert!(file.contains("[redacted]"));
}

#[test]
fn file_output_is_parseable_json_lines_and_flushed_on_shutdown() {
    let dir = tempfile::tempdir().unwrap();
    let (layer, handle) = build(quiet(Some(dir.path().to_path_buf()))).unwrap();
    with_default(tracing_subscriber::registry().with(layer), || {
        for i in 0..50 {
            swr_logging::pipeline!(info, index = i, "entry");
        }
    });
    assert!(handle.shutdown(TIMEOUT));
    let text = fs::read_to_string(dir.path().join("satwebreceiver.log")).unwrap();
    let seqs: Vec<u64> = text
        .lines()
        .map(|l| {
            serde_json::from_str::<serde_json::Value>(l).unwrap()["seq"]
                .as_u64()
                .unwrap()
        })
        .collect();
    assert_eq!(seqs, (1..=50).collect::<Vec<_>>());
}

#[test]
fn total_file_storage_is_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let settings = LogSettings {
        max_file_bytes: 4096,
        max_files: 3,
        queue_capacity: 100_000,
        ..quiet(Some(dir.path().to_path_buf()))
    };
    let (layer, handle) = build(settings).unwrap();
    with_default(tracing_subscriber::registry().with(layer), || {
        for i in 0..2000 {
            swr_logging::system!(info, i, "filling the log files with a reasonably long line");
        }
    });
    assert!(handle.shutdown(TIMEOUT));
    let mut total = 0;
    let mut files = 0;
    for entry in fs::read_dir(dir.path()).unwrap() {
        total += entry.unwrap().metadata().unwrap().len();
        files += 1;
    }
    assert!(files <= 3, "{files} files");
    assert!(total <= 3 * 4096, "{total} bytes");
}

#[test]
fn unwritable_directory_keeps_the_console_and_reports_one_error() {
    let dir = tempfile::tempdir().unwrap();
    let blocker = dir.path().join("file");
    fs::write(&blocker, b"x").unwrap();
    let (layer, handle) = build(quiet(Some(blocker.join("logs")))).unwrap();
    with_default(tracing_subscriber::registry().with(layer), || {
        tracing::info!("still logging");
    });
    let entries = handle.buffer().latest(10);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].level, Level::ERROR);
    assert_eq!(entries[0].category, Category::System);
    assert_eq!(entries[1].message, "still logging");
    handle.shutdown(TIMEOUT);
}

#[test]
fn full_writer_queue_never_blocks_and_counts_drops() {
    let settings = LogSettings {
        queue_capacity: 1,
        buffer_capacity: 10,
        ..quiet(Some(tempfile::tempdir().unwrap().keep()))
    };
    let (layer, handle) = build(settings).unwrap();
    let started = std::time::Instant::now();
    with_default(tracing_subscriber::registry().with(layer), || {
        for _ in 0..20_000 {
            tracing::info!("burst");
        }
    });
    // A producer that waited for the writer would wait for the disk, far beyond this guard.
    assert!(started.elapsed() < Duration::from_secs(60));
    assert!(handle.dropped_entries() > 0);
    assert_eq!(handle.buffer().len(), 10);
    handle.shutdown(TIMEOUT);
}

#[test]
fn long_messages_are_truncated_in_the_buffer() {
    let (layer, handle) = build(quiet(None)).unwrap();
    with_default(tracing_subscriber::registry().with(layer), || {
        let long = "x".repeat(5000);
        tracing::info!("{long}");
    });
    let entry = handle.buffer().latest(1).remove(0);
    assert!(entry.message.ends_with(swr_logging::TRUNCATED));
    assert!(entry.message.chars().count() < 1100);
    handle.shutdown(TIMEOUT);
}

#[test]
fn subscription_receives_new_entries() {
    let (layer, handle) = build(quiet(None)).unwrap();
    let subscription = handle.buffer().subscribe(8);
    with_default(tracing_subscriber::registry().with(layer), || {
        tracing::info!("one");
    });
    assert_eq!(subscription.try_next().unwrap().message, "one");
    handle.shutdown(TIMEOUT);
}
