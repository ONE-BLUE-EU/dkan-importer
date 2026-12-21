//! The new Sample code, `ONE-BLUE_<case study>_<place>_<matrix code>_<number>`. The place is
//! the campaign and station, as in `ONE-BLUE_C01_ESP25_ST01_SW_000001`, or, for the Biota templates,
//! whose samples have no station, the sea and the year, as in `ONE-BLUE_C01_BLS25_BIO_000001`; see
//! [`Places`]. The number belongs to a parent sample and is shared by its sub-samples; it is unique
//! among the codes with the same prefix (everything before it).
//!
//! The codes are made from the sheet alone, numbering the parents of each prefix 1, 2, 3... in
//! sheet order (or after the numbers of sheets given before it, whose codes share prefixes with
//! its), so the same sheets and Master data index always give the same codes. A sheet that
//! changes may renumber its parents: the Excel file is the source, and its samples and results are
//! imported again together. Each row keeps its template's Sample Code in the field
//! [`SOURCE_SAMPLE_CODE_FIELD_NAME`]: with the Sample Tag, it is what results are matched by.
//!
//! Which rows are one parent sample:
//! 1. rows with the same Sample Code as the template writes it, of the same campaign (with
//!    [`Places::Seas`], the same case study), are one parent;
//! 2. rows with different Sample Codes are one parent when they have the same campaign, station,
//!    matrix code, sub-matrix, Date of sampling start, Latitude, Longitude and Depth (a blank cell
//!    matching a blank one: the Irish Sea and Aegean templates record no depth), except a row with
//!    no Latitude, Longitude and Depth at all: it says nothing about where it was taken (the
//!    on-board experiment of the Spanish Coast template), so it joins no other row by this rule.
//!    Not with [`Places::Seas`]: in the Biota templates each Sample Code is an organism, or a
//!    tissue of one, and many are caught at one place and time;
//! 3. a row without a Sample Code is a parent of its own.

use crate::excel_validator::ParsedExcelRow;
use crate::master_index::{
    CAMPAIGN_CODE_COLUMN, CASE_STUDY_COLUMN, CampaignSource, SeaMapping, Station, row_list,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The data dictionary field of the new Sample code, replacing the template's
pub const SAMPLE_CODE_FIELD_NAME: &str = "sample_code";
/// The data dictionary field of the Sample Tag, kept as written
pub const SAMPLE_TAG_FIELD_NAME: &str = "sample_tag";
/// The data dictionary field keeping the Sample Code as the template writes it
pub const SOURCE_SAMPLE_CODE_FIELD_NAME: &str = "source_sample_code";
/// The columns that, with the station and the matrix, tell apart the parent samples of rows with
/// different Sample Codes
const PARENT_FIELDS: [&str; 4] = [
    "Date of sampling start",
    "Latitude",
    "Longitude",
    "Depth (m)",
];
/// The [`PARENT_FIELDS`] saying where a sample was taken; a row with none of them is not joined to
/// others by them (rule 2 in the module's documentation)
const PLACE_FIELDS: [&str; 3] = ["Latitude", "Longitude", "Depth (m)"];
/// The largest number a Sample code has room for (six digits)
pub const MAX_NUMBER: u32 = 999_999;
const CODE_START: &str = "ONE-BLUE";
/// The column of a Sample sheet with the row's sea, read with [`Places::Seas`]. Found whatever its
/// required marker: the templates write "Name of sea*".
pub const SEA_COLUMN: &str = "Name of sea";
/// The column whose year a code made with [`Places::Seas`] gives
const DATE_FIELD: &str = "Date of sampling start";

/// A Sample Tag or Sample Code compared or kept: trimmed, and a whole number written with
/// decimals, as Excel stores codes such as 24019001, without them
pub fn key_text(text: &str) -> String {
    let text = text.trim();
    match text.parse::<f64>() {
        Ok(f) if text.contains('.') && f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 => {
            format!("{f:.0}")
        }
        _ => text.to_string(),
    }
}

/// A text cell, trimmed; `None` when blank or not text
fn text_cell(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
}

/// A cell compared or kept, as [`key_text`]; empty when blank
fn cell_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => key_text(s),
        Some(other) => key_text(&other.to_string()),
    }
}

/// The titles of the columns giving the rows their Sample code: the data dictionary's titles of
/// the fields named in this module, and of the sub-matrix
#[derive(Debug, Clone, Copy)]
pub struct CodeColumns<'a> {
    pub sample_code: &'a str,
    pub sample_tag: &'a str,
    pub source_sample_code: &'a str,
    pub sub_matrix: &'a str,
}

/// What a row's code says between its case study and its matrix code, and where its case study
/// comes from
#[derive(Debug, Clone, Copy)]
pub enum Places<'a> {
    /// `<campaign>_<station>`: the row's station, by row number (a row without one gets no code),
    /// its case study and campaign as `campaigns` says
    Stations {
        stations: &'a BTreeMap<usize, Station>,
        campaigns: CampaignSource,
    },
    /// `<sea code><yy>`, as `BLS25`: the code of the row's [`SEA_COLUMN`] in the index's Sea
    /// mapping, and the last two digits of the year of its Date of sampling start. Its case study
    /// is its own [`CASE_STUDY_COLUMN`] cell. For the Biota templates, whose samples have no
    /// station.
    Seas(&'a SeaMapping),
}

/// The largest number given in each prefix, such as `ONE-BLUE_C01_BLS24_BIO` → 45
pub type LargestNumbers = BTreeMap<String, u32>;

/// What giving the rows their Sample code did; see [`assign_sample_codes`]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SampleCodes {
    /// Rows given a Sample code
    pub rows: usize,
    /// Their parent samples
    pub parents: usize,
    /// The largest number of each prefix, those the numbering continued after included: what the
    /// numbering of a next sheet continues after
    pub largest: LargestNumbers,
    /// What stops the run, each naming its rows
    pub problems: Vec<String>,
}

impl SampleCodes {
    /// For the run log
    pub fn line(&self) -> String {
        format!(
            "✅ Sample code given to {} row(s), in {} parent sample(s)",
            self.rows, self.parents
        )
    }

    /// What stops the run, if anything
    pub fn problem(&self) -> Option<String> {
        (!self.problems.is_empty()).then(|| {
            format!(
                "Some rows cannot be given a Sample code. Correct the rows or the Master data index and try again:\n  {}",
                self.problems.join("\n  ")
            )
        })
    }
}

/// The position of the column `field` in `headers`, whatever its required marker ("*")
fn column(headers: &[String], field: &str) -> Option<usize> {
    let field = field.trim_end_matches('*').trim_end();
    headers
        .iter()
        .position(|h| h.trim_end_matches('*').trim_end() == field)
}

/// The last two digits of the year `text` begins with, as `25` for "2025-05-27 00:00:00"
fn year_digits(text: &str) -> Option<String> {
    let start: Vec<char> = text.trim().chars().take(5).collect();
    match start.as_slice() {
        [a, b, c, d] | [a, b, c, d, '-' | '/']
            if [a, b, c, d].iter().all(|x| x.is_ascii_digit()) =>
        {
            Some(format!("{c}{d}"))
        }
        _ => None,
    }
}

/// Letters and digits only
fn plain(text: &str) -> bool {
    text.chars().all(|c| c.is_ascii_alphanumeric())
}

/// A row given a Sample code
struct Candidate<'a> {
    row: usize,
    /// Rows are one parent within it only: the campaign or, with [`Places::Seas`], the case study
    scope: &'a str,
    /// Its code but the number
    prefix: String,
    /// As the template writes it, as [`key_text`] gives it; empty when it has none
    source_code: String,
    /// What tells its parent sample apart from others of the same prefix
    parent_fields: Vec<String>,
    /// Whether any of the [`PLACE_FIELDS`] is filled in
    placed: bool,
}

/// The root of `x` in `parent`, a union-find forest
fn root(parent: &mut [usize], x: usize) -> usize {
    let mut x = x;
    while let Some(&up) = parent.get(x) {
        if up == x {
            break;
        }
        let grand = parent.get(up).copied().unwrap_or(up);
        if let Some(slot) = parent.get_mut(x) {
            *slot = grand;
        }
        x = up;
    }
    x
}

fn join(parent: &mut [usize], a: usize, b: usize) {
    let (a, b) = (root(parent, a), root(parent, b));
    if let Some(slot) = parent.get_mut(a) {
        *slot = b;
    }
}

/// Give each row whose matrix code is known (`matrix_codes`, by row number) its new Sample code in
/// the column `columns.sample_code`, and the template's Sample Code in `columns.source_sample_code`,
/// added after it when `headers` lacks it. What the code says between case study and matrix code
/// comes from `places`.
///
/// Columns are found whatever their required marker ("*"). Rows are grouped into parent samples
/// by the rule in the module's documentation, and the parents of each prefix are numbered in sheet
/// order from the number after the prefix's in `after` (from 1 when it has none), so that sheets
/// whose codes share prefixes can be numbered one after the other. Nothing is written when there
/// are problems:
/// rows sharing a Sample Code with different prefixes (stations, seas, years or matrices), a row
/// without Sample Tag or Sample Code (its results could not be matched to it), more parents in a
/// prefix than [`MAX_NUMBER`]; with [`Places::Stations`], a station without a campaign or, with
/// [`CampaignSource::Columns`], a row whose case study or campaign cell is blank, is not letters
/// and digits only, or whose case study is not its station's; with [`Places::Seas`], a row whose
/// case study is blank or not letters and digits only, whose sea is blank or not in the Sea
/// mapping, or whose Date of sampling start does not begin with a year.
/// Refused when the rows have no Sample Code, Sample Tag or sub-matrix column, or no column of the
/// [`PARENT_FIELDS`]; with [`CampaignSource::Columns`], no [`CASE_STUDY_COLUMN`] or
/// [`CAMPAIGN_CODE_COLUMN`] column; with [`Places::Seas`], no [`CASE_STUDY_COLUMN`] or
/// [`SEA_COLUMN`] column.
pub fn assign_sample_codes(
    headers: &mut Vec<String>,
    rows: &mut [ParsedExcelRow],
    matrix_codes: &BTreeMap<usize, String>,
    places: Places<'_>,
    columns: CodeColumns<'_>,
    after: &LargestNumbers,
) -> Result<SampleCodes, String> {
    assign_up_to(
        headers,
        rows,
        matrix_codes,
        places,
        columns,
        after,
        MAX_NUMBER,
    )
}

/// [`assign_sample_codes`] with `max_number` in place of [`MAX_NUMBER`], which no test sheet
/// could reach
fn assign_up_to(
    headers: &mut Vec<String>,
    rows: &mut [ParsedExcelRow],
    matrix_codes: &BTreeMap<usize, String>,
    places: Places<'_>,
    columns: CodeColumns<'_>,
    after: &LargestNumbers,
    max_number: u32,
) -> Result<SampleCodes, String> {
    let find = |field: &str| {
        column(headers, field)
            .and_then(|i| headers.get(i).map(|h| (i, h.clone())))
            .ok_or_else(|| {
                format!("The sheet has no \"{field}\" column, needed to give the rows their new Sample code.")
            })
    };
    let (code_position, code_field) = find(columns.sample_code)?;
    let (_, tag_field) = find(columns.sample_tag)?;
    let (_, sub_matrix_field) = find(columns.sub_matrix)?;
    let place_columns = match places {
        Places::Stations {
            campaigns: CampaignSource::Stations,
            ..
        } => None,
        Places::Stations {
            campaigns: CampaignSource::Columns,
            ..
        } => Some((find(CASE_STUDY_COLUMN)?.1, find(CAMPAIGN_CODE_COLUMN)?.1)),
        Places::Seas(_) => Some((find(CASE_STUDY_COLUMN)?.1, find(SEA_COLUMN)?.1)),
    };
    let mut parent_fields: Vec<String> = Vec::new();
    let mut place_fields: Vec<String> = Vec::new();
    let mut missing: Vec<String> = Vec::new();
    for field in PARENT_FIELDS {
        match column(headers, field).and_then(|i| headers.get(i)) {
            Some(header) => {
                if PLACE_FIELDS.contains(&field) {
                    place_fields.push(header.clone());
                }
                parent_fields.push(header.clone());
            }
            None => missing.push(format!("\"{field}\"")),
        }
    }
    if !missing.is_empty() {
        return Err(format!(
            "The sheet has no {} column(s), needed to tell apart the parent samples of rows with different Sample Codes.",
            missing.join(", ")
        ));
    }
    let date_field = column(headers, DATE_FIELD)
        .and_then(|i| headers.get(i).cloned())
        .unwrap_or_else(|| DATE_FIELD.to_string());
    let source_field = column(headers, columns.source_sample_code)
        .and_then(|i| headers.get(i).cloned())
        .unwrap_or_else(|| columns.source_sample_code.to_string());

    let mut outcome = SampleCodes::default();
    let mut candidates: Vec<Candidate> = Vec::new();
    // Each problem's message and its rows, in this order
    let mut problems: Vec<(String, Vec<usize>)> = Vec::new();
    let mut problem =
        |message: String, row: usize| match problems.iter_mut().find(|(m, _)| *m == message) {
            Some((_, rows)) => rows.push(row),
            None => problems.push((message, vec![row])),
        };
    for (row_number, row) in rows.iter() {
        let Some(matrix_code) = matrix_codes.get(row_number) else {
            continue;
        };
        // The case study, the scope, the middle of the code, and what goes first in the parent fields
        let (case_study, scope, middle, place) = match (places, &place_columns) {
            (Places::Stations { stations, .. }, None) => {
                let Some(station) = stations.get(row_number) else {
                    continue;
                };
                let Some(campaign) = station.campaign.as_deref() else {
                    problem(
                        "The station has no campaign in the Stations sheet".to_string(),
                        *row_number,
                    );
                    continue;
                };
                (
                    station.case_study.as_str(),
                    campaign,
                    format!("{campaign}_{}", station.id),
                    station.id.clone(),
                )
            }
            (Places::Stations { stations, .. }, Some((case_study_field, campaign_field))) => {
                let Some(station) = stations.get(row_number) else {
                    continue;
                };
                let (Some(case_study), Some(campaign)) = (
                    text_cell(row.get(case_study_field)),
                    text_cell(row.get(campaign_field)),
                ) else {
                    problem(
                        format!("No {CASE_STUDY_COLUMN} or no {CAMPAIGN_CODE_COLUMN}"),
                        *row_number,
                    );
                    continue;
                };
                if !plain(case_study) || !plain(campaign) {
                    problem(
                        format!(
                            "The {CASE_STUDY_COLUMN} or {CAMPAIGN_CODE_COLUMN} is not letters and digits only"
                        ),
                        *row_number,
                    );
                    continue;
                }
                if case_study != station.case_study {
                    problem(
                        format!(
                            "The {CASE_STUDY_COLUMN} is not that of the row's station in the Stations sheet"
                        ),
                        *row_number,
                    );
                    continue;
                }
                (
                    case_study,
                    campaign,
                    format!("{campaign}_{}", station.id),
                    station.id.clone(),
                )
            }
            (Places::Seas(_), None) => continue,
            (Places::Seas(seas), Some((case_study_field, sea_field))) => {
                let Some(case_study) = text_cell(row.get(case_study_field)) else {
                    problem(format!("No {CASE_STUDY_COLUMN}"), *row_number);
                    continue;
                };
                if !plain(case_study) {
                    problem(
                        format!("The {CASE_STUDY_COLUMN} is not letters and digits only"),
                        *row_number,
                    );
                    continue;
                }
                let Some(sea) = text_cell(row.get(sea_field)) else {
                    problem(format!("No {SEA_COLUMN}"), *row_number);
                    continue;
                };
                let Some(sea_code) = seas.code(sea) else {
                    problem(
                        format!(
                            "The {SEA_COLUMN} \"{sea}\" is not in the Sea mapping of the Master data index"
                        ),
                        *row_number,
                    );
                    continue;
                };
                let Some(year) = year_digits(&cell_text(row.get(&date_field))) else {
                    problem(
                        format!("The {DATE_FIELD} does not begin with a year"),
                        *row_number,
                    );
                    continue;
                };
                let middle = format!("{sea_code}{year}");
                (case_study, case_study, middle.clone(), middle)
            }
        };
        let source_code = cell_text(row.get(&code_field));
        if source_code.is_empty() && cell_text(row.get(&tag_field)).is_empty() {
            problem(
                "No Sample Tag and no Sample Code, so results could not be matched to the row"
                    .to_string(),
                *row_number,
            );
            continue;
        }
        let mut fields = vec![
            place,
            matrix_code.clone(),
            cell_text(row.get(&sub_matrix_field)).to_lowercase(),
        ];
        fields.extend(
            parent_fields
                .iter()
                .map(|field| cell_text(row.get(field)).to_lowercase()),
        );
        candidates.push(Candidate {
            row: *row_number,
            scope,
            prefix: format!("{CODE_START}_{case_study}_{middle}_{matrix_code}"),
            source_code,
            parent_fields: fields,
            placed: place_fields
                .iter()
                .any(|field| !cell_text(row.get(field)).is_empty()),
        });
    }
    outcome.problems.extend(
        problems
            .into_iter()
            .map(|(message, rows)| format!("{message}: row(s) {}", row_list(&rows))),
    );

    // Rules 1 and 2 (not for a row with no place, nor with seas); a row without a Sample Code joins
    // nothing (rule 3)
    let by_place = matches!(places, Places::Stations { .. });
    let mut parent: Vec<usize> = (0..candidates.len()).collect();
    let mut first_by_code: HashMap<(&str, &str), usize> = HashMap::new();
    let mut first_by_fields: HashMap<(&str, &[String]), usize> = HashMap::new();
    for (i, candidate) in candidates.iter().enumerate() {
        if candidate.source_code.is_empty() {
            continue;
        }
        let by_code = (candidate.scope, candidate.source_code.as_str());
        match first_by_code.get(&by_code) {
            Some(&first) => join(&mut parent, i, first),
            None => {
                first_by_code.insert(by_code, i);
            }
        }
        if !candidate.placed || !by_place {
            continue;
        }
        let by_fields = (candidate.scope, candidate.parent_fields.as_slice());
        match first_by_fields.get(&by_fields) {
            Some(&first) => join(&mut parent, i, first),
            None => {
                first_by_fields.insert(by_fields, i);
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..candidates.len() {
        let r = root(&mut parent, i);
        groups.entry(r).or_default().push(i);
    }
    // Numbered in sheet order
    let mut groups: Vec<Vec<usize>> = groups.into_values().collect();
    groups.sort_by_key(|members| members.first().copied());

    let rows_of = |members: &[usize]| {
        let rows: Vec<usize> = members
            .iter()
            .filter_map(|&i| candidates.get(i).map(|c| c.row))
            .collect();
        row_list(&rows)
    };
    let conflict = match places {
        Places::Stations { .. } => "different stations or matrices",
        Places::Seas(_) => "different case studies, seas, years or matrices",
    };
    let mut largest = after.clone();
    let mut codes: HashMap<usize, String> = HashMap::new();
    for members in groups {
        let in_group: Vec<&Candidate> = members.iter().filter_map(|&i| candidates.get(i)).collect();
        let prefixes: BTreeSet<&str> = in_group.iter().map(|c| c.prefix.as_str()).collect();
        let (Some(first), 1) = (in_group.first(), prefixes.len()) else {
            outcome.problems.push(format!(
                "These rows share a Sample Code, so they are one parent sample, but they have {conflict}: row(s) {}",
                rows_of(&members)
            ));
            continue;
        };
        let prefix = &first.prefix;
        let largest = largest.entry(prefix.clone()).or_default();
        let Some(number) = largest.checked_add(1).filter(|n| *n <= max_number) else {
            outcome.problems.push(format!(
                "More than {max_number} parent samples of {prefix}, so no number is left: row(s) {}",
                rows_of(&members)
            ));
            continue;
        };
        *largest = number;
        for candidate in &in_group {
            codes.insert(candidate.row, format!("{prefix}_{number:06}"));
        }
        outcome.parents = outcome.parents.saturating_add(1);
    }
    if !outcome.problems.is_empty() {
        return Ok(outcome);
    }
    outcome.largest = largest;

    if !headers.contains(&source_field) {
        headers.insert(code_position.saturating_add(1), source_field.clone());
    }
    for (row_number, row) in rows.iter_mut() {
        let source = cell_text(row.get(&code_field));
        row.insert(
            source_field.clone(),
            if source.is_empty() {
                Value::Null
            } else {
                Value::String(source)
            },
        );
        if let Some(code) = codes.remove(row_number) {
            row.insert(code_field.clone(), Value::String(code));
            outcome.rows = outcome.rows.saturating_add(1);
        }
    }
    Ok(outcome)
}

/// The new Sample code of each template Sample Code, read from the CSV file of a Samples import:
/// its [`SOURCE_SAMPLE_CODE_FIELD_NAME`] and [`SAMPLE_CODE_FIELD_NAME`] columns. For the sheets of a
/// template that point to their sample by its template Sample Code, such as Biota parameters; see
/// [`recode_sample_codes`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SampleCodeMap {
    codes: HashMap<String, String>,
}

impl SampleCodeMap {
    /// Refused unless the CSV file has both columns, at least one row with a Source Sample Code,
    /// and one Sample code for each Source Sample Code
    pub fn from_csv(csv: &[u8]) -> Result<SampleCodeMap, String> {
        let mut reader = csv::Reader::from_reader(csv);
        let headers = reader
            .headers()
            .map_err(|e| format!("The Samples CSV file cannot be read: {e}"))?
            .clone();
        let position = |name: &str| {
            headers
                .iter()
                .position(|h| h.trim() == name)
                .ok_or_else(|| format!("The Samples CSV file has no \"{name}\" column."))
        };
        let (code_at, source_at) = (
            position(SAMPLE_CODE_FIELD_NAME)?,
            position(SOURCE_SAMPLE_CODE_FIELD_NAME)?,
        );
        let mut codes: HashMap<String, String> = HashMap::new();
        for record in reader.records() {
            let record = record.map_err(|e| format!("The Samples CSV file cannot be read: {e}"))?;
            let source = key_text(record.get(source_at).unwrap_or_default());
            let code = record.get(code_at).unwrap_or_default().trim();
            if source.is_empty() {
                continue;
            }
            if code.is_empty() {
                return Err(format!(
                    "The Samples CSV file gives no Sample code to the Source Sample Code \"{source}\"."
                ));
            }
            match codes.get(&source) {
                Some(known) if known != code => {
                    return Err(format!(
                        "The Samples CSV file gives the Source Sample Code \"{source}\" two Sample codes: \"{known}\" and \"{code}\"."
                    ));
                }
                Some(_) => {}
                None => {
                    codes.insert(source, code.to_string());
                }
            }
        }
        if codes.is_empty() {
            return Err("The Samples CSV file has no row with a Source Sample Code.".to_string());
        }
        Ok(SampleCodeMap { codes })
    }

    /// The new Sample code of the template Sample Code `source`, compared as [`key_text`]
    pub fn code(&self, source: &str) -> Option<&str> {
        self.codes.get(&key_text(source)).map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.codes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.codes.is_empty()
    }
}

/// Gives each row the new Sample code of its template Sample Code (the column `sample_code`), by
/// `map`, keeping the template's in the column `source_sample_code`. Refused, changing nothing,
/// when a row has no Sample Code or one the map does not have; every such row is named. Returns
/// the number of rows given a code.
pub fn recode_sample_codes(
    headers: &mut Vec<String>,
    rows: &mut [ParsedExcelRow],
    map: &SampleCodeMap,
    sample_code: &str,
    source_sample_code: &str,
) -> Result<usize, String> {
    let Some(code_position) = column(headers, sample_code) else {
        return Err(format!(
            "The sheet has no \"{sample_code}\" column, needed to give the rows their new Sample code."
        ));
    };
    let code_field = headers
        .get(code_position)
        .cloned()
        .unwrap_or_else(|| sample_code.to_string());
    let source_field = column(headers, source_sample_code)
        .and_then(|i| headers.get(i).cloned())
        .unwrap_or_else(|| source_sample_code.to_string());

    let mut problems: Vec<(String, Vec<usize>)> = Vec::new();
    let mut codes: Vec<(usize, String, String)> = Vec::new();
    for (index, (row_number, row)) in rows.iter().enumerate() {
        let source = cell_text(row.get(&code_field));
        let message = match map.code(&source) {
            Some(code) => {
                codes.push((index, source, code.to_string()));
                continue;
            }
            None if source.is_empty() => "No Sample Code".to_string(),
            None => format!("The Sample Code \"{source}\" is not in the Samples CSV file"),
        };
        match problems.iter_mut().find(|(m, _)| *m == message) {
            Some((_, rows)) => rows.push(*row_number),
            None => problems.push((message, vec![*row_number])),
        }
    }
    if !problems.is_empty() {
        let lines: Vec<String> = problems
            .iter()
            .map(|(message, rows)| format!("{message}: row(s) {}", row_list(rows)))
            .collect();
        return Err(format!(
            "These rows cannot be given their new Sample code:\n{}",
            lines.join("\n")
        ));
    }

    if !headers.contains(&source_field) {
        headers.insert(code_position.saturating_add(1), source_field.clone());
    }
    let given = codes.len();
    for (index, source, code) in codes {
        if let Some((_, row)) = rows.get_mut(index) {
            row.insert(source_field.clone(), Value::String(source));
            row.insert(code_field.clone(), Value::String(code));
        }
    }
    Ok(given)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Map, json};

    #[test]
    fn more_parents_than_numbers_stops_the_run_and_changes_nothing() {
        // Different codes, all else blank: two parents
        let row = |number: usize, code: &str, depth: f64| {
            let mut row = Map::new();
            row.insert("Sample Code".to_string(), json!(code));
            row.insert("Sample Tag".to_string(), json!(code));
            row.insert("Depth (m)".to_string(), json!(depth));
            (number, row)
        };
        let mut rows = vec![row(2, "A", 5.0), row(3, "B", 47.6)];
        let before = rows.clone();
        let station = Station {
            id: "ST01".to_string(),
            case_study: "C01".to_string(),
            campaign: Some("ESP25".to_string()),
            labels: Vec::new(),
        };
        let matrix_codes = BTreeMap::from([(2, "SW".to_string()), (3, "SW".to_string())]);
        let stations = BTreeMap::from([(2, station.clone()), (3, station)]);
        let columns = CodeColumns {
            sample_code: "Sample Code",
            sample_tag: "Sample Tag",
            source_sample_code: "Source Sample Code",
            sub_matrix: "Sub matrix",
        };
        let mut headers: Vec<String> = ["Sample Code", "Sample Tag", "Sub matrix"]
            .into_iter()
            .chain(PARENT_FIELDS)
            .map(String::from)
            .collect();

        let outcome = assign_up_to(
            &mut headers,
            &mut rows,
            &matrix_codes,
            Places::Stations {
                stations: &stations,
                campaigns: CampaignSource::Stations,
            },
            columns,
            &LargestNumbers::new(),
            1,
        )
        .unwrap();

        let expected = "More than 1 parent samples of ONE-BLUE_C01_ESP25_ST01_SW, so no number is left: row(s) 3";
        assert_eq!(outcome.problems, vec![expected.to_string()]);
        assert_eq!(rows, before);
    }
}
