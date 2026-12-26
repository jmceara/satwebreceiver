// SPDX-License-Identifier: GPL-3.0-or-later

//! `images.publicGallery` (task 274, ADR-036): the public gallery, the page visitors without an
//! account open to see the products the administrator selected. Off by default.

use serde::Serialize;
use serde_json::Value;

/// Default age window of the public gallery, in days.
pub const DEFAULT_PUBLIC_GALLERY_MAX_AGE_DAYS: u32 = 7;
/// Shortest accepted age window, in days.
pub const MIN_PUBLIC_GALLERY_MAX_AGE_DAYS: u32 = 1;
/// Longest accepted age window, in days.
pub const MAX_PUBLIC_GALLERY_MAX_AGE_DAYS: u32 = 365;
/// Most products the gallery may publish: every rule and its animation (32 of each at most), the received
/// channels and the products without a channel.
pub const MAX_PUBLIC_GALLERY_PRODUCTS: usize = 128;
/// Longest product selector, in bytes (the prefix included).
pub const MAX_PUBLIC_GALLERY_SELECTOR_BYTES: usize = 160;
/// Longest gallery title, in characters.
pub const MAX_PUBLIC_GALLERY_TITLE_CHARS: usize = 80;

/// The kinds of product a selector names, by their prefix.
pub const PUBLIC_SELECTOR_KINDS: [&str; 4] = ["rule", "channel", "title", "animation"];

/// One product the gallery publishes, as `<kind>:<value>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublicSelector {
    /// The products of a rule of automatic enhanced products (`rule:<identifier>`).
    Rule(String),
    /// The received images of a channel (`channel:<channel>`).
    Channel(String),
    /// A received product without a channel, by the title the index gave it (`title:<text>`).
    Title(String),
    /// The animations an automatic rule makes of its outputs (`animation:<rule identifier>`, task
    /// 392).
    Animation(String),
}

impl PublicSelector {
    /// The selector a text names; `None` when the text is not `<kind>:<value>` with a known kind and
    /// a value of 1 to 128 printable characters without control characters.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > MAX_PUBLIC_GALLERY_SELECTOR_BYTES {
            return None;
        }
        let (kind, value) = text.split_once(':')?;
        let valid = !value.is_empty()
            && value.len() <= 128
            && value.trim() == value
            && !value.chars().any(char::is_control);
        if !valid {
            return None;
        }
        let value = value.to_owned();
        match kind {
            "rule" => Some(Self::Rule(value)),
            "channel" => Some(Self::Channel(value)),
            "title" => Some(Self::Title(value)),
            "animation" => Some(Self::Animation(value)),
            _ => None,
        }
    }

    /// The text of the selector, as the configuration writes it.
    #[must_use]
    pub fn key(&self) -> String {
        match self {
            Self::Rule(value) => format!("rule:{value}"),
            Self::Channel(value) => format!("channel:{value}"),
            Self::Title(value) => format!("title:{value}"),
            Self::Animation(value) => format!("animation:{value}"),
        }
    }
}

/// `images.publicGallery`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicGallery {
    /// Whether the public gallery is served. Off: every public route answers `404`.
    pub enabled: bool,
    /// The title shown on the page; empty for the default one.
    pub title: String,
    /// The products published, as selectors (`rule:…`, `channel:…`, `title:…`, `animation:…`).
    pub products: Vec<String>,
    /// Only products of the last `max_age_days` days are published.
    pub max_age_days: u32,
    /// Whether the page shows the station coordinates, rounded to 0.1°.
    pub show_station_location: bool,
}

impl PublicGallery {
    /// The selectors of the products, the ones that cannot be read left out (the validation refuses
    /// them before they are saved).
    #[must_use]
    pub fn selectors(&self) -> Vec<PublicSelector> {
        self.products
            .iter()
            .filter_map(|text| PublicSelector::parse(text))
            .collect()
    }
}

impl Default for PublicGallery {
    /// Off, with the **Animations** group selected (task 400): one `animation:<rule>` selector for each
    /// built-in rule that makes an animation, so the animations are published as soon as the gallery is
    /// turned on. This is the section of an installation that never saved one; a saved section is read
    /// as it is (see [`public_gallery_from_value`]).
    fn default() -> Self {
        Self {
            enabled: false,
            title: String::new(),
            products: default_animation_selectors(),
            max_age_days: DEFAULT_PUBLIC_GALLERY_MAX_AGE_DAYS,
            show_station_location: false,
        }
    }
}

/// The `animation:<rule>` selectors of the built-in rules that make an animation, in identifier order.
fn default_animation_selectors() -> Vec<String> {
    super::enhancement::default_rules()
        .into_iter()
        .filter(|(_, rule)| rule.animation_frames >= super::enhancement::MIN_RULE_ANIMATION_FRAMES)
        .map(|(id, _)| PublicSelector::Animation(id).key())
        .collect()
}

/// The `publicGallery` object of a document that passed the field rules: a missing key takes its
/// default. `None` when a value cannot be read (the caller treats it as an error).
pub(crate) fn public_gallery_from_value(value: &Value) -> Option<PublicGallery> {
    let object = value.as_object()?;
    // A saved section lists what it publishes: a missing `products` key is an empty list, never the
    // default selection of a new installation.
    let mut gallery = PublicGallery {
        products: Vec::new(),
        ..PublicGallery::default()
    };
    if let Some(enabled) = object.get("enabled") {
        gallery.enabled = enabled.as_bool()?;
    }
    if let Some(title) = object.get("title") {
        title.as_str()?.clone_into(&mut gallery.title);
    }
    if let Some(products) = object.get("products") {
        gallery.products = products
            .as_array()?
            .iter()
            .map(|p| p.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()?;
    }
    if let Some(days) = object.get("maxAgeDays") {
        gallery.max_age_days = u32::try_from(days.as_u64()?).ok()?;
    }
    if let Some(show) = object.get("showStationLocation") {
        gallery.show_station_location = show.as_bool()?;
    }
    Some(gallery)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_off_with_the_animations_group_selected() {
        let default = serde_json::to_value(PublicGallery::default()).unwrap();
        assert_eq!(default["enabled"], false);
        assert_eq!(default["maxAgeDays"], 7);
        assert_eq!(default["showStationLocation"], false);
        // One animation selector for each built-in rule, nothing else (task 400).
        let rules = crate::schema::default_rules();
        let expected: Vec<String> = rules.keys().map(|id| format!("animation:{id}")).collect();
        assert_eq!(default["products"], serde_json::json!(expected));
        assert!(expected.len() <= MAX_PUBLIC_GALLERY_PRODUCTS);
        // Every rule with its animation, and every channel of two imagers, can be chosen together (task 447).
        const {
            assert!(
                2 * crate::schema::MAX_ENHANCEMENT_RULES + 2 * 16 <= MAX_PUBLIC_GALLERY_PRODUCTS
            );
        };
        assert_eq!(PublicGallery::default().selectors().len(), expected.len());
    }

    #[test]
    fn a_saved_section_is_read_as_saved_and_never_gets_the_default_selection() {
        let no_products = serde_json::json!({"enabled": true});
        assert!(
            public_gallery_from_value(&no_products)
                .unwrap()
                .products
                .is_empty()
        );
        let chosen = serde_json::json!({"enabled": true, "products": ["rule:fc"]});
        assert_eq!(
            public_gallery_from_value(&chosen).unwrap().products,
            ["rule:fc"]
        );
        let emptied = serde_json::json!({"products": []});
        assert!(
            public_gallery_from_value(&emptied)
                .unwrap()
                .products
                .is_empty()
        );
    }

    #[test]
    fn the_age_window_is_inside_its_limits() {
        assert!(
            (MIN_PUBLIC_GALLERY_MAX_AGE_DAYS..=MAX_PUBLIC_GALLERY_MAX_AGE_DAYS)
                .contains(&DEFAULT_PUBLIC_GALLERY_MAX_AGE_DAYS)
        );
    }

    #[test]
    fn a_selector_is_a_known_kind_and_a_plain_value() {
        assert_eq!(
            PublicSelector::parse("rule:false-colour-fc"),
            Some(PublicSelector::Rule("false-colour-fc".into()))
        );
        assert_eq!(
            PublicSelector::parse("channel:C13"),
            Some(PublicSelector::Channel("C13".into()))
        );
        assert_eq!(
            PublicSelector::parse("title:Rainfall rate"),
            Some(PublicSelector::Title("Rainfall rate".into()))
        );
        assert_eq!(
            PublicSelector::parse("animation:false-colour-fc"),
            Some(PublicSelector::Animation("false-colour-fc".into()))
        );
        assert_eq!(
            PublicSelector::parse("animation:false-colour-fc")
                .unwrap()
                .key(),
            "animation:false-colour-fc"
        );
        assert_eq!(
            PublicSelector::parse("channel:C13").unwrap().key(),
            "channel:C13"
        );
        for bad in [
            "",
            "rule",
            "rule:",
            "other:x",
            "channel: C13",
            "title:a\nb",
            "RULE:x",
        ] {
            assert!(PublicSelector::parse(bad).is_none(), "{bad:?}");
        }
        assert!(PublicSelector::parse(&format!("rule:{}", "x".repeat(129))).is_none());
    }

    #[test]
    fn the_object_is_read_with_defaults_for_missing_keys() {
        let gallery = public_gallery_from_value(&serde_json::json!({
            "enabled": true,
            "products": ["rule:false-colour-fc", "bad"]
        }))
        .unwrap();
        assert!(gallery.enabled);
        assert_eq!(gallery.max_age_days, 7);
        assert_eq!(
            gallery.selectors(),
            [PublicSelector::Rule("false-colour-fc".into())]
        );
        assert!(public_gallery_from_value(&serde_json::json!({ "enabled": 1 })).is_none());
    }
}
