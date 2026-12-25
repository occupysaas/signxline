//! Tests of the table of field names that signxline-api is built with.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use signxline_apitool::{NamesError, request_bodies, request_names, variant};

fn repository(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

/// A contract with one operation, whose body is `a`.
fn contract(definitions: Value) -> Value {
    json!({
        "paths": {"/things": {"post": {
            "operationId": "Things_Post",
            "parameters": [
                {"in": "path", "name": "thingId"},
                {"in": "body", "name": "a", "schema": {"$ref": "#/definitions/a"}},
            ],
            "responses": {"200": {"schema": {"$ref": "#/definitions/answer"}}},
        }}},
        "definitions": definitions,
    })
}

/// `make api-check` compares it too, but needs the network.
#[test]
fn the_committed_table_is_that_of_the_committed_contract() {
    let yaml = std::fs::read_to_string(repository("api/esignature.yaml")).unwrap();
    let contract: Value = serde_norway::from_str(&yaml).unwrap();
    let committed =
        std::fs::read_to_string(repository("crates/signxline-api/src/contract_names.rs")).unwrap();
    assert!(
        request_names(&contract).unwrap() == committed,
        "contract_names.rs is out of date: run `make api`"
    );
}

#[test]
fn only_what_a_request_can_hold_is_listed() {
    let contract = contract(json!({
        "a": {"type": "object", "properties": {
            "Zeta": {"type": "string"},
            "alpha": {"type": "array", "items": {"$ref": "#/definitions/b_c"}},
            "map": {"type": "object", "additionalProperties": {"type": "string"}},
            "words": {"type": "array", "items": {"type": "string"}},
        }},
        "b_c": {"type": "object", "properties": {"up": {"$ref": "#/definitions/a"}}},
        "answer": {"type": "object", "properties": {"hidden": {"type": "string"}}},
    }));
    assert_eq!(
        request_bodies(&contract),
        [("Things_Post".to_owned(), "a".to_owned())]
    );
    let source = request_names(&contract).unwrap();
    let variants = "pub enum ContractType {\n    A,\n    BC,\n}\n";
    assert!(source.contains(variants), "{source}");
    let table = r#"            T::A => &[
                ("alpha", List(T::BC)),
                ("map", Value),
                ("words", Value),
                ("Zeta", Value),
            ],
            T::BC => &[
                ("up", Object(T::A)),
            ],
"#;
    assert!(source.contains(table), "{source}");
    assert!(!source.contains("hidden"));
    assert!(source.contains("//! Copyright (c) 2017- DocuSign, Inc."));
}

#[test]
fn variants_are_rust_names() {
    assert_eq!(variant("envelopeDefinition"), "EnvelopeDefinition");
    assert_eq!(variant("EnvelopeRecipients"), "EnvelopeRecipients");
    assert_eq!(variant("folderItem_v2"), "FolderItemV2");
}

#[test]
fn what_the_table_cannot_express_is_an_error() {
    let object = |properties: Value| json!({"type": "object", "properties": properties});
    let of = |a: Value| request_names(&contract(json!({ "a": a }))).unwrap_err();
    assert_eq!(
        of(object(json!({"x": {"$ref": "#/definitions/gone"}}))),
        NamesError::DanglingRef("gone".to_owned())
    );
    assert_eq!(
        of(object(json!({"userId": {}, "userID": {}}))),
        NamesError::SameName {
            definition: "a".to_owned(),
            first: "userID".to_owned(),
            second: "userId".to_owned(),
        }
    );
    assert_eq!(
        of(object(json!({"a\"b": {}}))),
        NamesError::BadName("a\"b".to_owned())
    );
    for x in [
        object(json!({})),
        json!({"type": "array", "items": object(json!({}))}),
        json!({"type": "array", "items": {"type": "array", "items": {"$ref": "#/definitions/a"}}}),
        json!({"type": "object", "additionalProperties": {"$ref": "#/definitions/a"}}),
    ] {
        assert!(
            matches!(
                of(object(json!({ "x": x }))),
                NamesError::Unsupported { .. }
            ),
            "{x}"
        );
    }
    let definitions = json!({
        "a": object(json!({"x": {"$ref": "#/definitions/bC"}, "y": {"$ref": "#/definitions/b_c"}})),
        "bC": object(json!({})),
        "b_c": object(json!({})),
    });
    assert!(matches!(
        request_names(&contract(definitions)),
        Err(NamesError::SameVariant(..))
    ));
}
