use serde_json::Value;

pub fn check(value: &Value, schema: &Value, defs: &Value) -> Result<(), String> {
    walk(value, schema, defs, "$")
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_i64() || n.is_u64() => "integer",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn allows(name: &str, value: &Value) -> bool {
    let found = kind(value);
    found == name || (name == "number" && found == "integer")
}

fn walk(value: &Value, schema: &Value, defs: &Value, at: &str) -> Result<(), String> {
    if let Some(name) = schema["$ref"].as_str() {
        let key = name.trim_start_matches("#/$defs/");
        return walk(value, &defs[key], defs, at);
    }
    if let Some(any) = schema["anyOf"].as_array() {
        return if any.iter().any(|one| walk(value, one, defs, at).is_ok()) { Ok(()) } else { Err(format!("{at}: {value} matches none of its forms")) };
    }
    match &schema["type"] {
        Value::String(name) if !allows(name, value) => return Err(format!("{at}: expected {name}, found {}", kind(value))),
        Value::Array(names) if !names.iter().filter_map(Value::as_str).any(|name| allows(name, value)) => return Err(format!("{at}: expected one of {names:?}, found {}", kind(value))),
        _ => {}
    }
    if let Some(choices) = schema["enum"].as_array()
        && !choices.contains(value)
    {
        return Err(format!("{at}: {value} is not one of {choices:?}"));
    }
    if let (Some(object), Some(properties)) = (value.as_object(), schema["properties"].as_object()) {
        for required in schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            if !object.contains_key(required) {
                return Err(format!("{at}: missing {required}"));
            }
        }
        for (key, field) in object {
            let Some(property) = properties.get(key) else { return Err(format!("{at}: {key} is in no schema")) };
            walk(field, property, defs, &format!("{at}.{key}"))?;
        }
    }
    if let (Some(items), Some(schema)) = (value.as_array(), schema.get("items")) {
        for (index, item) in items.iter().enumerate() {
            walk(item, schema, defs, &format!("{at}[{index}]"))?;
        }
    }
    Ok(())
}
