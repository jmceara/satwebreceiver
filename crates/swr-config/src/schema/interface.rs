// SPDX-License-Identifier: GPL-3.0-or-later

//! `interface` section: the language of the web interface, stored on the server so that every
//! browser that opens the station shows the same language.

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

/// `interface` section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Interface {
    /// Language of the interface.
    pub language: InterfaceLanguage,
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
        };
        assert_eq!(
            serde_json::to_value(interface).unwrap(),
            serde_json::json!({ "language": "pt-BR" })
        );
        assert_eq!(
            serde_json::to_value(Interface::default()).unwrap(),
            serde_json::json!({ "language": "en" })
        );
    }
}
