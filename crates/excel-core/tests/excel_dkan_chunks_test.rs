//! DKAN's datastore imports a CSV in blocks of 8 KiB and converts each block to UTF-8 on its
//! own, so a character whose bytes a block boundary cuts in two is stored garbled (`µm` as
//! `Âµm`). The CSV is written so that no boundary cuts a character, with the values unchanged.

mod common;

use common::Cell::Text;
use common::{create_simple_mapping, test_workbook};
use excel_core::serde_json::json;
use excel_core::{DKAN_IMPORT_BLOCK_BYTES, ExcelValidatorBuilder};

/// The CSV of a sheet whose one row holds a remark `padding` x's long, then "µm"
fn csv_with_micro_after(padding: usize) -> (Vec<u8>, String) {
    let remark = format!("{}µm", "x".repeat(padding));
    let rows = vec![
        vec![Text("Sample Tag"), Text("Remark 1")],
        vec![
            Text("ST01"),
            Text(Box::leak(remark.clone().into_boxed_str())),
        ],
    ];
    let schema = json!({
        "type": "object",
        "properties": {
            "Sample Tag": { "type": "string" },
            "Remark 1": { "type": ["string", "null"] }
        },
        "required": ["Sample Tag"],
        "additionalProperties": false
    });
    let mut validator = ExcelValidatorBuilder::new(test_workbook(&rows), "Sheet1", schema)
        .build()
        .unwrap();
    validator.validate_excel().unwrap();
    let csv = validator
        .to_csv(&create_simple_mapping(vec!["Sample Tag", "Remark 1"]))
        .unwrap();
    (csv, remark)
}

fn is_utf8_continuation(byte: u8) -> bool {
    byte & 0b1100_0000 == 0b1000_0000
}

#[test]
fn no_character_is_cut_by_dkans_import_blocks_and_the_values_are_unchanged() {
    // "Sample Tag,Remark 1\n" is 20 bytes and "ST01," 5, so "µ" (2 bytes) starts on the last
    // byte of the first block: written plainly, the boundary cuts it.
    let header_and_tag = "Sample Tag,Remark 1\nST01,".len();
    let padding = DKAN_IMPORT_BLOCK_BYTES - 1 - header_and_tag;

    let (csv, remark) = csv_with_micro_after(padding);

    let at_boundary = csv.get(DKAN_IMPORT_BLOCK_BYTES).copied().unwrap();
    assert!(
        !is_utf8_continuation(at_boundary),
        "a block boundary cuts a character"
    );
    let mut reader = csv::Reader::from_reader(csv.as_slice());
    let records: Vec<Vec<String>> = reader
        .records()
        .map(|r| r.unwrap().iter().map(String::from).collect())
        .collect();
    let expected = vec![vec!["ST01".to_string(), remark]];
    assert_eq!(records, expected);
}

#[test]
fn a_record_no_boundary_cuts_is_written_plainly() {
    let (csv, remark) = csv_with_micro_after(10);

    let expected = format!("Sample Tag,Remark 1\nST01,{remark}\n");
    assert_eq!(String::from_utf8(csv).unwrap(), expected);
}
