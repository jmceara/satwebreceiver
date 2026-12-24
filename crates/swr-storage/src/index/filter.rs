// SPDX-License-Identifier: GPL-3.0-or-later

//! A composite filter over the product index (task 393): groups joined by `AND` or `OR` over a
//! small set of typed conditions. The text of the statement is built only from fixed fragments and
//! one `?` per value, so a value is never spliced into SQL; the public gallery search is the
//! consumer, and ANDs it with its own published-set conditions.

use std::time::SystemTime;

use super::{DbValue, Selector, selection_clause};

/// One condition of a composite filter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexLeaf {
    /// Satellite is one of.
    Satellite(Vec<String>),
    /// Channel is one of.
    Channel(Vec<String>),
    /// Region is one of.
    Region(Vec<String>),
    /// Made by one of these rules of automatic products.
    Rule(Vec<String>),
    /// Product type is one of.
    ProductType(Vec<String>),
    /// Product type is none of these.
    NotProductType(Vec<String>),
    /// The product matches one of these selectors.
    Selection(Vec<Selector>),
    /// The title contains the text (a literal, ASCII case-insensitive).
    TitleContains(String),
    /// The product time is at or after `from` and before `before` (each bound optional).
    Time {
        /// Inclusive lower bound.
        from: Option<SystemTime>,
        /// Exclusive upper bound.
        before: Option<SystemTime>,
    },
}

/// A tree of conditions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexFilter {
    /// Every child holds (an empty group holds for every product).
    All(Vec<IndexFilter>),
    /// At least one child holds (an empty group holds for no product).
    Any(Vec<IndexFilter>),
    /// One condition.
    Leaf(IndexLeaf),
}

/// `column IN (?, ...)`; an empty list matches nothing.
fn column_in(column: &str, values: &[String], params: &mut Vec<DbValue>, negate: bool) -> String {
    if values.is_empty() {
        return if negate { "1=1" } else { "0=1" }.to_owned();
    }
    params.extend(values.iter().cloned().map(DbValue::Text));
    format!(
        "{column}{} IN ({})",
        if negate { " NOT" } else { "" },
        vec!["?"; values.len()].join(", ")
    )
}

/// The pattern of a `LIKE ... ESCAPE '\'` that matches `text` anywhere, `%`, `_` and `\` literal.
fn contains_pattern(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('%');
    for c in text.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

impl IndexLeaf {
    fn render(&self, params: &mut Vec<DbValue>) -> String {
        match self {
            Self::Satellite(v) => column_in("i.satellite", v, params, false),
            Self::Channel(v) => column_in("i.channel", v, params, false),
            Self::Region(v) => column_in("i.region", v, params, false),
            Self::Rule(v) => column_in("i.rule", v, params, false),
            Self::ProductType(v) => column_in("i.product_type", v, params, false),
            Self::NotProductType(v) => column_in("i.product_type", v, params, true),
            Self::Selection(selection) => {
                if selection.is_empty() {
                    return "0=1".to_owned();
                }
                let mut clauses = Vec::with_capacity(1);
                selection_clause(selection, &mut clauses, params);
                clauses.join(" AND ")
            }
            Self::TitleContains(text) => {
                params.push(DbValue::text(contains_pattern(text)));
                "i.title LIKE ? ESCAPE '\\'".to_owned()
            }
            Self::Time { from, before } => {
                let mut parts = Vec::with_capacity(2);
                if let Some(from) = from {
                    parts.push("i.product_time >= ?");
                    params.push(DbValue::from_time(*from));
                }
                if let Some(before) = before {
                    parts.push("i.product_time < ?");
                    params.push(DbValue::from_time(*before));
                }
                if parts.is_empty() {
                    "1=1".to_owned()
                } else {
                    parts.join(" AND ")
                }
            }
        }
    }
}

impl IndexFilter {
    /// The fragment of this tree, fully parenthesised, and its values appended in order.
    pub(super) fn render(&self, params: &mut Vec<DbValue>) -> String {
        match self {
            Self::All(children) | Self::Any(children) if children.is_empty() => {
                if matches!(self, Self::All(_)) {
                    "1=1"
                } else {
                    "0=1"
                }
                .to_owned()
            }
            Self::All(children) => group(children, " AND ", params),
            Self::Any(children) => group(children, " OR ", params),
            Self::Leaf(leaf) => format!("({})", leaf.render(params)),
        }
    }
}

fn group(children: &[IndexFilter], joiner: &str, params: &mut Vec<DbValue>) -> String {
    let parts: Vec<String> = children.iter().map(|c| c.render(params)).collect();
    format!("({})", parts.join(joiner))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_parameters_and_wildcards_are_literal() {
        let filter = IndexFilter::All(vec![
            IndexFilter::Leaf(IndexLeaf::Channel(vec!["13'; DROP TABLE x;--".to_owned()])),
            IndexFilter::Any(vec![
                IndexFilter::Leaf(IndexLeaf::TitleContains("50%_\\".to_owned())),
                IndexFilter::Leaf(IndexLeaf::Region(vec!["a".to_owned(), "b".to_owned()])),
            ]),
        ]);
        let mut params = Vec::new();
        let sql = filter.render(&mut params);
        assert_eq!(
            sql,
            "((i.channel IN (?)) AND ((i.title LIKE ? ESCAPE '\\') OR (i.region IN (?, ?))))"
        );
        assert_eq!(params.len(), 4);
        assert_eq!(params[1], DbValue::text("%50\\%\\_\\\\%".to_owned()));
        assert!(!sql.contains("DROP"));
    }

    #[test]
    fn empty_groups_are_neutral() {
        let mut params = Vec::new();
        assert_eq!(IndexFilter::All(vec![]).render(&mut params), "1=1");
        assert_eq!(IndexFilter::Any(vec![]).render(&mut params), "0=1");
    }
}
