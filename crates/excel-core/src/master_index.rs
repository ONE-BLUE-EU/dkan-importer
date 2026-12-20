//! The Master data index: the workbook that says how each Sample row is normalised while it is
//! imported. Read from its bytes into checked tables; every problem is listed, so one run shows
//! all there is to correct in the index.
//!
//! Its sheets, each with its headers in the first row:
//! - **Matrix mapping**: each Sample matrix written in a template, with the uniform matrix, its
//!   code and the sub-matrix;
//! - **Stations**: each station of a campaign, with the labels templates use for it;
//! - **Station mapping**: for rows of a template, the station they were sampled at;
//! - **Sea mapping** (optional): the code of each sea, for Sample codes made from the row's sea,
//!   see [`SeaMapping`].
//!
//! Whether the index fits a template, for example whether a station it maps rows to exists, is
//! checked for that template's rows only: the index also covers templates not imported yet.

use crate::excel_validator::ParsedExcelRow;
use calamine::{Data, Range, Reader, Xlsx};
use serde_json::Value;
use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap};
use std::ops::RangeInclusive;

pub const MATRIX_MAPPING_SHEET: &str = "Matrix mapping";
pub const STATIONS_SHEET: &str = "Stations";
pub const STATION_MAPPING_SHEET: &str = "Station mapping";
pub const SEA_MAPPING_SHEET: &str = "Sea mapping";

/// The column of a Sample sheet with the matrix as the template writes it, normalised in place.
/// Found whatever its required marker: the templates and the Samples dictionary write
/// "Sample matrix*".
pub const SAMPLE_MATRIX_FIELD: &str = "Sample matrix";
/// The name of the data dictionary field that receives the sub-matrix
pub const SUB_MATRIX_FIELD_NAME: &str = "sub_matrix";
/// The column of a Sample sheet with the station as the template writes it, kept as written.
/// Found whatever its required marker, as [`SAMPLE_MATRIX_FIELD`].
pub const STATION_LABEL_FIELD: &str = "Station Label";
/// The name of the data dictionary field that receives the station's ID
pub const STATION_ID_FIELD_NAME: &str = "station_id";
/// The column of a Sample sheet with the row's case study, such as "C01", read with
/// [`CampaignSource::Columns`]. Found whatever its required marker, as [`SAMPLE_MATRIX_FIELD`].
pub const CASE_STUDY_COLUMN: &str = "Case study";
/// The column of a Sample sheet with the row's campaign, such as "ESP25", read with
/// [`CampaignSource::Columns`]. Found whatever its required marker, as [`SAMPLE_MATRIX_FIELD`].
pub const CAMPAIGN_CODE_COLUMN: &str = "Campaign code";

/// Where the case study and campaign of a row's new Sample code come from, and so how its station
/// is found
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CampaignSource {
    /// Its station's in the Stations sheet. The station is the one with the row's Station Label,
    /// of the campaign of its Station mapping row; a row without a label gets the station of its
    /// Station mapping row.
    Stations,
    /// Its own [`CASE_STUDY_COLUMN`] and [`CAMPAIGN_CODE_COLUMN`] cells, as in the Biota
    /// templates, whose stations have no campaign. The station is the one its Station mapping row
    /// gives, whatever its label: Biota labels are place names, and one place may be several
    /// stations.
    Columns,
}

/// The code of each sea, by its name, from the index's [`SEA_MAPPING_SHEET`]: such as "BLS" for
/// "Balearic Sea". Names are looked up ignoring capitals and surrounding spaces; codes are capital
/// letters and digits.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SeaMapping {
    codes: HashMap<String, String>,
}

impl SeaMapping {
    /// From (name, code) pairs. Refused, listing every problem, when a code is not capital letters
    /// and digits, or a name is given two codes.
    pub fn new<'a>(
        pairs: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<SeaMapping, IndexRefused> {
        let mut problems = Vec::new();
        let mut codes: HashMap<String, String> = HashMap::new();
        for (name, code) in pairs {
            add_sea(
                &mut codes,
                name,
                code,
                &format!("\"{name}\""),
                &mut problems,
            );
        }
        if problems.is_empty() {
            Ok(SeaMapping { codes })
        } else {
            Err(IndexRefused { problems })
        }
    }

    /// The code of the sea `name`; `None` when the mapping does not have it
    pub fn code(&self, name: &str) -> Option<&str> {
        self.codes.get(&matrix_key(name)).map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.codes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.codes.is_empty()
    }
}

/// Add sea `name` with `code` to `codes`, or list why not; `at` names where they were read
fn add_sea(
    codes: &mut HashMap<String, String>,
    name: &str,
    code: &str,
    at: &str,
    problems: &mut Vec<String>,
) {
    if code.is_empty()
        || !code
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
    {
        problems.push(format!(
            "{at}: the sea code \"{code}\" is not capital letters and digits."
        ));
        return;
    }
    match codes.entry(matrix_key(name)) {
        Entry::Vacant(slot) => {
            slot.insert(code.to_string());
        }
        Entry::Occupied(slot) => {
            if slot.get() != code {
                problems.push(format!(
                    "{at}: the sea \"{name}\" is given the codes \"{}\" and \"{code}\" (capitals and surrounding spaces are ignored).",
                    slot.get()
                ));
            }
        }
    }
}

/// What a Sample matrix written in a template stands for
#[derive(Debug, Clone, PartialEq)]
pub enum MatrixEntry {
    /// A sample of this matrix
    Matrix(Matrix),
    /// Not a sample, such as "field data": the index gives it no matrix
    NotASample,
}

/// A uniform matrix, as the Matrix mapping sheet gives it
#[derive(Debug, Clone, PartialEq)]
pub struct Matrix {
    /// Such as "Seawater"
    pub name: String,
    /// Such as "SW", the matrix in the new Sample code
    pub code: String,
    /// Such as "bottom"
    pub submatrix: Option<String>,
}

/// A station of the Stations sheet
#[derive(Debug, Clone, PartialEq)]
pub struct Station {
    /// Such as "ST01", or "109" for a station numbered in the sheet
    pub id: String,
    /// Such as "C01"
    pub case_study: String,
    /// Such as "ESP25"; `None` for stations of no campaign, such as the biota sites
    pub campaign: Option<String>,
    /// The Station Labels templates use for it, as written, without "N/A"
    pub labels: Vec<String>,
}

/// Rows of a template mapped to a station by the Station mapping sheet
#[derive(Debug, Clone, PartialEq)]
pub struct MappedRows {
    /// The template's file name
    pub source_file: String,
    /// Excel row numbers of the template's sheet; never the header row
    pub rows: RangeInclusive<u32>,
    pub campaign: Option<String>,
    /// `None` where the index could not tell the station
    pub station: Option<String>,
}

/// The Master data index, read and checked
#[derive(Debug, Clone, PartialEq)]
pub struct MasterIndex {
    /// By Sample matrix, see [`matrix_key`]
    matrices: HashMap<String, MatrixEntry>,
    stations: Vec<Station>,
    station_mapping: Vec<MappedRows>,
    /// `None` when the index has no [`SEA_MAPPING_SHEET`]
    seas: Option<SeaMapping>,
}

/// Why an index cannot be used: every problem found, each naming its sheet and cell or row
#[derive(Debug, Clone, PartialEq)]
pub struct IndexRefused {
    pub problems: Vec<String>,
}

impl std::fmt::Display for IndexRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "The Master data index cannot be used:")?;
        for problem in &self.problems {
            write!(f, "\n  - {problem}")?;
        }
        Ok(())
    }
}

impl std::error::Error for IndexRefused {}

/// How a Sample matrix is looked up: ignoring capitals and surrounding spaces
fn matrix_key(value: &str) -> String {
    value.trim().to_lowercase()
}

impl MasterIndex {
    /// Read the index from the bytes of its .xlsx workbook. Refused, listing every problem, when
    /// it is not a workbook, lacks a sheet or a column, or has a cell its rows cannot be read with.
    pub fn parse(workbook: &[u8]) -> Result<MasterIndex, IndexRefused> {
        let refused = |problem: String| IndexRefused {
            problems: vec![problem],
        };
        let mut workbook = Xlsx::new(std::io::Cursor::new(workbook)).map_err(|e| {
            refused(format!(
                "The Master data index is not a valid .xlsx workbook: {e}"
            ))
        })?;
        let mut problems = Vec::new();
        let mut sheet = |name: &'static str| match workbook.worksheet_range(name) {
            Ok(range) => Some(Sheet::new(name, range, &mut problems)),
            Err(_) => {
                problems.push(format!("The sheet \"{name}\" is missing."));
                None
            }
        };
        let matrix_sheet = sheet(MATRIX_MAPPING_SHEET);
        let stations_sheet = sheet(STATIONS_SHEET);
        let mapping_sheet = sheet(STATION_MAPPING_SHEET);
        // Optional: only Sample codes made from the row's sea need it
        let sea_sheet = workbook
            .worksheet_range(SEA_MAPPING_SHEET)
            .ok()
            .map(|range| Sheet::new(SEA_MAPPING_SHEET, range, &mut problems));

        let matrices = matrix_sheet.map(|s| read_matrices(&s, &mut problems));
        let stations = stations_sheet.map(|s| read_stations(&s, &mut problems));
        let station_mapping = mapping_sheet.map(|s| read_station_mapping(&s, &mut problems));
        let seas = sea_sheet.map(|s| read_seas(&s, &mut problems));
        match (matrices, stations, station_mapping) {
            (Some(matrices), Some(stations), Some(station_mapping)) if problems.is_empty() => {
                Ok(MasterIndex {
                    matrices,
                    stations,
                    station_mapping,
                    seas,
                })
            }
            _ => Err(IndexRefused { problems }),
        }
    }

    /// What `value`, a Sample matrix written in a template, stands for, ignoring capitals and
    /// surrounding spaces; `None` when the index does not have it
    pub fn matrix(&self, value: &str) -> Option<&MatrixEntry> {
        self.matrices.get(&matrix_key(value))
    }

    pub fn stations(&self) -> &[Station] {
        &self.stations
    }

    pub fn station_mapping(&self) -> &[MappedRows] {
        &self.station_mapping
    }

    /// The [`SEA_MAPPING_SHEET`]; `None` when the index has none
    pub fn seas(&self) -> Option<&SeaMapping> {
        self.seas.as_ref()
    }

    /// One line for the run log: how much the index holds
    pub fn summary(&self) -> String {
        let seas = match &self.seas {
            Some(seas) => format!(", {} sea(s)", seas.len()),
            None => String::new(),
        };
        format!(
            "Master data index: {} Sample matrix value(s), {} station(s), {} Station mapping row(s){seas}",
            self.matrices.len(),
            self.stations.len(),
            self.station_mapping.len()
        )
    }
}

/// A sheet of the index, its columns found by header
struct Sheet<'a> {
    name: &'a str,
    range: Range<Data>,
    /// By header, trimmed
    columns: HashMap<String, usize>,
    /// The Excel row number of the range's first row, the headers
    first_row: u32,
    /// Whether a header appears twice: which of its columns to read is unknown
    duplicated: bool,
}

/// A data row of a [`Sheet`]
struct Row<'s, 'a> {
    sheet: &'s Sheet<'a>,
    cells: &'s [Data],
    /// Its Excel row number
    number: u32,
}

impl<'a> Sheet<'a> {
    fn new(name: &'a str, range: Range<Data>, problems: &mut Vec<String>) -> Sheet<'a> {
        let (first_row, _) = range.start().unwrap_or((0, 0));
        let first_row = first_row.saturating_add(1);
        let mut columns = HashMap::new();
        let mut duplicated = false;
        if let Some(headers) = range.rows().next() {
            for (i, header) in headers.iter().enumerate() {
                let header = header.to_string().trim().to_string();
                if header.is_empty() {
                    continue;
                }
                if columns.insert(header.clone(), i).is_some() {
                    duplicated = true;
                    problems.push(format!(
                        "{name}: the column \"{header}\" appears more than once."
                    ));
                }
            }
        }
        Sheet {
            name,
            range,
            columns,
            first_row,
            duplicated,
        }
    }

    /// The index of each of `headers`, in that order; `None` after listing the missing ones, or
    /// when a header appears twice (already listed)
    fn require<const N: usize>(
        &self,
        headers: [&str; N],
        problems: &mut Vec<String>,
    ) -> Option<[usize; N]> {
        if self.duplicated {
            return None;
        }
        let missing: Vec<&str> = headers
            .iter()
            .filter(|h| !self.columns.contains_key(**h))
            .copied()
            .collect();
        if !missing.is_empty() {
            problems.push(format!(
                "{}: the column(s) {} are missing.",
                self.name,
                missing
                    .iter()
                    .map(|h| format!("\"{h}\""))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            return None;
        }
        let mut found = [0; N];
        for (slot, header) in found.iter_mut().zip(headers) {
            *slot = self.columns.get(header).copied().unwrap_or_default();
        }
        Some(found)
    }

    /// The rows after the headers that have any data
    fn rows(&self) -> impl Iterator<Item = Row<'_, 'a>> {
        let first_row = self.first_row;
        self.range
            .rows()
            .zip(0_u32..)
            .skip(1)
            .filter(|(cells, _)| cells.iter().any(|cell| !is_blank(cell)))
            .map(move |(cells, offset)| Row {
                sheet: self,
                cells,
                number: first_row.saturating_add(offset),
            })
    }
}

fn is_blank(cell: &Data) -> bool {
    match cell {
        Data::Empty => true,
        Data::String(s) => s.trim().is_empty(),
        _ => false,
    }
}

/// The name of the column at `index`, such as "A" or "AB"
fn column_letters(index: usize) -> String {
    let mut letters = Vec::new();
    let mut n = index;
    loop {
        let letter = u8::try_from(n % 26).unwrap_or_default();
        letters.push(char::from(b'A'.saturating_add(letter)));
        if n < 26 {
            break;
        }
        n = (n / 26).saturating_sub(1);
    }
    letters.iter().rev().collect()
}

impl Row<'_, '_> {
    fn cell(&self, column: usize) -> &Data {
        self.cells.get(column).unwrap_or(&Data::Empty)
    }

    /// Such as "Stations!A12"
    fn at(&self, column: usize) -> String {
        format!(
            "{}!{}{}",
            self.sheet.name,
            column_letters(column),
            self.number
        )
    }

    /// The text of the cell, trimmed; a whole number without decimals, as station "2" is stored
    /// as 2.0. `None` when blank; a problem for an Excel error.
    fn text(&self, column: usize, problems: &mut Vec<String>) -> Option<String> {
        match self.cell(column) {
            Data::Empty => None,
            Data::String(s) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
            Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => Some(format!("{f:.0}")),
            Data::Error(e) => {
                problems.push(format!("{} holds the error {e}.", self.at(column)));
                None
            }
            other => Some(other.to_string()),
        }
    }

    /// Like [`Row::text`], a problem when blank
    fn required(&self, column: usize, header: &str, problems: &mut Vec<String>) -> Option<String> {
        let text = self.text(column, problems);
        if text.is_none() && !matches!(self.cell(column), Data::Error(_)) {
            problems.push(format!("{} ({header}) is blank.", self.at(column)));
        }
        text
    }

    /// An Excel row number of a template: a whole number from 2 (row 1 holds the headers)
    fn template_row(&self, column: usize, header: &str, problems: &mut Vec<String>) -> Option<u32> {
        let number = match self.cell(column) {
            Data::Float(f) if f.fract() == 0.0 && *f >= 2.0 && *f <= f64::from(u32::MAX) => {
                format!("{f:.0}").parse().ok()
            }
            Data::Int(i) if *i >= 2 => u32::try_from(*i).ok(),
            _ => None,
        };
        if number.is_none() {
            problems.push(format!(
                "{} ({header}) is \"{}\", not a row number from 2.",
                self.at(column),
                self.cell(column)
            ));
        }
        number
    }
}

fn read_matrices(sheet: &Sheet, problems: &mut Vec<String>) -> HashMap<String, MatrixEntry> {
    const KEY: &str = "Sample matrix";
    let Some([key_col, matrix_col, code_col, submatrix_col]) =
        sheet.require([KEY, "matrix", "matrix_code", "submatrix"], problems)
    else {
        return HashMap::new();
    };
    // Each entry with the row it was read from, to name both rows of a conflict
    let mut entries: HashMap<String, (MatrixEntry, u32)> = HashMap::new();
    for row in sheet.rows() {
        let key = row.text(key_col, problems);
        let name = row.text(matrix_col, problems);
        let code = row.text(code_col, problems);
        let submatrix = row.text(submatrix_col, problems);
        let Some(key) = key else {
            problems.push(format!(
                "{} ({KEY}) is blank, but the row has values.",
                row.at(key_col)
            ));
            continue;
        };
        let entry = match (name, code) {
            (Some(name), Some(code)) => MatrixEntry::Matrix(Matrix {
                name,
                code,
                submatrix,
            }),
            (None, None) if submatrix.is_none() => MatrixEntry::NotASample,
            _ => {
                problems.push(format!(
                    "{}:{} \"{key}\": matrix and matrix_code must both be given, or neither (with no submatrix) for what is not a sample.",
                    sheet.name, row.number
                ));
                continue;
            }
        };
        match entries.entry(matrix_key(&key)) {
            Entry::Vacant(slot) => {
                slot.insert((entry, row.number));
            }
            Entry::Occupied(slot) => {
                let (first, first_row) = slot.get();
                if *first != entry {
                    problems.push(format!(
                        "{}: rows {first_row} and {} give \"{key}\" different values (capitals and surrounding spaces are ignored).",
                        sheet.name, row.number
                    ));
                }
            }
        }
    }
    entries
        .into_iter()
        .map(|(key, (entry, _))| (key, entry))
        .collect()
}

fn read_seas(sheet: &Sheet, problems: &mut Vec<String>) -> SeaMapping {
    const CODE: &str = "Code";
    const NAME: &str = "Sea name";
    let Some([code_col, name_col]) = sheet.require([CODE, NAME], problems) else {
        return SeaMapping::default();
    };
    let mut codes = HashMap::new();
    for row in sheet.rows() {
        let code = row.required(code_col, CODE, problems);
        let name = row.required(name_col, NAME, problems);
        if let (Some(code), Some(name)) = (code, name) {
            add_sea(&mut codes, &name, &code, &row.at(code_col), problems);
        }
    }
    SeaMapping { codes }
}

fn read_stations(sheet: &Sheet, problems: &mut Vec<String>) -> Vec<Station> {
    const ID: &str = "station_id";
    const CASE_STUDY: &str = "case_study_code";
    let Some([id_col, case_study_col, campaign_col, labels_col]) = sheet.require(
        [ID, CASE_STUDY, "campaign_code", "source_station_labels"],
        problems,
    ) else {
        return Vec::new();
    };
    let mut stations = Vec::new();
    // By (campaign, station), the row each was read from
    let mut seen: HashMap<(Option<String>, String), u32> = HashMap::new();
    for row in sheet.rows() {
        let id = row.required(id_col, ID, problems);
        let case_study = row.required(case_study_col, CASE_STUDY, problems);
        let campaign = row.text(campaign_col, problems);
        let labels = row
            .text(labels_col, problems)
            .map(|labels| {
                labels
                    .split(';')
                    .map(str::trim)
                    .filter(|label| !label.is_empty() && !label.eq_ignore_ascii_case("N/A"))
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();
        let (Some(id), Some(case_study)) = (id, case_study) else {
            continue;
        };
        if let Some(first) = seen.insert((campaign.clone(), id.clone()), row.number) {
            problems.push(format!(
                "{}: rows {first} and {} are both station \"{id}\" of campaign \"{}\".",
                sheet.name,
                row.number,
                campaign.as_deref().unwrap_or("(none)")
            ));
            continue;
        }
        stations.push(Station {
            id,
            case_study,
            campaign,
            labels,
        });
    }
    stations
}

fn read_station_mapping(sheet: &Sheet, problems: &mut Vec<String>) -> Vec<MappedRows> {
    const FILE: &str = "source_file";
    const START: &str = "row_start";
    const END: &str = "row_end";
    let Some([file_col, start_col, end_col, campaign_col, station_col]) =
        sheet.require([FILE, START, END, "campaign_code", "station_id"], problems)
    else {
        return Vec::new();
    };
    let mut mapping: Vec<(u32, MappedRows)> = Vec::new();
    for row in sheet.rows() {
        let source_file = row.required(file_col, FILE, problems);
        let start = row.template_row(start_col, START, problems);
        let end = row.template_row(end_col, END, problems);
        let campaign = row.text(campaign_col, problems);
        let station = row.text(station_col, problems);
        let (Some(source_file), Some(start), Some(end)) = (source_file, start, end) else {
            continue;
        };
        if start > end {
            problems.push(format!(
                "{}:{}: {START} {start} is after {END} {end}.",
                sheet.name, row.number
            ));
            continue;
        }
        mapping.push((
            row.number,
            MappedRows {
                source_file,
                rows: start..=end,
                campaign,
                station,
            },
        ));
    }
    // A row given twice would get the station and campaign of whichever comes first
    for (i, (first_row, first)) in mapping.iter().enumerate() {
        for (second_row, second) in mapping.iter().skip(i.saturating_add(1)) {
            let start = *first.rows.start().max(second.rows.start());
            let end = *first.rows.end().min(second.rows.end());
            if first.source_file == second.source_file && start <= end {
                let rows = if start == end {
                    format!("row {start}")
                } else {
                    format!("rows {start}-{end}")
                };
                problems.push(format!(
                    "{name}:{first_row} and {name}:{second_row} both give {rows} of \"{}\".",
                    first.source_file,
                    name = sheet.name
                ));
            }
        }
    }
    mapping.into_iter().map(|(_, mapped)| mapped).collect()
}

/// What normalising the Sample matrix of a sheet's rows did; see [`MasterIndex::normalise_matrix`]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MatrixNormalised {
    /// The rows normalised, counted by the value written and the matrix and sub-matrix it became
    pub normalised: BTreeMap<(String, String, Option<String>), usize>,
    /// The rows left out because the index says their value is not a sample, by value written
    pub left_out: BTreeMap<String, Vec<usize>>,
    /// The rows whose value the index does not have, by value written: they stop the run
    pub unknown: BTreeMap<String, Vec<usize>>,
    /// The matrix code of each row normalised, by row number, for the new Sample code
    pub matrix_codes: BTreeMap<usize, String>,
    /// The rows without a Sample matrix: they stop the run, as the new Sample code needs it
    pub blank: Vec<usize>,
}

/// Row numbers as runs, such as "64, 104-112"
pub(crate) fn row_list(rows: &[usize]) -> String {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for &row in rows {
        match runs.last_mut() {
            Some((_, end)) if end.checked_add(1) == Some(row) => *end = row,
            _ => runs.push((row, row)),
        }
    }
    runs.iter()
        .map(|&(start, end)| {
            if start == end {
                start.to_string()
            } else {
                format!("{start}-{end}")
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

impl MatrixNormalised {
    /// The rows normalised
    pub fn count(&self) -> usize {
        self.normalised
            .values()
            .fold(0, |sum, n| sum.saturating_add(*n))
    }

    /// For the run log: each value written, what it became and in how many rows; then the rows
    /// left out
    pub fn lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .normalised
            .iter()
            .map(|((written, matrix, submatrix), rows)| {
                let submatrix = submatrix
                    .as_deref()
                    .map_or("no sub-matrix".to_string(), |s| {
                        format!("sub-matrix \"{s}\"")
                    });
                format!("  \"{written}\" → {matrix}, {submatrix}: {rows} row(s)")
            })
            .collect();
        lines.extend(self.left_out.iter().map(|(written, rows)| {
            format!(
                "  \"{written}\" is not a sample in the Master data index: row(s) {} left out",
                row_list(rows)
            )
        }));
        lines
    }

    /// What stops the run, if anything: the values the index does not have, and the rows
    /// without a value
    pub fn problem(&self) -> Option<String> {
        let unknown = (!self.unknown.is_empty()).then(|| {
            format!(
                "{} Sample matrix value(s) are not in the Master data index. Add them to its {MATRIX_MAPPING_SHEET} sheet, or correct the rows, and try again:\n  {}",
                self.unknown.len(),
                self.unknown
                    .iter()
                    .map(|(written, rows)| format!("\"{written}\": row(s) {}", row_list(rows)))
                    .collect::<Vec<_>>()
                    .join("\n  ")
            )
        });
        let blank = (!self.blank.is_empty()).then(|| {
            format!(
                "Some rows have no Sample matrix, which their new Sample code needs. Fill it in and try again: row(s) {}",
                row_list(&self.blank)
            )
        });
        let lines: Vec<String> = unknown.into_iter().chain(blank).collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }
}

impl MasterIndex {
    /// Replace the [`SAMPLE_MATRIX_FIELD`] of each row with the matrix the index gives it, and
    /// set `sub_matrix_field` to its sub-matrix (`null` when it has none), adding that column
    /// after the matrix when `headers` lacks it (whatever its required marker). Rows whose value
    /// is not a sample are removed. Rows with a blank matrix, or a value the index lacks, are kept
    /// as they are and listed: the new Sample code needs their matrix code. Refused when the rows
    /// have no [`SAMPLE_MATRIX_FIELD`] column.
    pub fn normalise_matrix(
        &self,
        headers: &mut Vec<String>,
        rows: &mut Vec<ParsedExcelRow>,
        sub_matrix_field: &str,
    ) -> Result<MatrixNormalised, String> {
        let Some(position) = column(headers, SAMPLE_MATRIX_FIELD) else {
            return Err(format!(
                "The sheet has no \"{SAMPLE_MATRIX_FIELD}\" column, needed to normalise it with the Master data index."
            ));
        };
        let matrix_field = headers.get(position).cloned().unwrap_or_default();
        let sub_matrix_field = existing_or_added(headers, sub_matrix_field, position);
        let sub_matrix_field = sub_matrix_field.as_str();
        let mut outcome = MatrixNormalised::default();
        rows.retain_mut(|(row_number, row)| {
            let written = match row.get(&matrix_field) {
                None | Some(Value::Null) => None,
                Some(Value::String(s)) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
                Some(other) => Some(other.to_string()),
            };
            let Some(written) = written else {
                row.insert(sub_matrix_field.to_string(), Value::Null);
                outcome.blank.push(*row_number);
                return true;
            };
            match self.matrix(&written) {
                Some(MatrixEntry::Matrix(matrix)) => {
                    row.insert(matrix_field.clone(), Value::String(matrix.name.clone()));
                    row.insert(
                        sub_matrix_field.to_string(),
                        matrix.submatrix.clone().map_or(Value::Null, Value::String),
                    );
                    let count = outcome
                        .normalised
                        .entry((written, matrix.name.clone(), matrix.submatrix.clone()))
                        .or_default();
                    *count = count.saturating_add(1);
                    outcome
                        .matrix_codes
                        .insert(*row_number, matrix.code.clone());
                    true
                }
                Some(MatrixEntry::NotASample) => {
                    outcome
                        .left_out
                        .entry(written)
                        .or_default()
                        .push(*row_number);
                    false
                }
                None => {
                    row.insert(sub_matrix_field.to_string(), Value::Null);
                    outcome
                        .unknown
                        .entry(written)
                        .or_default()
                        .push(*row_number);
                    true
                }
            }
        });
        Ok(outcome)
    }
}

/// The header of the column `field` in `headers`, whatever its required marker; added after
/// `position` when `headers` lacks it
fn existing_or_added(headers: &mut Vec<String>, field: &str, position: usize) -> String {
    match column(headers, field).and_then(|i| headers.get(i)) {
        Some(header) => header.clone(),
        None => {
            headers.insert(position.saturating_add(1), field.to_string());
            field.to_string()
        }
    }
}

/// The position of the column `field` in `headers`, whatever its required marker ("*")
fn column(headers: &[String], field: &str) -> Option<usize> {
    headers
        .iter()
        .position(|h| h.trim_end_matches('*').trim_end() == field)
}

/// How a Station Label is matched: ignoring capitals and surrounding spaces, a whole number
/// without decimals, as Arctic stations are numbered; `None` when blank or "N/A"
fn label_key(value: Option<&Value>) -> Option<String> {
    let text = match value? {
        Value::Null => return None,
        Value::String(s) => s.trim().to_lowercase(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.0}"),
            _ => n.to_string(),
        },
        other => other.to_string(),
    };
    let text = text.strip_suffix(".0").map(String::from).unwrap_or(text);
    (!text.is_empty() && text != "n/a").then_some(text)
}

/// What finding the station of a sheet's rows did; see [`MasterIndex::assign_stations`]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StationsAssigned {
    /// The campaigns of the template, from its Station mapping rows
    pub campaigns: Vec<String>,
    /// Rows whose station was found by their Station Label
    pub by_label: usize,
    /// Rows without a label whose station Station mapping gives by row number
    pub by_row: usize,
    /// Labels no station of the template's campaigns has, with their rows
    pub label_not_found: BTreeMap<String, Vec<usize>>,
    /// Labels several stations of the template's campaigns have, with their rows
    pub ambiguous: BTreeMap<String, Vec<usize>>,
    /// Rows without a label for which Station mapping gives no station
    pub no_station: Vec<usize>,
    /// Stations Station mapping gives rows without a label that the Stations sheet lacks, as
    /// "ID (campaign)", with their rows
    pub not_in_stations: BTreeMap<String, Vec<usize>>,
    /// The station of each row whose station was found, by row number, for the new Sample code
    pub stations: BTreeMap<usize, Station>,
}

impl StationsAssigned {
    /// For the run log
    pub fn line(&self) -> String {
        let campaigns = if self.campaigns.is_empty() {
            String::new()
        } else {
            format!(" (campaign(s) {})", self.campaigns.join(", "))
        };
        format!(
            "✅ Station found for {} row(s){campaigns}: {} by Station Label, {} by Station mapping row",
            self.by_label.saturating_add(self.by_row),
            self.by_label,
            self.by_row
        )
    }

    /// What stops the run, if anything: each row whose station was not found, and why
    pub fn problem(&self) -> Option<String> {
        let mut lines: Vec<String> = Vec::new();
        lines.extend(self.label_not_found.iter().map(|(label, rows)| {
            format!(
                "Station Label \"{label}\" is not a label of any station of {} in the {STATIONS_SHEET} sheet: row(s) {}",
                self.campaigns.join(", "),
                row_list(rows)
            )
        }));
        lines.extend(self.ambiguous.iter().map(|(label, rows)| {
            format!(
                "Station Label \"{label}\" is a label of more than one station of {} in the {STATIONS_SHEET} sheet: row(s) {}",
                self.campaigns.join(", "),
                row_list(rows)
            )
        }));
        if !self.no_station.is_empty() {
            lines.push(format!(
                "No Station Label, and no station in the {STATION_MAPPING_SHEET} sheet: row(s) {}",
                row_list(&self.no_station)
            ));
        }
        lines.extend(self.not_in_stations.iter().map(|(station, rows)| {
            format!(
                "The {STATION_MAPPING_SHEET} sheet gives station {station}, which the {STATIONS_SHEET} sheet does not have: row(s) {}",
                row_list(rows)
            )
        }));
        (!lines.is_empty()).then(|| {
            format!(
                "The station of some rows was not found in the Master data index. Correct the rows or the index and try again:\n  {}",
                lines.join("\n  ")
            )
        })
    }
}

/// The rows [`StationsAssigned::keep_campaign`] left out
#[derive(Debug, Clone, PartialEq)]
pub struct CampaignKept {
    /// The campaign imported
    pub campaign: String,
    /// The rows of the template's other campaigns, by campaign
    pub left_out: BTreeMap<String, Vec<usize>>,
}

impl CampaignKept {
    /// For the run log: the rows left out, by campaign
    pub fn lines(&self) -> Vec<String> {
        self.left_out
            .iter()
            .map(|(campaign, rows)| {
                format!(
                    "  Rows of campaign {campaign} left out, as only {} is imported: row(s) {}",
                    self.campaign,
                    row_list(rows)
                )
            })
            .collect()
    }
}

impl StationsAssigned {
    /// Keep the rows of `campaign` only, as each campaign has a dataset of its own: remove the
    /// rows whose station is of another campaign. A row whose station was not found is kept, as
    /// it stops the run. Refused when `campaign` is not one of the template's campaigns, or is
    /// `None` and the template has several, whose rows would all go into one dataset.
    pub fn keep_campaign(
        &self,
        rows: &mut Vec<ParsedExcelRow>,
        campaign: Option<&str>,
    ) -> Result<CampaignKept, String> {
        let campaign = match (campaign, self.campaigns.as_slice()) {
            (Some(given), campaigns) if campaigns.iter().any(|c| c == given) => given,
            (Some(given), campaigns) => {
                return Err(format!(
                    "--campaign {given} is not a campaign of the sheet, whose Station mapping rows give {}.",
                    campaigns.join(", ")
                ));
            }
            (None, [only]) => only.as_str(),
            (None, campaigns) => {
                return Err(format!(
                    "The sheet holds the rows of campaigns {}, and each campaign has a dataset of its own. Give --campaign with the campaign of the dataset and try again.",
                    campaigns.join(", ")
                ));
            }
        };
        let mut left_out: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        rows.retain(|(row_number, _)| {
            match self
                .stations
                .get(row_number)
                .and_then(|s| s.campaign.as_deref())
            {
                Some(other) if other != campaign => {
                    left_out
                        .entry(other.to_string())
                        .or_default()
                        .push(*row_number);
                    false
                }
                _ => true,
            }
        });
        Ok(CampaignKept {
            campaign: campaign.to_string(),
            left_out,
        })
    }
}

impl MasterIndex {
    /// Set `station_field` of each row of `source_file`'s sheet to its station's ID, adding that
    /// column after the Station Label when `headers` lacks it (whatever its required marker). The
    /// template's campaigns are those of its Station mapping rows. A row with a
    /// [`STATION_LABEL_FIELD`] gets the station with that label (ignoring capitals and surrounding
    /// spaces) of the campaign of its Station mapping row, or of any of the template's campaigns
    /// when no row with a campaign gives it; a row with none, or "N/A", gets the station Station
    /// mapping gives its row number. Rows whose station is not found keep `null` and are listed.
    /// With [`CampaignSource::Columns`], every row gets the station Station mapping gives its row
    /// number, whatever its label, and the Station mapping rows need no campaign.
    /// Refused when the rows have no Station Label column, or Station mapping has no row for
    /// `source_file`, or, with [`CampaignSource::Stations`], none with a campaign.
    pub fn assign_stations(
        &self,
        source_file: &str,
        headers: &mut Vec<String>,
        rows: &mut [ParsedExcelRow],
        station_field: &str,
        source: CampaignSource,
    ) -> Result<StationsAssigned, String> {
        let Some(position) = column(headers, STATION_LABEL_FIELD) else {
            return Err(format!(
                "The sheet has no \"{STATION_LABEL_FIELD}\" column, needed to find its stations in the Master data index."
            ));
        };
        let mapping: Vec<&MappedRows> = self
            .station_mapping
            .iter()
            .filter(|m| m.source_file == source_file)
            .collect();
        if mapping.is_empty() {
            let unknown = match source {
                CampaignSource::Stations => "its campaign is",
                CampaignSource::Columns => "its stations are",
            };
            return Err(format!(
                "The {STATION_MAPPING_SHEET} sheet of the Master data index has no row for \"{source_file}\", so {unknown} unknown. Check the file name in its source_file column."
            ));
        }
        let mut campaigns: Vec<String> =
            mapping.iter().filter_map(|m| m.campaign.clone()).collect();
        campaigns.sort();
        campaigns.dedup();
        if campaigns.is_empty() && source == CampaignSource::Stations {
            return Err(format!(
                "The {STATION_MAPPING_SHEET} rows of \"{source_file}\" in the Master data index have no campaign_code, so its rows cannot be given a Sample code. Fill in the campaign and try again."
            ));
        }
        // The stations of those campaigns by label; several for an ambiguous label
        let mut by_label: HashMap<String, Vec<&Station>> = HashMap::new();
        for station in &self.stations {
            if !station
                .campaign
                .as_ref()
                .is_some_and(|c| campaigns.contains(c))
            {
                continue;
            }
            for label in &station.labels {
                let found = by_label.entry(label.trim().to_lowercase()).or_default();
                if !found
                    .iter()
                    .any(|s| s.id == station.id && s.campaign == station.campaign)
                {
                    found.push(station);
                }
            }
        }
        let label_field = headers.get(position).cloned().unwrap_or_default();
        let station_field = existing_or_added(headers, station_field, position);
        let mut outcome = StationsAssigned {
            campaigns,
            ..StationsAssigned::default()
        };
        for (row_number, row) in rows.iter_mut() {
            // No two Station mapping rows of a file give the same row
            let mapped = u32::try_from(*row_number)
                .ok()
                .and_then(|n| mapping.iter().find(|m| m.rows.contains(&n)));
            let label = match source {
                CampaignSource::Stations => label_key(row.get(&label_field)),
                CampaignSource::Columns => None,
            };
            let station = match label {
                Some(label) => {
                    // A row of a campaign takes that campaign's stations only
                    let candidates: Vec<&Station> = by_label
                        .get(&label)
                        .into_iter()
                        .flatten()
                        .filter(|s| match mapped.and_then(|m| m.campaign.as_ref()) {
                            Some(campaign) => s.campaign.as_ref() == Some(campaign),
                            None => true,
                        })
                        .copied()
                        .collect();
                    match candidates.as_slice() {
                        [station] => {
                            outcome.by_label = outcome.by_label.saturating_add(1);
                            Some(*station)
                        }
                        [_, _, ..] => {
                            outcome
                                .ambiguous
                                .entry(label)
                                .or_default()
                                .push(*row_number);
                            None
                        }
                        [] => {
                            outcome
                                .label_not_found
                                .entry(label)
                                .or_default()
                                .push(*row_number);
                            None
                        }
                    }
                }
                None => {
                    let mapped =
                        mapped.and_then(|m| m.station.as_ref().map(|id| (id, m.campaign.as_ref())));
                    match mapped {
                        Some((id, campaign)) => {
                            let station = self
                                .stations
                                .iter()
                                .find(|s| &s.id == id && s.campaign.as_ref() == campaign);
                            match station {
                                Some(station) => {
                                    outcome.by_row = outcome.by_row.saturating_add(1);
                                    Some(station)
                                }
                                None => {
                                    let name = format!(
                                        "\"{id}\" ({})",
                                        campaign.map_or("no campaign", String::as_str)
                                    );
                                    outcome
                                        .not_in_stations
                                        .entry(name)
                                        .or_default()
                                        .push(*row_number);
                                    None
                                }
                            }
                        }
                        None => {
                            outcome.no_station.push(*row_number);
                            None
                        }
                    }
                }
            };
            row.insert(
                station_field.clone(),
                station.map_or(Value::Null, |s| Value::String(s.id.clone())),
            );
            if let Some(station) = station {
                outcome.stations.insert(*row_number, station.clone());
            }
        }
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_lists_join_consecutive_rows() {
        let cases: [(&[usize], &str); 4] = [
            (&[], ""),
            (&[64], "64"),
            (&[64, 108, 145], "64, 108, 145"),
            (&[2, 3, 4, 7, 9, 10], "2-4, 7, 9-10"),
        ];
        for (rows, expected) in cases {
            assert_eq!(row_list(rows), expected, "{rows:?}");
        }
    }

    #[test]
    fn column_letters_follow_excel() {
        let cases = [
            (0, "A"),
            (1, "B"),
            (25, "Z"),
            (26, "AA"),
            (27, "AB"),
            (701, "ZZ"),
            (702, "AAA"),
        ];
        for (index, expected) in cases {
            assert_eq!(column_letters(index), expected, "{index}");
        }
    }
}
