//! Reading a bioassay results sheet as one row per result and Sample Tag; see
//! [`BioassayUnpivot`]

use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{Context, Result};
use calamine::{Data, Range, Reader, Xlsx};
use serde_json::{Map, Value};

use super::{
    CellValue, Change, ChangeKind, ExcelValidator, ParsedExcelRow, ProcessedSheet, SheetCell,
    SkipReason, column_name, column_span, is_blank, sheet_column, sheet_row,
};
use crate::bioassay::{
    BioassayResult, BioassayUnpivot, NO_RESULT, SAMPLE_CODE_COLUMN, SAMPLE_SHEET,
    SAMPLE_TAG_COLUMN, TagGroup,
};
use crate::utils::normalize_string;

/// What a column of the results sheet is
enum Column {
    /// A data dictionary field, copied to every row
    Kept,
    /// Results of the samples with these tags
    Tags(Vec<String>),
    /// Neither: ignored while empty, refused once it holds data, saying why
    Neither(String),
}

/// The samples of the workbook's [`SAMPLE_SHEET`]: each tag, with its lab's code when the data
/// dictionary takes it
struct Samples {
    /// By tag: the sheet row of each sample with the tag, and its code, `None` when the codes are
    /// not taken. A tag in more than one row cannot be imported, as its samples cannot be told
    /// apart, but only matters when a column names it.
    rows: HashMap<String, Vec<(usize, Option<String>)>>,
}

impl Samples {
    /// The code of the one sample with `tag`
    fn code(&self, tag: &str) -> Option<&str> {
        match self.rows.get(tag)?.as_slice() {
            [(_, code)] => code.as_deref(),
            _ => None,
        }
    }
}

impl ExcelValidator {
    pub(super) fn process_bioassay_rows(
        &self,
        workbook: &[u8],
        bioassay: &BioassayUnpivot,
    ) -> Result<ProcessedSheet> {
        let mut workbook = Xlsx::new(std::io::Cursor::new(workbook))
            .context("The Excel file is not a valid .xlsx workbook")?;
        let range = workbook
            .worksheet_range(&self.sheet_name)
            .with_context(|| {
                format!(
                    "The sheet \"{}\" does not exist in the Excel file",
                    self.sheet_name
                )
            })?;
        let headers_column = normalize_string(&bioassay.headers_column);
        let values_column = normalize_string(&bioassay.values_column);
        let source_field = bioassay.source_code_column.as_deref().map(normalize_string);
        let source_field = source_field.as_deref();
        let samples = match workbook.worksheet_range(SAMPLE_SHEET) {
            Ok(sample_range) => read_samples(&sample_range, source_field)?,
            Err(_) => {
                return Err(anyhow::anyhow!(
                    "The bioassay results name the samples of the sheet \"{SAMPLE_SHEET}\", which the Excel file does not have."
                ));
            }
        };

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

        // The targets: dictionary fields the sheet does not have
        if headers_column == values_column {
            return Err(anyhow::anyhow!(
                "The headers column and the values column must be different fields; both are \"{headers_column}\"."
            ));
        }
        let mut candidates: Vec<&str> = self
            .field_schemas
            .keys()
            .map(String::as_str)
            .filter(|field| !headers.iter().any(|header| header == field))
            .collect();
        candidates.sort_unstable();
        let targets = [
            ("headers column", headers_column.as_str()),
            ("values column", values_column.as_str()),
        ];
        for (role, field) in targets
            .into_iter()
            .chain(source_field.map(|field| ("field filled from the Sample sheet", field)))
        {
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

        let layout: Vec<Option<Column>> = columns
            .iter()
            .map(|column| {
                column
                    .as_ref()
                    .map(|header| self.column_of(header, &samples))
            })
            .collect();
        let mut seen: HashMap<&str, usize> = HashMap::new();
        for (i, column) in layout.iter().enumerate() {
            let Some(Column::Tags(tags)) = column else {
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
            // Excel error values are failed calculations, not data: read as blank, and listed
            let row: Vec<Data> = row
                .iter()
                .enumerate()
                .map(|(i, cell)| match cell {
                    Data::Error(_) => {
                        changes.push(Change {
                            cell: sheet_cell(i),
                            value: CellValue::from(cell),
                            kind: ChangeKind::Emptied,
                        });
                        Data::Empty
                    }
                    cell => cell.clone(),
                })
                .collect();
            if row.iter().all(is_blank) {
                continue;
            }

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

            for (i, (cell, column)) in row.iter().zip(&layout).enumerate() {
                let Some(Column::Tags(tags)) = column else {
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
                for tag in tags {
                    let mut result = kept.clone();
                    result.insert(headers_column.clone(), Value::String(tag.clone()));
                    result.insert(values_column.clone(), Value::String(value.clone()));
                    if let (Some(field), Some(code)) = (source_field, samples.code(tag)) {
                        result.insert(field.to_string(), Value::String(code.to_string()));
                    }
                    parsed_rows.push((row_number, result));
                }
            }
        }

        let mut problems: Vec<String> = Vec::new();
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
                "The sheet \"{}\" has data in {} column(s) that are neither data dictionary fields nor Sample Tags of the Sample sheet. Correct their headers and try again:\n  {}",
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
                Some(Column::Tags(_)) => header.as_deref().map(|header| (i, header)),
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
        let source = match source_field {
            Some(field) => format!(
                " {field} is the {SAMPLE_CODE_COLUMN} of each tag in the {SAMPLE_SHEET} sheet."
            ),
            None => format!(
                " The {SAMPLE_SHEET} sheet's {SAMPLE_CODE_COLUMN}s are not imported: no field takes them."
            ),
        };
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
        let summary = format!(
            "Keeping {} column(s) {}; unpivoting {} column(s) {} of {} Sample Tag(s) into {} / {}: {} row(s){}.{}{}",
            kept_columns.len(),
            column_span(&kept_columns, first_col),
            tag_columns.len(),
            column_span(&tag_columns, first_col),
            seen.len(),
            headers_column,
            values_column,
            parsed_rows.len(),
            skipped,
            source,
            ignored
        );

        let headers = kept_columns
            .iter()
            .map(|(_, header)| header.to_string())
            .chain([headers_column.clone(), values_column.clone()])
            .chain(source_field.map(String::from))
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
        })
    }

    /// What the column headed `header` is: a field, the results of tags of `samples`, or neither
    fn column_of(&self, header: &str, samples: &Samples) -> Column {
        if self.field_schemas.contains_key(header) {
            return Column::Kept;
        }
        let group = match TagGroup::parse(header) {
            Ok(group) => group,
            Err(reason) => return Column::Neither(reason),
        };
        let twice: Vec<String> = group
            .tags()
            .iter()
            .filter_map(|tag| {
                let rows = samples.rows.get(tag).filter(|rows| rows.len() > 1)?;
                let rows: Vec<String> = rows.iter().map(|(row, _)| row.to_string()).collect();
                Some(format!(
                    "{tag} is in the {SAMPLE_SHEET} sheet more than once (rows {})",
                    rows.join(", ")
                ))
            })
            .collect();
        if !twice.is_empty() {
            return Column::Neither(twice.join("; "));
        }
        let missing: Vec<&str> = group
            .tags()
            .iter()
            .map(String::as_str)
            .filter(|tag| !samples.rows.contains_key(*tag))
            .collect();
        match missing.as_slice() {
            [] => Column::Tags(group.tags().to_vec()),
            [tag] => Column::Neither(format!(
                "{tag} is not a {SAMPLE_TAG_COLUMN} of the {SAMPLE_SHEET} sheet"
            )),
            tags => Column::Neither(format!(
                "{} are not {SAMPLE_TAG_COLUMN}s of the {SAMPLE_SHEET} sheet",
                tags.join(", ")
            )),
        }
    }
}

/// The tags of the Sample sheet, each with its rows and its codes when `source_field` takes them
fn read_samples(range: &Range<Data>, source_field: Option<&str>) -> Result<Samples> {
    let (first_row, _) = range.start().unwrap_or((0, 0));
    let mut rows = range.rows();
    let header_row = rows.next().unwrap_or_default();
    let position = |name: &str| {
        header_row
            .iter()
            .position(|cell| normalize_string(&cell.to_string()) == name)
    };
    let Some(tag_column) = position(SAMPLE_TAG_COLUMN) else {
        return Err(anyhow::anyhow!(
            "The sheet \"{SAMPLE_SHEET}\" has no \"{SAMPLE_TAG_COLUMN}\" column."
        ));
    };
    let code_column = match (source_field, position(SAMPLE_CODE_COLUMN)) {
        (None, _) => None,
        (Some(_), Some(column)) => Some(column),
        (Some(field), None) => {
            return Err(anyhow::anyhow!(
                "The sheet \"{SAMPLE_SHEET}\" has no \"{SAMPLE_CODE_COLUMN}\" column, which the data dictionary's {field} field takes."
            ));
        }
    };

    let mut samples: HashMap<String, Vec<(usize, Option<String>)>> = HashMap::new();
    for (row_index, row) in rows.enumerate() {
        let text = |column: usize| {
            row.get(column)
                .map(|cell| cell.to_string().trim().to_string())
                .filter(|text| !text.is_empty())
        };
        let Some(tag) = text(tag_column) else {
            continue;
        };
        samples.entry(tag).or_default().push((
            sheet_row(first_row, row_index.saturating_add(1)),
            code_column.and_then(text),
        ));
    }
    Ok(Samples { rows: samples })
}
