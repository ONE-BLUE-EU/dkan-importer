//! Bioassay results: a sheet with one row per bioassay determinand (NOEC, EC20, EC50, ...) and
//! one column per group of samples, such as `OBA-ST02-S-ECOTOX-A, B, C, D`. Unpivoting it gives
//! one row per result and Sample Tag: a group's result is written once for each of its tags.
//!
//! Only the parts that need no sheet are here: reading a column header as a group of tags, and a
//! cell as a result. The sheet is read by `ExcelValidator`, with
//! `ExcelValidatorBuilder::unpivot_bioassay`.

/// The sheet of the same workbook that lists the samples, whose tags the sample columns must name
pub const SAMPLE_SHEET: &str = "Sample";
/// The column of [`SAMPLE_SHEET`] holding each sample's tag
pub const SAMPLE_TAG_COLUMN: &str = "Sample Tag";
/// The column of [`SAMPLE_SHEET`] holding the code each sample was given by its lab
pub const SAMPLE_CODE_COLUMN: &str = "Sample Code";
/// The data dictionary field, by name, that receives each result
pub const RESULT_VALUE_FIELD_NAME: &str = "result_value";

/// What a cell holds when the bioassay gave no result for its samples. Matched ignoring case and
/// surrounding spaces.
pub const NO_RESULT: [&str; 2] = ["NA", "-"];

/// What comes before the number of a result outside the tested range, such as `≥242.4`
const QUALIFIERS: [char; 4] = ['≥', '≤', '>', '<'];

/// Unpivot a bioassay results sheet.
///
/// A column whose header is a data dictionary field is kept, copied to every row. A column whose
/// header is a group of tags ([`TagGroup`]) naming tags of the workbook's [`SAMPLE_SHEET`] is a
/// sample column: each of its results gives one row per tag, the tag going to `headers_column`
/// and the result to `values_column`, and the tag's [`SAMPLE_CODE_COLUMN`] to
/// `source_code_column`, when given. Any other column is ignored while it is empty, and refused
/// once it holds data, as it can be neither.
#[derive(Clone, Debug, PartialEq)]
pub struct BioassayUnpivot {
    /// The field that receives each Sample Tag
    pub headers_column: String,
    /// The field that receives each result, as text: see [`BioassayResult`]
    pub values_column: String,
    /// The field that receives the [`SAMPLE_CODE_COLUMN`] of each tag; `None` to leave the
    /// codes out
    pub source_code_column: Option<String>,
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
