// SPDX-License-Identifier: GPL-3.0-or-later

//! The rules that decide whether three sources can be composed. A pure function over plain
//! descriptions: the Image Manager reads the facts from its index and passes them in; this crate has
//! no index. A mismatch is **never hidden**: the first rule that fails is returned with the role it
//! is about, and nothing is composed from sources that do not match.
//!
//! Rules, checked in this order (the first failure is reported; roles are visited red, green, blue):
//!
//! 1. every role has one source (`MissingSource`, `DuplicateSource`);
//! 2. for each role in turn: the source is an **original** (`Derived`: a derived version was already
//!    processed, and its enhancement would be applied twice), it is **complete** or its missing parts
//!    are all known (`Incomplete`: a partial image whose gaps are not known would silently put black
//!    where lines are missing; ADR-037: one whose gaps are known is composed and the composition
//!    carries them), it has a **channel** (`MissingChannel`), a known **satellite**
//!    (`UnknownSatellite`) and a known **region** (`UnknownRegion`), except that the satellite and the
//!    region may be unknown when the three sources come from **one reception** (the channel images
//!    of one pass, ADR-037); a text that is empty or blank is unknown;
//! 3. every satellite equals the red one (`DifferentSatellite`), every region equals the red one
//!    (`DifferentRegion`), compared ignoring surrounding blanks and ASCII case;
//! 4. the scan times are within [`SCAN_TOLERANCE_SECONDS`] of each other (`TimeApart`): the latest
//!    and the earliest of the three differ by at most the tolerance; exactly the tolerance passes.
//!
//! [`match_recipe`] adds the check that each source has the channel the recipe asks for.

use std::fmt;

use super::recipe::Recipe;
use super::role::{ROLES, Role};

/// The most the scan times of the three sources of a composition may differ, in seconds.
///
/// The bands of one ABI scan are observed together and share the scan start: the HRIT files of one
/// scan carry the same (or nearly the same) time of frame start for every channel, so the difference
/// between channels of one scan is a few seconds at most. 60 s lets the small offsets of the
/// transmitted times through and refuses the next scan of the full disk (10 or 15 minutes apart) and
/// of the CONUS sector. It is **not** enough on its own to tell two consecutive frames of a mesoscale
/// sector (30 or 60 s apart) from one scan: the Image Manager should pick, for each channel, the file
/// nearest in time to the first one. The value was chosen from the documented behaviour of the scan
/// modes; it was not measured on the files of a real reception in task 104.
pub const SCAN_TOLERANCE_SECONDS: i64 = 60;

/// What the index knows about a source image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceFacts {
    /// The satellite (`GOES-19`), when known.
    pub satellite: Option<String>,
    /// The region (`FD`, `M1`), when known.
    pub region: Option<String>,
    /// The channel as the index stores it (`13`), when the product has one.
    pub channel: Option<String>,
    /// The scan (frame start) time, in milliseconds since the Unix epoch, UTC.
    pub time_unix_ms: i64,
    /// Whether the image is complete (no missing lines).
    pub complete: bool,
    /// Whether every missing part of an image that is not complete is known (ADR-037): such an
    /// image composes, and the composition carries its missing parts.
    pub coverage_known: bool,
    /// Whether the image is a derived version (only originals compose).
    pub derived: bool,
    /// The reception (pass) the image was received in, when known: three images of one reception
    /// belong together even when their satellite or region is not known (ADR-037).
    pub reception: Option<String>,
}

/// Why the sources do not match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MismatchReason {
    /// A role has no source.
    MissingSource,
    /// A role was given two sources.
    DuplicateSource,
    /// The source is a derived version.
    Derived,
    /// The source is not complete.
    Incomplete,
    /// The source has no channel.
    MissingChannel,
    /// The satellite of the source is not known.
    UnknownSatellite,
    /// The satellite differs from the one of the red source.
    DifferentSatellite,
    /// The region of the source is not known.
    UnknownRegion,
    /// The region differs from the one of the red source.
    DifferentRegion,
    /// The scan times are further apart than [`SCAN_TOLERANCE_SECONDS`].
    TimeApart,
    /// The channel of the source is not the one the recipe asks for the role.
    WrongChannel,
}

impl MismatchReason {
    /// A stable code for the API.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::MissingSource => "source_missing",
            Self::DuplicateSource => "source_duplicate",
            Self::Derived => "source_derived",
            Self::Incomplete => "source_incomplete",
            Self::MissingChannel => "channel_missing",
            Self::UnknownSatellite => "satellite_unknown",
            Self::DifferentSatellite => "satellite_different",
            Self::UnknownRegion => "region_unknown",
            Self::DifferentRegion => "region_different",
            Self::TimeApart => "time_apart",
            Self::WrongChannel => "channel_wrong",
        }
    }
}

/// A refusal, naming the roles it is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mismatch {
    /// What failed.
    pub reason: MismatchReason,
    /// The role at fault (for a difference, the one that differs from `against`; for the times, the
    /// latest source).
    pub role: Role,
    /// The role it was compared with, for a difference (the red one; for the times, the earliest).
    pub against: Option<Role>,
}

impl fmt::Display for Mismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let role = self.role;
        match (self.reason, self.against) {
            (MismatchReason::MissingSource, _) => write!(f, "the {role} role has no source"),
            (MismatchReason::DuplicateSource, _) => {
                write!(f, "the {role} role was given more than one source")
            }
            (MismatchReason::Derived, _) => {
                write!(
                    f,
                    "the {role} source is a derived image; only originals compose"
                )
            }
            (MismatchReason::Incomplete, _) => {
                write!(
                    f,
                    "the {role} source is not complete and its missing parts are not known: they \
                     would show as black"
                )
            }
            (MismatchReason::MissingChannel, _) => write!(f, "the {role} source has no channel"),
            (MismatchReason::UnknownSatellite, _) => {
                write!(f, "the satellite of the {role} source is not known")
            }
            (MismatchReason::UnknownRegion, _) => {
                write!(f, "the region of the {role} source is not known")
            }
            (MismatchReason::WrongChannel, _) => {
                write!(
                    f,
                    "the {role} source is not the channel the recipe asks for"
                )
            }
            (reason, Some(against)) => {
                let what = match reason {
                    MismatchReason::DifferentSatellite => "satellite",
                    MismatchReason::DifferentRegion => "region",
                    _ => "scan time",
                };
                if reason == MismatchReason::TimeApart {
                    write!(
                        f,
                        "the scan times of the {role} and {against} sources are more than \
                         {SCAN_TOLERANCE_SECONDS} s apart"
                    )
                } else {
                    write!(
                        f,
                        "the {what} of the {role} source differs from the {against} source"
                    )
                }
            }
            (_, None) => write!(f, "the {role} source does not match"),
        }
    }
}

impl std::error::Error for Mismatch {}

fn known(text: Option<&String>) -> Option<&str> {
    text.map(|t| t.trim()).filter(|t| !t.is_empty())
}

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// Whether two channel identifiers name the same channel: equal, or equal as numbers (`02` and `2`).
#[must_use]
pub fn same_channel(a: &str, b: &str) -> bool {
    fn plain(text: &str) -> &str {
        let text = text.trim();
        if text.bytes().all(|b| b.is_ascii_digit()) {
            let stripped = text.trim_start_matches('0');
            if stripped.is_empty() && !text.is_empty() {
                return "0";
            }
            return stripped;
        }
        text
    }
    plain(a).eq_ignore_ascii_case(plain(b))
}

/// Checks that three sources, one per role, belong to the same observation and can be composed.
///
/// # Errors
///
/// [`Mismatch`] for the first rule that fails (see the module documentation for the order).
pub fn match_sources(sources: &[(Role, SourceFacts)]) -> Result<(), Mismatch> {
    match_sources_within(sources, SCAN_TOLERANCE_SECONDS)
}

fn match_sources_within(
    sources: &[(Role, SourceFacts)],
    tolerance_seconds: i64,
) -> Result<(), Mismatch> {
    let mut facts: [Option<&SourceFacts>; 3] = [None; 3];
    for (role, fact) in sources {
        if facts[role.index()].replace(fact).is_some() {
            return Err(Mismatch {
                reason: MismatchReason::DuplicateSource,
                role: *role,
                against: None,
            });
        }
    }
    let mut ordered: Vec<(Role, &SourceFacts)> = Vec::with_capacity(3);
    for role in ROLES {
        let Some(fact) = facts[role.index()] else {
            return Err(fail(MismatchReason::MissingSource, role, None));
        };
        ordered.push((role, fact));
    }

    // The channel images of one pass: the same reception for all three (ADR-037).
    let one_reception = known(ordered[0].1.reception.as_ref()).is_some_and(|first| {
        ordered[1..]
            .iter()
            .all(|(_, f)| known(f.reception.as_ref()) == Some(first))
    });
    for &(role, fact) in &ordered {
        let reason = if fact.derived {
            Some(MismatchReason::Derived)
        } else if !fact.complete && !fact.coverage_known {
            Some(MismatchReason::Incomplete)
        } else if known(fact.channel.as_ref()).is_none() {
            Some(MismatchReason::MissingChannel)
        } else if !one_reception && known(fact.satellite.as_ref()).is_none() {
            Some(MismatchReason::UnknownSatellite)
        } else if !one_reception && known(fact.region.as_ref()).is_none() {
            Some(MismatchReason::UnknownRegion)
        } else {
            None
        };
        if let Some(reason) = reason {
            return Err(fail(reason, role, None));
        }
    }

    let (first_role, first) = ordered[0];
    for &(role, fact) in &ordered[1..] {
        if let (Some(a), Some(b)) = (
            known(first.satellite.as_ref()),
            known(fact.satellite.as_ref()),
        ) && !same(a, b)
        {
            return Err(fail(
                MismatchReason::DifferentSatellite,
                role,
                Some(first_role),
            ));
        }
    }
    for &(role, fact) in &ordered[1..] {
        if let (Some(a), Some(b)) = (known(first.region.as_ref()), known(fact.region.as_ref()))
            && !same(a, b)
        {
            return Err(fail(
                MismatchReason::DifferentRegion,
                role,
                Some(first_role),
            ));
        }
    }

    // The latest and the earliest, the first of the roles on a tie.
    let mut earliest = ordered[0];
    let mut latest = ordered[0];
    for &item in &ordered[1..] {
        if item.1.time_unix_ms < earliest.1.time_unix_ms {
            earliest = item;
        }
        if item.1.time_unix_ms > latest.1.time_unix_ms {
            latest = item;
        }
    }
    let spread = i128::from(latest.1.time_unix_ms) - i128::from(earliest.1.time_unix_ms);
    if spread > i128::from(tolerance_seconds) * 1000 {
        return Err(fail(MismatchReason::TimeApart, latest.0, Some(earliest.0)));
    }
    Ok(())
}

/// Like [`match_sources`], and also checks that the channel of each source is the one `recipe` asks
/// for its role ([`same_channel`]).
///
/// # Errors
///
/// [`Mismatch`]; a channel that is not the recipe's is [`MismatchReason::WrongChannel`], reported
/// after the checks of [`match_sources`] pass.
pub fn match_recipe(recipe: &Recipe, sources: &[(Role, SourceFacts)]) -> Result<(), Mismatch> {
    match_recipe_within(recipe, sources, SCAN_TOLERANCE_SECONDS)
}

/// Like [`match_recipe`], with the scan times at most `tolerance_seconds` apart: an automatic rule that
/// accepts the neighbouring scan (task 446) asks for more than [`SCAN_TOLERANCE_SECONDS`].
///
/// # Errors
///
/// As [`match_recipe`].
pub fn match_recipe_within(
    recipe: &Recipe,
    sources: &[(Role, SourceFacts)],
    tolerance_seconds: i64,
) -> Result<(), Mismatch> {
    match_sources_within(sources, tolerance_seconds)?;
    for role in ROLES {
        let wanted = recipe.channel(role);
        let has = sources
            .iter()
            .find(|(r, _)| *r == role)
            .and_then(|(_, f)| known(f.channel.as_ref()));
        if !has.is_some_and(|c| same_channel(c, wanted)) {
            return Err(fail(MismatchReason::WrongChannel, role, None));
        }
    }
    Ok(())
}

fn fail(reason: MismatchReason, role: Role, against: Option<Role>) -> Mismatch {
    Mismatch {
        reason,
        role,
        against,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Registry;
    use serde_json::json;

    const T0: i64 = 1_763_000_000_000;

    fn fact(channel: &str) -> SourceFacts {
        SourceFacts {
            satellite: Some("GOES-19".to_owned()),
            region: Some("FD".to_owned()),
            channel: Some(channel.to_owned()),
            time_unix_ms: T0,
            complete: true,
            coverage_known: false,
            derived: false,
            reception: None,
        }
    }

    fn three() -> Vec<(Role, SourceFacts)> {
        vec![
            (Role::Red, fact("7")),
            (Role::Green, fact("13")),
            (Role::Blue, fact("15")),
        ]
    }

    fn edit(role: Role, change: impl FnOnce(&mut SourceFacts)) -> Vec<(Role, SourceFacts)> {
        let mut sources = three();
        change(&mut sources[role.index()].1);
        sources
    }

    #[test]
    fn matching_sources_pass() {
        assert_eq!(match_sources(&three()), Ok(()));
        // The order of the list does not matter.
        let mut reversed = three();
        reversed.reverse();
        assert_eq!(match_sources(&reversed), Ok(()));
        // The same file may feed two roles.
        let mut twice = three();
        twice[1].1 = fact("7");
        assert_eq!(match_sources(&twice), Ok(()));
        // Case and blanks around the satellite and the region are not a difference.
        let mut loose = three();
        loose[2].1.satellite = Some(" goes-19 ".to_owned());
        loose[2].1.region = Some("fd".to_owned());
        assert_eq!(match_sources(&loose), Ok(()));
    }

    #[test]
    fn a_missing_or_repeated_role_is_refused() {
        let mut two = three();
        two.pop();
        assert_eq!(
            match_sources(&two),
            Err(fail(MismatchReason::MissingSource, Role::Blue, None))
        );
        assert_eq!(match_sources(&[]).unwrap_err().role, Role::Red);
        let mut dup = three();
        dup.push((Role::Green, fact("13")));
        assert_eq!(
            match_sources(&dup),
            Err(fail(MismatchReason::DuplicateSource, Role::Green, None))
        );
    }

    #[test]
    fn a_different_satellite_names_the_role_that_differs() {
        let sources = edit(Role::Blue, |f| f.satellite = Some("GOES-18".to_owned()));
        assert_eq!(
            match_sources(&sources),
            Err(fail(
                MismatchReason::DifferentSatellite,
                Role::Blue,
                Some(Role::Red)
            ))
        );
        // A red source that differs makes the others differ from it.
        let sources = edit(Role::Red, |f| f.satellite = Some("GOES-18".to_owned()));
        assert_eq!(
            match_sources(&sources),
            Err(fail(
                MismatchReason::DifferentSatellite,
                Role::Green,
                Some(Role::Red)
            ))
        );
    }

    #[test]
    fn an_unknown_satellite_or_region_is_refused_not_assumed() {
        for value in [None, Some(String::new()), Some("   ".to_owned())] {
            let sources = edit(Role::Green, |f| f.satellite.clone_from(&value));
            assert_eq!(
                match_sources(&sources),
                Err(fail(MismatchReason::UnknownSatellite, Role::Green, None))
            );
            let sources = edit(Role::Red, |f| f.region.clone_from(&value));
            assert_eq!(
                match_sources(&sources),
                Err(fail(MismatchReason::UnknownRegion, Role::Red, None))
            );
        }
    }

    #[test]
    fn a_different_region_is_refused() {
        let sources = edit(Role::Green, |f| f.region = Some("M1".to_owned()));
        assert_eq!(
            match_sources(&sources),
            Err(fail(
                MismatchReason::DifferentRegion,
                Role::Green,
                Some(Role::Red)
            ))
        );
    }

    #[test]
    fn the_scan_time_tolerance_boundary_is_exact() {
        let tolerance_ms = SCAN_TOLERANCE_SECONDS * 1000;
        assert_eq!(SCAN_TOLERANCE_SECONDS, 60);
        // Exactly the tolerance passes, a millisecond more does not.
        let at = edit(Role::Blue, |f| f.time_unix_ms = T0 + tolerance_ms);
        assert_eq!(match_sources(&at), Ok(()));
        let over = edit(Role::Blue, |f| f.time_unix_ms = T0 + tolerance_ms + 1);
        assert_eq!(
            match_sources(&over),
            Err(fail(MismatchReason::TimeApart, Role::Blue, Some(Role::Red)))
        );
        // Earlier is the same as later: the latest is named against the earliest.
        let before = edit(Role::Green, |f| f.time_unix_ms = T0 - tolerance_ms - 1);
        assert_eq!(
            match_sources(&before),
            Err(fail(
                MismatchReason::TimeApart,
                Role::Red,
                Some(Role::Green)
            ))
        );
        // The tolerance is on the whole spread, not on the distance to the red one.
        let mut spread = three();
        spread[1].1.time_unix_ms = T0 - 40_000;
        spread[2].1.time_unix_ms = T0 + 40_000;
        assert_eq!(
            match_sources(&spread),
            Err(fail(
                MismatchReason::TimeApart,
                Role::Blue,
                Some(Role::Green)
            ))
        );
        // The next full disk scan is far beyond it.
        let next = edit(Role::Green, |f| f.time_unix_ms = T0 + 600_000);
        assert!(match_sources(&next).is_err());
        // Extreme values do not overflow.
        let extreme = edit(Role::Green, |f| f.time_unix_ms = i64::MIN);
        assert!(match_sources(&extreme).is_err());
    }

    #[test]
    fn a_derived_source_is_refused() {
        let sources = edit(Role::Green, |f| f.derived = true);
        assert_eq!(
            match_sources(&sources),
            Err(fail(MismatchReason::Derived, Role::Green, None))
        );
    }

    #[test]
    fn an_incomplete_source_is_refused() {
        let sources = edit(Role::Blue, |f| f.complete = false);
        assert_eq!(
            match_sources(&sources),
            Err(fail(MismatchReason::Incomplete, Role::Blue, None))
        );
    }

    #[test]
    fn an_incomplete_source_whose_missing_parts_are_known_composes() {
        let sources = edit(Role::Blue, |f| {
            f.complete = false;
            f.coverage_known = true;
        });
        assert_eq!(match_sources(&sources), Ok(()));
    }

    #[test]
    fn the_images_of_one_reception_need_no_satellite_or_region() {
        let pass = |f: &mut SourceFacts| {
            f.satellite = None;
            f.region = None;
            f.reception = Some("r-pass".to_owned());
        };
        let mut sources = three();
        for (_, fact) in &mut sources {
            pass(fact);
        }
        assert_eq!(match_sources(&sources), Ok(()));
        // Another reception, or one without: the satellite must be known again.
        sources[2].1.reception = Some("r-other".to_owned());
        assert_eq!(
            match_sources(&sources),
            Err(fail(MismatchReason::UnknownSatellite, Role::Red, None))
        );
        sources[2].1.reception = None;
        assert_eq!(
            match_sources(&sources).unwrap_err().reason,
            MismatchReason::UnknownSatellite
        );
        // Known satellites must still agree, and the scan times still be close.
        let mut sources = three();
        for (_, fact) in &mut sources {
            fact.reception = Some("r-pass".to_owned());
        }
        sources[1].1.satellite = Some("GOES-18".to_owned());
        assert_eq!(
            match_sources(&sources).unwrap_err().reason,
            MismatchReason::DifferentSatellite
        );
        let mut sources = three();
        for (_, fact) in &mut sources {
            pass(fact);
        }
        sources[2].1.time_unix_ms = T0 + 61_000;
        assert_eq!(
            match_sources(&sources).unwrap_err().reason,
            MismatchReason::TimeApart
        );
    }

    #[test]
    fn a_source_without_channel_is_refused() {
        for value in [None, Some(String::new())] {
            let sources = edit(Role::Red, |f| f.channel.clone_from(&value));
            assert_eq!(
                match_sources(&sources),
                Err(fail(MismatchReason::MissingChannel, Role::Red, None))
            );
        }
    }

    #[test]
    fn the_first_failure_in_the_documented_order_is_the_one_reported() {
        // Blue is derived and green has another satellite: the per-source rule comes first.
        let mut sources = three();
        sources[2].1.derived = true;
        sources[1].1.satellite = Some("GOES-18".to_owned());
        assert_eq!(
            match_sources(&sources).unwrap_err().reason,
            MismatchReason::Derived
        );
        // Red is incomplete and blue derived: the roles are visited red first.
        sources[0].1.complete = false;
        assert_eq!(
            match_sources(&sources).unwrap_err(),
            fail(MismatchReason::Incomplete, Role::Red, None)
        );
    }

    #[test]
    fn every_refusal_has_a_message_and_a_distinct_code() {
        let reasons = [
            MismatchReason::MissingSource,
            MismatchReason::DuplicateSource,
            MismatchReason::Derived,
            MismatchReason::Incomplete,
            MismatchReason::MissingChannel,
            MismatchReason::UnknownSatellite,
            MismatchReason::DifferentSatellite,
            MismatchReason::UnknownRegion,
            MismatchReason::DifferentRegion,
            MismatchReason::TimeApart,
            MismatchReason::WrongChannel,
        ];
        let mut codes: Vec<&str> = reasons.iter().map(|r| r.code()).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), reasons.len());
        for reason in reasons {
            for against in [None, Some(Role::Red)] {
                let text = fail(reason, Role::Green, against).to_string();
                assert!(text.contains("green"), "{text}");
            }
        }
        let text = fail(MismatchReason::TimeApart, Role::Blue, Some(Role::Red)).to_string();
        assert!(text.contains("blue") && text.contains("red") && text.contains("60"));
    }

    #[test]
    fn channels_equal_as_numbers_are_the_same_channel() {
        assert!(same_channel("13", "13"));
        assert!(same_channel("02", "2"));
        assert!(same_channel("2", "02"));
        assert!(same_channel("0", "00"));
        assert!(!same_channel("2", "12"));
        assert!(!same_channel("13", "14"));
        assert!(same_channel("L2", "l2"));
        assert!(!same_channel("", "0"));
    }

    #[test]
    fn the_recipe_channels_must_be_the_ones_of_the_sources() {
        let recipe = crate::compose::Recipe::from_json(
            &json!({"schema": 1, "name": "x", "roles": {
                "red": {"channel": "07"}, "green": {"channel": "13"}, "blue": {"channel": "15"}}}),
            &Registry::standard(),
        )
        .unwrap();
        assert_eq!(match_recipe(&recipe, &three()), Ok(()));
        let swapped = vec![
            (Role::Red, fact("13")),
            (Role::Green, fact("7")),
            (Role::Blue, fact("15")),
        ];
        assert_eq!(
            match_recipe(&recipe, &swapped),
            Err(fail(MismatchReason::WrongChannel, Role::Red, None))
        );
        // The other rules still come first.
        let derived = edit(Role::Blue, |f| f.derived = true);
        assert_eq!(
            match_recipe(&recipe, &derived).unwrap_err().reason,
            MismatchReason::Derived
        );
    }
}
