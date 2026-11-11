// SPDX-License-Identifier: GPL-3.0-or-later

//! The twelve log categories, as a closed type.

use std::fmt;

/// Log category. Every event carries exactly one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    /// System events.
    System,
    /// SDR events.
    Sdr,
    /// Acquisition events.
    Acquisition,
    /// Processing events.
    Processing,
    /// Decoder events.
    Decoder,
    /// Satellite events.
    Satellite,
    /// Pipeline events.
    Pipeline,
    /// Storage events.
    Storage,
    /// Image events.
    Image,
    /// Network events.
    Network,
    /// Security events.
    Security,
    /// Frontend events.
    Frontend,
}

impl Category {
    /// Every category.
    pub const ALL: [Self; 12] = [
        Self::System,
        Self::Sdr,
        Self::Acquisition,
        Self::Processing,
        Self::Decoder,
        Self::Satellite,
        Self::Pipeline,
        Self::Storage,
        Self::Image,
        Self::Network,
        Self::Security,
        Self::Frontend,
    ];

    /// Name used in the console, in the files and in the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Sdr => "SDR",
            Self::Acquisition => "Acquisition",
            Self::Processing => "Processing",
            Self::Decoder => "Decoder",
            Self::Satellite => "Satellite",
            Self::Pipeline => "Pipeline",
            Self::Storage => "Storage",
            Self::Image => "Image",
            Self::Network => "Network",
            Self::Security => "Security",
            Self::Frontend => "Frontend",
        }
    }

    /// Category with the given name (exact match).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == name)
    }
}

impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_exactly_the_twelve_names() {
        let names: Vec<_> = Category::ALL.iter().map(|c| c.name()).collect();
        assert_eq!(
            names,
            [
                "System",
                "SDR",
                "Acquisition",
                "Processing",
                "Decoder",
                "Satellite",
                "Pipeline",
                "Storage",
                "Image",
                "Network",
                "Security",
                "Frontend"
            ]
        );
    }

    #[test]
    fn name_round_trip() {
        for category in Category::ALL {
            assert_eq!(Category::from_name(category.name()), Some(category));
        }
        assert_eq!(Category::from_name("system"), None);
    }
}
