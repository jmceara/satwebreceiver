// SPDX-License-Identifier: GPL-3.0-or-later

//! Fails when a crate other than `swr-storage` links a database driver, holds SQL or names a
//! database engine (task 154, ADR-024). Engine names are also allowed in `swr-config`, which holds
//! the `database` section. Sources are scanned as text: comments count too, so the rule stays
//! visible in every file.

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Database driver crates: only `swr-storage` may depend on them.
const DRIVERS: &[&str] = &[
    "rusqlite",
    "libsqlite3-sys",
    "postgres",
    "tokio-postgres",
    "mysql",
    "mysql_common",
    "sqlx",
    "diesel",
    "sea-orm",
];

/// Engine names, matched without regard to case.
const ENGINES: &[&str] = &["sqlite", "postgres", "mariadb", "mysql"];

/// Statement openings that only SQL has, matched with their case (SQL in this project is
/// upper case).
const SQL: &[&str] = &[
    "SELECT ",
    "INSERT INTO",
    "UPDATE ",
    "DELETE FROM",
    "CREATE TABLE",
    "CREATE INDEX",
    "ALTER TABLE",
    "DROP TABLE",
    "PRAGMA ",
];

/// The one exception outside `swr-storage`, in tests only: the process test of `--check` writes a
/// schema row of a newer version into a real store (task 141), which the product code cannot do.
const TEST_CRATE: &str = "satwebreceiver";
const TEST_DRIVER: &str = "rusqlite";
const TEST_FILE: &str = "process.rs";

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

/// The problems of one source file of crate `krate`.
fn source_problems(krate: &str, file: &str, text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    if krate == "swr-storage" {
        return problems;
    }
    for (number, line) in text.lines().enumerate() {
        let lower = line.to_ascii_lowercase();
        if krate != "swr-config" {
            for engine in ENGINES {
                if lower.contains(engine) {
                    problems.push(format!("{file}:{}: engine name `{engine}`", number + 1));
                }
            }
        }
        for statement in SQL {
            // A statement inside a string literal: after a quote.
            if line
                .split('"')
                .skip(1)
                .step_by(2)
                .any(|literal| literal.trim_start().starts_with(statement))
            {
                problems.push(format!("{file}:{}: SQL `{}`", number + 1, statement.trim()));
            }
        }
    }
    problems
}

#[test]
fn only_swr_storage_links_a_database_driver() {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(output.status.success());
    let metadata: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let mut problems = Vec::new();
    for package in metadata["packages"].as_array().unwrap() {
        let name = package["name"].as_str().unwrap();
        for dependency in package["dependencies"].as_array().unwrap() {
            let dep = dependency["name"].as_str().unwrap();
            let test_only = name == TEST_CRATE && dep == TEST_DRIVER && dependency["kind"] == "dev";
            if DRIVERS.contains(&dep) && name != "swr-storage" && !test_only {
                problems.push(format!("crate `{name}` depends on `{dep}`"));
            }
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn no_sql_and_no_engine_name_outside_the_storage_crate() {
    let crates = workspace().join("crates");
    let mut problems = Vec::new();
    for entry in fs::read_dir(&crates).unwrap() {
        let dir = entry.unwrap().path();
        let krate = dir.file_name().unwrap().to_string_lossy().into_owned();
        let mut files = Vec::new();
        for part in ["src", "tests", "benches", "build.rs"] {
            let path = dir.join(part);
            if path.is_dir() {
                rust_files(&path, &mut files);
            } else if path.is_file() {
                files.push(path);
            }
        }
        for file in files {
            // This file names what it looks for.
            if file.ends_with("database_boundary.rs")
                || (krate == "app" && file.ends_with(Path::new("tests").join(TEST_FILE)))
            {
                continue;
            }
            let text = fs::read_to_string(&file).unwrap();
            let shown = file.strip_prefix(&crates).unwrap().display().to_string();
            problems.extend(source_problems(&krate, &shown, &text));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

#[test]
fn the_check_finds_sql_and_engine_names() {
    let text = "let q = \"SELECT id FROM t\";\n// stored in SQLite\nlet ok = \"selected\";";
    let problems = source_problems("swr-api", "x.rs", text);
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert_eq!(source_problems("swr-storage", "x.rs", text).len(), 0);
    assert_eq!(source_problems("swr-config", "x.rs", text).len(), 1);
}
