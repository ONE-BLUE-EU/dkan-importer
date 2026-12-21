//! The new Sample code: the parent samples and their numbers.

use excel_core::master_index::{CAMPAIGN_CODE_COLUMN, CASE_STUDY_COLUMN, CampaignSource, Station};
use excel_core::sample_code::{
    CodeColumns, LargestNumbers, Places, SampleCodes, assign_sample_codes, key_text,
};
use excel_core::serde_json::{Map, Value, json};
use std::collections::BTreeMap;

const SUB: &str = "Sub matrix";
const SOURCE: &str = "Source Sample Code";
const COLUMNS: CodeColumns<'static> = CodeColumns {
    sample_code: "Sample Code",
    sample_tag: "Sample Tag",
    source_sample_code: SOURCE,
    sub_matrix: SUB,
};

/// The rows' stations, their case study and campaign the stations'
fn at(stations: &BTreeMap<usize, Station>) -> Places<'_> {
    Places::Stations {
        stations,
        campaigns: CampaignSource::Stations,
    }
}

/// No numbers to continue after
fn fresh() -> LargestNumbers {
    LargestNumbers::new()
}

fn station(id: &str, campaign: Option<&str>) -> Station {
    Station {
        id: id.to_string(),
        case_study: "C01".to_string(),
        campaign: campaign.map(String::from),
        labels: Vec::new(),
    }
}

fn headers() -> Vec<String> {
    [
        "Sample Code",
        "Sample Tag",
        "Date of sampling start",
        "Latitude",
        "Longitude",
        "Depth (m)",
        "Sample matrix*",
        SUB,
    ]
    .iter()
    .map(|h| h.to_string())
    .collect()
}

/// A row with these cells; the date and position are the same for every row
fn row(number: usize, code: Value, tag: &str, depth: f64) -> (usize, Map<String, Value>) {
    let mut row = Map::new();
    row.insert("Sample Code".to_string(), code);
    row.insert("Sample Tag".to_string(), json!(tag));
    row.insert("Date of sampling start".to_string(), json!("2025-07-25"));
    row.insert("Latitude".to_string(), json!("41 23.670 N"));
    row.insert("Longitude".to_string(), json!("002 15.727 E"));
    row.insert("Depth (m)".to_string(), json!(depth));
    row.insert(SUB.to_string(), Value::Null);
    (number, row)
}

type Rows = Vec<(usize, Map<String, Value>)>;

/// Every row a seawater sample of ESP25's ST01
fn seawater_at_st01(rows: &Rows) -> (BTreeMap<usize, String>, BTreeMap<usize, Station>) {
    let numbers = rows.iter().map(|(n, _)| *n);
    (
        numbers.clone().map(|n| (n, "SW".to_string())).collect(),
        numbers
            .map(|n| (n, station("ST01", Some("ESP25"))))
            .collect(),
    )
}

/// Give `rows` their codes as seawater samples of ESP25's ST01
fn assign(rows: &mut Rows) -> SampleCodes {
    let (matrix_codes, stations) = seawater_at_st01(rows);
    assign_with(rows, &matrix_codes, &stations)
}

fn assign_with(
    rows: &mut Rows,
    matrix_codes: &BTreeMap<usize, String>,
    stations: &BTreeMap<usize, Station>,
) -> SampleCodes {
    assign_sample_codes(
        &mut headers(),
        rows,
        matrix_codes,
        at(stations),
        COLUMNS,
        &fresh(),
    )
    .unwrap()
}

/// The given column of each row, by row number
fn cells(rows: &Rows, column: &str) -> Vec<(usize, Value)> {
    rows.iter()
        .map(|(n, r)| (*n, r.get(column).cloned().unwrap_or(json!("(absent)"))))
        .collect()
}

fn codes(rows: &Rows) -> Vec<(usize, Value)> {
    cells(rows, "Sample Code")
}

fn code(number: u32) -> Value {
    json!(format!("ONE-BLUE_C01_ESP25_ST01_SW_{number:06}"))
}

#[test]
fn rows_sharing_a_sample_code_are_one_parent_whatever_their_depth() {
    let mut rows = vec![
        row(2, json!("OBM_ST01_45863"), "B1", 5.0),
        row(3, json!("OBM_ST01_45863"), "B2", 20.0),
    ];

    let outcome = assign(&mut rows);

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, code(1))]);
    assert_eq!(outcome.parents, 1);
    assert_eq!(outcome.problem(), None);
}

#[test]
fn rows_with_different_codes_but_the_same_place_time_and_depth_are_one_parent() {
    let mut rows = vec![
        row(2, json!("ST01-S_PFAS-A"), "S-PFAS-A", 5.0),
        row(3, json!("ST01-S_CHEM-A"), "S-CHEM-A", 5.0),
        row(4, json!("ST01-B_PFAS-A"), "B-PFAS-A", 47.6),
        row(5, json!("ST01-B_CHEM-A"), "B-CHEM-A", 47.6),
    ];

    let outcome = assign(&mut rows);

    let expected = vec![(2, code(1)), (3, code(1)), (4, code(2)), (5, code(2))];
    assert_eq!(codes(&rows), expected);
    assert_eq!((outcome.rows, outcome.parents), (4, 2));
}

/// Surface and bottom samples are apart when the sub-matrix says so, whatever the depth
#[test]
fn a_different_sub_matrix_is_another_parent() {
    let mut rows = vec![row(2, json!("A"), "A", 5.0), row(3, json!("B"), "B", 5.0)];
    rows[1].1.insert(SUB.to_string(), json!("bottom"));

    assign(&mut rows);

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, code(2))]);
}

/// As in the Irish Sea and Aegean templates, which record no depth
#[test]
fn a_blank_parent_field_matches_a_blank_one_only() {
    let mut rows = vec![
        row(2, json!("A"), "A", 5.0),
        row(3, json!("B"), "B", 5.0),
        row(4, json!("C"), "C", 5.0),
    ];
    rows[0].1.insert("Depth (m)".to_string(), Value::Null);
    rows[1].1.insert("Depth (m)".to_string(), json!(" "));

    let outcome = assign(&mut rows);

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, code(1)), (4, code(2))]);
    assert_eq!(outcome.parents, 2);
}

/// Rows with no latitude, longitude and depth, such as the samples of an on-board experiment, say
/// nothing about where they were taken: matching blanks would merge different samples into one
fn unplaced(mut row: (usize, Map<String, Value>)) -> (usize, Map<String, Value>) {
    for field in ["Latitude", "Longitude", "Depth (m)"] {
        row.1.insert(field.to_string(), Value::Null);
    }
    row
}

#[test]
fn rows_with_no_position_and_no_depth_are_not_joined_by_place() {
    let mut rows = vec![
        unplaced(row(2, json!("EXP-LSK1"), "EXP_T01_LSK1", 5.0)),
        unplaced(row(3, json!("EXP-OSC2"), "EXP_T08_OSC2", 5.0)),
        row(4, json!("ST-A"), "ST-A", 5.0),
        row(5, json!("ST-B"), "ST-B", 5.0),
    ];
    // Only the depth known: still a place, still joined by it
    for field in ["Latitude", "Longitude"] {
        rows[2].1.insert(field.to_string(), Value::Null);
        rows[3].1.insert(field.to_string(), Value::Null);
    }

    let outcome = assign(&mut rows);

    assert_eq!(
        codes(&rows),
        vec![(2, code(1)), (3, code(2)), (4, code(3)), (5, code(3))]
    );
    assert_eq!(outcome.parents, 3);
}

/// Rule 1 still holds for them
#[test]
fn rows_with_no_position_and_no_depth_sharing_a_sample_code_are_one_parent() {
    let mut rows = vec![
        unplaced(row(2, json!("EXP-A"), "EXP_1", 5.0)),
        unplaced(row(3, json!("EXP-A"), "EXP_2", 5.0)),
    ];

    assign(&mut rows);

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, code(1))]);
}

/// The same template code still makes one parent, whatever is blank
#[test]
fn rows_sharing_a_sample_code_are_one_parent_whatever_is_blank() {
    let mut rows = vec![row(2, json!("A"), "A1", 5.0), row(3, json!("A"), "A2", 5.0)];
    rows[0].1.insert("Depth (m)".to_string(), Value::Null);

    assign(&mut rows);

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, code(1))]);
}

#[test]
fn rows_without_a_sample_code_are_each_a_parent() {
    let mut rows = vec![
        row(2, Value::Null, "OB1-BW-SPE-ANT-1", 5.0),
        row(3, json!(" "), "OB1-BW-SPE-ANT-2", 5.0),
        row(4, json!("X"), "X1", 5.0),
    ];

    let outcome = assign(&mut rows);

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, code(2)), (4, code(3))]);
    assert_eq!(outcome.parents, 3);
}

/// With the Sample Tag, it is what results are matched to the row by
#[test]
fn the_templates_sample_code_is_kept_in_its_own_column_after_the_code() {
    let mut headers = headers();
    let mut rows = vec![
        row(2, json!(" OBM_ST01_1 "), "A", 5.0),
        row(3, Value::Null, "B", 5.0),
        row(4, json!(24019001.0), "C", 5.0),
    ];
    let (matrix_codes, stations) = seawater_at_st01(&rows);

    assign_sample_codes(
        &mut headers,
        &mut rows,
        &matrix_codes,
        at(&stations),
        COLUMNS,
        &fresh(),
    )
    .unwrap();

    let expected = vec![
        (2, json!("OBM_ST01_1")),
        (3, Value::Null),
        (4, json!("24019001")),
    ];
    assert_eq!(cells(&rows, SOURCE), expected);
    assert_eq!(headers.get(1).map(String::as_str), Some(SOURCE));
}

#[test]
fn whole_numbers_are_kept_without_decimals_and_text_as_written() {
    let cases = [
        ("24019001.0", "24019001"),
        (" 7 ", "7"),
        ("1.5", "1.5"),
        ("ST01-S", "ST01-S"),
        ("12", "12"),
    ];
    for (text, expected) in cases {
        assert_eq!(key_text(text), expected, "{text}");
    }
}

/// The number is unique among the codes of one prefix
#[test]
fn each_station_and_matrix_is_numbered_on_its_own() {
    let mut rows = vec![
        row(2, json!("A"), "A", 5.0),
        row(3, json!("B"), "B", 5.0),
        row(4, json!("C"), "C", 5.0),
    ];
    let (mut matrix_codes, mut stations) = seawater_at_st01(&rows);
    stations.insert(3, station("ST02", Some("ESP25")));
    matrix_codes.insert(4, "SED".to_string());

    assign_with(&mut rows, &matrix_codes, &stations);

    let expected = vec![
        (2, code(1)),
        (3, json!("ONE-BLUE_C01_ESP25_ST02_SW_000001")),
        (4, json!("ONE-BLUE_C01_ESP25_ST01_SED_000001")),
    ];
    assert_eq!(codes(&rows), expected);
}

/// The codes come from the sheet alone
#[test]
fn the_same_sheet_always_gives_the_same_codes() {
    let sheet = || {
        vec![
            row(2, json!("A"), "A", 5.0),
            row(3, json!("B"), "B", 47.6),
            row(4, Value::Null, "C", 5.0),
            row(5, json!("A"), "A2", 9.0),
        ]
    };
    let mut first = sheet();
    assign(&mut first);
    let mut second = sheet();

    assign(&mut second);

    assert_eq!(codes(&second), codes(&first));
    assert_eq!(
        codes(&first),
        vec![(2, code(1)), (3, code(2)), (4, code(3)), (5, code(1))]
    );
}

/// A corrected sheet is imported again with its results, so its numbers may move
#[test]
fn a_row_added_above_others_renumbers_the_later_parents_of_its_prefix_only() {
    let mut rows = vec![
        row(2, json!("NEW"), "NEW", 99.0),
        row(3, json!("A"), "A", 5.0),
        row(4, json!("C"), "C", 5.0),
    ];
    let (matrix_codes, mut stations) = seawater_at_st01(&rows);
    stations.insert(4, station("ST02", Some("ESP25")));

    assign_with(&mut rows, &matrix_codes, &stations);

    let expected = vec![
        (2, code(1)),
        (3, code(2)),
        (4, json!("ONE-BLUE_C01_ESP25_ST02_SW_000001")),
    ];
    assert_eq!(codes(&rows), expected);
}

#[test]
fn rows_without_a_matrix_code_or_station_are_left_as_they_are() {
    let mut rows = vec![row(2, json!("A"), "A", 5.0), row(3, json!("B"), "B", 5.0)];
    let (mut matrix_codes, stations) = seawater_at_st01(&rows);
    matrix_codes.remove(&3);

    let outcome = assign_with(&mut rows, &matrix_codes, &stations);

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, json!("B"))]);
    assert_eq!(outcome.rows, 1);
}

#[test]
fn a_shared_code_on_two_stations_stops_the_run_and_changes_nothing() {
    let mut rows = vec![row(2, json!("A"), "A1", 5.0), row(3, json!("A"), "A2", 5.0)];
    let before = rows.clone();
    let (matrix_codes, mut stations) = seawater_at_st01(&rows);
    stations.insert(3, station("ST02", Some("ESP25")));

    let outcome = assign_with(&mut rows, &matrix_codes, &stations);

    let expected = "Some rows cannot be given a Sample code. Correct the rows or the Master data index and try again:
  These rows share a Sample Code, so they are one parent sample, but they have different stations or matrices: row(s) 2-3";
    assert_eq!(outcome.problem().as_deref(), Some(expected));
    assert_eq!(rows, before);
}

#[test]
fn a_row_without_tag_or_code_stops_the_run_and_changes_nothing() {
    let mut rows = vec![row(2, Value::Null, "", 5.0), row(3, json!("A"), "A", 5.0)];
    let before = rows.clone();

    let outcome = assign(&mut rows);

    let expected =
        "No Sample Tag and no Sample Code, so results could not be matched to the row: row(s) 2";
    assert_eq!(outcome.problems, vec![expected.to_string()]);
    assert_eq!(rows, before);
}

/// Biota sites have no campaign, and the code needs one
#[test]
fn a_station_without_a_campaign_stops_the_run() {
    let mut rows = vec![row(2, json!("A"), "A", 5.0)];
    let (matrix_codes, mut stations) = seawater_at_st01(&rows);
    stations.insert(2, station("BAL-01", None));

    let outcome = assign_with(&mut rows, &matrix_codes, &stations);

    let expected = "The station has no campaign in the Stations sheet: row(s) 2";
    assert_eq!(outcome.problems, vec![expected.to_string()]);
}

#[test]
fn a_sheet_without_a_sample_code_or_tag_column_is_refused() {
    for missing in ["Sample Code", "Sample Tag"] {
        let mut headers: Vec<String> = headers().into_iter().filter(|h| h != missing).collect();
        let mut rows = vec![row(2, json!("A"), "A", 5.0)];
        let (matrix_codes, stations) = seawater_at_st01(&rows);

        let refused = assign_sample_codes(
            &mut headers,
            &mut rows,
            &matrix_codes,
            at(&stations),
            COLUMNS,
            &fresh(),
        );

        let expected = format!(
            "The sheet has no \"{missing}\" column, needed to give the rows their new Sample code."
        );
        assert_eq!(refused, Err(expected));
    }
}

/// Without them, rows with different Sample Codes would be told apart by station and matrix
/// only
#[test]
fn a_sheet_without_a_column_telling_parents_apart_is_refused() {
    let mut headers: Vec<String> = headers()
        .into_iter()
        .filter(|h| h != "Latitude" && h != "Depth (m)")
        .collect();
    headers.push("Depth".to_string());
    let mut rows = vec![row(2, json!("A"), "A", 5.0)];
    let before = rows.clone();
    let (matrix_codes, stations) = seawater_at_st01(&rows);

    let refused = assign_sample_codes(
        &mut headers,
        &mut rows,
        &matrix_codes,
        at(&stations),
        COLUMNS,
        &fresh(),
    );

    let expected = "The sheet has no \"Latitude\", \"Depth (m)\" column(s), needed to tell apart the parent samples of rows with different Sample Codes.";
    assert_eq!(refused, Err(expected.to_string()));
    assert_eq!(rows, before);
}

/// The data dictionary may mark them required
#[test]
fn the_sub_matrix_and_source_columns_are_found_whatever_their_required_marker() {
    let sub = format!("{SUB}*");
    let source = format!("{SOURCE}*");
    let mut headers: Vec<String> = headers().into_iter().filter(|h| h != SUB).collect();
    headers.push(sub.clone());
    headers.push(source.clone());
    let mut rows = vec![row(2, json!("A"), "A", 5.0), row(3, json!("B"), "B", 5.0)];
    for (_, cells) in &mut rows {
        cells.remove(SUB);
    }
    rows[1].1.insert(sub.clone(), json!("bottom"));
    let (matrix_codes, stations) = seawater_at_st01(&rows);

    assign_sample_codes(
        &mut headers,
        &mut rows,
        &matrix_codes,
        at(&stations),
        COLUMNS,
        &fresh(),
    )
    .unwrap();

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, code(2))]);
    assert_eq!(
        cells(&rows, &source),
        vec![(2, json!("A")), (3, json!("B"))]
    );
    assert!(!headers.iter().any(|h| h == SOURCE));
    assert!(rows.iter().all(|(_, r)| !r.contains_key(SOURCE)));
}

#[test]
fn the_log_line_counts_rows_and_parents() {
    let outcome = SampleCodes {
        rows: 4,
        parents: 3,
        ..SampleCodes::default()
    };

    assert_eq!(
        outcome.line(),
        "✅ Sample code given to 4 row(s), in 3 parent sample(s)"
    );
}

mod from_columns {
    use super::*;

    /// The rows' stations, their case study and campaign the rows' own cells
    fn by_columns(stations: &BTreeMap<usize, Station>) -> Places<'_> {
        Places::Stations {
            stations,
            campaigns: CampaignSource::Columns,
        }
    }

    /// The sheet's columns, with "Case study" and "Campaign code"
    fn headers_with_columns() -> Vec<String> {
        let mut headers = headers();
        headers.push(CASE_STUDY_COLUMN.to_string());
        headers.push(CAMPAIGN_CODE_COLUMN.to_string());
        headers
    }

    /// `row` of that case study and campaign
    fn of(
        mut row: (usize, Map<String, Value>),
        case_study: Value,
        campaign: Value,
    ) -> (usize, Map<String, Value>) {
        row.1.insert(CASE_STUDY_COLUMN.to_string(), case_study);
        row.1.insert(CAMPAIGN_CODE_COLUMN.to_string(), campaign);
        row
    }

    /// Every row a biota sample of BAL-01, a site of case study C01 and of no campaign
    fn biota_at_bal01(rows: &Rows) -> (BTreeMap<usize, String>, BTreeMap<usize, Station>) {
        let numbers = rows.iter().map(|(n, _)| *n);
        (
            numbers.clone().map(|n| (n, "BIO".to_string())).collect(),
            numbers.map(|n| (n, station("BAL-01", None))).collect(),
        )
    }

    fn assign_by_columns(rows: &mut Rows) -> SampleCodes {
        let (matrix_codes, stations) = biota_at_bal01(rows);
        assign_sample_codes(
            &mut headers_with_columns(),
            rows,
            &matrix_codes,
            by_columns(&stations),
            COLUMNS,
            &fresh(),
        )
        .unwrap()
    }

    /// As the Iberian Biota file, whose rows are of IBR25 and IBR26; the same place, date and
    /// depth, but another campaign, is another parent
    #[test]
    fn each_rows_case_study_and_campaign_come_from_its_own_cells() {
        let mut rows = vec![
            of(row(2, json!("A"), "A", 5.0), json!("C01"), json!("IBR25")),
            of(row(3, json!("B"), "B", 5.0), json!("C01"), json!("IBR26")),
            of(row(4, json!("C"), "C", 7.0), json!("C01"), json!("IBR25")),
        ];

        let outcome = assign_by_columns(&mut rows);

        let expected = vec![
            (2, json!("ONE-BLUE_C01_IBR25_BAL-01_BIO_000001")),
            (3, json!("ONE-BLUE_C01_IBR26_BAL-01_BIO_000001")),
            (4, json!("ONE-BLUE_C01_IBR25_BAL-01_BIO_000002")),
        ];
        assert_eq!(codes(&rows), expected);
        assert_eq!((outcome.rows, outcome.parents), (3, 3));
        assert_eq!(outcome.problem(), None);
    }

    /// Without the option, the columns are not read: the code is the station's campaign's
    #[test]
    fn without_the_option_the_columns_are_ignored() {
        let mut rows = vec![of(
            row(2, json!("A"), "A", 5.0),
            json!("C09"),
            json!("XYZ99"),
        )];
        let (matrix_codes, stations) = seawater_at_st01(&rows);

        assign_sample_codes(
            &mut headers_with_columns(),
            &mut rows,
            &matrix_codes,
            at(&stations),
            COLUMNS,
            &fresh(),
        )
        .unwrap();

        assert_eq!(codes(&rows), vec![(2, code(1))]);
    }

    #[test]
    fn a_row_without_a_case_study_or_campaign_code_stops_the_run_and_changes_nothing() {
        let mut rows = vec![
            of(row(2, json!("A"), "A", 5.0), json!("C01"), Value::Null),
            of(row(3, json!("B"), "B", 5.0), json!(" "), json!("IBR25")),
            of(row(4, json!("C"), "C", 5.0), json!("C01"), json!("IBR25")),
        ];
        let before = rows.clone();

        let outcome = assign_by_columns(&mut rows);

        let expected = "No Case study or no Campaign code: row(s) 2-3";
        assert_eq!(outcome.problems, vec![expected.to_string()]);
        assert_eq!(rows, before);
    }

    /// The code's parts are joined by "_" and "-" is in station IDs, so neither may be in them
    #[test]
    fn a_case_study_or_campaign_code_of_other_than_letters_and_digits_stops_the_run() {
        let mut rows = vec![
            of(row(2, json!("A"), "A", 5.0), json!("C01"), json!("IBR_25")),
            of(row(3, json!("B"), "B", 5.0), json!("C-01"), json!("IBR25")),
            of(row(4, json!("C"), "C", 5.0), json!("C01"), json!("IBR 25")),
            of(row(5, json!("D"), "D", 5.0), json!("C01"), json!("IBR25")),
        ];
        let before = rows.clone();

        let outcome = assign_by_columns(&mut rows);

        let expected = "The Case study or Campaign code is not letters and digits only: row(s) 2-4";
        assert_eq!(outcome.problems, vec![expected.to_string()]);
        assert_eq!(rows, before);
    }

    #[test]
    fn a_case_study_other_than_the_stations_stops_the_run() {
        let mut rows = vec![
            of(row(2, json!("A"), "A", 5.0), json!("C02"), json!("IBR25")),
            of(row(3, json!("B"), "B", 5.0), json!("C01"), json!("IBR25")),
        ];

        let outcome = assign_by_columns(&mut rows);

        let expected =
            "The Case study is not that of the row's station in the Stations sheet: row(s) 2";
        assert_eq!(outcome.problems, vec![expected.to_string()]);
    }

    /// The template's columns are found whatever their required marker
    #[test]
    fn the_columns_are_found_whatever_their_required_marker() {
        let mut headers = headers();
        headers.push(format!("{CASE_STUDY_COLUMN}*"));
        headers.push(format!("{CAMPAIGN_CODE_COLUMN} *"));
        let mut rows = vec![row(2, json!("A"), "A", 5.0)];
        rows[0]
            .1
            .insert(format!("{CASE_STUDY_COLUMN}*"), json!("C01"));
        rows[0]
            .1
            .insert(format!("{CAMPAIGN_CODE_COLUMN} *"), json!("MED24"));
        let (matrix_codes, stations) = biota_at_bal01(&rows);

        assign_sample_codes(
            &mut headers,
            &mut rows,
            &matrix_codes,
            by_columns(&stations),
            COLUMNS,
            &fresh(),
        )
        .unwrap();

        assert_eq!(
            codes(&rows),
            vec![(2, json!("ONE-BLUE_C01_MED24_BAL-01_BIO_000001"))]
        );
    }

    #[test]
    fn a_sheet_without_either_column_is_refused() {
        for missing in [CASE_STUDY_COLUMN, CAMPAIGN_CODE_COLUMN] {
            let mut headers: Vec<String> = headers_with_columns()
                .into_iter()
                .filter(|h| h != missing)
                .collect();
            let mut rows = vec![of(
                row(2, json!("A"), "A", 5.0),
                json!("C01"),
                json!("IBR25"),
            )];
            let (matrix_codes, stations) = biota_at_bal01(&rows);

            let refused = assign_sample_codes(
                &mut headers,
                &mut rows,
                &matrix_codes,
                by_columns(&stations),
                COLUMNS,
                &fresh(),
            );

            let expected = format!(
                "The sheet has no \"{missing}\" column, needed to give the rows their new Sample code."
            );
            assert_eq!(refused, Err(expected));
        }
    }
}

mod from_seas {
    use super::*;
    use excel_core::master_index::SeaMapping;
    use excel_core::sample_code::SEA_COLUMN;

    fn seas() -> SeaMapping {
        SeaMapping::new([
            ("Balearic Sea", "BLS"),
            ("Aegean Sea", "AEG"),
            ("North Adriatic", "NAD"),
        ])
        .unwrap()
    }

    /// The sheet's columns, with "Case study" and "Name of sea*"
    fn headers_with_seas() -> Vec<String> {
        let mut headers = headers();
        headers.push(CASE_STUDY_COLUMN.to_string());
        headers.push(format!("{SEA_COLUMN}*"));
        headers
    }

    /// `row` of that case study, sea and Date of sampling start
    fn of(
        mut row: (usize, Map<String, Value>),
        case_study: Value,
        sea: Value,
        date: &str,
    ) -> (usize, Map<String, Value>) {
        row.1.insert(CASE_STUDY_COLUMN.to_string(), case_study);
        row.1.insert(format!("{SEA_COLUMN}*"), sea);
        row.1
            .insert("Date of sampling start".to_string(), json!(date));
        row
    }

    /// Every row a biota sample
    fn biota(rows: &Rows) -> BTreeMap<usize, String> {
        rows.iter().map(|(n, _)| (*n, "BIO".to_string())).collect()
    }

    fn assign_after(rows: &mut Rows, after: &LargestNumbers) -> SampleCodes {
        let seas = seas();
        let matrix_codes = biota(rows);
        assign_sample_codes(
            &mut headers_with_seas(),
            rows,
            &matrix_codes,
            Places::Seas(&seas),
            COLUMNS,
            after,
        )
        .unwrap()
    }

    fn assign_by_seas(rows: &mut Rows) -> SampleCodes {
        assign_after(rows, &fresh())
    }

    /// As the Biota files: no station, the place is the sea and the year
    #[test]
    fn the_code_is_the_case_study_the_seas_code_and_the_year() {
        let mut rows = vec![
            of(
                row(2, json!("A"), "A", 5.0),
                json!("C01"),
                json!("Balearic Sea"),
                "2024-07-04 00:00:00",
            ),
            of(
                row(3, json!("B"), "B", 5.0),
                json!("C01"),
                json!("Balearic Sea"),
                "2025-07-04 00:00:00",
            ),
            of(
                row(4, json!("C"), "C", 5.0),
                json!("C02"),
                json!(" aegean sea "),
                "2025-07-04",
            ),
            of(
                row(5, json!("D"), "D", 7.0),
                json!("C01"),
                json!("Balearic Sea"),
                "2024-07-04 00:00:00",
            ),
        ];

        let outcome = assign_by_seas(&mut rows);

        let expected = vec![
            (2, json!("ONE-BLUE_C01_BLS24_BIO_000001")),
            (3, json!("ONE-BLUE_C01_BLS25_BIO_000001")),
            (4, json!("ONE-BLUE_C02_AEG25_BIO_000001")),
            (5, json!("ONE-BLUE_C01_BLS24_BIO_000002")),
        ];
        assert_eq!(codes(&rows), expected);
        assert_eq!((outcome.rows, outcome.parents), (4, 4));
        assert_eq!(outcome.problem(), None);
        let largest = LargestNumbers::from([
            ("ONE-BLUE_C01_BLS24_BIO".to_string(), 2),
            ("ONE-BLUE_C01_BLS25_BIO".to_string(), 1),
            ("ONE-BLUE_C02_AEG25_BIO".to_string(), 1),
        ]);
        assert_eq!(outcome.largest, largest);
    }

    /// Another workbook's codes share the prefix: the numbers go on after its
    #[test]
    fn numbering_continues_after_the_numbers_given() {
        let mut rows = vec![
            of(
                row(2, json!("A"), "A", 5.0),
                json!("C01"),
                json!("Balearic Sea"),
                "2024-07-04",
            ),
            of(
                row(3, json!("B"), "B", 5.0),
                json!("C01"),
                json!("Aegean Sea"),
                "2024-07-04",
            ),
        ];
        let after = LargestNumbers::from([
            ("ONE-BLUE_C01_BLS24_BIO".to_string(), 45),
            ("ONE-BLUE_C01_SIC24_BIO".to_string(), 30),
        ]);

        let outcome = assign_after(&mut rows, &after);

        let expected = vec![
            (2, json!("ONE-BLUE_C01_BLS24_BIO_000046")),
            (3, json!("ONE-BLUE_C01_AEG24_BIO_000001")),
        ];
        assert_eq!(codes(&rows), expected);
        let largest = LargestNumbers::from([
            ("ONE-BLUE_C01_AEG24_BIO".to_string(), 1),
            ("ONE-BLUE_C01_BLS24_BIO".to_string(), 46),
            ("ONE-BLUE_C01_SIC24_BIO".to_string(), 30),
        ]);
        assert_eq!(outcome.largest, largest);
    }

    /// The same numbers continue a station's codes too
    #[test]
    fn numbering_after_works_for_stations_too() {
        let mut rows = vec![row(2, json!("A"), "A", 5.0)];
        let (matrix_codes, stations) = seawater_at_st01(&rows);
        let after = LargestNumbers::from([("ONE-BLUE_C01_ESP25_ST01_SW".to_string(), 9)]);

        assign_sample_codes(
            &mut headers(),
            &mut rows,
            &matrix_codes,
            at(&stations),
            COLUMNS,
            &after,
        )
        .unwrap();

        assert_eq!(codes(&rows), vec![(2, code(10))]);
    }

    /// A same Sample Code is one parent in a case study only, whatever its sea
    #[test]
    fn rows_sharing_a_sample_code_in_two_seas_stop_the_run() {
        let mut rows = vec![
            of(
                row(2, json!("X1"), "A", 5.0),
                json!("C01"),
                json!("Balearic Sea"),
                "2024-07-04",
            ),
            of(
                row(3, json!("X1"), "B", 5.0),
                json!("C01"),
                json!("Aegean Sea"),
                "2024-07-04",
            ),
            of(
                row(4, json!("X1"), "C", 5.0),
                json!("C02"),
                json!("Aegean Sea"),
                "2024-07-04",
            ),
        ];
        let before = rows.clone();

        let outcome = assign_by_seas(&mut rows);

        let expected = "These rows share a Sample Code, so they are one parent sample, but they have different case studies, seas, years or matrices: row(s) 2-3";
        assert_eq!(outcome.problems, vec![expected.to_string()]);
        assert_eq!(rows, before);
        assert_eq!(outcome.largest, LargestNumbers::new());
    }

    #[test]
    fn every_row_that_cannot_be_given_a_code_is_named() {
        let mut rows = vec![
            of(
                row(2, json!("A"), "A", 5.0),
                Value::Null,
                json!("Balearic Sea"),
                "2024-07-04",
            ),
            of(
                row(3, json!("B"), "B", 5.0),
                json!("C 01"),
                json!("Balearic Sea"),
                "2024-07-04",
            ),
            of(
                row(4, json!("C"), "C", 5.0),
                json!("C01"),
                json!("  "),
                "2024-07-04",
            ),
            of(
                row(5, json!("D"), "D", 5.0),
                json!("C01"),
                json!("Adriatic Sea"),
                "2024-07-04",
            ),
            of(
                row(6, json!("E"), "E", 5.0),
                json!("C01"),
                json!("Adriatic Sea"),
                "2024-07-04",
            ),
            of(
                row(7, json!("F"), "F", 5.0),
                json!("C01"),
                json!("Balearic Sea"),
                "04/07/2024",
            ),
            of(
                row(8, json!("G"), "G", 5.0),
                json!("C01"),
                json!("Balearic Sea"),
                "2024-07-04",
            ),
        ];
        let before = rows.clone();

        let outcome = assign_by_seas(&mut rows);

        let expected = vec![
            "No Case study: row(s) 2".to_string(),
            "The Case study is not letters and digits only: row(s) 3".to_string(),
            "No Name of sea: row(s) 4".to_string(),
            "The Name of sea \"Adriatic Sea\" is not in the Sea mapping of the Master data index: row(s) 5-6".to_string(),
            "The Date of sampling start does not begin with a year: row(s) 7".to_string(),
        ];
        assert_eq!(outcome.problems, expected);
        assert_eq!(rows, before);
    }

    #[test]
    fn a_sheet_without_case_study_or_sea_column_is_refused() {
        let seas = seas();
        for missing in [CASE_STUDY_COLUMN, SEA_COLUMN] {
            let mut headers: Vec<String> = headers_with_seas()
                .into_iter()
                .filter(|h| h.trim_end_matches('*') != missing)
                .collect();
            let mut rows = vec![of(
                row(2, json!("A"), "A", 5.0),
                json!("C01"),
                json!("Balearic Sea"),
                "2024-07-04",
            )];
            let matrix_codes = biota(&rows);

            let refused = assign_sample_codes(
                &mut headers,
                &mut rows,
                &matrix_codes,
                Places::Seas(&seas),
                COLUMNS,
                &fresh(),
            );

            let expected = format!(
                "The sheet has no \"{missing}\" column, needed to give the rows their new Sample code."
            );
            assert_eq!(refused, Err(expected));
        }
    }

    /// As the Biota files: each row with its own Sample Code is an organism of its own, even
    /// caught at the same place and time (rule 2 is for seawater sub-samples); the same Sample
    /// Code is still one sample
    #[test]
    fn rows_with_different_sample_codes_at_the_same_place_and_date_are_different_parents() {
        let mut rows = vec![
            of(
                row(2, json!("BAL01"), "BAL01", 5.0),
                json!("C01"),
                json!("Balearic Sea"),
                "2024-09-25",
            ),
            of(
                row(3, json!("BAL02"), "BAL02", 5.0),
                json!("C01"),
                json!("Balearic Sea"),
                "2024-09-25",
            ),
            of(
                row(4, json!("BAL02"), "BAL02b", 5.0),
                json!("C01"),
                json!("Balearic Sea"),
                "2024-09-25",
            ),
        ];

        let outcome = assign_by_seas(&mut rows);

        let expected = vec![
            (2, json!("ONE-BLUE_C01_BLS24_BIO_000001")),
            (3, json!("ONE-BLUE_C01_BLS24_BIO_000002")),
            (4, json!("ONE-BLUE_C01_BLS24_BIO_000002")),
        ];
        assert_eq!(codes(&rows), expected);
        assert_eq!((outcome.rows, outcome.parents), (3, 2));
    }

    /// Rows whose matrix the index says is not a sample get no code
    #[test]
    fn a_row_without_matrix_code_gets_no_code() {
        let mut rows = vec![
            of(
                row(2, json!("A"), "A", 5.0),
                json!("C01"),
                json!("Balearic Sea"),
                "2024-07-04",
            ),
            of(
                row(3, json!("B"), "B", 5.0),
                json!("C01"),
                json!("Balearic Sea"),
                "2024-07-04",
            ),
        ];
        let seas = seas();
        let matrix_codes = BTreeMap::from([(3, "BIO".to_string())]);

        let outcome = assign_sample_codes(
            &mut headers_with_seas(),
            &mut rows,
            &matrix_codes,
            Places::Seas(&seas),
            COLUMNS,
            &fresh(),
        )
        .unwrap();

        assert_eq!(
            codes(&rows),
            vec![(2, json!("A")), (3, json!("ONE-BLUE_C01_BLS24_BIO_000001"))]
        );
        assert_eq!(outcome.rows, 1);
    }
}

/// The new codes of a sheet that points to its samples by their template Sample Code
mod from_samples_csv {
    use excel_core::sample_code::{SampleCodeMap, recode_sample_codes};
    use excel_core::serde_json::{Map, Value, json};

    const CSV: &[u8] = b"sample_code,source_sample_code
ONE-BLUE_C01_BLS24_BIO_000001,OLD-1
ONE-BLUE_C01_BLS24_BIO_000001,OLD-1
ONE-BLUE_C01_BLS24_BIO_000002,24019001
";

    fn map() -> SampleCodeMap {
        SampleCodeMap::from_csv(CSV, "source_sample_code").unwrap()
    }

    fn rows(codes: &[Value]) -> Vec<(usize, Map<String, Value>)> {
        codes
            .iter()
            .zip(2..)
            .map(|(code, number)| {
                let mut row = Map::new();
                row.insert("Sample Code*".to_string(), code.clone());
                row.insert("Taxa group".to_string(), json!("Fish"));
                (number, row)
            })
            .collect()
    }

    fn headers() -> Vec<String> {
        vec!["Sample Code*".to_string(), "Taxa group".to_string()]
    }

    #[test]
    fn each_template_code_has_one_new_code() {
        let map = map();

        assert_eq!(map.len(), 2);
        assert_eq!(map.code("OLD-1"), Some("ONE-BLUE_C01_BLS24_BIO_000001"));
        assert_eq!(
            map.code(" 24019001.0 "),
            Some("ONE-BLUE_C01_BLS24_BIO_000002")
        );
        assert_eq!(map.code("OLD-3"), None);
    }

    #[test]
    fn csv_files_that_cannot_give_one_code_per_template_code_are_refused() {
        let cases: [(&[u8], &str); 5] = [
            (
                b"sample_code,source_sample_code\nA,OLD-1\nB,OLD-1\n",
                "The Samples CSV file gives the source_sample_code \"OLD-1\" two Sample codes: \"A\" and \"B\".",
            ),
            (
                b"sample_code,source_sample_code\n,OLD-1\n",
                "The Samples CSV file gives no Sample code to the source_sample_code \"OLD-1\".",
            ),
            (
                b"sample_code,source_sample_code\nA,\n",
                "The Samples CSV file has no row with a source_sample_code.",
            ),
            (
                b"source_sample_code\nOLD-1\n",
                "The Samples CSV file has no \"sample_code\" column.",
            ),
            (
                b"sample_code\nA\n",
                "The Samples CSV file has no \"source_sample_code\" column.",
            ),
        ];
        for (csv, expected) in cases {
            assert_eq!(
                SampleCodeMap::from_csv(csv, "source_sample_code"),
                Err(expected.to_string()),
                "{}",
                String::from_utf8_lossy(csv)
            );
        }
    }

    #[test]
    fn rows_take_the_new_code_and_keep_the_template_one_next_to_it() {
        let mut headers = headers();
        let mut rows = rows(&[json!("OLD-1"), json!(24019001.0)]);

        let given = recode_sample_codes(
            &mut headers,
            &mut rows,
            &map(),
            "Sample Code",
            "Source Sample Code",
        );

        assert_eq!(given, Ok(2));
        let expected_headers = ["Sample Code*", "Source Sample Code", "Taxa group"];
        assert_eq!(headers, expected_headers);
        let codes: Vec<(&Value, &Value)> = rows
            .iter()
            .map(|(_, row)| (&row["Sample Code*"], &row["Source Sample Code"]))
            .collect();
        let (first, second) = (
            json!("ONE-BLUE_C01_BLS24_BIO_000001"),
            json!("ONE-BLUE_C01_BLS24_BIO_000002"),
        );
        let (old_first, old_second) = (json!("OLD-1"), json!("24019001"));
        assert_eq!(codes, vec![(&first, &old_first), (&second, &old_second)]);
    }

    /// A refusal names every row, and changes no row and no header
    #[test]
    fn rows_without_a_code_of_the_csv_file_are_refused_and_nothing_changes() {
        let mut headers = headers();
        let mut rows = rows(&[json!("OLD-1"), json!("OLD-9"), Value::Null, json!("OLD-9")]);
        let before = (headers.clone(), rows.clone());

        let given = recode_sample_codes(
            &mut headers,
            &mut rows,
            &map(),
            "Sample Code",
            "Source Sample Code",
        );

        let expected = "These rows cannot be given their new Sample code:
The Sample Code \"OLD-9\" is not in the Samples CSV file: row(s) 3, 5
No Sample Code: row(s) 4";
        assert_eq!(given, Err(expected.to_string()));
        assert_eq!((headers, rows), before);
    }

    #[test]
    fn a_sheet_without_the_sample_code_column_is_refused() {
        let mut headers = vec!["Taxa group".to_string()];
        let mut rows = Vec::new();

        let given = recode_sample_codes(
            &mut headers,
            &mut rows,
            &map(),
            "Sample Code",
            "Source Sample Code",
        );

        let expected = "The sheet has no \"Sample Code\" column, needed to give the rows their new Sample code.";
        assert_eq!(given, Err(expected.to_string()));
    }
}
