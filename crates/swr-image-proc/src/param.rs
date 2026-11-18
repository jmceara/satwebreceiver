// SPDX-License-Identifier: GPL-3.0-or-later

//! The parameters of an operation: a descriptor says what a parameter is (type, range, default), so
//! the interface builds its form from descriptors and the server checks every value against them.
//! A value is an integer, a boolean or one of a fixed set of choices; there is no floating point, so
//! a chain is reproducible. A fraction is an integer count of hundredths of a percent
//! ([`SCALE_PERCENT`]). A table that is data and not a number (the points of a gradient, the entries
//! of a lookup table) is a bounded text parameter: the chain then holds the whole table, so it is
//! reproducible without any library.

use std::collections::BTreeMap;

use serde_json::Value;

/// A parameter whose integer is a count of hundredths of a percent has this `scale`: the interface
/// shows `value / scale` followed by the unit.
pub const SCALE_PERCENT: u32 = 100;
/// The largest value of such a parameter: 100.00 %.
pub const SCALE_PERCENT_MAX: i64 = 10_000;

/// What a parameter is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParamKind {
    /// An integer from `min` to `max` inclusive; the interface shows `value / scale` (a `scale` of
    /// 1 shows the value itself).
    Integer {
        /// Smallest value.
        min: i64,
        /// Largest value.
        max: i64,
        /// Value used when the chain omits the parameter.
        default: i64,
        /// Divisor of the value for display.
        scale: u32,
    },
    /// A switch.
    Boolean {
        /// Value used when the chain omits the parameter.
        default: bool,
    },
    /// One of a fixed list of identifiers.
    Choice {
        /// The identifiers the parameter accepts.
        options: &'static [&'static str],
        /// Value used when the chain omits the parameter.
        default: &'static str,
    },
    /// A text of at most `max_len` octets of printable ASCII, tabs and line feeds (a table in the
    /// text format of its operation; empty when not used).
    Text {
        /// Longest text, in octets.
        max_len: usize,
    },
}

/// One parameter of an operation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParamDescriptor {
    /// The name of the parameter in a chain (`camelCase`, ASCII).
    pub name: &'static str,
    /// What it is.
    pub kind: ParamKind,
    /// The unit the interface shows after the value (`%`, or empty).
    pub unit: &'static str,
}

/// The value of a parameter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParamValue {
    /// An integer.
    Integer(i64),
    /// A switch.
    Boolean(bool),
    /// A choice.
    Choice(String),
    /// A text.
    Text(String),
}

impl ParamValue {
    /// The value as JSON.
    #[must_use]
    pub fn to_json(&self) -> Value {
        match self {
            Self::Integer(n) => Value::from(*n),
            Self::Boolean(b) => Value::Bool(*b),
            Self::Choice(c) | Self::Text(c) => Value::String(c.clone()),
        }
    }

    /// The text of the value, for the canonical form of a chain.
    fn canonical(&self) -> String {
        match self {
            Self::Integer(n) => n.to_string(),
            Self::Boolean(b) => b.to_string(),
            Self::Choice(c) => c.clone(),
            // Quoted and escaped, so no text can pass for the separators of the canonical form.
            Self::Text(t) => Value::String(t.clone()).to_string(),
        }
    }
}

/// Why a parameter value was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParamError {
    /// The operation has no parameter of this name.
    Unknown(String),
    /// The value is not of the type the descriptor says.
    Type(&'static str),
    /// An integer outside the range, or a choice that is not offered.
    Range(&'static str),
}

impl ParamError {
    /// The name of the parameter the error is about, when known.
    #[must_use]
    pub fn parameter(&self) -> &str {
        match self {
            Self::Unknown(name) => name,
            Self::Type(name) | Self::Range(name) => name,
        }
    }
}

/// The checked values of the parameters of one step: every parameter of the operation is present
/// (an omitted one has its default), in the order of the descriptors.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Params {
    values: BTreeMap<&'static str, ParamValue>,
}

impl Params {
    /// Checks `given` (a JSON object, or `null` for none) against `descriptors`: an unknown name, a
    /// value of the wrong type and a value out of range are refused; an omitted parameter takes its
    /// default.
    ///
    /// # Errors
    ///
    /// [`ParamError`].
    pub fn resolve(descriptors: &[ParamDescriptor], given: &Value) -> Result<Self, ParamError> {
        let empty = serde_json::Map::new();
        let object = match given {
            Value::Null => &empty,
            Value::Object(map) => map,
            _ => return Err(ParamError::Type("parameters")),
        };
        if let Some(name) = object
            .keys()
            .find(|name| !descriptors.iter().any(|d| d.name == name.as_str()))
        {
            return Err(ParamError::Unknown(name.clone()));
        }
        let mut values = BTreeMap::new();
        for descriptor in descriptors {
            let value = match (object.get(descriptor.name), &descriptor.kind) {
                (None, ParamKind::Integer { default, .. }) => ParamValue::Integer(*default),
                (None, ParamKind::Boolean { default }) => ParamValue::Boolean(*default),
                (None, ParamKind::Choice { default, .. }) => {
                    ParamValue::Choice((*default).to_owned())
                }
                (None, ParamKind::Text { .. }) => ParamValue::Text(String::new()),
                (Some(value), ParamKind::Integer { min, max, .. }) => {
                    let n = value.as_i64().ok_or(ParamError::Type(descriptor.name))?;
                    if n < *min || n > *max {
                        return Err(ParamError::Range(descriptor.name));
                    }
                    ParamValue::Integer(n)
                }
                (Some(value), ParamKind::Boolean { .. }) => {
                    ParamValue::Boolean(value.as_bool().ok_or(ParamError::Type(descriptor.name))?)
                }
                (Some(value), ParamKind::Choice { options, .. }) => {
                    let text = value.as_str().ok_or(ParamError::Type(descriptor.name))?;
                    if !options.contains(&text) {
                        return Err(ParamError::Range(descriptor.name));
                    }
                    ParamValue::Choice(text.to_owned())
                }
                (Some(value), ParamKind::Text { max_len }) => {
                    let text = value.as_str().ok_or(ParamError::Type(descriptor.name))?;
                    if text.len() > *max_len {
                        return Err(ParamError::Range(descriptor.name));
                    }
                    if !text
                        .bytes()
                        .all(|b| b == 9 || b == 10 || (0x20..0x7f).contains(&b))
                    {
                        return Err(ParamError::Type(descriptor.name));
                    }
                    ParamValue::Text(text.to_owned())
                }
            };
            values.insert(descriptor.name, value);
        }
        Ok(Self { values })
    }

    /// The integer parameter `name` (0 when it is not an integer of this step: an operation reads
    /// only the names it declared).
    #[must_use]
    pub fn integer(&self, name: &str) -> i64 {
        match self.values.get(name) {
            Some(ParamValue::Integer(n)) => *n,
            _ => 0,
        }
    }

    /// The boolean parameter `name` (`false` when it is not one).
    #[must_use]
    pub fn boolean(&self, name: &str) -> bool {
        matches!(self.values.get(name), Some(ParamValue::Boolean(true)))
    }

    /// The choice parameter `name` (empty when it is not one).
    #[must_use]
    pub fn choice(&self, name: &str) -> &str {
        match self.values.get(name) {
            Some(ParamValue::Choice(c)) => c,
            _ => "",
        }
    }

    /// The text parameter `name` (empty when it is not one).
    #[must_use]
    pub fn text(&self, name: &str) -> &str {
        match self.values.get(name) {
            Some(ParamValue::Text(t)) => t,
            _ => "",
        }
    }

    /// The values as a JSON object, names in alphabetical order.
    #[must_use]
    pub fn to_json(&self) -> Value {
        Value::Object(
            self.values
                .iter()
                .map(|(name, value)| ((*name).to_owned(), value.to_json()))
                .collect(),
        )
    }

    /// `name=value` pairs joined by `,`, names in alphabetical order: the part of the canonical text
    /// of a chain that depends on the parameters.
    pub(crate) fn canonical(&self) -> String {
        self.values
            .iter()
            .map(|(name, value)| format!("{name}={}", value.canonical()))
            .collect::<Vec<_>>()
            .join(",")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const DESCRIPTORS: &[ParamDescriptor] = &[
        ParamDescriptor {
            name: "level",
            kind: ParamKind::Integer {
                min: 0,
                max: 100,
                default: 10,
                scale: 1,
            },
            unit: "",
        },
        ParamDescriptor {
            name: "mode",
            kind: ParamKind::Choice {
                options: &["a", "b"],
                default: "a",
            },
            unit: "",
        },
        ParamDescriptor {
            name: "on",
            kind: ParamKind::Boolean { default: false },
            unit: "",
        },
    ];

    #[test]
    fn an_omitted_parameter_takes_its_default() {
        let params = Params::resolve(DESCRIPTORS, &Value::Null).unwrap();
        assert_eq!(params.integer("level"), 10);
        assert_eq!(params.choice("mode"), "a");
        assert!(!params.boolean("on"));
        assert_eq!(params.canonical(), "level=10,mode=a,on=false");
        let some = Params::resolve(DESCRIPTORS, &json!({"mode": "b", "on": true})).unwrap();
        assert_eq!(some.choice("mode"), "b");
        assert!(some.boolean("on"));
    }

    #[test]
    fn an_unknown_name_a_wrong_type_or_a_value_out_of_range_is_refused() {
        let refuse = |value: Value| Params::resolve(DESCRIPTORS, &value).unwrap_err();
        assert_eq!(
            refuse(json!({"nope": 1})),
            ParamError::Unknown("nope".into())
        );
        assert_eq!(refuse(json!({"level": "5"})), ParamError::Type("level"));
        assert_eq!(refuse(json!({"level": 5.5})), ParamError::Type("level"));
        assert_eq!(refuse(json!({"level": 101})), ParamError::Range("level"));
        assert_eq!(refuse(json!({"level": -1})), ParamError::Range("level"));
        assert_eq!(refuse(json!({"mode": "c"})), ParamError::Range("mode"));
        assert_eq!(refuse(json!({"mode": 1})), ParamError::Type("mode"));
        assert_eq!(refuse(json!({"on": 1})), ParamError::Type("on"));
        assert_eq!(refuse(json!([1])), ParamError::Type("parameters"));
        assert_eq!(refuse(json!({"nope": 1})).parameter(), "nope");
    }
}
