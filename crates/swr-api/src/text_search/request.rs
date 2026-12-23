// SPDX-License-Identifier: GPL-3.0-or-later

//! The request of the text search (task 378): the JSON of a query, an export and a saved filter,
//! checked against the fields catalogue and turned into the typed tree of the text index
//! (`swr_storage::text_index::Filter`). Nothing of the request reaches the engine as text: a field,
//! an operator, a column and a sort key are looked up in the catalogue, a value is converted to
//! the type of its field, and every limit has its own error code.
//!
//! The idea of the tree (groups of conditions with their own AND/OR logic, built condition by
//! condition from the available fields) comes from the dynamic filter of the owner's
//! `flightdata_feeder` project. Here the tree is recursive (a group holds groups), conditions are
//! typed, operators depend on the type of the field and everything is whitelisted.

use std::time::{Duration, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::Value;
use swr_core::{ErrorClass, FieldError};
use swr_storage::layout::parse_utc_timestamp;
use swr_storage::text_index::{
    FieldValue, Filter, FtsQuery, Operator, SortKey, TextQuery, TextSource,
};

use super::catalog::{self, FieldSpec, FieldType, Op};
use crate::response::ApiFailure;

/// The limits of a request, shown in the catalogue answer.
pub(crate) mod limit {
    /// Deepest tree (the root counts as 1).
    pub(crate) const DEPTH: usize = 5;
    /// Most conditions in a tree.
    pub(crate) const CONDITIONS: usize = 50;
    /// Most values of an `in` or `not_in`.
    pub(crate) const IN_VALUES: usize = 200;
    /// Longest text value, in octets.
    pub(crate) const VALUE_BYTES: usize = 512;
    /// Page size when the request names none.
    pub(crate) const DEFAULT_PAGE_SIZE: u32 = 50;
    /// Largest page.
    pub(crate) const MAX_PAGE_SIZE: u32 = 500;
    /// Most sort keys.
    pub(crate) const SORT_KEYS: usize = 3;
    /// The first row of the deepest page (`(page - 1) * page size`); more is an export.
    pub(crate) const MAX_OFFSET: u64 = 50_000;
}

/// A refused request: the code, the class (its status), a message and the path of the part of the
/// request that is at fault.
#[derive(Debug, Clone)]
pub(crate) struct Refusal {
    pub(crate) code: &'static str,
    pub(crate) class: ErrorClass,
    pub(crate) message: &'static str,
    pub(crate) path: String,
}

impl Refusal {
    pub(crate) fn from_parts(code: &'static str, message: &'static str, path: &str) -> Self {
        Self::invalid(code, message, path)
    }

    fn invalid(code: &'static str, message: &'static str, path: &str) -> Self {
        Self {
            code,
            class: ErrorClass::InvalidInput,
            message,
            path: path.to_owned(),
        }
    }
}

impl From<Refusal> for ApiFailure {
    fn from(refusal: Refusal) -> Self {
        let mut error =
            swr_core::Error::new("textsearch", refusal.code, refusal.class, refusal.message);
        if !refusal.path.is_empty() {
            error = error.with_field(FieldError {
                field: refusal.path,
                code: refusal.code,
                message: refusal.message.to_owned(),
            });
        }
        ApiFailure::from(error)
    }
}

// ---- The JSON of a request. ----

/// `POST /text-search/query`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct QueryRequest {
    pub(crate) source: String,
    #[serde(default)]
    pub(crate) filter: Option<Value>,
    #[serde(default)]
    pub(crate) columns: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) sort: Vec<SortRequest>,
    #[serde(default)]
    pub(crate) page: Option<u64>,
    #[serde(default)]
    pub(crate) page_size: Option<u64>,
    #[serde(default)]
    pub(crate) include_total: bool,
}

/// `POST /text-search/export`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ExportRequest {
    pub(crate) source: String,
    #[serde(default)]
    pub(crate) filter: Option<Value>,
    #[serde(default)]
    pub(crate) columns: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) sort: Vec<SortRequest>,
    pub(crate) format: String,
}

/// One sort key of a request.
#[derive(Clone, Debug, Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SortRequest {
    pub(crate) field: String,
    #[serde(default)]
    pub(crate) direction: Option<String>,
}

/// `POST` and `PUT` of a saved filter.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SavedRequest {
    pub(crate) name: String,
    pub(crate) source: String,
    #[serde(default)]
    pub(crate) filter: Option<Value>,
    #[serde(default)]
    pub(crate) columns: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) sort: Vec<SortRequest>,
    #[serde(default)]
    pub(crate) page_size: Option<u64>,
}

// ---- The checked search. ----

/// A search as the engine takes it.
#[derive(Debug)]
pub(crate) struct Search {
    pub(crate) source: TextSource,
    pub(crate) filter: Option<Filter>,
    /// The columns shown, in order.
    pub(crate) columns: Vec<&'static str>,
    pub(crate) sort: Vec<SortKey>,
}

impl Search {
    /// The query for one page.
    pub(crate) fn query(&self, offset: u64, limit: u32) -> TextQuery {
        TextQuery {
            source: self.source,
            filter: self.filter.clone(),
            columns: self.columns.iter().map(|c| (*c).to_owned()).collect(),
            sort: self.sort.clone(),
            offset,
            limit,
        }
    }
}

/// The source of a key.
pub(crate) fn source_of(key: &str) -> Result<TextSource, Refusal> {
    TextSource::from_key(key).ok_or_else(|| {
        Refusal::invalid(
            "textsearch.unknown_source",
            "The source is not known.",
            "source",
        )
    })
}

/// Checks the parts of a search.
pub(crate) fn search(
    source: &str,
    filter: Option<&Value>,
    columns: Option<&[String]>,
    sort: &[SortRequest],
) -> Result<Search, Refusal> {
    let source = source_of(source)?;
    let filter = match filter {
        None | Some(Value::Null) => None,
        Some(value) => parse_filter(source, value)?,
    };
    Ok(Search {
        source,
        filter,
        columns: parse_columns(source, columns)?,
        sort: parse_sort(source, sort)?,
    })
}

fn parse_columns(
    source: TextSource,
    columns: Option<&[String]>,
) -> Result<Vec<&'static str>, Refusal> {
    let Some(columns) = columns.filter(|c| !c.is_empty()) else {
        return Ok(catalog::default_selection(source));
    };
    let mut chosen: Vec<&'static str> = Vec::with_capacity(columns.len());
    for (index, key) in columns.iter().enumerate() {
        let path = format!("columns[{index}]");
        let spec = catalog::field(source, key).ok_or_else(|| {
            Refusal::invalid(
                "textsearch.unknown_field",
                "A column is not a field of the source.",
                &path,
            )
        })?;
        if chosen.contains(&spec.key()) {
            return Err(Refusal::invalid(
                "textsearch.invalid_columns",
                "A column is listed twice.",
                &path,
            ));
        }
        chosen.push(spec.key());
    }
    Ok(chosen)
}

fn parse_sort(source: TextSource, sort: &[SortRequest]) -> Result<Vec<SortKey>, Refusal> {
    if sort.len() > limit::SORT_KEYS {
        return Err(Refusal::invalid(
            "textsearch.too_many_sort_keys",
            "There are more sort keys than allowed.",
            "sort",
        ));
    }
    let mut keys: Vec<SortKey> = Vec::with_capacity(sort.len());
    for (index, key) in sort.iter().enumerate() {
        let path = format!("sort[{index}]");
        let spec = catalog::field(source, &key.field).ok_or_else(|| {
            Refusal::invalid(
                "textsearch.unknown_field",
                "A sort key is not a field of the source.",
                &path,
            )
        })?;
        if !spec.def.sortable || keys.iter().any(|k| k.field == spec.key()) {
            return Err(Refusal::invalid(
                "textsearch.invalid_sort",
                "A field cannot be sorted, or is sorted twice.",
                &path,
            ));
        }
        let descending = match key.direction.as_deref() {
            None | Some("asc") => false,
            Some("desc") => true,
            Some(_) => {
                return Err(Refusal::invalid(
                    "textsearch.invalid_sort",
                    "The direction is asc or desc.",
                    &path,
                ));
            }
        };
        keys.push(SortKey {
            field: spec.key().to_owned(),
            descending,
        });
    }
    Ok(keys)
}

/// The page and its size: `(offset, limit)`.
pub(crate) fn page(page: Option<u64>, size: Option<u64>) -> Result<(u64, u32), Refusal> {
    let size = size.unwrap_or(u64::from(limit::DEFAULT_PAGE_SIZE));
    if size == 0 || size > u64::from(limit::MAX_PAGE_SIZE) {
        return Err(Refusal::invalid(
            "textsearch.invalid_page",
            "The page size is 1 to 500.",
            "pageSize",
        ));
    }
    let page = page.unwrap_or(1);
    if page == 0 {
        return Err(Refusal::invalid(
            "textsearch.invalid_page",
            "The first page is 1.",
            "page",
        ));
    }
    let offset = (page - 1).saturating_mul(size);
    if offset > limit::MAX_OFFSET {
        return Err(Refusal::invalid(
            "textsearch.page_too_deep",
            "The page is too deep. Narrow the filter or export the result.",
            "page",
        ));
    }
    Ok((offset, u32::try_from(size).unwrap_or(limit::MAX_PAGE_SIZE)))
}

// ---- The filter tree. ----

/// Walks a filter tree of JSON into the typed tree. Groups with nothing in them are dropped (an
/// empty group is neither true nor false for a person who has not added a condition yet), and a
/// tree with nothing left selects everything.
fn parse_filter(source: TextSource, value: &Value) -> Result<Option<Filter>, Refusal> {
    let mut conditions = 0;
    node(source, value, 1, &mut conditions, "filter")
}

fn node(
    source: TextSource,
    value: &Value,
    depth: usize,
    conditions: &mut usize,
    path: &str,
) -> Result<Option<Filter>, Refusal> {
    if depth > limit::DEPTH {
        return Err(Refusal::invalid(
            "textsearch.too_deep",
            "The filter has more levels of groups than allowed.",
            path,
        ));
    }
    let Some(object) = value.as_object() else {
        return Err(Refusal::invalid(
            "textsearch.invalid_filter",
            "A group or a condition is an object.",
            path,
        ));
    };
    match (object.contains_key("op"), object.contains_key("field")) {
        (true, false) => group(source, object, depth, conditions, path),
        (false, true) => condition(source, object, conditions, path).map(Some),
        _ => Err(Refusal::invalid(
            "textsearch.invalid_filter",
            "A node is a group (op, children) or a condition (field, operator).",
            path,
        )),
    }
}

fn group(
    source: TextSource,
    object: &serde_json::Map<String, Value>,
    depth: usize,
    conditions: &mut usize,
    path: &str,
) -> Result<Option<Filter>, Refusal> {
    if object
        .keys()
        .any(|k| !matches!(k.as_str(), "op" | "not" | "children"))
    {
        return Err(Refusal::invalid(
            "textsearch.invalid_filter",
            "A group has op, not and children only.",
            path,
        ));
    }
    let and = match object.get("op").and_then(Value::as_str) {
        Some("and") => true,
        Some("or") => false,
        _ => {
            return Err(Refusal::invalid(
                "textsearch.invalid_filter",
                "The op of a group is and or or.",
                path,
            ));
        }
    };
    let negated = match object.get("not") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => {
            return Err(Refusal::invalid(
                "textsearch.invalid_filter",
                "The not of a group is true or false.",
                path,
            ));
        }
    };
    let empty = Vec::new();
    let children = match object.get("children") {
        None => &empty,
        Some(Value::Array(children)) => children,
        Some(_) => {
            return Err(Refusal::invalid(
                "textsearch.invalid_filter",
                "The children of a group are a list.",
                path,
            ));
        }
    };
    let mut parsed = Vec::with_capacity(children.len());
    for (index, child) in children.iter().enumerate() {
        let child_path = format!("{path}.children[{index}]");
        if let Some(filter) = node(source, child, depth + 1, conditions, &child_path)? {
            parsed.push(filter);
        }
    }
    if parsed.is_empty() {
        return Ok(None);
    }
    let filter = if and {
        Filter::And(parsed)
    } else {
        Filter::Or(parsed)
    };
    Ok(Some(if negated {
        Filter::Not(Box::new(filter))
    } else {
        filter
    }))
}

fn condition(
    source: TextSource,
    object: &serde_json::Map<String, Value>,
    conditions: &mut usize,
    path: &str,
) -> Result<Filter, Refusal> {
    if object
        .keys()
        .any(|k| !matches!(k.as_str(), "field" | "operator" | "value" | "values"))
    {
        return Err(Refusal::invalid(
            "textsearch.invalid_filter",
            "A condition has field, operator, value and values only.",
            path,
        ));
    }
    *conditions += 1;
    if *conditions > limit::CONDITIONS {
        return Err(Refusal::invalid(
            "textsearch.too_many_conditions",
            "The filter has more conditions than allowed.",
            path,
        ));
    }
    let field_path = format!("{path}.field");
    let spec = object
        .get("field")
        .and_then(Value::as_str)
        .and_then(|key| catalog::field(source, key))
        .ok_or_else(|| {
            Refusal::invalid(
                "textsearch.unknown_field",
                "The field is not a field of the source.",
                &field_path,
            )
        })?;
    let operator_path = format!("{path}.operator");
    let op = object
        .get("operator")
        .and_then(Value::as_str)
        .and_then(Op::from_name)
        .ok_or_else(|| {
            Refusal::invalid(
                "textsearch.unknown_operator",
                "The operator is not known.",
                &operator_path,
            )
        })?;
    if !spec.allows(op) {
        return Err(Refusal::invalid(
            "textsearch.operator_not_allowed",
            "The operator cannot be used on the type of the field.",
            &operator_path,
        ));
    }
    let operator = operator_of(&spec, op, object, path)?;
    Ok(Filter::condition(spec.key(), operator))
}

#[allow(clippy::too_many_lines)] // one arm for each operator
fn operator_of(
    spec: &FieldSpec,
    op: Op,
    object: &serde_json::Map<String, Value>,
    path: &str,
) -> Result<Operator, Refusal> {
    let value_path = format!("{path}.value");
    let values_path = format!("{path}.values");
    let bad = |path: &str| {
        Refusal::invalid(
            "textsearch.invalid_value",
            "The value does not fit the type of the field.",
            path,
        )
    };
    let single = |object: &serde_json::Map<String, Value>| -> Result<FieldValue, Refusal> {
        if object.contains_key("values") {
            return Err(bad(&values_path));
        }
        let value = object.get("value").ok_or_else(|| bad(&value_path))?;
        field_value(spec, value, &value_path)
    };
    let list = |object: &serde_json::Map<String, Value>| -> Result<Vec<Value>, Refusal> {
        if object.contains_key("value") {
            return Err(bad(&value_path));
        }
        match object.get("values") {
            Some(Value::Array(values)) => Ok(values.clone()),
            _ => Err(bad(&values_path)),
        }
    };
    // A value of `null` is no value: a screen that keeps one field for every operator may send it.
    let none = |object: &serde_json::Map<String, Value>| -> Result<(), Refusal> {
        if object.get("value").is_some_and(|v| !v.is_null()) {
            return Err(bad(&value_path));
        }
        if object.get("values").is_some_and(|v| !v.is_null()) {
            return Err(bad(&values_path));
        }
        Ok(())
    };
    Ok(match op {
        Op::Equals => Operator::Eq(single(object)?),
        Op::NotEquals => Operator::Ne(single(object)?),
        Op::Greater => Operator::Gt(single(object)?),
        Op::GreaterOrEqual => Operator::Ge(single(object)?),
        Op::Less => Operator::Lt(single(object)?),
        Op::LessOrEqual => Operator::Le(single(object)?),
        Op::Contains | Op::StartsWith | Op::EndsWith => {
            let FieldValue::Text(text) = single(object)? else {
                return Err(bad(&value_path));
            };
            match op {
                Op::Contains => Operator::Contains(text),
                Op::StartsWith => Operator::StartsWith(text),
                _ => Operator::EndsWith(text),
            }
        }
        Op::Match => {
            let FieldValue::Text(text) = single(object)? else {
                return Err(bad(&value_path));
            };
            if FtsQuery::parse(&text).is_none() {
                return Err(Refusal::invalid(
                    "textsearch.invalid_value",
                    "The full-text query has no word.",
                    &value_path,
                ));
            }
            Operator::Match(text)
        }
        Op::In | Op::NotIn => {
            let values = list(object)?;
            if values.is_empty() {
                return Err(bad(&values_path));
            }
            if values.len() > limit::IN_VALUES {
                return Err(Refusal::invalid(
                    "textsearch.too_many_values",
                    "A list has more values than allowed.",
                    &values_path,
                ));
            }
            let parsed = values
                .iter()
                .enumerate()
                .map(|(i, v)| field_value(spec, v, &format!("{values_path}[{i}]")))
                .collect::<Result<Vec<_>, _>>()?;
            if op == Op::In {
                Operator::In(parsed)
            } else {
                Operator::NotIn(parsed)
            }
        }
        Op::Between => {
            let values = list(object)?;
            if values.len() != 2 {
                return Err(bad(&values_path));
            }
            let a = field_value(spec, &values[0], &format!("{values_path}[0]"))?;
            let b = field_value(spec, &values[1], &format!("{values_path}[1]"))?;
            // Bounds in the wrong order mean the same range: the lower one goes first.
            if a.compare(&b).is_gt() {
                Operator::Between(b, a)
            } else {
                Operator::Between(a, b)
            }
        }
        Op::IsEmpty => {
            none(object)?;
            Operator::IsEmpty
        }
        Op::NotEmpty => {
            none(object)?;
            Operator::NotEmpty
        }
    })
}

/// A JSON value as the value of the type of `spec`.
fn field_value(spec: &FieldSpec, value: &Value, path: &str) -> Result<FieldValue, Refusal> {
    let bad = || {
        Refusal::invalid(
            "textsearch.invalid_value",
            "The value does not fit the type of the field.",
            path,
        )
    };
    Ok(match spec.field_type {
        FieldType::Text => {
            let text = value.as_str().ok_or_else(bad)?;
            if text.len() > limit::VALUE_BYTES {
                return Err(Refusal::invalid(
                    "textsearch.value_too_long",
                    "A text value is longer than allowed.",
                    path,
                ));
            }
            if text.contains('\0') {
                return Err(bad());
            }
            FieldValue::Text(text.to_owned())
        }
        FieldType::Enumeration => {
            let text = value.as_str().ok_or_else(bad)?;
            if !spec.values.contains(&text) {
                return Err(bad());
            }
            FieldValue::Text(text.to_owned())
        }
        FieldType::Integer => FieldValue::Integer(value.as_i64().ok_or_else(bad)?),
        FieldType::Decimal => {
            let number = value.as_f64().filter(|n| n.is_finite()).ok_or_else(bad)?;
            FieldValue::Real(number)
        }
        FieldType::Boolean => FieldValue::Integer(i64::from(value.as_bool().ok_or_else(bad)?)),
        FieldType::Datetime => match value {
            Value::String(text) => {
                let time = parse_utc_timestamp(text).ok_or_else(bad)?;
                let millis = time
                    .duration_since(UNIX_EPOCH)
                    .map_err(|_| bad())?
                    .as_millis();
                FieldValue::Integer(i64::try_from(millis).map_err(|_| bad())?)
            }
            Value::Number(_) => FieldValue::Integer(value.as_i64().ok_or_else(bad)?),
            _ => return Err(bad()),
        },
    })
}

/// The time of a millisecond count, for the answers.
pub(crate) fn time_of(millis: i64) -> std::time::SystemTime {
    if millis >= 0 {
        UNIX_EPOCH + Duration::from_millis(millis.unsigned_abs())
    } else {
        UNIX_EPOCH - Duration::from_millis(millis.unsigned_abs())
    }
}
