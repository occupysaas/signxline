//! The subset of JSON Schema used by v1. Node unions dispatch on their type
//! so a bad child doesn't turn into a generic error on its parent.
use crate::{Code, Problems, problem::child};
use serde_json::Value;

const SCHEMA: &str = include_str!("../../../docs/template-format/v1.schema.json");
/// Check structure only. Use [`crate::parse`] for untrusted files and cross-references.
pub fn schema_check(v: &Value) -> Result<(), Problems> {
    validate(v, &mut crate::problem::Diagnostics::default())
}

pub(crate) fn validate(
    v: &Value,
    errors: &mut crate::problem::Diagnostics,
) -> Result<(), Problems> {
    let root: Value = serde_json::from_str(SCHEMA).expect("bundled v1 schema");

    check(&root, &root, v, "", errors);
    errors.take_result()
}

fn resolve<'a>(root: &'a Value, s: &'a Value) -> &'a Value {
    s["$ref"]
        .as_str()
        .and_then(|r| root.pointer(&r[1..]))
        .unwrap_or(s)
}

fn check(root: &Value, s: &Value, v: &Value, p: &str, e: &mut crate::problem::Diagnostics) {
    let s = resolve(root, s);
    if let Some(options) = s["anyOf"].as_array() {
        if options[1]["type"] == "null" {
            if !v.is_null() {
                check(root, &options[0], v, p, e)
            }
        } else if let Some(branch) = options
            .iter()
            .find(|o| resolve(root, o)["properties"]["type"]["const"] == v["type"])
        {
            check(root, branch, v, p, e)
        } else {
            e.add(
                &child(p, "type"),
                Code::Unknown,
                "This type is not allowed here.",
            )
        }
        return;
    }
    if let Some(expected) = s.get("const") {
        if v != expected && !(expected.is_number() && v.as_f64() == expected.as_f64()) {
            e.add(p, Code::Invalid, "This value does not match the format.")
        }
        return;
    }
    if let Some(options) = s["enum"].as_array() {
        if !options.contains(v) {
            e.add(p, Code::Invalid, "Choose one of the allowed values.")
        }
        return;
    }
    let valid = match s["type"].as_str() {
        Some("object") if v.is_object() => {
            for k in s["required"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                if v.get(k).is_none() {
                    e.add(&child(p, k), Code::Invalid, "This field is required.")
                }
            }
            // Spot kinds narrow the shared attributes, including which
            // optional fields may only be absent or null.
            if let Some(rules) = s["allOf"].as_array() {
                for rule in rules {
                    if !rule["if"]["properties"]["kind"]["enum"]
                        .as_array()
                        .is_some_and(|kinds| kinds.contains(&v["kind"]))
                    {
                        continue;
                    }
                    let then = &rule["then"];
                    if let Some(fields) = then["properties"].as_object() {
                        for (key, condition) in fields {
                            let required = then["required"]
                                .as_array()
                                .is_some_and(|keys| keys.iter().any(|k| k == key));
                            if (required || v.get(key).is_some())
                                && (v[key].is_null() != (condition["type"] == "null"))
                            {
                                e.add(
                                    &child(p, key),
                                    Code::Invalid,
                                    "Check this attribute for the chosen spot kind.",
                                );
                            }
                        }
                    }
                }
            }
            if let Some(obj) = v.as_object() {
                for (k, x) in obj {
                    let path = child(p, k);
                    if let Some(field) = s["properties"].get(k) {
                        check(root, field, x, &path, e)
                    } else {
                        e.add(&path, Code::Unknown, "This field is not allowed here.")
                    }
                }
            }
            true
        }
        Some("array") => v.as_array().is_some_and(|a| {
            if !within(a.len(), s, "minItems", "maxItems") {
                return false;
            }
            for (i, x) in a.iter().enumerate() {
                check(
                    root,
                    s["prefixItems"].get(i).unwrap_or(&s["items"]),
                    x,
                    &format!("{p}/{i}"),
                    e,
                );
                if s["uniqueItems"] == true && a[..i].contains(x) {
                    e.add(
                        &format!("{p}/{i}"),
                        Code::Invalid,
                        "This entry must be unique.",
                    )
                }
            }
            true
        }),
        Some("string") => v.as_str().is_some_and(|x| {
            if s.get("pattern").is_some() {
                return id(x);
            }
            within(x.chars().count(), s, "minLength", "maxLength")
        }),
        Some("boolean") => v.is_boolean(),
        Some(t @ ("integer" | "number")) => v.as_f64().is_some_and(|x| {
            (t == "number" || x.fract() == 0.)
                && s["minimum"].as_f64().is_some_and(|n| x >= n)
                && s["maximum"].as_f64().is_some_and(|n| x <= n)
        }),
        _ => false,
    };
    if !valid {
        e.add(
            p,
            Code::Invalid,
            "Check the type, length or range of this value.",
        )
    }
}

fn within(n: usize, s: &Value, min: &str, max: &str) -> bool {
    s[min].as_u64().is_some_and(|a| a <= n as u64) && s[max].as_u64().is_some_and(|b| b >= n as u64)
}

fn id(x: &str) -> bool {
    x.len() <= 64
        && x.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && x.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
