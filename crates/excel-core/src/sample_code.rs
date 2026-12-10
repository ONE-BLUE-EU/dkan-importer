//! The new Sample code, `ONE-BLUE_<case study>_<campaign>_<station>_<matrix code>_<number>`, such
//! as `ONE-BLUE_C01_ESP25_ST01_SW_000001`. The number belongs to a parent sample and is shared by
//! its sub-samples. The [`Registry`] keeps the numbers given, so that a parent keeps its number
//! from one import to the next and no number is given twice.
//!
//! Which rows are one parent sample, the rule agreed with the data owners:
//! 1. rows with the same Sample Code as the template writes it are one parent;
//! 2. rows with different Sample Codes are one parent when they have the same campaign, station,
//!    matrix code, sub-matrix, Date of sampling start, Latitude, Longitude and Depth;
//! 3. a row without a Sample Code is a parent of its own.

use crate::excel_validator::ParsedExcelRow;
use crate::master_index::Station;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The column with the Sample Code, as the template writes it; replaced by the new code
pub const SAMPLE_CODE_FIELD: &str = "Sample Code";
/// The column with the Sample Tag, kept as written
pub const SAMPLE_TAG_FIELD: &str = "Sample Tag";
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
const REGISTRY_HEADER: [&str; 4] = ["campaign", "sample_tag", "sample_code", "number"];

/// A row of a template, as the registry knows it: the data owners keep the pair of Sample Tag
/// and Sample Code unique within a campaign
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegistryKey {
    pub campaign: String,
    pub sample_tag: String,
    /// As the template writes it; empty when it has none
    pub sample_code: String,
}

/// The number of each row's parent sample, from every import so far. Kept as a CSV file with the
/// header `campaign,sample_tag,sample_code,number`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Registry {
    numbers: BTreeMap<RegistryKey, u32>,
}

impl Registry {
    /// Read the registry from its CSV file. Refused, listing every problem, when the header is
    /// not `campaign,sample_tag,sample_code,number`, a row lacks a field, a number is not one
    /// from 1 to [`MAX_NUMBER`], or a row is given twice with different numbers.
    pub fn parse(csv: &[u8]) -> Result<Registry, String> {
        let mut reader = csv::ReaderBuilder::new().from_reader(csv);
        let header = reader
            .headers()
            .map_err(|e| format!("The sample registry is not a CSV file: {e}"))?
            .clone();
        if header.iter().collect::<Vec<_>>() != REGISTRY_HEADER {
            return Err(format!(
                "The sample registry's header is \"{}\", not \"{}\".",
                header.iter().collect::<Vec<_>>().join(","),
                REGISTRY_HEADER.join(",")
            ));
        }
        let mut numbers = BTreeMap::new();
        let mut problems = Vec::new();
        for (record, line) in reader.records().zip(2_usize..) {
            let record = match record {
                Ok(record) => record,
                Err(e) => {
                    problems.push(format!("line {line}: {e}"));
                    continue;
                }
            };
            let field = |i: usize| record.get(i).unwrap_or_default().to_string();
            let (campaign, sample_tag, sample_code) = (field(0), field(1), field(2));
            let number = field(3);
            let Some(number) = number
                .parse::<u32>()
                .ok()
                .filter(|n| (1..=MAX_NUMBER).contains(n))
            else {
                problems.push(format!(
                    "line {line}: the number \"{number}\" is not one from 1 to {MAX_NUMBER}"
                ));
                continue;
            };
            if campaign.is_empty() || (sample_tag.is_empty() && sample_code.is_empty()) {
                problems.push(format!(
                    "line {line}: a row needs its campaign and a Sample Tag or Sample Code"
                ));
                continue;
            }
            let key = RegistryKey {
                campaign,
                sample_tag,
                sample_code,
            };
            if let Some(first) = numbers.insert(key.clone(), number)
                && first != number
            {
                problems.push(format!(
                    "line {line}: {} is registered with the numbers {first} and {number}",
                    describe(&key)
                ));
            }
        }
        if !problems.is_empty() {
            return Err(format!(
                "The sample registry cannot be used:\n  {}",
                problems.join("\n  ")
            ));
        }
        Ok(Registry { numbers })
    }

    /// The CSV file of the registry, by number, then campaign, Sample Tag and Sample Code
    pub fn to_csv(&self) -> Result<Vec<u8>, String> {
        let mut rows: Vec<(&u32, &RegistryKey)> =
            self.numbers.iter().map(|(key, n)| (n, key)).collect();
        rows.sort();
        let mut writer = csv::Writer::from_writer(Vec::new());
        let written = writer.write_record(REGISTRY_HEADER).and_then(|()| {
            rows.iter().try_for_each(|(number, key)| {
                writer.write_record([
                    key.campaign.as_str(),
                    key.sample_tag.as_str(),
                    key.sample_code.as_str(),
                    number.to_string().as_str(),
                ])
            })
        });
        written.map_err(|e| format!("Cannot write the sample registry: {e}"))?;
        writer
            .into_inner()
            .map_err(|e| format!("Cannot write the sample registry: {}", e.error()))
    }

    /// The number registered for `key`, if any
    pub fn number(&self, key: &RegistryKey) -> Option<u32> {
        self.numbers.get(key).copied()
    }

    /// How many parent samples have a number
    pub fn parents(&self) -> usize {
        self.numbers.values().collect::<BTreeSet<_>>().len()
    }

    /// The number after the largest given, project-wide; `None` when there is no room left
    fn next_number(&self) -> Option<u32> {
        let largest = self.numbers.values().max().copied().unwrap_or(0);
        largest.checked_add(1).filter(|n| *n <= MAX_NUMBER)
    }
}

/// A registry row in a message
fn describe(key: &RegistryKey) -> String {
    format!(
        "campaign {}, Sample Tag \"{}\", Sample Code \"{}\"",
        key.campaign, key.sample_tag, key.sample_code
    )
}

/// What giving the rows their Sample code did; see [`assign_sample_codes`]
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SampleCodes {
    /// Rows given a Sample code
    pub rows: usize,
    /// Their parent samples
    pub parents: usize,
    /// The parent samples given a new number
    pub new_parents: usize,
    /// What stops the run, each naming its rows
    pub problems: Vec<String>,
}

impl SampleCodes {
    /// For the run log
    pub fn line(&self) -> String {
        format!(
            "✅ Sample code given to {} row(s), in {} parent sample(s), {} of them new in the registry",
            self.rows, self.parents, self.new_parents
        )
    }

    /// What stops the run, if anything
    pub fn problem(&self) -> Option<String> {
        (!self.problems.is_empty()).then(|| {
            format!(
                "Some rows cannot be given a Sample code. Correct the rows, the Master data index or the sample registry and try again:\n  {}",
                self.problems.join("\n  ")
            )
        })
    }
}

/// The position of the column `field` in `headers`, whatever its required marker ("*")
fn column(headers: &[String], field: &str) -> Option<usize> {
    headers
        .iter()
        .position(|h| h.trim_end_matches('*').trim_end() == field)
}

/// A cell compared or registered: trimmed text, a whole number without decimals, as Sample Codes
/// such as 24019001 are stored as numbers; empty when blank
fn cell_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Number(n)) => match n.as_f64() {
            Some(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.0}"),
            _ => n.to_string(),
        },
        Some(other) => other.to_string(),
    }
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
/// number) its new Sample code, replacing the template's in [`SAMPLE_CODE_FIELD`]. Rows are
/// grouped into parent samples by the rule in the module's documentation; a parent keeps the
/// number `registry` has for any of its rows, or gets the next one, and `registry` records every
/// row. Nothing is replaced and nothing registered when there are problems: a parent whose rows
/// have different stations or matrices, or numbers; a number two parents would share; a row
/// without Sample Tag or Sample Code; a station without a campaign; no number left. Refused
/// when the rows have no Sample Code or Sample Tag column.
pub fn assign_sample_codes(
    headers: &[String],
    rows: &mut [ParsedExcelRow],
    matrix_codes: &BTreeMap<usize, String>,
    stations: &BTreeMap<usize, Station>,
    sub_matrix_field: &str,
    registry: &mut Registry,
) -> Result<SampleCodes, String> {
    let find = |field: &str| {
        column(headers, field)
            .and_then(|i| headers.get(i).cloned())
            .ok_or_else(|| {
                format!("The sheet has no \"{field}\" column, needed to give the rows their new Sample code.")
            })
    };
    let code_field = find(SAMPLE_CODE_FIELD)?;
    let tag_field = find(SAMPLE_TAG_FIELD)?;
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
            campaign: campaign.to_string(),
            sample_tag: cell_text(row.get(&tag_field)),
            sample_code: cell_text(row.get(&code_field)),
        };
        if key.sample_tag.is_empty() && key.sample_code.is_empty() {
            unidentified.push(*row_number);
            continue;
        }
        let mut fields = vec![
            station.id.clone(),
            matrix_code.clone(),
            cell_text(row.get(sub_matrix_field)).to_lowercase(),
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
            crate::master_index::row_list(&without_campaign)
        ));
    }
    if !unidentified.is_empty() {
        outcome.problems.push(format!(
            "No Sample Tag and no Sample Code, so the row cannot be registered: row(s) {}",
            crate::master_index::row_list(&unidentified)
        ));
    }

    // Rules 1 and 2; a row without a Sample Code joins nothing (rule 3)
    let mut parent: Vec<usize> = (0..candidates.len()).collect();
    let mut first_by_code: HashMap<(&str, &str), usize> = HashMap::new();
    let mut first_by_fields: HashMap<(&str, &[String]), usize> = HashMap::new();
    for (i, candidate) in candidates.iter().enumerate() {
        if candidate.key.sample_code.is_empty() {
            continue;
        }
        let by_code = (candidate.campaign, candidate.key.sample_code.as_str());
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
    // In sheet order, so that new numbers follow the sheet
    let mut groups: Vec<Vec<usize>> = groups.into_values().collect();
    groups.sort_by_key(|members| members.first().copied());

    let rows_of = |members: &[usize]| {
        let rows: Vec<usize> = members
            .iter()
            .filter_map(|&i| candidates.get(i).map(|c| c.row))
            .collect();
        crate::master_index::row_list(&rows)
    };
    let mut numbered: Vec<(Vec<usize>, u32, bool)> = Vec::new();
    let mut groups_by_number: BTreeMap<u32, usize> = BTreeMap::new();
    let mut next = registry.next_number();
    for members in groups {
        let in_group: Vec<&Candidate> = members.iter().filter_map(|&i| candidates.get(i)).collect();
        let station_matrix: BTreeSet<(&str, &str)> = in_group
            .iter()
            .map(|c| (c.station.id.as_str(), c.matrix_code))
            .collect();
        if station_matrix.len() > 1 {
            outcome.problems.push(format!(
                "These rows share a Sample Code, so they are one parent sample, but they have different stations or matrices: row(s) {}",
                rows_of(&members)
            ));
            continue;
        }
        let known: BTreeSet<u32> = in_group
            .iter()
            .filter_map(|c| registry.number(&c.key))
            .collect();
        let (number, new) = match known.iter().collect::<Vec<_>>().as_slice() {
            [] => match next {
                Some(n) => {
                    next = n.checked_add(1).filter(|n| *n <= MAX_NUMBER);
                    (n, true)
                }
                None => {
                    outcome.problems.push(format!(
                        "No number is left for a new parent sample (the largest is {MAX_NUMBER}): row(s) {}",
                        rows_of(&members)
                    ));
                    continue;
                }
            },
            [n] => (**n, false),
            several => {
                outcome.problems.push(format!(
                    "These rows are one parent sample, but the registry has them under the numbers {}: row(s) {}",
                    several.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", "),
                    rows_of(&members)
                ));
                continue;
            }
        };
        let count = groups_by_number.entry(number).or_default();
        *count = count.saturating_add(1);
        numbered.push((members, number, new));
    }
    for (number, _) in groups_by_number.iter().filter(|(_, count)| **count > 1) {
        let rows: Vec<usize> = numbered
            .iter()
            .filter(|(_, n, _)| n == number)
            .flat_map(|(members, _, _)| {
                members
                    .iter()
                    .filter_map(|&i| candidates.get(i).map(|c| c.row))
            })
            .collect();
        outcome.problems.push(format!(
            "The registry gives the number {number} to rows that are now more than one parent sample: row(s) {}",
            crate::master_index::row_list(&rows)
        ));
    }
    if !outcome.problems.is_empty() {
        return Ok(outcome);
    }

    let mut codes: HashMap<usize, String> = HashMap::new();
    for (members, number, new) in &numbered {
        for &i in members {
            let Some(candidate) = candidates.get(i) else {
                continue;
            };
            let code = format!(
                "ONE-BLUE_{}_{}_{}_{}_{number:06}",
                candidate.station.case_study,
                candidate.campaign,
                candidate.station.id,
                candidate.matrix_code
            );
            codes.insert(candidate.row, code);
            registry.numbers.insert(candidate.key.clone(), *number);
        }
        outcome.parents = outcome.parents.saturating_add(1);
        if *new {
            outcome.new_parents = outcome.new_parents.saturating_add(1);
        }
    }
    for (row_number, row) in rows.iter_mut() {
        if let Some(code) = codes.remove(row_number) {
            row.insert(code_field.clone(), Value::String(code));
            outcome.rows = outcome.rows.saturating_add(1);
        }
    }
    Ok(outcome)
}
