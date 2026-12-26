// SPDX-License-Identifier: GPL-3.0-or-later

//! Source revision shown in the version text. Shared by `build.rs` and, for its tests, by the
//! application crate, through `#[path]`; it depends on the standard library only.

// Included by the build script, which uses only part of it.
#![allow(dead_code)]

/// Number of hexadecimal digits kept from a commit id.
const SHORT: usize = 7;

/// Validates `SWR_BUILD_COMMIT`: 7 to 40 hexadecimal digits, shortened to 7 and lowercased.
pub fn parse_commit(value: &str) -> Option<String> {
    let value = value.trim();
    let valid = (SHORT..=40).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_hexdigit());
    valid.then(|| value[..SHORT].to_ascii_lowercase())
}

/// Chooses the revision text.
///
/// `env_value` is `SWR_BUILD_COMMIT`; a valid value wins over Git so that a reproducible build is
/// possible. An invalid value is ignored and yields a warning. `git` is the result of the Git query
/// (`hash`, `dirty`) or `None` without a checkout. With neither source the text is `unknown`.
pub fn resolve(env_value: Option<&str>, git: Option<(String, bool)>) -> (String, Option<String>) {
    let mut warning = None;
    if let Some(raw) = env_value.filter(|v| !v.trim().is_empty()) {
        match parse_commit(raw) {
            Some(commit) => return (commit, None),
            None => {
                warning = Some(
                    "SWR_BUILD_COMMIT is not 7 to 40 hexadecimal digits and was ignored".to_owned(),
                );
            }
        }
    }
    let text = match git {
        Some((hash, true)) => format!("{hash}-dirty"),
        Some((hash, false)) => hash,
        None => "unknown".to_owned(),
    };
    (text, warning)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::unnecessary_wraps)]
    fn git(dirty: bool) -> Option<(String, bool)> {
        Some(("abc1234".to_owned(), dirty))
    }

    #[test]
    fn variable_without_git_gives_the_short_commit() {
        let full = "1CA5CF42aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
        assert_eq!(resolve(Some(full), None), ("1ca5cf4".to_owned(), None));
        assert_eq!(resolve(Some("1ca5cf4"), None).0, "1ca5cf4");
    }

    #[test]
    fn variable_wins_over_git() {
        assert_eq!(resolve(Some("1ca5cf42"), git(true)).0, "1ca5cf4");
    }

    #[test]
    fn git_is_used_without_the_variable() {
        assert_eq!(resolve(None, git(false)).0, "abc1234");
        assert_eq!(resolve(None, git(true)).0, "abc1234-dirty");
        assert_eq!(
            resolve(Some("  "), git(false)),
            ("abc1234".to_owned(), None)
        );
    }

    #[test]
    fn neither_source_says_unknown() {
        assert_eq!(resolve(None, None), ("unknown".to_owned(), None));
    }

    #[test]
    fn invalid_value_is_ignored_with_a_warning() {
        for bad in ["xyz1234", "abc12", &"a".repeat(41), "1ca5cf4;rm"] {
            let (text, warning) = resolve(Some(bad), git(false));
            assert_eq!(text, "abc1234", "{bad}");
            assert!(warning.is_some(), "{bad}");
        }
        assert_eq!(resolve(Some("nothex!"), None).0, "unknown");
    }
}
