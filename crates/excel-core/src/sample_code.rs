//! The new Sample code, `ONE-BLUE_<case study>_<campaign>_<station>_<matrix code>_<number>`, such
//! as `ONE-BLUE_C01_ESP25_ST01_SW_000001`. The number belongs to a parent sample and is shared by
//! its sub-samples; it is unique among the codes with the same prefix (everything before it).
//! The case study and campaign are the row's station's, or the row's own cells; see
//! [`CampaignSource`].
//!
//! The codes are made from the sheet alone, numbering the parents of each prefix 1, 2, 3... in
//! sheet order, so the same sheet and Master data index always give the same codes. A sheet that
//! changes may renumber its parents: the Excel file is the source, and its samples and results are
//! imported again together. Each row keeps its template's Sample Code in the field
//! [`SOURCE_SAMPLE_CODE_FIELD_NAME`]: with the Sample Tag, it is what results are matched by.
//!
//! Which rows are one parent sample:
//! 1. rows with the same Sample Code as the template writes it are one parent;
//! 2. rows with different Sample Codes are one parent when they have the same campaign, station,
//!    matrix code, sub-matrix, Date of sampling start, Latitude, Longitude and Depth (a blank cell
//!    matching a blank one: the Irish Sea and Aegean templates record no depth), except a row with
//!    no Latitude, Longitude and Depth at all: it says nothing about where it was taken (the
//!    on-board experiment of the Spanish Coast template), so it joins no other row by this rule;
//! 3. a row without a Sample Code is a parent of its own.

use crate::excel_validator::ParsedExcelRow;
use crate::master_index::{
    CAMPAIGN_CODE_COLUMN, CASE_STUDY_COLUMN, CampaignSource, Station, row_list,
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
    /// Where each row's case study and campaign come from
    pub campaigns: CampaignSource,
}

/// What giving the rows their Sample code did; see [`assign_sample_codes`]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SampleCodes {
    /// Rows given a Sample code
    pub rows: usize,
    /// Their parent samples
    pub parents: usize,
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

/// A row given a Sample code
struct Candidate<'a> {
    row: usize,
    station: &'a Station,
    case_study: &'a str,
    campaign: &'a str,
    matrix_code: &'a str,
    /// As the template writes it, as [`key_text`] gives it; empty when it has none
    source_code: String,
    /// What tells its parent sample apart from others of the same station and matrix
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

/// Give each row whose matrix code and station are known (`matrix_codes`, `stations`, by row
/// number) its new Sample code in the column `columns.sample_code`, and the template's Sample Code
/// in `columns.source_sample_code`, added after it when `headers` lacks it.
///
/// Columns are found whatever their required marker ("*"). Rows are grouped into parent samples
/// by the rule in the module's documentation, and the parents of each prefix are numbered from 1
/// in sheet order. Nothing is written when there are problems:
/// rows sharing a Sample Code with different stations or matrices, a row without Sample Tag or
/// Sample Code (its results could not be matched to it), a station without a campaign or, with
/// [`CampaignSource::Columns`], a row whose case study or campaign cell is blank, is not letters
/// and digits only, or whose case study is not its station's; more parents in a prefix than
/// [`MAX_NUMBER`]. Refused, too, with [`CampaignSource::Columns`], when the rows have no
/// [`CASE_STUDY_COLUMN`] or [`CAMPAIGN_CODE_COLUMN`] column. Refused when the rows have no Sample Code, Sample
/// Tag or sub-matrix column, or no column of the [`PARENT_FIELDS`].
pub fn assign_sample_codes(
    headers: &mut Vec<String>,
    rows: &mut [ParsedExcelRow],
    matrix_codes: &BTreeMap<usize, String>,
    stations: &BTreeMap<usize, Station>,
    columns: CodeColumns<'_>,
) -> Result<SampleCodes, String> {
    assign_up_to(headers, rows, matrix_codes, stations, columns, MAX_NUMBER)
}

/// [`assign_sample_codes`] with `max_number` in place of [`MAX_NUMBER`], which no test sheet
/// could reach
fn assign_up_to(
    headers: &mut Vec<String>,
    rows: &mut [ParsedExcelRow],
    matrix_codes: &BTreeMap<usize, String>,
    stations: &BTreeMap<usize, Station>,
    columns: CodeColumns<'_>,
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
    let campaign_fields = match columns.campaigns {
        CampaignSource::Stations => None,
        CampaignSource::Columns => {
            Some((find(CASE_STUDY_COLUMN)?.1, find(CAMPAIGN_CODE_COLUMN)?.1))
        }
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
    let source_field = column(headers, columns.source_sample_code)
        .and_then(|i| headers.get(i).cloned())
        .unwrap_or_else(|| columns.source_sample_code.to_string());

    let mut outcome = SampleCodes::default();
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut without_campaign: Vec<usize> = Vec::new();
    let mut without_cells: Vec<usize> = Vec::new();
    let mut malformed: Vec<usize> = Vec::new();
    let mut other_case_study: Vec<usize> = Vec::new();
    let mut unidentified: Vec<usize> = Vec::new();
    for (row_number, row) in rows.iter() {
        let (Some(matrix_code), Some(station)) =
            (matrix_codes.get(row_number), stations.get(row_number))
        else {
            continue;
        };
        let (case_study, campaign) = match &campaign_fields {
            None => match station.campaign.as_deref() {
                Some(campaign) => (station.case_study.as_str(), campaign),
                None => {
                    without_campaign.push(*row_number);
                    continue;
                }
            },
            Some((case_study_field, campaign_field)) => {
                match (
                    text_cell(row.get(case_study_field)),
                    text_cell(row.get(campaign_field)),
                ) {
                    (Some(case_study), Some(campaign)) => {
                        if ![case_study, campaign]
                            .iter()
                            .all(|part| part.chars().all(|c| c.is_ascii_alphanumeric()))
                        {
                            malformed.push(*row_number);
                            continue;
                        }
                        if case_study != station.case_study {
                            other_case_study.push(*row_number);
                            continue;
                        }
                        (case_study, campaign)
                    }
                    _ => {
                        without_cells.push(*row_number);
                        continue;
                    }
                }
            }
        };
        let source_code = cell_text(row.get(&code_field));
        if source_code.is_empty() && cell_text(row.get(&tag_field)).is_empty() {
            unidentified.push(*row_number);
            continue;
        }
        let mut fields = vec![
            station.id.clone(),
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
            station,
            case_study,
            campaign,
            matrix_code,
            source_code,
            parent_fields: fields,
            placed: place_fields
                .iter()
                .any(|field| !cell_text(row.get(field)).is_empty()),
        });
    }
    if !without_campaign.is_empty() {
        outcome.problems.push(format!(
            "The station has no campaign in the Stations sheet: row(s) {}",
            row_list(&without_campaign)
        ));
    }
    if !without_cells.is_empty() {
        outcome.problems.push(format!(
            "No {CASE_STUDY_COLUMN} or no {CAMPAIGN_CODE_COLUMN}: row(s) {}",
            row_list(&without_cells)
        ));
    }
    if !malformed.is_empty() {
        outcome.problems.push(format!(
            "The {CASE_STUDY_COLUMN} or {CAMPAIGN_CODE_COLUMN} is not letters and digits only: row(s) {}",
            row_list(&malformed)
        ));
    }
    if !other_case_study.is_empty() {
        outcome.problems.push(format!(
            "The {CASE_STUDY_COLUMN} is not that of the row's station in the Stations sheet: row(s) {}",
            row_list(&other_case_study)
        ));
    }
    if !unidentified.is_empty() {
        outcome.problems.push(format!(
            "No Sample Tag and no Sample Code, so results could not be matched to the row: row(s) {}",
            row_list(&unidentified)
        ));
    }

    // Rules 1 and 2 (not for a row with no place); a row without a Sample Code joins nothing (rule 3)
    let mut parent: Vec<usize> = (0..candidates.len()).collect();
    let mut first_by_code: HashMap<(&str, &str), usize> = HashMap::new();
    let mut first_by_fields: HashMap<(&str, &[String]), usize> = HashMap::new();
    for (i, candidate) in candidates.iter().enumerate() {
        if candidate.source_code.is_empty() {
            continue;
        }
        let by_code = (candidate.campaign, candidate.source_code.as_str());
        match first_by_code.get(&by_code) {
            Some(&first) => join(&mut parent, i, first),
            None => {
                first_by_code.insert(by_code, i);
            }
        }
        if !candidate.placed {
            continue;
        }
        let by_fields = (candidate.campaign, candidate.parent_fields.as_slice());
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
    let mut largest: HashMap<String, u32> = HashMap::new();
    let mut codes: HashMap<usize, String> = HashMap::new();
    for members in groups {
        let in_group: Vec<&Candidate> = members.iter().filter_map(|&i| candidates.get(i)).collect();
        let station_matrix: BTreeSet<(&str, &str)> = in_group
            .iter()
            .map(|c| (c.station.id.as_str(), c.matrix_code))
            .collect();
        let (Some(first), 1) = (in_group.first(), station_matrix.len()) else {
            outcome.problems.push(format!(
                "These rows share a Sample Code, so they are one parent sample, but they have different stations or matrices: row(s) {}",
                rows_of(&members)
            ));
            continue;
        };
        let prefix = format!(
            "{CODE_START}_{}_{}_{}_{}",
            first.case_study, first.campaign, first.station.id, first.matrix_code
        );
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
            campaigns: CampaignSource::Stations,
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
            &stations,
            columns,
            1,
        )
        .unwrap();

        let expected = "More than 1 parent samples of ONE-BLUE_C01_ESP25_ST01_SW, so no number is left: row(s) 3";
        assert_eq!(outcome.problems, vec![expected.to_string()]);
        assert_eq!(rows, before);
    }
}
