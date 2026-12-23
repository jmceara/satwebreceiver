// SPDX-License-Identifier: GPL-3.0-or-later

//! The fields catalogue of the text search (task 378): for each source its fields with their type,
//! operators and columns. It is built from the one table of fields of the text index
//! (`swr_storage::text_index::TextSource::fields`), which is also the whitelist of the SQL builder
//! and of the memory matcher; this module adds only what the screen needs (the type name, the
//! values of an enumeration, the operators of a type, the default columns, the label key). The
//! request parser reads the same catalogue, so a field, an operator or a column that is not here is
//! refused with its own code and never reaches the engine.

use swr_storage::text_index::{FieldDef, FieldKind, TextSource};

/// The type of a field, as the interface sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldType {
    Text,
    Integer,
    Decimal,
    Datetime,
    Enumeration,
    Boolean,
}

impl FieldType {
    /// The name in the catalogue answer.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Integer => "integer",
            Self::Decimal => "decimal",
            Self::Datetime => "datetime",
            Self::Enumeration => "enum",
            Self::Boolean => "boolean",
        }
    }
}

/// The operators of a condition, by their names in the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Op {
    Equals,
    NotEquals,
    Contains,
    StartsWith,
    EndsWith,
    In,
    NotIn,
    Between,
    Greater,
    GreaterOrEqual,
    Less,
    LessOrEqual,
    IsEmpty,
    NotEmpty,
    Match,
}

impl Op {
    /// Every operator.
    pub(crate) const ALL: [Self; 15] = [
        Self::Equals,
        Self::NotEquals,
        Self::Contains,
        Self::StartsWith,
        Self::EndsWith,
        Self::In,
        Self::NotIn,
        Self::Between,
        Self::Greater,
        Self::GreaterOrEqual,
        Self::Less,
        Self::LessOrEqual,
        Self::IsEmpty,
        Self::NotEmpty,
        Self::Match,
    ];

    /// The name in the request and in the catalogue.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Equals => "equals",
            Self::NotEquals => "not_equals",
            Self::Contains => "contains",
            Self::StartsWith => "starts_with",
            Self::EndsWith => "ends_with",
            Self::In => "in",
            Self::NotIn => "not_in",
            Self::Between => "between",
            Self::Greater => "greater",
            Self::GreaterOrEqual => "greater_or_equal",
            Self::Less => "less",
            Self::LessOrEqual => "less_or_equal",
            Self::IsEmpty => "is_empty",
            Self::NotEmpty => "not_empty",
            Self::Match => "match",
        }
    }

    /// The operator with this name.
    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|op| op.name() == name)
    }
}

const TEXT_OPS: &[Op] = &[
    Op::Equals,
    Op::NotEquals,
    Op::Contains,
    Op::StartsWith,
    Op::EndsWith,
    Op::In,
    Op::NotIn,
    Op::IsEmpty,
    Op::NotEmpty,
];
const INTEGER_OPS: &[Op] = &[
    Op::Equals,
    Op::NotEquals,
    Op::Greater,
    Op::GreaterOrEqual,
    Op::Less,
    Op::LessOrEqual,
    Op::Between,
    Op::In,
    Op::NotIn,
    Op::IsEmpty,
    Op::NotEmpty,
];
const DECIMAL_OPS: &[Op] = &[
    Op::Equals,
    Op::NotEquals,
    Op::Greater,
    Op::GreaterOrEqual,
    Op::Less,
    Op::LessOrEqual,
    Op::Between,
    Op::IsEmpty,
    Op::NotEmpty,
];
const DATETIME_OPS: &[Op] = &[
    Op::Equals,
    Op::NotEquals,
    Op::Greater,
    Op::GreaterOrEqual,
    Op::Less,
    Op::LessOrEqual,
    Op::Between,
    Op::IsEmpty,
    Op::NotEmpty,
];
const BOOLEAN_OPS: &[Op] = &[Op::Equals, Op::NotEquals, Op::IsEmpty, Op::NotEmpty];
const ENUM_OPS: &[Op] = &[
    Op::Equals,
    Op::NotEquals,
    Op::In,
    Op::NotIn,
    Op::IsEmpty,
    Op::NotEmpty,
];
/// The text field also takes the full-text match.
const TEXT_BODY_OPS: &[Op] = &[
    Op::Match,
    Op::Contains,
    Op::StartsWith,
    Op::EndsWith,
    Op::IsEmpty,
    Op::NotEmpty,
];

/// One field of a source as the catalogue describes it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FieldSpec {
    pub(crate) def: &'static FieldDef,
    pub(crate) field_type: FieldType,
    pub(crate) values: &'static [&'static str],
    pub(crate) default_column: bool,
}

impl FieldSpec {
    pub(crate) fn key(&self) -> &'static str {
        self.def.name
    }

    /// The operators of the field, in the order the screen offers them.
    pub(crate) fn operators(&self) -> &'static [Op] {
        if self.def.name == "text" {
            return TEXT_BODY_OPS;
        }
        match self.field_type {
            FieldType::Text => TEXT_OPS,
            FieldType::Integer => INTEGER_OPS,
            FieldType::Decimal => DECIMAL_OPS,
            FieldType::Datetime => DATETIME_OPS,
            FieldType::Boolean => BOOLEAN_OPS,
            FieldType::Enumeration => ENUM_OPS,
        }
    }

    /// Whether the operator can be used on the field.
    pub(crate) fn allows(&self, op: Op) -> bool {
        self.operators().contains(&op)
    }

    /// The key of the label in the interface texts.
    pub(crate) fn label_key(&self, source: TextSource) -> String {
        format!("textSearch.field.{}.{}", source.key(), self.def.name)
    }
}

fn enumeration(source: TextSource, name: &str) -> &'static [&'static str] {
    match (source, name) {
        (TextSource::Bulletins, "tier") => &["A", "B", "C", "D"],
        (TextSource::Dcs, "modulation") => &["normal", "high", "low", "unknown"],
        (TextSource::Dcs, "spacecraft") => &["GOES-East", "GOES-West", "GOES-Central", "GOES-Test"],
        _ => &[],
    }
}

/// The columns of the default selection, in order.
fn default_columns(source: TextSource) -> &'static [&'static str] {
    match source {
        TextSource::Bulletins => &[
            "received_at",
            "issued_at",
            "station",
            "wmo_header",
            "office",
            "product",
            "class",
            "text",
        ],
        TextSource::Dcs => &[
            "received_at",
            "address",
            "spacecraft",
            "channel",
            "signal_dbm",
            "data_rate",
            "text",
        ],
    }
}

fn type_of(def: &FieldDef, values: &[&str]) -> FieldType {
    if !values.is_empty() {
        return FieldType::Enumeration;
    }
    match def.kind {
        FieldKind::Text => FieldType::Text,
        FieldKind::Integer => FieldType::Integer,
        FieldKind::Real => FieldType::Decimal,
        FieldKind::Time => FieldType::Datetime,
        FieldKind::Boolean => FieldType::Boolean,
    }
}

/// The fields of a source, in the order of its table.
pub(crate) fn fields(source: TextSource) -> Vec<FieldSpec> {
    let defaults = default_columns(source);
    source
        .fields()
        .iter()
        .map(|def| {
            let values = enumeration(source, def.name);
            FieldSpec {
                def,
                field_type: type_of(def, values),
                values,
                default_column: defaults.contains(&def.name),
            }
        })
        .collect()
}

/// The field called `key`.
pub(crate) fn field(source: TextSource, key: &str) -> Option<FieldSpec> {
    fields(source).into_iter().find(|f| f.key() == key)
}

/// The columns of the default selection.
pub(crate) fn default_selection(source: TextSource) -> Vec<&'static str> {
    default_columns(source).to_vec()
}

/// The operators of a type, for the catalogue answer (the field `text` adds its own).
pub(crate) fn type_operators(field_type: FieldType) -> &'static [Op] {
    match field_type {
        FieldType::Text => TEXT_OPS,
        FieldType::Integer => INTEGER_OPS,
        FieldType::Decimal => DECIMAL_OPS,
        FieldType::Datetime => DATETIME_OPS,
        FieldType::Boolean => BOOLEAN_OPS,
        FieldType::Enumeration => ENUM_OPS,
    }
}

impl FieldType {
    /// Every type.
    pub(crate) const ALL: [Self; 6] = [
        Self::Text,
        Self::Integer,
        Self::Decimal,
        Self::Datetime,
        Self::Enumeration,
        Self::Boolean,
    ];
}
