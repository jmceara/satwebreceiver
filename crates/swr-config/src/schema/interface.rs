// SPDX-License-Identifier: GPL-3.0-or-later

//! `interface` section: the language of the web interface, stored on the server so that every
//! browser that opens the station shows the same language, and the administrator default of the
//! dashboard style, dashboard preset, theme, density and menu variant (ADR-044, task 407). The
//! person's own choices are kept per user by the API and win over these defaults.

use serde::{Serialize, Serializer};

/// Language of the web interface ([ADR-001](../../../../docs/architecture/decisions/ADR-001-project-identity.md)):
/// English by default, Brazilian Portuguese as an option.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum InterfaceLanguage {
    /// English (`en`).
    #[default]
    English,
    /// Brazilian Portuguese (`pt-BR`).
    PortugueseBrazil,
}

impl InterfaceLanguage {
    /// Every canonical name.
    pub const NAMES: [&'static str; 2] = ["en", "pt-BR"];

    /// Canonical name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::PortugueseBrazil => "pt-BR",
        }
    }

    /// The language with this name; the comparison ignores case, as the validation does.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.to_ascii_lowercase().as_str() {
            "en" => Some(Self::English),
            "pt-br" => Some(Self::PortugueseBrazil),
            _ => None,
        }
    }
}

impl Serialize for InterfaceLanguage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// The dashboard styles (ADR-044, decision 1); the first is the built-in default.
pub const DASHBOARD_STYLES: [&str; 4] = [
    "widgets-story",
    "clean-analytics",
    "mission-control",
    "signal-chain",
];
/// The default layouts of a style (ADR-044, decision 2); the first is the built-in default.
pub const DASHBOARD_PRESETS: [&str; 3] = ["owner", "operator", "minimal"];
/// The themes; the first is the built-in default (`system` follows the browser).
pub const THEMES: [&str; 3] = ["light", "dark", "system"];
/// The densities: `style` keeps the density of the dashboard style.
pub const DENSITIES: [&str; 3] = ["style", "comfortable", "compact"];
/// The menu variants (ADR-044, decision 6); the first is the built-in default.
pub const MENU_VARIANTS: [&str; 5] = ["story", "analytics", "mission", "signal", "classic"];

/// `interface` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Interface {
    /// Language of the interface.
    pub language: InterfaceLanguage,
    /// Administrator default dashboard style (one of [`DASHBOARD_STYLES`]).
    pub dashboard_style: String,
    /// Administrator default layout preset (one of [`DASHBOARD_PRESETS`]).
    pub dashboard_preset: String,
    /// Administrator default theme (one of [`THEMES`]).
    pub theme: String,
    /// Administrator default density (one of [`DENSITIES`]).
    pub density: String,
    /// Administrator default menu variant (one of [`MENU_VARIANTS`]).
    pub menu_variant: String,
}

impl Default for Interface {
    fn default() -> Self {
        Self {
            language: InterfaceLanguage::default(),
            dashboard_style: DASHBOARD_STYLES[0].to_owned(),
            dashboard_preset: DASHBOARD_PRESETS[0].to_owned(),
            theme: THEMES[0].to_owned(),
            density: DENSITIES[0].to_owned(),
            menu_variant: MENU_VARIANTS[0].to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip_and_parsing_ignores_case() {
        for name in InterfaceLanguage::NAMES {
            assert_eq!(InterfaceLanguage::parse(name).unwrap().name(), name);
        }
        assert_eq!(
            InterfaceLanguage::parse("PT-br"),
            Some(InterfaceLanguage::PortugueseBrazil)
        );
        assert_eq!(InterfaceLanguage::parse("fr"), None);
    }

    #[test]
    fn the_section_is_written_with_the_canonical_name() {
        let interface = Interface {
            language: InterfaceLanguage::PortugueseBrazil,
            ..Interface::default()
        };
        assert_eq!(
            serde_json::to_value(interface).unwrap()["language"],
            "pt-BR"
        );
        assert_eq!(
            serde_json::to_value(Interface::default()).unwrap(),
            serde_json::json!({
                "language": "en",
                "dashboardStyle": "widgets-story",
                "dashboardPreset": "owner",
                "theme": "light",
                "density": "style",
                "menuVariant": "story"
            })
        );
    }
}
