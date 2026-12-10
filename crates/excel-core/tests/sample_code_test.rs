//! The new Sample code: the registry, the parent samples and their numbers.

use excel_core::master_index::Station;
use excel_core::sample_code::{Registry, RegistryKey, SampleCodes, assign_sample_codes};
use excel_core::serde_json::{Map, Value, json};
use std::collections::BTreeMap;

const HEADER: &str = "campaign,sample_tag,sample_code,number\n";
const SUB: &str = "Sub matrix";

fn registry(rows: &str) -> Registry {
    Registry::parse(format!("{HEADER}{rows}").as_bytes()).unwrap()
}

fn key(campaign: &str, tag: &str, code: &str) -> RegistryKey {
    RegistryKey {
        campaign: campaign.to_string(),
        sample_tag: tag.to_string(),
        sample_code: code.to_string(),
    }
}

mod the_registry {
    use super::*;

    #[test]
    fn rows_are_read_with_their_numbers() {
        let registry = registry("ESP25,T1,C1,1\nESP25,T2,C1,1\nESP25,T3,,2\n");

        assert_eq!(registry.number(&key("ESP25", "T1", "C1")), Some(1));
        assert_eq!(registry.number(&key("ESP25", "T3", "")), Some(2));
        assert_eq!(registry.number(&key("IBR26", "T1", "C1")), None);
        assert_eq!(registry.parents(), 2);
    }

    #[test]
    fn a_registry_with_only_its_header_is_empty() {
        assert_eq!(registry(""), Registry::default());
    }

    #[test]
    fn it_is_written_by_number_and_read_back_the_same() {
        let registry = registry("IBR26,B,X,2\nESP25,A,,1\nESP25,C,\"a,b\",2\n");

        let csv = String::from_utf8(registry.to_csv().unwrap()).unwrap();

        let expected = format!("{HEADER}ESP25,A,,1\nESP25,C,\"a,b\",2\nIBR26,B,X,2\n");
        assert_eq!(csv, expected);
        assert_eq!(Registry::parse(csv.as_bytes()).unwrap(), registry);
    }

    #[test]
    fn the_same_row_twice_with_the_same_number_is_one_row() {
        let registry = registry("ESP25,T1,C1,4\nESP25,T1,C1,4\n");

        assert_eq!(registry.parents(), 1);
    }

    #[test]
    fn a_wrong_header_is_refused() {
        let refused = Registry::parse(b"campaign,tag,code,number\n");

        let expected = "The sample registry's header is \"campaign,tag,code,number\", not \"campaign,sample_tag,sample_code,number\".";
        assert_eq!(refused, Err(expected.to_string()));
    }

    #[test]
    fn every_bad_row_is_listed() {
        let csv = format!(
            "{HEADER}ESP25,T1,C1,0\nESP25,T2,C1,1000000\nESP25,T3,C1,one\n,T4,C1,5\nESP25,,,6\nESP25,T7,C7,7\nESP25,T7,C7,8\nESP25,T9\n"
        );

        let refused = Registry::parse(csv.as_bytes()).unwrap_err();

        let expected = "The sample registry cannot be used:
  line 2: the number \"0\" is not one from 1 to 999999
  line 3: the number \"1000000\" is not one from 1 to 999999
  line 4: the number \"one\" is not one from 1 to 999999
  line 5: a row needs its campaign and a Sample Tag or Sample Code
  line 6: a row needs its campaign and a Sample Tag or Sample Code
  line 8: campaign ESP25, Sample Tag \"T7\", Sample Code \"C7\" is registered with the numbers 7 and 8";
        assert!(refused.starts_with(expected), "{refused}");
        assert!(refused.contains("line 9: "), "{refused}");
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

/// Every row a seawater sample of ESP25's ST01
fn seawater_at_st01(
    rows: &[(usize, Map<String, Value>)],
) -> (BTreeMap<usize, String>, BTreeMap<usize, Station>) {
    let numbers = rows.iter().map(|(n, _)| *n);
    (
        numbers.clone().map(|n| (n, "SW".to_string())).collect(),
        numbers
            .map(|n| (n, station("ST01", Some("ESP25"))))
            .collect(),
    )
}

/// Give `rows` their codes as seawater samples of ESP25's ST01
fn assign(rows: &mut [(usize, Map<String, Value>)], registry: &mut Registry) -> SampleCodes {
    let (matrix_codes, stations) = seawater_at_st01(rows);
    assign_sample_codes(&headers(), rows, &matrix_codes, &stations, SUB, registry).unwrap()
}

/// The Sample code of each row, by row number
fn codes(rows: &[(usize, Map<String, Value>)]) -> Vec<(usize, Value)> {
    rows.iter()
        .map(|(n, r)| (*n, r.get("Sample Code").cloned().unwrap_or(Value::Null)))
        .collect()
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

    let outcome = assign(&mut rows, &mut Registry::default());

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

    let outcome = assign(&mut rows, &mut Registry::default());

    let expected = vec![(2, code(1)), (3, code(1)), (4, code(2)), (5, code(2))];
    assert_eq!(codes(&rows), expected);
    assert_eq!(
        (outcome.rows, outcome.parents, outcome.new_parents),
        (4, 2, 2)
    );
}

/// Surface and bottom samples are apart when the sub-matrix says so, whatever the depth
#[test]
fn a_different_sub_matrix_is_another_parent() {
    let mut rows = vec![row(2, json!("A"), "A", 5.0), row(3, json!("B"), "B", 5.0)];
    rows[1].1.insert(SUB.to_string(), json!("bottom"));

    assign(&mut rows, &mut Registry::default());

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, code(2))]);
}

#[test]
fn rows_without_a_sample_code_are_each_a_parent() {
    let mut rows = vec![
        row(2, Value::Null, "OB1-BW-SPE-ANT-1", 5.0),
        row(3, json!(" "), "OB1-BW-SPE-ANT-2", 5.0),
        row(4, json!("X"), "X1", 5.0),
    ];

    let outcome = assign(&mut rows, &mut Registry::default());

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, code(2)), (4, code(3))]);
    assert_eq!(outcome.parents, 3);
}

#[test]
fn a_parent_keeps_its_registered_number_and_new_ones_follow_the_largest() {
    // 7 is the largest number in the project, whatever its campaign
    let mut registry = registry("ESP25,S-CHEM-A,ST01-S_CHEM-A,3\nIBR26,X,Y,7\n");
    let mut rows = vec![
        row(2, json!("ST01-S_PFAS-A"), "S-PFAS-A", 5.0),
        row(3, json!("ST01-S_CHEM-A"), "S-CHEM-A", 5.0),
        row(4, json!("ST01-B_PFAS-A"), "B-PFAS-A", 47.6),
    ];

    let outcome = assign(&mut rows, &mut registry);

    assert_eq!(codes(&rows), vec![(2, code(3)), (3, code(3)), (4, code(8))]);
    assert_eq!((outcome.parents, outcome.new_parents), (2, 1));
    // Every row is registered: S-PFAS-A joined parent 3
    assert_eq!(
        registry.number(&key("ESP25", "S-PFAS-A", "ST01-S_PFAS-A")),
        Some(3)
    );
    assert_eq!(
        registry.number(&key("ESP25", "B-PFAS-A", "ST01-B_PFAS-A")),
        Some(8)
    );
}

/// Imported twice, the same rows get the same codes
#[test]
fn importing_again_gives_the_same_codes() {
    let sheet = || {
        vec![
            row(2, json!("A"), "A", 5.0),
            row(3, json!("B"), "B", 47.6),
            row(4, Value::Null, "C", 5.0),
        ]
    };
    let mut registry = Registry::default();
    let mut first = sheet();
    assign(&mut first, &mut registry);
    let mut second = sheet();

    let outcome = assign(&mut second, &mut registry);

    assert_eq!(codes(&second), codes(&first));
    assert_eq!(outcome.new_parents, 0);
}

/// Arctic Sample Codes are numbers
#[test]
fn a_numeric_sample_code_is_registered_without_decimals() {
    let mut registry = Registry::default();
    let mut rows = vec![row(2, json!(24019001.0), "T", 5.0)];

    assign(&mut rows, &mut registry);

    assert_eq!(registry.number(&key("ESP25", "T", "24019001")), Some(1));
}

#[test]
fn rows_without_a_matrix_code_or_station_are_left_as_they_are() {
    let mut rows = vec![row(2, json!("A"), "A", 5.0), row(3, json!("B"), "B", 5.0)];
    let (mut matrix_codes, stations) = seawater_at_st01(&rows);
    matrix_codes.remove(&3);

    let outcome = assign_sample_codes(
        &headers(),
        &mut rows,
        &matrix_codes,
        &stations,
        SUB,
        &mut Registry::default(),
    )
    .unwrap();

    assert_eq!(codes(&rows), vec![(2, code(1)), (3, json!("B"))]);
    assert_eq!(outcome.rows, 1);
}

/// What stops the run changes nothing: no code replaced, nothing registered
fn assert_refused(
    rows: &[(usize, Map<String, Value>)],
    before: &[(usize, Value)],
    registry: &Registry,
    registry_before: &Registry,
) {
    assert_eq!(codes(rows), before);
    assert_eq!(registry, registry_before);
}

#[test]
fn a_shared_code_on_two_stations_stops_the_run() {
    let mut rows = vec![row(2, json!("A"), "A1", 5.0), row(3, json!("A"), "A2", 5.0)];
    let before = codes(&rows);
    let (matrix_codes, mut stations) = seawater_at_st01(&rows);
    stations.insert(3, station("ST02", Some("ESP25")));
    let mut registry = Registry::default();

    let outcome = assign_sample_codes(
        &headers(),
        &mut rows,
        &matrix_codes,
        &stations,
        SUB,
        &mut registry,
    )
    .unwrap();

    let expected = "Some rows cannot be given a Sample code. Correct the rows, the Master data index or the sample registry and try again:
  These rows share a Sample Code, so they are one parent sample, but they have different stations or matrices: row(s) 2-3";
    assert_eq!(outcome.problem().as_deref(), Some(expected));
    assert_refused(&rows, &before, &registry, &Registry::default());
}

#[test]
fn a_parent_registered_under_two_numbers_stops_the_run() {
    let start = registry("ESP25,A,A,1\nESP25,B,B,2\n");
    let mut registry = start.clone();
    // Now at the same depth, so one parent
    let mut rows = vec![row(2, json!("A"), "A", 5.0), row(3, json!("B"), "B", 5.0)];
    let before = codes(&rows);

    let outcome = assign(&mut rows, &mut registry);

    let expected = "These rows are one parent sample, but the registry has them under the numbers 1, 2: row(s) 2-3";
    assert_eq!(outcome.problems, vec![expected.to_string()]);
    assert_refused(&rows, &before, &registry, &start);
}

#[test]
fn a_number_two_parents_would_share_stops_the_run() {
    let start = registry("ESP25,A,A,1\nESP25,B,B,1\n");
    let mut registry = start.clone();
    // Now at different depths, so two parents
    let mut rows = vec![row(2, json!("A"), "A", 5.0), row(3, json!("B"), "B", 47.6)];
    let before = codes(&rows);

    let outcome = assign(&mut rows, &mut registry);

    let expected = "The registry gives the number 1 to rows that are now more than one parent sample: row(s) 2-3";
    assert_eq!(outcome.problems, vec![expected.to_string()]);
    assert_refused(&rows, &before, &registry, &start);
}

#[test]
fn a_row_without_tag_or_code_stops_the_run() {
    let mut rows = vec![row(2, Value::Null, "", 5.0), row(3, json!("A"), "A", 5.0)];
    let mut registry = Registry::default();

    let outcome = assign(&mut rows, &mut registry);

    let expected = "No Sample Tag and no Sample Code, so the row cannot be registered: row(s) 2";
    assert_eq!(outcome.problems, vec![expected.to_string()]);
    assert_eq!(registry, Registry::default());
}

/// Biota sites have no campaign, and the code needs one
#[test]
fn a_station_without_a_campaign_stops_the_run() {
    let mut rows = vec![row(2, json!("A"), "A", 5.0)];
    let (matrix_codes, mut stations) = seawater_at_st01(&rows);
    stations.insert(2, station("BAL-01", None));

    let outcome = assign_sample_codes(
        &headers(),
        &mut rows,
        &matrix_codes,
        &stations,
        SUB,
        &mut Registry::default(),
    )
    .unwrap();

    let expected = "The station has no campaign in the Stations sheet: row(s) 2";
    assert_eq!(outcome.problems, vec![expected.to_string()]);
}

#[test]
fn no_number_left_stops_the_run() {
    let start = registry("IBR26,X,Y,999999\n");
    let mut registry = start.clone();
    let mut rows = vec![row(2, json!("A"), "A", 5.0)];

    let outcome = assign(&mut rows, &mut registry);

    let expected = "No number is left for a new parent sample (the largest is 999999): row(s) 2";
    assert_eq!(outcome.problems, vec![expected.to_string()]);
    assert_eq!(registry, start);
}

#[test]
fn a_sheet_without_a_sample_code_or_tag_column_is_refused() {
    for missing in ["Sample Code", "Sample Tag"] {
        let headers: Vec<String> = headers().into_iter().filter(|h| h != missing).collect();
        let mut rows = vec![row(2, json!("A"), "A", 5.0)];
        let (matrix_codes, stations) = seawater_at_st01(&rows);

        let refused = assign_sample_codes(
            &headers,
            &mut rows,
            &matrix_codes,
            &stations,
            SUB,
            &mut Registry::default(),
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
        parents: 2,
        new_parents: 1,
        problems: Vec::new(),
    };

    let expected =
        "✅ Sample code given to 4 row(s), in 2 parent sample(s), 1 of them new in the registry";
    assert_eq!(outcome.line(), expected);
}
