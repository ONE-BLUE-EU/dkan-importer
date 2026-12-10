//! The new Sample code, `ONE-BLUE_<case study>_<campaign>_<station>_<matrix code>_<number>`, such
//! as `ONE-BLUE_C01_ESP25_ST01_SW_000001`. The number belongs to a parent sample and is shared by
//! its sub-samples; it is unique among the codes with the same prefix (everything before it).
//!
//! The codes already given are those of the Sample distribution the import replaces: DKAN is the
//! [`Registry`]. Each row published keeps its template's Sample Code in the field
//! [`SOURCE_SAMPLE_CODE_FIELD_NAME`], so that importing the template again finds each row's code:
//! the same template always gives the same codes.
//!
//! Which rows are one parent sample:
//! 1. rows with the same Sample Code as the template writes it are one parent;
//! 2. rows with different Sample Codes are one parent when they have the same campaign, station,
//!    matrix code, sub-matrix, Date of sampling start, Latitude, Longitude and Depth;
//! 3. a row without a Sample Code is a parent of its own.

use crate::excel_validator::ParsedExcelRow;
use crate::master_index::{Station, row_list};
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
/// The largest number a Sample code has room for (six digits)
pub const MAX_NUMBER: u32 = 999_999;
const CODE_START: &str = "ONE-BLUE";

/// A Sample code the importer gives: its prefix and a number from 1 to [`MAX_NUMBER`]
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SampleCode {
    prefix: String,
    number: u32,
}

impl SampleCode {
    fn new(prefix: String, number: u32) -> Option<SampleCode> {
        (1..=MAX_NUMBER)
            .contains(&number)
            .then_some(SampleCode { prefix, number })
    }

    /// `ONE-BLUE_<case study>_<campaign>_<station>_<matrix code>_<six digits>`, none blank; the
    /// station may hold `_`
    pub fn parse(code: &str) -> Option<SampleCode> {
        let (prefix, digits) = code.rsplit_once('_')?;
        let segments: Vec<&str> = prefix.split('_').collect();
        let well_formed = digits.len() == 6
            && digits.bytes().all(|b| b.is_ascii_digit())
            && segments.len() >= 5
            && segments.first() == Some(&CODE_START)
            && segments.iter().all(|s| !s.is_empty() && s.trim() == *s);
        if !well_formed {
            return None;
        }
        SampleCode::new(prefix.to_string(), digits.parse().ok()?)
    }

    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    pub fn number(&self) -> u32 {
        self.number
    }
}

impl std::fmt::Display for SampleCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}_{:06}", self.prefix, self.number)
    }
}

/// A row of a template as published: the data owners keep the pair of Sample Tag and Sample Code
/// unique within a template. Both as [`key_text`] gives them.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegistryKey {
    pub sample_tag: String,
    /// As the template writes it; empty when it has none
    pub source_sample_code: String,
}

/// What a published Sample distribution held; see [`Registry::add_published`]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Publication {
    /// Imported with the Master data index: its rows' codes are kept
    Numbered { rows: usize },
    /// Imported before the Master data index was used: it has no column
    /// [`SOURCE_SAMPLE_CODE_FIELD_NAME`], so no Sample code has been given to its rows yet
    NotNumbered,
}

/// The Sample code of each row already published
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Registry {
    codes: BTreeMap<RegistryKey, SampleCode>,
}

impl Registry {
    /// Add the codes of the published Sample distribution `file_name`, whose CSV file is `csv`,
    /// columns named as in the data dictionary. Refused, listing every problem, when it has the
    /// column [`SOURCE_SAMPLE_CODE_FIELD_NAME`] but not [`SAMPLE_TAG_FIELD_NAME`] or
    /// [`SAMPLE_CODE_FIELD_NAME`], a row has neither Sample Tag nor source Sample Code, a Sample
    /// code is not one the importer gives, or a row has another code here or in a file added
    /// before. Nothing is added when refused.
    pub fn add_published(&mut self, file_name: &str, csv: &[u8]) -> Result<Publication, String> {
        let refused = |problems: &[String]| {
            format!(
                "The published Sample distribution \"{file_name}\" cannot be used to keep its Sample codes:\n  {}",
                problems.join("\n  ")
            )
        };
        let mut reader = csv::ReaderBuilder::new().from_reader(csv);
        let header = reader
            .headers()
            .map_err(|e| refused(&[format!("it is not a CSV file: {e}")]))?
            .clone();
        let position = |name: &str| header.iter().position(|h| h == name);
        let Some(source) = position(SOURCE_SAMPLE_CODE_FIELD_NAME) else {
            return Ok(Publication::NotNumbered);
        };
        let (Some(tag), Some(code)) = (
            position(SAMPLE_TAG_FIELD_NAME),
            position(SAMPLE_CODE_FIELD_NAME),
        ) else {
            return Err(refused(&[format!(
                "it has the column {SOURCE_SAMPLE_CODE_FIELD_NAME} but not both {SAMPLE_TAG_FIELD_NAME} and {SAMPLE_CODE_FIELD_NAME}"
            )]));
        };
        let mut added: BTreeMap<RegistryKey, SampleCode> = BTreeMap::new();
        let mut problems = Vec::new();
        let mut rows = 0_usize;
        for (record, line) in reader.records().zip(2_usize..) {
            let record = match record {
                Ok(record) => record,
                Err(e) => {
                    problems.push(format!("line {line}: {e}"));
                    continue;
                }
            };
            rows = rows.saturating_add(1);
            let field = |i: usize| record.get(i).unwrap_or_default();
            let key = RegistryKey {
                sample_tag: key_text(field(tag)),
                source_sample_code: key_text(field(source)),
            };
            if key.sample_tag.is_empty() && key.source_sample_code.is_empty() {
                problems.push(format!(
                    "line {line}: no Sample Tag and no source Sample Code"
                ));
                continue;
            }
            let Some(sample_code) = SampleCode::parse(field(code)) else {
                problems.push(format!(
                    "line {line}: \"{}\" is not a Sample code the importer gives",
                    field(code)
                ));
                continue;
            };
            let first = added
                .get(&key)
                .or_else(|| self.codes.get(&key))
                .filter(|first| **first != sample_code);
            if let Some(first) = first {
                problems.push(format!(
                    "line {line}: Sample Tag \"{}\" with source Sample Code \"{}\" has the codes {first} and {sample_code}",
                    key.sample_tag, key.source_sample_code
                ));
                continue;
            }
            added.insert(key, sample_code);
        }
        if !problems.is_empty() {
            return Err(refused(&problems));
        }
        self.codes.extend(added);
        Ok(Publication::Numbered { rows })
    }

    /// The code published for `key`, if any
    pub fn code(&self, key: &RegistryKey) -> Option<&SampleCode> {
        self.codes.get(key)
    }

    /// How many different codes are published
    pub fn parents(&self) -> usize {
        self.codes.values().collect::<BTreeSet<_>>().len()
    }

    /// The largest number published for each prefix
    fn largest_numbers(&self) -> HashMap<String, u32> {
        let mut largest: HashMap<String, u32> = HashMap::new();
        for code in self.codes.values() {
            let entry = largest.entry(code.prefix().to_string()).or_default();
            *entry = (*entry).max(code.number());
        }
        largest
    }
}

/// A Sample Tag or Sample Code compared: trimmed, and a whole number written with decimals, as
/// Excel stores codes such as 24019001, without them
pub fn key_text(text: &str) -> String {
    let text = text.trim();
    match text.parse::<f64>() {
        Ok(f) if text.contains('.') && f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 => {
            format!("{f:.0}")
        }
        _ => text.to_string(),
    }
}

/// A cell compared or published, as [`key_text`]; empty when blank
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

/// What giving the rows their Sample code did; see [`assign_sample_codes`]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SampleCodes {
    /// Rows given a Sample code
    pub rows: usize,
    /// Their parent samples
    pub parents: usize,
    /// The parent samples keeping a code published before
    pub kept: usize,
    /// Codes published before that their rows no longer have, each line saying why
    pub changed: Vec<String>,
    /// Codes published before that no row of the sheet has now
    pub withdrawn: Vec<String>,
    /// What stops the run, each naming its rows
    pub problems: Vec<String>,
}

impl SampleCodes {
    /// For the run log
    pub fn line(&self) -> String {
        format!(
            "✅ Sample code given to {} row(s), in {} parent sample(s): {} kept from the published distribution, {} new",
            self.rows,
            self.parents,
            self.kept,
            self.parents.saturating_sub(self.kept)
        )
    }

    /// Lines under [`Self::line`] for codes published before that change or go
    pub fn notes(&self) -> Vec<String> {
        let mut notes: Vec<String> = self.changed.iter().map(|c| format!("  ⚠ {c}")).collect();
        if !self.withdrawn.is_empty() {
            notes.push(format!(
                "  ⚠ {} code(s) published before are no longer in the sheet and go with the old distribution; a later import may give their numbers to new samples: {}",
                self.withdrawn.len(),
                self.withdrawn.join(", ")
            ));
        }
        notes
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
    campaign: &'a str,
    matrix_code: &'a str,
    key: RegistryKey,
    /// What tells its parent sample apart from others of the same station and matrix
    parent_fields: Vec<String>,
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
/// Rows are grouped into parent samples by the rule in the module's documentation. A parent keeps
/// the code `registry` has for its rows when that code has the parent's prefix; otherwise it gets
/// the number after the largest published or given for its prefix. Codes published before that
/// change are listed in [`SampleCodes::changed`], decided in sheet order so that the same sheet
/// always gives the same codes:
/// - a parent whose station or matrix changed gets a new code;
/// - a parent whose rows had several codes keeps the smallest;
/// - a code whose rows are now several parents stays with the first of them.
///
/// Nothing is written when there are problems: rows sharing a Sample Code with different
/// stations or matrices, a row without Sample Tag or Sample Code, a station without a campaign,
/// no number left. Refused when the rows have no Sample Code or Sample Tag column.
pub fn assign_sample_codes(
    headers: &mut Vec<String>,
    rows: &mut [ParsedExcelRow],
    matrix_codes: &BTreeMap<usize, String>,
    stations: &BTreeMap<usize, Station>,
    columns: CodeColumns<'_>,
    registry: &Registry,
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
    let parent_fields: Vec<Option<String>> = PARENT_FIELDS
        .iter()
        .map(|field| column(headers, field).and_then(|i| headers.get(i).cloned()))
        .collect();

    let mut outcome = SampleCodes::default();
    let mut candidates: Vec<Candidate> = Vec::new();
    let mut without_campaign: Vec<usize> = Vec::new();
    let mut unidentified: Vec<usize> = Vec::new();
    for (row_number, row) in rows.iter() {
        let (Some(matrix_code), Some(station)) =
            (matrix_codes.get(row_number), stations.get(row_number))
        else {
            continue;
        };
        let Some(campaign) = station.campaign.as_deref() else {
            without_campaign.push(*row_number);
            continue;
        };
        let key = RegistryKey {
            sample_tag: cell_text(row.get(&tag_field)),
            source_sample_code: cell_text(row.get(&code_field)),
        };
        if key.sample_tag.is_empty() && key.source_sample_code.is_empty() {
            unidentified.push(*row_number);
            continue;
        }
        let mut fields = vec![
            station.id.clone(),
            matrix_code.clone(),
            cell_text(row.get(columns.sub_matrix)).to_lowercase(),
        ];
        fields.extend(parent_fields.iter().map(|field| {
            field
                .as_ref()
                .map(|f| cell_text(row.get(f)).to_lowercase())
                .unwrap_or_default()
        }));
        candidates.push(Candidate {
            row: *row_number,
            station,
            campaign,
            matrix_code,
            key,
            parent_fields: fields,
        });
    }
    if !without_campaign.is_empty() {
        outcome.problems.push(format!(
            "The station has no campaign in the Stations sheet: row(s) {}",
            row_list(&without_campaign)
        ));
    }
    if !unidentified.is_empty() {
        outcome.problems.push(format!(
            "No Sample Tag and no Sample Code, so the row cannot be found again in a later import: row(s) {}",
            row_list(&unidentified)
        ));
    }

    // Rules 1 and 2; a row without a Sample Code joins nothing (rule 3)
    let mut parent: Vec<usize> = (0..candidates.len()).collect();
    let mut first_by_code: HashMap<(&str, &str), usize> = HashMap::new();
    let mut first_by_fields: HashMap<(&str, &[String]), usize> = HashMap::new();
    for (i, candidate) in candidates.iter().enumerate() {
        if candidate.key.source_sample_code.is_empty() {
            continue;
        }
        let by_code = (
            candidate.campaign,
            candidate.key.source_sample_code.as_str(),
        );
        match first_by_code.get(&by_code) {
            Some(&first) => join(&mut parent, i, first),
            None => {
                first_by_code.insert(by_code, i);
            }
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
    // In sheet order, so that the same sheet always gives the same codes
    let mut groups: Vec<Vec<usize>> = groups.into_values().collect();
    groups.sort_by_key(|members| members.first().copied());

    let rows_of = |members: &[usize]| {
        let rows: Vec<usize> = members
            .iter()
            .filter_map(|&i| candidates.get(i).map(|c| c.row))
            .collect();
        row_list(&rows)
    };
    let mut largest = registry.largest_numbers();
    let mut given: BTreeSet<SampleCode> = BTreeSet::new();
    let mut seen: BTreeSet<&SampleCode> = BTreeSet::new();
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
            first.station.case_study, first.campaign, first.station.id, first.matrix_code
        );
        let published: BTreeSet<&SampleCode> = in_group
            .iter()
            .filter_map(|c| registry.code(&c.key))
            .collect();
        seen.extend(published.iter().copied());
        // The smallest code of the parent's prefix that no earlier parent kept
        let kept = published
            .iter()
            .find(|code| code.prefix() == prefix && !given.contains(**code))
            .map(|code| (*code).clone());
        let code = match kept {
            Some(code) => {
                outcome.kept = outcome.kept.saturating_add(1);
                code
            }
            None => {
                let largest = largest.entry(prefix.clone()).or_default();
                let next = largest
                    .checked_add(1)
                    .and_then(|n| SampleCode::new(prefix.clone(), n));
                let Some(code) = next else {
                    outcome.problems.push(format!(
                        "No number is left for a new parent sample of {prefix} (the largest is {MAX_NUMBER}): row(s) {}",
                        rows_of(&members)
                    ));
                    continue;
                };
                *largest = code.number();
                code
            }
        };
        for old in published.iter().filter(|old| ***old != code) {
            let why = if old.prefix() != prefix {
                "the parent's station or matrix changed"
            } else if given.contains(*old) {
                "its rows are now more than one parent sample, and an earlier one keeps it"
            } else {
                "its rows are now one parent sample with others, which keeps the smallest code"
            };
            outcome.changed.push(format!(
                "{old} → {code}: {why}: row(s) {}",
                rows_of(&members)
            ));
        }
        for candidate in &in_group {
            codes.insert(candidate.row, code.to_string());
        }
        outcome.parents = outcome.parents.saturating_add(1);
        given.insert(code);
    }
    if !outcome.problems.is_empty() {
        return Ok(outcome);
    }
    outcome.withdrawn = registry
        .codes
        .values()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|code| !seen.contains(code))
        .map(ToString::to_string)
        .collect();

    if !headers.iter().any(|h| h == columns.source_sample_code) {
        headers.insert(
            code_position.saturating_add(1),
            columns.source_sample_code.to_string(),
        );
    }
    for (row_number, row) in rows.iter_mut() {
        let source = cell_text(row.get(&code_field));
        row.insert(
            columns.source_sample_code.to_string(),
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
