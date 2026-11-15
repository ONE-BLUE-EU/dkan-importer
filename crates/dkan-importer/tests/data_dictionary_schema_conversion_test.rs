//! Tests for DKAN schema conversion functionality

use dkan_importer::model::DataDictionary;
use excel_core::serde_json::json;

#[test]
fn test_datetime_with_dkan_format() {
    let dkan_schema = json!({
        "title": "Test Schema",
        "fields": [
            {
                "name": "date_field",
                "type": "datetime",
                "format": "%Y/%m/%d",
                "title": "Date Field",
                "description": "A custom date field"
            }
        ]
    });

    let normalized_schema = DataDictionary::normalize_field_data_for_tests(dkan_schema).unwrap();
    let json_schema =
        DataDictionary::convert_data_dictionary_to_json_schema(&normalized_schema).unwrap();
    // Properties are now named after titles
    let props = &json_schema["properties"]["Date Field"];
    assert_eq!(props["type"], json!(["string", "null"])); // Now datetime fields get null union when optional
    assert_eq!(props["format"], "%Y/%m/%d");
    assert_eq!(props["dkan_format"], "%Y/%m/%d");
}

#[test]
fn test_datetime_with_default_format() {
    let dkan_schema = json!({
        "title": "Test Schema",
        "fields": [
            {
                "name": "date_field",
                "type": "datetime",
                "format": "default",
                "title": "Date Field",
                "description": "A default date field"
            }
        ]
    });

    let normalized_schema = DataDictionary::normalize_field_data_for_tests(dkan_schema).unwrap();
    let json_schema =
        DataDictionary::convert_data_dictionary_to_json_schema(&normalized_schema).unwrap();
    // Properties are now named after titles
    let props = &json_schema["properties"]["Date Field"];
    assert_eq!(props["type"], json!(["string", "null"])); // Now datetime fields get null union when optional
    assert_eq!(props["format"], "date-time");
    assert!(props.get("dkan_format").is_none());
}

#[test]
fn test_dkan_schema_conversion_basic() {
    let dkan_schema = json!({
        "title": "Sample Schema",
        "fields": [
            {
                "name": "id",
                "type": "integer",
                "title": "ID",
                "description": "Unique identifier"
            },
            {
                "name": "name",
                "type": "string",
                "title": "Name",
                "description": "Full name",
                "constraints": {
                    "required": true,
                    "minLength": 1,
                    "maxLength": 100
                }
            },
            {
                "name": "score",
                "type": "number",
                "title": "Score",
                "constraints": {
                    "minimum": 0.0,
                    "maximum": 100.0
                }
            }
        ]
    });

    let normalized_schema = DataDictionary::normalize_field_data_for_tests(dkan_schema).unwrap();
    let json_schema =
        DataDictionary::convert_data_dictionary_to_json_schema(&normalized_schema).unwrap();

    // Check schema structure
    assert_eq!(json_schema["type"], "object");
    assert_eq!(json_schema["title"], "Sample Schema");
    assert_eq!(json_schema["additionalProperties"], false);

    // Check properties
    let properties = &json_schema["properties"];

    // id field is not mandatory (no required constraint), so it should allow null
    // Properties are now named after titles
    assert_eq!(properties["ID"]["type"], json!(["integer", "null"]));

    // name field is mandatory (required: true), so it should be just string
    assert_eq!(properties["Name"]["type"], "string");
    assert_eq!(properties["Name"]["minLength"], 1);
    assert_eq!(properties["Name"]["maxLength"], 100);

    // score field is not mandatory (no required constraint), so it should allow null
    assert_eq!(properties["Score"]["type"], json!(["number", "null"]));
    assert_eq!(properties["Score"]["minimum"], 0.0);
    assert_eq!(properties["Score"]["maximum"], 100.0);

    // Check required fields (properties are now named after titles)
    let required = &json_schema["required"];
    assert!(required.as_array().unwrap().contains(&json!("Name")));
}

/// A DKAN dictionary with one optional and one compulsory field, each with allowed values, as the
/// Biota parameters dictionary has for "Sex" and "Individual or Pool*".
fn allowed_values_schema() -> excel_core::serde_json::Value {
    let dkan_schema = json!({
        "title": "Allowed values",
        "fields": [
            {
                "name": "sex",
                "title": "Sex",
                "type": "string",
                "constraints": { "enum": ["M", "F", "U"] }
            },
            {
                "name": "individual_or_pool",
                "title": "Individual or Pool*",
                "type": "string",
                "constraints": { "enum": ["Individual", "Pool"] }
            }
        ]
    });
    let normalized = DataDictionary::normalize_field_data_for_tests(dkan_schema).unwrap();
    DataDictionary::convert_data_dictionary_to_json_schema(&normalized).unwrap()
}

/// Validate one data row under the headers "Sex" and "Individual or Pool*".
fn validate_allowed_values_row(
    row: Vec<excel_core::test_utils::Cell>,
) -> Result<(), excel_core::RowsRefused> {
    use excel_core::test_utils::{Cell::Text, test_workbook};
    let rows = vec![vec![Text("Sex"), Text("Individual or Pool*")], row];
    let mut validator = excel_core::ExcelValidatorBuilder::new(
        test_workbook(&rows),
        "Sheet1",
        allowed_values_schema(),
    )
    .build()
    .unwrap_or_else(|e| panic!("the row must not stop the build: {e:#}"));
    validator.validate_excel()
}

#[test]
fn an_optional_field_with_allowed_values_accepts_a_blank_cell() {
    use excel_core::test_utils::Cell::{Empty, Text};
    let result = validate_allowed_values_row(vec![Empty, Text("Pool")]);
    assert!(result.is_ok(), "{:?}", result.err());
}

#[test]
fn an_optional_field_with_allowed_values_accepts_an_allowed_value() {
    use excel_core::test_utils::Cell::Text;
    let result = validate_allowed_values_row(vec![Text("F"), Text("Pool")]);
    assert!(result.is_ok(), "{:?}", result.err());
}

#[test]
fn an_optional_field_with_allowed_values_refuses_any_other_value() {
    use excel_core::test_utils::Cell::Text;
    let refused = validate_allowed_values_row(vec![Text("Female"), Text("Pool")])
        .expect_err("a value not in the allowed list must be refused");
    let report = refused
        .invalid_rows
        .expect("the row must be reported")
        .report;
    let expected = r#"/Sex: value must be one of: "M", "F", "U" (or blank)"#;
    assert!(report.contains(expected), "{report}");
}

#[test]
fn a_compulsory_field_with_allowed_values_refuses_a_blank_cell() {
    use excel_core::test_utils::Cell::{Empty, Text};
    let refused = validate_allowed_values_row(vec![Text("F"), Empty])
        .expect_err("a blank compulsory cell must be refused");
    let report = refused
        .invalid_rows
        .expect("the row must be reported")
        .report;
    assert!(report.contains("Individual or Pool"), "{report}");
}
