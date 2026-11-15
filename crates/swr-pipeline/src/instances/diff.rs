// SPDX-License-Identifier: GPL-3.0-or-later

//! The difference between the registered instances and the saved ones (task 232, ADR-023): what a
//! save of `pipelines.instances` asks the manager to do. Pure: it compares definitions by name and
//! knows nothing of runs, so the manager decides what an active instance does with it.

use std::collections::BTreeMap;

use super::InstanceSpec;

/// The saved instances against the registered ones, by name; each list is sorted. A renamed
/// instance is one removed and one added: the name is the identity of an instance.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InstanceDiff {
    /// Saved, not registered.
    pub added: Vec<String>,
    /// Registered and saved with a different definition.
    pub changed: Vec<String>,
    /// Registered, no longer saved.
    pub removed: Vec<String>,
    /// Registered and saved with the same definition.
    pub unchanged: Vec<String>,
}

impl InstanceDiff {
    /// Whether the save changes nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.changed.is_empty() && self.removed.is_empty()
    }
}

/// Compares the `registered` definitions with the `saved` ones. A name given twice counts once,
/// the last definition winning (the configuration is a map and never does it).
#[must_use]
pub fn diff_instances(registered: &[InstanceSpec], saved: &[InstanceSpec]) -> InstanceDiff {
    let registered: BTreeMap<&str, &InstanceSpec> =
        registered.iter().map(|s| (s.name.as_str(), s)).collect();
    let saved: BTreeMap<&str, &InstanceSpec> = saved.iter().map(|s| (s.name.as_str(), s)).collect();
    let mut diff = InstanceDiff::default();
    for (name, spec) in &saved {
        match registered.get(name) {
            None => diff.added.push((*name).to_owned()),
            Some(current) if current != spec => diff.changed.push((*name).to_owned()),
            Some(_) => diff.unchanged.push((*name).to_owned()),
        }
    }
    diff.removed = registered
        .keys()
        .filter(|name| !saved.contains_key(*name))
        .map(|name| (*name).to_owned())
        .collect();
    diff
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build::StageValues;
    use swr_plugin::ParameterValue;

    fn spec(name: &str) -> InstanceSpec {
        InstanceSpec {
            name: name.to_owned(),
            plugin: "p".to_owned(),
            pipeline: "q".to_owned(),
            source: "file:sn:a".to_owned(),
            satellite: None,
            parameters: StageValues::new(),
            autostart: false,
        }
    }

    #[test]
    fn nothing_saved_differently_is_an_empty_diff() {
        let both = [spec("a"), spec("b")];
        let diff = diff_instances(&both, &both);
        assert!(diff.is_empty());
        assert_eq!(diff.unchanged, ["a", "b"]);
        assert!(diff_instances(&[], &[]).is_empty());
    }

    #[test]
    fn an_added_instance_is_added() {
        let diff = diff_instances(&[spec("a")], &[spec("a"), spec("new")]);
        assert_eq!(diff.added, ["new"]);
        assert_eq!(diff.unchanged, ["a"]);
        assert!(diff.changed.is_empty() && diff.removed.is_empty());
    }

    #[test]
    fn a_removed_instance_is_removed() {
        let diff = diff_instances(&[spec("a"), spec("gone")], &[spec("a")]);
        assert_eq!(diff.removed, ["gone"]);
        assert_eq!(diff.unchanged, ["a"]);
        assert!(diff.added.is_empty() && diff.changed.is_empty());
        // Every instance removed at once.
        assert_eq!(
            diff_instances(&[spec("a"), spec("b")], &[]).removed,
            ["a", "b"]
        );
    }

    #[test]
    fn any_change_of_the_definition_is_a_change() {
        let current = spec("a");
        let mut variants = Vec::new();
        let mut v = spec("a");
        v.plugin = "other".to_owned();
        variants.push(v);
        let mut v = spec("a");
        v.pipeline = "other".to_owned();
        variants.push(v);
        let mut v = spec("a");
        v.source = "file:sn:b".to_owned();
        variants.push(v);
        let mut v = spec("a");
        v.satellite = Some("sat-b".to_owned());
        variants.push(v);
        let mut v = spec("a");
        v.autostart = true;
        variants.push(v);
        let mut v = spec("a");
        v.parameters
            .entry("filter".to_owned())
            .or_default()
            .insert("passband_hz".to_owned(), ParameterValue::Float(1.0));
        variants.push(v);
        for variant in variants {
            let diff = diff_instances(
                std::slice::from_ref(&current),
                std::slice::from_ref(&variant),
            );
            assert_eq!(diff.changed, ["a"], "{variant:?}");
            assert!(diff.added.is_empty() && diff.removed.is_empty() && diff.unchanged.is_empty());
        }
    }

    #[test]
    fn a_rename_is_a_removal_and_an_addition() {
        let mut renamed = spec("new-name");
        renamed.autostart = true;
        let diff = diff_instances(&[spec("old-name")], &[renamed]);
        assert_eq!(diff.removed, ["old-name"]);
        assert_eq!(diff.added, ["new-name"]);
        assert!(diff.changed.is_empty() && diff.unchanged.is_empty());
    }

    #[test]
    fn every_case_at_once_is_sorted_by_name() {
        let mut changed = spec("c");
        changed.autostart = true;
        let diff = diff_instances(
            &[spec("z-gone"), spec("c"), spec("b"), spec("a-gone")],
            &[spec("y-new"), changed, spec("b"), spec("d-new")],
        );
        assert_eq!(diff.added, ["d-new", "y-new"]);
        assert_eq!(diff.changed, ["c"]);
        assert_eq!(diff.removed, ["a-gone", "z-gone"]);
        assert_eq!(diff.unchanged, ["b"]);
    }
}
