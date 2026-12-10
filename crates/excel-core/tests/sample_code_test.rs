//! The new Sample code: its form, the codes kept from the published distribution, the parent
//! samples and their numbers.

use excel_core::master_index::Station;
use excel_core::sample_code::{
    CodeColumns, Publication, Registry, RegistryKey, SampleCode, SampleCodes, assign_sample_codes,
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
/// The header of a published Sample distribution, columns named as in the data dictionary
const PUBLISHED_HEADER: &str = "sample_code,source_sample_code,sample_tag\n";

fn key(tag: &str, code: &str) -> RegistryKey {
    RegistryKey {
        sample_tag: tag.to_string(),
        source_sample_code: code.to_string(),
    }
}

/// The registry of one published distribution with `rows` under [`PUBLISHED_HEADER`]
fn published(rows: &str) -> Registry {
    let mut registry = Registry::default();
    let csv = format!("{PUBLISHED_HEADER}{rows}");
    let publication = registry
        .add_published("sample.csv", csv.as_bytes())
        .unwrap();
    assert!(matches!(publication, Publication::Numbered { .. }));
    registry
}

mod sample_codes_parse {
    use super::*;

    #[test]
    fn a_code_the_importer_gives_is_read_with_its_prefix_and_number() {
        let code = SampleCode::parse("ONE-BLUE_C01_ESP25_ST01_SW_000042").unwrap();

        assert_eq!(code.prefix(), "ONE-BLUE_C01_ESP25_ST01_SW");
        assert_eq!(code.number(), 42);
        assert_eq!(code.to_string(), "ONE-BLUE_C01_ESP25_ST01_SW_000042");
    }

    #[test]
    fn a_station_may_hold_underscores() {
        let code = SampleCode::parse("ONE-BLUE_C05_TYR25_MAR_PIS_W006_SW_000001").unwrap();

        assert_eq!(code.prefix(), "ONE-BLUE_C05_TYR25_MAR_PIS_W006_SW");
    }

    #[test]
    fn anything_else_is_not_a_code() {
        let refused = [
            "",
            "ONE-BLUE_ICM_MedSP_seawater_ST01-S_PFAS-A",
            "ONE-BLUE_C01_ESP25_ST01_SW_42",
            "ONE-BLUE_C01_ESP25_ST01_SW_0000042",
            "ONE-BLUE_C01_ESP25_ST01_SW_000000",
            "ONE-BLUE_C01_ESP25_SW_000001",
            "ONE-BLUE_C01__ST01_SW_000001",
            "ONE-BLUE_C01_ESP25_ST01 _SW_000001",
            "TWO-BLUE_C01_ESP25_ST01_SW_000001",
            "ONE-BLUE_C01_ESP25_ST01_SW_00000a",
        ];
        for code in refused {
            assert_eq!(SampleCode::parse(code), None, "{code}");
        }
    }
}

mod published_distributions {
    use super::*;

    #[test]
    fn each_rows_code_is_read() {
        let registry = published(
            "ONE-BLUE_C01_ESP25_ST01_SW_000001,C1,T1\nONE-BLUE_C01_ESP25_ST01_SW_000001,C1,T2\nONE-BLUE_C01_ESP25_ST01_SW_000002,,T3\n",
        );

        let code = |tag, source| registry.code(&key(tag, source)).map(ToString::to_string);
        assert_eq!(
            code("T2", "C1").as_deref(),
            Some("ONE-BLUE_C01_ESP25_ST01_SW_000001")
        );
        assert_eq!(
            code("T3", "").as_deref(),
            Some("ONE-BLUE_C01_ESP25_ST01_SW_000002")
        );
        assert_eq!(code("T3", "C1"), None);
        assert_eq!(registry.parents(), 2);
    }

    #[test]
    fn the_number_of_rows_read_is_given() {
        let mut registry = Registry::default();
        let csv = format!("{PUBLISHED_HEADER}ONE-BLUE_C01_ESP25_ST01_SW_000001,C1,T1\n");

        let publication = registry.add_published("sample.csv", csv.as_bytes());

        assert_eq!(publication, Ok(Publication::Numbered { rows: 1 }));
    }

    /// Imported before the Master data index was used
    #[test]
    fn a_distribution_without_source_sample_codes_has_no_codes_to_keep() {
        let mut registry = Registry::default();
        let csv = "sample_code,sample_tag\nONE-BLUE_ICM_MedSP_seawater_ST01,T1\n";

        let publication = registry.add_published("sample.csv", csv.as_bytes());

        assert_eq!(publication, Ok(Publication::NotNumbered));
        assert_eq!(registry, Registry::default());
    }

    /// Excel stores codes such as 24019001 as numbers
    #[test]
    fn whole_numbers_are_compared_without_decimals() {
        let registry = published("ONE-BLUE_C03_ARC24_2_SW_000001,24019001.0, 7 \n");

        assert!(registry.code(&key("7", "24019001")).is_some());
    }

    #[test]
    fn source_sample_codes_without_tags_or_codes_are_refused() {
        let mut registry = Registry::default();

        let refused =
            registry.add_published("sample.csv", b"source_sample_code,sample_tag\nC1,T1\n");

        let expected = "The published Sample distribution \"sample.csv\" cannot be used to keep its Sample codes:
  it has the column source_sample_code but not both sample_tag and sample_code";
        assert_eq!(refused, Err(expected.to_string()));
    }

    #[test]
    fn every_bad_row_is_listed_and_nothing_is_kept() {
        let mut registry = Registry::default();
        let csv = format!(
            "{PUBLISHED_HEADER}ONE-BLUE_C01_ESP25_ST01_SW_000001,C1,T1\nONE-BLUE_C01_ESP25_ST01_SW_000001,,\nOBM_ST01_45863,C3,T3\nONE-BLUE_C01_ESP25_ST01_SW_000002,C1,T1\n"
        );

        let refused = registry.add_published("sample.csv", csv.as_bytes());

        let expected = "The published Sample distribution \"sample.csv\" cannot be used to keep its Sample codes:
  line 3: no Sample Tag and no source Sample Code
  line 4: \"OBM_ST01_45863\" is not a Sample code the importer gives
  line 5: Sample Tag \"T1\" with source Sample Code \"C1\" has the codes ONE-BLUE_C01_ESP25_ST01_SW_000001 and ONE-BLUE_C01_ESP25_ST01_SW_000002";
        assert_eq!(refused, Err(expected.to_string()));
        assert_eq!(registry, Registry::default());
    }

    #[test]
    fn a_row_with_another_code_in_a_file_read_before_is_refused() {
        let mut registry = published("ONE-BLUE_C01_ESP25_ST01_SW_000001,C1,T1\n");
        let csv = format!("{PUBLISHED_HEADER}ONE-BLUE_C01_ESP25_ST01_SW_000009,C1,T1\n");

        let refused = registry
            .add_published("other.csv", csv.as_bytes())
            .unwrap_err();

        assert!(
            refused.ends_with(
                "has the codes ONE-BLUE_C01_ESP25_ST01_SW_000001 and ONE-BLUE_C01_ESP25_ST01_SW_000009"
            ),
            "{refused}"
        );
    }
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
fn assign(rows: &mut Rows, registry: &Registry) -> SampleCodes {
    let (matrix_codes, stations) = seawater_at_st01(rows);
    assign_with(rows, &matrix_codes, &stations, registry)
}

fn assign_with(
    rows: &mut Rows,
    matrix_codes: &BTreeMap<usize, String>,
    stations: &BTreeMap<usize, Station>,
    registry: &Registry,
) -> SampleCodes {
    assign_sample_codes(
        &mut headers(),
        rows,
        matrix_codes,
        stations,
        COLUMNS,
        registry,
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

/// The registry DKAN gives once `rows` are uploaded
fn publish(rows: &Rows) -> Registry {
    let text = |row: &Map<String, Value>, column: &str| match row.get(column) {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    };
    let lines: String = rows
        .iter()
        .map(|(_, r)| {
            format!(
                "{},{},{}\n",
                text(r, "Sample Code"),
                text(r, SOURCE),
                text(r, "Sample Tag")
            )
        })
        .collect();
    published(&lines)
}

#[test]
fn rows_sharing_a_sample_code_are_one_parent_whatever_their_depth() {
    let mut rows = vec![
        row(2, json!("OBM_ST01_45863"), "B1", 5.0),
        row(3, json!("OBM_ST01_45863"), "B2", 20.0),
    ];

    let outcome = assign(&mut rows, &Registry::default());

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

    let outcome = assign(&mut rows, &Registry::default());

    let expected = vec![(2, code(1)), (3, code(1)), (4, code(2)), (5, code(2))];
    assert_eq!(codes(&rows), expected);
    assert_eq!((outcome.rows, outcome.parents, outcome.kept), (4, 2, 0));
}

/// Surface and bottom samples are apart when the sub-matrix says so, whatever the depth
#[test]
fn a_different_sub_matrix_is_another_parent() {
    let mut rows = vec![row(2, json!("A"), "A", 5.0), row(3, json!("B"), "B", 5.0)];
    rows[1].1.insert(SUB.to_string(), json!("bottom"));

    assign(&mut rows, &Registry::default());

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, code(2))]);
}

#[test]
fn rows_without_a_sample_code_are_each_a_parent() {
    let mut rows = vec![
        row(2, Value::Null, "OB1-BW-SPE-ANT-1", 5.0),
        row(3, json!(" "), "OB1-BW-SPE-ANT-2", 5.0),
        row(4, json!("X"), "X1", 5.0),
    ];

    let outcome = assign(&mut rows, &Registry::default());

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, code(2)), (4, code(3))]);
    assert_eq!(outcome.parents, 3);
}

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
        &stations,
        COLUMNS,
        &Registry::default(),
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

    assign_with(&mut rows, &matrix_codes, &stations, &Registry::default());

    let expected = vec![
        (2, code(1)),
        (3, json!("ONE-BLUE_C01_ESP25_ST02_SW_000001")),
        (4, json!("ONE-BLUE_C01_ESP25_ST01_SED_000001")),
    ];
    assert_eq!(codes(&rows), expected);
}

#[test]
fn a_parent_keeps_its_published_code_and_new_ones_follow_the_largest_of_its_prefix() {
    // ST02's larger number does not count for ST01
    let registry = published(
        "ONE-BLUE_C01_ESP25_ST01_SW_000003,ST01-S_CHEM-A,S-CHEM-A\nONE-BLUE_C01_ESP25_ST02_SW_000009,X,X\n",
    );
    let mut rows = vec![
        row(2, json!("ST01-S_PFAS-A"), "S-PFAS-A", 5.0),
        row(3, json!("ST01-S_CHEM-A"), "S-CHEM-A", 5.0),
        row(4, json!("ST01-B_PFAS-A"), "B-PFAS-A", 47.6),
    ];

    let outcome = assign(&mut rows, &registry);

    assert_eq!(codes(&rows), vec![(2, code(3)), (3, code(3)), (4, code(4))]);
    assert_eq!((outcome.parents, outcome.kept), (2, 1));
    assert_eq!(outcome.changed, Vec::<String>::new());
}

/// Imported again, the same rows get the same codes
#[test]
fn importing_again_gives_the_same_codes() {
    let sheet = || {
        vec![
            row(2, json!("A"), "A", 5.0),
            row(3, json!("B"), "B", 47.6),
            row(4, Value::Null, "C", 5.0),
            row(5, json!("A"), "A2", 9.0),
        ]
    };
    let mut first = sheet();
    assign(&mut first, &Registry::default());
    let mut second = sheet();

    let outcome = assign(&mut second, &publish(&first));

    assert_eq!(codes(&second), codes(&first));
    assert_eq!((outcome.parents, outcome.kept), (3, 3));
    assert_eq!(outcome.notes(), Vec::<String>::new());
}

#[test]
fn a_new_row_in_a_template_imported_again_gets_a_new_number() {
    let mut first = vec![row(2, json!("A"), "A", 5.0), row(3, json!("B"), "B", 47.6)];
    assign(&mut first, &Registry::default());
    let mut second = vec![
        row(2, json!("N"), "N", 99.0),
        row(3, json!("A"), "A", 5.0),
        row(4, json!("B"), "B", 47.6),
    ];

    let outcome = assign(&mut second, &publish(&first));

    assert_eq!(
        codes(&second),
        vec![(2, code(3)), (3, code(1)), (4, code(2))]
    );
    assert_eq!((outcome.parents, outcome.kept), (3, 2));
}

#[test]
fn a_parent_whose_station_changed_gets_a_code_of_its_new_station() {
    let registry = published("ONE-BLUE_C01_ESP25_ST01_SW_000001,A,A\n");
    let mut rows = vec![row(2, json!("A"), "A", 5.0)];
    let (matrix_codes, mut stations) = seawater_at_st01(&rows);
    stations.insert(2, station("ST02", Some("ESP25")));

    let outcome = assign_with(&mut rows, &matrix_codes, &stations, &registry);

    assert_eq!(
        codes(&rows),
        vec![(2, json!("ONE-BLUE_C01_ESP25_ST02_SW_000001"))]
    );
    let expected = "ONE-BLUE_C01_ESP25_ST01_SW_000001 → ONE-BLUE_C01_ESP25_ST02_SW_000001: the parent's station or matrix changed: row(s) 2";
    assert_eq!(outcome.changed, vec![expected.to_string()]);
    assert_eq!(outcome.withdrawn, Vec::<String>::new());
}

#[test]
fn a_parent_whose_rows_had_several_codes_keeps_the_smallest() {
    let registry =
        published("ONE-BLUE_C01_ESP25_ST01_SW_000002,A,A\nONE-BLUE_C01_ESP25_ST01_SW_000001,B,B\n");
    // Now at the same depth: one parent
    let mut rows = vec![row(2, json!("A"), "A", 5.0), row(3, json!("B"), "B", 5.0)];

    let outcome = assign(&mut rows, &registry);

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, code(1))]);
    let expected = "ONE-BLUE_C01_ESP25_ST01_SW_000002 → ONE-BLUE_C01_ESP25_ST01_SW_000001: its rows are now one parent sample with others, which keeps the smallest code: row(s) 2-3";
    assert_eq!(outcome.changed, vec![expected.to_string()]);
}

#[test]
fn a_code_whose_rows_are_now_several_parents_stays_with_the_first() {
    let registry =
        published("ONE-BLUE_C01_ESP25_ST01_SW_000001,A,A\nONE-BLUE_C01_ESP25_ST01_SW_000001,B,B\n");
    // Now at different depths: two parents
    let mut rows = vec![row(2, json!("A"), "A", 5.0), row(3, json!("B"), "B", 47.6)];

    let outcome = assign(&mut rows, &registry);

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, code(2))]);
    let expected = "ONE-BLUE_C01_ESP25_ST01_SW_000001 → ONE-BLUE_C01_ESP25_ST01_SW_000002: its rows are now more than one parent sample, and an earlier one keeps it: row(s) 3";
    assert_eq!(outcome.changed, vec![expected.to_string()]);
}

#[test]
fn published_codes_no_row_has_now_are_listed() {
    let registry =
        published("ONE-BLUE_C01_ESP25_ST01_SW_000001,A,A\nONE-BLUE_C01_ESP25_ST01_SW_000002,B,B\n");
    let mut rows = vec![row(2, json!("A"), "A", 5.0)];

    let outcome = assign(&mut rows, &registry);

    assert_eq!(
        outcome.withdrawn,
        vec!["ONE-BLUE_C01_ESP25_ST01_SW_000002".to_string()]
    );
    let expected = "  ⚠ 1 code(s) published before are no longer in the sheet and go with the old distribution; a later import may give their numbers to new samples: ONE-BLUE_C01_ESP25_ST01_SW_000002";
    assert_eq!(outcome.notes(), vec![expected.to_string()]);
}

#[test]
fn rows_without_a_matrix_code_or_station_are_left_as_they_are() {
    let mut rows = vec![row(2, json!("A"), "A", 5.0), row(3, json!("B"), "B", 5.0)];
    let (mut matrix_codes, stations) = seawater_at_st01(&rows);
    matrix_codes.remove(&3);

    let outcome = assign_with(&mut rows, &matrix_codes, &stations, &Registry::default());

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, json!("B"))]);
    assert_eq!(outcome.rows, 1);
}

#[test]
fn a_shared_code_on_two_stations_stops_the_run_and_changes_nothing() {
    let mut rows = vec![row(2, json!("A"), "A1", 5.0), row(3, json!("A"), "A2", 5.0)];
    let before = rows.clone();
    let (matrix_codes, mut stations) = seawater_at_st01(&rows);
    stations.insert(3, station("ST02", Some("ESP25")));

    let outcome = assign_with(&mut rows, &matrix_codes, &stations, &Registry::default());

    let expected = "Some rows cannot be given a Sample code. Correct the rows or the Master data index and try again:
  These rows share a Sample Code, so they are one parent sample, but they have different stations or matrices: row(s) 2-3";
    assert_eq!(outcome.problem().as_deref(), Some(expected));
    assert_eq!(rows, before);
}

#[test]
fn a_row_without_tag_or_code_stops_the_run_and_changes_nothing() {
    let mut rows = vec![row(2, Value::Null, "", 5.0), row(3, json!("A"), "A", 5.0)];
    let before = rows.clone();

    let outcome = assign(&mut rows, &Registry::default());

    let expected = "No Sample Tag and no Sample Code, so the row cannot be found again in a later import: row(s) 2";
    assert_eq!(outcome.problems, vec![expected.to_string()]);
    assert_eq!(rows, before);
}

/// Biota sites have no campaign, and the code needs one
#[test]
fn a_station_without_a_campaign_stops_the_run() {
    let mut rows = vec![row(2, json!("A"), "A", 5.0)];
    let (matrix_codes, mut stations) = seawater_at_st01(&rows);
    stations.insert(2, station("BAL-01", None));

    let outcome = assign_with(&mut rows, &matrix_codes, &stations, &Registry::default());

    let expected = "The station has no campaign in the Stations sheet: row(s) 2";
    assert_eq!(outcome.problems, vec![expected.to_string()]);
}

#[test]
fn no_number_left_stops_the_run_and_changes_nothing() {
    let registry = published("ONE-BLUE_C01_ESP25_ST01_SW_999999,X,X\n");
    let mut rows = vec![row(2, json!("A"), "A", 5.0)];
    let before = rows.clone();

    let outcome = assign(&mut rows, &registry);

    let expected = "No number is left for a new parent sample of ONE-BLUE_C01_ESP25_ST01_SW (the largest is 999999): row(s) 2";
    assert_eq!(outcome.problems, vec![expected.to_string()]);
    assert_eq!(rows, before);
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
            &stations,
            COLUMNS,
            &Registry::default(),
        );

        let expected = format!(
            "The sheet has no \"{missing}\" column, needed to give the rows their new Sample code."
        );
        assert_eq!(refused, Err(expected));
    }
}

#[test]
fn the_log_line_counts_rows_and_parents() {
    let outcome = SampleCodes {
        rows: 4,
        parents: 3,
        kept: 1,
        ..SampleCodes::default()
    };

    let expected = "✅ Sample code given to 4 row(s), in 3 parent sample(s): 1 kept from the published distribution, 2 new";
    assert_eq!(outcome.line(), expected);
}
