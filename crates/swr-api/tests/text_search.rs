// SPDX-License-Identifier: GPL-3.0-or-later

//! The text search API (task 378): the fields catalogue, the composite query with nested AND/OR
//! groups, the operators by type, the injection and limit suites, pagination, sorting and totals,
//! the saved filters of a user, the export as CSV and JSON, and the permission of every route.
//!
//! The fixture is a real text index over a real database file: part of the records is written to the
//! database and part is still in the memory buffer, so every query also proves that the two
//! halves are merged and that a record is returned once.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![allow(
    clippy::too_many_lines,
    clippy::cast_possible_wrap,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss,
    clippy::needless_pass_by_value,
    clippy::match_same_arms
)]

#[path = "security/common.rs"]
#[allow(dead_code)]
mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::{Method, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    TEXT_SEARCH_CATALOG_PATH, TEXT_SEARCH_EXPORT_PATH, TEXT_SEARCH_FILTERS_PATH,
    TEXT_SEARCH_QUERY_PATH, TextSearchLimits,
};
use swr_auth::{NewToken, Password, Role};
use swr_core::{EventBus, ThreadManager};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::text_index::{
    BulletinRecord, DcsRecord, IndexConfig, TextIndex, real_clock, store_for,
};

use common::{PASSWORD, Reply, Station, call, logging, parse};

const BASE_MS: i64 = 1_700_000_000_000;
const STATIONS: [&str; 4] = ["KSEA", "KPDX", "SBGL", "EGLL"];
const BULLETINS: i64 = 40;
const DCS: i64 = 20;

/// The text index, the database of the saved filters and the station with its three roles.
struct Rig {
    station: Station,
    index: TextIndex,
    _threads: ThreadManager,
    _dir: tempfile::TempDir,
}

fn station_of(i: i64) -> &'static str {
    STATIONS[(i % 4) as usize]
}

fn office_of(i: i64) -> &'static str {
    if i % 2 == 0 { "KWBC" } else { "KSEW" }
}

fn class_of(i: i64) -> &'static str {
    if i % 5 == 0 { "warning" } else { "observation" }
}

fn text_of(i: i64) -> String {
    match i {
        7 => "=1+1 formula-like weather text".to_owned(),
        9 => "100% sure_thing about the weather".to_owned(),
        11 => "'; DROP TABLE text_bulletins; -- and \" OR 1=1 --".to_owned(),
        _ => format!("METAR {} observation number {i} clear skies", station_of(i)),
    }
}

fn bulletin(i: i64) -> (BulletinRecord, Vec<u8>) {
    (
        BulletinRecord {
            received_at: BASE_MS + i * 1_000,
            issued_at: BASE_MS + i * 1_000 - 60_000,
            satellite: "GOES-19".to_owned(),
            station: station_of(i).to_owned(),
            wmo_header: "SAUS70".to_owned(),
            office: office_of(i).to_owned(),
            product: if i % 8 == 0 {
                "METARSEA".to_owned()
            } else {
                String::new()
            },
            class: class_of(i).to_owned(),
            tier: 'C',
            name: format!("A_SAUS70KWBC{i:06}.TXT"),
            checksum: format!("{i:064x}"),
            file_id: (i % 3 != 0).then(|| format!("{i:064x}")),
        },
        text_of(i).into_bytes(),
    )
}

fn dcs(j: i64) -> DcsRecord {
    let address = format!("{:08X}", 0xC0FF_EE00_u32 + u32::try_from(j % 5).unwrap());
    DcsRecord {
        received_at: BASE_MS + j * 2_000,
        address: address.clone(),
        carrier_start: Some(BASE_MS + j * 2_000 - 500),
        carrier_end: Some(BASE_MS + j * 2_000),
        signal_dbm: (j % 2 == 0).then(|| -80.0 + j as f64),
        freq_offset_hz: None,
        phase_noise_deg: Some(4.5),
        modulation: "normal".to_owned(),
        data_rate: Some([100, 300, 1200][(j % 3) as usize]),
        channel: Some(j),
        spacecraft: if j % 2 == 0 { "GOES-East" } else { "GOES-West" }.to_owned(),
        parity_errors: Some(0),
        crc_ok: Some(true),
        payload: format!("{address} 11.5 {j}").into_bytes(),
        text: format!("{address} 11.5 {j}"),
    }
}

async fn rig_with(limits: TextSearchLimits, filler: i64) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let text_db = Database::open_text_index(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let meta_dir = dir.path().join("meta");
    std::fs::create_dir_all(&meta_dir).unwrap();
    let meta_db = Database::open_config(
        &swr_config::Database::default(),
        &meta_dir,
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let index = TextIndex::new(
        store_for(&text_db),
        IndexConfig::default(),
        real_clock(),
        None,
    )
    .unwrap();
    // The first part reaches the database, the rest stays in the buffer.
    for i in 0..30 {
        let (record, bytes) = bulletin(i);
        index.push_bulletin(record, &bytes);
    }
    for j in 0..10 {
        index.push_dcs(dcs(j));
    }
    for i in 0..filler {
        let (mut record, bytes) = bulletin(1_000 + i);
        record.checksum = format!("{:064x}", 1_000 + i);
        index.push_bulletin(record, &bytes);
    }
    index.flush_now();
    for i in 30..BULLETINS {
        let (record, bytes) = bulletin(i);
        index.push_bulletin(record, &bytes);
    }
    for j in 10..DCS {
        index.push_dcs(dcs(j));
    }
    let served = index.clone();
    let station = Station::start_with(move |context| {
        context.with_text_search_limits(served, meta_db, limits)
    })
    .await;
    Rig {
        station,
        index,
        _threads: threads,
        _dir: dir,
    }
}

async fn rig() -> Rig {
    rig_with(TextSearchLimits::default(), 0).await
}

impl Rig {
    async fn post(&self, cookie: &str, path: &str, body: &Value) -> Reply {
        call(
            &self.station.app,
            Method::POST,
            path,
            Some(body.to_string()),
            Some(cookie),
        )
        .await
    }

    async fn query(&self, body: &Value) -> Value {
        let reply = self
            .post(&self.station.viewer, TEXT_SEARCH_QUERY_PATH, body)
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
        parse(&reply)
    }

    /// The identifiers of the rows an answer holds.
    async fn ids(&self, body: &Value) -> Vec<i64> {
        let answer = self.query(body).await;
        answer["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["id"].as_i64().unwrap())
            .collect()
    }

    /// The `station` column of a search of the bulletins, in the order of the answer.
    async fn stations(&self, filter: Value) -> Vec<String> {
        let answer = self
            .query(&json!({
                "source": "bulletins", "filter": filter,
                "columns": ["station"], "pageSize": 500,
                "sort": [{"field": "received_at", "direction": "asc"}],
            }))
            .await;
        answer["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["values"]["station"].as_str().unwrap().to_owned())
            .collect()
    }

    async fn count(&self, source: &str, filter: Value) -> u64 {
        let answer = self
            .query(
                &json!({"source": source, "filter": filter, "includeTotal": true, "pageSize": 1}),
            )
            .await;
        answer["total"].as_u64().unwrap()
    }
}

fn cond(field: &str, operator: &str, value: Value) -> Value {
    json!({"field": field, "operator": operator, "value": value})
}

fn cond_values(field: &str, operator: &str, values: Value) -> Value {
    json!({"field": field, "operator": operator, "values": values})
}

fn group(op: &str, children: Vec<Value>) -> Value {
    json!({"op": op, "children": children})
}

fn error_of(reply: &Reply) -> String {
    parse(reply)["error"]["code"]
        .as_str()
        .unwrap_or("")
        .to_owned()
}

// ---- Catalogue. ----

#[tokio::test(flavor = "multi_thread")]
async fn without_the_text_search_the_resources_are_not_implemented() {
    let s = Station::start().await;
    for (method, path) in [
        (Method::GET, TEXT_SEARCH_CATALOG_PATH),
        (Method::GET, TEXT_SEARCH_FILTERS_PATH),
        (Method::GET, "/api/v1/text-search/bulletins/1"),
    ] {
        let reply = call(&s.app, method, path, None, Some(&s.viewer)).await;
        assert_eq!(reply.status, StatusCode::NOT_IMPLEMENTED, "{path}");
        assert_eq!(error_of(&reply), "api.not_implemented");
    }
    let reply = call(
        &s.app,
        Method::POST,
        TEXT_SEARCH_QUERY_PATH,
        Some(json!({"source": "dcs"}).to_string()),
        Some(&s.viewer),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_IMPLEMENTED);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_catalogue_lists_every_field_with_its_type_operators_and_the_limits() {
    let r = rig().await;
    let reply = call(
        &r.station.app,
        Method::GET,
        TEXT_SEARCH_CATALOG_PATH,
        None,
        Some(&r.station.viewer),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let catalog = parse(&reply);
    let sources = catalog["sources"].as_array().unwrap();
    assert_eq!(
        sources
            .iter()
            .map(|s| s["key"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["bulletins", "dcs"]
    );
    // The records of the buffer count too.
    assert_eq!(sources[0]["recordCount"], BULLETINS);
    assert_eq!(sources[1]["recordCount"], DCS);
    // The fields of the catalogue are the fields of the index, no more and no fewer.
    for source in sources {
        let key = source["key"].as_str().unwrap();
        let expected = swr_storage::text_index::TextSource::from_key(key).unwrap();
        let listed: Vec<&str> = source["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["key"].as_str().unwrap())
            .collect();
        let table: Vec<&str> = expected.fields().iter().map(|f| f.name).collect();
        assert_eq!(listed, table, "{key}");
        for field in source["fields"].as_array().unwrap() {
            let def = expected.field(field["key"].as_str().unwrap()).unwrap();
            assert_eq!(field["sortable"], def.sortable);
            assert!(
                field["labelKey"]
                    .as_str()
                    .unwrap()
                    .starts_with("textSearch.field.")
            );
            assert!(!field["operators"].as_array().unwrap().is_empty());
        }
        for column in source["defaultColumns"].as_array().unwrap() {
            assert!(expected.field(column.as_str().unwrap()).is_some());
        }
    }
    let field = |source: usize, key: &str| {
        sources[source]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["key"] == key)
            .unwrap()
            .clone()
    };
    assert_eq!(field(0, "received_at")["type"], "datetime");
    assert_eq!(field(0, "size")["type"], "integer");
    assert_eq!(field(0, "truncated")["type"], "boolean");
    assert_eq!(field(0, "tier")["type"], "enum");
    assert_eq!(field(0, "tier")["values"], json!(["A", "B", "C", "D"]));
    assert_eq!(field(1, "signal_dbm")["type"], "decimal");
    assert_eq!(field(1, "spacecraft")["values"][0], "GOES-East");
    assert!(
        field(0, "text")["operators"]
            .as_array()
            .unwrap()
            .contains(&json!("match"))
    );
    assert!(
        !field(0, "station")["operators"]
            .as_array()
            .unwrap()
            .contains(&json!("match"))
    );
    assert!(!field(0, "header")["sortable"].as_bool().unwrap());
    assert!(
        catalog["types"]["integer"]
            .as_array()
            .unwrap()
            .contains(&json!("between"))
    );
    assert!(
        !catalog["types"]["boolean"]
            .as_array()
            .unwrap()
            .contains(&json!("contains"))
    );
    assert_eq!(catalog["exportFormats"], json!(["csv", "json"]));
    assert_eq!(catalog["limits"]["maxDepth"], 5);
    assert_eq!(catalog["limits"]["maxConditions"], 50);
    assert_eq!(catalog["limits"]["maxInValues"], 200);
    assert_eq!(catalog["limits"]["maxPageSize"], 500);
    assert_eq!(catalog["limits"]["exportMaxRows"], 100_000);
}

// ---- The tree and the operators. ----

#[tokio::test(flavor = "multi_thread")]
async fn nested_groups_combine_and_or_not() {
    let r = rig().await;
    // (station = KSEA OR station = KPDX) AND office = KWBC, nested in another group.
    let filter = group(
        "and",
        vec![
            group(
                "or",
                vec![
                    cond("station", "equals", json!("KSEA")),
                    cond("station", "equals", json!("KPDX")),
                ],
            ),
            group("and", vec![cond("office", "equals", json!("KWBC"))]),
        ],
    );
    let expected: Vec<String> = (0..BULLETINS)
        .filter(|i| matches!(station_of(*i), "KSEA" | "KPDX") && office_of(*i) == "KWBC")
        .map(|i| station_of(i).to_owned())
        .collect();
    assert!(!expected.is_empty());
    assert_eq!(r.stations(filter).await, expected);
    // A negated group: everything that is not (KSEA or KPDX).
    let negated = json!({"op": "or", "not": true, "children": [
        cond("station", "equals", json!("KSEA")),
        cond("station", "equals", json!("KPDX")),
    ]});
    let expected: Vec<String> = (0..BULLETINS)
        .filter(|i| !matches!(station_of(*i), "KSEA" | "KPDX"))
        .map(|i| station_of(i).to_owned())
        .collect();
    assert_eq!(r.stations(negated).await, expected);
    // A single condition as the root, and no filter at all.
    assert_eq!(
        r.stations(cond("station", "equals", json!("EGLL")))
            .await
            .len(),
        (0..BULLETINS).filter(|i| station_of(*i) == "EGLL").count()
    );
    assert_eq!(r.count("bulletins", Value::Null).await, BULLETINS as u64);
}

#[tokio::test(flavor = "multi_thread")]
async fn empty_groups_are_dropped_and_a_filter_with_nothing_left_selects_everything() {
    let r = rig().await;
    let all = r.count("bulletins", Value::Null).await;
    assert_eq!(r.count("bulletins", group("and", vec![])).await, all);
    assert_eq!(r.count("bulletins", group("or", vec![])).await, all);
    assert_eq!(
        r.count(
            "bulletins",
            group("or", vec![group("and", vec![]), group("or", vec![])])
        )
        .await,
        all
    );
    // An empty group beside a condition changes nothing, whatever the logic of the parent.
    let with_empty = group(
        "or",
        vec![
            group("and", vec![]),
            cond("station", "equals", json!("KSEA")),
        ],
    );
    assert_eq!(
        r.count("bulletins", with_empty).await,
        r.count("bulletins", cond("station", "equals", json!("KSEA")))
            .await
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn every_operator_of_every_type_gives_the_answer_the_data_implies() {
    let r = rig().await;
    let n = |f: &dyn Fn(i64) -> bool| (0..BULLETINS).filter(|i| f(*i)).count() as u64;
    let d = |f: &dyn Fn(i64) -> bool| (0..DCS).filter(|j| f(*j)).count() as u64;
    let b = |field: &str, op: &str, v: Value| cond(field, op, v);
    // Text.
    let cases: Vec<(Value, u64)> = vec![
        (
            b("station", "equals", json!("KSEA")),
            n(&|i| station_of(i) == "KSEA"),
        ),
        (b("station", "equals", json!("ksea")), 0),
        (
            b("station", "not_equals", json!("KSEA")),
            n(&|i| station_of(i) != "KSEA"),
        ),
        (
            b("station", "contains", json!("pd")),
            n(&|i| station_of(i) == "KPDX"),
        ),
        (
            b("station", "starts_with", json!("K")),
            n(&|i| station_of(i).starts_with('K')),
        ),
        (
            b("station", "ends_with", json!("LL")),
            n(&|i| station_of(i) == "EGLL"),
        ),
        (
            cond_values("station", "in", json!(["KSEA", "EGLL"])),
            n(&|i| matches!(station_of(i), "KSEA" | "EGLL")),
        ),
        (
            cond_values("station", "not_in", json!(["KSEA", "EGLL"])),
            n(&|i| !matches!(station_of(i), "KSEA" | "EGLL")),
        ),
        (b("product", "is_empty", Value::Null), n(&|i| i % 8 != 0)),
        (b("product", "not_empty", Value::Null), n(&|i| i % 8 == 0)),
        (b("file_id", "is_empty", Value::Null), n(&|i| i % 3 == 0)),
        // Integer.
        (b("id", "greater", json!(0)), BULLETINS as u64),
        (b("size", "less", json!(1)), 0),
        (
            cond_values("size", "between", json!([1, 100_000])),
            BULLETINS as u64,
        ),
        // Datetime: a string in UTC or milliseconds.
        (
            b(
                "received_at",
                "greater_or_equal",
                json!("2023-11-14T22:13:20Z"),
            ),
            BULLETINS as u64,
        ),
        (b("received_at", "less", json!(BASE_MS + 10_000)), 10),
        (
            b("received_at", "less_or_equal", json!(BASE_MS + 10_000)),
            11,
        ),
        (
            b("received_at", "greater", json!(BASE_MS + 10_000)),
            n(&|i| i > 10),
        ),
        (
            cond_values(
                "received_at",
                "between",
                json!(["2023-11-14T22:13:25Z", "2023-11-14T22:13:20Z"]),
            ),
            6,
        ),
        // Boolean.
        (b("truncated", "equals", json!(false)), BULLETINS as u64),
        (b("truncated", "equals", json!(true)), 0),
        // Enumeration.
        (b("tier", "equals", json!("C")), BULLETINS as u64),
        (cond_values("tier", "in", json!(["A", "B"])), 0),
        (b("tier", "not_equals", json!("A")), BULLETINS as u64),
        // The text: full text and the rest.
        (
            b("text", "match", json!("metar")),
            n(&|i| !matches!(i, 7 | 9 | 11)),
        ),
        (b("text", "match", json!("\"observation number 12\"")), 1),
        (
            b("text", "match", json!("obs*")),
            n(&|i| !matches!(i, 7 | 9 | 11)),
        ),
        (b("text", "match", json!("zzz*")), 0),
        (
            b("text", "match", json!("number clear")),
            n(&|i| !matches!(i, 7 | 9 | 11)),
        ),
        (b("text", "contains", json!("SURE_THING")), 1),
        (b("text", "starts_with", json!("=1+1")), 1),
        (
            b("text", "ends_with", json!("clear skies")),
            n(&|i| !matches!(i, 7 | 9 | 11)),
        ),
        (b("text", "not_empty", Value::Null), BULLETINS as u64),
    ];
    for (filter, expected) in cases {
        assert_eq!(
            r.count("bulletins", filter.clone()).await,
            expected,
            "{filter}"
        );
    }
    // The DCS source: decimals, nulls, enumerations, booleans.
    let dcs_cases: Vec<(Value, u64)> = vec![
        (
            b("address", "equals", json!("C0FFEE00")),
            d(&|j| j % 5 == 0),
        ),
        (b("signal_dbm", "is_empty", Value::Null), d(&|j| j % 2 != 0)),
        (
            b("signal_dbm", "greater", json!(-75.5)),
            d(&|j| j % 2 == 0 && -80.0 + j as f64 > -75.5),
        ),
        (
            cond_values("signal_dbm", "between", json!([-70, -78])),
            d(&|j| j % 2 == 0 && (-78.0..=-70.0).contains(&(-80.0 + j as f64))),
        ),
        (b("data_rate", "equals", json!(1200)), d(&|j| j % 3 == 2)),
        (
            cond_values("data_rate", "in", json!([100, 300])),
            d(&|j| j % 3 != 2),
        ),
        (
            b("spacecraft", "equals", json!("GOES-West")),
            d(&|j| j % 2 == 1),
        ),
        (b("crc_ok", "equals", json!(true)), DCS as u64),
        (b("modulation", "not_equals", json!("high")), DCS as u64),
        (b("text", "match", json!("c0ffee01")), d(&|j| j % 5 == 1)),
    ];
    for (filter, expected) in dcs_cases {
        assert_eq!(r.count("dcs", filter.clone()).await, expected, "{filter}");
    }
}

// ---- Safety. ----

#[tokio::test(flavor = "multi_thread")]
async fn a_request_outside_the_catalogue_or_the_limits_is_refused_with_its_own_code() {
    let r = rig().await;
    let deep = |levels: usize| {
        let mut node = cond("station", "equals", json!("KSEA"));
        for _ in 0..levels {
            node = group("and", vec![node]);
        }
        node
    };
    let many = |count: usize| {
        group(
            "or",
            (0..count)
                .map(|_| cond("station", "equals", json!("KSEA")))
                .collect(),
        )
    };
    let values = |count: usize| cond_values("size", "in", json!((0..count).collect::<Vec<_>>()));
    let cases: Vec<(&str, Value, &str)> = vec![
        (
            "unknown source",
            json!({"source": "metar"}),
            "textsearch.unknown_source",
        ),
        (
            "unknown field",
            json!({"source": "bulletins", "filter": cond("nope", "equals", json!("x"))}),
            "textsearch.unknown_field",
        ),
        (
            "a field of the other source",
            json!({"source": "bulletins", "filter": cond("address", "equals", json!("x"))}),
            "textsearch.unknown_field",
        ),
        (
            "unknown operator",
            json!({"source": "bulletins", "filter": cond("station", "regex", json!("x"))}),
            "textsearch.unknown_operator",
        ),
        (
            "operator not for the type",
            json!({"source": "bulletins", "filter": cond("size", "contains", json!("x"))}),
            "textsearch.operator_not_allowed",
        ),
        (
            "match outside the text",
            json!({"source": "bulletins", "filter": cond("station", "match", json!("x"))}),
            "textsearch.operator_not_allowed",
        ),
        (
            "a text for a number",
            json!({"source": "bulletins", "filter": cond("size", "equals", json!("1"))}),
            "textsearch.invalid_value",
        ),
        (
            "a number for a text",
            json!({"source": "bulletins", "filter": cond("station", "equals", json!(1))}),
            "textsearch.invalid_value",
        ),
        (
            "an enumeration value that does not exist",
            json!({"source": "bulletins", "filter": cond("tier", "equals", json!("Z"))}),
            "textsearch.invalid_value",
        ),
        (
            "a time without a zone",
            json!({"source": "bulletins", "filter": cond("received_at", "less", json!("2023-11-14T22:13:20"))}),
            "textsearch.invalid_value",
        ),
        (
            "a missing value",
            json!({"source": "bulletins", "filter": {"field": "station", "operator": "equals"}}),
            "textsearch.invalid_value",
        ),
        (
            "a value on is_empty",
            json!({"source": "bulletins", "filter": cond("station", "is_empty", json!("x"))}),
            "textsearch.invalid_value",
        ),
        (
            "a full-text query without a word",
            json!({"source": "bulletins", "filter": cond("text", "match", json!("*** ---"))}),
            "textsearch.invalid_value",
        ),
        (
            "between needs two",
            json!({"source": "bulletins", "filter": cond_values("size", "between", json!([1]))}),
            "textsearch.invalid_value",
        ),
        (
            "a node that is neither",
            json!({"source": "bulletins", "filter": {"children": []}}),
            "textsearch.invalid_filter",
        ),
        (
            "a node that is both",
            json!({"source": "bulletins", "filter": {"op": "and", "field": "station"}}),
            "textsearch.invalid_filter",
        ),
        (
            "a group with an unknown key",
            json!({"source": "bulletins", "filter": {"op": "and", "sql": "1=1"}}),
            "textsearch.invalid_filter",
        ),
        (
            "a bad logic",
            json!({"source": "bulletins", "filter": {"op": "xor", "children": []}}),
            "textsearch.invalid_filter",
        ),
        (
            "a filter that is not an object",
            json!({"source": "bulletins", "filter": 5}),
            "textsearch.invalid_filter",
        ),
        (
            "too deep",
            json!({"source": "bulletins", "filter": deep(5)}),
            "textsearch.too_deep",
        ),
        (
            "too many conditions",
            json!({"source": "bulletins", "filter": many(51)}),
            "textsearch.too_many_conditions",
        ),
        (
            "too many values",
            json!({"source": "bulletins", "filter": values(201)}),
            "textsearch.too_many_values",
        ),
        (
            "a value that is too long",
            json!({"source": "bulletins", "filter": cond("station", "equals", json!("x".repeat(513)))}),
            "textsearch.value_too_long",
        ),
        (
            "unknown column",
            json!({"source": "bulletins", "columns": ["station", "password"]}),
            "textsearch.unknown_field",
        ),
        (
            "a column twice",
            json!({"source": "bulletins", "columns": ["station", "station"]}),
            "textsearch.invalid_columns",
        ),
        (
            "unknown sort key",
            json!({"source": "bulletins", "sort": [{"field": "nope"}]}),
            "textsearch.unknown_field",
        ),
        (
            "a field that cannot be sorted",
            json!({"source": "bulletins", "sort": [{"field": "text"}]}),
            "textsearch.invalid_sort",
        ),
        (
            "a bad direction",
            json!({"source": "bulletins", "sort": [{"field": "size", "direction": "up"}]}),
            "textsearch.invalid_sort",
        ),
        (
            "too many sort keys",
            json!({"source": "bulletins", "sort": [
                {"field": "size"}, {"field": "station"}, {"field": "office"}, {"field": "class"}]}),
            "textsearch.too_many_sort_keys",
        ),
        (
            "page size 0",
            json!({"source": "bulletins", "pageSize": 0}),
            "textsearch.invalid_page",
        ),
        (
            "page size 501",
            json!({"source": "bulletins", "pageSize": 501}),
            "textsearch.invalid_page",
        ),
        (
            "page 0",
            json!({"source": "bulletins", "page": 0}),
            "textsearch.invalid_page",
        ),
        (
            "a page too deep",
            json!({"source": "bulletins", "page": 1_000_000, "pageSize": 500}),
            "textsearch.page_too_deep",
        ),
    ];
    for (what, body, code) in cases {
        let reply = r
            .post(&r.station.viewer, TEXT_SEARCH_QUERY_PATH, &body)
            .await;
        assert_eq!(error_of(&reply), code, "{what}: {}", reply.text());
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{what}");
        // The field at fault is named.
        if code != "textsearch.unknown_source" {
            assert!(
                parse(&reply)["error"]["fields"]
                    .as_array()
                    .is_some_and(|f| !f.is_empty()),
                "{what}: {}",
                reply.text()
            );
        }
    }
    // The boundary itself is accepted: depth 5, 50 conditions, 200 values, 500 rows.
    for ok in [deep(4), many(50), values(200)] {
        let reply = r
            .post(
                &r.station.viewer,
                TEXT_SEARCH_QUERY_PATH,
                &json!({"source": "bulletins", "filter": ok, "pageSize": 500}),
            )
            .await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    }
    // A body with a key the API does not know, or that is not JSON, is not a query.
    let reply = r
        .post(
            &r.station.viewer,
            TEXT_SEARCH_QUERY_PATH,
            &json!({"source": "bulletins", "where": "1=1"}),
        )
        .await;
    assert_eq!(error_of(&reply), "api.malformed_body");
    let reply = call(
        &r.station.app,
        Method::POST,
        TEXT_SEARCH_QUERY_PATH,
        Some("not json".to_owned()),
        Some(&r.station.viewer),
    )
    .await;
    assert_eq!(error_of(&reply), "api.malformed_body");
}

#[tokio::test(flavor = "multi_thread")]
async fn hostile_values_stay_values_and_never_change_the_statement_or_leak_a_row() {
    let r = rig().await;
    let payloads = [
        "' OR '1'='1",
        "'; DROP TABLE text_bulletins; --",
        "\" OR 1=1 --",
        "%",
        "_",
        "\\",
        "x' UNION SELECT checksum FROM text_bulletins --",
        "NEAR(a b) OR text:secret",
        "*",
        "a*b",
        "\u{0}",
    ];
    for payload in payloads {
        for (field, op) in [
            ("station", "equals"),
            ("station", "contains"),
            ("station", "starts_with"),
            ("station", "ends_with"),
            ("text", "contains"),
            ("text", "match"),
        ] {
            let reply = r
                .post(
                    &r.station.viewer,
                    TEXT_SEARCH_QUERY_PATH,
                    &json!({"source": "bulletins", "filter": cond(field, op, json!(payload)),
                            "includeTotal": true, "columns": ["station"]}),
                )
                .await;
            let answer = parse(&reply);
            // Either a refusal in the error format or a count that no hostile text inflates.
            if reply.status == StatusCode::OK {
                let total = answer["total"].as_u64().unwrap();
                assert!(
                    total < BULLETINS as u64,
                    "{op} {payload:?} matched every row"
                );
            } else {
                assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{op} {payload:?}");
            }
        }
    }
    // `%` and `_` are literal: only the text that has them is found.
    assert_eq!(
        r.count("bulletins", cond("text", "contains", json!("100%")))
            .await,
        1
    );
    assert_eq!(
        r.count("bulletins", cond("text", "contains", json!("sure_thing")))
            .await,
        1
    );
    assert_eq!(
        r.count("bulletins", cond("text", "contains", json!("sure thing")))
            .await,
        0
    );
    assert_eq!(
        r.count("bulletins", cond("text", "contains", json!("%")))
            .await,
        1
    );
    // The text of an attack that is in a record is found as text, and the table is intact.
    assert_eq!(
        r.count(
            "bulletins",
            cond("text", "contains", json!("DROP\u{20}TABLE"))
        )
        .await,
        1
    );
    assert_eq!(r.count("bulletins", Value::Null).await, BULLETINS as u64);
    // Full-text syntax of the engine is not available: OR and NEAR are words.
    assert_eq!(
        r.count(
            "bulletins",
            cond("text", "match", json!("metar OR nothing"))
        )
        .await,
        0
    );
    assert_eq!(
        r.count("bulletins", cond("text", "match", json!("text:metar")))
            .await,
        0
    );
    // A hostile value in a list, in a range and as a name of a column or of a sort key.
    let reply = r
        .post(
            &r.station.viewer,
            TEXT_SEARCH_QUERY_PATH,
            &json!({"source": "bulletins", "columns": ["station; DROP TABLE x"]}),
        )
        .await;
    assert_eq!(error_of(&reply), "textsearch.unknown_field");
    let reply = r
        .post(
            &r.station.viewer,
            TEXT_SEARCH_QUERY_PATH,
            &json!({"source": "bulletins", "sort": [{"field": "id; --"}]}),
        )
        .await;
    assert_eq!(error_of(&reply), "textsearch.unknown_field");
    assert_eq!(
        r.count(
            "bulletins",
            cond_values(
                "station",
                "in",
                json!(["KSEA'); DROP TABLE text_bulletins; --"])
            )
        )
        .await,
        0
    );
    // The index still answers and still has every record.
    assert_eq!(r.count("dcs", Value::Null).await, DCS as u64);
    assert_eq!(r.count("bulletins", Value::Null).await, BULLETINS as u64);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_search_past_its_time_limit_is_cancelled_with_its_code_and_the_next_one_runs() {
    let limits = TextSearchLimits {
        query_timeout: Duration::ZERO,
        ..TextSearchLimits::default()
    };
    let r = rig_with(limits, 1_200).await;
    let slow =
        json!({"source": "bulletins", "filter": cond("text", "contains", json!("no such words"))});
    let reply = r
        .post(&r.station.viewer, TEXT_SEARCH_QUERY_PATH, &slow)
        .await;
    assert_eq!(
        reply.status,
        StatusCode::TOO_MANY_REQUESTS,
        "{}",
        reply.text()
    );
    assert_eq!(error_of(&reply), "textsearch.query_timeout");
    assert!(r.index.status().query_timeouts >= 1);
    // A rig with a normal limit over the same kind of data answers.
    let r = rig_with(TextSearchLimits::default(), 1_200).await;
    let reply = r
        .post(&r.station.viewer, TEXT_SEARCH_QUERY_PATH, &slow)
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(r.index.status().queries >= 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_searches_are_limited_for_a_user_with_their_own_code() {
    let limits = TextSearchLimits {
        per_user: 0,
        ..TextSearchLimits::default()
    };
    let r = rig_with(limits, 0).await;
    let reply = r
        .post(
            &r.station.viewer,
            TEXT_SEARCH_QUERY_PATH,
            &json!({"source": "dcs"}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(error_of(&reply), "textsearch.too_many_queries");
    assert!(reply.headers.contains_key(header::RETRY_AFTER));
    let reply = call(
        &r.station.app,
        Method::GET,
        "/api/v1/text-search/dcs/1",
        None,
        Some(&r.station.viewer),
    )
    .await;
    assert_eq!(error_of(&reply), "textsearch.too_many_queries");
}

// ---- Pages, order, totals. ----

#[tokio::test(flavor = "multi_thread")]
async fn pages_sort_and_totals_agree_across_the_database_and_the_buffer() {
    let r = rig().await;
    let mut seen = Vec::new();
    let mut page = 1;
    loop {
        let answer = r
            .query(
                &json!({"source": "bulletins", "page": page, "pageSize": 7, "includeTotal": true,
                           "sort": [{"field": "received_at", "direction": "desc"}],
                           "columns": ["received_at", "station"]}),
            )
            .await;
        assert_eq!(answer["total"], BULLETINS);
        assert_eq!(answer["totalApproximate"], false);
        assert_eq!(answer["page"], page);
        assert_eq!(answer["pageSize"], 7);
        let rows = answer["rows"].as_array().unwrap();
        seen.extend(rows.iter().map(|row| row["id"].as_i64().unwrap()));
        if !answer["hasMore"].as_bool().unwrap() {
            break;
        }
        assert_eq!(rows.len(), 7);
        page += 1;
    }
    assert_eq!(page, 6);
    // Newest first over both halves, every record once.
    assert_eq!(seen.len(), BULLETINS as usize);
    let mut unique = seen.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), BULLETINS as usize);
    // By the time column: descending means the last received first.
    let first = r
        .query(
            &json!({"source": "bulletins", "pageSize": 1, "columns": ["received_at"],
                       "sort": [{"field": "received_at", "direction": "desc"}]}),
        )
        .await;
    assert_eq!(
        first["rows"][0]["values"]["received_at"],
        "2023-11-14T22:13:59.000Z"
    );
    // Two sort keys.
    let answer = r
        .query(
            &json!({"source": "bulletins", "pageSize": 500, "columns": ["station", "received_at"],
                       "sort": [{"field": "station", "direction": "asc"},
                                {"field": "received_at", "direction": "desc"}]}),
        )
        .await;
    let rows: Vec<(String, String)> = answer["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["values"]["station"].as_str().unwrap().to_owned(),
                r["values"]["received_at"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    let mut sorted = rows.clone();
    sorted.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    assert_eq!(rows, sorted);
    // The columns of the answer are the columns asked for, in that order, and only them.
    assert_eq!(
        answer["columns"],
        json!([
        {"key": "station", "type": "text"}, {"key": "received_at", "type": "datetime"}])
    );
    assert_eq!(answer["rows"][0]["values"].as_object().unwrap().len(), 2);
    // Without the total there is none, and that is not an approximation.
    let answer = r
        .query(&json!({"source": "bulletins", "pageSize": 5}))
        .await;
    assert!(answer["total"].is_null());
    assert_eq!(answer["totalApproximate"], false);
    assert!(answer["elapsedMs"].is_u64());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_total_that_takes_too_long_is_approximate() {
    let limits = TextSearchLimits {
        count_timeout: Duration::ZERO,
        ..TextSearchLimits::default()
    };
    let r = rig_with(limits, 1_200).await;
    let answer = r
        .query(
            &json!({"source": "bulletins", "pageSize": 3, "includeTotal": true,
                       "filter": cond("station", "equals", json!("KSEA"))}),
        )
        .await;
    assert!(answer["total"].is_null());
    assert_eq!(answer["totalApproximate"], true);
    assert!(answer["sourceRows"].is_u64());
    // The page itself is there.
    assert_eq!(answer["rows"].as_array().unwrap().len(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cell_of_text_is_cut_in_the_table_and_whole_in_the_record() {
    let r = rig().await;
    let (mut record, _) = bulletin(500);
    record.checksum = format!("{:064x}", 500);
    let long = format!("{} END", "word ".repeat(200));
    r.index.push_bulletin(record, long.as_bytes());
    let answer = r
        .query(
            &json!({"source": "bulletins", "columns": ["station", "text"], "pageSize": 1,
                       "filter": cond("text", "contains", json!("END"))}),
        )
        .await;
    let row = &answer["rows"][0];
    assert_eq!(row["cut"], json!(["text"]));
    assert_eq!(row["values"]["text"].as_str().unwrap().chars().count(), 300);
    let id = row["id"].as_i64().unwrap();
    let reply = call(
        &r.station.app,
        Method::GET,
        &format!("/api/v1/text-search/bulletins/{id}"),
        None,
        Some(&r.station.viewer),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let record = parse(&reply);
    assert_eq!(record["fields"]["text"], long);
    assert_eq!(record["fields"]["station"], station_of(500));
    assert_eq!(record["id"], id);
    assert!(
        record["fields"]["received_at"]
            .as_str()
            .unwrap()
            .ends_with('Z')
    );
    // A bulletin of the fixture that has a stored file says which, and one without says nothing.
    let with_file = r.ids(&json!({"source": "bulletins", "filter": cond("file_id", "not_empty", Value::Null), "pageSize": 1})).await[0];
    let reply = call(
        &r.station.app,
        Method::GET,
        &format!("/api/v1/text-search/bulletins/{with_file}"),
        None,
        Some(&r.station.viewer),
    )
    .await;
    assert!(parse(&reply)["fileId"].is_string());
    // Unknown record, bad identifier, bad source.
    for (path, status, code) in [
        (
            "/api/v1/text-search/bulletins/999999",
            StatusCode::NOT_FOUND,
            "textsearch.not_found",
        ),
        (
            "/api/v1/text-search/bulletins/abc",
            StatusCode::BAD_REQUEST,
            "textsearch.invalid_identifier",
        ),
        (
            "/api/v1/text-search/bulletins/0",
            StatusCode::BAD_REQUEST,
            "textsearch.invalid_identifier",
        ),
        (
            "/api/v1/text-search/metar/1",
            StatusCode::BAD_REQUEST,
            "textsearch.unknown_source",
        ),
    ] {
        let reply = call(
            &r.station.app,
            Method::GET,
            path,
            None,
            Some(&r.station.viewer),
        )
        .await;
        assert_eq!(reply.status, status, "{path}");
        assert_eq!(error_of(&reply), code, "{path}");
    }
}

// ---- Saved filters. ----

fn saved(name: &str, station: &str) -> Value {
    json!({"name": name, "source": "bulletins",
           "filter": group("and", vec![cond("station", "equals", json!(station))]),
           "columns": ["station", "text"], "sort": [{"field": "received_at", "direction": "desc"}],
           "pageSize": 25})
}

#[tokio::test(flavor = "multi_thread")]
async fn saved_filters_belong_to_their_user_with_unique_names_and_limits() {
    let r = rig().await;
    let s = &r.station;
    let reply = r
        .post(
            &s.viewer,
            TEXT_SEARCH_FILTERS_PATH,
            &saved("Seattle", "KSEA"),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.text());
    let mine = parse(&reply);
    let id = mine["id"].as_i64().unwrap();
    assert_eq!(mine["name"], "Seattle");
    assert_eq!(mine["source"], "bulletins");
    assert_eq!(mine["definition"]["columns"], json!(["station", "text"]));
    assert_eq!(mine["definition"]["pageSize"], 25);
    assert_eq!(mine["definition"]["filter"]["children"][0]["value"], "KSEA");
    // The same name again is a conflict; another user may use it.
    let reply = r
        .post(
            &s.viewer,
            TEXT_SEARCH_FILTERS_PATH,
            &saved("Seattle", "KPDX"),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(error_of(&reply), "textsearch.filter_name_taken");
    let reply = r
        .post(
            &s.operator,
            TEXT_SEARCH_FILTERS_PATH,
            &saved("Seattle", "KPDX"),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let theirs = parse(&reply)["id"].as_i64().unwrap();
    // Each sees only their own.
    let list = |cookie: String| {
        let app = s.app.clone();
        async move {
            let reply = call(
                &app,
                Method::GET,
                TEXT_SEARCH_FILTERS_PATH,
                None,
                Some(&cookie),
            )
            .await;
            assert_eq!(reply.status, StatusCode::OK);
            parse(&reply)["filters"].as_array().unwrap().clone()
        }
    };
    let viewer_list = list(s.viewer.clone()).await;
    assert_eq!(viewer_list.len(), 1);
    assert_eq!(viewer_list[0]["id"], id);
    assert_eq!(list(s.admin.clone()).await.len(), 0);
    // Another user's identifier is 404 for read, replace and delete, and nothing changes.
    let other_path = format!("{TEXT_SEARCH_FILTERS_PATH}/{theirs}");
    for method in [Method::GET, Method::PUT, Method::DELETE] {
        let body = (method == Method::PUT).then(|| saved("stolen", "KSEA").to_string());
        let reply = call(&s.app, method.clone(), &other_path, body, Some(&s.viewer)).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{method}");
        assert_eq!(error_of(&reply), "textsearch.not_found");
    }
    assert_eq!(list(s.operator.clone()).await[0]["name"], "Seattle");
    // Replace keeps the identifier.
    let own_path = format!("{TEXT_SEARCH_FILTERS_PATH}/{id}");
    let reply = call(
        &s.app,
        Method::PUT,
        &own_path,
        Some(saved("Portland", "KPDX").to_string()),
        Some(&s.viewer),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let replaced = parse(&reply);
    assert_eq!(
        (
            replaced["id"].as_i64().unwrap(),
            replaced["name"].as_str().unwrap()
        ),
        (id, "Portland")
    );
    let reply = call(&s.app, Method::GET, &own_path, None, Some(&s.viewer)).await;
    assert_eq!(
        parse(&reply)["definition"]["filter"]["children"][0]["value"],
        "KPDX"
    );
    // A filter is validated like a query when it is saved.
    let mut bad = saved("Bad", "KSEA");
    bad["filter"] = cond("nope", "equals", json!("x"));
    let reply = r.post(&s.viewer, TEXT_SEARCH_FILTERS_PATH, &bad).await;
    assert_eq!(error_of(&reply), "textsearch.unknown_field");
    let mut bad = saved("Bad", "KSEA");
    bad["pageSize"] = json!(0);
    assert_eq!(
        error_of(&r.post(&s.viewer, TEXT_SEARCH_FILTERS_PATH, &bad).await),
        "textsearch.invalid_page"
    );
    // The name is a name, whatever it holds; an empty or long one is refused.
    let odd = "x'; DROP TABLE text_search_filters; --";
    let reply = r
        .post(&s.viewer, TEXT_SEARCH_FILTERS_PATH, &saved(odd, "KSEA"))
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    assert_eq!(parse(&reply)["name"], odd);
    for name in ["", "   ", "a\nb"] {
        let reply = r
            .post(&s.viewer, TEXT_SEARCH_FILTERS_PATH, &saved(name, "KSEA"))
            .await;
        assert_eq!(error_of(&reply), "textsearch.invalid_name", "{name:?}");
    }
    let reply = r
        .post(
            &s.viewer,
            TEXT_SEARCH_FILTERS_PATH,
            &saved(&"n".repeat(81), "KSEA"),
        )
        .await;
    assert_eq!(error_of(&reply), "textsearch.invalid_name");
    assert_eq!(list(s.viewer.clone()).await.len(), 2);
    // Delete.
    let reply = call(&s.app, Method::DELETE, &own_path, None, Some(&s.viewer)).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    let reply = call(&s.app, Method::DELETE, &own_path, None, Some(&s.viewer)).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    // At most fifty for a user.
    for i in 0..49 {
        let reply = r
            .post(
                &s.admin,
                TEXT_SEARCH_FILTERS_PATH,
                &saved(&format!("f{i}"), "KSEA"),
            )
            .await;
        assert_eq!(reply.status, StatusCode::CREATED, "{i}");
    }
    let reply = r
        .post(&s.admin, TEXT_SEARCH_FILTERS_PATH, &saved("f49", "KSEA"))
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let reply = r
        .post(&s.admin, TEXT_SEARCH_FILTERS_PATH, &saved("f50", "KSEA"))
        .await;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(error_of(&reply), "textsearch.filter_limit");
    // A definition over 64 KB is refused (a list of values, each valid, that adds up).
    let big_values: Vec<String> = (0..200).map(|i| format!("{i:0>400}")).collect();
    let mut big = saved("big", "KSEA");
    big["filter"] = group(
        "and",
        (0..3)
            .map(|_| cond_values("station", "in", json!(big_values)))
            .collect(),
    );
    let reply = r.post(&s.operator, TEXT_SEARCH_FILTERS_PATH, &big).await;
    assert!(
        matches!(
            error_of(&reply).as_str(),
            "textsearch.definition_too_large" | "textsearch.value_too_long"
        ) || reply.status == StatusCode::PAYLOAD_TOO_LARGE,
        "{}",
        reply.text()
    );
}

// ---- Export. ----

/// The rows of a CSV (RFC 4180): fields in quotes may hold commas, quotes and line breaks.
fn csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            (true, '"') => quoted = false,
            (true, c) => field.push(c),
            (false, '"') => quoted = true,
            (false, ',') => row.push(std::mem::take(&mut field)),
            (false, '\r') => {}
            (false, '\n') => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            (false, c) => field.push(c),
        }
    }
    rows
}

#[tokio::test(flavor = "multi_thread")]
async fn the_export_holds_what_the_query_returns_in_csv_and_in_json() {
    let r = rig().await;
    let search = json!({
        "source": "bulletins",
        "filter": group("or", vec![
            cond("station", "equals", json!("KSEA")),
            cond("text", "contains", json!("formula-like")),
            cond("text", "contains", json!("DROP\u{20}TABLE")),
        ]),
        "columns": ["station", "received_at", "size", "truncated", "file_id", "text"],
        "sort": [{"field": "received_at", "direction": "asc"}],
    });
    let mut query = search.clone();
    query["pageSize"] = json!(500);
    let answer = r.query(&query).await;
    let rows = answer["rows"].as_array().unwrap();
    assert!(rows.len() > 5);
    // CSV.
    let mut body = search.clone();
    body["format"] = json!("csv");
    let reply = r
        .post(&r.station.operator, TEXT_SEARCH_EXPORT_PATH, &body)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(
        reply.headers[header::CONTENT_TYPE],
        "text/csv; charset=utf-8"
    );
    assert!(
        reply.headers[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .contains("swr-text-bulletins-")
    );
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(
        reply.headers["x-export-total"],
        rows.len().to_string().as_str()
    );
    assert_eq!(
        reply.headers["x-export-rows"],
        rows.len().to_string().as_str()
    );
    assert_eq!(reply.headers["x-export-truncated"], "false");
    assert_eq!(
        reply.headers["x-export-format"],
        "swr.text-bulletins; version=1"
    );
    let table = csv_rows(&reply.text());
    assert_eq!(
        table[0],
        [
            "station",
            "received_at",
            "size",
            "truncated",
            "file_id",
            "text"
        ]
    );
    assert_eq!(table.len(), rows.len() + 1);
    for (line, row) in table[1..].iter().zip(rows) {
        let values = &row["values"];
        assert_eq!(line[0], values["station"].as_str().unwrap());
        assert_eq!(line[1], values["received_at"].as_str().unwrap());
        assert_eq!(line[2], values["size"].to_string());
        assert_eq!(line[3], values["truncated"].to_string());
        assert_eq!(line[4], values["file_id"].as_str().unwrap_or(""));
    }
    // The formula guard: a text that starts with `=` is written with an apostrophe; the full
    // text is exported, not the cell of the table.
    let formula = table[1..]
        .iter()
        .find(|l| l[5].contains("formula-like"))
        .unwrap();
    assert!(formula[5].starts_with("'=1+1"), "{}", formula[5]);
    let attack = table[1..]
        .iter()
        .find(|l| l[5].contains("DROP\u{20}TABLE"))
        .unwrap();
    assert!(
        attack[5].starts_with("'; DROP TABLE") || attack[5].starts_with("'';"),
        "{}",
        attack[5]
    );
    // JSON.
    let mut body = search;
    body["format"] = json!("json");
    let reply = r
        .post(&r.station.operator, TEXT_SEARCH_EXPORT_PATH, &body)
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.headers[header::CONTENT_TYPE], "application/json");
    let document = parse(&reply);
    assert_eq!(document["format"], "swr.text-bulletins");
    assert_eq!(document["version"], 1);
    assert_eq!(document["total"], rows.len());
    assert_eq!(document["truncated"], false);
    let items = document["items"].as_array().unwrap();
    assert_eq!(items.len(), rows.len());
    for (item, row) in items.iter().zip(rows) {
        assert_eq!(item["station"], row["values"]["station"]);
        assert_eq!(item["received_at"], row["values"]["received_at"]);
        assert_eq!(item["size"], row["values"]["size"]);
        assert_eq!(item["truncated"], row["values"]["truncated"]);
        assert_eq!(item["file_id"], row["values"]["file_id"]);
    }
    // JSON keeps the text as it is.
    assert!(
        items
            .iter()
            .any(|i| i["text"].as_str() == Some("=1+1 formula-like weather text"))
    );
    // A DCS export has its own table name and the decimals and nulls of the source.
    let reply = r
        .post(
            &r.station.admin,
            TEXT_SEARCH_EXPORT_PATH,
            &json!({"source": "dcs", "format": "json", "columns": ["address", "signal_dbm"],
                    "sort": [{"field": "channel", "direction": "asc"}]}),
        )
        .await;
    let document = parse(&reply);
    assert_eq!(document["format"], "swr.text-dcs");
    assert_eq!(document["items"].as_array().unwrap().len(), DCS as usize);
    assert_eq!(document["items"][0]["signal_dbm"], -80.0);
    assert!(document["items"][1]["signal_dbm"].is_null());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_export_is_audited_needs_the_export_permission_and_refuses_what_it_should() {
    let r = rig().await;
    let body = json!({"source": "dcs", "format": "csv"});
    // A viewer reads the text but does not export it; an operator and an administrator may.
    let reply = r
        .post(&r.station.viewer, TEXT_SEARCH_EXPORT_PATH, &body)
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let reply = r
        .post(
            &r.station.viewer,
            TEXT_SEARCH_QUERY_PATH,
            &json!({"source": "dcs"}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let reply = r
        .post(&r.station.operator, TEXT_SEARCH_EXPORT_PATH, &body)
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let reply = r
        .post(&r.station.admin, TEXT_SEARCH_EXPORT_PATH, &body)
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    // The audit entry names the user, the source and the format, never the text.
    let logs = logging();
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let entries = format!("{:?}", logs.handle.buffer().latest(500));
        if entries.contains("a text search export started")
            && entries.contains("a text search export finished")
        {
            assert!(entries.contains("operator"));
            assert!(
                !entries.contains("C0FFEE0"),
                "the text of a record is in the log"
            );
            break;
        }
        assert!(Instant::now() < deadline, "no audit entry");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Refusals.
    for (body, code) in [
        (
            json!({"source": "dcs", "format": "xlsx"}),
            "textsearch.invalid_format",
        ),
        (
            json!({"source": "dcs", "format": "netcdf"}),
            "textsearch.invalid_format",
        ),
        (
            json!({"source": "dcs", "format": "csv", "columns": ["nope"]}),
            "textsearch.unknown_field",
        ),
        (
            json!({"source": "dcs", "format": "csv", "filter": cond("nope", "equals", json!(1))}),
            "textsearch.unknown_field",
        ),
        (
            json!({"source": "other", "format": "csv"}),
            "textsearch.unknown_source",
        ),
    ] {
        let reply = r
            .post(&r.station.operator, TEXT_SEARCH_EXPORT_PATH, &body)
            .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(error_of(&reply), code, "{body}");
    }
    let reply = r
        .post(
            &r.station.operator,
            TEXT_SEARCH_EXPORT_PATH,
            &json!({"source": "dcs"}),
        )
        .await;
    assert_eq!(error_of(&reply), "api.malformed_body");
}

#[tokio::test(flavor = "multi_thread")]
async fn exports_at_once_are_limited_with_their_own_code() {
    let limits = TextSearchLimits {
        exports: 0,
        ..TextSearchLimits::default()
    };
    let r = rig_with(limits, 0).await;
    let reply = r
        .post(
            &r.station.operator,
            TEXT_SEARCH_EXPORT_PATH,
            &json!({"source": "dcs", "format": "csv"}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(error_of(&reply), "textsearch.too_many_exports");
    assert!(reply.headers.contains_key(header::RETRY_AFTER));
}

// ---- Who may reach what. ----

#[tokio::test(flavor = "multi_thread")]
async fn each_route_by_role_and_an_api_token_never_reaches_them() {
    let r = rig().await;
    let s = &r.station;
    let routes: Vec<(Method, String, Option<Value>, Role)> = vec![
        (
            Method::GET,
            TEXT_SEARCH_CATALOG_PATH.to_owned(),
            None,
            Role::Viewer,
        ),
        (
            Method::POST,
            TEXT_SEARCH_QUERY_PATH.to_owned(),
            Some(json!({"source": "dcs"})),
            Role::Viewer,
        ),
        (
            Method::GET,
            "/api/v1/text-search/dcs/1".to_owned(),
            None,
            Role::Viewer,
        ),
        (
            Method::GET,
            TEXT_SEARCH_FILTERS_PATH.to_owned(),
            None,
            Role::Viewer,
        ),
        (
            Method::POST,
            TEXT_SEARCH_FILTERS_PATH.to_owned(),
            Some(saved("n", "KSEA")),
            Role::Viewer,
        ),
        (
            Method::GET,
            format!("{TEXT_SEARCH_FILTERS_PATH}/1"),
            None,
            Role::Viewer,
        ),
        (
            Method::PUT,
            format!("{TEXT_SEARCH_FILTERS_PATH}/1"),
            Some(saved("n", "KSEA")),
            Role::Viewer,
        ),
        (
            Method::DELETE,
            format!("{TEXT_SEARCH_FILTERS_PATH}/1"),
            None,
            Role::Viewer,
        ),
        (
            Method::POST,
            TEXT_SEARCH_EXPORT_PATH.to_owned(),
            Some(json!({"source": "dcs", "format": "csv"})),
            Role::Operator,
        ),
    ];
    for (method, path, body, lowest) in &routes {
        // No session.
        let reply = call(
            &s.app,
            method.clone(),
            path,
            body.as_ref().map(Value::to_string),
            None,
        )
        .await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{method} {path}");
        for (role, cookie) in [
            (Role::Viewer, &s.viewer),
            (Role::Operator, &s.operator),
            (Role::Admin, &s.admin),
        ] {
            let reply = call(
                &s.app,
                method.clone(),
                path,
                body.as_ref().map(Value::to_string),
                Some(cookie),
            )
            .await;
            let allowed = role as u8 >= *lowest as u8;
            if allowed {
                assert_ne!(
                    reply.status,
                    StatusCode::FORBIDDEN,
                    "{role:?} {method} {path}"
                );
                assert_ne!(
                    reply.status,
                    StatusCode::UNAUTHORIZED,
                    "{role:?} {method} {path}"
                );
            } else {
                assert_eq!(
                    reply.status,
                    StatusCode::FORBIDDEN,
                    "{role:?} {method} {path}"
                );
            }
        }
    }
    // A token, whatever its scopes, is not a session: none of the routes opens to it.
    let owner = s
        .auth
        .create_user("tokenowner", Role::Admin, Password::new(PASSWORD.into()))
        .await
        .unwrap();
    let token = s
        .auth
        .create_api_token(
            owner.id,
            Password::new(PASSWORD.into()),
            NewToken {
                name: "all".to_owned(),
                scopes: vec!["receptions:read".to_owned(), "products:read".to_owned()],
                expires_in_days: None,
            },
        )
        .await
        .unwrap()
        .token
        .expose()
        .to_owned();
    for (method, path, body, _) in &routes {
        let mut request = axum::http::Request::builder()
            .method(method.clone())
            .uri(path)
            .header(header::HOST, "localhost:8790")
            .header(header::AUTHORIZATION, format!("Bearer {token}"));
        if *method != Method::GET {
            request = request
                .header(header::ORIGIN, common::ORIGIN)
                .header(header::CONTENT_TYPE, "application/json");
        }
        let body = body.as_ref().map_or_else(axum::body::Body::empty, |b| {
            axum::body::Body::from(b.to_string())
        });
        let response = tower::ServiceExt::oneshot(s.app.clone(), request.body(body).unwrap())
            .await
            .unwrap();
        assert!(
            response.status().is_client_error(),
            "a token opened {method} {path}: {}",
            response.status()
        );
    }
    let _ = Arc::new(());
}
