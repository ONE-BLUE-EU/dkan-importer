//! The import itself: read the Excel file, validate it against DKAN's data dictionary, and upload
//! it as a distribution of a dataset; or, with [`Mode::Check`], validate it against a data
//! dictionary file and only save the CSV file. Everything outside the importer, DKAN included, is reached
//! through [`Environment`], so tests run whole imports against fakes.

use crate::dkan::{Dkan, HttpsUrl, NewDistribution};
use crate::model::{DataDictionary, dictionary_url};
use crate::run_log::{RunLog, changes_lines, converted_rows_lines, questions_lines};
use excel_core::anyhow::{self, Result};
use excel_core::bioassay::{BioassayUnpivot, RESULT_VALUE_FIELD_NAME};
use excel_core::master_index::{
    CAMPAIGN_CODE_COLUMN, CASE_STUDY_COLUMN, CampaignSource, MasterIndex, SEA_MAPPING_SHEET,
    STATION_ID_FIELD_NAME, SUB_MATRIX_FIELD_NAME, SeaMapping,
};
use excel_core::sample_code::{
    CodeColumns, LargestNumbers, Places, SAMPLE_CODE_FIELD_NAME, SAMPLE_TAG_FIELD_NAME,
    SOURCE_SAMPLE_CODE_FIELD_NAME, SampleCodeMap,
};
use excel_core::serde_json::Value;
use excel_core::{ExcelValidator, ExcelValidatorBuilder, RowsRefused, Unpivot};
use std::collections::{HashMap, HashSet};
use std::io::{self, Write};

/// The heading of the validation report in the error log
pub const VALIDATION_REPORT_TITLE: &str = "Excel Validation Error Report";

/// The sheets an import reads, in the order given: at least one, and none twice. Several are
/// merged into one CSV file, each read and validated on its own.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetNames {
    first: String,
    rest: Vec<String>,
}

impl SheetNames {
    /// Refused when `names` is empty or names a sheet more than once
    pub fn new(names: Vec<String>) -> std::result::Result<Self, String> {
        let mut seen = HashSet::new();
        if let Some(twice) = names.iter().find(|name| !seen.insert(name.as_str())) {
            return Err(format!("The sheet \"{twice}\" is given more than once."));
        }
        let mut names = names.into_iter();
        let Some(first) = names.next() else {
            return Err("No sheet given.".to_string());
        };
        Ok(SheetNames {
            first,
            rest: names.collect(),
        })
    }

    pub fn first(&self) -> &str {
        &self.first
    }

    /// Every sheet, in the order given
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.first.as_str()).chain(self.rest.iter().map(String::as_str))
    }

    /// How many sheets are merged, when more than one is given
    pub fn merged(&self) -> Option<usize> {
        (!self.rest.is_empty()).then(|| self.rest.len().saturating_add(1))
    }
}

/// What an import is given. Never a credential: those stay with the [`Environment`].
#[derive(Debug, Clone)]
pub struct Import {
    /// The path of the Excel file, as given
    pub excel_file: String,
    pub sheet_names: SheetNames,
    pub mode: Mode,
    /// The name the CSV is saved, and uploaded, as; see [`crate::utils::RunFiles`]
    pub csv_file_name: String,
    /// How a wide sheet becomes one row per result, when it is one
    pub unpivot: Option<Unpivoting>,
    /// The field the sheet's extra columns move into; see
    /// [`ExcelValidatorBuilder::extra_columns_to`]
    pub extra_columns_to: Option<String>,
    /// The path of the Master data index, as given; see [`MasterIndex`]
    pub index_file: Option<String>,
    /// With the index: where the case study and campaign of each row's new Sample code come from
    pub campaign: Campaign,
    /// The path of the CSV file of a Samples import, as given: the rows' template Sample Codes are
    /// replaced by the new codes it gives them; see [`SampleCodeMap`]. Not with the index.
    pub sample_codes_from: Option<String>,
}

/// Where the case study and campaign of each row's new Sample code come from, with the index
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Campaign {
    /// The row's station's, keeping the rows of the campaign given only; see
    /// [`excel_core::master_index::StationsAssigned::keep_campaign`]
    OfStations(Option<String>),
    /// The row's own Case study and Campaign code cells; every row is kept. See
    /// [`CampaignSource::Columns`].
    FromColumns,
    /// No campaign and no station: the row's own Case study cell, its sea and its year; every
    /// row is kept. See [`Places::Seas`]. Numbered after the Sample sheets of the Excel files
    /// `after`, in that order, whose codes share prefixes with this file's.
    FromSeas { after: Vec<String> },
}

/// How a wide sheet becomes one row per result
#[derive(Debug, Clone)]
pub enum Unpivoting {
    /// Analytical results: one column per sample; see [`Unpivot`]
    Chemistry(Unpivot),
    /// Bioassay results: one column per group of samples, each tag going to the field named
    /// `sample_tag`, each result to `result_value`, and each tag's code in the Sample sheet to
    /// `source_sample_code`, when the data dictionary has it; see [`BioassayUnpivot`]
    Bioassay,
}

/// What a run does with the rows it validates
#[derive(Debug, Clone)]
pub enum Mode {
    /// Validate against DKAN's data dictionary and add the CSV file to a dataset
    Upload(Upload),
    /// Validate against the data dictionary in a file and save the CSV file. Nothing is logged in
    /// to or uploaded, so a sheet can be checked before its data dictionary or dataset is in DKAN.
    Check {
        /// The path of the data dictionary file, as given; see [`DataDictionary::from_item`]
        dictionary_file: String,
    },
}

/// Where an upload goes, and the data dictionary DKAN validates it with
#[derive(Debug, Clone)]
pub struct Upload {
    /// The DKAN base URL, as given: refused unless https, before anything else is done
    pub base_url: String,
    pub username: String,
    pub dataset_id: String,
    pub data_dictionary_id: String,
}

/// Everything an import reads or writes outside the importer, apart from the run log
pub trait Environment {
    type Dkan: Dkan;

    /// The bytes of the file at `path`: the Excel file imported, the Master data index, or the
    /// data dictionary file
    fn read_file(&mut self, path: &str) -> io::Result<Vec<u8>>;

    /// DKAN at `base_url`, logged in as `username`: asking for the password, unless it was given
    fn connect(&mut self, base_url: HttpsUrl, username: &str) -> Result<Self::Dkan>;

    /// Save `csv`, the CSV file uploaded, as `file_name`, beside the run log
    fn save_csv(&mut self, file_name: &str, csv: &[u8]) -> io::Result<()>;

    /// Append `details` to the error log under `title`
    fn append_error_log(&mut self, title: &str, details: &str) -> io::Result<()>;
}

/// In place of a name the run stopped before reaching DKAN for
const DKAN_NOT_REACHED: &str = "the run stopped before reaching DKAN";
/// In place of the data dictionary's name, when checking stopped before reading its file
const FILE_NOT_REACHED: &str = "the run stopped before reading the data dictionary file";
/// The last line of a check, whatever became of the CSV file
const CHECK_ONLY: &str = "ℹ️  Nothing uploaded: --check validates and saves the CSV file only";

/// A name read from DKAN for the top of the run log
enum Name {
    Read(String),
    /// Why not
    NotRead(String),
}

impl std::fmt::Display for Name {
    /// One line, whatever the reason the name was not read
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Name::Read(name) => f.write_str(name),
            Name::NotRead(why) => write!(
                f,
                "(not read: {})",
                why.split_whitespace().collect::<Vec<_>>().join(" ")
            ),
        }
    }
}

/// The name of the file at `path`, without its directories, whether separated by `/` or `\\`
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(path)
}

/// The top of the run log: the file and each sheet, then the dataset and the data dictionary,
/// each with its name (when checking, the data dictionary file instead, and no dataset), then two
/// blank lines
fn header(import: &Import, dataset_name: &Name, dictionary_name: &Name) -> Vec<String> {
    let mut lines = vec![format!("Excel file: {}", file_name(&import.excel_file))];
    lines.extend(
        import
            .sheet_names
            .iter()
            .map(|sheet| format!("Excel sheet: {sheet}")),
    );
    if let Some(index_file) = &import.index_file {
        lines.push(format!("Master data index: {}", file_name(index_file)));
    }
    if let Some(csv_file) = &import.sample_codes_from {
        lines.push(format!("Samples CSV file: {}", file_name(csv_file)));
    }
    match &import.mode {
        Mode::Upload(upload) => lines.extend([
            format!("Dataset Name: {dataset_name}"),
            format!("Dataset ID: {}", upload.dataset_id),
            format!("Dictionary Name: {dictionary_name}"),
            format!("Dictionary ID: {}", upload.data_dictionary_id),
        ]),
        Mode::Check { dictionary_file } => lines.extend([
            format!("Dictionary file: {}", file_name(dictionary_file)),
            format!("Dictionary Name: {dictionary_name}"),
        ]),
    }
    lines.extend([String::new(), String::new()]);
    lines
}

/// The steps before the top of the run log can name the dataset and the data dictionary; they
/// log nothing
struct Reached<'a, D> {
    destination: Destination<'a, D>,
    workbook: Vec<u8>,
    /// When given
    index: Option<MasterIndex>,
    /// The Excel files to number after, with their paths; see [`Campaign::FromSeas`]
    after: Vec<(String, Vec<u8>)>,
    /// When given, with the CSV file's path; see [`Import::sample_codes_from`]
    sample_codes: Option<(String, SampleCodeMap)>,
    /// Only shown when uploading
    dataset_name: Name,
    /// Needed to validate the rows, so stopping the run once the top of the log is written
    data_dictionary: Result<DataDictionary>,
}

/// Where the CSV file goes once saved
enum Destination<'a, D> {
    /// To DKAN, logged in, as a distribution of the dataset of `upload`
    Dataset {
        dkan: D,
        base_url: HttpsUrl,
        upload: &'a Upload,
    },
    /// Nowhere: the run only checks
    Checked,
}

fn reach<'a, E: Environment>(
    import: &'a Import,
    environment: &mut E,
) -> std::result::Result<Reached<'a, E::Dkan>, Box<dyn std::error::Error>> {
    let (upload, base_url) = match &import.mode {
        Mode::Check { dictionary_file } => {
            let Inputs {
                workbook,
                index,
                after,
                sample_codes,
            } = read_inputs(import, environment)?;
            return Ok(Reached {
                destination: Destination::Checked,
                workbook,
                index,
                after,
                sample_codes,
                dataset_name: Name::NotRead("checking: no dataset".to_string()),
                data_dictionary: read_dictionary_file(environment, dictionary_file),
            });
        }
        // Before asking for anything: the login is sent with basic auth
        Mode::Upload(upload) => (upload, upload.base_url.parse::<HttpsUrl>()?),
    };
    // Before asking for the password
    let Inputs {
        workbook,
        index,
        after,
        sample_codes,
    } = read_inputs(import, environment)?;
    let dkan = environment.connect(base_url.clone(), &upload.username)?;
    // A bad login must stop the run before anything is written
    dkan.check_login()?;
    // Only for the run log: a dataset that cannot be read stops the run when it is added to
    let dataset_name = match dkan.dataset_title(&upload.dataset_id) {
        Ok(title) => Name::Read(title),
        Err(e) => Name::NotRead(e.to_string()),
    };
    let data_dictionary = dkan.data_dictionary(&upload.data_dictionary_id);
    Ok(Reached {
        destination: Destination::Dataset {
            dkan,
            base_url,
            upload,
        },
        workbook,
        index,
        after,
        sample_codes,
        dataset_name,
        data_dictionary,
    })
}

/// The Excel file, the Master data index, when given, the Excel files to number after, each with
/// its path, and the Samples CSV file's codes, when given: one that cannot be read stops the run
struct Inputs {
    workbook: Vec<u8>,
    index: Option<MasterIndex>,
    after: Vec<(String, Vec<u8>)>,
    sample_codes: Option<(String, SampleCodeMap)>,
}

/// The Excel file and the Master data index, when given, and the Excel files to number after: a
/// wrong one stops the run
fn read_inputs<E: Environment>(
    import: &Import,
    environment: &mut E,
) -> std::result::Result<Inputs, Box<dyn std::error::Error>> {
    // The Sample codes of one sheet are numbered together
    if import.index_file.is_some() && import.sheet_names.merged().is_some() {
        return Err(
            "--index normalises one Sample sheet: give --sheet-name once."
                .to_string()
                .into(),
        );
    }
    let workbook = environment
        .read_file(&import.excel_file)
        .map_err(|e| format!("Cannot read the Excel file \"{}\": {e}", import.excel_file))?;
    let index = match &import.index_file {
        None => None,
        Some(path) => {
            let bytes = environment
                .read_file(path)
                .map_err(|e| format!("Cannot read the Master data index \"{path}\": {e}"))?;
            Some(MasterIndex::parse(&bytes)?)
        }
    };
    let mut after = Vec::new();
    if let Campaign::FromSeas { after: paths } = &import.campaign {
        for path in paths {
            let bytes = environment.read_file(path).map_err(|e| {
                format!("Cannot read the Excel file to number after \"{path}\": {e}")
            })?;
            after.push((path.clone(), bytes));
        }
    }
    let sample_codes = match &import.sample_codes_from {
        None => None,
        Some(path) => {
            let bytes = environment
                .read_file(path)
                .map_err(|e| format!("Cannot read the Samples CSV file \"{path}\": {e}"))?;
            let map = SampleCodeMap::from_csv(&bytes).map_err(|e| format!("\"{path}\": {e}"))?;
            Some((path.clone(), map))
        }
    };
    Ok(Inputs {
        workbook,
        index,
        after,
        sample_codes,
    })
}

/// The data dictionary in the file at `path`; see [`DataDictionary::from_item`]
fn read_dictionary_file<E: Environment>(environment: &mut E, path: &str) -> Result<DataDictionary> {
    let bytes = environment
        .read_file(path)
        .map_err(|e| anyhow::anyhow!("Cannot read the data dictionary file \"{path}\": {e}"))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| anyhow::anyhow!("The data dictionary file \"{path}\" is not UTF-8 text"))?;
    DataDictionary::from_item(&text)
        .map_err(|e| anyhow::anyhow!("The data dictionary file \"{path}\": {e}"))
}

/// How far an import got, for the last lines of the run
enum Progress {
    NothingGenerated,
    /// The CSV file generated, but not saved, so not uploaded
    CsvNotSaved {
        rows: usize,
    },
    /// The CSV file generated and saved
    CsvGenerated {
        rows: usize,
    },
    /// The CSV file uploaded, not yet added to the dataset
    Uploaded {
        rows: usize,
        file_url: String,
    },
    Added {
        rows: usize,
        dataset_title: String,
        replaced: Replaced,
    },
}

/// The CSV distribution replaced by the one added
enum Replaced {
    Nothing,
    /// Its file, deleted
    Deleted(String),
    /// Its file, not deleted (yet)
    NotDeleted(String),
}

/// The last two lines of every run: whether the CSV file was generated, under which name, and
/// whether it was uploaded and added to the dataset
fn closing_lines(import: &Import, progress: &Progress) -> [String; 2] {
    let name = &import.csv_file_name;
    let csv = match progress {
        Progress::NothingGenerated => "❌ CSV file not generated".to_string(),
        Progress::CsvNotSaved { rows } => {
            format!("❌ CSV file generated ({rows} row(s)), but not saved as {name}")
        }
        Progress::CsvGenerated { rows }
        | Progress::Uploaded { rows, .. }
        | Progress::Added { rows, .. } => format!("✅ CSV file saved: {name} ({rows} row(s))"),
    };
    let dataset_id = match &import.mode {
        Mode::Upload(upload) => &upload.dataset_id,
        Mode::Check { .. } => return [csv, CHECK_ONLY.to_string()],
    };
    let upload = match progress {
        Progress::NothingGenerated
        | Progress::CsvNotSaved { .. }
        | Progress::CsvGenerated { .. } => "❌ Nothing uploaded".to_string(),
        Progress::Uploaded { file_url, .. } => {
            format!("❌ Uploaded {name} to {file_url}, but not added to dataset {dataset_id}")
        }
        Progress::Added {
            dataset_title,
            replaced,
            ..
        } => {
            let added = format!(
                "Uploaded {name} and added it to dataset \"{dataset_title}\" ({dataset_id})"
            );
            match replaced {
                Replaced::Nothing => format!("✅ {added} as a new distribution"),
                Replaced::Deleted(previous) => {
                    format!("✅ {added}, replacing {previous}, whose file was deleted")
                }
                Replaced::NotDeleted(previous) => {
                    format!("⚠️  {added}, replacing {previous}, whose file could not be deleted")
                }
            }
        }
    };
    [csv, upload]
}

/// Run `import`, logging every step to `log`, then the error that stopped it, if any, and last
/// what became of the CSV file and of the upload. Stops at the first failure, before anything is
/// uploaded when the file, the login, the data dictionary or the rows are refused. Whether it
/// succeeded; an error only when the log cannot be written.
pub fn run<E: Environment, L: Write, O: Write, R: Write>(
    import: &Import,
    environment: &mut E,
    log: &mut RunLog<L, O, R>,
) -> io::Result<bool> {
    let mut progress = Progress::NothingGenerated;
    let result = steps(import, environment, log, &mut progress);
    if let Err(e) = &result {
        log.error(&format!("❌ {e}"))?;
    }
    log.info("")?;
    for line in closing_lines(import, &progress) {
        log.info(&line)?;
    }
    Ok(result.is_ok())
}

/// The steps of `import`, recording in `progress` how far it got
fn steps<E: Environment, L: Write, O: Write, R: Write>(
    import: &Import,
    environment: &mut E,
    log: &mut RunLog<L, O, R>,
    progress: &mut Progress,
) -> std::result::Result<(), Box<dyn std::error::Error>> {
    let reached = reach(import, environment);
    let not_reached = || {
        Name::NotRead(match import.mode {
            Mode::Upload(_) => DKAN_NOT_REACHED.to_string(),
            Mode::Check { .. } => FILE_NOT_REACHED.to_string(),
        })
    };
    let (dataset_name, dictionary_name) = match &reached {
        Ok(reached) => (
            &reached.dataset_name,
            match &reached.data_dictionary {
                Ok(dictionary) => Name::Read(dictionary.name.clone()),
                Err(e) => Name::NotRead(e.to_string()),
            },
        ),
        Err(_) => (&not_reached(), not_reached()),
    };
    let top = header(import, dataset_name, &dictionary_name);
    log.notes(&top)?;

    let Reached {
        destination,
        workbook,
        index,
        after,
        sample_codes,
        data_dictionary,
        ..
    } = reached?;
    if let Some(index) = &index {
        log.info(&format!("✅ {}", index.summary()))?;
    }
    let data_dictionary = data_dictionary?;
    let json_schema = data_dictionary.to_json_schema()?;
    let title_to_name_mapping =
        DataDictionary::create_title_to_name_mapping(&data_dictionary.fields)?;
    // Before reading the sheets: without these fields, normalised rows cannot be uploaded
    let normalise = match index {
        None => None,
        Some(index) => {
            let titles = |name| field_title(&title_to_name_mapping, name, BY_INDEX);
            let sub_matrix = titles(SUB_MATRIX_FIELD_NAME)?;
            let (sample_code, sample_tag, source_sample_code) = (
                titles(SAMPLE_CODE_FIELD_NAME)?,
                titles(SAMPLE_TAG_FIELD_NAME)?,
                titles(SOURCE_SAMPLE_CODE_FIELD_NAME)?,
            );
            let placing = match &import.campaign {
                Campaign::OfStations(_) | Campaign::FromColumns => Placing::Stations {
                    station: titles(STATION_ID_FIELD_NAME)?,
                },
                Campaign::FromSeas { .. } => match index.seas() {
                    Some(seas) => Placing::Seas(seas.clone()),
                    None => {
                        return Err(format!(
                            "The Master data index has no \"{SEA_MAPPING_SHEET}\" sheet, needed to make the Sample codes from the rows' seas."
                        )
                        .into());
                    }
                },
            };
            Some(Normalise {
                index,
                sub_matrix,
                placing,
                sample_code,
                sample_tag,
                source_sample_code,
            })
        }
    };

    // Also before reading the sheets: the fields a bioassay sheet is unpivoted into
    let bioassay = match &import.unpivot {
        Some(Unpivoting::Bioassay) => {
            let titles = |name| field_title(&title_to_name_mapping, name, BY_BIOASSAY);
            Some(BioassayUnpivot {
                headers_column: titles(SAMPLE_TAG_FIELD_NAME)?,
                values_column: titles(RESULT_VALUE_FIELD_NAME)?,
                source_code_column: titles(SOURCE_SAMPLE_CODE_FIELD_NAME).ok(),
            })
        }
        None | Some(Unpivoting::Chemistry(_)) => None,
    };

    // Also before reading the sheets: the fields the Samples CSV file's codes go into
    let recode = match sample_codes {
        None => None,
        Some((path, map)) => {
            let titles = |name| field_title(&title_to_name_mapping, name, BY_SAMPLES_CSV);
            Some(Recode {
                sample_code: titles(SAMPLE_CODE_FIELD_NAME)?,
                source_sample_code: titles(SOURCE_SAMPLE_CODE_FIELD_NAME)?,
                path,
                map,
            })
        }
    };

    // Before this file's: the numbers its codes continue after
    let mut numbered_after = LargestNumbers::new();
    if let Some(Normalise {
        placing: Placing::Seas(seas),
        ..
    }) = &normalise
    {
        for (path, workbook) in after {
            let numbers = NumberAfter {
                path: &path,
                sheet_name: import.sheet_names.first(),
                extra_columns_to: import.extra_columns_to.as_deref(),
                seas,
            }
            .largest(workbook, &json_schema, normalise.as_ref(), &numbered_after)?;
            log.info(&format!(
                "✅ Sample codes numbered after those of \"{}\": {} parent sample(s)",
                file_name(&path),
                numbers.parents
            ))?;
            numbered_after = numbers.largest;
        }
    }

    let merged = import.sheet_names.merged();
    let mut sheets = Vec::new();
    for sheet_name in import.sheet_names.iter() {
        if merged.is_some() {
            log.info(&format!("Sheet \"{sheet_name}\":"))?;
        }
        let mut builder =
            ExcelValidatorBuilder::new(workbook.clone(), sheet_name, json_schema.clone());
        builder = match &import.unpivot {
            None => builder,
            Some(Unpivoting::Chemistry(unpivot)) => builder.unpivot(unpivot.clone()),
            Some(Unpivoting::Bioassay) => match &bioassay {
                Some(bioassay) => builder.unpivot_bioassay(bioassay.clone()),
                None => builder,
            },
        };
        if let Some(field) = &import.extra_columns_to {
            builder = builder.extra_columns_to(field);
        }
        if normalise.is_some() {
            builder = builder.hold_columns(held_columns(&import.campaign));
        }
        let mut validator = builder.build()?;
        log_sheet(&validator, log)?;
        if let Some(normalise) = &normalise {
            let matrix = validator.normalise_matrix(&normalise.index, &normalise.sub_matrix)?;
            log.info(&format!(
                "✅ Sample matrix normalised with the Master data index in {} row(s)",
                matrix.count()
            ))?;
            log.notes(&matrix.lines())?;
            let stations;
            let places = match &normalise.placing {
                Placing::Seas(seas) => Places::Seas(seas),
                Placing::Stations { station } => {
                    let campaigns = match import.campaign {
                        Campaign::FromColumns => CampaignSource::Columns,
                        Campaign::OfStations(_) | Campaign::FromSeas { .. } => {
                            CampaignSource::Stations
                        }
                    };
                    stations = validator.assign_stations(
                        &normalise.index,
                        file_name(&import.excel_file),
                        station,
                        campaigns,
                    )?;
                    log.info(&stations.line())?;
                    if let Campaign::OfStations(campaign) = &import.campaign {
                        let kept = validator.keep_campaign(&stations, campaign.as_deref())?;
                        log.notes(&kept.lines())?;
                    }
                    Places::Stations {
                        stations: &stations.stations,
                        campaigns,
                    }
                }
            };
            let codes = validator.assign_sample_codes(
                &matrix,
                places,
                normalise.columns(),
                &numbered_after,
            )?;
            log.info(&codes.line())?;
        }
        if let Some(recode) = &recode {
            let rows = validator.recode_sample_codes(
                &recode.map,
                &recode.sample_code,
                &recode.source_sample_code,
            )?;
            log.info(&format!(
                "✅ Sample code given to {rows} row(s) from the Samples CSV file \"{}\" ({} sample(s))",
                file_name(&recode.path),
                recode.map.len()
            ))?;
        }
        sheets.push(validator);
    }
    let rows = sheets
        .iter()
        .map(|sheet| sheet.rows().len())
        .fold(0_usize, usize::saturating_add);
    if let Some(count) = merged {
        // Before validating: rows of sheets that cannot be merged are not worth correcting yet
        ExcelValidator::check_same_columns(&sheets)?;
        log.info(&format!(
            "✅ Merging {count} sheets into one CSV file: {rows} row(s)"
        ))?;
    }

    // Every sheet validated before stopping, so one run lists all there is to correct
    let mut refusals = Vec::new();
    for sheet in &mut sheets {
        if let Err(refused) = sheet.validate_excel() {
            let title = match merged {
                None => VALIDATION_REPORT_TITLE.to_string(),
                Some(_) => format!(
                    "{VALIDATION_REPORT_TITLE}: sheet \"{}\"",
                    sheet.sheet_name()
                ),
            };
            let message = refusal_message(environment, &title, &top, &refused);
            refusals.push(match merged {
                None => message,
                Some(_) => format!("Sheet \"{}\": {message}", sheet.sheet_name()),
            });
        }
    }
    if !refusals.is_empty() {
        return Err(refusals.join("\n").into());
    }
    log.info("✅ Validation completed!")?;

    let csv = ExcelValidator::merged_csv(&sheets, &title_to_name_mapping)
        .map_err(|e| format!("Failed to create CSV with error: {e}"))?;
    *progress = Progress::CsvNotSaved { rows };
    // Before the upload, so that the file sent is kept even if the upload fails
    environment
        .save_csv(&import.csv_file_name, &csv)
        .map_err(|e| format!("Cannot save the CSV file \"{}\": {e}", import.csv_file_name))?;
    *progress = Progress::CsvGenerated { rows };

    let Destination::Dataset {
        dkan,
        base_url,
        upload,
    } = destination
    else {
        return Ok(());
    };
    let file_url = dkan.upload_csv(&import.csv_file_name, csv)?;
    *progress = Progress::Uploaded {
        rows,
        file_url: file_url.clone(),
    };
    let added = dkan.add_distribution(
        &upload.dataset_id,
        NewDistribution {
            file_name: &import.csv_file_name,
            file_url: &file_url,
            data_dictionary_url: &dictionary_url(&base_url, &data_dictionary.id),
        },
    )?;
    *progress = Progress::Added {
        rows,
        dataset_title: added.dataset_title,
        replaced: added
            .previous_csv_filename
            .clone()
            .map_or(Replaced::Nothing, Replaced::NotDeleted),
    };

    // The CSV it replaced is no longer used
    if let Some(previous) = added.previous_csv_filename
        && let Progress::Added { replaced, .. } = progress
    {
        dkan.delete_file(&previous)?;
        *replaced = Replaced::Deleted(previous);
    }
    Ok(())
}

/// What normalising the rows with the Master data index needs: the index, and the titles of the
/// data dictionary fields it fills in
struct Normalise {
    index: MasterIndex,
    sub_matrix: String,
    placing: Placing,
    sample_code: String,
    sample_tag: String,
    source_sample_code: String,
}

impl Normalise {
    fn columns(&self) -> CodeColumns<'_> {
        CodeColumns {
            sample_code: &self.sample_code,
            sample_tag: &self.sample_tag,
            source_sample_code: &self.source_sample_code,
            sub_matrix: &self.sub_matrix,
        }
    }
}

/// What a row's new Sample code is made with besides its case study and matrix
enum Placing {
    /// Its station, set in the field with this title
    Stations { station: String },
    /// Its sea, by the index's Sea mapping, and its year
    Seas(SeaMapping),
}

/// The Samples CSV file's codes, and the titles of the data dictionary fields they go into; see
/// [`Import::sample_codes_from`]
struct Recode {
    path: String,
    map: SampleCodeMap,
    sample_code: String,
    source_sample_code: String,
}

/// The columns kept in the rows until their codes are given, though not dictionary fields
fn held_columns(campaign: &Campaign) -> &'static [&'static str] {
    match campaign {
        Campaign::OfStations(_) => &[],
        Campaign::FromColumns => &[CASE_STUDY_COLUMN, CAMPAIGN_CODE_COLUMN],
        Campaign::FromSeas { .. } => &[CASE_STUDY_COLUMN],
    }
}

/// An Excel file whose codes this file's are numbered after; see [`Campaign::FromSeas`]
struct NumberAfter<'a> {
    path: &'a str,
    sheet_name: &'a str,
    extra_columns_to: Option<&'a str>,
    seas: &'a SeaMapping,
}

impl NumberAfter<'_> {
    /// Its sheet's codes, numbered after `after`, as this file's are: refused when its rows cannot
    /// all be given one
    fn largest(
        &self,
        workbook: Vec<u8>,
        schema: &Value,
        normalise: Option<&Normalise>,
        after: &LargestNumbers,
    ) -> std::result::Result<excel_core::sample_code::SampleCodes, String> {
        let refused = |why: String| {
            format!(
                "Cannot number the Sample codes after those of \"{}\": {why}",
                self.path
            )
        };
        let Some(normalise) = normalise else {
            return Err(refused("no Master data index".to_string()));
        };
        let mut builder = ExcelValidatorBuilder::new(workbook, self.sheet_name, schema.clone())
            .hold_columns(&[CASE_STUDY_COLUMN]);
        if let Some(field) = self.extra_columns_to {
            builder = builder.extra_columns_to(field);
        }
        let mut validator = builder.build().map_err(|e| refused(e.to_string()))?;
        let matrix = validator
            .normalise_matrix(&normalise.index, &normalise.sub_matrix)
            .map_err(refused)?;
        if let Some(problem) = matrix.problem() {
            return Err(refused(problem));
        }
        let codes = validator
            .assign_sample_codes(&matrix, Places::Seas(self.seas), normalise.columns(), after)
            .map_err(refused)?;
        match codes.problem() {
            Some(problem) => Err(refused(problem)),
            None => Ok(codes),
        }
    }
}

/// What fills in the fields [`field_title`] looks for, to say why each is needed
const BY_INDEX: &str = "with the Master data index";
const BY_BIOASSAY: &str = "from the bioassay results with --unpivot-bioassay";
const BY_SAMPLES_CSV: &str = "from the Samples CSV file with --sample-codes-from";

/// The title of the data dictionary field named `name`, from `title_to_name_mapping`; refused
/// when the dictionary has none, as the importer fills it in `by` some means
fn field_title(
    title_to_name_mapping: &HashMap<String, String>,
    name: &str,
    by: &str,
) -> Result<String, String> {
    title_to_name_mapping
        .iter()
        .find(|(_, field)| field.as_str() == name)
        .map(|(title, _)| title.clone())
        .ok_or_else(|| {
            format!(
                "The data dictionary has no field named \"{name}\", which the importer fills in {by}. Add it to the data dictionary and try again."
            )
        })
}

/// Log what reading the sheet of `validator` did: its summaries, the converted rows, every
/// change made to a cell, and the questions to the data owners
fn log_sheet<L: Write, O: Write, R: Write>(
    validator: &ExcelValidator,
    log: &mut RunLog<L, O, R>,
) -> io::Result<()> {
    if let Some(summary) = validator.error_cells_summary() {
        log.info(&format!("⚠️  {summary}"))?;
    }
    if let Some(summary) = validator.unpivot_summary() {
        log.info(&format!("✅ {summary}"))?;
    }
    if let Some(summary) = validator.extra_columns_summary() {
        log.info(&format!("✅ {summary}"))?;
    }
    log.notes(&converted_rows_lines(validator.converted_rows()))?;
    log.notes(&changes_lines(&validator.change_lines()))?;
    // Printed as well as logged: the data owners have to answer them
    for line in questions_lines(validator.questions()) {
        log.info(&line)?;
    }
    Ok(())
}

/// The message of `refused`, its report of the rows failing validation, if any, appended to the
/// error log under `title`, after `top`, the top of the run log, so the entry names its run. If
/// the log cannot be written, the message carries the report rather than pointing the user at a
/// log that lacks it.
fn refusal_message<E: Environment>(
    environment: &mut E,
    title: &str,
    top: &[String],
    refused: &RowsRefused,
) -> String {
    let mut message = refused.to_string();
    if let Some(invalid) = &refused.invalid_rows {
        let entry = format!("{}\n{}", top.join("\n"), invalid.report);
        match environment.append_error_log(title, &entry) {
            Ok(()) => message.push_str(" Check the error log for details."),
            Err(e) => message.push_str(&format!(
                " The error log could not be written ({e}), so the details follow:\n{}",
                invalid.report
            )),
        }
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn sheet_names_keep_the_order_given() {
        let sheets = SheetNames::new(names(&["Water", "Air", "Sediment"])).unwrap();

        assert_eq!(sheets.first(), "Water");
        assert_eq!(
            sheets.iter().collect::<Vec<_>>(),
            vec!["Water", "Air", "Sediment"]
        );
        assert_eq!(sheets.merged(), Some(3));
    }

    #[test]
    fn one_sheet_is_not_a_merge() {
        let sheets = SheetNames::new(names(&["Water"])).unwrap();

        assert_eq!(sheets.iter().collect::<Vec<_>>(), vec!["Water"]);
        assert_eq!(sheets.merged(), None);
    }

    #[test]
    fn no_sheet_is_refused() {
        assert_eq!(
            SheetNames::new(Vec::new()),
            Err("No sheet given.".to_string())
        );
    }

    /// Its rows would be uploaded twice
    #[test]
    fn a_sheet_given_twice_is_refused() {
        let refused = SheetNames::new(names(&["Water", "Air", "Water"]));

        let expected = "The sheet \"Water\" is given more than once.";
        assert_eq!(refused, Err(expected.to_string()));
    }

    /// Whatever the path, relative or absolute, with `/` or `\\`
    #[test]
    fn the_file_name_is_the_path_without_its_directories() {
        let cases = [
            (
                "Sample_Collection&Results_Arctic 1.xlsx",
                "Sample_Collection&Results_Arctic 1.xlsx",
            ),
            (
                "data/Sample_Collection&Results_Arctic 1.xlsx",
                "Sample_Collection&Results_Arctic 1.xlsx",
            ),
            ("./data/samples.xlsx", "samples.xlsx"),
            ("../../data/2026/samples.xlsx", "samples.xlsx"),
            ("/home/user/data/samples.xlsx", "samples.xlsx"),
            ("~/data/samples.xlsx", "samples.xlsx"),
            ("data\\samples.xlsx", "samples.xlsx"),
            ("C:\\Users\\user\\Desktop\\samples.xlsx", "samples.xlsx"),
            ("data/2026\\samples.xlsx", "samples.xlsx"),
            ("data/", "data"),
        ];
        for (path, expected) in cases {
            assert_eq!(file_name(path), expected, "{path}");
        }
    }

    /// A reason such as an HTML error page keeps the name one line
    #[test]
    fn a_name_not_read_stays_one_line_whatever_the_reason() {
        let name = Name::NotRead(
            "Failed to get dataset ds-1: <html>\n  <body>Not found</body>\n</html>".to_string(),
        );

        let expected =
            "(not read: Failed to get dataset ds-1: <html> <body>Not found</body> </html>)";
        assert_eq!(name.to_string(), expected);
    }
}
