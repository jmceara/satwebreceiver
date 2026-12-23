// SPDX-License-Identifier: GPL-3.0-or-later

//! The sources of the text index, their fields and the records (task 376). One table of fields for
//! each source is the single description the SQL builder, the in-memory matcher and the fields
//! catalogue of the query API (task 378) read: a field that is not here cannot be filtered, sorted
//! or selected.

use std::cmp::Ordering;

use super::TextError;

/// A source of text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextSource {
    /// The EMWIN weather bulletins.
    Bulletins,
    /// The GOES DCS messages (filled by task 377).
    Dcs,
}

impl TextSource {
    /// Every source.
    pub const ALL: [Self; 2] = [Self::Bulletins, Self::Dcs];

    /// The key of the source (`bulletins`, `dcs`), the one of the `text_sources` catalogue.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Bulletins => "bulletins",
            Self::Dcs => "dcs",
        }
    }

    /// The source of a key.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.key() == key)
    }

    /// A title for people.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Bulletins => "EMWIN weather bulletins",
            Self::Dcs => "GOES DCS messages",
        }
    }

    /// The table (a constant, never built from input).
    #[must_use]
    pub fn table(self) -> &'static str {
        match self {
            Self::Bulletins => "text_bulletins",
            Self::Dcs => "text_dcs_messages",
        }
    }

    /// The full-text table of the source.
    #[must_use]
    pub fn fts_table(self) -> &'static str {
        match self {
            Self::Bulletins => "text_bulletins_fts",
            Self::Dcs => "text_dcs_messages_fts",
        }
    }

    /// The fields that the full-text index covers (a full-text match looks in all of them).
    #[must_use]
    pub fn fts_fields(self) -> &'static [&'static str] {
        match self {
            Self::Bulletins => &["header", "text"],
            Self::Dcs => &["address", "text"],
        }
    }

    /// The fields of the source, in the order of a full row; the first is always `id`.
    #[must_use]
    pub fn fields(self) -> &'static [FieldDef] {
        match self {
            Self::Bulletins => BULLETIN_FIELDS,
            Self::Dcs => DCS_FIELDS,
        }
    }

    /// The field called `name`.
    #[must_use]
    pub fn field(self, name: &str) -> Option<&'static FieldDef> {
        self.fields().iter().find(|f| f.name == name)
    }

    /// The columns of the default selection (every field except the whole text).
    #[must_use]
    pub fn default_columns(self) -> Vec<&'static str> {
        self.fields()
            .iter()
            .filter(|f| f.name != "id" && f.name != "text")
            .map(|f| f.name)
            .collect()
    }
}

/// The type of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldKind {
    /// Text.
    Text,
    /// An integer.
    Integer,
    /// A real number.
    Real,
    /// A time: milliseconds since the epoch, UTC.
    Time,
    /// A boolean stored as 0 or 1.
    Boolean,
}

impl FieldKind {
    /// Whether the values of the kind are numbers.
    #[must_use]
    pub fn is_numeric(self) -> bool {
        !matches!(self, Self::Text)
    }
}

/// One field of a source. The column of the table has the same name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FieldDef {
    /// The key and the column.
    pub name: &'static str,
    /// The type.
    pub kind: FieldKind,
    /// Whether results can be ordered by it.
    pub sortable: bool,
}

const fn field(name: &'static str, kind: FieldKind, sortable: bool) -> FieldDef {
    FieldDef {
        name,
        kind,
        sortable,
    }
}

const BULLETIN_FIELDS: &[FieldDef] = &[
    field("id", FieldKind::Integer, true),
    field("received_at", FieldKind::Time, true),
    field("issued_at", FieldKind::Time, true),
    field("satellite", FieldKind::Text, true),
    field("station", FieldKind::Text, true),
    field("wmo_header", FieldKind::Text, true),
    field("office", FieldKind::Text, true),
    field("product", FieldKind::Text, true),
    field("class", FieldKind::Text, true),
    field("tier", FieldKind::Text, true),
    field("name", FieldKind::Text, true),
    field("header", FieldKind::Text, false),
    field("size", FieldKind::Integer, true),
    field("truncated", FieldKind::Boolean, true),
    field("checksum", FieldKind::Text, false),
    field("file_id", FieldKind::Text, false),
    field("text", FieldKind::Text, false),
];

const DCS_FIELDS: &[FieldDef] = &[
    field("id", FieldKind::Integer, true),
    field("received_at", FieldKind::Time, true),
    field("address", FieldKind::Text, true),
    field("carrier_start", FieldKind::Time, true),
    field("carrier_end", FieldKind::Time, true),
    field("signal_dbm", FieldKind::Real, true),
    field("freq_offset_hz", FieldKind::Real, true),
    field("phase_noise_deg", FieldKind::Real, true),
    field("modulation", FieldKind::Text, true),
    field("data_rate", FieldKind::Integer, true),
    field("channel", FieldKind::Integer, true),
    field("spacecraft", FieldKind::Text, true),
    field("parity_errors", FieldKind::Integer, true),
    field("crc_ok", FieldKind::Boolean, true),
    field("size", FieldKind::Integer, true),
    field("truncated", FieldKind::Boolean, true),
    field("text", FieldKind::Text, false),
];

/// A value of a field.
#[derive(Clone, Debug, PartialEq)]
pub enum FieldValue {
    /// No value.
    Null,
    /// An integer, a time or a boolean.
    Integer(i64),
    /// A real.
    Real(f64),
    /// Text.
    Text(String),
}

impl FieldValue {
    /// The text, when it is text.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(t) => Some(t),
            _ => None,
        }
    }

    /// The integer, when it is one.
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Integer(v) => Some(*v),
            _ => None,
        }
    }

    #[allow(clippy::cast_precision_loss)] // comparing an integer column with a real value
    fn as_number(&self) -> Option<f64> {
        match self {
            Self::Integer(v) => Some(*v as f64),
            Self::Real(v) => Some(*v),
            _ => None,
        }
    }

    /// The order of the engine: no value first, then numbers, then text; text by bytes.
    #[must_use]
    pub fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Null, Self::Null) => Ordering::Equal,
            (Self::Text(a), Self::Text(b)) => a.as_bytes().cmp(b.as_bytes()),
            (_, Self::Null) | (Self::Text(_), _) => Ordering::Greater,
            (Self::Null, _) | (_, Self::Text(_)) => Ordering::Less,
            (Self::Integer(a), Self::Integer(b)) => a.cmp(b),
            (a, b) => a
                .as_number()
                .unwrap_or(0.0)
                .total_cmp(&b.as_number().unwrap_or(0.0)),
        }
    }
}

/// One EMWIN bulletin as the index keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BulletinRecord {
    /// Time of reception, milliseconds since the epoch.
    pub received_at: i64,
    /// Issue time, milliseconds since the epoch.
    pub issued_at: i64,
    /// The spacecraft, empty when unknown.
    pub satellite: String,
    /// The station or airport reported, empty when none.
    pub station: String,
    /// `T1T2A1A2ii` of the WMO heading, empty when there is none.
    pub wmo_header: String,
    /// The issuing office (`CCCC`), empty when unknown.
    pub office: String,
    /// The AWIPS product identifier, empty when there is none.
    pub product: String,
    /// The class name.
    pub class: String,
    /// The retention tier letter, `A` to `D`.
    pub tier: char,
    /// The EMWIN file name.
    pub name: String,
    /// SHA-256 of the bytes, lowercase hexadecimal.
    pub checksum: String,
    /// The name of the stored file (its SHA-256), while it exists.
    pub file_id: Option<String>,
}

/// One GOES DCS message as the index keeps it (task 377 fills it).
#[derive(Clone, Debug, PartialEq)]
pub struct DcsRecord {
    /// Time of reception, milliseconds since the epoch.
    pub received_at: i64,
    /// The platform (DCP) address, eight hexadecimal digits.
    pub address: String,
    /// Carrier start, milliseconds since the epoch.
    pub carrier_start: Option<i64>,
    /// Carrier end, milliseconds since the epoch.
    pub carrier_end: Option<i64>,
    /// Signal strength, dBm.
    pub signal_dbm: Option<f64>,
    /// Frequency offset, Hz.
    pub freq_offset_hz: Option<f64>,
    /// Phase noise, degrees.
    pub phase_noise_deg: Option<f64>,
    /// The modulation.
    pub modulation: String,
    /// The data rate, baud.
    pub data_rate: Option<i64>,
    /// The channel.
    pub channel: Option<i64>,
    /// The spacecraft.
    pub spacecraft: String,
    /// Parity errors.
    pub parity_errors: Option<i64>,
    /// Whether the CRC is correct; `None` when it was not checked.
    pub crc_ok: Option<bool>,
    /// The payload bytes.
    pub payload: Vec<u8>,
    /// The printable form of the payload.
    pub text: String,
}

/// The content of a record, by source.
#[derive(Clone, Debug, PartialEq)]
pub enum TextContent {
    /// A bulletin.
    Bulletin(BulletinRecord),
    /// A DCS message.
    Dcs(DcsRecord),
}

/// A record of the index: the content and what the index adds when it takes it (the identifier,
/// the clean and bounded text, the size and the truncation flag).
#[derive(Clone, Debug, PartialEq)]
pub struct TextRecord {
    /// The identifier, assigned when the index accepts the record (0 before).
    pub id: i64,
    /// The content.
    pub content: TextContent,
    /// The searchable text: printable, without NUL, at most the text cap.
    pub text: String,
    /// Size of the original in octets.
    pub size: u64,
    /// Whether `text` is shorter than the original because of the cap.
    pub truncated: bool,
}

/// The longest header text, in octets.
const HEADER_MAX: usize = 256;

impl TextRecord {
    /// A record for a bulletin with the `bytes` it carried; the text is cut at `text_cap` octets.
    #[must_use]
    pub fn bulletin(record: BulletinRecord, bytes: &[u8], text_cap: usize) -> Self {
        let (text, truncated) = clean_text(bytes, text_cap);
        let size = bytes.len() as u64;
        Self {
            id: 0,
            content: TextContent::Bulletin(record),
            text,
            size,
            truncated,
        }
    }

    /// A record for a DCS message; the text is cut at `text_cap` octets.
    #[must_use]
    pub fn dcs(record: DcsRecord, text_cap: usize) -> Self {
        let (text, truncated) = clean_text(record.text.as_bytes(), text_cap);
        let size = record.payload.len().max(record.text.len()) as u64;
        Self {
            id: 0,
            content: TextContent::Dcs(record),
            text,
            size,
            truncated,
        }
    }

    /// The source of the record.
    #[must_use]
    pub fn source(&self) -> TextSource {
        match self.content {
            TextContent::Bulletin(_) => TextSource::Bulletins,
            TextContent::Dcs(_) => TextSource::Dcs,
        }
    }

    /// The time of reception, milliseconds.
    #[must_use]
    pub fn received_at(&self) -> i64 {
        match &self.content {
            TextContent::Bulletin(b) => b.received_at,
            TextContent::Dcs(d) => d.received_at,
        }
    }

    /// The heading words searched as text (bulletins): `TTAAii CCCC PRODUCT`.
    #[must_use]
    pub fn header(&self) -> String {
        match &self.content {
            TextContent::Bulletin(b) => {
                let mut header = format!("{} {} {}", b.wmo_header, b.office, b.product);
                header = header.split_whitespace().collect::<Vec<_>>().join(" ");
                truncate_chars(&header, HEADER_MAX)
            }
            TextContent::Dcs(_) => String::new(),
        }
    }

    /// The approximate memory the record takes, in octets.
    #[must_use]
    pub fn memory_bytes(&self) -> usize {
        let fixed = 320;
        let variable = match &self.content {
            TextContent::Bulletin(b) => {
                b.satellite.len()
                    + b.station.len()
                    + b.wmo_header.len()
                    + b.office.len()
                    + b.product.len()
                    + b.class.len()
                    + b.name.len()
                    + b.checksum.len()
                    + b.file_id.as_ref().map_or(0, String::len)
            }
            TextContent::Dcs(d) => {
                d.payload.len()
                    + d.address.len()
                    + d.modulation.len()
                    + d.spacecraft.len()
                    + d.text.len()
            }
        };
        fixed + variable + self.text.len()
    }

    /// The value of a field of the source.
    #[must_use]
    pub fn value(&self, name: &str) -> FieldValue {
        let text = |s: &str| FieldValue::Text(s.to_owned());
        let opt_i = |v: Option<i64>| v.map_or(FieldValue::Null, FieldValue::Integer);
        let opt_f = |v: Option<f64>| v.map_or(FieldValue::Null, FieldValue::Real);
        match name {
            "id" => return FieldValue::Integer(self.id),
            "text" => return FieldValue::Text(self.text.clone()),
            "size" => return FieldValue::Integer(i64::try_from(self.size).unwrap_or(i64::MAX)),
            "truncated" => return FieldValue::Integer(i64::from(self.truncated)),
            "header" => return FieldValue::Text(self.header()),
            _ => {}
        }
        match &self.content {
            TextContent::Bulletin(b) => match name {
                "received_at" => FieldValue::Integer(b.received_at),
                "issued_at" => FieldValue::Integer(b.issued_at),
                "satellite" => text(&b.satellite),
                "station" => text(&b.station),
                "wmo_header" => text(&b.wmo_header),
                "office" => text(&b.office),
                "product" => text(&b.product),
                "class" => text(&b.class),
                "tier" => FieldValue::Text(b.tier.to_string()),
                "name" => text(&b.name),
                "checksum" => text(&b.checksum),
                "file_id" => b.file_id.as_deref().map_or(FieldValue::Null, text),
                _ => FieldValue::Null,
            },
            TextContent::Dcs(d) => match name {
                "received_at" => FieldValue::Integer(d.received_at),
                "address" => text(&d.address),
                "carrier_start" => opt_i(d.carrier_start),
                "carrier_end" => opt_i(d.carrier_end),
                "signal_dbm" => opt_f(d.signal_dbm),
                "freq_offset_hz" => opt_f(d.freq_offset_hz),
                "phase_noise_deg" => opt_f(d.phase_noise_deg),
                "modulation" => text(&d.modulation),
                "data_rate" => opt_i(d.data_rate),
                "channel" => opt_i(d.channel),
                "spacecraft" => text(&d.spacecraft),
                "parity_errors" => opt_i(d.parity_errors),
                "crc_ok" => d
                    .crc_ok
                    .map_or(FieldValue::Null, |v| FieldValue::Integer(i64::from(v))),
                _ => FieldValue::Null,
            },
        }
    }
}

/// The text of `bytes` for the index: lossy UTF-8, NUL removed (the database refuses it), cut at
/// `cap` octets on a character boundary. Returns the text and whether it was cut.
#[must_use]
pub fn clean_text(bytes: &[u8], cap: usize) -> (String, bool) {
    // Only the part that can be kept is decoded: a large bulletin is not copied whole.
    let cut = bytes.len() > cap;
    let head = &bytes[..bytes.len().min(cap.saturating_add(3))];
    let mut text = String::from_utf8_lossy(head).into_owned();
    if text.contains('\0') {
        text.retain(|c| c != '\0');
    }
    if text.len() <= cap {
        return (text, cut);
    }
    let mut end = cap;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    (text, true)
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// Checks that `name` is a field of `source` and returns it.
///
/// # Errors
///
/// [`TextError::UnknownField`] otherwise.
pub fn resolve(source: TextSource, name: &str) -> Result<&'static FieldDef, TextError> {
    source.field(name).ok_or(TextError::UnknownField)
}
