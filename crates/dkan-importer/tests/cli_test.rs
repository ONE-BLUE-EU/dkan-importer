//! Tests of the command line, run as the real binary. Every run points at a closed local port, so
//! nothing reaches a real host.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The password every run is given; it must never reach the run log.
const PASSWORD: &str = "pw-never-logged-7f3a";

/// An https URL on a local port nothing listens on.
fn closed_https_url() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    format!("https://{}", listener.local_addr().unwrap())
}

/// A new empty directory for one run, so that what it writes stays out of the repository and
/// away from other tests.
fn new_run_dir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("dkan-importer-cli-{}-{}", name, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Run dkan-importer with the required arguments followed by `extra`, in a directory of its own.
fn run(extra: &[&str]) -> Output {
    static RUNS: AtomicUsize = AtomicUsize::new(0);
    let dir = new_run_dir(&format!("run-{}", RUNS.fetch_add(1, Ordering::Relaxed)));
    let output = run_in(&dir, extra);
    let _ = std::fs::remove_dir_all(&dir);
    output
}

/// Run dkan-importer with the required arguments followed by `extra`, in `dir`. The Excel file is
/// read before connecting, but the login fails before it is parsed, so it holds nothing.
fn run_in(dir: &Path, extra: &[&str]) -> Output {
    std::fs::write(dir.join("unused.xlsx"), b"").unwrap();
    let base_url = closed_https_url();
    Command::new(env!("CARGO_BIN_EXE_dkan-importer"))
        .current_dir(dir)
        .args([
            "--base-url",
            &base_url,
            "--excel-file",
            "unused.xlsx",
            "--data-dictionary-id",
            "some-id",
            "--username",
            "user",
            "--password",
            PASSWORD,
            "--dataset-id",
            "some-dataset",
        ])
        .args(extra)
        .output()
        .unwrap()
}

/// Assert that clap refused the arguments as a usage error (exit code 2, before anything runs) and
/// that its message names `expected`.
fn assert_usage_error(output: &Output, expected: &str) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let expected_exit_code = Some(2);
    assert_eq!(output.status.code(), expected_exit_code, "{stderr}");
    assert!(stderr.contains(expected), "{stderr}");
}

#[test]
fn headers_column_without_unpivot_is_refused() {
    let output = run(&["--headers-column", "Sample Tag"]);

    assert_usage_error(&output, "--unpivot-chemistry");
}

#[test]
fn values_column_without_unpivot_is_refused() {
    let output = run(&["--values-column", "Concentration"]);

    assert_usage_error(&output, "--unpivot-chemistry");
}

#[test]
fn values_markers_without_unpivot_is_refused() {
    let output = run(&["--values-markers", "<MDL"]);

    assert_usage_error(&output, "--unpivot-chemistry");
}

/// Several markers follow one flag, and the run gets past the arguments to the login check.
#[test]
fn unpivot_with_several_values_markers_is_accepted() {
    let output = run(&[
        "--unpivot-chemistry",
        "--headers-column",
        "Sample Tag",
        "--values-markers",
        "<MDL",
        "<LOD",
    ]);

    let stderr = String::from_utf8_lossy(&output.stderr);
    let expected_exit_code = Some(1);
    assert_eq!(output.status.code(), expected_exit_code, "{stderr}");
    assert!(stderr.contains("/api/importer/upload"), "{stderr}");
}

/// Refused before anything runs, even when given on purpose.
#[test]
fn nd_as_a_values_marker_is_refused_as_it_gives_no_row() {
    let output = run(&[
        "--unpivot-chemistry",
        "--headers-column",
        "Sample Tag",
        "--values-markers",
        "<LOD",
        "ND",
    ]);

    assert_usage_error(
        &output,
        "\"ND\" cannot be a values marker: ND cells are treated as NS (no sample) and give no row.",
    );
}

#[test]
fn lq_as_a_values_marker_is_refused_pointing_to_loq() {
    let output = run(&[
        "--unpivot-chemistry",
        "--headers-column",
        "Sample Tag",
        "--values-markers",
        "<LQ",
    ]);

    assert_usage_error(
        &output,
        "\"<LQ\" cannot be a values marker: <LQ maps to <LOQ. Use <LOQ, and change <LQ to <LOQ in the source file, for consistency.",
    );
}

#[test]
fn nq_as_a_values_marker_is_refused_pointing_to_loq() {
    let output = run(&[
        "--unpivot-chemistry",
        "--headers-column",
        "Sample Tag",
        "--values-markers",
        "NQ",
    ]);

    assert_usage_error(
        &output,
        "\"NQ\" cannot be a values marker: NQ maps to <LOQ. Use <LOQ, and change NQ to <LOQ in the source file, for consistency.",
    );
}

#[test]
fn marker_limits_without_unpivot_is_refused() {
    let output = run(&["--marker-limits", "<LOQ=Limit of quantification"]);

    assert_usage_error(&output, "--unpivot-chemistry");
}

#[test]
fn a_marker_limit_without_a_field_is_refused() {
    let output = run(&[
        "--unpivot-chemistry",
        "--headers-column",
        "Sample Tag",
        "--marker-limits",
        "<LOQ",
    ]);

    assert_usage_error(&output, "expected MARKER=FIELD");
}

/// Several limits follow one flag, and the run gets past the arguments to the login check.
#[test]
fn unpivot_with_several_marker_limits_is_accepted() {
    let output = run(&[
        "--unpivot-chemistry",
        "--headers-column",
        "Sample Tag",
        "--marker-limits",
        "<LOQ=Limit of quantification",
        "<LOD=Limit of detection",
    ]);

    let stderr = String::from_utf8_lossy(&output.stderr);
    let expected_exit_code = Some(1);
    assert_eq!(output.status.code(), expected_exit_code, "{stderr}");
    assert!(stderr.contains("/api/importer/upload"), "{stderr}");
}

#[test]
fn unpivot_without_headers_column_is_refused() {
    let output = run(&["--unpivot-chemistry"]);

    assert_usage_error(&output, "--headers-column <FIELD>");
}

/// `--values-column` has a default, so `--unpivot-chemistry --headers-column` is a complete unpivot request:
/// the run gets past the arguments and stops at the first network step, the login check.
#[test]
fn unpivot_with_headers_column_is_accepted() {
    let output = run(&["--unpivot-chemistry", "--headers-column", "Sample Tag"]);

    let stderr = String::from_utf8_lossy(&output.stderr);
    let expected_exit_code = Some(1);
    assert_eq!(output.status.code(), expected_exit_code, "{stderr}");
    assert!(stderr.contains("/api/importer/upload"), "{stderr}");
}

#[test]
fn help_groups_the_unpivot_flags_with_their_default_and_an_example() {
    let output = Command::new(env!("CARGO_BIN_EXE_dkan-importer"))
        .arg("--help")
        .output()
        .unwrap();

    let help = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{help}");
    let unpivot_section = help
        .split_once("Unpivot:\n")
        .map(|(_, section)| section)
        .unwrap_or_else(|| panic!("no Unpivot section in:\n{help}"));
    assert!(unpivot_section.contains("--unpivot-chemistry"), "{help}");
    assert!(
        unpivot_section.contains("--headers-column <FIELD>"),
        "{help}"
    );
    assert!(
        unpivot_section.contains("--values-column <FIELD>"),
        "{help}"
    );
    assert!(
        unpivot_section.contains("[default: Concentration]"),
        "{help}"
    );
    assert!(
        unpivot_section.contains("--values-markers <MARKER>..."),
        "{help}"
    );
    assert!(
        unpivot_section.contains("[default: <LOD <LOQ <MLOD <MLOQ X]"),
        "{help}"
    );
    assert!(
        unpivot_section.contains("--marker-limits <MARKER=FIELD>..."),
        "{help}"
    );
    assert!(
        unpivot_section
            .contains("[default: \"<LOD=Limit of detection\" \"<LOQ=Limit of quantification\" \"<MLOD=Limit of detection\" \"<MLOQ=Limit of quantification\"]"),
        "{help}"
    );
    assert!(
        unpivot_section.contains(
            "--unpivot-chemistry --headers-column \"Sample Tag\" --values-column \"Concentration\""
        ),
        "{help}"
    );
}

#[test]
fn extra_columns_to_with_unpivot_is_refused() {
    let output = run(&[
        "--extra-columns-to",
        "Remark 3",
        "--unpivot-chemistry",
        "--headers-column",
        "Sample Tag",
    ]);

    assert_usage_error(&output, "--unpivot-chemistry");
}

/// The field is optional: `--extra-columns-to` alone gets past the arguments and stops at the
/// first network step, the login check.
#[test]
fn extra_columns_to_without_a_field_is_accepted() {
    let output = run(&["--extra-columns-to"]);

    let stderr = String::from_utf8_lossy(&output.stderr);
    let expected_exit_code = Some(1);
    assert_eq!(output.status.code(), expected_exit_code, "{stderr}");
    assert!(stderr.contains("/api/importer/upload"), "{stderr}");
}

#[test]
fn help_shows_extra_columns_to_with_its_default_field() {
    let output = Command::new(env!("CARGO_BIN_EXE_dkan-importer"))
        .arg("--help")
        .output()
        .unwrap();

    let help = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{help}");
    assert!(help.contains("--extra-columns-to [<FIELD>]"), "{help}");
    assert!(
        help.contains("[default when given alone: Remark 1]"),
        "{help}"
    );
}

/// A run that fails still leaves its log, with what it was given and why it stopped, but never
/// the password.
#[test]
fn a_failed_run_leaves_a_run_log_with_the_error_and_without_the_password() {
    let dir = new_run_dir("run-log-failed");

    let output = run_in(&dir, &["--sheet-name", "Analytical results (I)"]);

    let stderr = String::from_utf8_lossy(&output.stderr);
    let expected_exit_code = Some(1);
    assert_eq!(output.status.code(), expected_exit_code, "{stderr}");
    let log_path = the_run_log_in(&dir);
    let name = log_path.file_name().unwrap().to_string_lossy().to_string();
    // Named like the CSV file of the same run: <sheet>_<dataset>_<YYYY-MM-DD_HH-MM-SS>
    let timestamp = name
        .strip_prefix("analytical_results_(i)_some-dataset_")
        .and_then(|rest| rest.strip_suffix(".run.txt"))
        .unwrap_or_else(|| panic!("unexpected run log name {name}"));
    assert_eq!(timestamp.len(), "2026-11-05_10-00-00".len(), "{name}");
    let log = std::fs::read_to_string(&log_path).unwrap();
    let header = "Excel file: unused.xlsx
Excel sheet: Analytical results (I)
Dataset Name: (not read: the run stopped before reaching DKAN)
Dataset ID: some-dataset
Dictionary Name: (not read: the run stopped before reaching DKAN)
Dictionary ID: some-id


";
    assert!(log.starts_with(header), "{log}");
    let error_line = stderr
        .lines()
        .find(|line| line.starts_with("❌") && line.contains("/api/importer/upload"))
        .unwrap_or_else(|| panic!("no error line in:\n{stderr}"));
    assert!(log.contains(error_line), "{error_line}\n{log}");
    let closing = "\n❌ CSV file not generated\n❌ Nothing uploaded\n";
    assert!(log.ends_with(closing), "{log}");
    assert!(
        String::from_utf8_lossy(&output.stdout).ends_with(closing),
        "{:?}",
        output.stdout
    );
    assert!(!log.contains(PASSWORD), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--sheet-name` given more than once merges the sheets: the run log is named by the words the
/// sheet names share and how many there are, and lists every sheet
#[test]
fn a_repeated_sheet_name_names_the_run_log_after_the_merge() {
    let dir = new_run_dir("run-log-merged");

    let output = run_in(
        &dir,
        &[
            "--sheet-name",
            "Analytical results (Air)",
            "--sheet-name",
            "Analytical results (Sediment)",
        ],
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    let expected_exit_code = Some(1);
    assert_eq!(output.status.code(), expected_exit_code, "{stderr}");
    let log_path = the_run_log_in(&dir);
    let name = log_path.file_name().unwrap().to_string_lossy().to_string();
    let timestamp = name
        .strip_prefix("analytical_results_some-dataset_")
        .and_then(|rest| rest.strip_suffix("_2_merged.run.txt"))
        .unwrap_or_else(|| panic!("unexpected run log name {name}"));
    assert_eq!(timestamp.len(), "2026-11-05_10-00-00".len(), "{name}");
    let log = std::fs::read_to_string(&log_path).unwrap();
    let sheets = "Excel file: unused.xlsx
Excel sheet: Analytical results (Air)
Excel sheet: Analytical results (Sediment)
Dataset Name: ";
    assert!(log.starts_with(sheets), "{log}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Refused before the run log is created or DKAN is reached: its rows would be uploaded twice
#[test]
fn a_sheet_name_given_twice_is_refused() {
    let dir = new_run_dir("sheet-twice");

    let output = run_in(&dir, &["--sheet-name", "Air", "--sheet-name", "Air"]);

    let stderr = String::from_utf8_lossy(&output.stderr);
    let expected_exit_code = Some(1);
    assert_eq!(output.status.code(), expected_exit_code, "{stderr}");
    assert_eq!(stderr, "❌ The sheet \"Air\" is given more than once.\n");
    let logs = std::fs::read_dir(&dir)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .path()
                .to_string_lossy()
                .ends_with(".run.txt")
        })
        .count();
    assert_eq!(logs, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The one run log a run wrote in `dir`
fn the_run_log_in(dir: &Path) -> PathBuf {
    let logs: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().ends_with(".run.txt"))
        .collect();
    match logs.as_slice() {
        [log] => log.clone(),
        _ => panic!("expected one run log in {}: {logs:?}", dir.display()),
    }
}

/// The campaign is that of the index's Station mapping rows
#[test]
fn campaign_without_index_is_refused() {
    let output = run(&["--campaign", "ARC23"]);

    assert_usage_error(&output, "--index");
}

/// The columns replace the campaign of the index's stations
#[test]
fn codes_from_columns_without_index_is_refused() {
    let output = run(&["--codes-from-columns"]);

    assert_usage_error(
        &output,
        "the following required arguments were not provided:\n  --index",
    );
}

/// Every row is kept with the columns, so there is no campaign to keep the rows of
#[test]
fn codes_from_columns_with_campaign_is_refused() {
    let output = run(&[
        "--index",
        "Master data index.xlsx",
        "--codes-from-columns",
        "--campaign",
        "ARC23",
    ]);

    assert_usage_error(
        &output,
        "the argument '--codes-from-columns' cannot be used with '--campaign",
    );
}

/// The Sea mapping is in the index
#[test]
fn codes_from_seas_without_index_is_refused() {
    let output = run(&["--codes-from-seas"]);

    assert_usage_error(
        &output,
        "the following required arguments were not provided:\n  --index",
    );
}

/// Each says where the codes come from: only one can
#[test]
fn codes_from_seas_with_codes_from_columns_or_campaign_is_refused() {
    for (other, value) in [
        ("--codes-from-columns", None),
        ("--campaign", Some("ARC23")),
    ] {
        let mut arguments = vec![
            "--index",
            "Master data index.xlsx",
            "--codes-from-seas",
            other,
        ];
        arguments.extend(value);

        let output = run(&arguments);

        assert_usage_error(
            &output,
            &format!("the argument '--codes-from-seas' cannot be used with '{other}"),
        );
    }
}

/// Only codes made from the seas are numbered after another file's
#[test]
fn number_after_without_codes_from_seas_is_refused() {
    let output = run(&[
        "--index",
        "Master data index.xlsx",
        "--number-after",
        "first.xlsx",
    ]);

    assert_usage_error(
        &output,
        "the following required arguments were not provided:\n  --codes-from-seas",
    );
}

/// The index gives a Sample sheet its codes; the Samples CSV file gives them to a sheet pointing to
/// those samples
#[test]
fn sample_codes_from_with_index_is_refused() {
    let output = run(&[
        "--index",
        "Master data index.xlsx",
        "--sample-codes-from",
        "sample.csv",
    ]);

    assert_usage_error(
        &output,
        "the argument '--index <PATH>' cannot be used with '--sample-codes-from <SAMPLES_CSV_FILE>'",
    );
}

/// The index normalises Sample sheets; an unpivoted sheet holds analytical results
#[test]
fn index_with_unpivot_is_refused() {
    let output = run(&[
        "--index",
        "Master data index.xlsx",
        "--unpivot-chemistry",
        "--headers-column",
        "Sample Tag",
    ]);

    assert_usage_error(&output, "--index");
}

// ---------- --check ----------

/// Run dkan-importer with `--check`, the Excel file at `excel` and `extra`, in `dir`: no base URL,
/// user, password or dataset
fn check_in(dir: &Path, excel: &[u8], extra: &[&str]) -> Output {
    std::fs::write(dir.join("samples.xlsx"), excel).unwrap();
    Command::new(env!("CARGO_BIN_EXE_dkan-importer"))
        .current_dir(dir)
        .args(["--check", "--excel-file", "samples.xlsx"])
        .args(extra)
        .output()
        .unwrap()
}

#[test]
fn check_without_a_dictionary_file_is_refused() {
    let dir = new_run_dir("check-no-dictionary");

    let output = check_in(&dir, b"", &[]);

    assert_usage_error(&output, "--dictionary-file");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_dictionary_file_without_check_is_refused() {
    let output = run(&["--dictionary-file", "samples.json"]);

    assert_usage_error(&output, "--check");
}

/// A check uploads nothing, so it takes nothing an upload needs
#[test]
fn check_with_an_upload_argument_is_refused() {
    let upload_arguments = [
        ["--base-url", "https://dkan.example"],
        ["--data-dictionary-id", "some-id"],
        ["--username", "user"],
        ["--password", PASSWORD],
        ["--dataset-id", "some-dataset"],
    ];
    for [flag, value] in upload_arguments {
        let dir = new_run_dir("check-upload-argument");

        let output = check_in(&dir, b"", &["--dictionary-file", "d.json", flag, value]);

        assert_usage_error(&output, flag);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Without --check, every argument an upload needs is required
#[test]
fn an_upload_without_its_base_url_is_refused() {
    let output = Command::new(env!("CARGO_BIN_EXE_dkan-importer"))
        .args(["--excel-file", "x.xlsx", "--data-dictionary-id", "some-id"])
        .args(["--username", "user", "--dataset-id", "some-dataset"])
        .output()
        .unwrap();

    assert_usage_error(&output, "--base-url");
}

/// The whole check runs offline: the data dictionary comes from a file, and nothing is uploaded
#[test]
fn a_check_validates_with_the_dictionary_file_and_saves_the_csv_offline() {
    use excel_core::test_utils::Cell::{Number, Text};
    let dir = new_run_dir("check-offline");
    let dictionary = r#"{"identifier": "dd-1", "data": {"title": "Samples", "fields": [
        {"name": "sample_id", "title": "Sample ID", "type": "string"},
        {"name": "depth", "title": "Depth", "type": "number"}]}}"#;
    std::fs::write(dir.join("samples.json"), dictionary).unwrap();
    let excel = excel_core::test_utils::test_workbook(&[
        vec![Text("Sample ID"), Text("Depth")],
        vec![Text("S1"), Number(1.5)],
    ]);

    let output = check_in(&dir, &excel, &["--dictionary-file", "samples.json"]);

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    let log = std::fs::read_to_string(the_run_log_in(&dir)).unwrap();
    let name = the_run_log_in(&dir)
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    assert!(name.starts_with("sheet1_check_"), "{name}");
    let csv_path = dir.join(name.replace(".run.txt", ".csv"));
    let csv = std::fs::read_to_string(&csv_path).unwrap();
    assert_eq!(csv, "sample_id,depth\nS1,1.5\n");
    assert!(log.contains("Dictionary file: samples.json\n"), "{log}");
    let closing =
        "✅ CSV file saved: ".to_string() + &csv_path.file_name().unwrap().to_string_lossy();
    assert!(log.contains(&closing), "{log}");
    assert!(
        log.ends_with("ℹ️  Nothing uploaded: --check validates and saves the CSV file only\n"),
        "{log}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------- --unpivot-bioassay ----------

/// A bioassay sheet is unpivoted one way, with nothing moved or normalised
#[test]
fn unpivot_bioassay_with_another_way_of_reading_the_sheet_is_refused() {
    let others: [&[&str]; 4] = [
        &["--unpivot-chemistry", "--headers-column", "Sample Tag"],
        &["--extra-columns-to", "Remarks"],
        &["--index", "Master data index.xlsx"],
        &["--values-column", "Result value"],
    ];
    for other in others {
        let mut arguments = vec!["--unpivot-bioassay", "--sample-codes-from", "samples.csv"];
        arguments.extend_from_slice(other);

        let output = run(&arguments);

        assert_usage_error(&output, other.first().unwrap());
    }
}

/// The sample code of each result comes from the Samples CSV file
#[test]
fn unpivot_bioassay_without_the_samples_csv_file_is_refused() {
    let output = run(&["--unpivot-bioassay"]);

    assert_usage_error(
        &output,
        "the following required arguments were not provided:\n  --sample-codes-from <SAMPLES_CSV_FILE>",
    );
}

/// The analyses need their dictionary: its UUID when uploading, its file with --check
#[test]
fn unpivot_bioassay_without_the_analyses_dictionary_is_refused() {
    let upload = run(&["--unpivot-bioassay", "--sample-codes-from", "samples.csv"]);
    assert_usage_error(
        &upload,
        "--unpivot-bioassay needs --analyses-dictionary-id, for the analyses uploaded beside the results",
    );

    let dir = new_run_dir("check-bioassay-no-analyses-dictionary");
    let output = check_in(
        &dir,
        b"not read",
        &[
            "--dictionary-file",
            "bioassays.json",
            "--unpivot-bioassay",
            "--sample-codes-from",
            "samples.csv",
        ],
    );
    assert_usage_error(
        &output,
        "--unpivot-bioassay with --check needs --analyses-dictionary-file",
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_analyses_dictionary_options_are_only_for_bioassays_in_their_mode() {
    let file_without_check = run(&[
        "--unpivot-bioassay",
        "--sample-codes-from",
        "samples.csv",
        "--analyses-dictionary-file",
        "analyses.json",
    ]);
    assert_usage_error(&file_without_check, "--check");

    let without_bioassays: [&[&str]; 3] = [
        &["--analyses-dictionary-id", "dd-an"],
        &["--analyses-dictionary-file", "analyses.json"],
        &["--analyses-number-after", "first.xlsx"],
    ];
    for arguments in without_bioassays {
        let output = run(arguments);

        assert_usage_error(&output, "--unpivot-bioassay");
    }
}

/// The Bioassays data dictionary as DKAN serves it: names and titles
const BIOASSAYS_DICTIONARY: &str = r#"{"identifier": "dd-bio", "data": {"title": "Bioassays", "fields": [
    {"name": "sample_code", "title": "Sample code", "type": "string"},
    {"name": "contributing_samples", "title": "Contributing samples", "type": "string"},
    {"name": "bioassay_name", "title": "Bioassay name", "type": "string"},
    {"name": "main_determinand", "title": "Main determinand", "type": "string"},
    {"name": "result_value", "title": "Result value", "type": "string"},
    {"name": "result_unit", "title": "Unit", "type": "string"},
    {"name": "analysis_id", "title": "Analysis ID", "type": "string"}]}}"#;

/// The Analyses data dictionary as DKAN serves it
const ANALYSES_DICTIONARY: &str = r#"{"identifier": "dd-an", "data": {"title": "Analyses", "fields": [
    {"name": "analysis_id", "title": "Analysis ID", "type": "string", "constraints": {"required": true}},
    {"name": "analysis_type", "title": "Analysis type", "type": "string"},
    {"name": "analysis_label", "title": "Analysis label", "type": "string"},
    {"name": "lab", "title": "Laboratory", "type": "string"}]}}"#;

/// The Samples CSV file of the campaign, as a Samples import saves it
const SAMPLES_CSV: &str = "sample_code,sample_tag,sample_description
ONE-BLUE_C02_IBR26_ST01_SW_000001,OBA-ST01-S-ECOTOX-A,Surface
ONE-BLUE_C02_IBR26_ST01_SW_000001,OBA-ST01-S-ECOTOX-B,Surface
";

/// The results sheet of a campaign: one group of two tags, one row per determinand
fn bioassay_workbook(name: &'static str) -> Vec<u8> {
    use excel_core::test_utils::Cell::{Number, Text};
    let results = [
        vec![
            Text("Bioassay name"),
            Text("Main determinand"),
            Text("OBA-ST01-S-ECOTOX-A, B"),
        ],
        vec![Text(name), Text("NOEC"), Text("≥121.2")],
        vec![Text(name), Text("EC20"), Text("-")],
        vec![Text(name), Text("EC50"), Number(18.25)],
    ];
    excel_core::test_utils::test_workbook_with_sheets(&[("Bioassays", &results)])
}

/// The whole bioassay unpivot, offline: each result gives one row with its sample's code and its
/// group's tags, each sheet row one analysis, numbered after another file's, in a second CSV file
#[test]
fn a_bioassay_sheet_is_checked_into_one_row_per_result_and_its_analyses() {
    let dir = new_run_dir("check-bioassay");
    std::fs::write(dir.join("bioassays.json"), BIOASSAYS_DICTIONARY).unwrap();
    std::fs::write(dir.join("analyses.json"), ANALYSES_DICTIONARY).unwrap();
    std::fs::write(dir.join("samples.csv"), SAMPLES_CSV).unwrap();
    std::fs::write(dir.join("first.xlsx"), bioassay_workbook("Microtox assay")).unwrap();

    let output = check_in(
        &dir,
        &bioassay_workbook("Microtox assay"),
        &[
            "--dictionary-file",
            "bioassays.json",
            "--sheet-name",
            "Bioassays",
            "--unpivot-bioassay",
            "--sample-codes-from",
            "samples.csv",
            "--analyses-dictionary-file",
            "analyses.json",
            "--analyses-number-after",
            "first.xlsx",
        ],
    );

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    let log_path = the_run_log_in(&dir);
    let csv_path = dir.join(
        log_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .replace(".run.txt", ".csv"),
    );
    let csv = std::fs::read_to_string(&csv_path).unwrap();
    let expected = "bioassay_name,main_determinand,sample_code,contributing_samples,result_value,analysis_id
Microtox assay,NOEC,ONE-BLUE_C02_IBR26_ST01_SW_000001,\"OBA-ST01-S-ECOTOX-A, OBA-ST01-S-ECOTOX-B\",≥121.2,MICROTOX_004
Microtox assay,EC50,ONE-BLUE_C02_IBR26_ST01_SW_000001,\"OBA-ST01-S-ECOTOX-A, OBA-ST01-S-ECOTOX-B\",18.25,MICROTOX_006
";
    assert_eq!(csv, expected);
    let analyses: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("analyses_") && name.ends_with(".csv"))
        .collect();
    let [analyses] = analyses.as_slice() else {
        panic!("one analyses CSV file expected: {analyses:?}");
    };
    let analyses = std::fs::read_to_string(dir.join(analyses)).unwrap();
    let expected = "analysis_id,analysis_type,analysis_label
MICROTOX_004,Bioassay,Microtox assay – NOEC
MICROTOX_005,Bioassay,Microtox assay – EC20
MICROTOX_006,Bioassay,Microtox assay – EC50
";
    assert_eq!(analyses, expected);
    let log = std::fs::read_to_string(&log_path).unwrap();
    let logged = [
        "✅ Analyses numbered after those of \"first.xlsx\": MICROTOX 3",
        "into one row per result: 2 row(s) of 3 analysis(es) (MICROTOX_004 to MICROTOX_006); 1 NA or - (no result) cell(s) skipped.",
        "✅ 3 analysis(es) validated with the data dictionary \"Analyses\"",
    ];
    for line in logged {
        assert!(log.contains(line), "{line}\n{log}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Each field the importer fills in must be in its data dictionary
#[test]
fn a_bioassay_check_against_dictionaries_without_the_fields_filled_in_is_refused() {
    let cases = [
        (
            BIOASSAYS_DICTIONARY.replace("\"analysis_id\"", "\"other_id\""),
            ANALYSES_DICTIONARY.to_string(),
            "The data dictionary has no field named \"analysis_id\", which the importer fills in from the bioassay results with --unpivot-bioassay. Add it to the data dictionary and try again.",
        ),
        (
            BIOASSAYS_DICTIONARY.to_string(),
            ANALYSES_DICTIONARY.replace("\"analysis_label\"", "\"other_label\""),
            "The Analyses data dictionary: The data dictionary has no field named \"analysis_label\", which the importer fills in with the analyses of the bioassay results. Add it to the data dictionary and try again.",
        ),
    ];
    for (bioassays, analyses, expected) in cases {
        let dir = new_run_dir("check-bioassay-missing-field");
        std::fs::write(dir.join("bioassays.json"), bioassays).unwrap();
        std::fs::write(dir.join("analyses.json"), analyses).unwrap();
        std::fs::write(dir.join("samples.csv"), SAMPLES_CSV).unwrap();

        let output = check_in(
            &dir,
            &bioassay_workbook("Microtox assay"),
            &[
                "--dictionary-file",
                "bioassays.json",
                "--sheet-name",
                "Bioassays",
                "--unpivot-bioassay",
                "--sample-codes-from",
                "samples.csv",
                "--analyses-dictionary-file",
                "analyses.json",
            ],
        );

        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{stderr}");
        assert!(stderr.contains(expected), "{expected}\n{stderr}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
