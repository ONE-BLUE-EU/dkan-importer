#![allow(clippy::needless_return, non_snake_case)]

// Re-export common dependencies for use by dependent crates
pub use anyhow;
pub use log;
pub use reqwest;
pub use serde;
pub use serde_json;

pub mod bioassay;
mod excel_validator;
pub mod master_index;
pub mod sample_code;
pub mod utils;
pub mod writers;

// Test utilities - only compiled when testing or with test feature
// #[cfg(test)] alone doesn't work for integration tests (they're external crates)
// The feature flag makes it available to integration tests via dev-dependencies
#[cfg(any(test, feature = "test"))]
pub mod test_utils;

pub use excel_validator::{
    CellValue, Change, ChangeKind, Closest, Concentration, ConvertedRow, Counterpart,
    DEFAULT_MARKER_LIMITS, DEFAULT_VALUES_MARKERS, DETECTION_FIELD, DKAN_IMPORT_BLOCK_BYTES,
    Difference, ExcelValidator, ExcelValidatorBuilder, FieldSchema, IDENTIFICATION_LEVEL,
    IDENTIFICATION_LEVEL_FIELD, InvalidRows, LOD_FIELD, LOQ_FIELD, MarkerLimit, Question,
    RowsRefused, SchemaType, SheetCell, SkipReason, UNITS_FIELD, Unpivot,
    bioassay_analysis_numbers, parse_values_marker,
};
