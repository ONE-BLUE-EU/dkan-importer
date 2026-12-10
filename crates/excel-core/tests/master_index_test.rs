//! Reading the Master data index from its workbook: what it holds, and every way it is refused.

use excel_core::master_index::{
    IndexRefused, MappedRows, MasterIndex, Matrix, MatrixEntry, Station,
};
use excel_core::test_utils::Cell::{self, Empty, Error, Number, Text};
use excel_core::test_utils::test_workbook_with_sheets;

fn matrix_headers() -> Vec<Cell> {
    vec![
        Text("Sample matrix"),
        Text("matrix"),
        Text("matrix_code"),
        Text("submatrix"),
    ]
}

fn stations_headers() -> Vec<Cell> {
    vec![
        Text("station_id"),
        Text("case_study_code"),
        Text("campaign_code"),
        Text("station_name"),
        Text("source_station_labels"),
    ]
}

fn mapping_headers() -> Vec<Cell> {
    vec![
        Text("source_file"),
        Text("row_start"),
        Text("row_end"),
        Text("case_study_code"),
        Text("campaign_code"),
        Text("station_id"),
    ]
}

fn matrix_rows() -> Vec<Vec<Cell>> {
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

fn stations_rows() -> Vec<Vec<Cell>> {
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

fn mapping_rows() -> Vec<Vec<Cell>> {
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

fn index(matrix: &[Vec<Cell>], stations: &[Vec<Cell>], mapping: &[Vec<Cell>]) -> Vec<u8> {
    test_workbook_with_sheets(&[
        ("Case studies index", &[vec![Text("Case study")]]),
        ("Matrix mapping", matrix),
        ("Stations", stations),
        ("Station mapping", mapping),
    ])
}

fn valid_index() -> MasterIndex {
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
        let expected = MatrixNormalised {
            normalised,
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

    /// Whether a matrix is required is the data dictionary's to say
    #[test]
    fn a_blank_matrix_is_kept_as_it_is() {
        let mut headers = headers();
        let mut rows = vec![row(2, "A", Value::Null), row(3, "B", json!("  "))];

        let outcome = valid_index()
            .normalise_matrix(&mut headers, &mut rows, SUB)
            .unwrap();

        let expected = vec![
            (2, json!("A"), Value::Null, Value::Null),
            (3, json!("B"), json!("  "), Value::Null),
        ];
        assert_eq!(kept(&rows), expected);
        assert_eq!(outcome, MatrixNormalised::default());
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
