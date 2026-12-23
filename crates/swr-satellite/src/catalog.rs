// SPDX-License-Identifier: GPL-3.0-or-later

//! The loaded profiles. Built-in profiles are data files under `profiles/`, embedded at build
//! time ([`BUILTIN_PROFILES`]) and validated at startup; one that fails is reported and skipped,
//! never fatal.

use serde::Serialize;

use crate::profile::{self, Profile};

/// The built-in profiles: the file name and the embedded text of each file under `profiles/`.
/// Adding a satellite is adding a data file and one line here; no other code changes (a test
/// fails when a file of the directory is not listed). The profiles are the GOES-R series
/// satellites of task 167 and the Meteor-M satellites of task 291, with the source and date of
/// every verified value.
pub const BUILTIN_PROFILES: &[(&str, &str)] = &[
    ("goes-16.json", include_str!("../profiles/goes-16.json")),
    ("goes-18.json", include_str!("../profiles/goes-18.json")),
    ("goes-19.json", include_str!("../profiles/goes-19.json")),
    ("jcsat-2b.json", include_str!("../profiles/jcsat-2b.json")),
    (
        "meteor-m2-3.json",
        include_str!("../profiles/meteor-m2-3.json"),
    ),
    (
        "meteor-m2-4.json",
        include_str!("../profiles/meteor-m2-4.json"),
    ),
];

/// A profile source that was not accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedProfile {
    /// File name of the source.
    pub origin: String,
    /// Why it was not accepted, in English.
    pub reasons: Vec<String>,
}

/// The accepted profiles, sorted by identifier, and the sources that were skipped.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Catalog {
    profiles: Vec<Profile>,
    skipped: Vec<SkippedProfile>,
}

impl Catalog {
    /// A catalog with no profile.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// The catalog of the embedded built-in profiles.
    #[must_use]
    pub fn builtin() -> Self {
        Self::from_sources(BUILTIN_PROFILES.iter().copied())
    }

    /// Validates every `(origin, text)` source. A source that fails validation, or repeats the
    /// identifier of an earlier profile, is skipped and recorded.
    #[must_use]
    pub fn from_sources<'a>(sources: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut catalog = Self::default();
        for (origin, text) in sources {
            match profile::parse(text) {
                Ok(profile) if catalog.get(&profile.id).is_some() => {
                    catalog.skipped.push(SkippedProfile {
                        origin: origin.to_owned(),
                        reasons: vec![format!(
                            "the identifier `{}` is already used by another profile",
                            profile.id
                        )],
                    });
                }
                Ok(profile) => catalog.profiles.push(profile),
                Err(reasons) => catalog.skipped.push(SkippedProfile {
                    origin: origin.to_owned(),
                    reasons,
                }),
            }
        }
        catalog.profiles.sort_by(|a, b| a.id.cmp(&b.id));
        catalog
    }

    /// The accepted profiles, sorted by identifier.
    #[must_use]
    pub fn profiles(&self) -> &[Profile] {
        &self.profiles
    }

    /// The profile with this identifier.
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    /// The sources that were skipped.
    #[must_use]
    pub fn skipped(&self) -> &[SkippedProfile] {
        &self.skipped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::EXAMPLE;

    #[test]
    fn the_embedded_list_matches_the_files_of_the_directory() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("profiles");
        let mut files: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|name| {
                std::path::Path::new(name)
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("json"))
            })
            .collect();
        files.sort();
        let mut listed: Vec<&str> = BUILTIN_PROFILES.iter().map(|(name, _)| *name).collect();
        listed.sort_unstable();
        assert_eq!(files, listed, "every profile file must be embedded");
    }

    #[test]
    fn every_built_in_profile_is_valid_and_real_data() {
        let catalog = Catalog::builtin();
        assert!(catalog.skipped().is_empty(), "{:?}", catalog.skipped());
        assert_eq!(catalog.profiles().len(), BUILTIN_PROFILES.len());
        assert!(catalog.profiles().iter().all(|p| !p.synthetic));
    }

    #[test]
    fn valid_sources_are_loaded_sorted_and_findable() {
        let second = EXAMPLE.replace("example-geo-1", "a-first");
        let catalog = Catalog::from_sources([("example.json", EXAMPLE), ("a.json", &second)]);
        let ids: Vec<&str> = catalog.profiles().iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["a-first", "example-geo-1"]);
        assert!(catalog.get("a-first").is_some());
        assert!(catalog.get("missing").is_none());
        assert_eq!(catalog.skipped().len(), 0);
    }

    #[test]
    fn an_invalid_source_is_skipped_and_reported_without_stopping_the_others() {
        let broken = EXAMPLE.replace("\"schemaVersion\": 1", "\"schemaVersion\": 9");
        let catalog = Catalog::from_sources([
            ("broken.json", broken.as_str()),
            ("garbage.json", "{"),
            ("ok.json", EXAMPLE),
        ]);
        assert_eq!(catalog.profiles().len(), 1);
        assert_eq!(catalog.skipped().len(), 2);
        assert_eq!(catalog.skipped()[0].origin, "broken.json");
        assert!(catalog.skipped()[0].reasons[0].contains("not supported"));
        assert!(catalog.skipped()[1].reasons[0].starts_with("not valid JSON"));
    }

    #[test]
    fn a_repeated_identifier_skips_the_later_source() {
        let catalog = Catalog::from_sources([("one.json", EXAMPLE), ("two.json", EXAMPLE)]);
        assert_eq!(catalog.profiles().len(), 1);
        assert_eq!(catalog.skipped()[0].origin, "two.json");
        assert!(catalog.skipped()[0].reasons[0].contains("already used"));
    }

    #[test]
    fn the_product_catalog_may_be_empty() {
        let catalog = Catalog::empty();
        assert_eq!(catalog.profiles().len(), 0);
        assert_eq!(Catalog::builtin().skipped().len(), 0);
    }
}
