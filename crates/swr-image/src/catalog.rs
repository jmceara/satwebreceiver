// SPDX-License-Identifier: GPL-3.0-or-later

//! The product catalog contract (task 218): the format `swr-product-catalog/1`, in which a protocol
//! plugin describes the product kinds and the channels it produces, and the set of the catalogs of
//! every registered plugin. The crate holds the generic parser only: no satellite, instrument or
//! band value is written here, they all come from the data file of the plugin.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The `format` value of the file.
pub const FORMAT: &str = "swr-product-catalog/1";
/// The largest catalog file the parser reads.
pub const MAX_BYTES: usize = 256 * 1024;
/// The smallest wavelength, in micrometers, a channel can have.
pub const MIN_WAVELENGTH: f64 = 0.1;
/// The largest wavelength, in micrometers, a channel can have.
pub const MAX_WAVELENGTH: f64 = 20.0;

/// A text in the two languages of the interface. Both are required and non-empty.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalizedText {
    /// English.
    pub en: String,
    /// Brazilian Portuguese.
    #[serde(rename = "pt-BR")]
    pub pt_br: String,
}

/// A kind of product the plugin emits: `id` is exactly the product type of the index.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProductKind {
    /// The product type value.
    pub id: String,
    /// Display name.
    pub name: LocalizedText,
    /// What the kind is.
    pub description: LocalizedText,
    /// The virtual channels (or equivalent transport channels) that carry it; may be empty.
    pub virtual_channels: Vec<u16>,
    /// The nominal repeat in minutes; `None` for a continuous or variable product.
    pub nominal_repeat_minutes: Option<u32>,
    /// Where the entry comes from.
    pub source: String,
    /// The date the entry was verified, `YYYY-MM-DD`.
    pub verified_on: String,
}

/// A channel (band) of an instrument: `id` is exactly the `channel` value of the image records.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Channel {
    /// The channel value of the index.
    pub id: String,
    /// The instrument that produces it.
    pub instrument: String,
    /// The channel number.
    pub number: u32,
    /// The central wavelength, in micrometers.
    pub wavelength_micrometers: f64,
    /// The spectral category (`visible`, `near-infrared`, `infrared`, `water-vapor`).
    pub category: String,
    /// Short name.
    pub short_name: LocalizedText,
    /// What the channel shows.
    pub shows: LocalizedText,
    /// What it is used for.
    pub uses: LocalizedText,
    /// The ids of the transmissions of the satellite profiles that carry it.
    pub transmissions: Vec<String>,
    /// Where the entry comes from.
    pub source: String,
    /// The date the entry was verified, `YYYY-MM-DD`.
    pub verified_on: String,
}

/// The catalog of one plugin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Catalog {
    /// Always [`FORMAT`].
    pub format: String,
    /// Always 1.
    pub schema_version: u32,
    /// The product kinds.
    pub product_kinds: Vec<ProductKind>,
    /// The channels.
    pub channels: Vec<Channel>,
}

fn check_text(what: &str, text: &LocalizedText, reasons: &mut Vec<String>) {
    if text.en.trim().is_empty() {
        reasons.push(format!("{what}: the English text is empty"));
    }
    if text.pt_br.trim().is_empty() {
        reasons.push(format!("{what}: the pt-BR text is empty"));
    }
}

fn check_date(what: &str, date: &str, reasons: &mut Vec<String>) {
    let b = date.as_bytes();
    let ok = b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        });
    if !ok {
        reasons.push(format!("{what}: verifiedOn is not a date YYYY-MM-DD"));
    }
}

fn check_unique<'a>(what: &str, ids: impl Iterator<Item = &'a str>, reasons: &mut Vec<String>) {
    let mut seen = std::collections::BTreeSet::new();
    for id in ids {
        if id.trim().is_empty() {
            reasons.push(format!("{what}: an id is empty"));
        } else if !seen.insert(id) {
            reasons.push(format!("{what}: duplicate id `{id}`"));
        }
    }
}

impl Catalog {
    /// Parses and validates a catalog file.
    ///
    /// # Errors
    ///
    /// Every reason the text is refused: over [`MAX_BYTES`], not the format (unknown field,
    /// missing value), a `schemaVersion` other than 1, a duplicate id, an empty text in either
    /// language, a wavelength outside 0.1 to 20 micrometers, a date that is not `YYYY-MM-DD`.
    pub fn parse(text: &str) -> Result<Self, Vec<String>> {
        if text.len() > MAX_BYTES {
            return Err(vec![format!(
                "the catalog is {} bytes, over the limit of {MAX_BYTES}",
                text.len()
            )]);
        }
        let catalog: Self = serde_json::from_str(text).map_err(|e| vec![e.to_string()])?;
        let mut reasons = Vec::new();
        if catalog.format != FORMAT {
            reasons.push(format!("format must be `{FORMAT}`"));
        }
        if catalog.schema_version != 1 {
            reasons.push(format!(
                "schemaVersion {} is not supported (expected 1)",
                catalog.schema_version
            ));
        }
        check_unique(
            "productKinds",
            catalog.product_kinds.iter().map(|k| k.id.as_str()),
            &mut reasons,
        );
        check_unique(
            "channels",
            catalog.channels.iter().map(|c| c.id.as_str()),
            &mut reasons,
        );
        for kind in &catalog.product_kinds {
            let what = format!("product kind `{}`", kind.id);
            check_text(&format!("{what} name"), &kind.name, &mut reasons);
            check_text(
                &format!("{what} description"),
                &kind.description,
                &mut reasons,
            );
            check_date(&what, &kind.verified_on, &mut reasons);
            if kind.source.trim().is_empty() {
                reasons.push(format!("{what}: the source is empty"));
            }
        }
        for channel in &catalog.channels {
            let what = format!("channel `{}`", channel.id);
            check_text(
                &format!("{what} shortName"),
                &channel.short_name,
                &mut reasons,
            );
            check_text(&format!("{what} shows"), &channel.shows, &mut reasons);
            check_text(&format!("{what} uses"), &channel.uses, &mut reasons);
            check_date(&what, &channel.verified_on, &mut reasons);
            if channel.source.trim().is_empty() {
                reasons.push(format!("{what}: the source is empty"));
            }
            let w = channel.wavelength_micrometers;
            if !(MIN_WAVELENGTH..=MAX_WAVELENGTH).contains(&w) {
                reasons.push(format!(
                    "{what}: wavelength {w} is outside {MIN_WAVELENGTH} to {MAX_WAVELENGTH} micrometers"
                ));
            }
        }
        if reasons.is_empty() {
            Ok(catalog)
        } else {
            Err(reasons)
        }
    }

    /// The product kind with this id.
    #[must_use]
    pub fn kind(&self, id: &str) -> Option<&ProductKind> {
        self.product_kinds.iter().find(|k| k.id == id)
    }

    /// The channel with this id.
    #[must_use]
    pub fn channel(&self, id: &str) -> Option<&Channel> {
        self.channels.iter().find(|c| c.id == id)
    }
}

/// The catalogs of every registered plugin, by plugin id.
#[derive(Clone, Debug, Default)]
pub struct CatalogSet {
    catalogs: BTreeMap<String, Catalog>,
}

impl CatalogSet {
    /// An empty set.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the catalog of `plugin`, replacing an earlier one.
    pub fn insert(&mut self, plugin: &str, catalog: Catalog) {
        self.catalogs.insert(plugin.to_owned(), catalog);
    }

    /// Parses `text` and adds it as the catalog of `plugin`.
    ///
    /// # Errors
    ///
    /// The reasons of [`Catalog::parse`].
    pub fn add(&mut self, plugin: &str, text: &str) -> Result<(), Vec<String>> {
        self.insert(plugin, Catalog::parse(text)?);
        Ok(())
    }

    /// The catalog of a plugin.
    #[must_use]
    pub fn get(&self, plugin: &str) -> Option<&Catalog> {
        self.catalogs.get(plugin)
    }

    /// Every catalog with its plugin id.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &Catalog)> {
        self.catalogs.iter().map(|(id, c)| (id.as_str(), c))
    }

    /// Whether the set holds no catalog.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.catalogs.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(en: &str, pt: &str) -> String {
        format!(r#"{{ "en": "{en}", "pt-BR": "{pt}" }}"#)
    }

    /// A valid file with a placeholder kind and channel (invented values, tests only).
    fn file(wavelength: &str, extra: &str, version: u32) -> String {
        let t = text("a", "b");
        format!(
            r#"{{ "format": "swr-product-catalog/1", "schemaVersion": {version},
  "productKinds": [{{ "id": "k1", "name": {t}, "description": {t}, "virtualChannels": [1],
    "nominalRepeatMinutes": null, "source": "s", "verifiedOn": "2026-01-02" {extra} }}],
  "channels": [{{ "id": "c1", "instrument": "i", "number": 1, "wavelengthMicrometers": {wavelength},
    "category": "infrared", "shortName": {t}, "shows": {t}, "uses": {t}, "transmissions": ["x"],
    "source": "s", "verifiedOn": "2026-01-02" }}] }}"#
        )
    }

    fn reasons(text: &str) -> String {
        Catalog::parse(text).expect_err("refused").join("; ")
    }

    #[test]
    fn a_valid_file_parses() {
        let catalog = Catalog::parse(&file("10.3", "", 1)).expect("valid");
        assert_eq!(catalog.kind("k1").expect("kind").virtual_channels, vec![1]);
        assert!(
            catalog
                .kind("k1")
                .expect("kind")
                .nominal_repeat_minutes
                .is_none()
        );
        assert_eq!(catalog.channel("c1").expect("channel").number, 1);
        assert!(catalog.channel("nope").is_none());
    }

    #[test]
    fn an_unknown_field_is_refused() {
        assert!(reasons(&file("10.3", r#", "surprise": 1"#, 1)).contains("surprise"));
    }

    #[test]
    fn a_duplicate_id_is_refused() {
        let ok = file("10.3", "", 1);
        let doubled = ok.replace(
            r#""channels": [{"#,
            r#""channels": [{ "id": "c1", "instrument": "i", "number": 1, "wavelengthMicrometers": 1.0,
    "category": "infrared", "shortName": { "en": "a", "pt-BR": "b" }, "shows": { "en": "a", "pt-BR": "b" },
    "uses": { "en": "a", "pt-BR": "b" }, "transmissions": [], "source": "s", "verifiedOn": "2026-01-02" }, {"#,
        );
        assert!(reasons(&doubled).contains("duplicate id `c1`"));
    }

    #[test]
    fn a_missing_or_empty_portuguese_text_is_refused() {
        let missing = file("10.3", "", 1).replacen(r#", "pt-BR": "b""#, "", 1);
        assert!(reasons(&missing).contains("pt-BR"));
        let empty = file("10.3", "", 1).replacen(r#""pt-BR": "b""#, r#""pt-BR": " ""#, 1);
        assert!(reasons(&empty).contains("the pt-BR text is empty"));
    }

    #[test]
    fn a_wavelength_out_of_range_is_refused() {
        assert!(reasons(&file("0.05", "", 1)).contains("wavelength"));
        assert!(reasons(&file("25", "", 1)).contains("wavelength"));
        assert!(Catalog::parse(&file("0.1", "", 1)).is_ok());
        assert!(Catalog::parse(&file("20", "", 1)).is_ok());
    }

    #[test]
    fn a_wrong_schema_version_is_refused() {
        assert!(reasons(&file("10.3", "", 2)).contains("schemaVersion 2"));
    }

    #[test]
    fn a_bad_date_is_refused() {
        let bad = file("10.3", "", 1).replace("2026-01-02", "2 Jan 2026");
        assert!(reasons(&bad).contains("verifiedOn"));
    }

    #[test]
    fn a_file_over_the_limit_is_refused() {
        let big = format!("{}{}", file("10.3", "", 1), " ".repeat(MAX_BYTES));
        assert!(reasons(&big).contains("over the limit"));
    }

    #[test]
    fn the_set_keeps_the_catalog_of_each_plugin() {
        let mut set = CatalogSet::new();
        assert!(set.is_empty());
        set.add("p1", &file("10.3", "", 1)).expect("valid");
        assert!(set.add("p2", "{}").is_err());
        assert!(set.get("p1").is_some());
        assert!(set.get("p2").is_none());
        assert_eq!(set.iter().count(), 1);
    }
}
