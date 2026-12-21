//! Unpivoting a bioassay results sheet (one column per group of samples, such as
//! `OBA-ST02-S-ECOTOX-A, B`) into one row per result, each with its group's sample code and tags
//! and its row's analysis id, through the real file pipeline: build an .xlsx in memory, build the
//! validator, validate, and export the CSV.

mod common;

use common::Cell::{self, Empty, Number, Text};
use common::create_simple_mapping;
use excel_core::bioassay::{Analysis, AnalysisNumbers, BioassayUnpivot};
use excel_core::sample_code::SampleCodeMap;
use excel_core::serde_json::{Value, json};
use excel_core::test_utils::test_workbook_with_sheets;
use excel_core::{ExcelValidatorBuilder, bioassay_analysis_numbers};

const SHEET: &str = "Bioassays";

/// Bioassays dictionary fields, by title: two descriptors, the unpivot targets, and one more in
/// neither the sheet nor the unpivot
fn schema() -> Value {
    schema_with(json!({ "type": ["string", "null"] }))
}

fn schema_with(result_value: Value) -> Value {
    json!({
        "type": "object",
        "properties": {
            "Bioassay name": { "type": "string" },
            "Main determinand": { "type": ["string", "null"] },
            "Sample code": { "type": ["string", "null"] },
            "Contributing samples": { "type": ["string", "null"] },
            "Result value": result_value,
            "Analysis ID": { "type": ["string", "null"] },
            "Unit": { "type": ["string", "null"] }
        },
        "required": ["Bioassay name"],
        "additionalProperties": false
    })
}

/// The samples: OBA-ST01-A, -B and -C of one sample, OBA-ST02-A and -B of another, as a Samples
/// import saves them
fn codes() -> SampleCodeMap {
    let csv = b"sample_code,sample_tag
CODE-01,OBA-ST01-A
CODE-01,OBA-ST01-B
CODE-01,OBA-ST01-C
CODE-02,OBA-ST02-A
CODE-02,OBA-ST02-B
";
    SampleCodeMap::from_csv(csv, "sample_tag").unwrap()
}

fn spec() -> BioassayUnpivot {
    BioassayUnpivot {
        codes: codes(),
        after: AnalysisNumbers::new(),
        values_column: "Result value".to_string(),
        sample_code_column: "Sample code".to_string(),
        contributing_column: "Contributing samples".to_string(),
        analysis_column: "Analysis ID".to_string(),
        name_column: "Bioassay name".to_string(),
        determinand_column: Some("Main determinand".to_string()),
    }
}

fn header(results: &[&'static str]) -> Vec<Cell> {
    let mut row = vec![Text("Bioassay name"), Text("Main determinand")];
    row.extend(results.iter().map(|header| Text(header)));
    row
}

fn row(determinand: &'static str, results: Vec<Cell>) -> Vec<Cell> {
    named("Microtox assay", determinand, results)
}

fn named(name: &'static str, determinand: &'static str, results: Vec<Cell>) -> Vec<Cell> {
    let mut row = vec![Text(name), Text(determinand)];
    row.extend(results);
    row
}

#[derive(Debug)]
struct Unpivoted {
    summary: String,
    changes: Vec<String>,
    analyses: Vec<Analysis>,
    /// Main determinand, Sample code, Contributing samples, Result value and Analysis ID of each
    /// row, header first, each line joined with " | "
    lines: Vec<String>,
}

/// Build with the bioassay unpivot, validate and export `results`
fn run(results: &[Vec<Cell>]) -> Result<Unpivoted, String> {
    run_with(results, schema(), spec())
}

fn run_with(
    results: &[Vec<Cell>],
    schema: Value,
    spec: BioassayUnpivot,
) -> Result<Unpivoted, String> {
    let mut validator = ExcelValidatorBuilder::new(
        test_workbook_with_sheets(&[(SHEET, results)]),
        SHEET,
        schema.clone(),
    )
    .unpivot_bioassay(spec)
    .build()
    .map_err(|e| format!("{e:#}"))?;
    let summary = validator
        .unpivot_summary()
        .ok_or("an unpivoted sheet must have a summary")?
        .to_string();
    let changes = validator.change_lines();
    let analyses = validator.analyses().to_vec();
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
        "Main determinand",
        "Sample code",
        "Contributing samples",
        "Result value",
        "Analysis ID",
    ];
    let indices: Vec<Option<usize>> = wanted
        .iter()
        .map(|name| headers.iter().position(|header| header == *name))
        .collect();
    let mut lines = vec![wanted.join(" | ")];
    lines.extend(reader.records().map(|record| {
        let record = record.unwrap();
        indices
            .iter()
            .map(|i| i.and_then(|i| record.get(i)).unwrap_or("(no column)"))
            .collect::<Vec<_>>()
            .join(" | ")
    }));
    Ok(Unpivoted {
        summary,
        changes,
        analyses,
        lines,
    })
}

const LINES_HEADER: &str =
    "Main determinand | Sample code | Contributing samples | Result value | Analysis ID";

#[test]
fn each_result_gives_one_row_with_its_samples_code_its_tags_and_its_rows_analysis() {
    let results = [
        header(&["OBA-ST01-A, B, C", "OBA-ST02-A"]),
        row("NOEC", vec![Text("≥242.4"), Number(15.2)]),
        row("EC50", vec![Number(97.0), Text("≤ 1.5")]),
    ];

    let unpivoted = run(&results).unwrap();

    let expected = [
        LINES_HEADER,
        "NOEC | CODE-01 | OBA-ST01-A, OBA-ST01-B, OBA-ST01-C | ≥242.4 | MICROTOX_001",
        "NOEC | CODE-02 | OBA-ST02-A | 15.2 | MICROTOX_001",
        "EC50 | CODE-01 | OBA-ST01-A, OBA-ST01-B, OBA-ST01-C | 97 | MICROTOX_002",
        "EC50 | CODE-02 | OBA-ST02-A | ≤1.5 | MICROTOX_002",
    ];
    assert_eq!(unpivoted.lines, expected);
    let expected_analyses = vec![
        Analysis {
            id: "MICROTOX_001".to_string(),
            label: "Microtox assay – NOEC".to_string(),
            row: 2,
        },
        Analysis {
            id: "MICROTOX_002".to_string(),
            label: "Microtox assay – EC50".to_string(),
            row: 3,
        },
    ];
    assert_eq!(unpivoted.analyses, expected_analyses);
    let expected_summary = "Keeping 2 column(s) A-B (Bioassay name … Main determinand); unpivoting 2 column(s) C-D (OBA-ST01-A, B, C … OBA-ST02-A) of 4 Sample Tag(s) into one row per result: 4 row(s) of 2 analysis(es) (MICROTOX_001 to MICROTOX_002).";
    assert_eq!(unpivoted.summary, expected_summary);
}

/// Each bioassay name has its own numbers, which go on after those given
#[test]
fn analyses_are_numbered_by_bioassay_name_after_the_numbers_given() {
    let results = [
        header(&["OBA-ST02-A"]),
        named("Microtox assay", "NOEC", vec![Number(1.0)]),
        named(" cytotoxicity ASSAY ", "EC50", vec![Number(2.0)]),
        named("Algal growth", "EC50", vec![Number(3.0)]),
        named("Microtox assay", "EC50", vec![Number(4.0)]),
    ];
    let after = AnalysisNumbers::from([("MICROTOX".to_string(), 7)]);

    let unpivoted = run_with(&results, schema(), BioassayUnpivot { after, ..spec() }).unwrap();

    let ids: Vec<&str> = unpivoted.analyses.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(
        ids,
        ["MICROTOX_008", "CYTOTOX_001", "ECOTOX_001", "MICROTOX_009"]
    );
    let label = unpivoted.analyses.get(1).map(|a| a.label.as_str());
    assert_eq!(label, Some("cytotoxicity ASSAY – EC50"));
}

/// Every row is an analysis, even one without results; a blank row is not
#[test]
fn a_row_without_results_is_still_an_analysis() {
    let results = [
        header(&["OBA-ST02-A"]),
        row("NOEC", vec![Text("NA")]),
        vec![Empty, Empty, Empty],
        row("EC20", vec![Number(1.0)]),
    ];

    let unpivoted = run(&results).unwrap();

    let expected = [
        LINES_HEADER,
        "EC20 | CODE-02 | OBA-ST02-A | 1 | MICROTOX_002",
    ];
    assert_eq!(unpivoted.lines, expected);
    let rows: Vec<(&str, usize)> = unpivoted
        .analyses
        .iter()
        .map(|a| (a.id.as_str(), a.row))
        .collect();
    assert_eq!(rows, [("MICROTOX_001", 2), ("MICROTOX_002", 4)]);
}

#[test]
fn rows_without_a_bioassay_name_stop_the_run_listing_them() {
    let results = [
        header(&["OBA-ST02-A"]),
        row("NOEC", vec![Number(1.0)]),
        named(" ", "EC20", vec![Number(2.0)]),
    ];

    let error = run(&results).unwrap_err();

    let expected = "The sheet \"Bioassays\" has rows without a Bioassay name, which their analysis id is made from. Name their bioassay and try again: row(s) 3";
    assert!(error.contains(expected), "{error}");
}

#[test]
fn na_dash_and_blank_cells_give_no_row_and_na_and_dash_are_listed() {
    let results = [
        header(&["OBA-ST01-A, B", "OBA-ST01-C", "OBA-ST02-A"]),
        row("NOEC", vec![Text("NA"), Text(" - "), Empty]),
        row("EC20", vec![Number(1.0), Empty, Text("na")]),
    ];

    let unpivoted = run(&results).unwrap();

    let expected = [
        LINES_HEADER,
        "EC20 | CODE-01 | OBA-ST01-A, OBA-ST01-B | 1 | MICROTOX_002",
    ];
    assert_eq!(unpivoted.lines, expected);
    assert!(
        unpivoted.summary.ends_with(
            ": 1 row(s) of 2 analysis(es) (MICROTOX_001 to MICROTOX_002); 2 blank sample cell(s) skipped; 3 NA or - (no result) cell(s) skipped."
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

    let error = run(&results).unwrap_err();

    let expected = "The sheet \"Bioassays\" has 2 result(s) that are not results. Correct these cells in the source file and try again:
  row 2, column C \"OBA-ST01-A\": \"n.d.\" is not a result: write a number, a number after one of ≥ ≤ > <, or NA or - for no result
  row 3, column D \"OBA-ST02-A\": \"12 mg/L\" is not a result: write a number, a number after one of ≥ ≤ > <, or NA or - for no result";
    assert!(error.contains(expected), "{error}");
}

#[test]
fn a_column_naming_tags_missing_from_the_samples_csv_stops_the_run_listing_them() {
    let results = [
        header(&["OBA-ST01-A, B, C, D", "OBA-ST03-A", "OBA-ST03-B, C"]),
        row("NOEC", vec![Number(1.0), Number(2.0), Number(3.0)]),
    ];

    let error = run(&results).unwrap_err();

    let expected = "The sheet \"Bioassays\" has data in 3 column(s) that are neither data dictionary fields nor Sample Tags of one sample of the Samples CSV file. Correct their headers and try again:
  column C \"OBA-ST01-A, B, C, D\": OBA-ST01-D is not a Sample Tag of the Samples CSV file
  column D \"OBA-ST03-A\": OBA-ST03-A is not a Sample Tag of the Samples CSV file
  column E \"OBA-ST03-B, C\": OBA-ST03-B, OBA-ST03-C are not Sample Tags of the Samples CSV file";
    assert!(error.contains(expected), "{error}");
}

/// The results of a column are one sample's: tags of two samples have no one sample code. Two
/// columns of one sample's tags are two groups, each with its own rows.
#[test]
fn a_column_naming_tags_of_two_samples_stops_the_run() {
    let results = [
        header(&["OBA-ST01-A, OBA-ST02-B"]),
        row("NOEC", vec![Number(1.0)]),
    ];
    let csv =
        b"sample_code,sample_tag\nCODE-01,OBA-ST01-A\nCODE-02,OBA-ST01-B\nCODE-01,OBA-ST01-C\n";
    let spec = BioassayUnpivot {
        codes: SampleCodeMap::from_csv(csv, "sample_tag").unwrap(),
        ..spec()
    };
    let header_of_three = [
        header(&["OBA-ST01-A, B, C"]),
        row("NOEC", vec![Number(1.0)]),
    ];

    let error = run_with(&header_of_three, schema(), spec).unwrap_err();

    let expected = "  column C \"OBA-ST01-A, B, C\": its tags are of 2 samples, so its results have no one sample code: CODE-01 (OBA-ST01-A, OBA-ST01-C); CODE-02 (OBA-ST01-B)";
    assert!(error.contains(expected), "{error}");
    // A header listing a whole tag after the first names no group
    assert!(run(&results).is_err());
    let split = [
        header(&["OBA-ST01-A, B", "OBA-ST01-C"]),
        row("NOEC", vec![Number(1.0), Number(2.0)]),
    ];
    let unpivoted = run(&split).unwrap();
    let expected = [
        LINES_HEADER,
        "NOEC | CODE-01 | OBA-ST01-A, OBA-ST01-B | 1 | MICROTOX_001",
        "NOEC | CODE-01 | OBA-ST01-C | 2 | MICROTOX_001",
    ];
    assert_eq!(unpivoted.lines, expected);
}

#[test]
fn an_empty_column_that_is_neither_a_field_nor_tags_is_ignored_and_named_in_the_summary() {
    let results = [
        header(&["Effect equivalent EQ-ng/L Sample Code1", "OBA-ST02-A"]),
        row("NOEC", vec![Empty, Number(3.0)]),
    ];

    let unpivoted = run(&results).unwrap();

    let expected = [
        LINES_HEADER,
        "NOEC | CODE-02 | OBA-ST02-A | 3 | MICROTOX_001",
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

    let error = run(&results).unwrap_err();

    let expected = "  column C \"Remarks\": Remarks is not a Sample Tag of the Samples CSV file";
    assert!(error.contains(expected), "{error}");
}

#[test]
fn a_tag_in_two_columns_is_refused() {
    let results = [
        header(&["OBA-ST01-A, B", "OBA-ST01-B"]),
        row("NOEC", vec![Number(1.0), Number(2.0)]),
    ];

    let error = run(&results).unwrap_err();

    let expected = "The Sample Tag OBA-ST01-B is in two columns of the sheet \"Bioassays\": column C \"OBA-ST01-A, B\" and column D \"OBA-ST01-B\".";
    assert_eq!(error, expected);
}

#[test]
fn the_unpivot_targets_must_be_distinct_text_fields_that_are_not_sheet_columns() {
    let numeric = schema_with(json!({ "type": ["number", "null"] }));
    let error = run_with(&[header(&["OBA-ST02-A"])], numeric, spec()).unwrap_err();
    assert_eq!(
        error,
        "The values column \"Result value\" must take text, as a result may follow a qualifier such as ≥."
    );

    let in_sheet = [vec![
        Text("Bioassay name"),
        Text("Sample code"),
        Text("OBA-ST02-A"),
    ]];
    let error = run(&in_sheet).unwrap_err();
    assert!(
        error.starts_with("The sample code field \"Sample code\" must be a data dictionary field that is not a column in the sheet \"Bioassays\"."),
        "{error}"
    );

    let same = BioassayUnpivot {
        contributing_column: "Sample code".to_string(),
        ..spec()
    };
    let error = run_with(&[header(&["OBA-ST02-A"])], schema(), same).unwrap_err();
    assert!(
        error.starts_with("The fields the bioassay results go into must be different:"),
        "{error}"
    );
}

#[test]
fn a_sheet_without_the_bioassay_name_column_is_refused() {
    let results = [vec![Text("Main determinand"), Text("OBA-ST02-A")]];

    let error = run(&results).unwrap_err();

    let expected =
        "The sheet \"Bioassays\" has no \"Bioassay name\" column, which names each row's analysis.";
    assert_eq!(error, expected);
}

/// What the next file's analyses are numbered after: the rows of this one, as they are numbered
#[test]
fn another_sheets_analyses_are_counted_as_they_are_numbered() {
    let results = [
        header(&["OBA-ST02-A"]),
        row("NOEC", vec![Text("NA")]),
        vec![Empty, Empty, Empty],
        named("Algal growth", "EC50", vec![Number(3.0)]),
        row("EC50", vec![Number(4.0)]),
    ];
    let workbook = test_workbook_with_sheets(&[(SHEET, &results)]);
    let after = AnalysisNumbers::from([("MICROTOX".to_string(), 7)]);

    let numbers = bioassay_analysis_numbers(&workbook, SHEET, "Bioassay name", &after).unwrap();

    let expected = AnalysisNumbers::from([("ECOTOX".to_string(), 1), ("MICROTOX".to_string(), 9)]);
    assert_eq!(numbers, expected);
    let unpivoted = run_with(&results, schema(), BioassayUnpivot { after, ..spec() }).unwrap();
    let last = unpivoted.analyses.last().map(|a| a.id.as_str());
    assert_eq!(last, Some("MICROTOX_009"));
}

#[test]
fn counting_another_sheets_analyses_needs_every_row_named() {
    let results = [
        header(&["OBA-ST02-A"]),
        named("", "EC50", vec![Number(3.0)]),
    ];
    let workbook = test_workbook_with_sheets(&[(SHEET, &results)]);

    let unnamed =
        bioassay_analysis_numbers(&workbook, SHEET, "Bioassay name", &AnalysisNumbers::new())
            .map_err(|e| e.to_string());
    let no_column = bioassay_analysis_numbers(&workbook, SHEET, "Assay", &AnalysisNumbers::new())
        .map_err(|e| e.to_string());

    let expected = "The sheet \"Bioassays\" has rows without a Bioassay name, which their analysis id is made from: row(s) 2";
    assert_eq!(unnamed, Err(expected.to_string()));
    let expected =
        "The sheet \"Bioassays\" has no \"Assay\" column, which names each row's analysis.";
    assert_eq!(no_column, Err(expected.to_string()));
}

#[test]
fn a_bioassay_unpivot_is_alone() {
    let workbook = test_workbook_with_sheets(&[(SHEET, &[header(&["OBA-ST02-A"])])]);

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
    let workbook = test_workbook_with_sheets(&[(SHEET, &[header(&["OBA-ST02-A"])])]);
    let chemistry = excel_core::Unpivot {
        headers_column: "Sample code".to_string(),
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
