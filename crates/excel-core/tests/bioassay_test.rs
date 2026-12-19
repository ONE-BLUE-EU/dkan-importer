//! Reading the headers and cells of a bioassay results sheet

use excel_core::bioassay::{BioassayResult, TagGroup};

fn tags(header: &str) -> Vec<String> {
    TagGroup::parse(header)
        .unwrap_or_else(|e| panic!("{header}: {e}"))
        .tags()
        .to_vec()
}

#[test]
fn a_header_with_one_tag_names_that_tag() {
    let expected = vec!["OBA-ST01-S-ECOTOX-A".to_string()];
    assert_eq!(tags(" OBA-ST01-S-ECOTOX-A "), expected);
}

#[test]
fn a_grouped_header_names_one_tag_per_letter_with_the_first_tags_prefix() {
    let expected: Vec<String> = ["A", "B", "C", "D"]
        .iter()
        .map(|letter| format!("OBA-ST02-S-ECOTOX-{letter}"))
        .collect();
    assert_eq!(tags("OBA-ST02-S-ECOTOX-A, B, C, D"), expected);
    // Spaces around the commas are not part of the tags
    assert_eq!(tags("OBA-ST02-S-ECOTOX-A,B ,  C,D"), expected);
}

#[test]
fn a_header_that_cannot_name_tags_is_refused_saying_why() {
    let cases = [
        ("", "does not start with a Sample Tag"),
        (", B", "does not start with a Sample Tag"),
        ("OBA, B", "has no \"-\" before the part the others replace"),
        ("OBA-ST02-, B", "ending with \"-\""),
        ("OBA-ST02-A, ", "lists \"\""),
        ("OBA-ST02-A, B-C", "lists \"B-C\""),
        ("OBA-ST02-A, B C", "lists \"B C\""),
        ("OBA-ST02-A, B, A", "names the tag \"OBA-ST02-A\" twice"),
    ];
    for (header, reason) in cases {
        let error = TagGroup::parse(header).expect_err(header);
        assert!(error.contains(reason), "{header}: {error}");
    }
}

#[test]
fn a_number_is_a_result_as_written() {
    for (cell, expected) in [("12.5", "12.5"), (" 0.003 ", "0.003"), ("1e-3", "1e-3")] {
        let expected = BioassayResult::Value(expected.to_string());
        assert_eq!(BioassayResult::parse(cell), Ok(expected), "{cell}");
    }
}

#[test]
fn a_number_after_a_qualifier_is_a_result_without_spaces() {
    let cases = [
        ("≥242.4", "≥242.4"),
        ("≤ 1.5", "≤1.5"),
        (">10", ">10"),
        ("< 0.1", "<0.1"),
    ];
    for (cell, expected) in cases {
        let expected = BioassayResult::Value(expected.to_string());
        assert_eq!(BioassayResult::parse(cell), Ok(expected), "{cell}");
    }
}

#[test]
fn na_and_a_dash_are_no_result() {
    for cell in ["NA", "na", " - ", "-"] {
        assert_eq!(
            BioassayResult::parse(cell),
            Ok(BioassayResult::NoResult),
            "{cell}"
        );
    }
}

#[test]
fn any_other_text_is_refused_saying_what_is_allowed() {
    for cell in ["", "n.d.", "≥", "≥≥5", "12 mg/L", "inf", "NaN", "--"] {
        let error = BioassayResult::parse(cell).expect_err(cell);
        let expected = format!(
            "\"{}\" is not a result: write a number, a number after one of ≥ ≤ > <, or NA or - for no result",
            cell.trim()
        );
        assert_eq!(error, expected);
    }
}
