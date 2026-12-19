//! Unpivoting a bioassay results sheet (one column per group of samples, such as
//! `OBA-ST02-S-ECOTOX-A, B`) into one row per result and Sample Tag, through the real file
//! pipeline: build an .xlsx in memory with its Sample sheet, build the validator, validate, and
//! export the CSV.

mod common;

use common::Cell::{self, Empty, Number, Text};
use common::create_simple_mapping;
use excel_core::ExcelValidatorBuilder;
use excel_core::bioassay::{BioassayUnpivot, SAMPLE_SHEET};
use excel_core::serde_json::{Value, json};
use excel_core::test_utils::test_workbook_with_sheets;

const SHEET: &str = "Bioassays";

/// Bioassays dictionary fields, by title: two descriptors, the unpivot targets, the source code,
/// and one more in neither the sheet nor the unpivot
fn schema() -> Value {
    schema_with(json!({ "type": ["string", "null"] }), true)
}

fn schema_with(result_value: Value, source_sample_code: bool) -> Value {
    let mut properties = json!({
        "Bioassay name": { "type": "string" },
        "Main determinand": { "type": ["string", "null"] },
        "Limit of detection": { "type": ["number", "null"] },
        "Sample Tag": { "type": ["string", "null"] },
        "Result value": result_value,
        "Unit": { "type": ["string", "null"] }
    });
    if source_sample_code {
        properties["Source Sample Code"] = json!({ "type": ["string", "null"] });
    }
    json!({
        "type": "object",
        "properties": properties,
        "required": ["Bioassay name"],
        "additionalProperties": false
    })
}

fn spec() -> BioassayUnpivot {
    BioassayUnpivot {
        headers_column: "Sample Tag".to_string(),
        values_column: "Result value".to_string(),
        source_code_column: Some("Source Sample Code".to_string()),
    }
}

/// The Sample sheet of the workbook: the tags OBA-ST01-A, -B, -C and OBA-ST02-A, each with its
/// lab's code, after a column that is no concern of the bioassays
fn sample_sheet() -> Vec<Vec<Cell>> {
    vec![
        vec![
            Text("Sample Code"),
            Text("Sample Tag"),
            Text("Sample Description"),
        ],
        vec![Text("LAB-01A"), Text("OBA-ST01-A"), Text("Surface")],
        vec![Text("LAB-01B"), Text("OBA-ST01-B"), Text("Surface")],
        vec![Text("LAB-01C"), Text("OBA-ST01-C"), Text("Surface")],
        vec![Text("LAB-02A"), Text("OBA-ST02-A"), Text("Surface")],
    ]
}

fn header(results: &[&'static str]) -> Vec<Cell> {
    let mut row = vec![Text("Bioassay name"), Text("Main determinand")];
    row.extend(results.iter().map(|header| Text(header)));
    row
}

fn row(determinand: &'static str, results: Vec<Cell>) -> Vec<Cell> {
    let mut row = vec![Text("Microtox"), Text(determinand)];
    row.extend(results);
    row
}

#[derive(Debug)]
struct Unpivoted {
    summary: String,
    changes: Vec<String>,
    /// Bioassay name, Main determinand, Sample Tag, Source Sample Code and Result value of each
    /// row, header first, each line joined with ","
    lines: Vec<String>,
}

/// Build with the bioassay unpivot, validate and export `results` beside `samples`
fn run(results: &[Vec<Cell>], samples: &[Vec<Cell>]) -> Result<Unpivoted, String> {
    run_with(results, Some(samples), schema(), spec())
}

fn run_with(
    results: &[Vec<Cell>],
    samples: Option<&[Vec<Cell>]>,
    schema: Value,
    spec: BioassayUnpivot,
) -> Result<Unpivoted, String> {
    let mut sheets: Vec<(&str, &[Vec<Cell>])> = vec![(SHEET, results)];
    if let Some(samples) = samples {
        sheets.push((SAMPLE_SHEET, samples));
    }
    let mut validator =
        ExcelValidatorBuilder::new(test_workbook_with_sheets(&sheets), SHEET, schema.clone())
            .unpivot_bioassay(spec)
            .build()
            .map_err(|e| format!("{e:#}"))?;
    let summary = validator
        .unpivot_summary()
        .ok_or("an unpivoted sheet must have a summary")?
        .to_string();
    let changes = validator.change_lines();
    validator.validate_excel().map_err(|e| {
        let details: Vec<String> = validator
            .validation_reports
            .iter()
            .flat_map(|r| r.errors.iter().map(|e| e.to_string()))
            .collect();
        format!("{e}: {}", details.join(" | "))
    })?;
    let titles: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    let csv = validator
        .to_csv(&create_simple_mapping(titles))
        .map_err(|e| e.to_string())?;
    let mut reader = csv::Reader::from_reader(csv.as_slice());
    let headers = reader.headers().unwrap().clone();
    let wanted = [
        "Bioassay name",
        "Main determinand",
        "Sample Tag",
        "Source Sample Code",
        "Result value",
    ];
    let indices: Vec<Option<usize>> = wanted
        .iter()
        .map(|name| headers.iter().position(|header| header == *name))
        .collect();
    let mut lines = vec![wanted.join(",")];
    lines.extend(reader.records().map(|record| {
        let record = record.unwrap();
        indices
            .iter()
            .map(|i| i.and_then(|i| record.get(i)).unwrap_or("(no column)"))
            .collect::<Vec<_>>()
            .join(",")
    }));
    Ok(Unpivoted {
        summary,
        changes,
        lines,
    })
}

#[test]
fn a_grouped_column_gives_one_row_per_tag_with_the_kept_columns_and_the_tags_source_code() {
    let results = [
        header(&["OBA-ST01-A, B, C", "OBA-ST02-A"]),
        row("NOEC", vec![Text("≥242.4"), Number(15.2)]),
        row("EC50", vec![Number(97.0), Text("≤ 1.5")]),
    ];

    let unpivoted = run(&results, &sample_sheet()).unwrap();

    let expected = [
        "Bioassay name,Main determinand,Sample Tag,Source Sample Code,Result value",
        "Microtox,NOEC,OBA-ST01-A,LAB-01A,≥242.4",
        "Microtox,NOEC,OBA-ST01-B,LAB-01B,≥242.4",
        "Microtox,NOEC,OBA-ST01-C,LAB-01C,≥242.4",
        "Microtox,NOEC,OBA-ST02-A,LAB-02A,15.2",
        "Microtox,EC50,OBA-ST01-A,LAB-01A,97",
        "Microtox,EC50,OBA-ST01-B,LAB-01B,97",
        "Microtox,EC50,OBA-ST01-C,LAB-01C,97",
        "Microtox,EC50,OBA-ST02-A,LAB-02A,≤1.5",
    ];
    assert_eq!(unpivoted.lines, expected);
    let expected_summary = "Keeping 2 column(s) A-B (Bioassay name … Main determinand); unpivoting 2 column(s) C-D (OBA-ST01-A, B, C … OBA-ST02-A) of 4 Sample Tag(s) into Sample Tag / Result value: 8 row(s). Source Sample Code is the Sample Code of each tag in the Sample sheet.";
    assert_eq!(unpivoted.summary, expected_summary);
}

#[test]
fn na_dash_and_blank_cells_give_no_row_and_na_and_dash_are_listed() {
    let results = [
        header(&["OBA-ST01-A, B", "OBA-ST01-C", "OBA-ST02-A"]),
        row("NOEC", vec![Text("NA"), Text(" - "), Empty]),
        row("EC20", vec![Number(1.0), Empty, Text("na")]),
    ];

    let unpivoted = run(&results, &sample_sheet()).unwrap();

    let expected = [
        "Bioassay name,Main determinand,Sample Tag,Source Sample Code,Result value",
        "Microtox,EC20,OBA-ST01-A,LAB-01A,1",
        "Microtox,EC20,OBA-ST01-B,LAB-01B,1",
    ];
    assert_eq!(unpivoted.lines, expected);
    assert!(
        unpivoted.summary.ends_with(
            ": 2 row(s); 2 blank sample cell(s) skipped; 3 NA or - (no result) cell(s) skipped. Source Sample Code is the Sample Code of each tag in the Sample sheet."
        ),
        "{}",
        unpivoted.summary
    );
    let no_result = "Not imported, because the bioassay gave no result for these samples";
    let expected_changes = [
        format!("row 2, column C \"OBA-ST01-A, B\": Cell value: \"NA\". {no_result}."),
        format!("row 2, column D \"OBA-ST01-C\": Cell value: \" - \". {no_result}."),
        format!("row 3, column E \"OBA-ST02-A\": Cell value: \"na\". {no_result}."),
    ];
    assert_eq!(unpivoted.changes, expected_changes);
}

#[test]
fn a_result_that_is_neither_a_number_nor_na_stops_the_run_listing_its_cells() {
    let results = [
        header(&["OBA-ST01-A", "OBA-ST02-A"]),
        row("NOEC", vec![Text("n.d."), Number(2.0)]),
        row("EC20", vec![Number(1.0), Text("12 mg/L")]),
    ];

    let error = run(&results, &sample_sheet()).unwrap_err();

    let expected = "The sheet \"Bioassays\" has 2 result(s) that are not results. Correct these cells in the source file and try again:
  row 2, column C \"OBA-ST01-A\": \"n.d.\" is not a result: write a number, a number after one of ≥ ≤ > <, or NA or - for no result
  row 3, column D \"OBA-ST02-A\": \"12 mg/L\" is not a result: write a number, a number after one of ≥ ≤ > <, or NA or - for no result";
    assert!(error.contains(expected), "{error}");
}

#[test]
fn a_column_naming_tags_missing_from_the_sample_sheet_stops_the_run_listing_them() {
    let results = [
        header(&["OBA-ST01-A, B, C, D", "OBA-ST03-A"]),
        row("NOEC", vec![Number(1.0), Number(2.0)]),
    ];

    let error = run(&results, &sample_sheet()).unwrap_err();

    let expected = "The sheet \"Bioassays\" has data in 2 column(s) that are neither data dictionary fields nor Sample Tags of the Sample sheet. Correct their headers and try again:
  column C \"OBA-ST01-A, B, C, D\": OBA-ST01-D is not a Sample Tag of the Sample sheet
  column D \"OBA-ST03-A\": OBA-ST03-A is not a Sample Tag of the Sample sheet";
    assert!(error.contains(expected), "{error}");
}

#[test]
fn an_empty_column_that_is_neither_a_field_nor_tags_is_ignored_and_named_in_the_summary() {
    let results = [
        header(&["Effect equivalent EQ-ng/L Sample Code1", "OBA-ST02-A"]),
        row("NOEC", vec![Empty, Number(3.0)]),
    ];

    let unpivoted = run(&results, &sample_sheet()).unwrap();

    let expected = [
        "Bioassay name,Main determinand,Sample Tag,Source Sample Code,Result value",
        "Microtox,NOEC,OBA-ST02-A,LAB-02A,3",
    ];
    assert_eq!(unpivoted.lines, expected);
    let ignored = " Ignoring 1 empty column(s) that are neither data dictionary fields nor Sample Tags: column C \"Effect equivalent EQ-ng/L Sample Code1\".";
    assert!(
        unpivoted.summary.ends_with(ignored),
        "{}",
        unpivoted.summary
    );
}

#[test]
fn a_column_with_data_whose_header_names_no_tags_stops_the_run() {
    let results = [
        header(&["Remarks", "OBA-ST02-A"]),
        row("NOEC", vec![Text("dark"), Number(3.0)]),
    ];

    let error = run(&results, &sample_sheet()).unwrap_err();

    let expected = "  column C \"Remarks\": Remarks is not a Sample Tag of the Sample sheet";
    assert!(error.contains(expected), "{error}");
}

#[test]
fn a_tag_in_two_columns_is_refused() {
    let results = [
        header(&["OBA-ST01-A, B", "OBA-ST01-B"]),
        row("NOEC", vec![Number(1.0), Number(2.0)]),
    ];

    let error = run(&results, &sample_sheet()).unwrap_err();

    let expected = "The Sample Tag OBA-ST01-B is in two columns of the sheet \"Bioassays\": column C \"OBA-ST01-A, B\" and column D \"OBA-ST01-B\".";
    assert_eq!(error, expected);
}

#[test]
fn the_sample_sheet_must_list_each_tag_once_with_its_code() {
    let no_sample_sheet = run_with(&[header(&["OBA-ST02-A"])], None, schema(), spec()).unwrap_err();
    assert_eq!(
        no_sample_sheet,
        "The bioassay results name the samples of the sheet \"Sample\", which the Excel file does not have."
    );

    let without_tags = [vec![Text("Sample Code")], vec![Text("LAB-02A")]];
    let error = run(&[header(&["OBA-ST02-A"])], &without_tags).unwrap_err();
    assert_eq!(error, "The sheet \"Sample\" has no \"Sample Tag\" column.");
}

/// A tag listed twice has two codes, so its results cannot be told apart; tags no column names
/// do not matter
#[test]
fn a_column_naming_a_tag_listed_twice_in_the_sample_sheet_stops_the_run() {
    let mut twice = sample_sheet();
    twice.push(vec![Text("LAB-X"), Text("OBA-ST01-B"), Text("Again")]);

    let unnamed = run(
        &[header(&["OBA-ST02-A"]), row("NOEC", vec![Number(1.0)])],
        &twice,
    )
    .unwrap();
    let named = run(
        &[header(&["OBA-ST01-A, B"]), row("NOEC", vec![Number(1.0)])],
        &twice,
    )
    .unwrap_err();

    let expected = [
        "Bioassay name,Main determinand,Sample Tag,Source Sample Code,Result value",
        "Microtox,NOEC,OBA-ST02-A,LAB-02A,1",
    ];
    assert_eq!(unnamed.lines, expected);
    let expected = "  column C \"OBA-ST01-A, B\": OBA-ST01-B is in the Sample sheet more than once (rows 3, 6)";
    assert!(named.contains(expected), "{named}");
}

#[test]
fn without_a_field_for_the_source_codes_the_rows_have_none_and_the_summary_says_so() {
    let results = [header(&["OBA-ST02-A"]), row("NOEC", vec![Number(3.0)])];
    let without_codes = [vec![Text("Sample Tag")], vec![Text("OBA-ST02-A")]];

    let unpivoted = run_with(
        &results,
        Some(&without_codes),
        schema_with(json!({ "type": ["string", "null"] }), false),
        BioassayUnpivot {
            source_code_column: None,
            ..spec()
        },
    )
    .unwrap();

    let expected = [
        "Bioassay name,Main determinand,Sample Tag,Source Sample Code,Result value",
        "Microtox,NOEC,OBA-ST02-A,(no column),3",
    ];
    assert_eq!(unpivoted.lines, expected);
    let absent = " The Sample sheet's Sample Codes are not imported: no field takes them.";
    assert!(unpivoted.summary.ends_with(absent), "{}", unpivoted.summary);
}

#[test]
fn a_source_sample_code_field_needs_the_sample_code_column() {
    let without_codes = [vec![Text("Sample Tag")], vec![Text("OBA-ST02-A")]];

    let error = run(&[header(&["OBA-ST02-A"])], &without_codes).unwrap_err();

    assert_eq!(
        error,
        "The sheet \"Sample\" has no \"Sample Code\" column, which the data dictionary's Source Sample Code field takes."
    );
}

#[test]
fn the_unpivot_targets_must_be_text_fields_that_are_not_sheet_columns() {
    let numeric = schema_with(json!({ "type": ["number", "null"] }), true);
    let error = run_with(
        &[header(&["OBA-ST02-A"])],
        Some(&sample_sheet()),
        numeric,
        spec(),
    )
    .unwrap_err();
    assert_eq!(
        error,
        "The values column \"Result value\" must take text, as a result may follow a qualifier such as ≥."
    );

    let in_sheet = [vec![
        Text("Bioassay name"),
        Text("Sample Tag"),
        Text("OBA-ST02-A"),
    ]];
    let error = run(&in_sheet, &sample_sheet()).unwrap_err();
    assert!(
        error.starts_with("The headers column \"Sample Tag\" must be a data dictionary field that is not a column in the sheet \"Bioassays\"."),
        "{error}"
    );
}

#[test]
fn a_bioassay_unpivot_is_alone() {
    let workbook = test_workbook_with_sheets(&[
        (SHEET, &[header(&["OBA-ST02-A"])]),
        (SAMPLE_SHEET, &sample_sheet()),
    ]);

    let error = ExcelValidatorBuilder::new(workbook, SHEET, schema())
        .unpivot_bioassay(spec())
        .extra_columns_to("Unit")
        .build()
        .err()
        .map(|e| e.to_string());

    let expected = "Unpivot the sheet or move its extra columns, not both.";
    assert_eq!(error.as_deref(), Some(expected));
}

#[test]
fn a_sheet_is_unpivoted_for_chemistry_or_for_bioassays() {
    let workbook = test_workbook_with_sheets(&[
        (SHEET, &[header(&["OBA-ST02-A"])]),
        (SAMPLE_SHEET, &sample_sheet()),
    ]);
    let chemistry = excel_core::Unpivot {
        headers_column: "Sample Tag".to_string(),
        values_column: "Result value".to_string(),
        values_markers: Vec::new(),
        marker_limits: Vec::new(),
    };

    let error = ExcelValidatorBuilder::new(workbook, SHEET, schema())
        .unpivot(chemistry)
        .unpivot_bioassay(spec())
        .build()
        .err()
        .map(|e| e.to_string());

    let expected = "Unpivot the sheet for chemistry or for bioassays, not both.";
    assert_eq!(error.as_deref(), Some(expected));
}
