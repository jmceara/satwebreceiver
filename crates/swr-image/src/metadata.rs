// SPDX-License-Identifier: GPL-3.0-or-later

//! The source headers of a product (task 093): every `key=value` field of the record delivered with
//! the file, kept as received with the original names and in order. The values come from the air
//! and are untrusted: the number of fields, the length of a name and of a value are bounded, a
//! control character or an invalid encoding is replaced by U+FFFD and flagged, and a value is only
//! ever text (the interface never interprets it as markup).

use swr_storage::metadata::{
    FLAG_REPLACED, FLAG_TRUNCATED, MAX_FIELDS, MAX_NAME_CHARS, MAX_VALUE_CHARS, MetadataField,
};

use crate::extract::Record;

/// The fields of `record` to store; none for a product without a record.
#[must_use]
pub fn capture(record: Option<&Record>) -> Vec<MetadataField> {
    let Some(record) = record else {
        return Vec::new();
    };
    record
        .fields()
        .iter()
        .take(MAX_FIELDS)
        .map(|(name, value)| {
            let (name, name_flags) = bounded(name, MAX_NAME_CHARS);
            let (value, value_flags) = bounded(value, MAX_VALUE_CHARS);
            MetadataField {
                name,
                value,
                flags: name_flags | value_flags,
            }
        })
        .collect()
}

/// `text` cut to `limit` characters, control characters replaced, with the flags that say so.
fn bounded(text: &str, limit: usize) -> (String, u32) {
    let mut flags = 0;
    let mut out = String::with_capacity(text.len().min(limit * 4));
    for (count, c) in text.chars().enumerate() {
        if count == limit {
            flags |= FLAG_TRUNCATED;
            break;
        }
        if c.is_control() || c == char::REPLACEMENT_CHARACTER {
            flags |= FLAG_REPLACED;
            out.push(char::REPLACEMENT_CHARACTER);
        } else {
            out.push(c);
        }
    }
    (out, flags)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(lines: &str) -> Record {
        Record::parse(&format!("format=swr-product-record/1\n{lines}")).unwrap()
    }

    #[test]
    fn every_field_is_kept_with_its_name_in_order_and_a_lone_file_has_none() {
        let fields = capture(Some(&record("b=2\na=1\nb=3\nimage.channel=C13\n")));
        let pairs: Vec<_> = fields
            .iter()
            .map(|f| (f.name.as_str(), f.value.as_str(), f.flags))
            .collect();
        assert_eq!(
            pairs,
            [
                ("b", "2", 0),
                ("a", "1", 0),
                ("b", "3", 0),
                ("image.channel", "C13", 0)
            ]
        );
        assert!(capture(None).is_empty());
    }

    #[test]
    fn markup_is_stored_as_text_exactly_as_received() {
        let hostile = "<script>alert(1)</script><img src=x onerror=alert(1)>";
        let fields = capture(Some(&record(&format!("note={hostile}\n"))));
        assert_eq!(fields[0].value, hostile);
        assert_eq!(fields[0].flags, 0);
    }

    #[test]
    fn a_long_value_and_a_long_name_are_cut_and_flagged() {
        let long = "x".repeat(MAX_VALUE_CHARS + 500);
        let name = "n".repeat(MAX_NAME_CHARS + 10);
        let fields = capture(Some(&record(&format!("{name}={long}\n"))));
        assert_eq!(fields[0].value.chars().count(), MAX_VALUE_CHARS);
        assert_eq!(fields[0].name.chars().count(), MAX_NAME_CHARS);
        assert_eq!(fields[0].flags, FLAG_TRUNCATED);
        // Exactly at the limit is not cut.
        let exact = "y".repeat(MAX_VALUE_CHARS);
        let fields = capture(Some(&record(&format!("k={exact}\n"))));
        assert_eq!(fields[0].flags, 0);
    }

    #[test]
    fn control_characters_and_invalid_encodings_are_replaced_and_flagged() {
        let fields = capture(Some(&record(
            "a=one\\x00two\\x1b[31m\nb=bad\\xff\\xfeend\n",
        )));
        assert_eq!(fields[0].value, "one\u{fffd}two\u{fffd}[31m");
        assert_eq!(fields[0].flags, FLAG_REPLACED);
        assert!(fields[1].value.contains('\u{fffd}'));
        assert_eq!(fields[1].flags, FLAG_REPLACED);
        assert!(
            fields
                .iter()
                .all(|f| !f.value.chars().any(char::is_control))
        );
    }

    #[test]
    fn only_the_first_fields_up_to_the_limit_are_kept() {
        let lines: String = (0..MAX_FIELDS + 20)
            .map(|n| format!("k{n}=v\n"))
            .collect::<Vec<_>>()
            .concat();
        let fields = capture(Some(&record(&lines)));
        assert_eq!(fields.len(), MAX_FIELDS);
        assert_eq!(fields[MAX_FIELDS - 1].name, format!("k{}", MAX_FIELDS - 1));
    }
}
