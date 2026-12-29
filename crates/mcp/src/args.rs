//! The arguments of a call, read with the types the tool declares
//! (D-283). A tool looks for a number and finds none when it is given a
//! list: it would go on as if nothing had been asked. So the one place
//! every call goes through checks them, before the tool runs.
//!
//! Only types: a value out of range, a name not in an `enum` or a missing
//! argument is for the tool or the server to refuse. A `null` is an
//! argument not given, and one the tool does not declare is left alone.
//! No arguments at all may come as `null`, `""` or `[]`, which is how PHP
//! writes an empty map.

use serde_json::{Map, Number, Value};

/// `args` with every declared argument in its declared type, or why one
/// is not. A value that says the same thing in another type is read as
/// the declared one: `"0.5"` for a number, `"true"` for a boolean, `10.0`
/// for an integer, `42` for a string.
pub(crate) fn read(schema: &Value, args: Value) -> Result<Value, String> {
    match args {
        Value::Null => Ok(Value::Object(Map::new())),
        Value::Array(a) if a.is_empty() => Ok(Value::Object(Map::new())),
        Value::String(s) if s.trim().is_empty() => Ok(Value::Object(Map::new())),
        Value::Object(_) => typed(schema, args, ""),
        other => Err(format!(
            "`arguments` must be an object, not {}",
            kind_of(&other)
        )),
    }
    .map_err(|e| format!("{e}. The tool did not run"))
}

fn typed(schema: &Value, value: Value, at: &str) -> Result<Value, String> {
    let declared: Vec<&str> = match schema.get("type") {
        Some(Value::String(t)) => vec![t.as_str()],
        Some(Value::Array(ts)) => ts.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    let value = if declared.is_empty() || declared.iter().any(|t| is(&value, t)) {
        value
    } else {
        declared
            .iter()
            .find_map(|t| same_as(&value, t))
            .ok_or_else(|| {
                format!(
                    "`{at}` must be {}, not {}",
                    declared.join(" or "),
                    kind_of(&value)
                )
            })?
    };
    match value {
        Value::Object(fields) => {
            let mut out = Map::new();
            for (name, v) in fields {
                let v = match schema.get("properties").and_then(|p| p.get(&name)) {
                    Some(s) if !v.is_null() => {
                        let at = if at.is_empty() {
                            name.clone()
                        } else {
                            format!("{at}.{name}")
                        };
                        typed(s, v, &at)?
                    }
                    _ => v,
                };
                out.insert(name, v);
            }
            Ok(Value::Object(out))
        }
        Value::Array(items) => match schema.get("items") {
            Some(s) => items
                .into_iter()
                .enumerate()
                .map(|(i, v)| typed(s, v, &format!("{at}[{i}]")))
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array),
            None => Ok(Value::Array(items)),
        },
        other => Ok(other),
    }
}

/// Whether `v` is of the JSON Schema type `kind`; a kind this server does
/// not use accepts everything.
fn is(v: &Value, kind: &str) -> bool {
    match kind {
        "string" => v.is_string(),
        "integer" => v.is_i64() || v.is_u64(),
        "number" => v.is_number(),
        "boolean" => v.is_boolean(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        "null" => v.is_null(),
        _ => true,
    }
}

/// `v` as a `kind`, when nothing is lost. A number with decimals is no
/// text: a release `1.10` sent as a number is already `1.1`.
fn same_as(v: &Value, kind: &str) -> Option<Value> {
    match (kind, v) {
        ("string", Value::Number(n)) if n.is_i64() || n.is_u64() => {
            Some(Value::String(n.to_string()))
        }
        ("integer", Value::Number(n)) => whole(n),
        ("integer" | "number" | "boolean", Value::String(s)) => {
            let read: Value = serde_json::from_str(s.trim()).ok()?;
            if is(&read, kind) {
                Some(read)
            } else {
                match (kind, &read) {
                    ("integer", Value::Number(n)) => whole(n),
                    _ => None,
                }
            }
        }
        _ => None,
    }
}

/// `10.0` as `10`; nothing for `10.5`.
fn whole(n: &Number) -> Option<Value> {
    let text = n.to_string();
    let digits = text.strip_suffix(".0")?;
    digits.parse::<i64>().ok().map(Value::from)
}

fn kind_of(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(n) if n.is_f64() => "a number with decimals",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn schema() -> Value {
        json!({"type": "object", "properties": {
            "on": {"type": "boolean"},
            "limit": {"type": "integer"},
            "share": {"type": "number"},
            "target": {"type": ["number", "null"]},
            "release": {"type": "string"},
            "rules": {"type": "array", "items": {"type": "string"}},
            "fields": {"type": "object", "properties": {"value": {"type": ["number", "null"]}}},
            "any": {"description": "no type"}
        }})
    }

    #[test]
    fn a_value_of_another_type_is_refused_by_its_name() {
        for (args, name) in [
            (json!({"rules": [{"property": "plan"}]}), "`rules[0]`"),
            (json!({"rules": "plan in pro"}), "`rules`"),
            (json!({"rules": [null]}), "`rules[0]`"),
            (json!({"on": "no"}), "`on`"),
            (json!({"on": 1}), "`on`"),
            (json!({"limit": 1.5}), "`limit`"),
            (json!({"limit": "1.5"}), "`limit`"),
            (json!({"share": "half"}), "`share`"),
            (json!({"share": [0.5]}), "`share`"),
            (json!({"release": 1.1}), "`release`"),
            (json!({"release": ["1.4"]}), "`release`"),
            (json!({"fields": {"value": "high"}}), "`fields.value`"),
            (json!({"fields": "value"}), "`fields`"),
            (json!([1]), "`arguments`"),
            (json!("limit"), "`arguments`"),
        ] {
            let e = read(&schema(), args.clone()).unwrap_err();
            assert!(e.starts_with(name), "{args}: {e}");
            assert!(e.contains("did not run"), "{e}");
        }
    }

    #[test]
    fn a_value_that_says_the_same_is_read_as_the_declared_type() {
        for (args, read_as) in [
            (json!({"on": "false"}), json!({"on": false})),
            (json!({"limit": "7"}), json!({"limit": 7})),
            (json!({"limit": 7.0}), json!({"limit": 7})),
            (json!({"limit": "7.0"}), json!({"limit": 7})),
            (json!({"share": " 0.05 "}), json!({"share": 0.05})),
            (json!({"target": "0.999"}), json!({"target": 0.999})),
            (json!({"release": 42}), json!({"release": "42"})),
            (json!({"rules": [7]}), json!({"rules": ["7"]})),
            (
                json!({"fields": {"value": "-3"}}),
                json!({"fields": {"value": -3}}),
            ),
        ] {
            assert_eq!(read(&schema(), args.clone()), Ok(read_as), "{args}");
        }
    }

    #[test]
    fn what_a_tool_already_reads_is_left_alone() {
        for args in [
            json!({"target": null, "limit": null, "rules": null, "fields": {"value": null}}),
            json!({"unknown": [1, {"a": null}], "any": {"b": 1}, "fields": {"more": "x"}}),
            json!({"share": 1, "limit": -2, "release": "1.10", "rules": [], "on": true}),
            json!({"release": "7", "rules": ["true"]}),
        ] {
            assert_eq!(read(&schema(), args.clone()), Ok(args));
        }
        for none in [Value::Null, json!([]), json!("")] {
            assert_eq!(read(&schema(), none), Ok(json!({})));
        }
        let bare = json!({"type": "object"});
        assert_eq!(read(&bare, json!({"a": 1})), Ok(json!({"a": 1})));
    }
}
