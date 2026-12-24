// SPDX-License-Identifier: GPL-3.0-or-later

//! The public gallery search (task 393, ADR-036 amendment of 2026-12-23): a visitor combines
//! conditions with `AND`/`OR` groups over the published images and animations.
//!
//! `POST /api/v1/public/gallery/search` takes a bounded JSON body (a `POST` keeps the filter out of
//! logs and caches and bounds it by the body size). One validator turns the body into the index
//! filter after the allow-list of fields, the operators of each type and the bounds; the filter is
//! then combined by `AND` with the published-set conditions of [`published_query`] (selectors, completion,
//! age window), so no condition can reach an unpublished product. Every value is a bound
//! parameter. Any failure of validation is one generic `400 public.invalid_search` naming the path
//! of the offending node and nothing else.

use std::time::{Duration, SystemTime};

use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;
use swr_config::PublicSelector;
use swr_core::{ErrorClass, FieldError};
use swr_storage::index::{self, IndexFilter, IndexLeaf};

use super::{bodies, index_selector, published, published_query};
use crate::products::{database_failure, services, time_of};
use crate::response::{ApiFailure, json_response};
use crate::system::ApiContext;

/// The route.
pub const PUBLIC_GALLERY_SEARCH_PATH: &str = "/api/v1/public/gallery/search";

/// The largest body, in octets.
pub const MAX_BODY_BYTES: usize = 8 * 1024;
/// The deepest nesting of groups (the root group is depth 1).
pub const MAX_DEPTH: usize = 3;
/// The most conditions in a filter.
pub const MAX_CONDITIONS: usize = 12;
/// The most values of one `in`.
pub const MAX_IN_VALUES: usize = 20;
/// The largest page.
pub const MAX_PAGE_SIZE: u32 = 60;
/// The default page.
pub const DEFAULT_PAGE_SIZE: u32 = 24;
/// How many results a search can reach.
pub const MAX_REACHABLE: u64 = 1000;
/// The shortest text of `contains`, in characters.
pub const MIN_CONTAINS_CHARS: usize = 2;
/// The longest value, in octets.
pub const MAX_VALUE_BYTES: usize = 128;
/// How long a query may run.
const QUERY_TIMEOUT: Duration = Duration::from_secs(5);

/// Fields of the public catalog with the operators each takes. The one allow-list.
pub const FIELDS: &[(&str, &[&str])] = &[
    ("kind", &["eq", "in"]),
    ("product", &["eq", "in"]),
    ("satellite", &["eq", "in"]),
    ("channel", &["eq", "in"]),
    ("region", &["eq", "in"]),
    ("rule", &["eq", "in"]),
    ("time", &["between"]),
    ("title", &["contains"]),
];

/// The kinds of product a visitor can pick.
pub const KINDS: &[&str] = &["image", "animation"];

/// The public field catalog and the bounds, as the description of the gallery serves them.
pub(super) fn catalog() -> Value {
    serde_json::json!({
        "fields": FIELDS.iter().map(|(field, operators)| {
            let mut entry = serde_json::json!({"field": field, "operators": operators});
            if *field == "kind" {
                entry["values"] = serde_json::json!(KINDS);
            }
            entry
        }).collect::<Vec<_>>(),
        "limits": {
            "maxDepth": MAX_DEPTH,
            "maxConditions": MAX_CONDITIONS,
            "maxInValues": MAX_IN_VALUES,
            "maxPageSize": MAX_PAGE_SIZE,
            "defaultPageSize": DEFAULT_PAGE_SIZE,
            "maxResults": MAX_REACHABLE,
            "minContainsChars": MIN_CONTAINS_CHARS,
            "maxValueBytes": MAX_VALUE_BYTES,
            "maxBodyBytes": MAX_BODY_BYTES,
        },
    })
}

/// What is wrong, as the answer says it.
#[derive(Debug, PartialEq, Eq)]
pub enum SearchError {
    /// Not a valid search; the path of the offending node.
    Invalid(String),
    /// A page past what a search reaches.
    TooDeep,
}

fn bad<T>(path: &str) -> Result<T, SearchError> {
    Err(SearchError::Invalid(path.to_owned()))
}

/// A parsed search.
#[derive(Debug, PartialEq, Eq)]
pub struct Search {
    /// The visitor's filter; `None`: no condition.
    pub filter: Option<IndexFilter>,
    /// Newest first.
    pub newest_first: bool,
    /// Rows to skip.
    pub offset: u64,
    /// Rows of the page, trimmed to what is reachable.
    pub limit: u32,
    /// The page, from 1.
    pub page: u32,
    /// The page size asked.
    pub page_size: u32,
}

/// A plain value: 1 to 128 octets, no control character, no edge blanks.
fn plain(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_VALUE_BYTES
        && value.trim() == value
        && !value.chars().any(char::is_control)
}

fn plain_values(value: &Value, operator: &str, path: &str) -> Result<Vec<String>, SearchError> {
    let path = format!("{path}.value");
    match (operator, value) {
        ("eq", Value::String(text)) if plain(text) => Ok(vec![text.clone()]),
        ("in", Value::Array(items)) if !items.is_empty() && items.len() <= MAX_IN_VALUES => items
            .iter()
            .map(|item| match item {
                Value::String(text) if plain(text) => Ok(text.clone()),
                _ => bad(&path),
            })
            .collect(),
        _ => bad(&path),
    }
}

/// A time bound: `null` or an RFC 3339 UTC time.
fn bound(value: &Value) -> Result<Option<SystemTime>, ()> {
    match value {
        Value::Null => Ok(None),
        Value::String(text) => time_of(text).map(Some).ok_or(()),
        _ => Err(()),
    }
}

fn condition(
    object: &serde_json::Map<String, Value>,
    selectors: &[PublicSelector],
    path: &str,
) -> Result<IndexFilter, SearchError> {
    if object
        .keys()
        .any(|k| !matches!(k.as_str(), "field" | "operator" | "value"))
    {
        return bad(path);
    }
    let Some(Value::String(field)) = object.get("field") else {
        return bad(&format!("{path}.field"));
    };
    let Some((_, operators)) = FIELDS.iter().find(|(name, _)| name == field) else {
        return bad(&format!("{path}.field"));
    };
    let Some(Value::String(operator)) = object.get("operator") else {
        return bad(&format!("{path}.operator"));
    };
    if !operators.contains(&operator.as_str()) {
        return bad(&format!("{path}.operator"));
    }
    let value = object.get("value").unwrap_or(&Value::Null);
    let leaf = match field.as_str() {
        "satellite" => IndexLeaf::Satellite(plain_values(value, operator, path)?),
        "channel" => IndexLeaf::Channel(plain_values(value, operator, path)?),
        "region" => IndexLeaf::Region(plain_values(value, operator, path)?),
        "rule" => IndexLeaf::Rule(plain_values(value, operator, path)?),
        "kind" => {
            let kinds = plain_values(value, operator, path)?;
            if kinds.iter().any(|k| !KINDS.contains(&k.as_str())) {
                return bad(&format!("{path}.value"));
            }
            let animation = swr_image::animation::KIND.to_owned();
            let leaf = |kind: &str| {
                IndexFilter::Leaf(if kind == "animation" {
                    IndexLeaf::ProductType(vec![animation.clone()])
                } else {
                    IndexLeaf::NotProductType(vec![animation.clone()])
                })
            };
            return Ok(IndexFilter::Any(kinds.iter().map(|k| leaf(k)).collect()));
        }
        "product" => {
            let mut chosen = Vec::new();
            for key in plain_values(value, operator, path)? {
                // Only a selector the administrator published: anything else matches nothing.
                match PublicSelector::parse(&key).filter(|s| selectors.contains(s)) {
                    Some(selector) => chosen.push(index_selector(&selector)),
                    None => return bad(&format!("{path}.value")),
                }
            }
            IndexLeaf::Selection(chosen)
        }
        "title" => match value {
            Value::String(text)
                if text.len() <= MAX_VALUE_BYTES
                    && text.trim().chars().count() >= MIN_CONTAINS_CHARS
                    && !text.chars().any(char::is_control) =>
            {
                IndexLeaf::TitleContains(text.trim().to_owned())
            }
            _ => return bad(&format!("{path}.value")),
        },
        "time" => {
            let range = match value {
                Value::Array(pair) if pair.len() == 2 => {
                    bound(&pair[0]).and_then(|a| Ok((a, bound(&pair[1])?)))
                }
                _ => Err(()),
            };
            match range {
                Ok((from, before)) if from.is_some() || before.is_some() => {
                    IndexLeaf::Time { from, before }
                }
                _ => return bad(&format!("{path}.value")),
            }
        }
        _ => return bad(&format!("{path}.field")),
    };
    Ok(IndexFilter::Leaf(leaf))
}

/// Walks a node: a group (`op`, `children`) or a condition.
fn node(
    value: &Value,
    selectors: &[PublicSelector],
    path: &str,
    depth: usize,
    conditions: &mut usize,
) -> Result<IndexFilter, SearchError> {
    let Value::Object(object) = value else {
        return bad(path);
    };
    if !object.contains_key("op") && !object.contains_key("children") {
        *conditions += 1;
        if *conditions > MAX_CONDITIONS {
            return bad(path);
        }
        return condition(object, selectors, path);
    }
    if depth > MAX_DEPTH {
        return bad(path);
    }
    if object
        .keys()
        .any(|k| !matches!(k.as_str(), "op" | "children"))
    {
        return bad(path);
    }
    let all = match object.get("op") {
        Some(Value::String(op)) if op == "and" => true,
        Some(Value::String(op)) if op == "or" => false,
        _ => return bad(&format!("{path}.op")),
    };
    let Some(Value::Array(children)) = object.get("children") else {
        return bad(&format!("{path}.children"));
    };
    if children.len() > MAX_CONDITIONS {
        return bad(&format!("{path}.children"));
    }
    let mut parsed = Vec::with_capacity(children.len());
    for (index, child) in children.iter().enumerate() {
        parsed.push(node(
            child,
            selectors,
            &format!("{path}.children[{index}]"),
            depth + 1,
            conditions,
        )?);
    }
    Ok(if all {
        IndexFilter::All(parsed)
    } else {
        IndexFilter::Any(parsed)
    })
}

/// Validates a body against the published selectors. Never panics, whatever the input.
///
/// # Errors
///
/// [`SearchError::Invalid`] with the path of the offending node, [`SearchError::TooDeep`] for a
/// page past [`MAX_REACHABLE`].
pub fn parse(body: &[u8], selectors: &[PublicSelector]) -> Result<Search, SearchError> {
    if body.len() > MAX_BODY_BYTES {
        return bad("body");
    }
    let Ok(Value::Object(root)) = serde_json::from_slice::<Value>(body) else {
        return bad("body");
    };
    if let Some(key) = root
        .keys()
        .find(|k| !matches!(k.as_str(), "filter" | "sort" | "page" | "pageSize"))
    {
        return bad(key);
    }
    let filter = match root.get("filter") {
        None | Some(Value::Null) => None,
        Some(value) => Some(node(value, selectors, "filter", 1, &mut 0)?),
    };
    let newest_first = match root.get("sort") {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) if s == "newest" => true,
        Some(Value::String(s)) if s == "oldest" => false,
        _ => return bad("sort"),
    };
    let number = |name: &str, default: u32, max: u32| -> Result<u32, SearchError> {
        match root.get(name) {
            None | Some(Value::Null) => Ok(default),
            Some(Value::Number(n)) => n
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| (1..=max).contains(n))
                .ok_or_else(|| SearchError::Invalid(name.to_owned())),
            _ => bad(name),
        }
    };
    let page_size = number("pageSize", DEFAULT_PAGE_SIZE, MAX_PAGE_SIZE)?;
    // A page number past the reachable window is `TooDeep`, not a syntax problem.
    let page = match root.get("page") {
        None | Some(Value::Null) => 1,
        Some(Value::Number(n)) => match n.as_u64() {
            Some(0) | None => return bad("page"),
            Some(n) => u32::try_from(n.min(u64::from(u32::MAX))).unwrap_or(u32::MAX),
        },
        _ => return bad("page"),
    };
    let offset = u64::from(page - 1) * u64::from(page_size);
    if offset >= MAX_REACHABLE {
        return Err(SearchError::TooDeep);
    }
    let limit = u32::try_from(u64::from(page_size).min(MAX_REACHABLE - offset)).unwrap_or(1);
    Ok(Search {
        filter,
        newest_first,
        offset,
        limit,
        page,
        page_size,
    })
}

fn failure(error: &SearchError) -> ApiFailure {
    match error {
        SearchError::Invalid(path) => ApiFailure::from(
            swr_core::Error::new(
                "public",
                "public.invalid_search",
                ErrorClass::InvalidInput,
                "The search is not valid.",
            )
            .with_field(FieldError {
                field: path.clone(),
                code: "public.invalid_search",
                message: "This part of the search is not valid.".to_owned(),
            }),
        ),
        SearchError::TooDeep => ApiFailure::from(swr_core::Error::new(
            "public",
            "public.search_too_deep",
            ErrorClass::InvalidInput,
            "Narrow the search: a search reaches at most 1000 results.",
        )),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SearchBody {
    items: Vec<super::PublicProductBody>,
    total: u64,
    page: u32,
    page_size: u32,
    /// The next page, when there is one and it is reachable.
    next_page: Option<u32>,
}

/// `POST /api/v1/public/gallery/search`.
pub(crate) async fn search(
    State(context): State<ApiContext>,
    body: Bytes,
) -> Result<Response, ApiFailure> {
    let published = published(&context)?;
    let search = parse(&body, &published.selectors).map_err(|e| failure(&e))?;
    let now = SystemTime::now();
    let Some(mut query) = published_query(&published, None, now) else {
        return Ok(json_response(
            StatusCode::OK,
            &SearchBody {
                items: Vec::new(),
                total: 0,
                page: search.page,
                page_size: search.page_size,
                next_page: None,
            },
        ));
    };
    query.filter = search.filter;
    query.descending = search.newest_first;
    query.limit = search.limit;
    query.offset = search.offset;
    let services = services(&context)?;
    let page = tokio::time::timeout(QUERY_TIMEOUT, index::list(&services.database, &query))
        .await
        .map_err(|_| {
            ApiFailure::from(swr_core::Error::new(
                "public",
                "public.search_timeout",
                ErrorClass::TemporarilyUnavailable,
                "The search took too long; narrow it and try again.",
            ))
        })?
        .map_err(database_failure)?;
    let next = search.offset + u64::try_from(page.items.len()).unwrap_or(0);
    Ok(json_response(
        StatusCode::OK,
        &SearchBody {
            items: bodies(&published, &services.database, &page.items, now).await,
            total: page.total,
            page: search.page,
            page_size: search.page_size,
            next_page: (next < page.total.min(MAX_REACHABLE) && !page.items.is_empty())
                .then_some(search.page + 1),
        },
    ))
}

#[cfg(test)]
#[allow(
    clippy::cast_possible_truncation,
    clippy::items_after_statements,
    reason = "a test generator"
)]
mod tests {
    use super::*;
    use serde_json::json;

    fn selectors() -> Vec<PublicSelector> {
        vec![
            PublicSelector::Channel("13".to_owned()),
            PublicSelector::Animation("fc".to_owned()),
        ]
    }

    fn run(value: &Value) -> Result<Search, SearchError> {
        parse(value.to_string().as_bytes(), &selectors())
    }

    fn condition(n: usize) -> Value {
        json!({"field": "channel", "operator": "eq", "value": format!("c{n}")})
    }

    fn invalid(result: Result<Search, SearchError>) -> String {
        match result {
            Err(SearchError::Invalid(path)) => path,
            other => panic!("expected invalid, got {other:?}"),
        }
    }

    #[test]
    fn empty_search_is_the_whole_published_set() {
        let s = run(&json!({})).unwrap();
        assert_eq!(
            (s.filter, s.newest_first, s.offset, s.limit),
            (None, true, 0, 24)
        );
    }

    #[test]
    fn conditions_bound_at_the_limit_and_one_over() {
        let at =
            json!({"filter": {"op": "or", "children": (0..12).map(condition).collect::<Vec<_>>()}});
        assert!(run(&at).is_ok());
        let over =
            json!({"filter": {"op": "or", "children": (0..13).map(condition).collect::<Vec<_>>()}});
        assert!(run(&over).is_err());
        // 6 + 7 spread over two groups: the total counts, not each group.
        let split = json!({"filter": {"op": "and", "children": [
            {"op": "or", "children": (0..6).map(condition).collect::<Vec<_>>()},
            {"op": "or", "children": (0..7).map(condition).collect::<Vec<_>>()},
        ]}});
        assert!(run(&split).is_err());
    }

    #[test]
    fn depth_bound() {
        let leaf = condition(1);
        let g1 = json!({"op": "and", "children": [leaf]});
        let g2 = json!({"op": "or", "children": [g1.clone()]});
        let g3 = json!({"op": "and", "children": [g2.clone()]});
        assert!(run(&json!({"filter": g1})).is_ok());
        assert!(run(&json!({"filter": g2})).is_ok());
        assert!(run(&json!({"filter": g3.clone()})).is_ok());
        let g4 = json!({"op": "or", "children": [g3]});
        assert_eq!(
            invalid(run(&json!({"filter": g4}))),
            "filter.children[0].children[0].children[0]"
        );
    }

    #[test]
    fn values_and_operators() {
        let ok = |c: Value| run(&json!({"filter": c})).is_ok();
        let many = |n: usize| (0..n).map(|i| format!("v{i}")).collect::<Vec<_>>();
        assert!(ok(
            json!({"field": "channel", "operator": "in", "value": many(20)})
        ));
        assert!(!ok(
            json!({"field": "channel", "operator": "in", "value": many(21)})
        ));
        assert!(!ok(
            json!({"field": "channel", "operator": "in", "value": []})
        ));
        assert!(!ok(
            json!({"field": "channel", "operator": "eq", "value": "x".repeat(129)})
        ));
        assert!(ok(
            json!({"field": "channel", "operator": "eq", "value": "x".repeat(128)})
        ));
        assert!(!ok(
            json!({"field": "channel", "operator": "eq", "value": "a\nb"})
        ));
        assert!(!ok(
            json!({"field": "channel", "operator": "contains", "value": "ab"})
        ));
        assert!(!ok(
            json!({"field": "title", "operator": "eq", "value": "ab"})
        ));
        assert!(!ok(
            json!({"field": "title", "operator": "contains", "value": "a"})
        ));
        assert!(!ok(
            json!({"field": "title", "operator": "contains", "value": " a "})
        ));
        assert!(ok(
            json!({"field": "title", "operator": "contains", "value": "é€"})
        ));
        assert!(!ok(
            json!({"field": "path", "operator": "eq", "value": "x"})
        ));
        assert!(!ok(
            json!({"field": "kind", "operator": "eq", "value": "video"})
        ));
        assert!(ok(
            json!({"field": "kind", "operator": "in", "value": ["image", "animation"]})
        ));
        assert!(ok(
            json!({"field": "product", "operator": "eq", "value": "channel:13"})
        ));
        assert!(!ok(
            json!({"field": "product", "operator": "eq", "value": "channel:99"})
        ));
        assert!(!ok(
            json!({"field": "product", "operator": "eq", "value": "rule:fc"})
        ));
        assert!(ok(
            json!({"field": "time", "operator": "between", "value": ["2026-12-01T00:00:00Z", null]})
        ));
        assert!(!ok(
            json!({"field": "time", "operator": "between", "value": [null, null]})
        ));
        assert!(!ok(
            json!({"field": "time", "operator": "between", "value": ["yesterday", null]})
        ));
        assert!(!ok(
            json!({"field": "time", "operator": "eq", "value": "2026-12-01T00:00:00Z"})
        ));
        assert!(!ok(
            json!({"field": "channel", "operator": "eq", "value": "1", "extra": 1})
        ));
    }

    #[test]
    fn page_bounds() {
        assert!(run(&json!({"pageSize": 60})).is_ok());
        assert!(run(&json!({"pageSize": 61})).is_err());
        assert!(run(&json!({"pageSize": 0})).is_err());
        assert!(run(&json!({"page": 0})).is_err());
        assert!(run(&json!({"page": -1})).is_err());
        assert!(run(&json!({"sort": "relevance"})).is_err());
        assert!(run(&json!({"sort": "oldest"})).is_ok_and(|s| !s.newest_first));
        // 60 per page: page 17 starts at 960 and is trimmed to 40; page 18 is past 1000.
        let last = run(&json!({"pageSize": 60, "page": 17})).unwrap();
        assert_eq!((last.offset, last.limit), (960, 40));
        assert_eq!(
            run(&json!({"pageSize": 60, "page": 18})),
            Err(SearchError::TooDeep)
        );
        assert_eq!(
            run(&json!({"page": 4_000_000_000_u64})),
            Err(SearchError::TooDeep)
        );
        assert!(run(&json!({"unknown": 1})).is_err());
    }

    #[test]
    fn malformed_and_oversize_bodies() {
        let parse = |b: &[u8]| parse(b, &selectors());
        assert!(parse(b"").is_err());
        assert!(parse(b"[]").is_err());
        assert!(parse(b"{\"filter\": ").is_err());
        assert!(parse(b"\xff\xfe").is_err());
        let big = format!(
            "{{\"filter\": {{\"field\": \"title\", \"operator\": \"contains\", \"value\": \"{}\"}}}}",
            "x".repeat(9000)
        );
        assert_eq!(
            parse(big.as_bytes()),
            Err(SearchError::Invalid("body".to_owned()))
        );
    }

    /// A small deterministic generator of random trees: never panics, never beyond the bounds.
    #[test]
    fn random_trees_never_panic_or_exceed_bounds() {
        let mut state = 0x2545_F491_4F6C_DD1D_u64;
        let mut next = move |n: u64| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state % n
        };
        fn count(filter: &IndexFilter) -> (usize, usize) {
            match filter {
                IndexFilter::Leaf(_) => (0, 1),
                IndexFilter::All(c) | IndexFilter::Any(c) => c.iter().fold((1, 0), |(d, n), c| {
                    let (cd, cn) = count(c);
                    (d.max(cd + 1), n + cn)
                }),
            }
        }
        fn make(next: &mut impl FnMut(u64) -> u64, depth: u32) -> Value {
            match next(if depth > 5 { 2 } else { 4 }) {
                0 => {
                    let field = ["channel", "title", "kind", "time", "x"][next(5) as usize];
                    let operator = ["eq", "in", "contains", "between"][next(4) as usize];
                    let value = [
                        json!("ab"),
                        json!(["a"]),
                        json!(null),
                        json!(7),
                        json!(["2026-01-01T00:00:00Z", null]),
                    ][next(5) as usize]
                        .clone();
                    json!({"field": field, "operator": operator, "value": value})
                }
                1 => json!({"field": "channel", "operator": "eq", "value": "13"}),
                _ => {
                    let op = ["and", "or", "xor"][next(3) as usize];
                    let count = next(5);
                    let children: Vec<Value> = (0..count).map(|_| make(next, depth + 1)).collect();
                    json!({"op": op, "children": children})
                }
            }
        }
        let mut accepted = 0;
        for _ in 0..3000 {
            let value = json!({"filter": make(&mut next, 0)});
            if let Ok(search) = run(&value) {
                accepted += 1;
                let (depth, conditions) = search.filter.as_ref().map_or((0, 0), count);
                assert!(depth <= MAX_DEPTH + 1 && conditions <= MAX_CONDITIONS + MAX_IN_VALUES);
            }
        }
        assert!(
            accepted > 50,
            "the generator must reach valid trees: {accepted}"
        );
    }
}
