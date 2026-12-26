// SPDX-License-Identifier: GPL-3.0-or-later

//! The table writer of the data exports (task 351, [ADR-040](../../../docs/architecture/decisions/ADR-040-export-and-integration-hooks.md)
//! decision 2): rows of typed cells written as CSV or as JSON, a few rows at a time, so a table of
//! any size is never in memory. It is generic: the reception history uses it (task 351), and so do
//! the product list (352) and the text search export (378); each supplies a [`TableSpec`] (name,
//! version, column names) and rows of [`Cell`]s.
//!
//! **CSV:** UTF-8 without a byte order mark, RFC 4180 (comma, CRLF, a header row, quotes only where
//! a field has a comma, a quote or a line break), `.` as the decimal separator. An unknown value
//! is an empty field, never zero. A *text* value that starts with `=`, `+`, `-`, `@`, a tab or a
//! carriage return gets a leading apostrophe so a spreadsheet does not run it as a formula;
//! numbers and times are never changed (a negative number stays a number).
//!
//! **JSON:** one object `{format, version, generatedAtUtc, total, truncated, items}`; each item is
//! flat, keyed by the column names, with `null` for unknown. A text is written as it is.
//!
//! The writer appends to a caller's buffer and does no I/O. It refuses a row after
//! [`MAX_EXPORT_ROWS`] and one whose width is not the number of columns.

use std::fmt::Write as _;

/// The most rows of one export; a table with more is cut and says so ([`rows_to_send`]).
pub const MAX_EXPORT_ROWS: u64 = 100_000;

/// The name and columns of a table: the contract a reader selects columns by.
#[derive(Clone, Copy, Debug)]
pub struct TableSpec {
    /// The format name, such as `swr.receptions`.
    pub format: &'static str,
    /// Its version: raised when a column is removed, renamed or changes meaning (a new column at
    /// the end keeps it).
    pub version: u32,
    /// The column names, in order; they are the CSV header and the JSON keys.
    pub columns: &'static [&'static str],
}

/// One value of a row.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    /// Unknown: an empty CSV field and a JSON `null`.
    Empty,
    /// A text; protected against spreadsheet formulas in CSV.
    Text(String),
    /// A time already written as RFC 3339 in UTC; never changed.
    Time(String),
    /// A signed whole number.
    Integer(i64),
    /// An unsigned whole number.
    Unsigned(u64),
    /// A real number; a value that is not finite is unknown.
    Real(f64),
    /// `true` or `false`.
    Bool(bool),
}

impl Cell {
    /// A text, or unknown when there is none.
    #[must_use]
    pub fn text(value: Option<&str>) -> Self {
        value.map_or(Self::Empty, |text| Self::Text(text.to_owned()))
    }

    /// An unsigned number, or unknown when there is none.
    #[must_use]
    pub fn unsigned(value: Option<u64>) -> Self {
        value.map_or(Self::Empty, Self::Unsigned)
    }

    /// A real number, or unknown when there is none.
    #[must_use]
    pub fn real(value: Option<f64>) -> Self {
        value.map_or(Self::Empty, Self::Real)
    }

    /// A time, or unknown when there is none.
    #[must_use]
    pub fn time(value: Option<String>) -> Self {
        value.map_or(Self::Empty, Self::Time)
    }
}

/// The format of a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableFormat {
    /// RFC 4180.
    Csv,
    /// One object with the rows in `items`.
    Json,
}

impl TableFormat {
    /// The format with this name: `csv` or `json`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "csv" => Some(Self::Csv),
            "json" => Some(Self::Json),
            _ => None,
        }
    }

    /// The stable name: `csv` or `json`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Json => "json",
        }
    }

    /// The content type of the answer.
    #[must_use]
    pub fn content_type(self) -> &'static str {
        match self {
            Self::Csv => "text/csv; charset=utf-8",
            Self::Json => "application/json",
        }
    }
}

/// What the writer refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TableError {
    /// A row with a number of cells that is not the number of columns.
    #[error("the row has {found} cells and the table {expected} columns")]
    Width {
        /// The columns of the table.
        expected: usize,
        /// The cells of the row.
        found: usize,
    },
    /// A row past [`MAX_EXPORT_ROWS`].
    #[error("the table is limited to {MAX_EXPORT_ROWS} rows")]
    RowLimit,
    /// A row before [`TableWriter::begin`] or after [`TableWriter::finish`].
    #[error("the table is not open")]
    NotOpen,
}

/// How many of `total` rows an export sends, and whether it is cut: `(rows, truncated)`.
#[must_use]
pub fn rows_to_send(total: u64) -> (u64, bool) {
    (total.min(MAX_EXPORT_ROWS), total > MAX_EXPORT_ROWS)
}

/// The values of the JSON object that come before the rows.
#[derive(Clone, Debug)]
pub struct Preamble {
    /// When the export was made, RFC 3339 in UTC.
    pub generated_at_utc: String,
    /// How many rows match, whether or not they are all sent.
    pub total: u64,
    /// The export holds fewer rows than `total`.
    pub truncated: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    New,
    Open,
    Done,
}

/// Writes one table: [`begin`](Self::begin), [`row`](Self::row) for each row, [`finish`](Self::finish).
pub struct TableWriter {
    format_name: &'static str,
    version: u32,
    columns: Vec<&'static str>,
    format: TableFormat,
    preamble: Preamble,
    rows: u64,
    state: State,
}

impl TableWriter {
    /// A writer of `spec` in `format`. `preamble` is used by JSON only.
    #[must_use]
    pub fn new(spec: TableSpec, format: TableFormat, preamble: Preamble) -> Self {
        Self::with_columns(
            spec.format,
            spec.version,
            spec.columns.to_vec(),
            format,
            preamble,
        )
    }

    /// A writer of the table `format_name` at `version` with the columns the caller chose (a table
    /// whose columns are selected by the reader, such as the text search export); each name is a
    /// constant of the code, never input.
    #[must_use]
    pub fn with_columns(
        format_name: &'static str,
        version: u32,
        columns: Vec<&'static str>,
        format: TableFormat,
        preamble: Preamble,
    ) -> Self {
        Self {
            format_name,
            version,
            columns,
            format,
            preamble,
            rows: 0,
            state: State::New,
        }
    }

    /// How many rows were written.
    #[must_use]
    pub fn rows(&self) -> u64 {
        self.rows
    }

    /// The beginning: the CSV header row, or the JSON object up to the opening of `items`.
    pub fn begin(&mut self, out: &mut Vec<u8>) {
        if self.state != State::New {
            return;
        }
        self.state = State::Open;
        match self.format {
            TableFormat::Csv => {
                for (index, name) in self.columns.iter().enumerate() {
                    if index > 0 {
                        out.push(b',');
                    }
                    csv_text(name, out);
                }
                out.extend_from_slice(b"\r\n");
            }
            TableFormat::Json => {
                out.extend_from_slice(b"{\"format\":");
                json_string(self.format_name, out);
                let _ = write!(out_string(out), ",\"version\":{}", self.version);
                out.extend_from_slice(b",\"generatedAtUtc\":");
                json_string(&self.preamble.generated_at_utc, out);
                let _ = write!(
                    out_string(out),
                    ",\"total\":{},\"truncated\":{},\"items\":[",
                    self.preamble.total,
                    self.preamble.truncated
                );
            }
        }
    }

    /// Appends one row.
    ///
    /// # Errors
    ///
    /// The row has the wrong width, the limit was reached, or the table is not open.
    pub fn row(&mut self, cells: &[Cell], out: &mut Vec<u8>) -> Result<(), TableError> {
        if self.state != State::Open {
            return Err(TableError::NotOpen);
        }
        if cells.len() != self.columns.len() {
            return Err(TableError::Width {
                expected: self.columns.len(),
                found: cells.len(),
            });
        }
        if self.rows >= MAX_EXPORT_ROWS {
            return Err(TableError::RowLimit);
        }
        match self.format {
            TableFormat::Csv => {
                for (index, cell) in cells.iter().enumerate() {
                    if index > 0 {
                        out.push(b',');
                    }
                    csv_cell(cell, out);
                }
                out.extend_from_slice(b"\r\n");
            }
            TableFormat::Json => {
                if self.rows > 0 {
                    out.push(b',');
                }
                out.push(b'{');
                for (index, (name, cell)) in self.columns.iter().zip(cells).enumerate() {
                    if index > 0 {
                        out.push(b',');
                    }
                    json_string(name, out);
                    out.push(b':');
                    json_cell(cell, out);
                }
                out.push(b'}');
            }
        }
        self.rows += 1;
        Ok(())
    }

    /// The end: closes the JSON object; nothing for CSV.
    pub fn finish(&mut self, out: &mut Vec<u8>) {
        if self.state != State::Open {
            return;
        }
        self.state = State::Done;
        if self.format == TableFormat::Json {
            out.extend_from_slice(b"]}");
        }
    }
}

/// A `fmt::Write` over a byte buffer (what is written is always UTF-8).
struct Utf8Out<'a>(&'a mut Vec<u8>);

impl std::fmt::Write for Utf8Out<'_> {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        self.0.extend_from_slice(text.as_bytes());
        Ok(())
    }
}

fn out_string(out: &mut Vec<u8>) -> Utf8Out<'_> {
    Utf8Out(out)
}

fn csv_cell(cell: &Cell, out: &mut Vec<u8>) {
    match cell {
        Cell::Empty => {}
        Cell::Text(text) => {
            if text.starts_with(['=', '+', '-', '@', '\t', '\r']) {
                let mut guarded = String::with_capacity(text.len() + 1);
                guarded.push('\'');
                guarded.push_str(text);
                csv_text(&guarded, out);
            } else {
                csv_text(text, out);
            }
        }
        Cell::Time(text) => csv_text(text, out),
        Cell::Integer(n) => {
            let _ = write!(out_string(out), "{n}");
        }
        Cell::Unsigned(n) => {
            let _ = write!(out_string(out), "{n}");
        }
        Cell::Real(value) => {
            if value.is_finite() {
                let _ = write!(out_string(out), "{value}");
            }
        }
        Cell::Bool(value) => out.extend_from_slice(if *value { b"true" } else { b"false" }),
    }
}

/// A CSV field: in quotes when it has a comma, a quote or a line break (quotes doubled).
fn csv_text(text: &str, out: &mut Vec<u8>) {
    if text.contains([',', '"', '\r', '\n']) {
        out.push(b'"');
        for byte in text.bytes() {
            if byte == b'"' {
                out.push(b'"');
            }
            out.push(byte);
        }
        out.push(b'"');
    } else {
        out.extend_from_slice(text.as_bytes());
    }
}

fn json_cell(cell: &Cell, out: &mut Vec<u8>) {
    match cell {
        Cell::Empty => out.extend_from_slice(b"null"),
        Cell::Text(text) | Cell::Time(text) => json_string(text, out),
        Cell::Integer(n) => {
            let _ = write!(out_string(out), "{n}");
        }
        Cell::Unsigned(n) => {
            let _ = write!(out_string(out), "{n}");
        }
        Cell::Real(value) => {
            if value.is_finite() {
                let _ = write!(out_string(out), "{value}");
            } else {
                out.extend_from_slice(b"null");
            }
        }
        Cell::Bool(value) => out.extend_from_slice(if *value { b"true" } else { b"false" }),
    }
}

fn json_string(text: &str, out: &mut Vec<u8>) {
    out.push(b'"');
    for c in text.chars() {
        match c {
            '"' => out.extend_from_slice(b"\\\""),
            '\\' => out.extend_from_slice(b"\\\\"),
            '\n' => out.extend_from_slice(b"\\n"),
            '\r' => out.extend_from_slice(b"\\r"),
            '\t' => out.extend_from_slice(b"\\t"),
            c if u32::from(c) < 0x20 => {
                let _ = write!(out_string(out), "\\u{:04x}", u32::from(c));
            }
            c => {
                let mut buffer = [0_u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buffer).as_bytes());
            }
        }
    }
    out.push(b'"');
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPEC: TableSpec = TableSpec {
        format: "swr.test",
        version: 1,
        columns: &["name", "value", "note"],
    };

    fn preamble(total: u64, truncated: bool) -> Preamble {
        Preamble {
            generated_at_utc: "2026-12-23T10:00:00Z".to_owned(),
            total,
            truncated,
        }
    }

    fn write(format: TableFormat, rows: &[Vec<Cell>]) -> String {
        let mut writer = TableWriter::new(SPEC, format, preamble(rows.len() as u64, false));
        let mut out = Vec::new();
        writer.begin(&mut out);
        for row in rows {
            writer.row(row, &mut out).expect("row");
        }
        writer.finish(&mut out);
        String::from_utf8(out).expect("utf-8")
    }

    fn row(name: &str, value: Cell, note: Cell) -> Vec<Cell> {
        vec![Cell::Text(name.to_owned()), value, note]
    }

    #[test]
    fn a_table_can_take_the_columns_a_reader_chose() {
        let mut writer = TableWriter::with_columns(
            "swr.chosen",
            1,
            vec!["b", "a"],
            TableFormat::Csv,
            preamble(1, false),
        );
        let mut out = Vec::new();
        writer.begin(&mut out);
        writer
            .row(&[Cell::Integer(2), Cell::Text("=x".to_owned())], &mut out)
            .expect("row");
        assert!(matches!(
            writer.row(&[Cell::Empty], &mut out),
            Err(TableError::Width {
                expected: 2,
                found: 1
            })
        ));
        assert_eq!(String::from_utf8(out).unwrap(), "b,a\r\n2,'=x\r\n");
        let mut json = TableWriter::with_columns(
            "swr.chosen",
            3,
            vec!["only"],
            TableFormat::Json,
            preamble(0, false),
        );
        let mut out = Vec::new();
        json.begin(&mut out);
        json.finish(&mut out);
        let text = String::from_utf8(out).unwrap();
        assert!(text.starts_with("{\"format\":\"swr.chosen\",\"version\":3,"));
    }

    #[test]
    fn csv_has_a_header_crlf_and_quotes_only_where_needed() {
        let csv = write(
            TableFormat::Csv,
            &[
                row("plain", Cell::Integer(1), Cell::Text("a, b".to_owned())),
                row(
                    "say \"hi\"",
                    Cell::Empty,
                    Cell::Text("two\nlines\r\nhere".to_owned()),
                ),
                row("açúcar ☀", Cell::Real(2.5), Cell::Empty),
            ],
        );
        assert_eq!(
            csv,
            "name,value,note\r\nplain,1,\"a, b\"\r\n\"say \"\"hi\"\"\",,\"two\nlines\r\nhere\"\r\naçúcar ☀,2.5,\r\n"
        );
        assert!(!csv.starts_with('\u{feff}'));
    }

    #[test]
    fn csv_guards_text_that_a_spreadsheet_would_run_but_not_numbers_or_times() {
        for lead in ["=1+1", "+1", "-1", "@SUM(A1)", "\tx", "\rx"] {
            let csv = write(TableFormat::Csv, &[row(lead, Cell::Empty, Cell::Empty)]);
            let line = csv.lines().nth(1).expect("data line");
            assert!(
                line.starts_with('\'') || line.starts_with("\"'"),
                "{lead:?} -> {line:?}"
            );
        }
        let csv = write(
            TableFormat::Csv,
            &[row(
                "ok",
                Cell::Real(-3.25),
                Cell::Time("2026-12-23T10:00:00Z".to_owned()),
            )],
        );
        assert!(csv.ends_with("ok,-3.25,2026-12-23T10:00:00Z\r\n"));
        let csv = write(
            TableFormat::Csv,
            &[vec![
                Cell::Integer(-7),
                Cell::Unsigned(0),
                Cell::Bool(false),
            ]],
        );
        assert!(csv.ends_with("-7,0,false\r\n"));
    }

    #[test]
    fn empty_and_zero_are_told_apart_and_a_value_that_is_not_finite_is_unknown() {
        let csv = write(
            TableFormat::Csv,
            &[vec![Cell::Unsigned(0), Cell::Empty, Cell::Real(f64::NAN)]],
        );
        assert!(csv.ends_with("0,,\r\n"));
        let json = write(
            TableFormat::Json,
            &[vec![
                Cell::Unsigned(0),
                Cell::Empty,
                Cell::Real(f64::INFINITY),
            ]],
        );
        assert!(json.contains("{\"name\":0,\"value\":null,\"note\":null}"));
    }

    #[test]
    fn json_is_one_valid_object_with_the_totals_and_unguarded_text() {
        let json = write(
            TableFormat::Json,
            &[
                row(
                    "=x",
                    Cell::Integer(-1),
                    Cell::Text("q\"\\\n\u{1}é".to_owned()),
                ),
                row("b", Cell::Bool(true), Cell::Empty),
            ],
        );
        let value: serde_json::Value = serde_json::from_str(&json).expect("valid json");
        assert_eq!(value["format"], "swr.test");
        assert_eq!(value["version"], 1);
        assert_eq!(value["generatedAtUtc"], "2026-12-23T10:00:00Z");
        assert_eq!(value["total"], 2);
        assert_eq!(value["truncated"], false);
        assert_eq!(value["items"][0]["name"], "=x");
        assert_eq!(value["items"][0]["value"], -1);
        assert_eq!(value["items"][0]["note"], "q\"\\\n\u{1}é");
        assert_eq!(value["items"][1]["value"], true);
        assert!(value["items"][1]["note"].is_null());
    }

    #[test]
    fn an_empty_table_is_a_header_or_an_empty_item_list() {
        assert_eq!(write(TableFormat::Csv, &[]), "name,value,note\r\n");
        let json = write(TableFormat::Json, &[]);
        let value: serde_json::Value = serde_json::from_str(&json).expect("valid json");
        assert_eq!(value["items"].as_array().map(Vec::len), Some(0));
    }

    #[test]
    fn a_row_of_the_wrong_width_or_outside_begin_and_finish_is_refused() {
        let mut writer = TableWriter::new(SPEC, TableFormat::Csv, preamble(0, false));
        let mut out = Vec::new();
        assert_eq!(writer.row(&[], &mut out), Err(TableError::NotOpen));
        writer.begin(&mut out);
        assert_eq!(
            writer.row(&[Cell::Empty], &mut out),
            Err(TableError::Width {
                expected: 3,
                found: 1
            })
        );
        writer.finish(&mut out);
        assert_eq!(
            writer.row(&[Cell::Empty, Cell::Empty, Cell::Empty], &mut out),
            Err(TableError::NotOpen)
        );
    }

    #[test]
    fn the_row_limit_is_enforced_and_stated() {
        assert_eq!(rows_to_send(5), (5, false));
        assert_eq!(rows_to_send(MAX_EXPORT_ROWS), (MAX_EXPORT_ROWS, false));
        assert_eq!(rows_to_send(MAX_EXPORT_ROWS + 1), (MAX_EXPORT_ROWS, true));
        let mut writer = TableWriter::new(SPEC, TableFormat::Csv, preamble(0, false));
        let mut out = Vec::new();
        writer.begin(&mut out);
        let cells = [Cell::Empty, Cell::Empty, Cell::Empty];
        for _ in 0..MAX_EXPORT_ROWS {
            out.clear();
            writer.row(&cells, &mut out).expect("within the limit");
        }
        assert_eq!(writer.row(&cells, &mut out), Err(TableError::RowLimit));
        assert_eq!(writer.rows(), MAX_EXPORT_ROWS);
    }

    #[test]
    fn format_names_round_trip() {
        assert_eq!(TableFormat::from_name("csv"), Some(TableFormat::Csv));
        assert_eq!(TableFormat::from_name("json"), Some(TableFormat::Json));
        assert_eq!(TableFormat::from_name("xml"), None);
        assert_eq!(TableFormat::Csv.name(), "csv");
    }
}
