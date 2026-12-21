// API for getting the JSON Schema (Data dictionary): /api/1/metastore/schemas/{schema_id}/items

// reset; cargo run -- --url https://dkan.ddev.site --excel-file a --schema-name "Samples Dictionary"
// reset; cargo run -- --url https://dkan.ddev.site --excel-file ./data/Sample_Collection_North_Adriatic_26Feb2025.xlsx --sheet-name Sample --schema-name "Samples Dictionary"

use clap::error::ErrorKind;
use clap::{CommandFactory, Parser};
use dkan_importer::{
    dkan::{HttpDkan, HttpsUrl},
    error_log::append_error_to_log,
    import::{
        BioassayRun, Campaign, Environment, Import, Mode, SheetNames, Unpivoting, Upload, run,
    },
    run_log::RunLog,
    utils::RunFiles,
};
use excel_core::anyhow;
use excel_core::reqwest::blocking::Client;
use excel_core::{
    DEFAULT_MARKER_LIMITS, DEFAULT_VALUES_MARKERS, MarkerLimit, Unpivot, parse_values_marker,
};
use rpassword::prompt_password;
use std::io;
use std::path::Path;
use std::process::ExitCode;

#[derive(Parser)]
#[command(name = "dkan-importer")]
#[command(about = "A tool to validate Excel files against JSON schemas")]
#[command(version)]
struct Args {
    /// URL to fetch the JSON schema from, and to where the data will be uploaded. Not with --check.
    #[arg(
        short,
        long,
        required_unless_present = "check",
        conflicts_with = "check"
    )]
    base_url: Option<String>,

    /// Absolute path to the Excel file to validate (the file that will be validated against the JSON schema)
    #[arg(short, long)]
    excel_file: String,

    /// The UUID of the DKAN data dictionary that will be used to validate the Excel file. Not
    /// with --check, which reads the data dictionary from --dictionary-file.
    #[arg(long, required_unless_present = "check", conflicts_with = "check")]
    data_dictionary_id: Option<String>,

    /// Check the Excel file without DKAN: validate it against the data dictionary in
    /// --dictionary-file and save the CSV file, the run log and the error log, but log in to
    /// nothing and upload nothing. So a sheet can be checked before its data dictionary or
    /// dataset is in DKAN. Not with --base-url, --data-dictionary-id, --username, --password
    /// or --dataset-id.
    ///
    /// Example:
    ///   curl -o bioassays.json \
    ///     https://localhost/api/1/metastore/schemas/data-dictionary/items/<UUID>
    ///   dkan-importer --check --dictionary-file bioassays.json --excel-file data.xlsx ...
    #[arg(long, requires = "dictionary_file", verbatim_doc_comment)]
    check: bool,

    /// With --check: the data dictionary to validate with, as one item of DKAN's data
    /// dictionaries (a JSON object with "identifier" and "data"), as
    /// <site>/api/1/metastore/schemas/data-dictionary/items/<UUID> serves it.
    // Not `requires = "check"`: clap counts the flag's default (false) as present
    #[arg(long, value_name = "PATH")]
    dictionary_file: Option<String>,

    /// The sheet to import (Sheet1 if not given). Give it more than once to merge several
    /// sheets with the same columns into one CSV file, in the order given; each is read and
    /// validated on its own, and nothing is uploaded unless every one is accepted.
    ///
    /// Example, merging the analytical results of two matrices:
    ///   dkan-importer ... --unpivot-chemistry --headers-column "Sample Tag" \
    ///     --sheet-name "Analytical results (Air)" \
    ///     --sheet-name "Analytical results (Sediment)"
    #[arg(long, default_value = "Sheet1", verbatim_doc_comment)]
    sheet_name: Vec<String>,

    /// The username for the remote API authentication. Not with --check.
    #[arg(long, required_unless_present = "check", conflicts_with = "check")]
    username: Option<String>,

    /// The password for the remote API authentication. If not specified, the password will be
    /// required during runtime. Not with --check.
    #[arg(long, conflicts_with = "check")]
    password: Option<String>,

    /// The UUID of the existing DKAN dataset to add the CSV file as a distribution. Not with
    /// --check.
    #[arg(long, required_unless_present = "check", conflicts_with = "check")]
    dataset_id: Option<String>,

    /// Unpivot the sheet: turn each sample column into one row per cell.
    ///
    /// How the sheet is split: the leading columns whose headers are data
    /// dictionary fields are copied to every row. Every column after them is a
    /// sample column. Each non-blank sample cell becomes a row: the column's
    /// header goes to --headers-column and the cell to --values-column. Both
    /// must be data dictionary fields that are not columns in the sheet.
    ///
    /// The sheet holds analytical results: it must have an "Identification
    /// Level" column before the sample columns. In every row with results it
    /// must hold a number, uploaded as written, or be blank, uploaded as 2.
    /// Anything else, text included, stops the run, listing the rows to
    /// correct.
    ///
    /// Example:
    ///   dkan-importer ... --sheet-name "Analytical results" \
    ///     --unpivot-chemistry --headers-column "Sample Tag" --values-column "Concentration"
    ///
    ///   Substance name | ST01_Surface | ST02_Surface
    ///   Okadaic acid   | 0.88         | 0.40
    ///
    ///   becomes
    ///
    ///   Substance name | Sample Tag   | Concentration
    ///   Okadaic acid   | ST01_Surface | 0.88
    ///   Okadaic acid   | ST02_Surface | 0.40
    #[arg(
        long,
        requires = "headers_column",
        help_heading = "Unpivot",
        verbatim_doc_comment
    )]
    unpivot_chemistry: bool,

    /// Unpivot a sheet of bioassay results: one row per result, and one
    /// analysis per sheet row.
    ///
    /// Columns whose headers are data dictionary fields are copied to every
    /// row. Every other column with data must be headed by the Sample Tags of
    /// one sample of the Samples CSV file (--sample-codes-from): one tag, or a
    /// tag followed by the last part of the others, as in
    /// "OBA-ST02-S-ECOTOX-A, B, C, D" for four tags ending in A, B, C and D.
    /// Each result gives one row: the sample's code goes to sample_code, the
    /// tags to contributing_samples, the result to result_value, and its sheet
    /// row's analysis id to analysis_id. An empty column that is neither is
    /// ignored, and named in the run log.
    ///
    /// Each sheet row is one analysis, its id made from its Bioassay name:
    /// MICROTOX_001 for a Microtox assay, CYTOTOX_001 for a cytotoxicity
    /// assay, ECOTOX_001 for any other, numbered after --analyses-number-after.
    /// The analyses (analysis_id, analysis_type "Bioassay", analysis_label
    /// "<Bioassay name> – <Main determinand>") are validated with the Analyses
    /// data dictionary and saved, and uploaded, as a second CSV file.
    ///
    /// A result is a number, or a number after ≥, ≤, > or <, uploaded as
    /// text (≥242.4). NA and - mean no result, giving no row; they are listed
    /// in the run log. Anything else stops the run, listing its cells.
    ///
    /// Example:
    ///   dkan-importer ... --sheet-name "Bioassays" --unpivot-bioassay \
    ///     --sample-codes-from samples.csv --analyses-dictionary-id <UUID>
    ///
    ///   Bioassay name  | Main determinand | OBA-ST02-S-ECOTOX-A, B
    ///   Microtox assay | EC50             | ≥242.4
    ///
    ///   becomes
    ///
    ///   Bioassay name  | Main determinand | sample_code     | contributing_samples                     | result_value | analysis_id
    ///   Microtox assay | EC50             | ONE-BLUE_..._01 | OBA-ST02-S-ECOTOX-A, OBA-ST02-S-ECOTOX-B | ≥242.4       | MICROTOX_001
    #[arg(
        long,
        requires = "sample_codes_from",
        conflicts_with_all = ["unpivot_chemistry", "headers_column", "values_column", "values_markers", "marker_limits"],
        help_heading = "Unpivot",
        verbatim_doc_comment
    )]
    unpivot_bioassay: bool,

    /// The data dictionary field that receives each sample column's header.
    /// Only with --unpivot-chemistry.
    #[arg(
        long,
        value_name = "FIELD",
        requires = "unpivot_chemistry",
        help_heading = "Unpivot",
        verbatim_doc_comment
    )]
    headers_column: Option<String>,

    /// The data dictionary field that receives each sample cell's value.
    /// Only with --unpivot-chemistry.
    #[arg(
        long,
        value_name = "FIELD",
        default_value = "Concentration",
        requires = "unpivot_chemistry",
        help_heading = "Unpivot",
        verbatim_doc_comment
    )]
    values_column: String,

    /// The text a sample cell may hold instead of a number, when the values
    /// column is a text field. Only with --unpivot-chemistry.
    ///
    /// Analytical results do not always have a number: a substance can be
    /// below the limit of detection (<LOD) or of quantification (<LOQ), or
    /// detected in a Peak Area row (X). Keeping these as written needs a values column
    /// that takes text, but a text field accepts anything, so a typo such as
    /// "<LDO" or "n.d." would be uploaded as data. With this option, each
    /// non-blank sample cell must be a number or one of these markers (ignoring
    /// case and surrounding spaces; markers are written uppercase, so <lod is
    /// uploaded as <LOD). Anything else is a validation error, listed with its
    /// row in the run's error log.
    ///
    /// Giving markers replaces the default ones; list all you need after one
    /// flag. A sample cell holding NS (no sample), or ND (treated as NS), gives
    /// no row, so neither can be a marker. <LQ and NQ are refused, even when
    /// given here: they map to <LOQ, so change them in the source file, for
    /// consistency. If the values column is a number field, the markers are not
    /// used: the field already refuses all text, including these markers.
    ///
    /// Example:
    ///   dkan-importer ... --unpivot-chemistry --headers-column "Sample Tag" \
    ///     --values-markers "<LOD" "<LOQ" "<MDL"
    #[arg(
        long,
        value_name = "MARKER",
        num_args = 1..,
        default_values = DEFAULT_VALUES_MARKERS,
        value_parser = parse_values_marker,
        requires = "unpivot_chemistry",
        help_heading = "Unpivot",
        verbatim_doc_comment
    )]
    values_markers: Vec<String>,

    /// The markers that may be followed by their limit, as MARKER=FIELD.
    ///
    /// Some sheets write the limit after the marker, as in "<LOQ:0.25". The
    /// limit is already in its own column, so when the number after the
    /// marker equals FIELD in the same row, the cell is uploaded as the marker
    /// alone ("<LOQ"), the same as in sheets without the number. A different
    /// number, or a row with FIELD blank, is a validation error: no number is
    /// dropped that the row does not keep.
    ///
    /// Giving limits replaces the default ones. A limit for a marker that is
    /// not one of --values-markers does not apply. FIELD must be a data
    /// dictionary field.
    ///
    /// Example:
    ///   dkan-importer ... --unpivot-chemistry --headers-column "Sample Tag" \
    ///     --marker-limits "<LOQ=Limit of quantification"
    #[arg(
        long,
        value_name = "MARKER=FIELD",
        num_args = 1..,
        default_values = DEFAULT_MARKER_LIMITS,
        value_parser = clap::value_parser!(MarkerLimit),
        requires = "unpivot_chemistry",
        help_heading = "Unpivot",
        verbatim_doc_comment
    )]
    marker_limits: Vec<MarkerLimit>,

    /// Move the sheet's columns that are not data dictionary fields into FIELD
    /// as JSON, instead of refusing them. [default when given alone: Remark 1]
    ///
    /// FIELD must be a data dictionary field that takes text. For each row with
    /// data in those columns, FIELD gets a JSON object of their non-blank cells,
    /// keyed by header in sheet order. Text already in FIELD is kept in the
    /// object under FIELD's own header, first. Rows without such data keep FIELD
    /// as it is. Not with --unpivot-chemistry or --unpivot-bioassay.
    ///
    /// Example:
    ///   dkan-importer ... --sheet-name "Sample" --extra-columns-to "Remark 3"
    ///
    ///   Sample Tag | Remark 3    | Slice num | DNA (Yes/No)
    ///   ST01-a     |             | 1         | yes
    ///   ST01-b     | Super dirty | 2         |
    ///
    ///   becomes
    ///
    ///   Sample Tag | Remark 3
    ///   ST01-a     | {"Slice num":1,"DNA (Yes/No)":"yes"}
    ///   ST01-b     | {"Remark 3":"Super dirty","Slice num":2}
    #[arg(
        long,
        value_name = "FIELD",
        num_args = 0..=1,
        default_missing_value = "Remark 1",
        conflicts_with_all = ["unpivot_chemistry", "unpivot_bioassay"],
        verbatim_doc_comment
    )]
    extra_columns_to: Option<String>,

    /// The Master data index workbook (.xlsx), which says how Sample rows are normalised.
    /// Not with --unpivot-chemistry or --unpivot-bioassay.
    ///
    /// It is read and checked before asking for the password: a missing sheet or column
    /// (Matrix mapping, Stations, Station mapping), or a cell its rows cannot be read
    /// with, stops the run, listing every problem.
    ///
    /// Each row's "Sample matrix" becomes the matrix its Matrix mapping sheet gives it
    /// (ignoring capitals and surrounding spaces), and its sub-matrix goes to the data
    /// dictionary field named "sub_matrix", which must exist. Rows whose matrix the index
    /// says is not a sample (such as "field data") are left out, and listed in the run
    /// log. A matrix the index does not have stops the run, listing its rows.
    ///
    /// Each row's Sample Code becomes ONE-BLUE_<case study>_<campaign>_<station>_<matrix
    /// code>_<number>. Rows with the same Sample Code are one parent sample, sharing the
    /// number; so are rows with different Sample Codes but the same station, matrix,
    /// sub-matrix, Date of sampling start, Latitude, Longitude and Depth; a row without a
    /// Sample Code is a parent of its own. The template's Sample Code is kept in the field
    /// "source_sample_code". The parents of each station and matrix are numbered from 1 in
    /// sheet order, so the same sheet always gives the same codes, and a corrected sheet may
    /// renumber them: import its samples and results again together. Only one --sheet-name.
    ///
    /// Example:
    ///   dkan-importer ... --sheet-name "Sample" --index "Master data index.xlsx"
    #[arg(
        long,
        value_name = "PATH",
        conflicts_with_all = ["unpivot_chemistry", "unpivot_bioassay"],
        verbatim_doc_comment
    )]
    index: Option<String>,

    /// With --index: import only the rows of this campaign (its campaign_code in the Master
    /// data index, such as ARC23). Needed when the sheet holds the rows of several campaigns,
    /// as the Arctic one does, since each campaign has a dataset of its own: the rows of the
    /// others are left out, and listed in the run log. Without it, such a sheet stops the run.
    ///
    /// Example:
    ///   dkan-importer ... --index "Master data index.xlsx" --campaign ARC23
    #[arg(long, value_name = "CODE", requires = "index", verbatim_doc_comment)]
    campaign: Option<String>,

    /// With --index: take the case study and campaign of each row's new Sample code from its
    /// own "Case study" and "Campaign code" cells, as the Biota templates have them, instead
    /// of from its station in the index. Each row's station is then the one its Station
    /// mapping row gives, whatever its Station Label, and the Station mapping rows need no
    /// campaign_code. Every row is kept: one file is one dataset, even with several campaign
    /// codes. A row whose cells are blank, are not letters and digits only, or whose case
    /// study is not its station's, stops the run, listing its rows.
    ///
    /// Example:
    ///   dkan-importer ... --index "Master data index.xlsx" --codes-from-columns
    #[arg(
        long,
        requires = "index",
        conflicts_with = "campaign",
        verbatim_doc_comment
    )]
    codes_from_columns: bool,

    /// With --index: make each row's new Sample code from its own "Case study" cell, the code
    /// of its "Name of sea" in the index's Sea mapping sheet, and the year of its Date of
    /// sampling start, as ONE-BLUE_C01_BLS25_BIO_000001, for the Biota templates, whose
    /// samples have no station: no station is set. A row whose case study is blank or not
    /// letters and digits only, whose sea is blank or not in the Sea mapping, or whose date
    /// does not begin with a year, stops the run, listing its rows.
    ///
    /// Example:
    ///   dkan-importer ... --index "Master data index.xlsx" --codes-from-seas
    #[arg(
        long,
        requires = "index",
        conflicts_with_all = ["campaign", "codes_from_columns"],
        verbatim_doc_comment
    )]
    codes_from_seas: bool,

    /// With --codes-from-seas: number the codes after those of the same sheet of this Excel
    /// file, made the same way, when the two files' codes share prefixes (the same case study,
    /// sea and year). Repeat it for several files, in the order they are numbered in: the
    /// same files in the same order always give the same codes. A file whose rows cannot all
    /// be given a code stops the run.
    ///
    /// Example, the third of three files:
    ///   dkan-importer ... --codes-from-seas --number-after first.xlsx --number-after second.xlsx
    #[arg(
        long,
        value_name = "EXCEL_FILE",
        requires = "codes_from_seas",
        verbatim_doc_comment
    )]
    number_after: Vec<String>,

    /// Give each row the new Sample code of its template Sample Code, read from the CSV file
    /// of the same template's Samples import (its source_sample_code and sample_code
    /// columns), and keep the template's in source_sample_code. For the sheets that point to
    /// their sample by its template Sample Code, such as Biota parameters: the data
    /// dictionary needs a source_sample_code field. A row whose Sample Code is blank or not in
    /// the CSV file stops the run, listing its rows.
    ///
    /// Example, after the Samples import saved sample_<dataset>_<time>.csv:
    ///   dkan-importer ... --sheet-name "Biota parameters" --sample-codes-from sample_<dataset>_<time>.csv
    #[arg(
        long,
        value_name = "SAMPLES_CSV_FILE",
        conflicts_with = "index",
        verbatim_doc_comment
    )]
    sample_codes_from: Option<String>,

    /// With --unpivot-bioassay: the UUID of the Analyses data dictionary, which
    /// validates the analyses uploaded beside the results. Not with --check.
    #[arg(
        long,
        value_name = "UUID",
        requires = "unpivot_bioassay",
        conflicts_with = "check",
        help_heading = "Unpivot",
        verbatim_doc_comment
    )]
    analyses_dictionary_id: Option<String>,

    /// With --unpivot-bioassay and --check: the Analyses data dictionary file,
    /// as <site>/api/1/metastore/schemas/data-dictionary/items/<UUID> serves it.
    #[arg(
        long,
        value_name = "FILE",
        requires_all = ["unpivot_bioassay", "check"],
        help_heading = "Unpivot",
        verbatim_doc_comment
    )]
    analyses_dictionary_file: Option<String>,

    /// With --unpivot-bioassay: number the analyses after those of the same
    /// sheet of this Excel file, as unique across files. Repeat it for several
    /// files, in the order they are numbered in: the same files in the same
    /// order always give the same ids.
    ///
    /// Example, the second of two campaigns:
    ///   dkan-importer ... --unpivot-bioassay --analyses-number-after first.xlsx
    #[arg(
        long,
        value_name = "EXCEL_FILE",
        requires = "unpivot_bioassay",
        help_heading = "Unpivot",
        verbatim_doc_comment
    )]
    analyses_number_after: Vec<String>,
}

fn main() -> ExitCode {
    let arguments = Args::parse();
    let sheet_names = match SheetNames::new(arguments.sheet_name) {
        Ok(sheet_names) => sheet_names,
        Err(e) => {
            eprintln!("❌ {e}");
            return ExitCode::FAILURE;
        }
    };
    let mode = match (
        arguments.check,
        arguments.dictionary_file,
        arguments.base_url,
        arguments.username,
        arguments.dataset_id,
        arguments.data_dictionary_id,
    ) {
        (true, Some(dictionary_file), None, None, None, None) => Mode::Check { dictionary_file },
        (false, Some(_), ..) => Args::command()
            .error(
                ErrorKind::MissingRequiredArgument,
                "--dictionary-file is only read with --check",
            )
            .exit(),
        (
            false,
            None,
            Some(base_url),
            Some(username),
            Some(dataset_id),
            Some(data_dictionary_id),
        ) => Mode::Upload(Upload {
            base_url,
            username,
            dataset_id,
            data_dictionary_id,
        }),
        // clap requires either --check with --dictionary-file, or all the upload arguments
        _ => {
            eprintln!(
                "❌ Give --check with --dictionary-file, or --base-url, --username, --dataset-id and --data-dictionary-id"
            );
            return ExitCode::FAILURE;
        }
    };
    let files = RunFiles::now(
        match &mode {
            Mode::Upload(upload) => &upload.dataset_id,
            Mode::Check { .. } => "check",
        },
        &sheet_names,
    );
    let unpivot = match (arguments.unpivot_chemistry, arguments.headers_column) {
        (true, Some(headers_column)) => Some(Unpivoting::Chemistry(Unpivot {
            headers_column,
            values_column: arguments.values_column,
            values_markers: arguments.values_markers,
            marker_limits: arguments.marker_limits,
        })),
        // clap makes --unpivot-chemistry require --headers-column
        (true, None) => {
            eprintln!("❌ --unpivot-chemistry requires --headers-column");
            return ExitCode::FAILURE;
        }
        (false, _) if arguments.unpivot_bioassay => {
            let analyses_dictionary = match (
                &mode,
                arguments.analyses_dictionary_id,
                arguments.analyses_dictionary_file,
            ) {
                (Mode::Upload(_), Some(id), None) => id,
                (Mode::Check { .. }, None, Some(file)) => file,
                (Mode::Upload(_), ..) => Args::command()
                    .error(
                        ErrorKind::MissingRequiredArgument,
                        "--unpivot-bioassay needs --analyses-dictionary-id, for the analyses uploaded beside the results",
                    )
                    .exit(),
                (Mode::Check { .. }, ..) => Args::command()
                    .error(
                        ErrorKind::MissingRequiredArgument,
                        "--unpivot-bioassay with --check needs --analyses-dictionary-file",
                    )
                    .exit(),
            };
            // Named like the results' file, as if its sheet were "Analyses"
            let analyses_sheet = match SheetNames::new(vec!["Analyses".to_string()]) {
                Ok(sheet) => sheet,
                Err(e) => {
                    eprintln!("❌ {e}");
                    return ExitCode::FAILURE;
                }
            };
            let analyses_files = RunFiles::now(
                match &mode {
                    Mode::Upload(upload) => &upload.dataset_id,
                    Mode::Check { .. } => "check",
                },
                &analyses_sheet,
            );
            Some(Unpivoting::Bioassay(BioassayRun {
                analyses_dictionary,
                analyses_csv_file_name: analyses_files.csv,
                number_after: arguments.analyses_number_after,
            }))
        }
        (false, _) => None,
    };
    let import = Import {
        excel_file: arguments.excel_file,
        sheet_names,
        mode,
        csv_file_name: files.csv,
        unpivot,
        extra_columns_to: arguments.extra_columns_to,
        index_file: arguments.index,
        campaign: if arguments.codes_from_seas {
            Campaign::FromSeas {
                after: arguments.number_after,
            }
        } else if arguments.codes_from_columns {
            Campaign::FromColumns
        } else {
            Campaign::OfStations(arguments.campaign)
        },
        sample_codes_from: arguments.sample_codes_from,
    };
    let mut environment = Terminal {
        password: arguments.password,
        errors_log: files.errors,
    };

    let log_path = files.log;
    let mut log = match RunLog::create(&log_path) {
        Ok(log) => log,
        Err(e) => {
            eprintln!("❌ Cannot write the run log \"{log_path}\": {e}");
            return ExitCode::FAILURE;
        }
    };
    // The run prints its own error, and last what became of the CSV file and of the upload
    match run(&import, &mut environment, &mut log) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(log_error) => {
            eprintln!("❌ Cannot write the run log \"{log_path}\": {log_error}");
            ExitCode::FAILURE
        }
    }
}

/// The real environment of an import: the file system, DKAN over HTTP, and the terminal to ask
/// for the password
struct Terminal {
    /// The password given with --password, if any; asked for otherwise
    password: Option<String>,
    /// The run's error log; see [`RunFiles`]
    errors_log: String,
}

impl Environment for Terminal {
    type Dkan = HttpDkan;

    fn read_file(&mut self, path: &str) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }

    fn connect(&mut self, base_url: HttpsUrl, username: &str) -> anyhow::Result<HttpDkan> {
        let password = match self.password.take() {
            Some(password) => password,
            None => prompt_password("Password: ")
                .map_err(|e| anyhow::anyhow!("Failed to read the password: {e}"))?,
        };
        Ok(HttpDkan::new(base_url, username, password, Client::new()))
    }

    fn save_csv(&mut self, file_name: &str, csv: &[u8]) -> io::Result<()> {
        std::fs::write(file_name, csv)
    }

    fn append_error_log(&mut self, title: &str, details: &str) -> io::Result<()> {
        append_error_to_log(Path::new(&self.errors_log), title, details)
    }
}
