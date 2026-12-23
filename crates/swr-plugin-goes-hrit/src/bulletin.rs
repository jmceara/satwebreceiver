// SPDX-License-Identifier: GPL-3.0-or-later

//! Weather bulletin classification (task 216, ADR-019): a deterministic parser that turns the bytes
//! of one EMWIN text bulletin into a structured [`Bulletin`] — WMO abbreviated heading, AWIPS
//! product identifier, UGC strings, P-VTEC strings, `LAT...LON` polygons, headlines, a class and
//! the retention keys. The rules, their sources and their status are in
//! `docs/protocols/weather-bulletins.md`.
//!
//! A pure function over bytes: no I/O, no panics, and nothing is allocated beyond a small multiple
//! of the bulletin size (UGC ranges are stored as ranges, never expanded). A line that looks
//! structured but does not follow its grammar never aborts the bulletin: it is listed in
//! [`Bulletin::unparsed`] and the rest is still parsed. A bulletin that is not of NWS origin is
//! classified by its heading only and marked [`BulletinFormat::NotParsed`]; no field is guessed.

use crate::emwin::WmoHeading;

/// How far the content of a bulletin was parsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BulletinFormat {
    /// An NWS bulletin: heading, AWIPS identifier and the NWS structures were parsed.
    Nws,
    /// Heading only: the origin is not the NWS (or no heading was found); the body is not parsed.
    NotParsed,
}

/// The class of a bulletin, used by filtering, retention and alerts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BulletinClass {
    /// Warnings, watches, advisories and statements that carry an event.
    Alert,
    /// Forecasts and outlooks.
    Forecast,
    /// Surface observations and climate reports.
    Observation,
    /// Aviation products (TAF and similar).
    Aviation,
    /// River, flood and hydrometeorological data.
    Hydrology,
    /// Marine and coastal products.
    Marine,
    /// Everything else, including unknown categories.
    Other,
}

impl BulletinClass {
    /// Stable lower-case name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Alert => "alert",
            Self::Forecast => "forecast",
            Self::Observation => "observation",
            Self::Aviation => "aviation",
            Self::Hydrology => "hydrology",
            Self::Marine => "marine",
            Self::Other => "other",
        }
    }
}

/// Kind of the `BBB` indicator of the heading (WMO Manual 386).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevisionKind {
    /// `RR`: delayed.
    Delayed,
    /// `AA`: amended.
    Amended,
    /// `CC`: corrected.
    Corrected,
    /// A `BBB` whose first two letters are none of the above.
    Other,
}

/// The revision indicated by the `BBB` group of the heading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Revision {
    /// What the first two letters mean.
    pub kind: RevisionKind,
    /// The `BBB` as written (`RRA`, `CCB`…).
    pub bbb: String,
}

/// The AWIPS product identifier (`NNNxxx`), the line after the heading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Awips {
    /// The identifier as written, trimmed (`SVSPAH`, `RWRAK`).
    pub text: String,
    /// The product category: its first three letters.
    pub category: String,
    /// The rest: the site or area part (one to three characters).
    pub site: String,
}

/// County or zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UgcKind {
    /// `C`: county (or parish, independent city…).
    County,
    /// `Z`: public forecast zone.
    Zone,
}

/// An inclusive range of UGC numbers (`325>330`); a single number has `first == last`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UgcRange {
    /// First number.
    pub first: u16,
    /// Last number, `>= first`.
    pub last: u16,
}

/// The numbers of one state and kind within a UGC string.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UgcGroup {
    /// Two-letter state (or marine area) code.
    pub state: String,
    /// County or zone.
    pub kind: UgcKind,
    /// The numbers, as ranges in the order written.
    pub ranges: Vec<UgcRange>,
}

impl UgcGroup {
    /// The numbers of the group, expanded lazily.
    pub fn numbers(&self) -> impl Iterator<Item = u16> + '_ {
        self.ranges.iter().flat_map(|r| r.first..=r.last)
    }

    /// How many numbers the group names.
    #[must_use]
    pub fn count(&self) -> usize {
        self.ranges
            .iter()
            .map(|r| usize::from(r.last - r.first) + 1)
            .sum()
    }
}

/// The expiry `DDHHMM` that ends a UGC string. It carries no month or year: they are not in the
/// bulletin and are not guessed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UgcExpiry {
    /// Day of the month, 1–31.
    pub day: u8,
    /// Hour (UTC), 0–23.
    pub hour: u8,
    /// Minute, 0–59.
    pub minute: u8,
}

/// One UGC string: its groups and its expiry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UgcString {
    /// Groups in the order written.
    pub groups: Vec<UgcGroup>,
    /// Expiry time.
    pub expiry: UgcExpiry,
}

/// The action code of a P-VTEC string.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VtecAction {
    /// New event.
    New,
    /// Event continued.
    Con,
    /// Event extended in time.
    Ext,
    /// Event extended in area.
    Exa,
    /// Event expanded in both.
    Exb,
    /// Upgraded.
    Upg,
    /// Cancelled.
    Can,
    /// Expired.
    Exp,
    /// Correction.
    Cor,
    /// Routine.
    Rou,
}

impl VtecAction {
    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "NEW" => Self::New,
            "CON" => Self::Con,
            "EXT" => Self::Ext,
            "EXA" => Self::Exa,
            "EXB" => Self::Exb,
            "UPG" => Self::Upg,
            "CAN" => Self::Can,
            "EXP" => Self::Exp,
            "COR" => Self::Cor,
            "ROU" => Self::Rou,
            _ => return None,
        })
    }
}

/// A time of a VTEC string (`yymmddThhnnZ`). The two-digit year is read as 20yy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VtecTime {
    /// Year, 2000–2099.
    pub year: u16,
    /// Month, 1–12.
    pub month: u8,
    /// Day, 1–31.
    pub day: u8,
    /// Hour, 0–23.
    pub hour: u8,
    /// Minute, 0–59.
    pub minute: u8,
}

/// A P-VTEC string: `/k.aaa.cccc.pp.s.####.yymmddThhnnZ-yymmddThhnnZ/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Vtec {
    /// Product class: `O` operational, `T` test, `E` experimental, `X` experimental VTEC.
    pub product_class: char,
    /// Action.
    pub action: VtecAction,
    /// Issuing office (four letters).
    pub office: String,
    /// Phenomenon (two letters, `TO`, `SV`, `WS`…).
    pub phenomenon: String,
    /// Significance (one letter, `W`, `A`, `Y`…).
    pub significance: char,
    /// Event tracking number.
    pub tracking: u16,
    /// Begin; `None` when the string says `000000T0000Z` (already in effect or not specified).
    pub begin: Option<VtecTime>,
    /// End; `None` when `000000T0000Z` (until further notice).
    pub end: Option<VtecTime>,
}

impl Vtec {
    /// The event identifier a later bulletin about the same event shares: office, phenomenon,
    /// significance and tracking number.
    #[must_use]
    pub fn event_key(&self) -> String {
        format!(
            "{}.{}.{}.{:04}",
            self.office, self.phenomenon, self.significance, self.tracking
        )
    }
}

/// A `LAT...LON` polygon, in the units written: hundredths of a degree, with the longitude as the
/// bulletin writes it (west positive); nothing is converted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Polygon {
    /// `(latitude, longitude)` pairs in hundredths of a degree.
    pub points: Vec<(u16, u32)>,
}

/// One segment of a bulletin: what lies between two `$$` lines and carries a UGC string, VTEC,
/// polygon or headline.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Segment {
    /// UGC strings.
    pub ugc: Vec<UgcString>,
    /// P-VTEC strings.
    pub vtec: Vec<Vtec>,
    /// `LAT...LON` polygons.
    pub polygons: Vec<Polygon>,
    /// Headlines (`...TEXT...`), without the dots.
    pub headlines: Vec<String>,
}

impl Segment {
    fn is_empty(&self) -> bool {
        self.ugc.is_empty()
            && self.vtec.is_empty()
            && self.polygons.is_empty()
            && self.headlines.is_empty()
    }
}

/// A line that looked structured and did not parse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnparsedLine {
    /// 1-based line number in the bulletin.
    pub line: usize,
    /// The line, cut at 120 characters.
    pub text: String,
    /// Why.
    pub reason: &'static str,
}

/// The structured record of one bulletin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bulletin {
    /// How far the content was parsed.
    pub format: BulletinFormat,
    /// Why the body was not parsed, when `format` is `NotParsed`.
    pub not_parsed_reason: Option<&'static str>,
    /// The WMO abbreviated heading, when the first line is one.
    pub heading: Option<WmoHeading>,
    /// The revision of the `BBB` group, when present.
    pub revision: Option<Revision>,
    /// The AWIPS identifier of an NWS bulletin, when there is one.
    pub awips: Option<Awips>,
    /// The class.
    pub class: BulletinClass,
    /// The segments (NWS only), in order.
    pub segments: Vec<Segment>,
    /// The stations (observations) or airports (aviation) the reports name, in order, without
    /// repetition (NWS only).
    pub stations: Vec<String>,
    /// What a newer bulletin replaces: `kind:value` keys (`vtec:`, `station:`, `airport:`,
    /// `product:`, `heading:`); a bulletin replaces older ones that share any key.
    pub retention_keys: Vec<String>,
    /// Structured-looking lines that failed to parse.
    pub unparsed: Vec<UnparsedLine>,
}

impl Bulletin {
    /// All UGC strings of all segments.
    pub fn ugc(&self) -> impl Iterator<Item = &UgcString> {
        self.segments.iter().flat_map(|s| s.ugc.iter())
    }

    /// All P-VTEC strings of all segments.
    pub fn vtec(&self) -> impl Iterator<Item = &Vtec> {
        self.segments.iter().flat_map(|s| s.vtec.iter())
    }

    /// All polygons of all segments.
    pub fn polygons(&self) -> impl Iterator<Item = &Polygon> {
        self.segments.iter().flat_map(|s| s.polygons.iter())
    }

    /// All headlines of all segments.
    pub fn headlines(&self) -> impl Iterator<Item = &str> {
        self.segments
            .iter()
            .flat_map(|s| s.headlines.iter().map(String::as_str))
    }
}

// ---- Category table. ----

/// AWIPS category (first three letters) to class, with the source of each entry. Entries come from
/// the NWS product category list of Directive 10-1701 (text product formats) and the public AWIPS
/// product list; a category not listed is `other` (`docs/protocols/weather-bulletins.md`).
pub const CATEGORY_TABLE: &[(&str, BulletinClass)] = &[
    // Warnings, watches, advisories and statements that carry an event.
    ("TOR", BulletinClass::Alert),
    ("SVR", BulletinClass::Alert),
    ("SVS", BulletinClass::Alert),
    ("FFW", BulletinClass::Alert),
    ("FFS", BulletinClass::Alert),
    ("FFA", BulletinClass::Alert),
    ("FLW", BulletinClass::Alert),
    ("FLS", BulletinClass::Alert),
    ("FLA", BulletinClass::Alert),
    ("WSW", BulletinClass::Alert),
    ("NPW", BulletinClass::Alert),
    ("RFW", BulletinClass::Alert),
    ("CFW", BulletinClass::Alert),
    ("MWW", BulletinClass::Alert),
    ("SMW", BulletinClass::Alert),
    ("EWW", BulletinClass::Alert),
    ("SPS", BulletinClass::Alert),
    ("HLS", BulletinClass::Alert),
    ("TCV", BulletinClass::Alert),
    ("WCN", BulletinClass::Alert),
    ("DSW", BulletinClass::Alert),
    ("AVW", BulletinClass::Alert),
    ("AVA", BulletinClass::Alert),
    ("TSU", BulletinClass::Alert),
    ("CEM", BulletinClass::Alert),
    ("EQR", BulletinClass::Alert),
    ("SQW", BulletinClass::Alert),
    // Forecasts and outlooks.
    ("AFD", BulletinClass::Forecast),
    ("AFM", BulletinClass::Forecast),
    ("ZFP", BulletinClass::Forecast),
    ("PFM", BulletinClass::Forecast),
    ("FWF", BulletinClass::Forecast),
    ("FWS", BulletinClass::Forecast),
    ("SFT", BulletinClass::Forecast),
    ("SFP", BulletinClass::Forecast),
    ("SRF", BulletinClass::Forecast),
    ("HWO", BulletinClass::Forecast),
    ("TWO", BulletinClass::Forecast),
    ("TWD", BulletinClass::Forecast),
    ("TWS", BulletinClass::Forecast),
    ("TCD", BulletinClass::Forecast),
    ("TCP", BulletinClass::Forecast),
    ("TCM", BulletinClass::Forecast),
    ("QPF", BulletinClass::Forecast),
    // Observations and climate reports.
    ("RWR", BulletinClass::Observation),
    ("CLI", BulletinClass::Observation),
    ("CLM", BulletinClass::Observation),
    ("CF6", BulletinClass::Observation),
    ("OBS", BulletinClass::Observation),
    // Aviation.
    ("TAF", BulletinClass::Aviation),
    ("AWW", BulletinClass::Aviation),
    // Hydrology.
    ("RVA", BulletinClass::Hydrology),
    ("RVD", BulletinClass::Hydrology),
    ("RVF", BulletinClass::Hydrology),
    ("RVM", BulletinClass::Hydrology),
    ("RVS", BulletinClass::Hydrology),
    ("RRA", BulletinClass::Hydrology),
    ("RRM", BulletinClass::Hydrology),
    ("RRS", BulletinClass::Hydrology),
    ("ESF", BulletinClass::Hydrology),
    ("HYD", BulletinClass::Hydrology),
    // Marine and coastal.
    ("CWF", BulletinClass::Marine),
    ("OFF", BulletinClass::Marine),
    ("HSF", BulletinClass::Marine),
    ("GLF", BulletinClass::Marine),
    ("NSH", BulletinClass::Marine),
    ("TID", BulletinClass::Marine),
];

/// WMO `T1T2` (data type designator) to class, used only when the bulletin has no AWIPS
/// identifier or is not of NWS origin (WMO Manual 386, table A).
pub const DESIGNATOR_TABLE: &[(&str, BulletinClass)] = &[
    ("SA", BulletinClass::Observation),
    ("SP", BulletinClass::Observation),
    ("SM", BulletinClass::Observation),
    ("SI", BulletinClass::Observation),
    ("SN", BulletinClass::Observation),
    ("FT", BulletinClass::Aviation),
    ("FC", BulletinClass::Aviation),
    ("UA", BulletinClass::Aviation),
    ("WS", BulletinClass::Aviation),
    ("WA", BulletinClass::Aviation),
];

/// Class of an AWIPS category (`other` when not in the table).
#[must_use]
pub fn class_of_category(category: &str) -> BulletinClass {
    CATEGORY_TABLE
        .iter()
        .find(|(c, _)| *c == category)
        .map_or(BulletinClass::Other, |(_, class)| *class)
}

/// Class of a WMO designator `T1T2` (`other` when not in the table).
#[must_use]
pub fn class_of_designator(ttaaii: &str) -> BulletinClass {
    let t = ttaaii.get(..2).unwrap_or("");
    DESIGNATOR_TABLE
        .iter()
        .find(|(c, _)| *c == t)
        .map_or(BulletinClass::Other, |(_, class)| *class)
}

/// Whether the originating centre `CCCC` is an NWS office: `K…` (contiguous US), `P…` (Alaska,
/// Hawaii, Pacific), `TJSJ` (San Juan) and `NSTU` (Pago Pago).
#[must_use]
pub fn is_nws_origin(cccc: &str) -> bool {
    cccc.starts_with('K') || cccc.starts_with('P') || cccc == "TJSJ" || cccc == "NSTU"
}

// ---- Parsing. ----

const MAX_UNPARSED: usize = 64;
const MAX_TEXT: usize = 120;
const MAX_HEADLINE_LINES: usize = 6;

fn num<T: std::str::FromStr>(text: &str) -> Option<T> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Parses `TTAAii CCCC DDHHMM [BBB]`.
fn parse_heading(line: &str) -> Option<WmoHeading> {
    let mut it = line.split_ascii_whitespace();
    let (ttaaii, cccc, yygggg) = (it.next()?, it.next()?, it.next()?);
    let bbb = it.next();
    if it.next().is_some() {
        return None;
    }
    let tb = ttaaii.as_bytes();
    let ok = tb.len() == 6
        && tb.iter().take(4).all(u8::is_ascii_uppercase)
        && tb.iter().skip(4).all(u8::is_ascii_digit)
        && cccc.len() == 4
        && cccc.bytes().all(|b| b.is_ascii_uppercase())
        && yygggg.len() == 6
        && yygggg.bytes().all(|b| b.is_ascii_digit())
        && bbb.is_none_or(|b| b.len() == 3 && b.bytes().all(|c| c.is_ascii_uppercase()));
    ok.then(|| WmoHeading {
        ttaaii: ttaaii.to_owned(),
        cccc: cccc.to_owned(),
        yygggg: yygggg.to_owned(),
        bbb: bbb.map(str::to_owned),
    })
}

fn revision_of(bbb: &str) -> Revision {
    let kind = match bbb.get(..2) {
        Some("RR") => RevisionKind::Delayed,
        Some("AA") => RevisionKind::Amended,
        Some("CC") => RevisionKind::Corrected,
        _ => RevisionKind::Other,
    };
    Revision {
        kind,
        bbb: bbb.to_owned(),
    }
}

/// The AWIPS identifier of the line after the heading: four to six letters or digits, the first
/// three being the category; `METAR` and `SPECI` are report keywords, not identifiers.
fn parse_awips(line: &str) -> Option<Awips> {
    let text = line.trim();
    let ok = (4..=6).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && text.bytes().take(3).all(|b| b.is_ascii_uppercase())
        && !matches!(text, "METAR" | "SPECI");
    ok.then(|| Awips {
        text: text.to_owned(),
        category: text[..3].to_owned(),
        site: text[3..].to_owned(),
    })
}

fn is_ugc_start(line: &str) -> bool {
    let b = line.as_bytes();
    b.len() >= 6
        && b[0].is_ascii_uppercase()
        && b[1].is_ascii_uppercase()
        && (b[2] == b'C' || b[2] == b'Z')
        && b[3..6].iter().all(u8::is_ascii_digit)
        && line.bytes().all(is_ugc_byte)
}

fn is_ugc_byte(b: u8) -> bool {
    b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-' || b == b'>'
}

/// Parses a complete UGC string (`SSFNNN[-NNN][>NNN]…-DDHHMM-`).
fn parse_ugc(text: &str) -> Result<UgcString, &'static str> {
    // The closing '-' is the rule; some products (regional roundups) omit it after the expiry.
    let body = text.strip_suffix('-').unwrap_or(text);
    let mut tokens: Vec<&str> = body.split('-').collect();
    let expiry = tokens.pop().ok_or("ugc string has no expiry")?;
    let expiry = parse_expiry(expiry).ok_or("ugc expiry is not DDHHMM")?;
    let mut groups: Vec<UgcGroup> = Vec::new();
    for token in tokens {
        let tb = token.as_bytes();
        let rest = if tb.len() >= 3
            && tb[..2].iter().all(u8::is_ascii_uppercase)
            && !tb[2].is_ascii_digit()
        {
            let kind = match tb[2] {
                b'C' => UgcKind::County,
                b'Z' => UgcKind::Zone,
                _ => return Err("ugc state group is neither C nor Z"),
            };
            groups.push(UgcGroup {
                state: token[..2].to_owned(),
                kind,
                ranges: Vec::new(),
            });
            &token[3..]
        } else {
            token
        };
        let group = groups
            .last_mut()
            .ok_or("ugc string does not start with a state group")?;
        let (first, last) = match rest.split_once('>') {
            Some((a, b)) => (a, b),
            None => (rest, rest),
        };
        if first.len() != 3 || last.len() != 3 {
            return Err("ugc number is not three digits");
        }
        let (first, last): (u16, u16) = (
            num(first).ok_or("ugc number is not numeric")?,
            num(last).ok_or("ugc number is not numeric")?,
        );
        if last < first {
            return Err("ugc range ends before it starts");
        }
        group.ranges.push(UgcRange { first, last });
    }
    if groups.is_empty() {
        return Err("ugc string has no group");
    }
    Ok(UgcString { groups, expiry })
}

fn parse_expiry(text: &str) -> Option<UgcExpiry> {
    if text.len() != 6 || !text.is_ascii() {
        return None;
    }
    let (day, hour, minute): (u8, u8, u8) =
        (num(&text[0..2])?, num(&text[2..4])?, num(&text[4..6])?);
    ((1..=31).contains(&day) && hour <= 23 && minute <= 59).then_some(UgcExpiry {
        day,
        hour,
        minute,
    })
}

/// A parsed VTEC time field.
enum TimeField {
    /// `000000T0000Z`.
    Unset,
    /// A time.
    At(VtecTime),
}

impl TimeField {
    fn time(self) -> Option<VtecTime> {
        match self {
            Self::Unset => None,
            Self::At(t) => Some(t),
        }
    }
}

/// `yymmddThhnnZ`.
fn parse_vtec_time(text: &str) -> Option<TimeField> {
    let b = text.as_bytes();
    if b.len() != 12 || !text.is_ascii() || b[6] != b'T' || b[11] != b'Z' {
        return None;
    }
    if text == "000000T0000Z" {
        return Some(TimeField::Unset);
    }
    let (yy, month, day, hour, minute): (u16, u8, u8, u8, u8) = (
        num(&text[0..2])?,
        num(&text[2..4])?,
        num(&text[4..6])?,
        num(&text[7..9])?,
        num(&text[9..11])?,
    );
    ((1..=12).contains(&month) && (1..=31).contains(&day) && hour <= 23 && minute <= 59).then_some(
        TimeField::At(VtecTime {
            year: 2000 + yy,
            month,
            day,
            hour,
            minute,
        }),
    )
}

/// Parses a P-VTEC line (the whole line is the string).
fn parse_vtec(line: &str) -> Result<Vtec, &'static str> {
    if !line.is_ascii() {
        return Err("vtec string is not ASCII");
    }
    let inner = line
        .strip_prefix('/')
        .and_then(|l| l.strip_suffix('/'))
        .ok_or("vtec string is not enclosed in '/'")?;
    let fields: Vec<&str> = inner.split('.').collect();
    let [
        class,
        action,
        office,
        phenomenon,
        significance,
        tracking,
        times,
    ] = fields.as_slice()
    else {
        return Err("vtec string does not have seven fields");
    };
    let product_class = match *class {
        "O" => 'O',
        "T" => 'T',
        "E" => 'E',
        "X" => 'X',
        _ => return Err("vtec product class is not O, T, E or X"),
    };
    let action = VtecAction::parse(action).ok_or("vtec action is unknown")?;
    if office.len() != 4 || !office.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err("vtec office is not four letters");
    }
    if phenomenon.len() != 2 || !phenomenon.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err("vtec phenomenon is not two letters");
    }
    let [significance] = significance.as_bytes() else {
        return Err("vtec significance is not one letter");
    };
    if !significance.is_ascii_uppercase() {
        return Err("vtec significance is not one letter");
    }
    if tracking.len() != 4 {
        return Err("vtec tracking number is not four digits");
    }
    let tracking = num(tracking).ok_or("vtec tracking number is not numeric")?;
    let (begin, end) = times
        .split_once('-')
        .ok_or("vtec times are not begin-end")?;
    let begin = parse_vtec_time(begin)
        .ok_or("vtec begin time is invalid")?
        .time();
    let end = parse_vtec_time(end)
        .ok_or("vtec end time is invalid")?
        .time();
    Ok(Vtec {
        product_class,
        action,
        office: (*office).to_owned(),
        phenomenon: (*phenomenon).to_owned(),
        significance: char::from(*significance),
        tracking,
        begin,
        end,
    })
}

/// H-VTEC lines (`/NWSLI.s.ic.begin.crest.end.r/`) are recognized and skipped: they are not decoded.
fn is_hvtec(line: &str) -> bool {
    let Some(inner) = line.strip_prefix('/').and_then(|l| l.strip_suffix('/')) else {
        return false;
    };
    let f: Vec<&str> = inner.split('.').collect();
    f.len() == 7
        && f[0].len() == 5
        && f[0]
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && f[1].len() == 1
        && f[2].len() == 2
}

/// Parses the number tokens of a `LAT...LON` block.
fn parse_polygon(tokens: &[&str]) -> Result<Polygon, &'static str> {
    if tokens.is_empty() || !tokens.len().is_multiple_of(2) {
        return Err("polygon has no points or an odd number of values");
    }
    let mut points = Vec::with_capacity(tokens.len() / 2);
    for pair in tokens.chunks(2) {
        let [lat, lon] = pair else {
            return Err("polygon has an odd number of values");
        };
        if lat.len() != 4 || !(4..=5).contains(&lon.len()) {
            return Err("polygon value has an unexpected length");
        }
        let lat: u16 = num(lat).ok_or("polygon value is not numeric")?;
        let lon: u32 = num(lon).ok_or("polygon value is not numeric")?;
        if lat > 9000 || lon > 36000 {
            return Err("polygon value is out of range");
        }
        points.push((lat, lon));
    }
    Ok(Polygon { points })
}

fn cut(text: &str) -> String {
    text.chars().take(MAX_TEXT).collect()
}

struct Parser {
    segments: Vec<Segment>,
    current: Segment,
    unparsed: Vec<UnparsedLine>,
}

impl Parser {
    fn fail(&mut self, line: usize, text: &str, reason: &'static str) {
        if self.unparsed.len() < MAX_UNPARSED {
            self.unparsed.push(UnparsedLine {
                line,
                text: cut(text),
                reason,
            });
        }
    }

    fn close_segment(&mut self) {
        let done = std::mem::take(&mut self.current);
        if !done.is_empty() {
            self.segments.push(done);
        }
    }
}

/// Splits on `\n`, dropping every trailing `\r` (EMWIN text uses `\r\r\n`).
fn lines(text: &str) -> Vec<&str> {
    text.split('\n').map(|l| l.trim_end_matches('\r')).collect()
}

/// A report keyword that precedes the station or airport in METAR and TAF text.
fn is_report_keyword(token: &str) -> bool {
    matches!(
        token,
        "METAR" | "SPECI" | "TAF" | "AMD" | "COR" | "RTD" | "CCA" | "CCB"
    )
}

fn stations_of(body: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let text = body.join("\n");
    for report in text.split('=') {
        let station = report
            .split_ascii_whitespace()
            .find(|t| !is_report_keyword(t));
        if let Some(t) = station
            && t.len() == 4
            && t.as_bytes()[0].is_ascii_uppercase()
            && t.bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && !out.iter().any(|s| s == t)
        {
            out.push(t.to_owned());
        }
    }
    out
}

/// Parses the bytes of one bulletin. Never panics; see the module documentation.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn parse(bytes: &[u8]) -> Bulletin {
    let text = String::from_utf8_lossy(bytes);
    let all = lines(&text);
    // The heading is the first line that holds anything other than whitespace or control codes.
    let first = all
        .iter()
        .position(|l| l.chars().any(|c| !c.is_whitespace() && !c.is_control()));
    let heading = first.and_then(|i| {
        parse_heading(all[i].trim_matches(|c: char| c.is_control() || c.is_whitespace()))
    });
    let (Some(first), Some(heading)) = (first, heading) else {
        return Bulletin {
            format: BulletinFormat::NotParsed,
            not_parsed_reason: Some("no WMO abbreviated heading"),
            heading: None,
            revision: None,
            awips: None,
            class: BulletinClass::Other,
            segments: Vec::new(),
            stations: Vec::new(),
            retention_keys: Vec::new(),
            unparsed: Vec::new(),
        };
    };
    let revision = heading.bbb.as_deref().map(revision_of);
    let heading_key = format!("heading:{}:{}", heading.ttaaii, heading.cccc);

    if !is_nws_origin(&heading.cccc) {
        let class = class_of_designator(&heading.ttaaii);
        return Bulletin {
            format: BulletinFormat::NotParsed,
            not_parsed_reason: Some("not an NWS bulletin: classified by heading only"),
            heading: Some(heading),
            revision,
            awips: None,
            class,
            segments: Vec::new(),
            stations: Vec::new(),
            retention_keys: vec![heading_key],
            unparsed: Vec::new(),
        };
    }

    // The line after the heading is the AWIPS identifier when it has that shape.
    let awips = all.get(first + 1).and_then(|l| parse_awips(l));
    let body_start = first + 1 + usize::from(awips.is_some());
    let class = awips.as_ref().map_or_else(
        || class_of_designator(&heading.ttaaii),
        |a| class_of_category(&a.category),
    );
    // Headlines are decoded for alert products only: elsewhere `...text...` lines are area names.
    let headlines = class == BulletinClass::Alert;
    let mut p = Parser {
        segments: Vec::new(),
        current: Segment::default(),
        unparsed: Vec::new(),
    };
    let mut i = body_start;
    while i < all.len() {
        let line = all[i].trim_end();
        let number = i + 1;
        if line.trim() == "$$" {
            p.close_segment();
            i += 1;
            continue;
        }
        if is_ugc_start(line) {
            // A UGC string runs to the line that ends with the expiry.
            let mut joined = line.to_owned();
            let mut j = i;
            let mut ok = true;
            while !ends_with_expiry(&joined) {
                j += 1;
                match all.get(j).map(|l| l.trim_end()) {
                    Some(next) if !next.is_empty() && next.bytes().all(is_ugc_byte) => {
                        joined.push_str(next);
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                match parse_ugc(&joined) {
                    Ok(u) => p.current.ugc.push(u),
                    Err(reason) => p.fail(number, line, reason),
                }
                i = j + 1;
            } else {
                p.fail(number, line, "ugc string has no expiry");
                i += 1;
            }
            continue;
        }
        if line.starts_with("/O.")
            || line.starts_with("/T.")
            || line.starts_with("/E.")
            || line.starts_with("/X.")
        {
            match parse_vtec(line.trim()) {
                Ok(v) => p.current.vtec.push(v),
                Err(reason) => p.fail(number, line, reason),
            }
            i += 1;
            continue;
        }
        if is_hvtec(line.trim()) {
            i += 1;
            continue;
        }
        if let Some(rest) = line.strip_prefix("LAT...LON") {
            let mut tokens: Vec<&str> = rest.split_ascii_whitespace().collect();
            let mut j = i + 1;
            while let Some(next) = all.get(j).map(|l| l.trim()) {
                if next.is_empty() || !next.bytes().all(|b| b.is_ascii_digit() || b == b' ') {
                    break;
                }
                tokens.extend(next.split_ascii_whitespace());
                j += 1;
            }
            match parse_polygon(&tokens) {
                Ok(poly) => p.current.polygons.push(poly),
                Err(reason) => p.fail(number, line, reason),
            }
            i = j;
            continue;
        }
        if headlines && line.starts_with("...") && line.len() > 3 {
            // A headline ends on the line that ends with "...", within a few lines.
            let mut parts: Vec<&str> = Vec::new();
            let mut j = i;
            let mut closed = false;
            while j < all.len() && j < i + MAX_HEADLINE_LINES {
                let l = all[j].trim();
                if l.is_empty() {
                    break;
                }
                parts.push(l);
                if l.ends_with("...") && !(j == i && l.len() <= 6) {
                    closed = true;
                    break;
                }
                j += 1;
            }
            if closed && (!p.current.ugc.is_empty() || !p.current.vtec.is_empty()) {
                let joined = parts.join(" ");
                let inner = joined
                    .trim_start_matches('.')
                    .trim_end_matches('.')
                    .trim()
                    .to_owned();
                if !inner.is_empty() {
                    p.current.headlines.push(inner);
                }
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    p.close_segment();

    let (segments, unparsed) = (p.segments, p.unparsed);
    let body = all.get(body_start..).unwrap_or(&[]);
    let stations = if awips.as_ref().is_none_or(|a| a.category == "TAF")
        && matches!(class, BulletinClass::Observation | BulletinClass::Aviation)
    {
        stations_of(body)
    } else {
        Vec::new()
    };
    let retention_keys = retention_keys(
        class,
        &heading,
        awips.as_ref(),
        &segments,
        &stations,
        heading_key,
    );
    Bulletin {
        format: BulletinFormat::Nws,
        not_parsed_reason: None,
        heading: Some(heading),
        revision,
        awips,
        class,
        segments,
        stations,
        retention_keys,
        unparsed,
    }
}

fn ends_with_expiry(joined: &str) -> bool {
    let body = joined.strip_suffix('-').unwrap_or(joined);
    let tail = body.rsplit('-').next().unwrap_or("");
    tail.len() == 6 && tail.bytes().all(|b| b.is_ascii_digit())
}

fn push_key(keys: &mut Vec<String>, key: String) {
    if !keys.contains(&key) {
        keys.push(key);
    }
}

fn retention_keys(
    class: BulletinClass,
    heading: &WmoHeading,
    awips: Option<&Awips>,
    segments: &[Segment],
    stations: &[String],
    heading_key: String,
) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    if class == BulletinClass::Alert {
        for v in segments.iter().flat_map(|s| s.vtec.iter()) {
            push_key(&mut keys, format!("vtec:{}", v.event_key()));
        }
    }
    if !stations.is_empty() {
        let kind = if class == BulletinClass::Aviation {
            "airport"
        } else {
            "station"
        };
        for s in stations {
            push_key(&mut keys, format!("{kind}:{s}"));
        }
    }
    if keys.is_empty() {
        match awips {
            Some(a) => push_key(&mut keys, format!("product:{}:{}", heading.cccc, a.text)),
            None => push_key(&mut keys, heading_key),
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expiry_and_ranges() {
        let u = parse_ugc("CAZ323-325>330-150100-").unwrap();
        assert_eq!(
            u.expiry,
            UgcExpiry {
                day: 15,
                hour: 1,
                minute: 0
            }
        );
        let g = &u.groups[0];
        assert_eq!(
            g.numbers().collect::<Vec<_>>(),
            vec![323, 325, 326, 327, 328, 329, 330]
        );
        assert_eq!(g.count(), 7);
    }
}
