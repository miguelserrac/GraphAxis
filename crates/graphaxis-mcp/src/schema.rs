//! Validación de argumentos contra el subconjunto de JSON Schema que usan las herramientas.

use serde_json::Value;

fn is_type(v: &Value, t: &str) -> bool {
    match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "number" => v.is_number(),
        "integer" => v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|x| x.fract() == 0.0),
        "null" => v.is_null(),
        _ => true,
    }
}

/// Comprueba tipo, enumeración, rango, longitud y propiedades de `v`.
pub fn validate(schema: &Value, v: &Value, at: &str) -> Result<(), String> {
    let here = if at.is_empty() { "arguments" } else { at };
    let types: Vec<&str> = match &schema["type"] {
        Value::Array(t) => t.iter().filter_map(Value::as_str).collect(),
        t => t.as_str().into_iter().collect(),
    };
    if !types.is_empty() && !types.iter().any(|t| is_type(v, t)) {
        return Err(format!("{here}: expected {}", types.join(" or ")));
    }
    if let Some(e) = schema["enum"].as_array() {
        if !e.contains(v) {
            let list: Vec<String> = e.iter().map(Value::to_string).collect();
            return Err(format!("{here}: must be one of {}", list.join(", ")));
        }
    }
    if let Some(x) = v.as_f64() {
        if schema["minimum"].as_f64().is_some_and(|m| x < m)
            || schema["maximum"].as_f64().is_some_and(|m| x > m)
        {
            return Err(format!(
                "{here}: out of range [{}, {}]",
                schema["minimum"], schema["maximum"]
            ));
        }
    }
    if let Some(a) = v.as_array() {
        let n = a.len() as u64;
        if schema["minItems"].as_u64().is_some_and(|m| n < m)
            || schema["maxItems"].as_u64().is_some_and(|m| n > m)
        {
            return Err(format!("{here}: unsupported number of items ({n})"));
        }
        for (i, x) in a.iter().enumerate() {
            validate(&schema["items"], x, &format!("{here}[{i}]"))?;
        }
    }
    if let Some(o) = v.as_object() {
        let n = o.len() as u64;
        if schema["maxProperties"].as_u64().is_some_and(|m| n > m) {
            return Err(format!("{here}: too many properties ({n})"));
        }
        let props = schema["properties"].as_object();
        for r in schema["required"].as_array().into_iter().flatten() {
            let k = r.as_str().unwrap_or_default();
            if !o.contains_key(k) {
                return Err(format!("{here}: missing \"{k}\""));
            }
        }
        for (k, x) in o {
            let path = if at.is_empty() {
                k.clone()
            } else {
                format!("{at}.{k}")
            };
            match props.and_then(|p| p.get(k)) {
                Some(s) => validate(s, x, &path)?,
                None if schema["additionalProperties"] == false => {
                    return Err(format!("unknown property: \"{path}\""));
                }
                None if schema["additionalProperties"].is_object() => {
                    validate(&schema["additionalProperties"], x, &path)?;
                }
                None => {}
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn rejects_bad_arguments() {
        let s = json!({
            "type": "object", "additionalProperties": false, "required": ["a"],
            "properties": {
                "a": { "type": "integer", "minimum": 1, "maximum": 5 },
                "b": { "type": "array", "maxItems": 2, "items": { "type": "string", "enum": ["x"] } },
                "c": { "type": "object", "maxProperties": 2, "additionalProperties": { "type": ["number", "null"] } }
            }
        });
        assert!(validate(&s, &json!({ "a": 3, "b": ["x"] }), "").is_ok());
        assert!(validate(&s, &json!({ "a": 1, "c": { "x": 1.5, "y": null } }), "").is_ok());
        for bad in [
            json!({ "a": 1, "c": { "x": "1" } }),
            json!({ "a": 1, "c": { "x": 1, "y": 1, "z": 1 } }),
            json!({ "a": 1, "d": 0 }),
            json!({}),
            json!({ "a": 9 }),
            json!({ "a": 1.5 }),
            json!({ "a": 1, "c": 0 }),
            json!({ "a": 1, "b": ["y"] }),
            json!({ "a": 1, "b": ["x", "x", "x"] }),
            json!([]),
        ] {
            assert!(validate(&s, &bad, "").is_err(), "{bad}");
        }
    }
}
