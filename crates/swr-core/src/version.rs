// SPDX-License-Identifier: GPL-3.0-or-later

//! Build identity: `MAJOR.MINOR.PATCH.BUILD`, source revision and build kind (ADR-012).

use std::fmt;

/// Where the build number came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildKind {
    /// Official build: the number is the CI run number.
    Ci,
    /// Local build: the number is a per-host counter.
    Local,
}

impl BuildKind {
    /// Stable lowercase name (`ci` or `local`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Ci => "ci",
            Self::Local => "local",
        }
    }
}

/// Identity of one build of the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildInfo {
    semver: &'static str,
    build: u64,
    revision: &'static str,
    kind: BuildKind,
    host_tag: Option<&'static str>,
}

impl BuildInfo {
    /// Creates the build identity. `host_tag` is only meaningful for local builds.
    #[must_use]
    pub const fn new(
        semver: &'static str,
        build: u64,
        revision: &'static str,
        kind: BuildKind,
        host_tag: Option<&'static str>,
    ) -> Self {
        Self {
            semver,
            build,
            revision,
            kind,
            host_tag,
        }
    }

    /// Semantic version `MAJOR.MINOR.PATCH`.
    #[must_use]
    pub const fn semver(&self) -> &'static str {
        self.semver
    }

    /// Build number.
    #[must_use]
    pub const fn build(&self) -> u64 {
        self.build
    }

    /// Short commit hash, with `-dirty` when the tree had changes; `unknown` outside Git.
    #[must_use]
    pub const fn revision(&self) -> &'static str {
        self.revision
    }

    /// Build kind.
    #[must_use]
    pub const fn kind(&self) -> BuildKind {
        self.kind
    }

    /// Anonymized host tag of a local build.
    #[must_use]
    pub const fn host_tag(&self) -> Option<&'static str> {
        self.host_tag
    }

    /// Version with the build number, `MAJOR.MINOR.PATCH.BUILD`.
    #[must_use]
    pub fn version(&self) -> String {
        format!("{}.{}", self.semver, self.build)
    }

    /// Full display string, e.g. `0.1.0.137 (a1b2c3d-dirty, local h3f9a2)`.
    #[must_use]
    pub fn display(&self) -> String {
        self.to_string()
    }
}

impl fmt::Display for BuildInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{} ({}, ", self.semver, self.build, self.revision)?;
        match (self.kind, self.host_tag) {
            (BuildKind::Local, Some(tag)) => write!(f, "local {tag})"),
            (kind, _) => write!(f, "{})", kind.name()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_build_shows_revision_and_host_tag() {
        let info = BuildInfo::new(
            "0.1.0",
            137,
            "a1b2c3d-dirty",
            BuildKind::Local,
            Some("h3f9a2"),
        );
        assert_eq!(info.display(), "0.1.0.137 (a1b2c3d-dirty, local h3f9a2)");
        assert_eq!(info.version(), "0.1.0.137");
    }

    #[test]
    fn ci_build_has_no_host_tag() {
        let info = BuildInfo::new("0.1.0", 4521, "a1b2c3d", BuildKind::Ci, None);
        assert_eq!(info.display(), "0.1.0.4521 (a1b2c3d, ci)");
        assert_eq!(info.kind().name(), "ci");
    }

    #[test]
    fn local_build_without_tag_still_says_local() {
        let info = BuildInfo::new("1.0.0", 0, "unknown", BuildKind::Local, None);
        assert_eq!(info.display(), "1.0.0.0 (unknown, local)");
    }
}
