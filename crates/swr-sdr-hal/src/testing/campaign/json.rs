// SPDX-License-Identifier: GPL-3.0-or-later

//! The small JSON value the campaign result file is written with. The crate depends on `swr-core`
//! only, so the writer is hand-made: it covers exactly what a result needs (objects with ordered
//! keys, arrays, strings, integers, finite reals, booleans, null).

use std::fmt::Write as _;

/// A JSON value.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    /// `null`.
    Null,
    /// `true` or `false`.
    Bool(bool),
    /// A whole number.
    Int(u64),
    /// A real number; a value that is not finite is written as `null`.
    Real(f64),
    /// A string.
    Str(String),
    /// An array.
    Array(Vec<Json>),
    /// An object: keys keep their order.
    Object(Vec<(String, Json)>),
}

impl Json {
    /// An object from `(key, value)` pairs.
    #[must_use]
    pub fn object<const N: usize>(pairs: [(&str, Json); N]) -> Self {
        Self::Object(pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
    }

    /// A string value.
    #[must_use]
    pub fn string(text: impl Into<String>) -> Self {
        Self::Str(text.into())
    }

    /// A string, or `null` for `None`.
    #[must_use]
    pub fn optional_string(text: Option<&str>) -> Self {
        text.map_or(Self::Null, Self::string)
    }

    /// An integer, or `null` for `None`.
    #[must_use]
    pub fn optional_int(value: Option<u64>) -> Self {
        value.map_or(Self::Null, Self::Int)
    }

    /// A real, or `null` for `None`.
    #[must_use]
    pub fn optional_real(value: Option<f64>) -> Self {
        value.map_or(Self::Null, Self::Real)
    }

    /// The value as indented text (two spaces), ending with a newline.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        self.write(&mut out, 0);
        out.push('\n');
        out
    }

    fn write(&self, out: &mut String, depth: usize) {
        match self {
            Self::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Self::Int(n) => {
                let _ = write!(out, "{n}");
            }
            Self::Real(x) if x.is_finite() => {
                let _ = write!(out, "{x}");
            }
            Self::Null | Self::Real(_) => out.push_str("null"),
            Self::Str(text) => write_string(out, text),
            Self::Array(items) if items.is_empty() => out.push_str("[]"),
            Self::Array(items) => {
                out.push_str("[\n");
                for (i, item) in items.iter().enumerate() {
                    indent(out, depth + 1);
                    item.write(out, depth + 1);
                    out.push_str(if i + 1 < items.len() { ",\n" } else { "\n" });
                }
                indent(out, depth);
                out.push(']');
            }
            Self::Object(pairs) if pairs.is_empty() => out.push_str("{}"),
            Self::Object(pairs) => {
                out.push_str("{\n");
                for (i, (key, value)) in pairs.iter().enumerate() {
                    indent(out, depth + 1);
                    write_string(out, key);
                    out.push_str(": ");
                    value.write(out, depth + 1);
                    out.push_str(if i + 1 < pairs.len() { ",\n" } else { "\n" });
                }
                indent(out, depth);
                out.push('}');
            }
        }
    }
}

fn indent(out: &mut String, depth: usize) {
    for _ in 0..depth {
        out.push_str("  ");
    }
}

fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_escaped_and_reals_stay_finite() {
        let value = Json::object([
            ("text", Json::string("a \"quoted\"\\ line\nnext\u{1}")),
            ("nan", Json::Real(f64::NAN)),
            ("rate", Json::Real(99.5)),
            ("none", Json::optional_int(None)),
            ("list", Json::Array(vec![Json::Int(1), Json::Bool(true)])),
            ("empty", Json::Array(Vec::new())),
        ]);
        let text = value.render();
        assert!(text.contains(r#""text": "a \"quoted\"\\ line\nnext\u0001""#));
        assert!(text.contains(r#""nan": null"#));
        assert!(text.contains(r#""rate": 99.5"#));
        assert!(text.contains(r#""none": null"#));
        assert!(text.contains(r#""empty": []"#));
        assert!(text.ends_with("}\n"));
    }
}
