//! Writes the names of the request bodies as a Rust table (D-0180): one
//! `ContractType` per definition that a request body can hold, with its
//! field names and what each field holds. signxline-api matches the names of
//! a request against it, in any case.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::extract::{DEFINITION_PREFIX, LICENCE_NOTICE};

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum NamesError {
    #[error("definition {0} is referenced but not in the contract")]
    DanglingRef(String),
    #[error("definitions {0} and {1} would get the same variant")]
    SameVariant(String, String),
    #[error("{definition} has the fields {first} and {second}, which differ in case only")]
    SameName {
        definition: String,
        first: String,
        second: String,
    },
    #[error("{0} is not made of ASCII letters, digits and `_`")]
    BadName(String),
    #[error("{definition}.{field}: this kind of schema is not supported")]
    Unsupported { definition: String, field: String },
}

/// What the generated file starts with, before the licence notice.
const HEADER: &str = "\
//! The field names of every request body of `api/esignature.yaml`. Generated
//! by `make api` (`signxline-apitool`), never edited by hand.
//!
//! The names come from a file under this licence:
//!
";

/// What follows the notice, up to the variants.
const TYPES: &str = "
/// What a field holds, as far as names go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// A plain value, a list of them, or a map whose keys the caller chooses.
    Value,
    /// An object of this type.
    Object(ContractType),
    /// A list of objects of this type.
    List(ContractType),
}

/// A definition of the contract that a request body is or holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContractType {
";

/// The `ContractType` variant of a definition: `folderItem_v2` is
/// `FolderItemV2`.
pub fn variant(definition: &str) -> String {
    let mut out = String::new();
    for word in definition.split('_') {
        let mut chars = word.chars();
        out.extend(chars.next().map(|c| c.to_ascii_uppercase()));
        out.extend(chars);
    }
    out
}

/// The definition of each operation's JSON body: (operationId, definition),
/// sorted. A binary body has none.
pub fn request_bodies(contract: &Value) -> Vec<(String, String)> {
    let paths = contract.get("paths").and_then(Value::as_object);
    let operations = paths
        .into_iter()
        .flat_map(Map::values)
        .filter_map(Value::as_object)
        .flat_map(Map::values);
    let mut out = Vec::new();
    for operation in operations {
        let Some(id) = operation.get("operationId").and_then(Value::as_str) else {
            continue;
        };
        let parameters = operation.get("parameters").and_then(Value::as_array);
        for parameter in parameters.into_iter().flatten() {
            if parameter.get("in").and_then(Value::as_str) == Some("body")
                && let Some(definition) = parameter.get("schema").and_then(reference)
            {
                out.push((id.to_owned(), definition.to_owned()));
            }
        }
    }
    out.sort();
    out
}

/// The Rust source of the table. The same contract always gives the same
/// bytes. Refuses a schema the table can't express, so that no name is left
/// out unnoticed.
pub fn request_names(contract: &Value) -> Result<String, NamesError> {
    let mut queue: Vec<String> = request_bodies(contract)
        .into_iter()
        .map(|(_, definition)| definition)
        .collect();
    let mut types = BTreeMap::new();
    let mut seen = BTreeSet::new();
    while let Some(definition) = queue.pop() {
        if !seen.insert(definition.clone()) {
            continue;
        }
        let fields = fields(contract, &definition, &mut queue)?;
        let variant = variant(check_name(&definition)?);
        if let Some((other, _)) = types.insert(variant, (definition.clone(), fields)) {
            return Err(NamesError::SameVariant(other, definition));
        }
    }

    let mut out = HEADER.to_owned();
    for line in LICENCE_NOTICE.lines() {
        out.push_str("//!");
        out.push_str(line.strip_prefix('#').unwrap_or(line));
        out.push('\n');
    }
    out.push_str(TYPES);
    for variant in types.keys() {
        out.push_str(&format!("    {variant},\n"));
    }
    out.push_str(
        "}

impl ContractType {
    /// Every field and what it holds, sorted by the name in lower case. No two
    /// names differ in case only.
    pub fn fields(self) -> &'static [(&'static str, Shape)] {
        use ContractType as T;
        use Shape::{List, Object, Value};
        match self {
",
    );
    for (variant, (_, fields)) in &types {
        out.push_str(&format!("            T::{variant} => &[\n"));
        for (name, shape) in fields.values() {
            out.push_str(&format!("                (\"{name}\", {shape}),\n"));
        }
        out.push_str("            ],\n");
    }
    out.push_str("        }\n    }\n}\n");
    Ok(out)
}

/// The fields of a definition by their name in lower case: the name, and its
/// `Shape` as source text. The definitions they hold go to `queue`.
fn fields(
    contract: &Value,
    definition: &str,
    queue: &mut Vec<String>,
) -> Result<BTreeMap<String, (String, String)>, NamesError> {
    let schema = contract
        .get("definitions")
        .and_then(|all| all.get(definition))
        .ok_or_else(|| NamesError::DanglingRef(definition.to_owned()))?;
    let unsupported = |field: &str| NamesError::Unsupported {
        definition: definition.to_owned(),
        field: field.to_owned(),
    };
    // A definition that is no object with fields has no names to list.
    let properties = schema
        .get("properties")
        .and_then(Value::as_object)
        .filter(|_| schema.get("additionalProperties").is_none())
        .ok_or_else(|| unsupported("(itself)"))?;
    let mut out: BTreeMap<String, (String, String)> = BTreeMap::new();
    for (name, schema) in properties {
        check_name(name)?;
        let shape = shape(schema, queue).ok_or_else(|| unsupported(name))?;
        let entry = (name.clone(), shape);
        if let Some((other, _)) = out.insert(name.to_ascii_lowercase(), entry) {
            return Err(NamesError::SameName {
                definition: definition.to_owned(),
                first: other,
                second: name.clone(),
            });
        }
    }
    Ok(out)
}

/// The `Shape` of a field as source text; `None` for a schema that holds
/// names in a way `Shape` can't express.
fn shape(schema: &Value, queue: &mut Vec<String>) -> Option<String> {
    let mut typed = |shape: &str, definition: &str| {
        queue.push(definition.to_owned());
        format!("{shape}(T::{})", variant(definition))
    };
    if let Some(definition) = reference(schema) {
        return Some(typed("Object", definition));
    }
    if let Some(definition) = schema.get("items").and_then(reference) {
        return Some(typed("List", definition));
    }
    // What is left must hold no definition and no fields, at any depth.
    (!holds_names(schema)).then(|| "Value".to_owned())
}

/// The definition a schema refers to.
fn reference(schema: &Value) -> Option<&str> {
    schema
        .get("$ref")
        .and_then(Value::as_str)?
        .strip_prefix(DEFINITION_PREFIX)
}

fn holds_names(schema: &Value) -> bool {
    schema.get("$ref").is_some()
        || schema.get("properties").is_some()
        || ["items", "additionalProperties"]
            .into_iter()
            .filter_map(|key| schema.get(key))
            .any(holds_names)
}

/// Names go into string literals and variants as they are.
fn check_name(name: &str) -> Result<&str, NamesError> {
    let plain = |c: char| c.is_ascii_alphanumeric() || c == '_';
    if name.starts_with(|c: char| c.is_ascii_alphabetic()) && name.chars().all(plain) {
        Ok(name)
    } else {
        Err(NamesError::BadName(name.to_owned()))
    }
}
