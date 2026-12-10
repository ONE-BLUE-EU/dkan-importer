//! The Master data index: the workbook that says how each Sample row is normalised while it is
//! imported. Read from its bytes into checked tables; every problem is listed, so one run shows
//! all there is to correct in the index.
//!
//! Its sheets, each with its headers in the first row:
//! - **Matrix mapping**: each Sample matrix written in a template, with the uniform matrix, its
//!   code and the sub-matrix;
//! - **Stations**: each station of a campaign, with the labels templates use for it;
//! - **Station mapping**: for rows of a template, the station they were sampled at.
//!
//! Whether the index fits a template, for example whether a station it maps rows to exists, is
//! checked for that template's rows only: the index also covers templates not imported yet.

use calamine::{Data, Range, Reader, Xlsx};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ops::RangeInclusive;

pub const MATRIX_MAPPING_SHEET: &str = "Matrix mapping";
pub const STATIONS_SHEET: &str = "Stations";
pub const STATION_MAPPING_SHEET: &str = "Station mapping";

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

        let matrices = matrix_sheet.map(|s| read_matrices(&s, &mut problems));
        let stations = stations_sheet.map(|s| read_stations(&s, &mut problems));
        let station_mapping = mapping_sheet.map(|s| read_station_mapping(&s, &mut problems));
        match (matrices, stations, station_mapping) {
            (Some(matrices), Some(stations), Some(station_mapping)) if problems.is_empty() => {
                Ok(MasterIndex {
                    matrices,
                    stations,
                    station_mapping,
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

    /// One line for the run log: how much the index holds
    pub fn summary(&self) -> String {
        format!(
            "Master data index: {} Sample matrix value(s), {} station(s), {} Station mapping row(s)",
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
    let mut mapping = Vec::new();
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
        mapping.push(MappedRows {
            source_file,
            rows: start..=end,
            campaign,
            station,
        });
    }
    mapping
}

#[cfg(test)]
mod tests {
    use super::*;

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
