//! Reading the Master data index from its workbook: what it holds, and every way it is refused.

use excel_core::master_index::{
    IndexRefused, MappedRows, MasterIndex, Matrix, MatrixEntry, Station,
};
use excel_core::test_utils::Cell::{self, Empty, Error, Number, Text};
use excel_core::test_utils::test_workbook_with_sheets;

pub(crate) fn matrix_headers() -> Vec<Cell> {
    vec![
        Text("Sample matrix"),
        Text("matrix"),
        Text("matrix_code"),
        Text("submatrix"),
    ]
}

pub(crate) fn stations_headers() -> Vec<Cell> {
    vec![
        Text("station_id"),
        Text("case_study_code"),
        Text("campaign_code"),
        Text("station_name"),
        Text("source_station_labels"),
    ]
}

pub(crate) fn mapping_headers() -> Vec<Cell> {
    vec![
        Text("source_file"),
        Text("row_start"),
        Text("row_end"),
        Text("case_study_code"),
        Text("campaign_code"),
        Text("station_id"),
    ]
}

pub(crate) fn matrix_rows() -> Vec<Vec<Cell>> {
    vec![
        matrix_headers(),
        vec![
            Text("Bottom seawater"),
            Text("Seawater"),
            Text("SW"),
            Text("bottom"),
        ],
        vec![Text("sediment"), Text("Sediment"), Text("SED"), Empty],
        vec![Text("field data"), Empty, Empty, Empty],
    ]
}

pub(crate) fn stations_rows() -> Vec<Vec<Cell>> {
    vec![
        stations_headers(),
        vec![
            Text("ST01"),
            Text("C01"),
            Text("ESP25"),
            Text("Barcelona"),
            Text("N/A; OBM_ST01; ST1"),
        ],
        // The same ID in another campaign is another station
        vec![
            Text("ST01"),
            Text("C02"),
            Text("IBR26"),
            Text("Gijón"),
            Text("ST01"),
        ],
        // Arctic stations are numbered
        vec![
            Number(2.0),
            Text("C03"),
            Text("ARC23"),
            Number(2.0),
            Number(2.0),
        ],
        // Biota sites have no campaign
        vec![
            Text("BAL-01"),
            Text("C01"),
            Empty,
            Text("Pantaleu"),
            Text("BAL-01"),
        ],
    ]
}

pub(crate) fn mapping_rows() -> Vec<Vec<Cell>> {
    vec![
        mapping_headers(),
        vec![
            Text("Spanish.xlsx"),
            Number(2.0),
            Number(37.0),
            Text("C01"),
            Text("ESP25"),
            Text("ST01"),
        ],
        // Rows the index could not tell the station of
        vec![
            Text("Spanish.xlsx"),
            Number(38.0),
            Number(38.0),
            Text("C01"),
            Text("ESP25"),
            Empty,
        ],
    ]
}

pub(crate) fn index(
    matrix: &[Vec<Cell>],
    stations: &[Vec<Cell>],
    mapping: &[Vec<Cell>],
) -> Vec<u8> {
    test_workbook_with_sheets(&[
        ("Case studies index", &[vec![Text("Case study")]]),
        ("Matrix mapping", matrix),
        ("Stations", stations),
        ("Station mapping", mapping),
    ])
}

pub(crate) fn valid_index() -> MasterIndex {
    MasterIndex::parse(&index(&matrix_rows(), &stations_rows(), &mapping_rows())).unwrap()
}

fn refused(workbook: &[u8]) -> Vec<String> {
    match MasterIndex::parse(workbook) {
        Ok(index) => panic!("accepted: {}", index.summary()),
        Err(IndexRefused { problems }) => problems,
    }
}

fn with_matrix_row(row: Vec<Cell>) -> Vec<u8> {
    let mut matrix = matrix_rows();
    matrix.push(row);
    index(&matrix, &stations_rows(), &mapping_rows())
}

fn with_station_row(row: Vec<Cell>) -> Vec<u8> {
    let mut stations = stations_rows();
    stations.push(row);
    index(&matrix_rows(), &stations, &mapping_rows())
}

fn with_mapping_row(row: Vec<Cell>) -> Vec<u8> {
    let mut mapping = mapping_rows();
    mapping.push(row);
    index(&matrix_rows(), &stations_rows(), &mapping)
}

#[test]
fn the_summary_counts_what_the_index_holds() {
    let expected =
        "Master data index: 3 Sample matrix value(s), 4 station(s), 2 Station mapping row(s)";
    assert_eq!(valid_index().summary(), expected);
}

#[test]
fn a_matrix_is_found_ignoring_capitals_and_surrounding_spaces() {
    let index = valid_index();
    let bottom = MatrixEntry::Matrix(Matrix {
        name: "Seawater".to_string(),
        code: "SW".to_string(),
        submatrix: Some("bottom".to_string()),
    });

    for written in ["Bottom seawater", "bottom SEAWATER", "  Bottom seawater "] {
        assert_eq!(index.matrix(written), Some(&bottom), "{written:?}");
    }
}

#[test]
fn a_matrix_without_submatrix_has_none() {
    let expected = MatrixEntry::Matrix(Matrix {
        name: "Sediment".to_string(),
        code: "SED".to_string(),
        submatrix: None,
    });
    assert_eq!(valid_index().matrix("Sediment"), Some(&expected));
}

#[test]
fn a_matrix_value_without_matrix_is_not_a_sample() {
    assert_eq!(
        valid_index().matrix("Field data"),
        Some(&MatrixEntry::NotASample)
    );
}

/// Inner spaces are not ignored: "bottomseawater" is another value
#[test]
fn a_matrix_value_the_index_lacks_is_not_found() {
    let index = valid_index();

    assert_eq!(index.matrix("Bottom sea water"), None);
    assert_eq!(index.matrix("Biota"), None);
}

#[test]
fn the_same_value_written_twice_with_the_same_matrix_is_one_entry() {
    let index = MasterIndex::parse(&with_matrix_row(vec![
        Text("Sediment "),
        Text("Sediment"),
        Text("SED"),
        Empty,
    ]))
    .unwrap();

    assert!(
        index
            .summary()
            .starts_with("Master data index: 3 Sample matrix value(s)")
    );
}

#[test]
fn stations_are_read_with_their_labels_and_numbered_ids_as_written() {
    let station = |id: &str, case_study: &str, campaign: Option<&str>, labels: &[&str]| Station {
        id: id.to_string(),
        case_study: case_study.to_string(),
        campaign: campaign.map(String::from),
        labels: labels.iter().map(|label| label.to_string()).collect(),
    };
    let expected = vec![
        station("ST01", "C01", Some("ESP25"), &["OBM_ST01", "ST1"]),
        station("ST01", "C02", Some("IBR26"), &["ST01"]),
        station("2", "C03", Some("ARC23"), &["2"]),
        station("BAL-01", "C01", None, &["BAL-01"]),
    ];
    assert_eq!(valid_index().stations(), expected.as_slice());
}

#[test]
fn station_mapping_rows_are_read_with_or_without_a_station() {
    let expected = vec![
        MappedRows {
            source_file: "Spanish.xlsx".to_string(),
            rows: 2..=37,
            campaign: Some("ESP25".to_string()),
            station: Some("ST01".to_string()),
        },
        MappedRows {
            source_file: "Spanish.xlsx".to_string(),
            rows: 38..=38,
            campaign: Some("ESP25".to_string()),
            station: None,
        },
    ];
    assert_eq!(valid_index().station_mapping(), expected.as_slice());
}

#[test]
fn blank_rows_are_skipped() {
    let mut matrix = matrix_rows();
    matrix.insert(2, vec![Empty, Text("  "), Empty, Empty]);
    let index = MasterIndex::parse(&index(&matrix, &stations_rows(), &mapping_rows())).unwrap();

    assert!(
        index
            .summary()
            .starts_with("Master data index: 3 Sample matrix value(s)")
    );
}

#[test]
fn a_file_that_is_not_a_workbook_is_refused() {
    let problems = refused(b"source_file,row_start\n");

    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(
        problems[0].starts_with("The Master data index is not a valid .xlsx workbook"),
        "{problems:?}"
    );
}

#[test]
fn every_missing_sheet_is_named() {
    let workbook = test_workbook_with_sheets(&[("Matrix mapping", &matrix_rows())]);

    let expected = vec![
        "The sheet \"Stations\" is missing.".to_string(),
        "The sheet \"Station mapping\" is missing.".to_string(),
    ];
    assert_eq!(refused(&workbook), expected);
}

#[test]
fn every_missing_column_is_named() {
    let matrix = vec![vec![Text("Sample matrix"), Text("matrix")]];

    let expected = vec![
        "Matrix mapping: the column(s) \"matrix_code\", \"submatrix\" are missing.".to_string(),
    ];
    assert_eq!(
        refused(&index(&matrix, &stations_rows(), &mapping_rows())),
        expected
    );
}

#[test]
fn a_column_given_twice_is_refused() {
    let mut stations = stations_rows();
    stations[0].push(Text("station_id"));

    let expected = vec!["Stations: the column \"station_id\" appears more than once.".to_string()];
    assert_eq!(
        refused(&index(&matrix_rows(), &stations, &mapping_rows())),
        expected
    );
}

/// Matched ignoring capitals, the two would be one key with two meanings
#[test]
fn a_value_given_two_matrices_by_capitals_is_refused() {
    let workbook = with_matrix_row(vec![
        Text("SEDIMENT"),
        Text("Sediment"),
        Text("SED"),
        Text("surface"),
    ]);

    let expected = vec![
        "Matrix mapping: rows 3 and 5 give \"SEDIMENT\" different values (capitals and surrounding spaces are ignored).".to_string(),
    ];
    assert_eq!(refused(&workbook), expected);
}

#[test]
fn a_matrix_without_its_code_is_refused() {
    let workbook = with_matrix_row(vec![Text("Snow"), Text("Snow"), Empty, Empty]);

    let expected = vec![
        "Matrix mapping:5 \"Snow\": matrix and matrix_code must both be given, or neither (with no submatrix) for what is not a sample.".to_string(),
    ];
    assert_eq!(refused(&workbook), expected);
}

#[test]
fn a_code_without_its_matrix_is_refused() {
    let workbook = with_matrix_row(vec![Text("Snow"), Empty, Text("SNW"), Empty]);

    assert_eq!(refused(&workbook).len(), 1);
}

/// A sub-matrix of nothing is a mistake, not a value that is no sample
#[test]
fn a_submatrix_without_matrix_is_refused() {
    let workbook = with_matrix_row(vec![Text("Snow"), Empty, Empty, Text("fresh")]);

    assert_eq!(refused(&workbook).len(), 1);
}

#[test]
fn a_matrix_row_without_its_value_is_refused() {
    let workbook = with_matrix_row(vec![Empty, Text("Snow"), Text("SNW"), Empty]);

    let expected =
        vec!["Matrix mapping!A5 (Sample matrix) is blank, but the row has values.".to_string()];
    assert_eq!(refused(&workbook), expected);
}

#[test]
fn a_station_without_id_or_case_study_is_refused() {
    let workbook = with_station_row(vec![
        Empty,
        Empty,
        Text("ESP25"),
        Text("Somewhere"),
        Text("X"),
    ]);

    let expected = vec![
        "Stations!A6 (station_id) is blank.".to_string(),
        "Stations!B6 (case_study_code) is blank.".to_string(),
    ];
    assert_eq!(refused(&workbook), expected);
}

#[test]
fn a_station_given_twice_in_a_campaign_is_refused() {
    let workbook = with_station_row(vec![
        Text("ST01"),
        Text("C01"),
        Text("ESP25"),
        Text("Other"),
        Text("ST1b"),
    ]);

    let expected =
        vec!["Stations: rows 2 and 6 are both station \"ST01\" of campaign \"ESP25\".".to_string()];
    assert_eq!(refused(&workbook), expected);
}

#[test]
fn an_excel_error_in_a_cell_is_refused() {
    let workbook = with_station_row(vec![
        Text("ST02"),
        Text("C01"),
        Error("#N/A"),
        Text("Other"),
        Text("ST2"),
    ]);

    let expected = vec!["Stations!C6 holds the error #N/A.".to_string()];
    assert_eq!(refused(&workbook), expected);
}

#[test]
fn a_mapping_row_number_that_is_not_a_data_row_is_refused() {
    for (cell, shown) in [
        (Text("two"), "two"),
        (Number(1.0), "1"),
        (Number(2.5), "2.5"),
        (Empty, ""),
    ] {
        let workbook = with_mapping_row(vec![
            Text("Spanish.xlsx"),
            cell,
            Number(40.0),
            Text("C01"),
            Text("ESP25"),
            Text("ST02"),
        ]);

        let expected = vec![format!(
            "Station mapping!B4 (row_start) is \"{shown}\", not a row number from 2."
        )];
        assert_eq!(refused(&workbook), expected, "{shown}");
    }
}

#[test]
fn a_mapping_range_that_ends_before_it_starts_is_refused() {
    let workbook = with_mapping_row(vec![
        Text("Spanish.xlsx"),
        Number(40.0),
        Number(39.0),
        Text("C01"),
        Text("ESP25"),
        Text("ST02"),
    ]);

    let expected = vec!["Station mapping:4: row_start 40 is after row_end 39.".to_string()];
    assert_eq!(refused(&workbook), expected);
}

/// Which station and campaign rows 30-37 have would depend on the order of the rows
#[test]
fn overlapping_mapping_ranges_of_one_file_are_refused() {
    let mut mapping = mapping_rows();
    mapping.push(vec![
        Text("Spanish.xlsx"),
        Number(30.0),
        Number(40.0),
        Text("C01"),
        Text("ESP25"),
        Text("ST02"),
    ]);
    // Another file's rows may have the same numbers
    mapping.push(vec![
        Text("Other.xlsx"),
        Number(2.0),
        Number(37.0),
        Text("C01"),
        Text("ESP25"),
        Text("ST01"),
    ]);
    let workbook = index(&matrix_rows(), &stations_rows(), &mapping);

    let expected = vec![
        "Station mapping:2 and Station mapping:4 both give rows 30-37 of \"Spanish.xlsx\"."
            .to_string(),
        "Station mapping:3 and Station mapping:4 both give row 38 of \"Spanish.xlsx\".".to_string(),
    ];
    assert_eq!(refused(&workbook), expected);
}

#[test]
fn a_mapping_row_without_its_file_is_refused() {
    let workbook = with_mapping_row(vec![
        Empty,
        Number(40.0),
        Number(41.0),
        Text("C01"),
        Text("ESP25"),
        Text("ST02"),
    ]);

    let expected = vec!["Station mapping!A4 (source_file) is blank.".to_string()];
    assert_eq!(refused(&workbook), expected);
}

/// One run lists all there is to correct
#[test]
fn problems_in_every_sheet_are_listed_together() {
    let mut matrix = matrix_rows();
    matrix.push(vec![Text("Snow"), Text("Snow"), Empty, Empty]);
    let mut stations = stations_rows();
    stations.push(vec![
        Empty,
        Text("C01"),
        Text("ESP25"),
        Text("Somewhere"),
        Text("X"),
    ]);
    let mut mapping = mapping_rows();
    mapping.push(vec![
        Text("Spanish.xlsx"),
        Number(40.0),
        Number(39.0),
        Text("C01"),
        Text("ESP25"),
        Text("ST02"),
    ]);

    let problems = refused(&index(&matrix, &stations, &mapping));

    assert_eq!(problems.len(), 3, "{problems:?}");
    assert!(problems[0].starts_with("Matrix mapping:5"), "{problems:?}");
    assert!(problems[1].starts_with("Stations!A6"), "{problems:?}");
    assert!(problems[2].starts_with("Station mapping:4"), "{problems:?}");
}

#[test]
fn the_refusal_lists_each_problem_on_its_own_line() {
    let refusal = IndexRefused {
        problems: vec!["first".to_string(), "second".to_string()],
    };

    let expected = "The Master data index cannot be used:\n  - first\n  - second";
    assert_eq!(refusal.to_string(), expected);
}

mod normalise_matrix {
    use super::valid_index;
    use excel_core::master_index::MatrixNormalised;
    use excel_core::serde_json::{Map, Value, json};
    use std::collections::BTreeMap;

    const SUB: &str = "Sub matrix";

    fn headers() -> Vec<String> {
        vec![
            "Sample Tag".to_string(),
            "Sample matrix".to_string(),
            "Depth".to_string(),
        ]
    }

    fn row(number: usize, tag: &str, matrix: Value) -> (usize, Map<String, Value>) {
        let mut row = Map::new();
        row.insert("Sample Tag".to_string(), json!(tag));
        row.insert("Sample matrix".to_string(), matrix);
        row.insert("Depth".to_string(), json!(5));
        (number, row)
    }

    /// The tag, matrix and sub-matrix of each row left, by row number
    fn kept(rows: &[(usize, Map<String, Value>)]) -> Vec<(usize, Value, Value, Value)> {
        rows.iter()
            .map(|(n, r)| {
                let get = |k: &str| r.get(k).cloned().unwrap_or(json!("(absent)"));
                (*n, get("Sample Tag"), get("Sample matrix"), get(SUB))
            })
            .collect()
    }

    #[test]
    fn each_value_becomes_the_index_matrix_and_sub_matrix() {
        let mut headers = headers();
        let mut rows = vec![
            row(2, "A", json!("Bottom seawater")),
            row(3, "B", json!(" SEDIMENT ")),
            row(4, "C", json!("bottom seawater")),
        ];

        let outcome = valid_index()
            .normalise_matrix(&mut headers, &mut rows, SUB)
            .unwrap();

        let expected = vec![
            (2, json!("A"), json!("Seawater"), json!("bottom")),
            (3, json!("B"), json!("Sediment"), Value::Null),
            (4, json!("C"), json!("Seawater"), json!("bottom")),
        ];
        assert_eq!(kept(&rows), expected);
        let normalised = BTreeMap::from([
            (
                (
                    "Bottom seawater".to_string(),
                    "Seawater".to_string(),
                    Some("bottom".to_string()),
                ),
                1,
            ),
            (("SEDIMENT".to_string(), "Sediment".to_string(), None), 1),
            (
                (
                    "bottom seawater".to_string(),
                    "Seawater".to_string(),
                    Some("bottom".to_string()),
                ),
                1,
            ),
        ]);
        let matrix_codes = BTreeMap::from([
            (2, "SW".to_string()),
            (3, "SED".to_string()),
            (4, "SW".to_string()),
        ]);
        let expected = MatrixNormalised {
            normalised,
            matrix_codes,
            ..MatrixNormalised::default()
        };
        assert_eq!(outcome, expected);
        assert_eq!(outcome.count(), 3);
        assert_eq!(outcome.problem(), None);
    }

    #[test]
    fn the_sub_matrix_column_goes_after_the_matrix() {
        let mut headers = headers();
        let mut rows = vec![row(2, "A", json!("sediment"))];

        valid_index()
            .normalise_matrix(&mut headers, &mut rows, SUB)
            .unwrap();

        assert_eq!(headers, vec!["Sample Tag", "Sample matrix", SUB, "Depth"]);
    }

    #[test]
    fn a_sub_matrix_column_already_in_the_sheet_is_not_added_twice() {
        let mut headers = headers();
        headers.push(SUB.to_string());
        let mut rows = vec![row(2, "A", json!("Bottom seawater"))];

        valid_index()
            .normalise_matrix(&mut headers, &mut rows, SUB)
            .unwrap();

        assert_eq!(headers, vec!["Sample Tag", "Sample matrix", "Depth", SUB]);
        assert_eq!(kept(&rows)[0].3, json!("bottom"));
    }

    #[test]
    fn rows_that_are_not_samples_are_left_out_and_listed() {
        let mut headers = headers();
        let mut rows = vec![
            row(2, "A", json!("sediment")),
            row(64, "obs-1", json!("field data")),
            row(65, "obs-2", json!("Field data")),
            row(66, "obs-3", json!("field data")),
        ];

        let outcome = valid_index()
            .normalise_matrix(&mut headers, &mut rows, SUB)
            .unwrap();

        assert_eq!(
            kept(&rows),
            vec![(2, json!("A"), json!("Sediment"), Value::Null)]
        );
        let left_out = BTreeMap::from([
            ("field data".to_string(), vec![64, 66]),
            ("Field data".to_string(), vec![65]),
        ]);
        assert_eq!(outcome.left_out, left_out);
        assert_eq!(outcome.problem(), None);
    }

    #[test]
    fn a_value_the_index_lacks_is_kept_as_written_and_stops_the_run() {
        let mut headers = headers();
        let mut rows = vec![
            row(2, "A", json!("Snow")),
            row(3, "B", json!("sediment")),
            row(4, "C", json!("Snow")),
            row(5, "D", json!("Snow")),
            row(9, "E", json!("Ice")),
        ];

        let outcome = valid_index()
            .normalise_matrix(&mut headers, &mut rows, SUB)
            .unwrap();

        assert_eq!(kept(&rows)[0], (2, json!("A"), json!("Snow"), Value::Null));
        assert_eq!(rows.len(), 5);
        let expected = "2 Sample matrix value(s) are not in the Master data index. Add them to its Matrix mapping sheet, or correct the rows, and try again:
  \"Ice\": row(s) 9
  \"Snow\": row(s) 2, 4-5";
        assert_eq!(outcome.problem().as_deref(), Some(expected));
    }

    /// The matrix code is part of the new Sample code, whether or not the sheet marks the matrix
    /// as required
    #[test]
    fn a_blank_matrix_is_kept_as_it_is_and_stops_the_run() {
        let mut headers = headers();
        let mut rows = vec![
            row(2, "A", Value::Null),
            row(3, "B", json!("  ")),
            row(4, "C", json!("sediment")),
        ];

        let outcome = valid_index()
            .normalise_matrix(&mut headers, &mut rows, SUB)
            .unwrap();

        let expected = vec![
            (2, json!("A"), Value::Null, Value::Null),
            (3, json!("B"), json!("  "), Value::Null),
            (4, json!("C"), json!("Sediment"), Value::Null),
        ];
        assert_eq!(kept(&rows), expected);
        assert_eq!(outcome.blank, vec![2, 3]);
        let expected = "Some rows have no Sample matrix, which their new Sample code needs. Fill it in and try again: row(s) 2-3";
        assert_eq!(outcome.problem().as_deref(), Some(expected));
    }

    /// The data dictionary may mark it required
    #[test]
    fn a_sub_matrix_column_already_in_the_sheet_with_a_required_marker_is_filled_in() {
        let mut headers = headers();
        headers.push(format!("{SUB}*"));
        let mut rows = vec![row(2, "A", json!("Bottom seawater"))];

        valid_index()
            .normalise_matrix(&mut headers, &mut rows, SUB)
            .unwrap();

        let sub = format!("{SUB}*");
        assert_eq!(headers, vec!["Sample Tag", "Sample matrix", "Depth", &sub]);
        assert_eq!(rows[0].1.get(&sub), Some(&json!("bottom")));
        assert_eq!(rows[0].1.get(SUB), None);
    }

    /// As the templates and the Samples dictionary write it: "Sample matrix*", required
    #[test]
    fn the_matrix_column_is_found_whatever_its_required_marker() {
        let mut headers = vec!["Sample Tag".to_string(), "Sample matrix*".to_string()];
        let mut matrix_row = Map::new();
        matrix_row.insert("Sample Tag".to_string(), json!("A"));
        matrix_row.insert("Sample matrix*".to_string(), json!("Bottom seawater"));
        let mut rows = vec![(2, matrix_row)];

        let outcome = valid_index()
            .normalise_matrix(&mut headers, &mut rows, SUB)
            .unwrap();

        assert_eq!(outcome.count(), 1);
        assert_eq!(headers, vec!["Sample Tag", "Sample matrix*", SUB]);
        assert_eq!(rows[0].1.get("Sample matrix*"), Some(&json!("Seawater")));
        assert_eq!(rows[0].1.get("Sample matrix"), None);
        assert_eq!(rows[0].1.get(SUB), Some(&json!("bottom")));
    }

    #[test]
    fn a_sheet_without_a_sample_matrix_column_is_refused() {
        let mut headers = vec!["Sample Tag".to_string()];
        let mut rows = Vec::new();

        let refused = valid_index().normalise_matrix(&mut headers, &mut rows, SUB);

        let expected = "The sheet has no \"Sample matrix\" column, needed to normalise it with the Master data index.";
        assert_eq!(refused, Err(expected.to_string()));
        assert_eq!(headers, vec!["Sample Tag"]);
    }

    #[test]
    fn the_log_lines_say_what_each_value_became_and_which_rows_were_left_out() {
        let mut headers = headers();
        let mut rows = vec![
            row(2, "A", json!("Bottom seawater")),
            row(3, "B", json!("Bottom seawater")),
            row(4, "C", json!("sediment")),
            row(5, "D", json!("field data")),
        ];

        let outcome = valid_index()
            .normalise_matrix(&mut headers, &mut rows, SUB)
            .unwrap();

        let expected = vec![
            "  \"Bottom seawater\" → Seawater, sub-matrix \"bottom\": 2 row(s)",
            "  \"sediment\" → Sediment, no sub-matrix: 1 row(s)",
            "  \"field data\" is not a sample in the Master data index: row(s) 5 left out",
        ];
        assert_eq!(outcome.lines(), expected);
    }
}

mod assign_stations {
    use super::{Cell, index, mapping_headers, matrix_rows, stations_headers, valid_index};
    use excel_core::master_index::{CampaignSource, MasterIndex, StationsAssigned};
    use excel_core::serde_json::{Map, Value, json};
    use excel_core::test_utils::Cell::{Empty, Number, Text};
    use std::collections::BTreeMap;

    const STATION: &str = "Station ID";
    const LABEL: &str = "Station Label *";
    const SPANISH: &str = "Spanish.xlsx";

    fn headers() -> Vec<String> {
        vec![
            "Sample Tag".to_string(),
            LABEL.to_string(),
            "Depth".to_string(),
        ]
    }

    fn row(number: usize, label: Value) -> (usize, Map<String, Value>) {
        let mut row = Map::new();
        row.insert("Sample Tag".to_string(), json!(format!("tag-{number}")));
        row.insert(LABEL.to_string(), label);
        (number, row)
    }

    /// The station of each row, by row number
    fn stations(rows: &[(usize, Map<String, Value>)]) -> Vec<(usize, Value)> {
        rows.iter()
            .map(|(n, r)| (*n, r.get(STATION).cloned().unwrap_or(json!("(absent)"))))
            .collect()
    }

    fn assign(
        index: &MasterIndex,
        file: &str,
        rows: &mut [(usize, Map<String, Value>)],
    ) -> StationsAssigned {
        index
            .assign_stations(
                file,
                &mut headers(),
                rows,
                STATION,
                CampaignSource::Stations,
            )
            .unwrap()
    }

    #[test]
    fn a_labelled_row_gets_the_station_with_that_label_whatever_its_capitals() {
        let mut rows = vec![
            row(2, json!("OBM_ST01")),
            row(3, json!(" st1 ")),
            row(500, json!("obm_st01")),
        ];

        let outcome = assign(&valid_index(), SPANISH, &mut rows);

        let expected = vec![(2, json!("ST01")), (3, json!("ST01")), (500, json!("ST01"))];
        assert_eq!(stations(&rows), expected);
        assert_eq!(outcome.by_label, 3);
        assert_eq!(outcome.by_row, 0);
        assert_eq!(outcome.campaigns, vec!["ESP25"]);
        assert_eq!(outcome.problem(), None);
    }

    #[test]
    fn the_station_column_goes_after_the_label() {
        let mut headers = headers();
        let mut rows = vec![row(2, json!("OBM_ST01"))];

        valid_index()
            .assign_stations(
                SPANISH,
                &mut headers,
                &mut rows,
                STATION,
                CampaignSource::Stations,
            )
            .unwrap();

        assert_eq!(headers, vec!["Sample Tag", LABEL, STATION, "Depth"]);
    }

    /// The label is kept as the template writes it
    #[test]
    fn the_label_is_kept_as_written() {
        let mut rows = vec![row(2, json!(" st1 "))];

        assign(&valid_index(), SPANISH, &mut rows);

        assert_eq!(rows[0].1.get(LABEL), Some(&json!(" st1 ")));
    }

    #[test]
    fn a_row_without_a_label_gets_the_station_of_its_row_in_station_mapping() {
        let mut rows = vec![
            row(2, json!("N/A")),
            row(20, Value::Null),
            row(37, json!(" n/a ")),
        ];

        let outcome = assign(&valid_index(), SPANISH, &mut rows);

        let expected = vec![(2, json!("ST01")), (20, json!("ST01")), (37, json!("ST01"))];
        assert_eq!(stations(&rows), expected);
        assert_eq!(outcome.by_row, 3);
        assert_eq!(outcome.by_label, 0);
    }

    /// For the new Sample code: the station of ESP25, not IBR26's ST01, whichever way it is found
    #[test]
    fn each_row_found_has_its_station_with_its_case_study_and_campaign() {
        let mut rows = vec![
            row(2, json!("OBM_ST01")),
            row(3, Value::Null),
            row(38, Value::Null),
        ];

        // IBR26's ST01 first, so that finding the station by its ID alone gets the wrong one
        let mut stations = super::stations_rows();
        stations.swap(1, 2);
        let index =
            MasterIndex::parse(&index(&matrix_rows(), &stations, &super::mapping_rows())).unwrap();

        let outcome = assign(&index, SPANISH, &mut rows);

        let found: Vec<(usize, &str, &str, Option<&str>)> = outcome
            .stations
            .iter()
            .map(|(n, s)| {
                (
                    *n,
                    s.id.as_str(),
                    s.case_study.as_str(),
                    s.campaign.as_deref(),
                )
            })
            .collect();
        let expected = vec![
            (2, "ST01", "C01", Some("ESP25")),
            (3, "ST01", "C01", Some("ESP25")),
        ];
        assert_eq!(found, expected);
    }

    #[test]
    fn a_mapped_station_the_stations_sheet_lacks_stops_the_run() {
        let mut mapping = super::mapping_rows();
        mapping.push(vec![
            Text("Spanish.xlsx"),
            Number(40.0),
            Number(41.0),
            Text("C01"),
            Text("ESP25"),
            Text("ST09"),
        ]);
        let index =
            MasterIndex::parse(&index(&matrix_rows(), &super::stations_rows(), &mapping)).unwrap();
        let mut rows = vec![
            row(40, Value::Null),
            row(41, json!("N/A")),
            row(2, Value::Null),
        ];

        let outcome = assign(&index, SPANISH, &mut rows);

        assert_eq!(
            stations(&rows),
            vec![(40, Value::Null), (41, Value::Null), (2, json!("ST01"))]
        );
        let expected = "The station of some rows was not found in the Master data index. Correct the rows or the index and try again:
  The Station mapping sheet gives station \"ST09\" (ESP25), which the Stations sheet does not have: row(s) 40-41";
        assert_eq!(outcome.problem().as_deref(), Some(expected));
    }

    /// Row 38 is mapped to no station; row 39 is not mapped
    #[test]
    fn a_row_without_a_label_or_a_mapped_station_has_none_and_stops_the_run() {
        let mut rows = vec![
            row(38, json!("N/A")),
            row(39, Value::Null),
            row(2, json!("N/A")),
        ];

        let outcome = assign(&valid_index(), SPANISH, &mut rows);

        assert_eq!(
            stations(&rows),
            vec![(38, Value::Null), (39, Value::Null), (2, json!("ST01"))]
        );
        assert_eq!(outcome.no_station, vec![38, 39]);
        let expected = "The station of some rows was not found in the Master data index. Correct the rows or the index and try again:
  No Station Label, and no station in the Station mapping sheet: row(s) 38-39";
        assert_eq!(outcome.problem().as_deref(), Some(expected));
    }

    /// "ST01" is a label of IBR26's ST01, not of any ESP25 station
    #[test]
    fn a_label_of_another_campaign_is_not_found_and_stops_the_run() {
        let mut rows = vec![
            row(2, json!("ST01")),
            row(3, json!("XX9")),
            row(4, json!("ST01")),
        ];

        let outcome = assign(&valid_index(), SPANISH, &mut rows);

        assert_eq!(
            stations(&rows),
            vec![(2, Value::Null), (3, Value::Null), (4, Value::Null)]
        );
        let label_not_found = BTreeMap::from([
            ("st01".to_string(), vec![2, 4]),
            ("xx9".to_string(), vec![3]),
        ]);
        assert_eq!(outcome.label_not_found, label_not_found);
        let expected = "The station of some rows was not found in the Master data index. Correct the rows or the index and try again:
  Station Label \"st01\" is not a label of any station of ESP25 in the Stations sheet: row(s) 2, 4
  Station Label \"xx9\" is not a label of any station of ESP25 in the Stations sheet: row(s) 3";
        assert_eq!(outcome.problem().as_deref(), Some(expected));
    }

    fn index_with(stations: Vec<Vec<Cell>>, mapping: Vec<Vec<Cell>>) -> MasterIndex {
        let mut station_rows = vec![stations_headers()];
        station_rows.extend(stations);
        let mut mapping_rows = vec![mapping_headers()];
        mapping_rows.extend(mapping);
        MasterIndex::parse(&index(&matrix_rows(), &station_rows, &mapping_rows)).unwrap()
    }

    #[test]
    fn a_label_of_two_stations_of_the_campaign_is_ambiguous_and_stops_the_run() {
        let index = index_with(
            vec![
                vec![
                    Text("ST01"),
                    Text("C01"),
                    Text("ESP25"),
                    Empty,
                    Text("OBM_ST01; Shared"),
                ],
                vec![
                    Text("ST02"),
                    Text("C01"),
                    Text("ESP25"),
                    Empty,
                    Text("OBM_ST02; shared"),
                ],
            ],
            vec![vec![
                Text(SPANISH),
                Number(2.0),
                Number(9.0),
                Text("C01"),
                Text("ESP25"),
                Text("ST01"),
            ]],
        );
        let mut rows = vec![row(2, json!("SHARED")), row(3, json!("OBM_ST02"))];

        let outcome = assign(&index, SPANISH, &mut rows);

        assert_eq!(stations(&rows), vec![(2, Value::Null), (3, json!("ST02"))]);
        assert_eq!(
            outcome.ambiguous,
            BTreeMap::from([("shared".to_string(), vec![2])])
        );
        assert!(outcome.problem().unwrap().contains(
            "Station Label \"shared\" is a label of more than one station of ESP25 in the Stations sheet: row(s) 2"
        ));
    }

    /// Arctic stations are numbered, and the cells may hold numbers
    #[test]
    fn a_numbered_label_is_found_whether_written_as_a_number_or_text() {
        let index = index_with(
            vec![vec![
                Number(2.0),
                Text("C03"),
                Text("ARC23"),
                Number(2.0),
                Number(2.0),
            ]],
            vec![vec![
                Text("Arctic.xlsx"),
                Number(2.0),
                Number(9.0),
                Text("C03"),
                Text("ARC23"),
                Number(2.0),
            ]],
        );
        let mut rows = vec![
            row(2, json!(2)),
            row(3, json!(2.0)),
            row(4, json!("2")),
            row(5, json!("2.0")),
        ];

        let outcome = assign(&index, "Arctic.xlsx", &mut rows);

        let expected = vec![
            (2, json!("2")),
            (3, json!("2")),
            (4, json!("2")),
            (5, json!("2")),
        ];
        assert_eq!(stations(&rows), expected);
        assert_eq!(outcome.by_label, 4);
    }

    /// A template with two campaigns, as the Arctic one: labels of both are found
    #[test]
    fn the_campaigns_are_those_of_the_templates_station_mapping_rows() {
        let index = index_with(
            vec![
                vec![Text("IS1"), Text("C03"), Text("ARC23"), Empty, Text("IS1")],
                vec![Text("109"), Text("C03"), Text("ARC24"), Empty, Text("109")],
                vec![
                    Text("SQI1"),
                    Text("C01"),
                    Text("ION25"),
                    Empty,
                    Text("SQI1"),
                ],
            ],
            vec![
                vec![
                    Text("Arctic.xlsx"),
                    Number(2.0),
                    Number(9.0),
                    Text("C03"),
                    Text("ARC23"),
                    Text("IS1"),
                ],
                vec![
                    Text("Arctic.xlsx"),
                    Number(10.0),
                    Number(19.0),
                    Text("C03"),
                    Text("ARC24"),
                    Text("109"),
                ],
                vec![
                    Text("Ionian.xlsx"),
                    Number(2.0),
                    Number(9.0),
                    Text("C01"),
                    Text("ION25"),
                    Text("SQI1"),
                ],
            ],
        );
        let mut rows = vec![
            row(2, json!("IS1")),
            row(10, json!("109")),
            row(11, json!("SQI1")),
        ];

        let outcome = assign(&index, "Arctic.xlsx", &mut rows);

        assert_eq!(outcome.campaigns, vec!["ARC23", "ARC24"]);
        assert_eq!(
            stations(&rows),
            vec![(2, json!("IS1")), (10, json!("109")), (11, Value::Null)]
        );
    }

    /// Two campaigns of one template, as the Arctic one, with the same station ID and label
    fn two_campaigns_index(labels: [&'static str; 2]) -> MasterIndex {
        index_with(
            vec![
                vec![
                    Text("ST01"),
                    Text("C03"),
                    Text("ARC23"),
                    Empty,
                    Text(labels[0]),
                ],
                vec![
                    Text("ST01"),
                    Text("C04"),
                    Text("ARC24"),
                    Empty,
                    Text("Other"),
                ],
                vec![
                    Text("ST02"),
                    Text("C04"),
                    Text("ARC24"),
                    Empty,
                    Text(labels[1]),
                ],
            ],
            vec![
                vec![
                    Text("Arctic.xlsx"),
                    Number(2.0),
                    Number(3.0),
                    Text("C03"),
                    Text("ARC23"),
                    Empty,
                ],
                vec![
                    Text("Arctic.xlsx"),
                    Number(4.0),
                    Number(5.0),
                    Text("C04"),
                    Text("ARC24"),
                    Empty,
                ],
            ],
        )
    }

    /// The station found, as "ID campaign case study", by row number
    fn found(outcome: &StationsAssigned) -> Vec<(usize, String)> {
        outcome
            .stations
            .iter()
            .map(|(n, s)| {
                let campaign = s.campaign.as_deref().unwrap_or("-");
                (*n, format!("{} {campaign} {}", s.id, s.case_study))
            })
            .collect()
    }

    #[test]
    fn a_labelled_row_gets_the_station_of_its_station_mapping_rows_campaign() {
        let index = index_with(
            vec![
                vec![
                    Text("ST01"),
                    Text("C03"),
                    Text("ARC23"),
                    Empty,
                    Text("St 1"),
                ],
                vec![
                    Text("ST01"),
                    Text("C04"),
                    Text("ARC24"),
                    Empty,
                    Text("St 1"),
                ],
            ],
            vec![
                vec![
                    Text("Arctic.xlsx"),
                    Number(2.0),
                    Number(3.0),
                    Text("C03"),
                    Text("ARC23"),
                    Empty,
                ],
                vec![
                    Text("Arctic.xlsx"),
                    Number(4.0),
                    Number(5.0),
                    Text("C04"),
                    Text("ARC24"),
                    Empty,
                ],
            ],
        );
        let mut rows = vec![row(2, json!("St 1")), row(5, json!("st 1"))];

        let outcome = assign(&index, "Arctic.xlsx", &mut rows);

        let expected = vec![
            (2, "ST01 ARC23 C03".to_string()),
            (5, "ST01 ARC24 C04".to_string()),
        ];
        assert_eq!(found(&outcome), expected);
        assert_eq!(outcome.problem(), None);
    }

    #[test]
    fn a_label_of_stations_of_two_campaigns_is_settled_by_the_rows_campaign() {
        let index = two_campaigns_index(["Shared", "shared"]);
        let mut rows = vec![row(3, json!("SHARED")), row(4, json!("Shared"))];

        let outcome = assign(&index, "Arctic.xlsx", &mut rows);

        let expected = vec![
            (3, "ST01 ARC23 C03".to_string()),
            (4, "ST02 ARC24 C04".to_string()),
        ];
        assert_eq!(found(&outcome), expected);
        assert_eq!(outcome.problem(), None);
    }

    /// Row 9 is in no Station mapping row, so it may be of either campaign
    #[test]
    fn a_label_of_stations_of_two_campaigns_is_ambiguous_on_a_row_of_no_campaign() {
        let index = two_campaigns_index(["Shared", "shared"]);
        let mut rows = vec![row(9, json!("Shared"))];

        let outcome = assign(&index, "Arctic.xlsx", &mut rows);

        assert_eq!(stations(&rows), vec![(9, Value::Null)]);
        assert_eq!(
            outcome.ambiguous,
            BTreeMap::from([("shared".to_string(), vec![9])])
        );
    }

    /// The label of ARC24's ST02 is not one of ARC23's stations
    #[test]
    fn a_label_of_the_other_campaign_of_the_template_is_not_found() {
        let index = two_campaigns_index(["Only23", "Only24"]);
        let mut rows = vec![row(2, json!("Only24")), row(9, json!("Only24"))];

        let outcome = assign(&index, "Arctic.xlsx", &mut rows);

        assert_eq!(found(&outcome), vec![(9, "ST02 ARC24 C04".to_string())]);
        assert_eq!(
            outcome.label_not_found,
            BTreeMap::from([("only24".to_string(), vec![2])])
        );
    }

    /// Biota sites of no campaign, as the split Biota files have them: rows 2-3 at BAL-01, row 4
    /// at PEL-01, in Station mapping rows without a campaign
    fn biota_index() -> MasterIndex {
        let station = |id: &'static str, name: &'static str| {
            vec![Text(id), Text("C01"), Empty, Text(name), Text(id)]
        };
        let mapped = |start: f64, end: f64, id: &'static str| {
            vec![
                Text("Biota.xlsx"),
                Number(start),
                Number(end),
                Text("C01"),
                Empty,
                Text(id),
            ]
        };
        index_with(
            vec![station("BAL-01", "Pantaleu"), station("PEL-01", "Linosa")],
            vec![mapped(2.0, 3.0, "BAL-01"), mapped(4.0, 4.0, "PEL-01")],
        )
    }

    fn assign_by_columns(
        index: &MasterIndex,
        file: &str,
        rows: &mut [(usize, Map<String, Value>)],
    ) -> Result<StationsAssigned, String> {
        index.assign_stations(file, &mut headers(), rows, STATION, CampaignSource::Columns)
    }

    /// The Biota labels are place names, and one place ("Peniche") may be several stations
    #[test]
    fn with_columns_each_row_gets_its_station_mapping_rows_station_whatever_its_label() {
        let mut rows = vec![
            row(2, json!("Pantaleu")),
            row(3, Value::Null),
            row(4, json!("BAL-01")),
        ];

        let outcome = assign_by_columns(&biota_index(), "Biota.xlsx", &mut rows).unwrap();

        let expected = vec![
            (2, json!("BAL-01")),
            (3, json!("BAL-01")),
            (4, json!("PEL-01")),
        ];
        assert_eq!(stations(&rows), expected);
        assert_eq!((outcome.by_label, outcome.by_row), (0, 3));
        assert_eq!(outcome.problem(), None);
    }

    #[test]
    fn with_columns_the_run_log_line_names_no_campaign() {
        let mut rows = vec![row(2, json!("Pantaleu")), row(4, json!("Linosa"))];

        let outcome = assign_by_columns(&biota_index(), "Biota.xlsx", &mut rows).unwrap();

        let expected =
            "✅ Station found for 2 row(s): 0 by Station Label, 2 by Station mapping row";
        assert_eq!(outcome.line(), expected);
    }

    #[test]
    fn with_columns_a_row_station_mapping_does_not_give_stops_the_run() {
        let mut rows = vec![row(2, json!("Pantaleu")), row(9, json!("Pantaleu"))];

        let outcome = assign_by_columns(&biota_index(), "Biota.xlsx", &mut rows).unwrap();

        assert_eq!(
            stations(&rows),
            vec![(2, json!("BAL-01")), (9, Value::Null)]
        );
        assert_eq!(outcome.no_station, vec![9]);
        let expected = "The station of some rows was not found in the Master data index. Correct the rows or the index and try again:
  No Station Label, and no station in the Station mapping sheet: row(s) 9";
        assert_eq!(outcome.problem().as_deref(), Some(expected));
    }

    #[test]
    fn with_columns_a_mapped_station_the_stations_sheet_lacks_stops_the_run() {
        let index = index_with(
            vec![],
            vec![vec![
                Text("Biota.xlsx"),
                Number(2.0),
                Number(2.0),
                Text("C01"),
                Empty,
                Text("BIO-C01-BAL-01"),
            ]],
        );
        let mut rows = vec![row(2, json!("BIO-C01-BAL-01"))];

        let outcome = assign_by_columns(&index, "Biota.xlsx", &mut rows).unwrap();

        assert_eq!(
            outcome.not_in_stations,
            BTreeMap::from([("\"BIO-C01-BAL-01\" (no campaign)".to_string(), vec![2])])
        );
    }

    #[test]
    fn with_columns_a_file_station_mapping_does_not_name_is_refused() {
        let mut rows = vec![row(2, json!("Pantaleu"))];

        let refused = assign_by_columns(&biota_index(), "Other.xlsx", &mut rows);

        let expected = "The Station mapping sheet of the Master data index has no row for \"Other.xlsx\", so its stations are unknown. Check the file name in its source_file column.";
        assert_eq!(refused, Err(expected.to_string()));
    }

    /// Biota templates: their stations have no campaign, which the new Sample code needs
    #[test]
    fn a_file_whose_station_mapping_rows_have_no_campaign_is_refused() {
        let index = index_with(
            vec![vec![
                Text("BAL-01"),
                Text("C01"),
                Empty,
                Empty,
                Text("BAL-01"),
            ]],
            vec![vec![
                Text("Biota.xlsx"),
                Number(2.0),
                Number(9.0),
                Text("C01"),
                Empty,
                Text("BAL-01"),
            ]],
        );
        let mut rows = vec![row(2, json!("BAL-01"))];

        let refused = index.assign_stations(
            "Biota.xlsx",
            &mut headers(),
            &mut rows,
            STATION,
            CampaignSource::Stations,
        );

        let expected = "The Station mapping rows of \"Biota.xlsx\" in the Master data index have no campaign_code, so its rows cannot be given a Sample code. Fill in the campaign and try again.";
        assert_eq!(refused, Err(expected.to_string()));
    }

    /// The data dictionary may mark it required
    #[test]
    fn a_station_column_already_in_the_sheet_with_a_required_marker_is_filled_in() {
        let mut headers = headers();
        headers.push(format!("{STATION}*"));
        let mut rows = vec![row(2, json!("OBM_ST01"))];

        valid_index()
            .assign_stations(
                SPANISH,
                &mut headers,
                &mut rows,
                STATION,
                CampaignSource::Stations,
            )
            .unwrap();

        let marked = format!("{STATION}*");
        assert_eq!(headers, vec!["Sample Tag", LABEL, "Depth", &marked]);
        assert_eq!(rows[0].1.get(&marked), Some(&json!("ST01")));
        assert_eq!(rows[0].1.get(STATION), None);
    }

    #[test]
    fn the_run_log_line_says_how_each_station_was_found() {
        let mut rows = vec![
            row(2, json!("OBM_ST01")),
            row(3, json!("N/A")),
            row(4, json!("N/A")),
        ];

        let outcome = assign(&valid_index(), SPANISH, &mut rows);

        let expected = "✅ Station found for 3 row(s) (campaign(s) ESP25): 1 by Station Label, 2 by Station mapping row";
        assert_eq!(outcome.line(), expected);
    }

    #[test]
    fn a_sheet_without_a_station_label_column_is_refused() {
        let mut headers = vec!["Sample Tag".to_string()];

        let refused = valid_index().assign_stations(
            SPANISH,
            &mut headers,
            &mut [],
            STATION,
            CampaignSource::Stations,
        );

        let expected = "The sheet has no \"Station Label\" column, needed to find its stations in the Master data index.";
        assert_eq!(refused, Err(expected.to_string()));
    }

    #[test]
    fn a_file_station_mapping_does_not_name_is_refused() {
        let mut rows = vec![row(2, json!("OBM_ST01"))];

        let refused = valid_index().assign_stations(
            "Spanish 10.xlsx",
            &mut headers(),
            &mut rows,
            STATION,
            CampaignSource::Stations,
        );

        let expected = "The Station mapping sheet of the Master data index has no row for \"Spanish 10.xlsx\", so its campaign is unknown. Check the file name in its source_file column.";
        assert_eq!(refused, Err(expected.to_string()));
    }

    /// The rows of a template of two campaigns, as the Arctic one: rows 2-3 of ARC23 and 4-5 of
    /// ARC24, and row 9 with a label of no station
    type Rows = Vec<(usize, Map<String, Value>)>;

    fn two_campaign_rows() -> (StationsAssigned, Rows) {
        let index = two_campaigns_index(["Only23", "Only24"]);
        let mut rows = vec![
            row(2, json!("Only23")),
            row(3, json!("Only23")),
            row(4, json!("Only24")),
            row(5, json!("Only24")),
            row(9, json!("Nowhere")),
        ];
        let outcome = assign(&index, "Arctic.xlsx", &mut rows);
        (outcome, rows)
    }

    fn numbers(rows: &[(usize, Map<String, Value>)]) -> Vec<usize> {
        rows.iter().map(|(n, _)| *n).collect()
    }

    /// Each campaign has a dataset of its own; a row whose station is not found is kept, as it
    /// stops the run
    #[test]
    fn the_rows_of_the_campaign_given_are_kept_and_the_others_left_out() {
        let (stations, mut rows) = two_campaign_rows();

        let kept = stations.keep_campaign(&mut rows, Some("ARC24")).unwrap();

        assert_eq!(numbers(&rows), vec![4, 5, 9]);
        assert_eq!(
            kept.left_out,
            BTreeMap::from([("ARC23".to_string(), vec![2, 3])])
        );
        let expected = "  Rows of campaign ARC23 left out, as only ARC24 is imported: row(s) 2-3";
        assert_eq!(kept.lines(), vec![expected.to_string()]);
    }

    /// Without it, all the campaigns' rows would go into the one dataset
    #[test]
    fn a_template_of_two_campaigns_without_a_campaign_given_is_refused() {
        let (stations, mut rows) = two_campaign_rows();

        let refused = stations.keep_campaign(&mut rows, None);

        let expected = "The sheet holds the rows of campaigns ARC23, ARC24, and each campaign has a dataset of its own. Give --campaign with the campaign of the dataset and try again.";
        assert_eq!(refused.map(|k| k.left_out), Err(expected.to_string()));
        assert_eq!(numbers(&rows), vec![2, 3, 4, 5, 9]);
    }

    #[test]
    fn a_campaign_the_template_does_not_have_is_refused() {
        let (stations, mut rows) = two_campaign_rows();

        let refused = stations.keep_campaign(&mut rows, Some("ESP25"));

        let expected = "--campaign ESP25 is not a campaign of the sheet, whose Station mapping rows give ARC23, ARC24.";
        assert_eq!(refused.map(|k| k.left_out), Err(expected.to_string()));
        assert_eq!(numbers(&rows), vec![2, 3, 4, 5, 9]);
    }

    #[test]
    fn a_template_of_one_campaign_keeps_every_row_with_or_without_it_given() {
        for campaign in [None, Some("ESP25")] {
            let mut rows = vec![row(2, json!("OBM_ST01")), row(3, json!("N/A"))];
            let stations = assign(&valid_index(), SPANISH, &mut rows);

            let kept = stations.keep_campaign(&mut rows, campaign).unwrap();

            assert_eq!(numbers(&rows), vec![2, 3], "{campaign:?}");
            assert_eq!(kept.left_out, BTreeMap::new(), "{campaign:?}");
            assert_eq!(kept.lines(), Vec::<String>::new(), "{campaign:?}");
        }
    }
}

mod sea_mapping {
    use super::*;
    use excel_core::master_index::SeaMapping;

    pub(crate) fn sea_rows() -> Vec<Vec<Cell>> {
        vec![
            vec![Text("Code"), Text("Sea name"), Text("MSFD code")],
            vec![Text("BLS"), Text("Balearic Sea"), Text("MWE")],
            vec![Text("CAD"), Text("Gulf of Cádiz"), Text("ABI")],
        ]
    }

    fn index_with_seas(seas: &[Vec<Cell>]) -> Vec<u8> {
        test_workbook_with_sheets(&[
            ("Matrix mapping", &matrix_rows()),
            ("Stations", &stations_rows()),
            ("Station mapping", &mapping_rows()),
            ("Sea mapping", seas),
        ])
    }

    fn with_sea_row(row: Vec<Cell>) -> Vec<u8> {
        let mut seas = sea_rows();
        seas.push(row);
        index_with_seas(&seas)
    }

    #[test]
    fn seas_are_read_and_found_ignoring_capitals_and_surrounding_spaces() {
        let index = MasterIndex::parse(&index_with_seas(&sea_rows())).unwrap();

        let seas = index.seas().unwrap();
        assert_eq!(seas.code("Balearic Sea"), Some("BLS"));
        assert_eq!(seas.code("  gulf of cádiz "), Some("CAD"));
        assert_eq!(seas.code("Gulf of Cadiz"), None);
        let expected = "Master data index: 3 Sample matrix value(s), 4 station(s), 2 Station mapping row(s), 2 sea(s)";
        assert_eq!(index.summary(), expected);
    }

    #[test]
    fn an_index_without_the_sheet_has_no_seas() {
        assert_eq!(valid_index().seas(), None);
    }

    #[test]
    fn a_sea_written_twice_with_the_same_code_is_one_entry() {
        let index = MasterIndex::parse(&with_sea_row(vec![
            Text("BLS"),
            Text("balearic sea"),
            Empty,
        ]))
        .unwrap();
        assert_eq!(index.seas().map(SeaMapping::len), Some(2));
    }

    #[test]
    fn a_sea_given_two_codes_is_refused() {
        let problems = refused(&with_sea_row(vec![
            Text("BAL"),
            Text("Balearic sea"),
            Empty,
        ]));
        let expected = "Sea mapping!A4: the sea \"Balearic sea\" is given the codes \"BLS\" and \"BAL\" (capitals and surrounding spaces are ignored).";
        assert_eq!(problems, vec![expected.to_string()]);
    }

    #[test]
    fn a_code_that_is_not_capital_letters_and_digits_is_refused() {
        let problems = refused(&with_sea_row(vec![
            Text("Lig"),
            Text("Ligurian Sea"),
            Empty,
        ]));
        let expected = "Sea mapping!A4: the sea code \"Lig\" is not capital letters and digits.";
        assert_eq!(problems, vec![expected.to_string()]);
    }

    #[test]
    fn a_row_without_code_or_name_is_refused() {
        let problems = refused(&with_sea_row(vec![
            Empty,
            Text("Ligurian Sea"),
            Text("MWE"),
        ]));
        assert_eq!(
            problems,
            vec!["Sea mapping!A4 (Code) is blank.".to_string()]
        );
        let problems = refused(&with_sea_row(vec![Text("LIG"), Empty, Text("MWE")]));
        assert_eq!(
            problems,
            vec!["Sea mapping!B4 (Sea name) is blank.".to_string()]
        );
    }

    #[test]
    fn a_sheet_without_its_columns_is_refused() {
        let problems = refused(&index_with_seas(&[vec![Text("Code"), Text("Name")]]));
        let expected = "Sea mapping: the column(s) \"Sea name\" are missing.";
        assert_eq!(problems, vec![expected.to_string()]);
    }

    #[test]
    fn a_mapping_from_pairs_is_refused_as_the_sheet_is() {
        assert_eq!(
            SeaMapping::new([("Balearic Sea", "BLS")])
                .map(|s| s.code("balearic sea").map(String::from)),
            Ok(Some("BLS".to_string()))
        );
        let refused = SeaMapping::new([("Balearic Sea", "BLS"), ("Balearic Sea", "BAL")]);
        assert!(refused.is_err());
    }
}
