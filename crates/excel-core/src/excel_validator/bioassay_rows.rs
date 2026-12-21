//! Reading a bioassay results sheet as one row per result, each with its group's sample code and
//! tags and its row's analysis id; see [`BioassayUnpivot`]

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{Context, Result};
use calamine::{Data, Range, Reader, Xlsx};
use serde_json::{Map, Value};

use super::{
    CellValue, Change, ChangeKind, ExcelValidator, ParsedExcelRow, ProcessedSheet, SheetCell,
    SkipReason, column_name, column_span, is_blank, sheet_column, sheet_row,
};
use crate::bioassay::{
    Analysis, AnalysisNumbers, BioassayResult, BioassayUnpivot, NO_RESULT, TagGroup,
    next_analysis_id,
};
use crate::master_index::row_list;
use crate::sample_code::SampleCodeMap;
use crate::utils::normalize_string;

/// What a column of the results sheet is
enum Column {
    /// A data dictionary field, copied to every row
    Kept,
    /// Results of the samples with these tags, all of the sample with this code
    Tags { tags: Vec<String>, code: String },
    /// Neither: ignored while empty, refused once it holds data, saying why
    Neither(String),
}

/// The sheet's range, from `workbook`
fn sheet_range(workbook: &[u8], sheet_name: &str) -> Result<Range<Data>> {
    let mut workbook = Xlsx::new(std::io::Cursor::new(workbook))
        .context("The Excel file is not a valid .xlsx workbook")?;
    workbook
        .worksheet_range(sheet_name)
        .with_context(|| format!("The sheet \"{sheet_name}\" does not exist in the Excel file"))
}

/// The cells of a sheet row, Excel error values read as blank: they are failed calculations, not
/// data
fn without_errors(row: &[Data]) -> Vec<Data> {
    row.iter()
        .map(|cell| match cell {
            Data::Error(_) => Data::Empty,
            cell => cell.clone(),
        })
        .collect()
}

/// The largest analysis numbers once the rows of the bioassay results sheet `sheet_name` of
/// `workbook` are numbered after `after`, as [`ExcelValidatorBuilder::unpivot_bioassay`] numbers
/// them: every row that is not blank is one analysis, numbered by its `name_column`. Refused when
/// the sheet has no such column, or a row has no name.
///
/// [`ExcelValidatorBuilder::unpivot_bioassay`]: super::ExcelValidatorBuilder::unpivot_bioassay
pub fn bioassay_analysis_numbers(
    workbook: &[u8],
    sheet_name: &str,
    name_column: &str,
    after: &AnalysisNumbers,
) -> Result<AnalysisNumbers> {
    let range = sheet_range(workbook, sheet_name)?;
    let (first_row, _) = range.start().unwrap_or((0, 0));
    let mut rows = range.rows();
    let name_column = normalize_string(name_column);
    let Some(name_at) = rows
        .next()
        .unwrap_or_default()
        .iter()
        .position(|cell| normalize_string(&cell.to_string()) == name_column)
    else {
        return Err(anyhow::anyhow!(
            "The sheet \"{sheet_name}\" has no \"{name_column}\" column, which names each row's analysis."
        ));
    };
    let mut numbers = after.clone();
    let mut unnamed = Vec::new();
    for (row_index, row) in rows.enumerate() {
        let row = without_errors(row);
        if row.iter().all(is_blank) {
            continue;
        }
        let name = row.get(name_at).map(Data::to_string).unwrap_or_default();
        if name.trim().is_empty() {
            unnamed.push(sheet_row(first_row, row_index.saturating_add(1)));
            continue;
        }
        if next_analysis_id(&mut numbers, &name).is_none() {
            return Err(anyhow::anyhow!(
                "The sheet \"{sheet_name}\" has more analyses of \"{}\" than numbers left.",
                name.trim()
            ));
        }
    }
    if !unnamed.is_empty() {
        return Err(anyhow::anyhow!(
            "The sheet \"{sheet_name}\" has rows without a {name_column}, which their analysis id is made from: row(s) {}",
            row_list(&unnamed)
        ));
    }
    Ok(numbers)
}

impl ExcelValidator {
    pub(super) fn process_bioassay_rows(
        &self,
        workbook: &[u8],
        bioassay: &BioassayUnpivot,
    ) -> Result<ProcessedSheet> {
        let range = sheet_range(workbook, &self.sheet_name)?;
        let values_column = normalize_string(&bioassay.values_column);
        let code_column = normalize_string(&bioassay.sample_code_column);
        let contributing_column = normalize_string(&bioassay.contributing_column);
        let analysis_column = normalize_string(&bioassay.analysis_column);
        let name_column = normalize_string(&bioassay.name_column);
        let determinand_column = bioassay.determinand_column.as_deref().map(normalize_string);

        let (first_row, first_col) = range.start().unwrap_or((0, 0));
        let mut rows = range.rows();
        let columns: Vec<Option<String>> = rows
            .next()
            .unwrap_or_default()
            .iter()
            .map(|cell| Some(normalize_string(&cell.to_string())).filter(|h| !h.is_empty()))
            .collect();
        let headers: Vec<String> = columns.iter().flatten().cloned().collect();
        Self::check_header_duplicates(&headers)?;
        let describe = |i: usize, header: &str| {
            format!(
                "column {} \"{}\"",
                column_name(sheet_column(first_col, i)),
                header
            )
        };

        // The targets: distinct dictionary fields the sheet does not have
        let targets = [
            ("values column", values_column.as_str()),
            ("sample code field", code_column.as_str()),
            ("contributing samples field", contributing_column.as_str()),
            ("analysis id field", analysis_column.as_str()),
        ];
        let distinct: BTreeSet<&str> = targets.iter().map(|(_, field)| *field).collect();
        if distinct.len() != targets.len() {
            return Err(anyhow::anyhow!(
                "The fields the bioassay results go into must be different: {}.",
                targets
                    .iter()
                    .map(|(role, field)| format!("{role} \"{field}\""))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let mut candidates: Vec<&str> = self
            .field_schemas
            .keys()
            .map(String::as_str)
            .filter(|field| !headers.iter().any(|header| header == field))
            .collect();
        candidates.sort_unstable();
        for (role, field) in targets {
            if !candidates.contains(&field) {
                return Err(anyhow::anyhow!(
                    "The {role} \"{field}\" must be a data dictionary field that is not a column in the sheet \"{}\". Candidates: {}",
                    self.sheet_name,
                    candidates.join(", ")
                ));
            }
        }
        if !self
            .field_schemas
            .get(&values_column)
            .is_some_and(|schema| self.schema_expects_string(&schema.field_type))
        {
            return Err(anyhow::anyhow!(
                "The values column \"{values_column}\" must take text, as a result may follow a qualifier such as ≥."
            ));
        }
        let Some(name_at) = columns
            .iter()
            .position(|column| column.as_deref() == Some(name_column.as_str()))
        else {
            return Err(anyhow::anyhow!(
                "The sheet \"{}\" has no \"{name_column}\" column, which names each row's analysis.",
                self.sheet_name
            ));
        };
        let determinand_at = determinand_column.as_deref().and_then(|determinand| {
            columns
                .iter()
                .position(|column| column.as_deref() == Some(determinand))
        });

        let layout: Vec<Option<Column>> = columns
            .iter()
            .map(|column| {
                column
                    .as_ref()
                    .map(|header| self.column_of(header, &bioassay.codes))
            })
            .collect();
        let mut seen: HashMap<&str, usize> = HashMap::new();
        for (i, column) in layout.iter().enumerate() {
            let Some(Column::Tags { tags, .. }) = column else {
                continue;
            };
            for tag in tags {
                if let Some(first) = seen.insert(tag, i) {
                    let header = |i: usize| {
                        let name = columns.get(i).cloned().flatten().unwrap_or_default();
                        describe(i, &name)
                    };
                    return Err(anyhow::anyhow!(
                        "The Sample Tag {tag} is in two columns of the sheet \"{}\": {} and {}.",
                        self.sheet_name,
                        header(first),
                        header(i)
                    ));
                }
            }
        }

        let mut parsed_rows: Vec<ParsedExcelRow> = Vec::new();
        let mut analyses: Vec<Analysis> = Vec::new();
        let mut numbers = bioassay.after.clone();
        let mut unnamed: Vec<usize> = Vec::new();
        let mut unnumbered: Vec<usize> = Vec::new();
        let mut changes: Vec<Change> = Vec::new();
        let mut blank_cells: usize = 0;
        let mut no_result_cells: usize = 0;
        let mut not_results: Vec<String> = Vec::new();
        // The columns with data that are neither a field nor tags
        let mut neither_with_data: BTreeSet<usize> = BTreeSet::new();
        let mut unnamed_with_data: BTreeMap<usize, String> = BTreeMap::new();

        for (row_index, row) in rows.enumerate() {
            let row_number = sheet_row(first_row, row_index.saturating_add(1));
            let sheet_cell = |i: usize| SheetCell {
                row: row_number,
                column: column_name(sheet_column(first_col, i)),
                header: columns.get(i).cloned().flatten(),
            };
            for (i, cell) in row.iter().enumerate() {
                if matches!(cell, Data::Error(_)) {
                    changes.push(Change {
                        cell: sheet_cell(i),
                        value: CellValue::from(cell),
                        kind: ChangeKind::Emptied,
                    });
                }
            }
            let row = without_errors(row);
            if row.iter().all(is_blank) {
                continue;
            }

            // Every row is one analysis
            let text = |at: Option<usize>| {
                at.and_then(|i| row.get(i))
                    .map(|cell| cell.to_string().trim().to_string())
                    .filter(|text| !text.is_empty())
            };
            let analysis_id = match text(Some(name_at)) {
                None => {
                    unnamed.push(row_number);
                    None
                }
                Some(name) => match next_analysis_id(&mut numbers, &name) {
                    None => {
                        unnumbered.push(row_number);
                        None
                    }
                    Some(id) => {
                        let label = match text(determinand_at) {
                            Some(determinand) => format!("{name} – {determinand}"),
                            None => name,
                        };
                        analyses.push(Analysis {
                            id: id.clone(),
                            label,
                            row: row_number,
                        });
                        Some(id)
                    }
                },
            };

            let mut kept = Map::new();
            for (i, (cell, column)) in row.iter().zip(&layout).enumerate() {
                match (column, columns.get(i).cloned().flatten()) {
                    (Some(Column::Kept), Some(header)) => {
                        let value = self.convert_cell_to_json_with_schema_awareness(cell, &header);
                        kept.insert(header, value);
                    }
                    (Some(Column::Neither(_)), _) if !is_blank(cell) => {
                        neither_with_data.insert(i);
                    }
                    (None, _) if !is_blank(cell) => {
                        unnamed_with_data.entry(i).or_insert_with(|| {
                            format!(
                                "column {}, first value at row {}: Cell value: {}",
                                column_name(sheet_column(first_col, i)),
                                row_number,
                                CellValue::from(cell)
                            )
                        });
                    }
                    _ => {}
                }
            }
            if let Some(id) = &analysis_id {
                kept.insert(analysis_column.clone(), Value::String(id.clone()));
            }

            for (i, (cell, column)) in row.iter().zip(&layout).enumerate() {
                let Some(Column::Tags { tags, code }) = column else {
                    continue;
                };
                if is_blank(cell) {
                    blank_cells = blank_cells.saturating_add(1);
                    continue;
                }
                let text =
                    match self.convert_cell_to_json_with_schema_awareness(cell, &values_column) {
                        Value::String(text) => text,
                        value => value.to_string(),
                    };
                let value = match BioassayResult::parse(&text) {
                    Ok(BioassayResult::Value(value)) => value,
                    Ok(BioassayResult::NoResult) => {
                        no_result_cells = no_result_cells.saturating_add(1);
                        changes.push(Change {
                            cell: sheet_cell(i),
                            value: CellValue::from(cell),
                            kind: ChangeKind::Skipped(SkipReason::NoResult),
                        });
                        continue;
                    }
                    Err(reason) => {
                        not_results.push(format!("{}: {reason}", sheet_cell(i)));
                        continue;
                    }
                };
                // Spaces around a cell's text are trimmed from every cell, so they are no change
                if value != text.trim() {
                    changes.push(Change {
                        cell: sheet_cell(i),
                        value: CellValue::from(cell),
                        kind: ChangeKind::Rewritten {
                            now: value.clone(),
                            reason: "a result is written without spaces after its qualifier"
                                .to_string(),
                        },
                    });
                }
                let mut result = kept.clone();
                result.insert(code_column.clone(), Value::String(code.clone()));
                result.insert(contributing_column.clone(), Value::String(tags.join(", ")));
                result.insert(values_column.clone(), Value::String(value));
                parsed_rows.push((row_number, result));
            }
        }

        let mut problems: Vec<String> = Vec::new();
        if !unnamed.is_empty() {
            problems.push(format!(
                "The sheet \"{}\" has rows without a {name_column}, which their analysis id is made from. Name their bioassay and try again: row(s) {}",
                self.sheet_name,
                row_list(&unnamed)
            ));
        }
        if !unnumbered.is_empty() {
            problems.push(format!(
                "The sheet \"{}\" has rows whose analysis has no number left: row(s) {}",
                self.sheet_name,
                row_list(&unnumbered)
            ));
        }
        if !unnamed_with_data.is_empty() {
            problems.push(format!(
                "The sheet \"{}\" has data in {} column(s) without a header. Add a header or clear these cells and try again:\n  {}",
                self.sheet_name,
                unnamed_with_data.len(),
                unnamed_with_data.into_values().collect::<Vec<_>>().join("\n  ")
            ));
        }
        let neither = |with_data: bool| -> Vec<String> {
            layout
                .iter()
                .enumerate()
                .filter(|(i, _)| neither_with_data.contains(i) == with_data)
                .filter_map(
                    |(i, column)| match (column, columns.get(i).cloned().flatten()) {
                        (Some(Column::Neither(reason)), Some(header)) => {
                            Some((describe(i, &header), reason))
                        }
                        _ => None,
                    },
                )
                .map(|(column, reason)| {
                    if with_data {
                        format!("{column}: {reason}")
                    } else {
                        column
                    }
                })
                .collect()
        };
        let refused = neither(true);
        if !refused.is_empty() {
            problems.push(format!(
                "The sheet \"{}\" has data in {} column(s) that are neither data dictionary fields nor Sample Tags of one sample of the Samples CSV file. Correct their headers and try again:\n  {}",
                self.sheet_name,
                refused.len(),
                refused.join("\n  ")
            ));
        }
        if !not_results.is_empty() {
            problems.push(format!(
                "The sheet \"{}\" has {} result(s) that are not results. Correct these cells in the source file and try again:\n  {}",
                self.sheet_name,
                not_results.len(),
                not_results.join("\n  ")
            ));
        }

        let kept_columns: Vec<(usize, &str)> = columns
            .iter()
            .zip(&layout)
            .enumerate()
            .filter_map(|(i, (header, column))| match column {
                Some(Column::Kept) => header.as_deref().map(|header| (i, header)),
                _ => None,
            })
            .collect();
        let tag_columns: Vec<(usize, &str)> = columns
            .iter()
            .zip(&layout)
            .enumerate()
            .filter_map(|(i, (header, column))| match column {
                Some(Column::Tags { .. }) => header.as_deref().map(|header| (i, header)),
                _ => None,
            })
            .collect();
        let mut skipped = String::new();
        if blank_cells > 0 {
            skipped.push_str(&format!("; {blank_cells} blank sample cell(s) skipped"));
        }
        if no_result_cells > 0 {
            skipped.push_str(&format!(
                "; {no_result_cells} {} (no result) cell(s) skipped",
                NO_RESULT.join(" or ")
            ));
        }
        let ignored = neither(false);
        let ignored = if ignored.is_empty() {
            String::new()
        } else {
            format!(
                " Ignoring {} empty column(s) that are neither data dictionary fields nor Sample Tags: {}.",
                ignored.len(),
                ignored.join(", ")
            )
        };
        let ids = match (analyses.first(), analyses.last()) {
            (Some(first), Some(last)) if first.id != last.id => {
                format!(" ({} to {})", first.id, last.id)
            }
            (Some(first), _) => format!(" ({})", first.id),
            _ => String::new(),
        };
        let summary = format!(
            "Keeping {} column(s) {}; unpivoting {} column(s) {} of {} Sample Tag(s) into one row per result: {} row(s) of {} analysis(es){ids}{}.{}",
            kept_columns.len(),
            column_span(&kept_columns, first_col),
            tag_columns.len(),
            column_span(&tag_columns, first_col),
            seen.len(),
            parsed_rows.len(),
            analyses.len(),
            skipped,
            ignored
        );

        let headers = kept_columns
            .iter()
            .map(|(_, header)| header.to_string())
            .chain([
                code_column,
                contributing_column,
                values_column,
                analysis_column,
            ])
            .collect();
        Ok(ProcessedSheet {
            headers,
            held: Vec::new(),
            rows: parsed_rows,
            unpivot_summary: Some(summary),
            extra_columns_summary: None,
            error_cells_summary: None,
            changes,
            questions: Vec::new(),
            converted_rows: Vec::new(),
            problems,
            values_markers: None,
            analyses,
        })
    }

    /// What the column headed `header` is: a field, the results of tags of one sample of `codes`,
    /// or neither
    fn column_of(&self, header: &str, codes: &SampleCodeMap) -> Column {
        if self.field_schemas.contains_key(header) {
            return Column::Kept;
        }
        let group = match TagGroup::parse(header) {
            Ok(group) => group,
            Err(reason) => return Column::Neither(reason),
        };
        let missing: Vec<&str> = group
            .tags()
            .iter()
            .map(String::as_str)
            .filter(|tag| codes.code(tag).is_none())
            .collect();
        match missing.as_slice() {
            [] => {}
            [tag] => {
                return Column::Neither(format!(
                    "{tag} is not a Sample Tag of the Samples CSV file"
                ));
            }
            tags => {
                return Column::Neither(format!(
                    "{} are not Sample Tags of the Samples CSV file",
                    tags.join(", ")
                ));
            }
        }
        // By code, the tags of each sample, in the order the header names them
        let mut samples: Vec<(&str, Vec<&str>)> = Vec::new();
        for tag in group.tags() {
            let code = codes.code(tag).unwrap_or_default();
            match samples.iter_mut().find(|(c, _)| *c == code) {
                Some((_, tags)) => tags.push(tag),
                None => samples.push((code, vec![tag])),
            }
        }
        match samples.as_slice() {
            [(code, _)] => Column::Tags {
                tags: group.tags().to_vec(),
                code: code.to_string(),
            },
            samples => Column::Neither(format!(
                "its tags are of {} samples, so its results have no one sample code: {}",
                samples.len(),
                samples
                    .iter()
                    .map(|(code, tags)| format!("{code} ({})", tags.join(", ")))
                    .collect::<Vec<_>>()
                    .join("; ")
            )),
        }
    }
}
