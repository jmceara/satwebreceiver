// SPDX-License-Identifier: GPL-3.0-or-later

//! The neutral filter description of the text index (task 376): a plain tree of groups and
//! conditions, not SQL text. The SQL builder of the SQLite store and the matcher of the records in
//! the memory buffer read the same tree, so a record gives the same answer before and after its
//! flush. The query API of task 378 parses its JSON into this tree.
//!
//! Comparisons with a missing value are false (as in SQL), except `IsEmpty`; a group negated by
//! `Not` is true when the inner one is false.

use super::TextError;
use super::fields::{FieldKind, FieldValue, TextRecord, TextSource, resolve};

/// The deepest tree accepted (a guard for recursion; the API of task 378 sets a lower limit).
pub const MAX_DEPTH: usize = 16;
/// The most conditions in a tree.
pub const MAX_CONDITIONS: usize = 256;
/// The most values of an `In`.
pub const MAX_IN_VALUES: usize = 1_000;
/// The longest text value, in octets.
pub const MAX_VALUE_BYTES: usize = 1_024;

/// A filter: groups combined with AND, OR and NOT, and conditions on fields.
#[derive(Clone, Debug, PartialEq)]
pub enum Filter {
    /// Every child holds (true when there are none).
    And(Vec<Filter>),
    /// At least one child holds (false when there are none).
    Or(Vec<Filter>),
    /// The child does not hold.
    Not(Box<Filter>),
    /// One condition.
    Condition(Condition),
}

/// A condition on one field.
#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    /// The field of the source.
    pub field: String,
    /// What is asked of it.
    pub operator: Operator,
}

impl Condition {
    /// A condition.
    #[must_use]
    pub fn new(field: impl Into<String>, operator: Operator) -> Self {
        Self {
            field: field.into(),
            operator,
        }
    }
}

/// The operators. Text operators ignore the case of ASCII letters; `Eq`, `Ne` and the ordering
/// operators compare exactly (text by octets).
#[derive(Clone, Debug, PartialEq)]
pub enum Operator {
    /// Equal.
    Eq(FieldValue),
    /// Not equal (and present).
    Ne(FieldValue),
    /// Contains the text.
    Contains(String),
    /// Starts with the text.
    StartsWith(String),
    /// Ends with the text.
    EndsWith(String),
    /// Equal to one of the values.
    In(Vec<FieldValue>),
    /// Equal to none of the values (and present).
    NotIn(Vec<FieldValue>),
    /// Between two values, both included.
    Between(FieldValue, FieldValue),
    /// Greater.
    Gt(FieldValue),
    /// Greater or equal.
    Ge(FieldValue),
    /// Less.
    Lt(FieldValue),
    /// Less or equal.
    Le(FieldValue),
    /// Missing or empty text.
    IsEmpty,
    /// Present and not empty.
    NotEmpty,
    /// Full-text match over the text and the heading of the source; only on the field `text`.
    /// Words, prefixes (`word*`) and quoted phrases; every part must be found.
    Match(String),
}

impl Filter {
    /// A condition as a filter.
    #[must_use]
    pub fn condition(field: impl Into<String>, operator: Operator) -> Self {
        Self::Condition(Condition::new(field, operator))
    }

    /// Checks the tree against the fields of `source`: known fields, values of the type of the
    /// field, bounded size and depth.
    ///
    /// # Errors
    ///
    /// The first problem found.
    pub fn validate(&self, source: TextSource) -> Result<(), TextError> {
        let mut conditions = 0;
        self.check(source, 1, &mut conditions)
    }

    fn check(
        &self,
        source: TextSource,
        depth: usize,
        conditions: &mut usize,
    ) -> Result<(), TextError> {
        if depth > MAX_DEPTH {
            return Err(TextError::InvalidFilter("too deep"));
        }
        match self {
            Self::And(children) | Self::Or(children) => children
                .iter()
                .try_for_each(|c| c.check(source, depth + 1, conditions)),
            Self::Not(child) => child.check(source, depth + 1, conditions),
            Self::Condition(condition) => {
                *conditions += 1;
                if *conditions > MAX_CONDITIONS {
                    return Err(TextError::InvalidFilter("too many conditions"));
                }
                condition.check(source)
            }
        }
    }

    /// Whether the record satisfies the filter.
    #[must_use]
    pub fn matches(&self, record: &TextRecord) -> bool {
        match self {
            Self::And(children) => children.iter().all(|c| c.matches(record)),
            Self::Or(children) => children.iter().any(|c| c.matches(record)),
            Self::Not(child) => !child.matches(record),
            Self::Condition(condition) => condition.matches(record),
        }
    }
}

fn kind_accepts(kind: FieldKind, value: &FieldValue) -> bool {
    match (kind, value) {
        (FieldKind::Text, FieldValue::Text(t)) => t.len() <= MAX_VALUE_BYTES && !t.contains('\0'),
        (FieldKind::Real, FieldValue::Real(r)) => r.is_finite(),
        (
            FieldKind::Real | FieldKind::Integer | FieldKind::Time | FieldKind::Boolean,
            FieldValue::Integer(_),
        ) => true,
        _ => false,
    }
}

impl Condition {
    fn check(&self, source: TextSource) -> Result<(), TextError> {
        let def = resolve(source, &self.field)?;
        let ok = |v: &FieldValue| kind_accepts(def.kind, v);
        let text_ok = |t: &String| {
            def.kind == FieldKind::Text && t.len() <= MAX_VALUE_BYTES && !t.contains('\0')
        };
        let valid = match &self.operator {
            Operator::Eq(v)
            | Operator::Ne(v)
            | Operator::Gt(v)
            | Operator::Ge(v)
            | Operator::Lt(v)
            | Operator::Le(v) => ok(v),
            Operator::Contains(t) | Operator::StartsWith(t) | Operator::EndsWith(t) => text_ok(t),
            Operator::In(values) | Operator::NotIn(values) => {
                !values.is_empty() && values.len() <= MAX_IN_VALUES && values.iter().all(ok)
            }
            Operator::Between(a, b) => ok(a) && ok(b),
            Operator::IsEmpty | Operator::NotEmpty => true,
            Operator::Match(t) => def.name == "text" && FtsQuery::parse(t).is_some(),
        };
        if valid {
            Ok(())
        } else {
            Err(TextError::InvalidFilter(
                "value or operator does not fit the field",
            ))
        }
    }

    fn matches(&self, record: &TextRecord) -> bool {
        if let Operator::Match(user) = &self.operator {
            return FtsQuery::parse(user).is_some_and(|q| q.matches(&fts_texts(record)));
        }
        let value = record.value(&self.field);
        match &self.operator {
            Operator::IsEmpty => is_empty(&value),
            Operator::NotEmpty => !is_empty(&value),
            _ if value == FieldValue::Null => false,
            Operator::Eq(v) => value.compare(v).is_eq(),
            Operator::Ne(v) => value.compare(v).is_ne(),
            Operator::Gt(v) => value.compare(v).is_gt(),
            Operator::Ge(v) => value.compare(v).is_ge(),
            Operator::Lt(v) => value.compare(v).is_lt(),
            Operator::Le(v) => value.compare(v).is_le(),
            Operator::In(values) => values.iter().any(|v| value.compare(v).is_eq()),
            Operator::NotIn(values) => values.iter().all(|v| value.compare(v).is_ne()),
            Operator::Between(a, b) => value.compare(a).is_ge() && value.compare(b).is_le(),
            Operator::Contains(t) => value
                .as_str()
                .is_some_and(|s| s.to_ascii_lowercase().contains(&t.to_ascii_lowercase())),
            Operator::StartsWith(t) => value
                .as_str()
                .is_some_and(|s| s.to_ascii_lowercase().starts_with(&t.to_ascii_lowercase())),
            Operator::EndsWith(t) => value
                .as_str()
                .is_some_and(|s| s.to_ascii_lowercase().ends_with(&t.to_ascii_lowercase())),
            Operator::Match(_) => false,
        }
    }
}

fn is_empty(value: &FieldValue) -> bool {
    match value {
        FieldValue::Null => true,
        FieldValue::Text(t) => t.is_empty(),
        _ => false,
    }
}

/// The texts of a record that the full-text index covers.
fn fts_texts(record: &TextRecord) -> Vec<String> {
    record
        .source()
        .fts_fields()
        .iter()
        .map(|name| match record.value(name) {
            FieldValue::Text(t) => t,
            _ => String::new(),
        })
        .collect()
}

// ---- Full-text queries. ----

/// The words of a text as the index sees them: runs of letters and digits, in lowercase.
#[must_use]
pub fn tokens(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// One part of a full-text query: a word or a phrase, the last word possibly a prefix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FtsTerm {
    /// The words, lowercase, at least one.
    pub words: Vec<String>,
    /// Whether the last word is a prefix.
    pub prefix: bool,
}

/// A full-text query made from what a person typed: words, `prefix*` and `"quoted phrases"`, all of
/// which must be found. Nothing of the text reaches the engine except letters and digits inside
/// quotes, so the syntax of the engine (operators, column filters, `NEAR`) cannot be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FtsQuery {
    terms: Vec<FtsTerm>,
}

/// The most parts of a full-text query.
const MAX_TERMS: usize = 16;

impl FtsQuery {
    /// Parses what a person typed. `None` when it has no word.
    #[must_use]
    pub fn parse(input: &str) -> Option<Self> {
        let mut terms = Vec::new();
        let mut chars = input.chars().peekable();
        while let Some(&c) = chars.peek() {
            if c.is_whitespace() {
                chars.next();
                continue;
            }
            let (chunk, quoted) = if c == '"' {
                chars.next();
                let mut s = String::new();
                for ch in chars.by_ref() {
                    if ch == '"' {
                        break;
                    }
                    s.push(ch);
                }
                (s, true)
            } else {
                let mut s = String::new();
                while let Some(&ch) = chars.peek() {
                    if ch.is_whitespace() {
                        break;
                    }
                    s.push(ch);
                    chars.next();
                }
                (s, false)
            };
            let words = tokens(&chunk);
            if words.is_empty() {
                continue;
            }
            let prefix = !quoted && chunk.ends_with('*');
            terms.push(FtsTerm { words, prefix });
            if terms.len() == MAX_TERMS {
                break;
            }
        }
        if terms.is_empty() {
            None
        } else {
            Some(Self { terms })
        }
    }

    /// The expression for the engine: each part a quoted phrase of letters, digits and spaces.
    #[must_use]
    pub fn expression(&self) -> String {
        self.terms
            .iter()
            .map(|t| {
                let phrase = t.words.join(" ");
                if t.prefix {
                    format!("\"{phrase}\"*")
                } else {
                    format!("\"{phrase}\"")
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Whether every part is found in one of the `texts`.
    #[must_use]
    pub fn matches(&self, texts: &[String]) -> bool {
        let words: Vec<Vec<String>> = texts.iter().map(|t| tokens(t)).collect();
        self.terms
            .iter()
            .all(|term| words.iter().any(|w| term.found_in(w)))
    }
}

impl FtsTerm {
    fn found_in(&self, words: &[String]) -> bool {
        let n = self.words.len();
        if words.len() < n {
            return false;
        }
        words.windows(n).any(|window| {
            window
                .iter()
                .zip(&self.words)
                .enumerate()
                .all(|(i, (w, t))| {
                    if self.prefix && i == n - 1 {
                        w.starts_with(t.as_str())
                    } else {
                        w == t
                    }
                })
        })
    }
}
