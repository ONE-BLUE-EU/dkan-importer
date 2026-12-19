use crate::dkan::HttpsUrl;
use excel_core::anyhow;
use excel_core::serde_json;
use excel_core::serde_json::{Value, json};
use excel_core::utils::normalize_string;
use std::collections::HashMap;

pub struct DataDictionary {
    pub id: String,
    pub name: String,
    pub fields: Value,
}

/// The URL of the data dictionary `id` of the DKAN instance at `base_url`: its item in the
/// metastore, which a distribution's `describedBy` points to
pub fn dictionary_url(base_url: &HttpsUrl, id: &str) -> String {
    base_url
        .endpoint(&[
            "api",
            "1",
            "metastore",
            "schemas",
            "data-dictionary",
            "items",
            id,
        ])
        .to_string()
}

impl DataDictionary {
    /// The data dictionary `id`, from `items`, the body of DKAN's list of its data dictionaries
    pub fn from_items(id: &str, items: &str) -> Result<Self, anyhow::Error> {
        // Parse the response as an array of schema objects
        let schemas: Vec<Value> = serde_json::from_str(items).map_err(|e| {
            anyhow::anyhow!("The list of data dictionaries is not a JSON array: {e}")
        })?;

        let matching_schema = schemas
            .into_iter()
            .find(|schema| {
                schema
                    .get("identifier")
                    .and_then(|identifier| identifier.as_str())
                    == Some(id)
            })
            .ok_or_else(|| anyhow::anyhow!("Data dictionary with identifier '{id}' not found"))?;
        Self::from_schema(id, &matching_schema)
    }

    /// The data dictionary in `item`, one item of DKAN's data dictionaries, as
    /// `<site>/api/1/metastore/schemas/data-dictionary/items/<id>` serves it
    pub fn from_item(item: &str) -> Result<Self, anyhow::Error> {
        let schema: Value = serde_json::from_str(item)
            .ok()
            .filter(Value::is_object)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "The data dictionary is not one item of DKAN's data dictionaries (a JSON object with \"identifier\" and \"data\")"
                )
            })?;
        let id = schema
            .get("identifier")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow::anyhow!("The data dictionary has no identifier"))?;
        Self::from_schema(id, &schema)
    }

    /// The data dictionary `id` from `schema`, its item, with the field names and titles
    /// normalized and refused if any repeat
    fn from_schema(id: &str, schema: &Value) -> Result<Self, anyhow::Error> {
        // Extract the data portion and convert to JSON Schema format
        let data = schema
            .get("data")
            .ok_or_else(|| anyhow::anyhow!("Data dictionary data not found"))?;

        let normalized_fields = Self::normalize_field_data(data.clone())?;

        // Check for duplicate field names and titles after normalization
        Self::check_duplicates(&normalized_fields)?;

        Ok(DataDictionary {
            id: id.to_string(),
            name: data
                .get("title")
                .and_then(|name| name.as_str())
                .ok_or_else(|| anyhow::anyhow!("Data dictionary '{id}' has no title"))?
                .to_string(),
            fields: normalized_fields,
        })
    }

    /// Normalize field names and titles in the data dictionary structure
    /// This is done once during initialization to avoid repeated normalization
    fn normalize_field_data(mut data: Value) -> Result<Value, anyhow::Error> {
        if let Some(fields) = data.get_mut("fields").and_then(|f| f.as_array_mut()) {
            for field in fields {
                // Normalize field name if present
                if let Some(name) = field.get("name").and_then(|n| n.as_str()) {
                    let normalized_name = normalize_string(name);
                    field["name"] = Value::String(normalized_name);
                }

                // Normalize field title if present
                if let Some(title) = field.get("title").and_then(|t| t.as_str()) {
                    let normalized_title = normalize_string(title);
                    field["title"] = Value::String(normalized_title);
                }
            }
        }
        Ok(data)
    }

    pub fn to_json_schema(&self) -> Result<Value, anyhow::Error> {
        // Use optimized version since self.fields is already normalized
        Self::convert_data_dictionary_to_json_schema(&self.fields)
    }

    /// Convert normalized data dictionary to JSON Schema (optimized version)
    /// This assumes field names and titles are already normalized
    pub fn convert_data_dictionary_to_json_schema(
        dkan_fields: &Value,
    ) -> Result<Value, anyhow::Error> {
        let title = dkan_fields
            .get("title")
            .and_then(|t| t.as_str())
            .unwrap_or("Untitled Schema");

        let fields = dkan_fields
            .get("fields")
            .and_then(|f| f.as_array())
            .ok_or_else(|| anyhow::anyhow!("Fields array not found in schema"))?;

        let mut properties = serde_json::Map::new();
        let mut required_fields = Vec::new();

        for field in fields {
            let field_name = field
                .get("name")
                .and_then(|n| n.as_str())
                .ok_or_else(|| anyhow::anyhow!("Field name not found"))?;
            let field_title = field.get("title").and_then(|t| t.as_str());

            // Fields are already normalized - no need to normalize again
            let normalized_field_name = field_name;
            let normalized_field_title = field_title;

            let field_type = field
                .get("type")
                .and_then(|t| t.as_str())
                .ok_or_else(|| anyhow::anyhow!("Field type not found"))?;

            // Use the normalized title as the schema property name, fallback to normalized name
            let schema_property_name = if let Some(title) = normalized_field_title {
                title
            } else {
                normalized_field_name
            };

            // Build JSON Schema property
            let mut property = serde_json::Map::new();

            // Map DKAN types to JSON Schema types
            let json_schema_type = match field_type {
                "integer" => "integer",
                "number" | "float" => "number",
                "boolean" => "boolean",
                "array" => "array",
                "object" => "object",
                "datetime" => "string", // treat datetime as string in JSON Schema
                _ => "string",
            };

            // Check if field will be required (check constraints and asterisk in name/title)
            let name_indicates_required = normalized_field_name.trim_end().ends_with('*');
            let title_indicates_required = if let Some(title) = normalized_field_title {
                title.trim_end().ends_with('*')
            } else {
                false
            };
            let asterisk_indicates_required = name_indicates_required || title_indicates_required;

            // Check constraints for required field indication
            let mut will_be_required = asterisk_indicates_required; // Start with asterisk indication
            if let Some(constraints) = field.get("constraints")
                && let Some(required) = constraints.get("required")
            {
                // Explicit constraints combine with asterisk indication
                will_be_required = will_be_required || required.as_bool().unwrap_or(false);
            }

            // For non-mandatory fields, allow null values by using union types
            if !will_be_required && !matches!(json_schema_type, "array" | "object") {
                // Allow null for number, integer, boolean, string fields when not mandatory
                property.insert("type".to_string(), json!([json_schema_type, "null"]));
            } else {
                property.insert("type".to_string(), json!(json_schema_type));
            }

            if let Some(title) = normalized_field_title {
                property.insert("title".to_string(), json!(title));
            }

            if let Some(description) = field.get("description").and_then(|d| d.as_str()) {
                property.insert("description".to_string(), json!(description));
            }

            // Special handling for datetime
            if field_type == "datetime" {
                if let Some(format) = field.get("format").and_then(|f| f.as_str()) {
                    if format != "default" && !format.is_empty() {
                        property.insert("format".to_string(), json!(format));
                        property.insert("dkan_format".to_string(), json!(format));
                    } else {
                        property.insert("format".to_string(), json!("date-time"));
                    }
                } else {
                    property.insert("format".to_string(), json!("date-time"));
                }
            } else if let Some(format) = field.get("format").and_then(|f| f.as_str())
                && format != "default"
                && !format.is_empty()
            {
                property.insert("format".to_string(), json!(format));
            }

            // Add field to required list if it's marked as required (either by constraints or asterisk in title)
            if will_be_required {
                required_fields.push(schema_property_name.to_string());
            }

            // Add any additional constraints based on field properties
            if let Some(constraints) = field.get("constraints") {
                // Note: required constraint is already handled above

                if let Some(min_length) = constraints.get("minLength")
                    && let Some(min_len) = min_length.as_u64()
                {
                    property.insert("minLength".to_string(), json!(min_len));
                }

                if let Some(max_length) = constraints.get("maxLength")
                    && let Some(max_len) = max_length.as_u64()
                {
                    property.insert("maxLength".to_string(), json!(max_len));
                }

                if let Some(minimum) = constraints.get("minimum")
                    && let Some(min) = minimum.as_f64()
                {
                    property.insert("minimum".to_string(), json!(min));
                }

                if let Some(maximum) = constraints.get("maximum")
                    && let Some(max) = maximum.as_f64()
                {
                    property.insert("maximum".to_string(), json!(max));
                }

                if let Some(pattern) = constraints.get("pattern")
                    && let Some(pat) = pattern.as_str()
                {
                    property.insert("pattern".to_string(), json!(pat));
                }

                if let Some(enum_values) = constraints.get("enum") {
                    // A blank cell is null, which an optional field accepts like its null type
                    let mut enum_values = enum_values.clone();
                    if !will_be_required
                        && let Some(values) = enum_values.as_array_mut()
                        && !values.contains(&Value::Null)
                    {
                        values.push(Value::Null);
                    }
                    property.insert("enum".to_string(), enum_values);
                }
            }

            // Add default decimal constraints for numeric fields to prevent SQL syntax errors
            match json_schema_type {
                "number" => {
                    // Add default decimal precision and scale if not already specified
                    if !property.contains_key("decimalPlaces")
                        && !property.contains_key("precision")
                    {
                        // Set reasonable default precision for scientific data
                        property.insert("decimalPlaces".to_string(), json!(12)); // 12 decimal places for scientific precision
                        property.insert("precision".to_string(), json!(20)); // 20 total digits
                    }

                    // Ensure minimum/maximum are reasonable if not set
                    if !property.contains_key("minimum") {
                        property.insert("minimum".to_string(), json!(-999999999.0));
                        // Reasonable min
                    }
                    if !property.contains_key("maximum") {
                        property.insert("maximum".to_string(), json!(999999999.0));
                        // Reasonable max
                    }
                }
                "integer" => {
                    // Ensure integer fields have reasonable bounds if not set
                    if !property.contains_key("minimum") {
                        property.insert("minimum".to_string(), json!(-2147483648));
                        // 32-bit int min
                    }
                    if !property.contains_key("maximum") {
                        property.insert("maximum".to_string(), json!(2147483647));
                        // 32-bit int max
                    }
                }
                _ => {} // No special handling for other types
            }

            properties.insert(schema_property_name.to_string(), Value::Object(property));
        }

        // Build the complete JSON Schema
        let mut json_schema = serde_json::Map::new();
        json_schema.insert(
            "$schema".to_string(),
            json!("http://json-schema.org/draft-07/schema#"),
        );
        json_schema.insert("type".to_string(), json!("object"));
        json_schema.insert("title".to_string(), json!(title));
        json_schema.insert("properties".to_string(), Value::Object(properties));

        if !required_fields.is_empty() {
            json_schema.insert("required".to_string(), json!(required_fields));
        }

        // Add additionalProperties: false for strict validation
        json_schema.insert("additionalProperties".to_string(), json!(false));

        return Ok(Value::Object(json_schema));
    }

    /// Create a mapping from normalized field titles to normalized field names
    /// This is a static method that can be easily unit tested
    pub fn create_title_to_name_mapping(
        dkan_fields: &Value,
    ) -> Result<HashMap<String, String>, anyhow::Error> {
        let fields = dkan_fields
            .get("fields")
            .and_then(|f| f.as_array())
            .ok_or_else(|| anyhow::anyhow!("Fields array not found in schema"))?;

        let mut title_to_name_map = HashMap::new();

        for field in fields {
            let field_name = field
                .get("name")
                .and_then(|n| n.as_str())
                .ok_or_else(|| anyhow::anyhow!("Field name not found"))?;
            let field_title = field.get("title").and_then(|t| t.as_str());

            // Normalize name and title fields to handle control characters and whitespace
            let normalized_field_name = normalize_string(field_name);
            let normalized_field_title = field_title.map(normalize_string);

            // Map normalized title to normalized name
            // If title exists, use it as the key; otherwise use name as both key and value
            if let Some(ref title) = normalized_field_title {
                title_to_name_map.insert(title.clone(), normalized_field_name.clone());
            } else {
                title_to_name_map.insert(normalized_field_name.clone(), normalized_field_name);
            }
        }

        Ok(title_to_name_map)
    }

    /// Helper function to normalize field data for testing purposes
    /// This is used by tests that work with raw DKAN data
    pub fn normalize_field_data_for_tests(data: Value) -> Result<Value, anyhow::Error> {
        Self::normalize_field_data(data)
    }

    /// Check for duplicate field names and titles in a data dictionary
    ///
    /// # Arguments
    /// * `data_dictionary` - The data dictionary JSON containing a "fields" array
    ///
    /// # Returns
    /// * `Ok(())` if no duplicates are found
    /// * `Err(anyhow::Error)` with descriptive message if duplicates are found
    pub fn check_duplicates(data_dictionary: &Value) -> Result<(), anyhow::Error> {
        let fields = data_dictionary
            .get("fields")
            .and_then(|f| f.as_array())
            .ok_or_else(|| {
                anyhow::anyhow!("Data dictionary does not contain a valid 'fields' array")
            })?;

        let mut name_positions: HashMap<String, Vec<usize>> = HashMap::new();
        let mut title_positions: HashMap<String, Vec<usize>> = HashMap::new();

        // Collect all names and titles with their positions
        for (index, field) in fields.iter().enumerate() {
            // Check field names
            if let Some(name) = field.get("name").and_then(|n| n.as_str()) {
                let normalized_name = normalize_string(name);
                name_positions
                    .entry(normalized_name)
                    .or_default()
                    .push(index);
            }

            // Check field titles
            if let Some(title) = field.get("title").and_then(|t| t.as_str()) {
                let normalized_title = normalize_string(title);
                title_positions
                    .entry(normalized_title)
                    .or_default()
                    .push(index);
            }
        }

        let mut error_messages = Vec::new();

        // Check for duplicate names
        for (name, positions) in &name_positions {
            if positions.len() > 1 {
                let positions_str = positions
                    .iter()
                    .map(|p| (p + 1).to_string()) // Convert to 1-based indexing
                    .collect::<Vec<_>>()
                    .join(", ");
                error_messages.push(format!(
                    "Field name '{}' appears at positions: {}",
                    name, positions_str
                ));
            }
        }

        // Check for duplicate titles
        for (title, positions) in &title_positions {
            if positions.len() > 1 {
                let positions_str = positions
                    .iter()
                    .map(|p| (p + 1).to_string()) // Convert to 1-based indexing
                    .collect::<Vec<_>>()
                    .join(", ");
                error_messages.push(format!(
                    "Field title '{}' appears at positions: {}",
                    title, positions_str
                ));
            }
        }

        if error_messages.is_empty() {
            Ok(())
        } else {
            let full_message = format!(
                "Data dictionary contains duplicate fields:\n{}\nPlease ensure all field names and titles are unique.",
                error_messages
                    .into_iter()
                    .map(|msg| format!("  • {}", msg))
                    .collect::<Vec<_>>()
                    .join("\n")
            );

            Err(anyhow::anyhow!(full_message))
        }
    }
}
