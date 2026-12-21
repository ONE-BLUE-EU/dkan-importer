//! Whole imports against a fake DKAN and a fake environment: no network, no files, no terminal.

use dkan_importer::dkan::{DistributionAdded, Dkan, HttpsUrl, NewDistribution};
use dkan_importer::import::{
    Campaign, Environment, Import, Mode, SheetNames, Unpivoting, Upload, VALIDATION_REPORT_TITLE,
    run,
};
use dkan_importer::model::DataDictionary;
use dkan_importer::run_log::RunLog;
use excel_core::anyhow::{self, Result};
use excel_core::serde_json::{Value, json};
use excel_core::test_utils::Cell::{Empty, Number, Text};
use excel_core::test_utils::{Cell, test_workbook, test_workbook_with_sheets};
use excel_core::{DEFAULT_MARKER_LIMITS, DEFAULT_VALUES_MARKERS, Unpivot};
use std::cell::RefCell;
use std::io;
use std::rc::Rc;

const BASE_URL: &str = "https://dkan.example";
const DATASET_TITLE: &str = "Samples dataset";
const CSV_FILE_NAME: &str = "samples_ds-1.csv";
const FILE_URL: &str = "https://dkan.example/files/samples_ds-1.csv";
const DICTIONARY_URL: &str =
    "https://dkan.example/api/1/metastore/schemas/data-dictionary/items/dd-1";

/// A call the import made to DKAN
#[derive(Debug, Clone, PartialEq)]
enum Call {
    CheckLogin,
    DatasetTitle(String),
    DataDictionary(String),
    Upload {
        file_name: String,
        csv: String,
    },
    AddDistribution {
        dataset_id: String,
        file_name: String,
        file_url: String,
        data_dictionary_url: String,
    },
    Delete(String),
}

/// A DKAN call that can be made to fail
#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Login,
    DatasetTitle,
    DataDictionary,
    Upload,
    AddDistribution,
    Delete,
}

/// DKAN, recording the calls it gets
struct FakeDkan {
    calls: Rc<RefCell<Vec<Call>>>,
    /// The data dictionary's `data`, as DKAN serves it
    dictionary: Value,
    /// The CSV distribution the data dictionary already describes, if any
    previous: Option<&'static str>,
    fails: Option<Step>,
    /// Other data dictionaries' `data`, by identifier, such as the Analyses one
    others: Vec<(&'static str, Value)>,
}

impl FakeDkan {
    fn call(&self, call: Call, step: Step) -> Result<()> {
        self.calls.borrow_mut().push(call);
        match self.fails {
            Some(failing) if failing == step => Err(anyhow::anyhow!("DKAN refused the {step:?}")),
            _ => Ok(()),
        }
    }
}

impl Dkan for FakeDkan {
    fn check_login(&self) -> Result<()> {
        self.call(Call::CheckLogin, Step::Login)
    }

    fn dataset_title(&self, dataset_id: &str) -> Result<String> {
        self.call(
            Call::DatasetTitle(dataset_id.to_string()),
            Step::DatasetTitle,
        )?;
        Ok(DATASET_TITLE.to_string())
    }

    fn data_dictionary(&self, id: &str) -> Result<DataDictionary> {
        self.call(Call::DataDictionary(id.to_string()), Step::DataDictionary)?;
        let (identifier, data) = self
            .others
            .iter()
            .find(|(identifier, _)| *identifier == id)
            .map_or(("dd-1", &self.dictionary), |(identifier, data)| {
                (*identifier, data)
            });
        let items = json!([{"identifier": identifier, "data": data}]).to_string();
        DataDictionary::from_items(id, &items)
    }

    fn upload_csv(&self, file_name: &str, csv: Vec<u8>) -> Result<String> {
        let call = Call::Upload {
            file_name: file_name.to_string(),
            csv: String::from_utf8(csv)?,
        };
        self.call(call, Step::Upload)?;
        Ok(FILE_URL.to_string())
    }

    fn add_distribution(
        &self,
        dataset_id: &str,
        new: NewDistribution<'_>,
    ) -> Result<DistributionAdded> {
        let call = Call::AddDistribution {
            dataset_id: dataset_id.to_string(),
            file_name: new.file_name.to_string(),
            file_url: new.file_url.to_string(),
            data_dictionary_url: new.data_dictionary_url.to_string(),
        };
        self.call(call, Step::AddDistribution)?;
        Ok(DistributionAdded {
            dataset_title: DATASET_TITLE.to_string(),
            previous_csv_filename: self.previous.map(String::from),
        })
    }

    fn delete_file(&self, file_name: &str) -> Result<()> {
        self.call(Call::Delete(file_name.to_string()), Step::Delete)
    }
}

/// The world outside the importer, recording what the import asks of it
struct FakeEnvironment {
    /// The Excel file's bytes; `None` when it cannot be read
    excel: Option<Vec<u8>>,
    /// The bytes of the Master data index at [`INDEX_PATH`]; `None` when it cannot be read
    index: Option<Vec<u8>>,
    /// The bytes of the data dictionary file at [`DICTIONARY_PATH`]; `None` when it cannot be read
    dictionary_file: Option<Vec<u8>>,
    /// Other Excel files, by path, such as those to number after
    others: Vec<(String, Vec<u8>)>,
    /// Handed over once, on connecting
    dkan: Option<FakeDkan>,
    /// The base URL and user of each connection
    connections: Vec<(String, String)>,
    /// Each entry appended to the error log: its title and details
    error_log: Vec<(String, String)>,
    error_log_fails: bool,
    /// Each CSV file saved: its name and contents
    saved_csv: Vec<(String, String)>,
    saving_csv_fails: bool,
}

impl Environment for FakeEnvironment {
    type Dkan = FakeDkan;

    fn read_file(&mut self, path: &str) -> io::Result<Vec<u8>> {
        if let Some((_, bytes)) = self.others.iter().find(|(p, _)| p == path) {
            return Ok(bytes.clone());
        }
        // A CSV file is only one of the others
        let file = match path {
            INDEX_PATH => &self.index,
            DICTIONARY_PATH => &self.dictionary_file,
            _ if path.ends_with(".csv") => &None,
            _ => &self.excel,
        };
        file.clone()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("no file {path}")))
    }

    fn connect(&mut self, base_url: HttpsUrl, username: &str) -> Result<FakeDkan> {
        self.connections
            .push((base_url.to_string(), username.to_string()));
        self.dkan
            .take()
            .ok_or_else(|| anyhow::anyhow!("connected twice"))
    }

    fn save_csv(&mut self, file_name: &str, csv: &[u8]) -> io::Result<()> {
        if self.saving_csv_fails {
            return Err(io::Error::other("disk full"));
        }
        self.saved_csv.push((
            file_name.to_string(),
            String::from_utf8_lossy(csv).to_string(),
        ));
        Ok(())
    }

    fn append_error_log(&mut self, title: &str, details: &str) -> io::Result<()> {
        if self.error_log_fails {
            return Err(io::Error::other("disk full"));
        }
        self.error_log
            .push((title.to_string(), details.to_string()));
        Ok(())
    }
}

/// What a run did
struct Outcome {
    /// The error that stopped it, if any, as printed
    error: Option<String>,
    calls: Vec<Call>,
    log: String,
    stdout: String,
    stderr: String,
    connections: Vec<(String, String)>,
    error_log: Vec<(String, String)>,
    saved_csv: Vec<(String, String)>,
}

/// A sample sheet's data dictionary: Sample ID (required) and Depth
fn samples_dictionary() -> Value {
    json!({
        "title": "Samples",
        "fields": [
            {"name": "sample_id", "title": "Sample ID", "type": "string",
             "constraints": {"required": true}},
            {"name": "depth", "title": "Depth", "type": "number"},
        ],
    })
}

fn samples_sheet(rows: Vec<Vec<Cell>>) -> Vec<u8> {
    let mut sheet = vec![vec![Text("Sample ID"), Text("Depth")]];
    sheet.extend(rows);
    test_workbook(&sheet)
}

fn valid_sheet() -> Vec<u8> {
    samples_sheet(vec![vec![Text("S1"), Number(1.5)], vec![Text("S2"), Empty]])
}

/// The CSV uploaded for [`valid_sheet`], headed by the dictionary names
const VALID_CSV: &str = "sample_id,depth\nS1,1.5\nS2,000000000000.000000\n";

fn import() -> Import {
    Import {
        excel_file: "samples.xlsx".to_string(),
        sheet_names: sheet_names(&["Sheet1"]),
        mode: Mode::Upload(upload_to(BASE_URL)),
        csv_file_name: CSV_FILE_NAME.to_string(),
        unpivot: None,
        extra_columns_to: None,
        index_file: None,
        campaign: Campaign::OfStations(None),
        sample_codes_from: None,
    }
}

/// An upload to dataset ds-1 at `base_url`, validated with data dictionary dd-1
fn upload_to(base_url: &str) -> Upload {
    Upload {
        base_url: base_url.to_string(),
        username: "admin".to_string(),
        dataset_id: "ds-1".to_string(),
        data_dictionary_id: "dd-1".to_string(),
    }
}

fn sheet_names(names: &[&str]) -> SheetNames {
    SheetNames::new(names.iter().map(|name| name.to_string()).collect()).unwrap()
}

fn environment(excel: Vec<u8>, dkan: FakeDkan) -> FakeEnvironment {
    FakeEnvironment {
        excel: Some(excel),
        index: None,
        dictionary_file: None,
        others: Vec::new(),
        dkan: Some(dkan),
        connections: Vec::new(),
        error_log: Vec::new(),
        error_log_fails: false,
        saved_csv: Vec::new(),
        saving_csv_fails: false,
    }
}

fn dkan(previous: Option<&'static str>, fails: Option<Step>) -> FakeDkan {
    FakeDkan {
        calls: Rc::new(RefCell::new(Vec::new())),
        dictionary: samples_dictionary(),
        previous,
        fails,
        others: Vec::new(),
    }
}

fn run_import(import: &Import, mut environment: FakeEnvironment) -> Outcome {
    let calls = environment
        .dkan
        .as_ref()
        .map(|dkan| Rc::clone(&dkan.calls))
        .unwrap_or_default();
    let mut log = RunLog::new(Vec::new(), Vec::new(), Vec::new());
    let succeeded = run(import, &mut environment, &mut log).expect("the run log must be written");
    let (log, stdout, stderr) = log.into_parts();
    let stderr = String::from_utf8(stderr).unwrap();
    // The run prints the error that stopped it, and only that, to the standard error
    let error = stderr
        .strip_prefix("❌ ")
        .map(|error| error.strip_suffix('\n').unwrap_or(error).to_string());
    assert_eq!(error.is_none(), stderr.is_empty(), "{stderr}");
    assert_eq!(succeeded, error.is_none(), "{stderr}");
    let calls = calls.borrow().clone();
    Outcome {
        error,
        calls,
        log: String::from_utf8(log).unwrap(),
        stdout: String::from_utf8(stdout).unwrap(),
        stderr,
        connections: environment.connections,
        error_log: environment.error_log,
        saved_csv: environment.saved_csv,
    }
}

/// The top of the run log, with the dataset's and the data dictionary's names as shown, followed
/// by two blank lines
fn header(dataset_name: &str, dictionary_name: &str) -> String {
    format!(
        "Excel file: samples.xlsx
Excel sheet: Sheet1
Dataset Name: {dataset_name}
Dataset ID: ds-1
Dictionary Name: {dictionary_name}
Dictionary ID: dd-1


"
    )
}

/// The dataset's and the data dictionary's names, as DKAN gives them
fn header_with_names() -> String {
    header(DATASET_TITLE, "Samples")
}

/// In place of a name, when the run stopped before DKAN could give it
const NOT_REACHED: &str = "(not read: the run stopped before reaching DKAN)";

/// The last lines of every run: what became of the CSV file and of the upload
fn closing(csv: &str, upload: &str) -> String {
    format!("\n{csv}\n{upload}\n")
}

const CSV_GENERATED: &str = "✅ CSV file saved: samples_ds-1.csv (2 row(s))";
const CSV_NOT_GENERATED: &str = "❌ CSV file not generated";
const NOTHING_UPLOADED: &str = "❌ Nothing uploaded";

/// The last lines of a run stopped before the CSV file was generated
fn nothing_done() -> String {
    closing(CSV_NOT_GENERATED, NOTHING_UPLOADED)
}

fn upload() -> Call {
    Call::Upload {
        file_name: CSV_FILE_NAME.to_string(),
        csv: VALID_CSV.to_string(),
    }
}

fn add_distribution() -> Call {
    Call::AddDistribution {
        dataset_id: "ds-1".to_string(),
        file_name: CSV_FILE_NAME.to_string(),
        file_url: FILE_URL.to_string(),
        data_dictionary_url: DICTIONARY_URL.to_string(),
    }
}

fn dataset_title() -> Call {
    Call::DatasetTitle("ds-1".to_string())
}

fn data_dictionary() -> Call {
    Call::DataDictionary("dd-1".to_string())
}

#[test]
fn a_valid_sheet_is_uploaded_and_added_as_a_new_distribution() {
    let outcome = run_import(&import(), environment(valid_sheet(), dkan(None, None)));

    assert_eq!(outcome.error, None);
    let expected = vec![
        Call::CheckLogin,
        dataset_title(),
        data_dictionary(),
        upload(),
        add_distribution(),
    ];
    assert_eq!(outcome.calls, expected);
    let expected_connections = vec![(BASE_URL.to_string(), "admin".to_string())];
    assert_eq!(outcome.connections, expected_connections);
    let closing = closing(
        CSV_GENERATED,
        "✅ Uploaded samples_ds-1.csv and added it to dataset \"Samples dataset\" (ds-1) as a new distribution",
    );
    let printed = format!("✅ Validation completed!\n{closing}");
    assert_eq!(outcome.stdout, printed);
    let logged = format!(
        "{}Every cell was imported as written.\n{printed}",
        header_with_names()
    );
    assert_eq!(outcome.log, logged);
    assert_eq!(outcome.stderr, "");
    assert!(outcome.error_log.is_empty());
    let expected = vec![(CSV_FILE_NAME.to_string(), VALID_CSV.to_string())];
    assert_eq!(outcome.saved_csv, expected);
}

#[test]
fn the_distribution_replaced_has_its_file_deleted_once_the_new_one_is_added() {
    let outcome = run_import(
        &import(),
        environment(valid_sheet(), dkan(Some("old.csv"), None)),
    );

    assert_eq!(outcome.error, None);
    let expected = vec![
        Call::CheckLogin,
        dataset_title(),
        data_dictionary(),
        upload(),
        add_distribution(),
        Call::Delete("old.csv".to_string()),
    ];
    assert_eq!(outcome.calls, expected);
    let printed = closing(
        CSV_GENERATED,
        "✅ Uploaded samples_ds-1.csv and added it to dataset \"Samples dataset\" (ds-1), replacing old.csv, whose file was deleted",
    );
    assert!(outcome.stdout.ends_with(&printed), "{}", outcome.stdout);
    assert!(outcome.log.ends_with(&printed), "{}", outcome.log);
}

#[test]
fn a_url_that_is_not_https_stops_the_run_before_reading_the_file_or_connecting() {
    let mut import = import();
    import.mode = Mode::Upload(upload_to("http://dkan.example"));
    let mut environment = environment(valid_sheet(), dkan(None, None));
    // Reading the file would fail, so the URL must be refused first
    environment.excel = None;

    let outcome = run_import(&import, environment);

    let expected = "The URL must be https. The provided URL is: http://dkan.example";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    assert!(outcome.connections.is_empty());
    assert!(outcome.calls.is_empty());
    let logged = format!(
        "{}❌ {expected}\n{}",
        header(NOT_REACHED, NOT_REACHED),
        nothing_done()
    );
    assert_eq!(outcome.log, logged);
    assert_eq!(outcome.stdout, nothing_done());
}

#[test]
fn an_unreadable_excel_file_stops_the_run_before_asking_for_the_password() {
    let mut environment = environment(valid_sheet(), dkan(None, None));
    environment.excel = None;

    let outcome = run_import(&import(), environment);

    let expected = "Cannot read the Excel file \"samples.xlsx\": no file samples.xlsx";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    assert!(outcome.connections.is_empty());
    assert!(outcome.calls.is_empty());
    let logged = format!(
        "{}❌ {expected}\n{}",
        header(NOT_REACHED, NOT_REACHED),
        nothing_done()
    );
    assert_eq!(outcome.log, logged);
}

#[test]
fn a_rejected_login_stops_the_run_before_the_data_dictionary() {
    let outcome = run_import(
        &import(),
        environment(valid_sheet(), dkan(None, Some(Step::Login))),
    );

    assert_eq!(outcome.error.as_deref(), Some("DKAN refused the Login"));
    assert_eq!(outcome.calls, vec![Call::CheckLogin]);
    assert_eq!(outcome.stdout, nothing_done());
    let logged = format!(
        "{}❌ DKAN refused the Login\n{}",
        header(NOT_REACHED, NOT_REACHED),
        nothing_done()
    );
    assert_eq!(outcome.log, logged);
}

#[test]
fn a_data_dictionary_that_cannot_be_read_stops_the_run_before_the_upload() {
    let outcome = run_import(
        &import(),
        environment(valid_sheet(), dkan(None, Some(Step::DataDictionary))),
    );

    assert_eq!(
        outcome.error.as_deref(),
        Some("DKAN refused the DataDictionary")
    );
    assert_eq!(
        outcome.calls,
        vec![Call::CheckLogin, dataset_title(), data_dictionary()]
    );
    let expected = format!(
        "{}❌ DKAN refused the DataDictionary\n{}",
        header(DATASET_TITLE, "(not read: DKAN refused the DataDictionary)"),
        nothing_done()
    );
    assert_eq!(outcome.log, expected);
}

fn invalid_sheet() -> Vec<u8> {
    samples_sheet(vec![
        vec![Text("S1"), Number(1.5)],
        vec![Text("S2"), Text("deep")],
    ])
}

#[test]
fn rows_failing_validation_go_to_the_error_log_and_nothing_is_uploaded() {
    let outcome = run_import(&import(), environment(invalid_sheet(), dkan(None, None)));

    let expected =
        "Excel validation failed with 1 error(s) across 1 row(s). Check the error log for details.";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    assert_eq!(
        outcome.calls,
        vec![Call::CheckLogin, dataset_title(), data_dictionary()]
    );
    let [(title, report)] = outcome.error_log.as_slice() else {
        panic!("one entry expected: {:?}", outcome.error_log);
    };
    assert_eq!(title, VALIDATION_REPORT_TITLE);
    // Headed like the run log, so the entry names the run it comes from
    let expected_start = format!("{}=====", header_with_names());
    assert!(report.starts_with(&expected_start), "{report}");
    assert!(report.contains("Row 3: 1 error(s)\n"), "{report}");
    assert!(report.contains("\"deep\""), "{report}");
    assert!(
        outcome.stdout.ends_with(&nothing_done()),
        "{}",
        outcome.stdout
    );
    assert!(outcome.log.ends_with(&nothing_done()), "{}", outcome.log);
    assert!(outcome.saved_csv.is_empty());
}

#[test]
fn when_the_error_log_cannot_be_written_the_details_are_in_the_error() {
    let mut environment = environment(invalid_sheet(), dkan(None, None));
    environment.error_log_fails = true;

    let outcome = run_import(&import(), environment);

    let error = outcome.error.expect("the invalid row must stop the run");
    let expected = "Excel validation failed with 1 error(s) across 1 row(s). The error log could not be written (disk full), so the details follow:\n";
    assert!(error.starts_with(expected), "{error}");
    assert!(error.contains("Row 3: 1 error(s)\n"), "{error}");
    assert!(!error.contains("Check the error log"), "{error}");
    assert_eq!(
        outcome.calls,
        vec![Call::CheckLogin, dataset_title(), data_dictionary()]
    );
}

/// An unpivoted analytical sheet's data dictionary
fn analytical_dictionary() -> Value {
    let field = |title: &str, kind: &str| json!({"name": title, "title": title, "type": kind});
    json!({
        "title": "Analytical results",
        "fields": [
            field("Substance", "string"),
            field("Identification Level", "string"),
            field("Detection characterisation", "string"),
            field("Concentration units", "string"),
            field("Limit of detection", "number"),
            field("Limit of quantification", "number"),
            field("Sample Tag", "string"),
            field("Concentration", "string"),
        ],
    })
}

fn unpivot() -> Unpivot {
    Unpivot {
        headers_column: "Sample Tag".to_string(),
        values_column: "Concentration".to_string(),
        values_markers: DEFAULT_VALUES_MARKERS.map(String::from).to_vec(),
        marker_limits: DEFAULT_MARKER_LIMITS
            .iter()
            .map(|limit| limit.parse().unwrap())
            .collect(),
    }
}

/// Only an ng/mL row whose values an ng/L row holds is skipped
#[test]
fn an_ng_ml_row_without_its_ng_l_row_is_logged_and_uploaded_in_ng_ml() {
    let sheet = test_workbook(&[
        vec![
            Text("Substance"),
            Text("Identification Level"),
            Text("Detection characterisation"),
            Text("Concentration units"),
            Text("Limit of detection"),
            Text("Limit of quantification"),
            Text("ST01"),
        ],
        vec![
            Text("Okadaic acid"),
            Number(2.0),
            Empty,
            Text("ng/mL"),
            Number(0.0001),
            Number(0.00025),
            Number(0.0003),
        ],
    ]);
    let mut dkan = dkan(None, None);
    dkan.dictionary = analytical_dictionary();
    let mut import = import();
    import.unpivot = Some(Unpivoting::Chemistry(unpivot()));

    let outcome = run_import(&import, environment(sheet, dkan));

    assert_eq!(outcome.error, None);
    let logged = "1 row(s) in units also held converted (ng/mL as ng/L, µg/m3 as ng/m3, µg/g as ng/g): 0 skipped, as another row holds their values, and 1 imported as written, as none does:
  row 2: imported in ng/mL, as the sheet has no ng/L row to hold its values
";
    assert!(outcome.log.contains(logged), "{}", outcome.log);
    assert!(outcome.stdout.contains(": 1 row(s)."), "{}", outcome.stdout);
    let csv = "Substance,Identification Level,Detection characterisation,Concentration units,Limit of detection,Limit of quantification,Sample Tag,Concentration
Okadaic acid,2,detected quantitatively,ng/mL,0.0001,0.00025,ST01,0.0003
";
    let [(_, saved)] = outcome.saved_csv.as_slice() else {
        panic!("one CSV file expected: {:?}", outcome.saved_csv);
    };
    assert_eq!(saved, csv);
    assert!(
        outcome
            .calls
            .iter()
            .any(|call| matches!(call, Call::Upload { .. })),
        "{:?}",
        outcome.calls
    );
}

#[test]
fn a_failed_upload_stops_the_run_before_the_distribution_is_added() {
    let outcome = run_import(
        &import(),
        environment(valid_sheet(), dkan(Some("old.csv"), Some(Step::Upload))),
    );

    assert_eq!(outcome.error.as_deref(), Some("DKAN refused the Upload"));
    let expected = vec![
        Call::CheckLogin,
        dataset_title(),
        data_dictionary(),
        upload(),
    ];
    assert_eq!(outcome.calls, expected);
    let printed = closing(CSV_GENERATED, NOTHING_UPLOADED);
    assert!(outcome.stdout.ends_with(&printed), "{}", outcome.stdout);
    assert!(outcome.log.ends_with(&printed), "{}", outcome.log);
    // Saved before the upload, so the file sent is there to open
    let expected = vec![(CSV_FILE_NAME.to_string(), VALID_CSV.to_string())];
    assert_eq!(outcome.saved_csv, expected);
}

/// Nothing is uploaded that is not also saved
#[test]
fn a_csv_file_that_cannot_be_saved_stops_the_run_before_the_upload() {
    let mut environment = environment(valid_sheet(), dkan(None, None));
    environment.saving_csv_fails = true;

    let outcome = run_import(&import(), environment);

    let expected = "Cannot save the CSV file \"samples_ds-1.csv\": disk full";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    let expected = vec![Call::CheckLogin, dataset_title(), data_dictionary()];
    assert_eq!(outcome.calls, expected);
    let printed = closing(
        "❌ CSV file generated (2 row(s)), but not saved as samples_ds-1.csv",
        NOTHING_UPLOADED,
    );
    assert!(outcome.stdout.ends_with(&printed), "{}", outcome.stdout);
    assert!(outcome.log.ends_with(&printed), "{}", outcome.log);
}

#[test]
fn a_distribution_not_added_stops_the_run_before_the_previous_file_is_deleted() {
    let outcome = run_import(
        &import(),
        environment(
            valid_sheet(),
            dkan(Some("old.csv"), Some(Step::AddDistribution)),
        ),
    );

    assert_eq!(
        outcome.error.as_deref(),
        Some("DKAN refused the AddDistribution")
    );
    let expected = vec![
        Call::CheckLogin,
        dataset_title(),
        data_dictionary(),
        upload(),
        add_distribution(),
    ];
    assert_eq!(outcome.calls, expected);
    let printed = closing(
        CSV_GENERATED,
        "❌ Uploaded samples_ds-1.csv to https://dkan.example/files/samples_ds-1.csv, but not added to dataset ds-1",
    );
    assert!(outcome.stdout.ends_with(&printed), "{}", outcome.stdout);
    assert!(outcome.log.ends_with(&printed), "{}", outcome.log);
}

#[test]
fn a_previous_file_not_deleted_stops_the_run_after_the_distribution_is_added() {
    let outcome = run_import(
        &import(),
        environment(valid_sheet(), dkan(Some("old.csv"), Some(Step::Delete))),
    );

    assert_eq!(outcome.error.as_deref(), Some("DKAN refused the Delete"));
    assert_eq!(
        outcome.calls.last(),
        Some(&Call::Delete("old.csv".to_string()))
    );
    let printed = closing(
        CSV_GENERATED,
        "⚠️  Uploaded samples_ds-1.csv and added it to dataset \"Samples dataset\" (ds-1), replacing old.csv, whose file could not be deleted",
    );
    assert!(outcome.stdout.ends_with(&printed), "{}", outcome.stdout);
    assert!(outcome.log.ends_with(&printed), "{}", outcome.log);
}

/// The name is only for the run log: a dataset whose name cannot be read is still imported into,
/// the reason taking the name's place
#[test]
fn a_dataset_name_that_cannot_be_read_is_explained_at_the_top_and_the_run_goes_on() {
    let outcome = run_import(
        &import(),
        environment(valid_sheet(), dkan(None, Some(Step::DatasetTitle))),
    );

    assert_eq!(outcome.error, None);
    let expected = format!(
        "{}Every cell was imported as written.\n",
        header("(not read: DKAN refused the DatasetTitle)", "Samples")
    );
    assert!(outcome.log.starts_with(&expected), "{}", outcome.log);
    let expected = vec![
        Call::CheckLogin,
        dataset_title(),
        data_dictionary(),
        upload(),
        add_distribution(),
    ];
    assert_eq!(outcome.calls, expected);
}

/// The top of the log names the dataset and the data dictionary in every run that reached DKAN,
/// even one stopped later
#[test]
fn the_top_of_the_log_has_the_names_in_a_run_stopped_after_reaching_dkan() {
    let outcome = run_import(&import(), environment(invalid_sheet(), dkan(None, None)));

    assert!(outcome.error.is_some());
    assert!(
        outcome.log.starts_with(&header_with_names()),
        "{}",
        outcome.log
    );
}

/// The top of the log names the file without its directories; an error names the whole path
#[test]
fn the_top_of_the_log_names_the_file_without_its_path() {
    let mut import = import();
    import.excel_file = "data/2026/samples.xlsx".to_string();
    let mut environment = environment(valid_sheet(), dkan(None, None));
    environment.excel = None;

    let outcome = run_import(&import, environment);

    assert!(
        outcome.log.starts_with("Excel file: samples.xlsx\n"),
        "{}",
        outcome.log
    );
    let expected =
        "Cannot read the Excel file \"data/2026/samples.xlsx\": no file data/2026/samples.xlsx";
    assert_eq!(outcome.error.as_deref(), Some(expected));
}

/// The questions to the data owners are printed as well as logged, numbered
#[test]
fn the_questions_are_printed_and_logged_numbered() {
    let sheet = test_workbook(&[
        vec![
            Text("Substance"),
            Text("Identification Level"),
            Text("Detection characterisation"),
            Text("Concentration units"),
            Text("Limit of detection"),
            Text("Limit of quantification"),
            Text("ST01"),
        ],
        vec![
            Text("Okadaic acid"),
            Number(2.0),
            Empty,
            Text("ng/L"),
            Number(0.1),
            Number(0.25),
            Text("<LOQ"),
        ],
    ]);
    let mut dkan = dkan(None, None);
    dkan.dictionary = analytical_dictionary();
    let mut import = import();
    import.unpivot = Some(Unpivoting::Chemistry(unpivot()));

    let outcome = run_import(&import, environment(sheet, dkan));

    assert_eq!(outcome.error, None);
    let questions = "Questions to data owners:
Q1 (1 cell): Results between the Limit of detection and the Limit of quantification, and \"<LOQ\" and \"<MLOQ\" results, are imported as \"detected, not quantified\". The template's dropdown list does not have this value: it has \"detected semiquantitatively\". Which should be used?
";
    assert!(outcome.stdout.contains(questions), "{}", outcome.stdout);
    assert!(outcome.log.contains(questions), "{}", outcome.log);
    assert!(!outcome.log.contains("see the run log"), "{}", outcome.log);
}

/// A workbook with sample sheets "Water", "Air" and "Reordered", whose columns are in another
/// order; with an invalid Depth in Water's row 3 and Air's row 2 when `invalid`
fn samples_workbook(invalid: bool) -> Vec<u8> {
    let headers = || vec![Text("Sample ID"), Text("Depth")];
    let depth = |value: f64| if invalid { Text("deep") } else { Number(value) };
    let water = [
        headers(),
        vec![Text("W1"), Number(1.5)],
        vec![Text("W2"), depth(2.0)],
    ];
    let air = [headers(), vec![Text("A1"), depth(0.5)]];
    let reordered = [
        vec![Text("Depth"), Text("Sample ID")],
        vec![Text("deep"), Text("R1")],
    ];
    test_workbook_with_sheets(&[("Water", &water), ("Air", &air), ("Reordered", &reordered)])
}

fn merging(names: &[&str]) -> Import {
    let mut import = import();
    import.sheet_names = sheet_names(names);
    import
}

#[test]
fn several_sheets_are_merged_into_one_csv_file_in_the_order_given() {
    let outcome = run_import(
        &merging(&["Air", "Water"]),
        environment(samples_workbook(false), dkan(None, None)),
    );

    assert_eq!(outcome.error, None);
    let csv = "sample_id,depth\nA1,0.5\nW1,1.5\nW2,2\n";
    let expected = vec![(CSV_FILE_NAME.to_string(), csv.to_string())];
    assert_eq!(outcome.saved_csv, expected);
    let expected = Call::Upload {
        file_name: CSV_FILE_NAME.to_string(),
        csv: csv.to_string(),
    };
    assert_eq!(outcome.calls.get(3), Some(&expected));
    let printed = "Sheet \"Air\":
Sheet \"Water\":
✅ Merging 2 sheets into one CSV file: 3 row(s)
✅ Validation completed!
";
    assert!(outcome.stdout.starts_with(printed), "{}", outcome.stdout);
    let logged = "Excel file: samples.xlsx
Excel sheet: Air
Excel sheet: Water
Dataset Name: Samples dataset
Dataset ID: ds-1
Dictionary Name: Samples
Dictionary ID: dd-1


Sheet \"Air\":
Every cell was imported as written.
Sheet \"Water\":
Every cell was imported as written.
✅ Merging 2 sheets into one CSV file: 3 row(s)
";
    assert!(outcome.log.starts_with(logged), "{}", outcome.log);
    assert!(
        outcome
            .log
            .contains("✅ CSV file saved: samples_ds-1.csv (3 row(s))\n"),
        "{}",
        outcome.log
    );
}

/// One run lists all there is to correct: every sheet is validated before the run stops
#[test]
fn every_sheet_refused_is_reported_and_nothing_is_uploaded() {
    let outcome = run_import(
        &merging(&["Water", "Air"]),
        environment(samples_workbook(true), dkan(None, None)),
    );

    let expected = "Sheet \"Water\": Excel validation failed with 1 error(s) across 1 row(s). Check the error log for details.
Sheet \"Air\": Excel validation failed with 1 error(s) across 1 row(s). Check the error log for details.";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    let titles: Vec<&str> = outcome
        .error_log
        .iter()
        .map(|(title, _)| title.as_str())
        .collect();
    let expected = vec![
        "Excel Validation Error Report: sheet \"Water\"",
        "Excel Validation Error Report: sheet \"Air\"",
    ];
    assert_eq!(titles, expected);
    let reports: Vec<&str> = outcome
        .error_log
        .iter()
        .map(|(_, report)| report.as_str())
        .collect();
    // Each sheet's entry headed like the run log, naming every sheet of the run
    let expected_header = header_with_names().replace(
        "Excel sheet: Sheet1\n",
        "Excel sheet: Water\nExcel sheet: Air\n",
    );
    for report in &reports {
        assert!(report.starts_with(&expected_header), "{report}");
    }
    assert!(reports[0].contains("Row 3: 1 error(s)\n"), "{reports:?}");
    assert!(reports[1].contains("Row 2: 1 error(s)\n"), "{reports:?}");
    assert_eq!(
        outcome.calls,
        vec![Call::CheckLogin, dataset_title(), data_dictionary()]
    );
    assert!(outcome.saved_csv.is_empty());
    assert!(outcome.log.ends_with(&nothing_done()), "{}", outcome.log);
}

/// One valid sheet among refused ones is not uploaded alone
#[test]
fn a_valid_sheet_is_not_uploaded_when_another_is_refused() {
    let mut workbook_import = merging(&["Water", "Air"]);
    workbook_import.sheet_names = sheet_names(&["Sheet1", "Air"]);
    let invalid = [
        vec![Text("Sample ID"), Text("Depth")],
        vec![Text("A1"), Text("deep")],
    ];
    let valid = [
        vec![Text("Sample ID"), Text("Depth")],
        vec![Text("S1"), Number(1.0)],
    ];
    let workbook = test_workbook_with_sheets(&[("Sheet1", &valid), ("Air", &invalid)]);

    let outcome = run_import(&workbook_import, environment(workbook, dkan(None, None)));

    let expected = "Sheet \"Air\": Excel validation failed with 1 error(s) across 1 row(s). Check the error log for details.";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    assert_eq!(
        outcome.calls,
        vec![Call::CheckLogin, dataset_title(), data_dictionary()]
    );
    assert!(outcome.saved_csv.is_empty());
}

/// Before validating: the rows of sheets that cannot be merged are not worth correcting yet
#[test]
fn sheets_whose_columns_differ_stop_the_run_before_validation() {
    let outcome = run_import(
        &merging(&["Water", "Reordered"]),
        environment(samples_workbook(false), dkan(None, None)),
    );

    let expected = "The sheet \"Reordered\" has the columns Depth, Sample ID, but the sheet \"Water\" has Sample ID, Depth: only sheets with the same columns, in the same order, can be merged.";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    // Reordered's Depth "deep" would fail validation
    assert!(outcome.error_log.is_empty(), "{:?}", outcome.error_log);
    assert!(
        !outcome.log.contains("Validation completed"),
        "{}",
        outcome.log
    );
    assert_eq!(
        outcome.calls,
        vec![Call::CheckLogin, dataset_title(), data_dictionary()]
    );
}

#[test]
fn a_missing_sheet_among_those_given_stops_the_run_before_the_upload() {
    let outcome = run_import(
        &merging(&["Water", "Soil"]),
        environment(samples_workbook(false), dkan(None, None)),
    );

    let error = outcome.error.expect("the missing sheet must stop the run");
    assert!(error.contains("Soil"), "{error}");
    assert_eq!(
        outcome.calls,
        vec![Call::CheckLogin, dataset_title(), data_dictionary()]
    );
    assert!(outcome.saved_csv.is_empty());
}

/// The path given with --index in these tests; the fake environment serves the index at it
const INDEX_PATH: &str = "data/Master data index.xlsx";

/// A Master data index with one matrix, one station and one Station mapping row
fn index_workbook() -> Vec<u8> {
    test_workbook_with_sheets(&[
        (
            "Matrix mapping",
            &[
                vec![
                    Text("Sample matrix"),
                    Text("matrix"),
                    Text("matrix_code"),
                    Text("submatrix"),
                ],
                vec![Text("seawater"), Text("Seawater"), Text("SW"), Empty],
                vec![
                    Text("bottom seawater"),
                    Text("Seawater"),
                    Text("SW"),
                    Text("bottom"),
                ],
                vec![Text("field data"), Empty, Empty, Empty],
            ],
        ),
        (
            "Stations",
            &[
                vec![
                    Text("station_id"),
                    Text("case_study_code"),
                    Text("campaign_code"),
                    Text("source_station_labels"),
                ],
                vec![Text("ST01"), Text("C01"), Text("ESP25"), Text("OBM_ST01")],
            ],
        ),
        (
            "Station mapping",
            &[
                vec![
                    Text("source_file"),
                    Text("row_start"),
                    Text("row_end"),
                    Text("campaign_code"),
                    Text("station_id"),
                ],
                vec![
                    Text("samples.xlsx"),
                    Number(2.0),
                    Number(9.0),
                    Text("ESP25"),
                    Text("ST01"),
                ],
            ],
        ),
    ])
}

fn import_with_index() -> Import {
    Import {
        index_file: Some(INDEX_PATH.to_string()),
        ..import()
    }
}

/// The top of the run log of an import given the index
fn header_with_index(dataset_name: &str, dictionary_name: &str) -> String {
    header(dataset_name, dictionary_name).replacen(
        "Excel sheet: Sheet1\n",
        "Excel sheet: Sheet1\nMaster data index: Master data index.xlsx\n",
        1,
    )
}

/// A Sample sheet's data dictionary with the fields the index fills in, but `without`
fn index_dictionary(without: Option<&str>) -> Value {
    let fields: Vec<Value> = [
        json!({"name": "sample_tag", "title": "Sample Tag", "type": "string",
               "constraints": {"required": true}}),
        json!({"name": "sample_code", "title": "Sample Code", "type": "string"}),
        json!({"name": "source_sample_code", "title": "Source Sample Code", "type": "string"}),
        // As in the Samples dictionary: the asterisk marks it required
        json!({"name": "station_label", "title": "Station Label*", "type": "string"}),
        json!({"name": "station_id", "title": "Station ID", "type": "string"}),
        json!({"name": "sample_matrix", "title": "Sample matrix*", "type": "string"}),
        json!({"name": "sub_matrix", "title": "Sub matrix", "type": "string"}),
        json!({"name": "date_of_sampling_start", "title": "Date of sampling start*", "type": "string"}),
        json!({"name": "latitude", "title": "Latitude", "type": "number"}),
        json!({"name": "longitude", "title": "Longitude", "type": "number"}),
        json!({"name": "depth_m", "title": "Depth (m)", "type": "number"}),
    ]
    .into_iter()
    .filter(|field| Some(field["name"].as_str().unwrap()) != without)
    .collect();
    json!({"title": "Samples", "fields": fields})
}

/// A sheet of these Sample Tag, Sample Code, Station Label and Sample matrix cells, each row
/// sampled at the same date, position and depth
fn matrix_sheet(rows: Vec<Vec<Cell>>) -> Vec<u8> {
    // As in the templates
    let mut sheet = vec![vec![
        Text("Sample Tag"),
        Text("Sample Code"),
        Text("Station Label *"),
        Text("Sample matrix *"),
        Text("Date of sampling start *"),
        Text("Latitude"),
        Text("Longitude"),
        Text("Depth (m)"),
    ]];
    sheet.extend(rows.into_iter().map(|mut row| {
        row.extend([
            Text("2025-07-25"),
            Text("41 23.670 N"),
            Text("002 15.727 E"),
            Number(5.0),
        ]);
        row
    }));
    test_workbook(&sheet)
}

fn index_environment(sheet: Vec<u8>, without: Option<&str>) -> FakeEnvironment {
    let mut dkan = dkan(None, None);
    dkan.dictionary = index_dictionary(without);
    let mut environment = environment(sheet, dkan);
    environment.index = Some(index_workbook());
    environment
}

#[test]
fn an_index_normalises_the_matrix_finds_the_stations_and_leaves_out_what_is_not_a_sample() {
    let sheet = matrix_sheet(vec![
        vec![
            Text("S1"),
            Text("OBM_ST01_1"),
            Text("OBM_ST01"),
            Text("Bottom Seawater"),
        ],
        vec![
            Text("S2"),
            Text("OBM_ST01_1"),
            Text("OBM_ST01"),
            Text("field data"),
        ],
        vec![Text("S3"), Empty, Text("N/A"), Text("seawater")],
        vec![
            Text("S4"),
            Text("OBM_ST01_1"),
            Text("OBM_ST01"),
            Text("Bottom Seawater"),
        ],
    ]);

    let outcome = run_import(&import_with_index(), index_environment(sheet, None));

    assert_eq!(outcome.error, None, "{:?}", outcome.error_log);
    // S1 and S4 share a Sample Code: one parent sample
    let place = "2025-07-25,41.3945,2.2621166666666666,5";
    let csv = format!("sample_tag,sample_code,source_sample_code,station_label,station_id,sample_matrix,sub_matrix,date_of_sampling_start,latitude,longitude,depth_m
S1,ONE-BLUE_C01_ESP25_ST01_SW_000001,OBM_ST01_1,OBM_ST01,ST01,Seawater,bottom,{place}
S3,ONE-BLUE_C01_ESP25_ST01_SW_000002,,N/A,ST01,Seawater,,{place}
S4,ONE-BLUE_C01_ESP25_ST01_SW_000001,OBM_ST01_1,OBM_ST01,ST01,Seawater,bottom,{place}
");
    let expected = vec![(CSV_FILE_NAME.to_string(), csv)];
    assert_eq!(outcome.saved_csv, expected);
    let summary =
        "✅ Master data index: 3 Sample matrix value(s), 1 station(s), 1 Station mapping row(s)
";
    let top = header_with_index(DATASET_TITLE, "Samples");
    assert!(
        outcome.log.starts_with(&format!("{top}{summary}")),
        "{}",
        outcome.log
    );
    let normalised = "✅ Sample matrix normalised with the Master data index in 3 row(s)
  \"Bottom Seawater\" → Seawater, sub-matrix \"bottom\": 2 row(s)
  \"seawater\" → Seawater, no sub-matrix: 1 row(s)
  \"field data\" is not a sample in the Master data index: row(s) 3 left out
✅ Station found for 3 row(s) (campaign(s) ESP25): 2 by Station Label, 1 by Station mapping row
✅ Sample code given to 3 row(s), in 2 parent sample(s)
";
    assert!(outcome.log.contains(normalised), "{}", outcome.log);
    assert!(
        outcome.stdout.contains("✅ Station found for 3 row(s)"),
        "{}",
        outcome.stdout
    );
}

#[test]
fn a_dictionary_without_a_field_the_index_fills_in_stops_the_run_before_the_upload() {
    for field in [
        "sub_matrix",
        "station_id",
        "sample_code",
        "sample_tag",
        "source_sample_code",
    ] {
        let sheet = matrix_sheet(vec![vec![
            Text("S1"),
            Empty,
            Text("OBM_ST01"),
            Text("seawater"),
        ]]);

        let outcome = run_import(&import_with_index(), index_environment(sheet, Some(field)));

        let expected = format!(
            "The data dictionary has no field named \"{field}\", which the importer fills in with the Master data index. Add it to the data dictionary and try again."
        );
        assert_eq!(outcome.error.as_deref(), Some(expected.as_str()));
        assert!(!outcome.calls.contains(&upload()), "{:?}", outcome.calls);
        assert!(outcome.saved_csv.is_empty());
    }
}

#[test]
fn a_matrix_the_index_lacks_stops_the_run_listing_its_rows() {
    let sheet = matrix_sheet(vec![
        vec![Text("S1"), Empty, Text("OBM_ST01"), Text("seawater")],
        vec![Text("S2"), Empty, Text("OBM_ST01"), Text("Snow")],
    ]);

    let outcome = run_import(&import_with_index(), index_environment(sheet, None));

    let expected = "1 Sample matrix value(s) are not in the Master data index. Add them to its Matrix mapping sheet, or correct the rows, and try again:
  \"Snow\": row(s) 3";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    assert!(outcome.saved_csv.is_empty());
    assert_eq!(
        outcome.calls,
        vec![Call::CheckLogin, dataset_title(), data_dictionary()]
    );
}

/// The validation report follows, as the template marks the Sample matrix required
#[test]
fn a_blank_matrix_stops_the_run_listing_its_rows() {
    let sheet = matrix_sheet(vec![
        vec![Text("S1"), Empty, Text("OBM_ST01"), Text("seawater")],
        vec![Text("S2"), Empty, Text("OBM_ST01"), Empty],
    ]);

    let outcome = run_import(&import_with_index(), index_environment(sheet, None));

    let expected = "Some rows have no Sample matrix, which their new Sample code needs. Fill it in and try again: row(s) 3";
    let error = outcome.error.clone().unwrap_or_default();
    assert!(error.starts_with(&format!("{expected}\n")), "{error}");
    assert!(outcome.saved_csv.is_empty());
}

/// The index of a template of two campaigns, as the Arctic one: row 2 is of ESP25, row 3 of
/// ESP26, each with a station labelled OBM_ST01
fn two_campaigns_index_workbook() -> Vec<u8> {
    test_workbook_with_sheets(&[
        (
            "Matrix mapping",
            &[
                vec![
                    Text("Sample matrix"),
                    Text("matrix"),
                    Text("matrix_code"),
                    Text("submatrix"),
                ],
                vec![Text("seawater"), Text("Seawater"), Text("SW"), Empty],
            ],
        ),
        (
            "Stations",
            &[
                vec![
                    Text("station_id"),
                    Text("case_study_code"),
                    Text("campaign_code"),
                    Text("source_station_labels"),
                ],
                vec![Text("ST01"), Text("C01"), Text("ESP25"), Text("OBM_ST01")],
                vec![Text("ST01"), Text("C01"), Text("ESP26"), Text("OBM_ST01")],
            ],
        ),
        (
            "Station mapping",
            &[
                vec![
                    Text("source_file"),
                    Text("row_start"),
                    Text("row_end"),
                    Text("campaign_code"),
                    Text("station_id"),
                ],
                vec![
                    Text("samples.xlsx"),
                    Number(2.0),
                    Number(2.0),
                    Text("ESP25"),
                    Text("ST01"),
                ],
                vec![
                    Text("samples.xlsx"),
                    Number(3.0),
                    Number(3.0),
                    Text("ESP26"),
                    Text("ST01"),
                ],
            ],
        ),
    ])
}

fn two_campaigns_sheet() -> Vec<u8> {
    matrix_sheet(vec![
        vec![Text("S1"), Empty, Text("OBM_ST01"), Text("seawater")],
        vec![Text("S2"), Empty, Text("OBM_ST01"), Text("seawater")],
    ])
}

fn two_campaigns_environment() -> FakeEnvironment {
    let mut environment = index_environment(two_campaigns_sheet(), None);
    environment.index = Some(two_campaigns_index_workbook());
    environment
}

/// Each campaign has a dataset of its own
#[test]
fn only_the_rows_of_the_campaign_given_are_imported() {
    let import = Import {
        campaign: Campaign::OfStations(Some("ESP26".to_string())),
        ..import_with_index()
    };

    let outcome = run_import(&import, two_campaigns_environment());

    assert_eq!(outcome.error, None, "{:?}", outcome.error_log);
    let csv = "sample_tag,sample_code,source_sample_code,station_label,station_id,sample_matrix,sub_matrix,date_of_sampling_start,latitude,longitude,depth_m
S2,ONE-BLUE_C01_ESP26_ST01_SW_000001,,OBM_ST01,ST01,Seawater,,2025-07-25,41.3945,2.2621166666666666,5
";
    assert_eq!(
        outcome.saved_csv,
        vec![(CSV_FILE_NAME.to_string(), csv.to_string())]
    );
    let logged = "
  Rows of campaign ESP25 left out, as only ESP26 is imported: row(s) 2
✅ Sample code given to 1 row(s), in 1 parent sample(s)
";
    assert!(outcome.log.contains(logged), "{}", outcome.log);
}

/// A Biota site of no campaign, BAL-01 (label "BAL-01"), giving rows 2-3 of samples.xlsx in
/// Station mapping rows without a campaign
fn biota_index_workbook() -> Vec<u8> {
    test_workbook_with_sheets(&[
        (
            "Matrix mapping",
            &[
                vec![
                    Text("Sample matrix"),
                    Text("matrix"),
                    Text("matrix_code"),
                    Text("submatrix"),
                ],
                vec![Text("biota"), Text("Biota"), Text("BIO"), Empty],
            ],
        ),
        (
            "Stations",
            &[
                vec![
                    Text("station_id"),
                    Text("case_study_code"),
                    Text("campaign_code"),
                    Text("source_station_labels"),
                ],
                vec![Text("BAL-01"), Text("C01"), Empty, Text("BAL-01")],
            ],
        ),
        (
            "Station mapping",
            &[
                vec![
                    Text("source_file"),
                    Text("row_start"),
                    Text("row_end"),
                    Text("campaign_code"),
                    Text("station_id"),
                ],
                vec![
                    Text("samples.xlsx"),
                    Number(2.0),
                    Number(3.0),
                    Empty,
                    Text("BAL-01"),
                ],
            ],
        ),
    ])
}

/// As the Biota templates: a place name as label, and the Case study and Campaign code columns
fn biota_sheet(rows: [[&'static str; 3]; 2]) -> Vec<u8> {
    let mut sheet = vec![vec![
        Text("Sample Tag"),
        Text("Sample Code"),
        Text("Station Label *"),
        Text("Sample matrix *"),
        Text("Date of sampling start *"),
        Text("Latitude"),
        Text("Longitude"),
        Text("Depth (m)"),
        Text("Case study"),
        Text("Campaign code"),
    ]];
    sheet.extend(rows.into_iter().map(|[tag, case_study, campaign]| {
        vec![
            Text(tag),
            Empty,
            Text("Pantaleu"),
            Text("biota"),
            Text("2024-05-10"),
            Number(39.57695),
            Number(2.348687),
            Empty,
            Text(case_study),
            Text(campaign),
        ]
    }));
    test_workbook(&sheet)
}

/// The dictionary has the two columns, which the Samples one moves with --extra-columns-to
fn biota_environment(sheet: Vec<u8>) -> FakeEnvironment {
    let mut environment = index_environment(sheet, None);
    environment.index = Some(biota_index_workbook());
    let fields = environment
        .dkan
        .as_mut()
        .unwrap()
        .dictionary
        .get_mut("fields")
        .and_then(Value::as_array_mut)
        .unwrap();
    fields.push(json!({"name": "case_study", "title": "Case study", "type": "string"}));
    fields.push(json!({"name": "campaign_code", "title": "Campaign code", "type": "string"}));
    environment
}

/// The Biota templates: their stations have no campaign, and each row says its own
#[test]
fn with_codes_from_columns_each_row_takes_its_own_case_study_and_campaign() {
    let import = Import {
        campaign: Campaign::FromColumns,
        ..import_with_index()
    };
    let sheet = biota_sheet([["T1", "C01", "IBR25"], ["T2", "C01", "IBR26"]]);

    let outcome = run_import(&import, biota_environment(sheet));

    assert_eq!(outcome.error, None, "{:?}", outcome.error_log);
    let csv = &outcome.saved_csv.first().unwrap().1;
    assert!(
        csv.contains("T1,ONE-BLUE_C01_IBR25_BAL-01_BIO_000001,"),
        "{csv}"
    );
    assert!(
        csv.contains("T2,ONE-BLUE_C01_IBR26_BAL-01_BIO_000001,"),
        "{csv}"
    );
    let logged = "✅ Station found for 2 row(s): 0 by Station Label, 2 by Station mapping row
✅ Sample code given to 2 row(s), in 2 parent sample(s)
";
    assert!(outcome.log.contains(logged), "{}", outcome.log);
}

/// As the real Sample imports run: the dictionary lacks the two columns, which move into a remark
/// with the sheet's other extra columns, and still give the codes
#[test]
fn with_codes_from_columns_the_columns_give_the_codes_and_move_with_the_extra_columns() {
    let import = Import {
        campaign: Campaign::FromColumns,
        extra_columns_to: Some("Remark 1".to_string()),
        ..import_with_index()
    };
    let sheet = biota_sheet([["T1", "C01", "IBR25"], ["T2", "C01", "IBR26"]]);
    let mut environment = index_environment(sheet, None);
    environment.index = Some(biota_index_workbook());
    environment
        .dkan
        .as_mut()
        .unwrap()
        .dictionary
        .get_mut("fields")
        .and_then(Value::as_array_mut)
        .unwrap()
        .push(json!({"name": "remark_1", "title": "Remark 1", "type": "string"}));

    let outcome = run_import(&import, environment);

    assert_eq!(outcome.error, None, "{:?}", outcome.error_log);
    let csv = &outcome.saved_csv.first().unwrap().1;
    let header = csv.lines().next().unwrap_or_default();
    assert!(
        !header.contains("case_study") && !header.contains("Case study"),
        "{header}"
    );
    assert!(header.ends_with(",remark_1"), "{header}");
    let t1 = r#"T1,ONE-BLUE_C01_IBR25_BAL-01_BIO_000001,"#;
    let remark = r#""{""Case study"":""C01"",""Campaign code"":""IBR25""}""#;
    let row = csv.lines().find(|l| l.starts_with(t1)).unwrap_or_default();
    assert!(row.ends_with(remark), "{csv}");
}

/// Without the option, the same sheet stops at its Station mapping rows' missing campaign
#[test]
fn without_codes_from_columns_a_biota_sheet_stops_the_run() {
    let sheet = biota_sheet([["T1", "C01", "IBR25"], ["T2", "C01", "IBR26"]]);

    let outcome = run_import(&import_with_index(), biota_environment(sheet));

    let expected = "The Station mapping rows of \"samples.xlsx\" in the Master data index have no campaign_code, so its rows cannot be given a Sample code. Fill in the campaign and try again.";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    assert!(outcome.saved_csv.is_empty());
}

#[test]
fn with_codes_from_columns_a_row_without_a_campaign_code_stops_the_run() {
    let import = Import {
        campaign: Campaign::FromColumns,
        ..import_with_index()
    };
    let sheet = biota_sheet([["T1", "C01", "IBR25"], ["T2", "C01", ""]]);

    let outcome = run_import(&import, biota_environment(sheet));

    let error = outcome.error.unwrap_or_default();
    assert!(
        error.contains("No Case study or no Campaign code: row(s) 3"),
        "{error}"
    );
    assert!(outcome.saved_csv.is_empty());
}

/// Otherwise the rows of both campaigns would go into the one dataset
#[test]
fn a_sheet_of_two_campaigns_without_a_campaign_given_stops_the_run() {
    let outcome = run_import(&import_with_index(), two_campaigns_environment());

    let expected = "The sheet holds the rows of campaigns ESP25, ESP26, and each campaign has a dataset of its own. Give --campaign with the campaign of the dataset and try again.";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    assert!(outcome.saved_csv.is_empty());
}

#[test]
fn a_station_not_found_stops_the_run_listing_its_rows() {
    let sheet = matrix_sheet(vec![
        vec![Text("S1"), Empty, Text("OBM_ST01"), Text("seawater")],
        vec![Text("S2"), Empty, Text("OBM_ST99"), Text("seawater")],
    ]);

    let outcome = run_import(&import_with_index(), index_environment(sheet, None));

    let expected = "The station of some rows was not found in the Master data index. Correct the rows or the index and try again:
  Station Label \"obm_st99\" is not a label of any station of ESP25 in the Stations sheet: row(s) 3";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    assert!(outcome.saved_csv.is_empty());
}

/// Its campaign, and so its stations, come from its Station mapping rows
#[test]
fn a_file_the_index_does_not_map_stops_the_run() {
    let sheet = matrix_sheet(vec![vec![
        Text("S1"),
        Empty,
        Text("OBM_ST01"),
        Text("seawater"),
    ]]);
    let import = Import {
        excel_file: "data/other.xlsx".to_string(),
        ..import_with_index()
    };

    let outcome = run_import(&import, index_environment(sheet, None));

    let expected = "The Station mapping sheet of the Master data index has no row for \"other.xlsx\", so its campaign is unknown. Check the file name in its source_file column.";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    assert!(outcome.saved_csv.is_empty());
}

#[test]
fn a_sheet_without_a_sample_matrix_column_stops_the_run_with_an_index() {
    let mut environment = index_environment(valid_sheet(), None);
    environment.dkan.as_mut().unwrap().dictionary = json!({
        "title": "Samples",
        "fields": [
            {"name": "sample_id", "title": "Sample ID", "type": "string"},
            {"name": "depth", "title": "Depth", "type": "number"},
            {"name": "sub_matrix", "title": "Sub matrix", "type": "string"},
            {"name": "station_id", "title": "Station ID", "type": "string"},
            {"name": "sample_code", "title": "Sample Code", "type": "string"},
            {"name": "sample_tag", "title": "Sample Tag", "type": "string"},
            {"name": "source_sample_code", "title": "Source Sample Code", "type": "string"},
        ],
    });

    let outcome = run_import(&import_with_index(), environment);

    let expected = "The sheet has no \"Sample matrix\" column, needed to normalise it with the Master data index.";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    assert!(outcome.saved_csv.is_empty());
}

#[test]
fn without_an_index_nothing_about_one_is_logged() {
    let outcome = run_import(&import(), environment(valid_sheet(), dkan(None, None)));

    assert_eq!(outcome.error, None);
    assert!(
        !outcome.log.contains("Master data index"),
        "{}",
        outcome.log
    );
}

#[test]
fn an_unreadable_index_stops_the_run_before_asking_for_the_password() {
    // environment() gives no index
    let outcome = run_import(
        &import_with_index(),
        environment(valid_sheet(), dkan(None, None)),
    );

    let expected = "Cannot read the Master data index \"data/Master data index.xlsx\": no file data/Master data index.xlsx";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    assert!(outcome.connections.is_empty());
    assert!(outcome.calls.is_empty());
    let logged = format!(
        "{}❌ {expected}\n{}",
        header_with_index(NOT_REACHED, NOT_REACHED),
        nothing_done()
    );
    assert_eq!(outcome.log, logged);
}

#[test]
fn an_index_with_problems_stops_the_run_before_asking_for_the_password_listing_them() {
    let mut environment = environment(valid_sheet(), dkan(None, None));
    environment.index = Some(test_workbook_with_sheets(&[(
        "Matrix mapping",
        &[vec![
            Text("Sample matrix"),
            Text("matrix"),
            Text("matrix_code"),
            Text("submatrix"),
        ]],
    )]));

    let outcome = run_import(&import_with_index(), environment);

    let expected = "The Master data index cannot be used:
  - The sheet \"Stations\" is missing.
  - The sheet \"Station mapping\" is missing.";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    assert!(outcome.connections.is_empty());
    assert!(outcome.calls.is_empty());
    assert!(outcome.saved_csv.is_empty());
}

fn two_sample_rows() -> Vec<u8> {
    matrix_sheet(vec![
        vec![Text("S1"), Text("C1"), Text("OBM_ST01"), Text("seawater")],
        vec![
            Text("S2"),
            Text("C2"),
            Text("OBM_ST01"),
            Text("Bottom Seawater"),
        ],
    ])
}

#[test]
fn the_index_takes_one_sheet() {
    let import = Import {
        sheet_names: sheet_names(&["Sample", "Other"]),
        ..import_with_index()
    };

    let outcome = run_import(&import, index_environment(two_sample_rows(), None));

    let expected = "--index normalises one Sample sheet: give --sheet-name once.";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    assert!(outcome.connections.is_empty());
}

#[test]
fn rows_that_cannot_be_given_a_sample_code_stop_the_run_before_the_upload() {
    let sheet = matrix_sheet(vec![
        vec![Text("S1"), Text("C1"), Text("OBM_ST01"), Text("seawater")],
        vec![Empty, Empty, Text("OBM_ST01"), Text("seawater")],
    ]);

    let outcome = run_import(&import_with_index(), index_environment(sheet, None));

    let expected = "Some rows cannot be given a Sample code. Correct the rows or the Master data index and try again:
  No Sample Tag and no Sample Code, so results could not be matched to the row: row(s) 3";
    // With the validation report: the fixture's dictionary requires the Sample Tag
    let error = outcome.error.clone().unwrap_or_default();
    assert!(error.starts_with(&format!("{expected}\n")), "{error}");
    assert!(outcome.saved_csv.is_empty());
    assert!(!outcome.calls.contains(&upload()), "{:?}", outcome.calls);
}

// ---------- --check: validating against a data dictionary file, without DKAN ----------

const DICTIONARY_PATH: &str = "dictionaries/samples.json";

/// A check of [`valid_sheet`] against the data dictionary file
fn check() -> Import {
    Import {
        mode: Mode::Check {
            dictionary_file: DICTIONARY_PATH.to_string(),
        },
        ..import()
    }
}

/// The samples data dictionary as one item of DKAN's data dictionaries, as a file holds it
fn samples_dictionary_file() -> Vec<u8> {
    json!({"identifier": "dd-1", "data": samples_dictionary()})
        .to_string()
        .into_bytes()
}

fn check_environment(excel: Vec<u8>, dictionary_file: Option<Vec<u8>>) -> FakeEnvironment {
    FakeEnvironment {
        dictionary_file,
        ..environment(excel, dkan(None, None))
    }
}

/// The top of the run log of a check: the dictionary file, no dataset
fn check_header(dictionary_name: &str) -> String {
    format!(
        "Excel file: samples.xlsx
Excel sheet: Sheet1
Dictionary file: samples.json
Dictionary Name: {dictionary_name}


"
    )
}

const CHECK_ONLY: &str = "ℹ️  Nothing uploaded: --check validates and saves the CSV file only";

#[test]
fn a_check_validates_with_the_dictionary_file_and_saves_the_csv_without_reaching_dkan() {
    let outcome = run_import(
        &check(),
        check_environment(valid_sheet(), Some(samples_dictionary_file())),
    );

    assert_eq!(outcome.error, None, "{:?}", outcome.error_log);
    assert!(outcome.connections.is_empty(), "{:?}", outcome.connections);
    assert!(outcome.calls.is_empty(), "{:?}", outcome.calls);
    assert_eq!(
        outcome.saved_csv,
        vec![(CSV_FILE_NAME.to_string(), VALID_CSV.to_string())]
    );
    assert!(
        outcome.log.starts_with(&check_header("Samples")),
        "{}",
        outcome.log
    );
    let closed = closing(CSV_GENERATED, CHECK_ONLY);
    assert!(outcome.log.ends_with(&closed), "{}", outcome.log);
}

#[test]
fn a_check_reports_rows_failing_validation_in_the_error_log_like_an_upload() {
    let outcome = run_import(
        &check(),
        check_environment(invalid_sheet(), Some(samples_dictionary_file())),
    );

    let expected =
        "Excel validation failed with 1 error(s) across 1 row(s). Check the error log for details.";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    assert!(outcome.connections.is_empty(), "{:?}", outcome.connections);
    let [(title, report)] = outcome.error_log.as_slice() else {
        panic!("one entry expected: {:?}", outcome.error_log);
    };
    assert_eq!(title, VALIDATION_REPORT_TITLE);
    let expected_start = format!("{}=====", check_header("Samples"));
    assert!(report.starts_with(&expected_start), "{report}");
    assert!(report.contains("Row 3: 1 error(s)\n"), "{report}");
    assert!(outcome.saved_csv.is_empty());
    let closed = closing(CSV_NOT_GENERATED, CHECK_ONLY);
    assert!(outcome.log.ends_with(&closed), "{}", outcome.log);
}

#[test]
fn a_dictionary_file_that_cannot_be_read_stops_the_check_naming_it() {
    let outcome = run_import(&check(), check_environment(valid_sheet(), None));

    let expected = "Cannot read the data dictionary file \"dictionaries/samples.json\": no file dictionaries/samples.json";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    assert!(outcome.connections.is_empty(), "{:?}", outcome.connections);
    assert!(outcome.saved_csv.is_empty());
    let top = check_header(&format!("(not read: {expected})"));
    assert!(outcome.log.starts_with(&top), "{}", outcome.log);
    let closed = closing(CSV_NOT_GENERATED, CHECK_ONLY);
    assert!(outcome.log.ends_with(&closed), "{}", outcome.log);
}

#[test]
fn a_dictionary_file_that_is_not_one_dkan_item_stops_the_check_naming_it() {
    let list = json!([{"identifier": "dd-1", "data": samples_dictionary()}]).to_string();
    let cases = [
        (
            list.into_bytes(),
            "The data dictionary is not one item of DKAN's data dictionaries",
        ),
        (vec![0xff, 0xfe], "is not UTF-8 text"),
    ];
    for (bytes, reason) in cases {
        let outcome = run_import(&check(), check_environment(valid_sheet(), Some(bytes)));

        let error = outcome.error.expect("the check must stop");
        assert!(
            error.starts_with("The data dictionary file \"dictionaries/samples.json\""),
            "{error}"
        );
        assert!(error.contains(reason), "{error}");
        assert!(outcome.saved_csv.is_empty());
    }
}

#[test]
fn a_check_stops_on_an_unreadable_excel_file_before_reading_the_dictionary_file() {
    let mut environment = check_environment(valid_sheet(), None);
    environment.excel = None;

    let outcome = run_import(&check(), environment);

    let expected = "Cannot read the Excel file \"samples.xlsx\": no file samples.xlsx";
    assert_eq!(outcome.error.as_deref(), Some(expected));
    let top = check_header("(not read: the run stopped before reading the data dictionary file)");
    assert!(outcome.log.starts_with(&top), "{}", outcome.log);
}

mod codes_from_seas {
    use super::*;

    /// The Biota index, with a Sea mapping
    fn sea_index_workbook() -> Vec<u8> {
        test_workbook_with_sheets(&[
            (
                "Matrix mapping",
                &[
                    vec![
                        Text("Sample matrix"),
                        Text("matrix"),
                        Text("matrix_code"),
                        Text("submatrix"),
                    ],
                    vec![Text("biota"), Text("Biota"), Text("BIO"), Empty],
                ],
            ),
            (
                "Stations",
                &[vec![
                    Text("station_id"),
                    Text("case_study_code"),
                    Text("campaign_code"),
                    Text("source_station_labels"),
                ]],
            ),
            (
                "Station mapping",
                &[vec![
                    Text("source_file"),
                    Text("row_start"),
                    Text("row_end"),
                    Text("campaign_code"),
                    Text("station_id"),
                ]],
            ),
            (
                "Sea mapping",
                &[
                    vec![Text("Code"), Text("Sea name")],
                    vec![Text("BLS"), Text("Balearic Sea")],
                    vec![Text("AEG"), Text("Aegean Sea")],
                ],
            ),
        ])
    }

    /// As the PO's Biota workbooks: tag, case study, sea and date of each row
    fn sea_sheet(rows: &[[&'static str; 4]]) -> Vec<u8> {
        let mut sheet = vec![vec![
            Text("Sample Tag"),
            Text("Sample Code"),
            Text("Station Label *"),
            Text("Sample matrix *"),
            Text("Date of sampling start *"),
            Text("Latitude"),
            Text("Longitude"),
            Text("Depth (m)"),
            Text("Name of sea*"),
            Text("Case study"),
        ]];
        sheet.extend(rows.iter().map(|[tag, case_study, sea, date]| {
            vec![
                Text(tag),
                Text(tag),
                Text("Pantaleu"),
                Text("biota"),
                Text(date),
                Number(39.57695),
                Number(2.348687),
                Empty,
                Text(sea),
                Text(case_study),
            ]
        }));
        test_workbook(&sheet)
    }

    /// The dictionary has the sea, not the case study, which --extra-columns-to moves
    fn sea_environment(sheet: Vec<u8>) -> FakeEnvironment {
        let mut environment = index_environment(sheet, None);
        environment.index = Some(sea_index_workbook());
        let fields = environment
            .dkan
            .as_mut()
            .unwrap()
            .dictionary
            .get_mut("fields")
            .and_then(Value::as_array_mut)
            .unwrap();
        fields.push(json!({"name": "name_of_sea", "title": "Name of sea*", "type": "string"}));
        fields.push(json!({"name": "remark_1", "title": "Remark 1", "type": "string"}));
        environment
    }

    fn seas_import(after: &[&str]) -> Import {
        Import {
            campaign: Campaign::FromSeas {
                after: after.iter().map(|p| p.to_string()).collect(),
            },
            extra_columns_to: Some("Remark 1".to_string()),
            ..import_with_index()
        }
    }

    /// Each row's code is its case study, its sea's code and its year; no station is looked for
    #[test]
    fn each_row_takes_its_case_study_sea_and_year() {
        let sheet = sea_sheet(&[
            ["T1", "C01", "Balearic Sea", "2024-05-10"],
            ["T2", "C01", "Aegean Sea", "2025-05-10"],
        ]);

        let outcome = run_import(&seas_import(&[]), sea_environment(sheet));

        assert_eq!(outcome.error, None, "{:?}", outcome.error_log);
        let csv = &outcome.saved_csv.first().unwrap().1;
        assert!(
            csv.contains("T1,ONE-BLUE_C01_BLS24_BIO_000001,T1,"),
            "{csv}"
        );
        assert!(
            csv.contains("T2,ONE-BLUE_C01_AEG25_BIO_000001,T2,"),
            "{csv}"
        );
        assert!(
            outcome
                .log
                .contains("✅ Sample code given to 2 row(s), in 2 parent sample(s)\n"),
            "{}",
            outcome.log
        );
        assert!(!outcome.log.contains("Station found"), "{}", outcome.log);
        let header = csv.lines().next().unwrap_or_default();
        assert!(!header.contains("Case study"), "{header}");
        let remark = r#""{""Case study"":""C01""}""#;
        assert!(
            csv.lines().nth(1).unwrap_or_default().ends_with(remark),
            "{csv}"
        );
    }

    /// The numbers go on after those of the files given, in their order
    #[test]
    fn the_codes_are_numbered_after_the_files_given() {
        let sheet = sea_sheet(&[["T9", "C01", "Balearic Sea", "2024-05-10"]]);
        let mut environment = sea_environment(sheet);
        environment.others = vec![
            (
                "first.xlsx".to_string(),
                sea_sheet(&[
                    ["F1", "C01", "Balearic Sea", "2024-01-01"],
                    ["F2", "C01", "Balearic Sea", "2024-01-02"],
                ]),
            ),
            (
                "second.xlsx".to_string(),
                sea_sheet(&[["S1", "C01", "Balearic Sea", "2024-02-01"]]),
            ),
        ];

        let outcome = run_import(&seas_import(&["first.xlsx", "second.xlsx"]), environment);

        assert_eq!(outcome.error, None, "{:?}", outcome.error_log);
        let csv = &outcome.saved_csv.first().unwrap().1;
        assert!(
            csv.contains("T9,ONE-BLUE_C01_BLS24_BIO_000004,T9,"),
            "{csv}"
        );
        let logged = "✅ Sample codes numbered after those of \"first.xlsx\": 2 parent sample(s)
✅ Sample codes numbered after those of \"second.xlsx\": 1 parent sample(s)
";
        assert!(outcome.log.contains(logged), "{}", outcome.log);
    }

    #[test]
    fn a_file_to_number_after_whose_rows_cannot_all_be_coded_stops_the_run() {
        let sheet = sea_sheet(&[["T9", "C01", "Balearic Sea", "2024-05-10"]]);
        let mut environment = sea_environment(sheet);
        environment.others = vec![(
            "first.xlsx".to_string(),
            sea_sheet(&[["F1", "C01", "Adriatic Sea", "2024-01-01"]]),
        )];

        let outcome = run_import(&seas_import(&["first.xlsx"]), environment);

        let expected = "Cannot number the Sample codes after those of \"first.xlsx\": Some rows cannot be given a Sample code. Correct the rows or the Master data index and try again:
  The Name of sea \"Adriatic Sea\" is not in the Sea mapping of the Master data index: row(s) 2";
        assert_eq!(outcome.error.as_deref(), Some(expected));
        assert!(outcome.saved_csv.is_empty());
    }

    #[test]
    fn a_row_whose_sea_is_not_in_the_mapping_stops_the_run() {
        let sheet = sea_sheet(&[
            ["T1", "C01", "Balearic Sea", "2024-05-10"],
            ["T2", "C01", "Adriatic Sea", "2024-05-10"],
        ]);

        let outcome = run_import(&seas_import(&[]), sea_environment(sheet));

        let error = outcome.error.unwrap_or_default();
        let expected = "The Name of sea \"Adriatic Sea\" is not in the Sea mapping of the Master data index: row(s) 3";
        assert!(error.contains(expected), "{error}");
        assert!(outcome.saved_csv.is_empty());
    }

    #[test]
    fn an_index_without_sea_mapping_stops_the_run_before_reading_the_sheet() {
        let sheet = sea_sheet(&[["T1", "C01", "Balearic Sea", "2024-05-10"]]);
        let mut environment = sea_environment(sheet);
        environment.index = Some(biota_index_workbook());

        let outcome = run_import(&seas_import(&[]), environment);

        let expected = "The Master data index has no \"Sea mapping\" sheet, needed to make the Sample codes from the rows' seas.";
        assert_eq!(outcome.error.as_deref(), Some(expected));
        assert!(outcome.saved_csv.is_empty());
    }

    #[test]
    fn a_file_to_number_after_that_cannot_be_read_stops_the_run() {
        let sheet = sea_sheet(&[["T1", "C01", "Balearic Sea", "2024-05-10"]]);
        let mut environment = sea_environment(sheet);
        environment.excel = None;
        environment.others = vec![(
            "samples.xlsx".to_string(),
            sea_sheet(&[["T1", "C01", "Balearic Sea", "2024-05-10"]]),
        )];

        let outcome = run_import(&seas_import(&["missing.xlsx"]), environment);

        let expected =
            "Cannot read the Excel file to number after \"missing.xlsx\": no file missing.xlsx";
        assert_eq!(outcome.error.as_deref(), Some(expected));
    }
}

/// A sheet pointing to its samples by their template Sample Code, such as Biota parameters, takes
/// their new codes from the Samples import's CSV file
mod sample_codes_from_csv {
    use super::*;

    const SAMPLES_CSV: &str = "data/sample_ds-1_2026-12-21.csv";

    /// The Biota parameters data dictionary, with source_sample_code
    fn biota_dictionary() -> Value {
        json!({
            "title": "Biota parameters",
            "fields": [
                {"name": "sample_code", "title": "Sample Code*", "type": "string",
                 "constraints": {"required": true}},
                {"name": "source_sample_code", "title": "Source Sample Code", "type": "string"},
                {"name": "taxa_group", "title": "Taxa group", "type": "string"},
            ],
        })
    }

    fn biota_sheet(rows: &[(&'static str, &'static str)]) -> Vec<u8> {
        let mut sheet = vec![vec![Text("Sample Code*"), Text("Taxa group")]];
        sheet.extend(rows.iter().map(|(code, taxa)| vec![Text(code), Text(taxa)]));
        test_workbook(&sheet)
    }

    /// Two samples, the first with two sub-samples, as a Samples import saves them
    fn samples_csv() -> Vec<u8> {
        b"sample_tag,sample_code,source_sample_code,name_of_sea
T1,ONE-BLUE_C01_BLS24_BIO_000001,OLD-1,Balearic Sea
T1b,ONE-BLUE_C01_BLS24_BIO_000001,OLD-1,Balearic Sea
T2,ONE-BLUE_C01_BLS24_BIO_000002,OLD-2,Balearic Sea
"
        .to_vec()
    }

    fn biota_environment(sheet: Vec<u8>, csv: Vec<u8>) -> FakeEnvironment {
        let mut fake = dkan(None, None);
        fake.dictionary = biota_dictionary();
        let mut environment = environment(sheet, fake);
        environment.others = vec![(SAMPLES_CSV.to_string(), csv)];
        environment
    }

    fn recode_import() -> Import {
        Import {
            sample_codes_from: Some(SAMPLES_CSV.to_string()),
            ..import()
        }
    }

    #[test]
    fn each_row_takes_its_samples_new_code_and_keeps_the_template_one() {
        let sheet = biota_sheet(&[("OLD-2", "Fish"), ("OLD-1", "Bivalve")]);

        let outcome = run_import(&recode_import(), biota_environment(sheet, samples_csv()));

        assert_eq!(outcome.error, None, "{:?}", outcome.error_log);
        let expected = "sample_code,source_sample_code,taxa_group
ONE-BLUE_C01_BLS24_BIO_000002,OLD-2,Fish
ONE-BLUE_C01_BLS24_BIO_000001,OLD-1,Bivalve
";
        let saved: Vec<&str> = outcome
            .saved_csv
            .iter()
            .map(|(_, csv)| csv.as_str())
            .collect();
        assert_eq!(saved, vec![expected]);
        let logged = "✅ Sample code given to 2 row(s) from the Samples CSV file \"sample_ds-1_2026-12-21.csv\" (2 sample(s))\n";
        assert!(outcome.log.contains(logged), "{}", outcome.log);
        assert!(
            outcome
                .log
                .contains("Samples CSV file: sample_ds-1_2026-12-21.csv\n"),
            "{}",
            outcome.log
        );
    }

    /// Without --sample-codes-from the template's code goes as it is
    #[test]
    fn without_the_csv_file_the_template_codes_are_kept() {
        let sheet = biota_sheet(&[("OLD-2", "Fish")]);

        let outcome = run_import(&import(), biota_environment(sheet, samples_csv()));

        assert_eq!(outcome.error, None, "{:?}", outcome.error_log);
        let expected = "sample_code,taxa_group\nOLD-2,Fish\n";
        let saved: Vec<&str> = outcome
            .saved_csv
            .iter()
            .map(|(_, csv)| csv.as_str())
            .collect();
        assert_eq!(saved, vec![expected]);
    }

    #[test]
    fn rows_whose_code_is_blank_or_not_in_the_csv_file_stop_the_run_before_uploading() {
        let sheet = biota_sheet(&[
            ("OLD-1", "Fish"),
            ("OLD-9", "Fish"),
            ("", "Fish"),
            ("OLD-9", "Bivalve"),
        ]);

        let outcome = run_import(&recode_import(), biota_environment(sheet, samples_csv()));

        let expected = "These rows cannot be given their new Sample code:
The Sample Code \"OLD-9\" is not in the Samples CSV file: row(s) 3, 5
No Sample Code: row(s) 4";
        assert_eq!(outcome.error.as_deref(), Some(expected));
        assert!(outcome.saved_csv.is_empty());
        assert!(
            !outcome
                .calls
                .iter()
                .any(|call| matches!(call, Call::Upload { .. })),
            "{:?}",
            outcome.calls
        );
    }

    #[test]
    fn a_dictionary_without_source_sample_code_stops_the_run() {
        let sheet = biota_sheet(&[("OLD-1", "Fish")]);
        let mut environment = biota_environment(sheet, samples_csv());
        if let Some(fake) = environment.dkan.as_mut() {
            fake.dictionary = json!({
                "title": "Biota parameters",
                "fields": [
                    {"name": "sample_code", "title": "Sample Code*", "type": "string"},
                    {"name": "taxa_group", "title": "Taxa group", "type": "string"},
                ],
            });
        }

        let outcome = run_import(&recode_import(), environment);

        let expected = "The data dictionary has no field named \"source_sample_code\", which the importer fills in from the Samples CSV file with --sample-codes-from. Add it to the data dictionary and try again.";
        assert_eq!(outcome.error.as_deref(), Some(expected));
        assert!(outcome.saved_csv.is_empty());
    }

    /// Before the password is asked
    #[test]
    fn a_csv_file_that_cannot_be_read_stops_the_run_before_connecting() {
        let sheet = biota_sheet(&[("OLD-1", "Fish")]);
        let mut environment = biota_environment(sheet, samples_csv());
        environment.others.clear();

        let outcome = run_import(&recode_import(), environment);

        let error = outcome.error.unwrap_or_default();
        let expected = "Cannot read the Samples CSV file \"data/sample_ds-1_2026-12-21.csv\": ";
        assert!(error.starts_with(expected), "{error}");
        assert!(outcome.connections.is_empty());
    }

    #[test]
    fn a_csv_file_without_source_sample_codes_stops_the_run_before_connecting() {
        let sheet = biota_sheet(&[("OLD-1", "Fish")]);
        let csv = b"sample_code,name_of_sea\nONE-BLUE_C01_BLS24_BIO_000001,Balearic Sea\n".to_vec();

        let outcome = run_import(&recode_import(), biota_environment(sheet, csv));

        let expected = "\"data/sample_ds-1_2026-12-21.csv\": The Samples CSV file has no \"source_sample_code\" column.";
        assert_eq!(outcome.error.as_deref(), Some(expected));
        assert!(outcome.connections.is_empty());
    }
}

/// Bioassay results go up with their analyses, each CSV file with its own data dictionary
mod bioassay_results {
    use super::*;
    use dkan_importer::import::BioassayRun;

    const SAMPLES_CSV: &str = "data/sample_ds-1.csv";
    const ANALYSES_ID: &str = "dd-an";
    const ANALYSES_CSV: &str = "analyses_ds-1.csv";

    fn bioassays_dictionary() -> Value {
        json!({
            "title": "Bioassays",
            "fields": [
                {"name": "sample_code", "title": "Sample code", "type": "string"},
                {"name": "contributing_samples", "title": "Contributing samples", "type": "string"},
                {"name": "bioassay_name", "title": "Bioassay name", "type": "string"},
                {"name": "main_determinand", "title": "Main determinand", "type": "string"},
                {"name": "result_value", "title": "Result value", "type": "string"},
                {"name": "analysis_id", "title": "Analysis ID", "type": "string"},
            ],
        })
    }

    fn analyses_dictionary(label_type: &str) -> Value {
        json!({
            "title": "Analyses",
            "fields": [
                {"name": "analysis_id", "title": "Analysis ID", "type": "string",
                 "constraints": {"required": true}},
                {"name": "analysis_type", "title": "Analysis type", "type": "string"},
                {"name": "analysis_label", "title": "Analysis label", "type": label_type},
            ],
        })
    }

    fn results_sheet() -> Vec<u8> {
        test_workbook(&[
            vec![
                Text("Bioassay name"),
                Text("Main determinand"),
                Text("OBA-ST01-A, B"),
            ],
            vec![Text("Microtox assay"), Text("NOEC"), Text("≥121.2")],
            vec![Text("Microtox assay"), Text("EC50"), Number(18.25)],
        ])
    }

    fn bioassay_environment(analyses: Value, previous: Option<&'static str>) -> FakeEnvironment {
        let mut fake = dkan(previous, None);
        fake.dictionary = bioassays_dictionary();
        fake.others = vec![(ANALYSES_ID, analyses)];
        let mut environment = environment(results_sheet(), fake);
        environment.others = vec![(
            SAMPLES_CSV.to_string(),
            b"sample_code,sample_tag\nCODE-01,OBA-ST01-A\nCODE-01,OBA-ST01-B\n".to_vec(),
        )];
        environment
    }

    fn bioassay_import() -> Import {
        Import {
            unpivot: Some(Unpivoting::Bioassay(BioassayRun {
                analyses_dictionary: ANALYSES_ID.to_string(),
                analyses_csv_file_name: ANALYSES_CSV.to_string(),
                number_after: Vec::new(),
            })),
            sample_codes_from: Some(SAMPLES_CSV.to_string()),
            ..import()
        }
    }

    fn uploads(calls: &[Call]) -> Vec<(&str, &str)> {
        calls
            .iter()
            .filter_map(|call| match call {
                Call::Upload { file_name, csv } => Some((file_name.as_str(), csv.as_str())),
                _ => None,
            })
            .collect()
    }

    fn added(calls: &[Call]) -> Vec<(&str, &str)> {
        calls
            .iter()
            .filter_map(|call| match call {
                Call::AddDistribution {
                    file_name,
                    data_dictionary_url,
                    ..
                } => Some((file_name.as_str(), data_dictionary_url.as_str())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn the_results_and_their_analyses_are_added_each_with_its_data_dictionary() {
        let outcome = run_import(
            &bioassay_import(),
            bioassay_environment(analyses_dictionary("string"), None),
        );

        assert_eq!(outcome.error, None, "{:?}", outcome.error_log);
        let results = "bioassay_name,main_determinand,sample_code,contributing_samples,result_value,analysis_id
Microtox assay,NOEC,CODE-01,\"OBA-ST01-A, OBA-ST01-B\",≥121.2,MICROTOX_001
Microtox assay,EC50,CODE-01,\"OBA-ST01-A, OBA-ST01-B\",18.25,MICROTOX_002
";
        let analyses = "analysis_id,analysis_type,analysis_label
MICROTOX_001,Bioassay,Microtox assay – NOEC
MICROTOX_002,Bioassay,Microtox assay – EC50
";
        assert_eq!(
            uploads(&outcome.calls),
            vec![(CSV_FILE_NAME, results), (ANALYSES_CSV, analyses)]
        );
        let analyses_url =
            "https://dkan.example/api/1/metastore/schemas/data-dictionary/items/dd-an";
        assert_eq!(
            added(&outcome.calls),
            vec![
                (CSV_FILE_NAME, DICTIONARY_URL),
                (ANALYSES_CSV, analyses_url)
            ]
        );
        let saved: Vec<&str> = outcome
            .saved_csv
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(saved, vec![CSV_FILE_NAME, ANALYSES_CSV]);
        let logged = format!(
            "✅ Uploaded {ANALYSES_CSV} and added it to dataset \"{DATASET_TITLE}\" (ds-1) as a new distribution\n"
        );
        assert!(outcome.log.contains(&logged), "{}", outcome.log);
    }

    /// The analyses replace the dataset's previous analyses, as the results replace its results
    #[test]
    fn previous_analyses_are_replaced_and_their_file_deleted() {
        let outcome = run_import(
            &bioassay_import(),
            bioassay_environment(analyses_dictionary("string"), Some("old.csv")),
        );

        assert_eq!(outcome.error, None, "{:?}", outcome.error_log);
        let deleted: Vec<&Call> = outcome
            .calls
            .iter()
            .filter(|call| matches!(call, Call::Delete(_)))
            .collect();
        assert_eq!(deleted.len(), 2, "{:?}", outcome.calls);
        assert!(
            outcome
                .log
                .contains(", replacing old.csv, whose file was deleted\n"),
            "{}",
            outcome.log
        );
    }

    /// Before anything is uploaded: analyses the dictionary refuses stop the run
    #[test]
    fn analyses_refused_by_their_dictionary_stop_the_run_before_any_upload() {
        let outcome = run_import(
            &bioassay_import(),
            bioassay_environment(analyses_dictionary("integer"), None),
        );

        let error = outcome.error.unwrap_or_default();
        assert!(error.starts_with("The analyses: "), "{error}");
        assert!(uploads(&outcome.calls).is_empty(), "{:?}", outcome.calls);
        assert!(outcome.saved_csv.is_empty());
    }

    /// Before the password is asked
    #[test]
    fn a_samples_csv_file_without_tags_stops_the_run_before_connecting() {
        let mut environment = bioassay_environment(analyses_dictionary("string"), None);
        environment.others = vec![(
            SAMPLES_CSV.to_string(),
            b"sample_code,source_sample_code\nCODE-01,OLD-1\n".to_vec(),
        )];

        let outcome = run_import(&bioassay_import(), environment);

        let expected =
            "\"data/sample_ds-1.csv\": The Samples CSV file has no \"sample_tag\" column.";
        assert_eq!(outcome.error.as_deref(), Some(expected));
        assert!(outcome.connections.is_empty());
    }

    #[test]
    fn without_the_samples_csv_file_the_run_stops_before_connecting() {
        let import = Import {
            sample_codes_from: None,
            ..bioassay_import()
        };

        let outcome = run_import(
            &import,
            bioassay_environment(analyses_dictionary("string"), None),
        );

        let expected = "--unpivot-bioassay needs the Samples CSV file with --sample-codes-from, for the sample code of each result.";
        assert_eq!(outcome.error.as_deref(), Some(expected));
        assert!(outcome.connections.is_empty());
    }

    #[test]
    fn an_analyses_dictionary_that_cannot_be_read_stops_the_run_before_reading_the_sheet() {
        let import = Import {
            unpivot: Some(Unpivoting::Bioassay(BioassayRun {
                analyses_dictionary: "dd-missing".to_string(),
                analyses_csv_file_name: ANALYSES_CSV.to_string(),
                number_after: Vec::new(),
            })),
            ..bioassay_import()
        };

        let outcome = run_import(
            &import,
            bioassay_environment(analyses_dictionary("string"), None),
        );

        let error = outcome.error.unwrap_or_default();
        assert!(
            error.starts_with("The Analyses data dictionary \"dd-missing\": "),
            "{error}"
        );
        assert!(uploads(&outcome.calls).is_empty());
        assert!(!outcome.log.contains("Keeping"), "{}", outcome.log);
    }
}
