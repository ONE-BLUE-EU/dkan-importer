//! Bioassay results: a sheet with one row per bioassay determinand (NOEC, EC20, EC50, ...) and
//! one column per group of samples, such as `OBA-ST02-S-ECOTOX-A, B, C, D`. Each row is one
//! analysis, given an id such as `MICROTOX_001` ([`next_analysis_id`]). Each result gives one row:
//! the group's sample code, its tags, the result and the row's analysis id.
//!
//! Only the parts that need no sheet are here: reading a column header as a group of tags, a cell
//! as a result, and the analysis ids. The sheet is read by `ExcelValidator`, with
//! `ExcelValidatorBuilder::unpivot_bioassay`.

use crate::sample_code::SampleCodeMap;
use std::collections::BTreeMap;

/// The data dictionary field, by name, that receives each result
pub const RESULT_VALUE_FIELD_NAME: &str = "result_value";
/// The data dictionary field, by name, that receives the Sample Tags of each result's group
pub const CONTRIBUTING_SAMPLES_FIELD_NAME: &str = "contributing_samples";
/// The data dictionary field, by name, of each row's analysis id, in the Bioassays and the
/// Analyses data dictionaries
pub const ANALYSIS_ID_FIELD_NAME: &str = "analysis_id";
/// The data dictionary field, by name, of the column naming each row's bioassay
pub const BIOASSAY_NAME_FIELD_NAME: &str = "bioassay_name";
/// The data dictionary field, by name, of the column naming each row's determinand
pub const MAIN_DETERMINAND_FIELD_NAME: &str = "main_determinand";
/// The Analyses data dictionary's field, by name, of each analysis's type
pub const ANALYSIS_TYPE_FIELD_NAME: &str = "analysis_type";
/// The Analyses data dictionary's field, by name, of each analysis's label
pub const ANALYSIS_LABEL_FIELD_NAME: &str = "analysis_label";
/// The type of every analysis of a bioassay results sheet
pub const BIOASSAY_ANALYSIS_TYPE: &str = "Bioassay";

/// What a cell holds when the bioassay gave no result for its samples. Matched ignoring case and
/// surrounding spaces.
pub const NO_RESULT: [&str; 2] = ["NA", "-"];

/// What comes before the number of a result outside the tested range, such as `≥242.4`
const QUALIFIERS: [char; 4] = ['≥', '≤', '>', '<'];

/// Unpivot a bioassay results sheet.
///
/// A column whose header is a data dictionary field is kept, copied to every row. A column whose
/// header is a group of tags ([`TagGroup`]) whose tags are all of one sample of `codes` is a
/// sample column: each of its results gives one row, with the sample's code in
/// `sample_code_column`, the group's tags in `contributing_column`, the result in `values_column`
/// and the row's analysis id in `analysis_column`. Any other column is ignored while it is empty,
/// and refused once it holds data, as it can be neither.
///
/// Every row of the sheet is one analysis, numbered by its `name_column` after `after`; see
/// [`next_analysis_id`].
#[derive(Clone, Debug, PartialEq)]
pub struct BioassayUnpivot {
    /// The sample code of each Sample Tag, as the Samples import gave them
    pub codes: SampleCodeMap,
    /// The largest analysis number of each prefix already given, by other sheets
    pub after: AnalysisNumbers,
    /// The field that receives each result, as text: see [`BioassayResult`]
    pub values_column: String,
    /// The field that receives the sample code of each result's group
    pub sample_code_column: String,
    /// The field that receives the tags of each result's group, joined with ", "
    pub contributing_column: String,
    /// The field that receives each row's analysis id
    pub analysis_column: String,
    /// The sheet column naming each row's bioassay, which its analysis id is made from
    pub name_column: String,
    /// The sheet column naming each row's determinand, which its analysis's label ends with
    pub determinand_column: Option<String>,
}

/// The largest analysis number given for each prefix, such as `MICROTOX` → 3
pub type AnalysisNumbers = BTreeMap<String, u32>;

/// The prefix of the analysis ids of the bioassay `name`, ignoring case and surrounding spaces:
/// `MICROTOX` for a Microtox assay, `CYTOTOX` for a cytotoxicity assay, `ECOTOX` for any other
pub fn analysis_prefix(name: &str) -> &'static str {
    let name = name.trim();
    if name.eq_ignore_ascii_case("Microtox assay") {
        "MICROTOX"
    } else if name.eq_ignore_ascii_case("Cytotoxicity assay") {
        "CYTOTOX"
    } else {
        "ECOTOX"
    }
}

/// The next analysis id of the bioassay `name`, such as `MICROTOX_004` after 3, counted in
/// `numbers`; `None` when its prefix has no number left
pub fn next_analysis_id(numbers: &mut AnalysisNumbers, name: &str) -> Option<String> {
    let prefix = analysis_prefix(name);
    let number = numbers.get(prefix).copied().unwrap_or(0).checked_add(1)?;
    numbers.insert(prefix.to_string(), number);
    Some(format!("{prefix}_{number:03}"))
}

/// One analysis of a bioassay results sheet: one of its rows
#[derive(Clone, Debug, PartialEq)]
pub struct Analysis {
    pub id: String,
    /// The bioassay's name and determinand, as `Microtox assay – EC50`
    pub label: String,
    /// The sheet row
    pub row: usize,
}

/// The Sample Tags a sample column's header names: one tag, or a tag followed by the last part
/// of the others, as in `OBA-ST02-S-ECOTOX-A, B, C, D` for `OBA-ST02-S-ECOTOX-A`,
/// `OBA-ST02-S-ECOTOX-B`, `OBA-ST02-S-ECOTOX-C` and `OBA-ST02-S-ECOTOX-D`. Never empty, never a
/// tag twice.
#[derive(Clone, Debug, PartialEq)]
pub struct TagGroup {
    tags: Vec<String>,
}

impl TagGroup {
    /// The tags `header` names; refused, saying why, when it cannot name tags
    pub fn parse(header: &str) -> Result<Self, String> {
        let mut parts = header.split(',').map(str::trim);
        let first = parts.next().unwrap_or_default();
        if first.is_empty() {
            return Err(format!("\"{header}\" does not start with a Sample Tag"));
        }
        let rest: Vec<&str> = parts.collect();
        if rest.is_empty() {
            return Ok(TagGroup {
                tags: vec![first.to_string()],
            });
        }
        let Some((prefix, last)) = first.rsplit_once('-') else {
            return Err(format!(
                "\"{header}\" lists several tags, but its first tag \"{first}\" has no \"-\" before the part the others replace"
            ));
        };
        if last.is_empty() {
            return Err(format!("\"{header}\" has a first tag ending with \"-\""));
        }
        let mut tags = vec![first.to_string()];
        for part in rest {
            if part.is_empty() || part.contains('-') || part.contains(char::is_whitespace) {
                return Err(format!(
                    "\"{header}\" lists \"{part}\", which is not the last part of a tag (as \"{last}\" is of \"{first}\")"
                ));
            }
            let tag = format!("{prefix}-{part}");
            if tags.contains(&tag) {
                return Err(format!("\"{header}\" names the tag \"{tag}\" twice"));
            }
            tags.push(tag);
        }
        Ok(TagGroup { tags })
    }

    /// The tags, in the order the header names them
    pub fn tags(&self) -> &[String] {
        &self.tags
    }
}

/// A sample cell of a bioassay results sheet, read from its text
#[derive(Clone, Debug, PartialEq)]
pub enum BioassayResult {
    /// A number, as written, or a number after a qualifier, as in `≥242.4` (spaces removed)
    Value(String),
    /// [`NO_RESULT`]: the samples have no result, so the cell gives no row
    NoResult,
}

impl BioassayResult {
    /// The result `text` holds; refused, saying what is allowed, when it is none
    pub fn parse(text: &str) -> Result<Self, String> {
        let text = text.trim();
        if NO_RESULT.iter().any(|no| text.eq_ignore_ascii_case(no)) {
            return Ok(BioassayResult::NoResult);
        }
        let (qualifier, number) = match text.strip_prefix(QUALIFIERS) {
            Some(number) => (text.chars().next(), number.trim()),
            None => (None, text),
        };
        if !number.parse::<f64>().is_ok_and(f64::is_finite) {
            return Err(format!(
                "\"{text}\" is not a result: write a number, a number after one of {}, or {} for no result",
                QUALIFIERS
                    .iter()
                    .map(char::to_string)
                    .collect::<Vec<_>>()
                    .join(" "),
                NO_RESULT.join(" or ")
            ));
        }
        Ok(BioassayResult::Value(match qualifier {
            Some(qualifier) => format!("{qualifier}{number}"),
            None => number.to_string(),
        }))
    }
}
