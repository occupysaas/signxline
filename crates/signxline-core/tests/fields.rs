use std::collections::{BTreeMap, BTreeSet};

use signxline_core::fields::{
    Field, FieldKind, Place, PlacedField, Value, ValueError, check, content_revision, effective,
    missing, signed_hash,
};
use signxline_core::tabs::numerical::{LocalePolicy, Numerical, NumericalInput, check_numerical};
use uuid::Uuid;

/// The hashes of `hashes_pinned`, in lower-case hex. Computed once outside
/// Rust, from the encoding as `fields.rs` describes it, so that any change of
/// it is a visible change.
const PINNED_REVISION: &str = "8a5eccadd0761c5c542310d959cce183ec37a99283244c8393d8cf107bfedc3f";
const PINNED_SIGNED: &str = "3e80ea188aba69b24d2d0aeef1dd1cbbdf36c03883276f16b6bf11e63ad06dc3";

fn id(n: u128) -> Uuid {
    Uuid::from_u128(n)
}

fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

/// A required, unlocked field with ID 1 and no value.
fn field(kind: FieldKind) -> Field {
    Field {
        id: id(1),
        kind,
        required: true,
        locked: false,
        max_length: None,
        options: Vec::new(),
        initial: None,
        numerical: None,
    }
}

fn with_options(kind: FieldKind) -> Field {
    Field {
        options: vec!["Red".to_owned(), "Blue".to_owned()],
        ..field(kind)
    }
}

fn with_initial(kind: FieldKind, initial: Value) -> Field {
    Field {
        initial: Some(initial),
        ..field(kind)
    }
}

fn locked(kind: FieldKind, initial: Value) -> Field {
    Field {
        locked: true,
        ..with_initial(kind, initial)
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The kinds whose value the server sets.
const SERVER_SET: [FieldKind; 6] = [
    FieldKind::DateSigned,
    FieldKind::FullName,
    FieldKind::FirstName,
    FieldKind::LastName,
    FieldKind::EmailAddress,
    FieldKind::Note,
];

#[test]
fn values_as_json() {
    let adopted = "00000000-0000-0000-0000-000000000007";
    for (value, json) in [
        (text("Ana"), r#""Ana""#.to_owned()),
        (text("true"), r#""true""#.to_owned()),
        (Value::Clear, "null".to_owned()),
        (Value::Checked(true), "true".to_owned()),
        (
            Value::Adopted(id(7)),
            format!(r#"{{"adopted":"{adopted}"}}"#),
        ),
    ] {
        assert_eq!(serde_json::to_string(&value).unwrap(), json);
        assert_eq!(serde_json::from_str::<Value>(&json).unwrap(), value);
    }
    let with_more = format!(r#"{{"adopted":"{adopted}","more":1}}"#);
    for bad in ["1", "[]", "{}", r#"{"adopted":"x"}"#, with_more.as_str()] {
        assert!(serde_json::from_str::<Value>(bad).is_err(), "{bad}");
    }
}

#[test]
fn debug_hides_values() {
    let field = with_initial(FieldKind::Text, text("secret words"));
    assert!(!format!("{field:?}").contains("secret"));
    let mut radio = placed(with_options(FieldKind::RadioGroup));
    radio.places[0].option = Some("Red".to_owned());
    let shown = format!("{radio:?}");
    assert!(!shown.contains("Red") && !shown.contains("Blue"), "{shown}");
    assert_eq!(
        format!("{:?}", Value::Checked(true)),
        format!("{:?}", Value::Checked(false))
    );
}

#[test]
fn every_kind_takes_its_value() {
    for (field, value) in [
        (field(FieldKind::SignHere), Value::Adopted(id(7))),
        (field(FieldKind::InitialHere), Value::Adopted(id(7))),
        (field(FieldKind::Email), text("ana@example.test")),
        (field(FieldKind::Company), text("Example Ltd")),
        (field(FieldKind::Title), text("Director")),
        (field(FieldKind::Text), text("Anything, 1 < 2")),
        (field(FieldKind::Number), text("-12.50")),
        (field(FieldKind::Numerical), text("1200.5")),
        (field(FieldKind::Date), text("02/29/2028")),
        (field(FieldKind::Checkbox), Value::Checked(true)),
        (field(FieldKind::Checkbox), Value::Checked(false)),
        (with_options(FieldKind::RadioGroup), text("Red")),
        (with_options(FieldKind::List), text("Blue")),
    ] {
        assert_eq!(check(&field, &value), Ok(()), "{:?}", field.kind);
    }
}

#[test]
fn the_servers_values_stand() {
    for kind in SERVER_SET {
        let own = with_initial(kind, text("Ana Ruiz"));
        assert_eq!(check(&own, &text("Ana Ruiz")), Ok(()), "{kind:?}");
        assert_eq!(
            check(&own, &text("Ben")),
            Err(ValueError::Locked),
            "{kind:?}"
        );
        assert_eq!(
            check(&field(kind), &text("Ben")),
            Err(ValueError::Locked),
            "{kind:?}"
        );
    }
    let own = locked(FieldKind::Checkbox, Value::Checked(true));
    assert_eq!(check(&own, &Value::Checked(true)), Ok(()));
    assert_eq!(check(&own, &Value::Checked(false)), Err(ValueError::Locked));
}

#[test]
fn wrong_types_are_refused() {
    let all = [text("x"), Value::Checked(true), Value::Adopted(id(7))];
    for (kind, takes) in [
        (FieldKind::SignHere, 2),
        (FieldKind::InitialHere, 2),
        (FieldKind::Email, 0),
        (FieldKind::Company, 0),
        (FieldKind::Title, 0),
        (FieldKind::Text, 0),
        (FieldKind::Number, 0),
        (FieldKind::Numerical, 0),
        (FieldKind::Date, 0),
        (FieldKind::Checkbox, 1),
        (FieldKind::RadioGroup, 0),
        (FieldKind::List, 0),
    ] {
        for (i, value) in all.iter().enumerate() {
            let refused = check(&field(kind), value) == Err(ValueError::WrongType);
            assert_eq!(refused, i != takes, "{kind:?}, value {i}");
        }
    }
}

#[test]
fn length_is_counted_in_characters() {
    let short = Field {
        max_length: Some(4),
        ..field(FieldKind::Text)
    };
    assert_eq!(check(&short, &text("Zoë!")), Ok(()));
    assert_eq!(check(&short, &text("Zoë!!")), Err(ValueError::TooLong));
}

#[test]
fn malformed_texts_are_refused() {
    let grouped = (FieldKind::Numerical, text("-1,234,567.8"));
    assert_eq!(check(&field(grouped.0), &grouped.1), Ok(()));
    for kind in [FieldKind::Number, FieldKind::Numerical] {
        for good in ["0", "007", "-1", "3.14"] {
            assert_eq!(check(&field(kind), &text(good)), Ok(()), "{good}");
        }
        for bad in [
            "-", ".", "1.", ".5", "+1", "1,00", "1e3", "NaN", " 1", "--1", "1.2.3", "1.-2",
            "\u{661}",
        ] {
            assert_eq!(
                check(&field(kind), &text(bad)),
                Err(ValueError::NotANumber),
                "{kind:?} {bad:?}"
            );
        }
    }
    for bad in [
        "02/29/2027",
        "13/01/2026",
        "00/10/2026",
        "01/01/0000",
        "1/2/2026",
        "2026-12-23",
        "12/23/26",
        "12/23/2026 ",
        "+1/02/2026",
        "12-23-2026",
        "é/23/2026",
    ] {
        assert_eq!(
            check(&field(FieldKind::Date), &text(bad)),
            Err(ValueError::NotADate),
            "{bad:?}"
        );
    }
    for bad in ["ana", "ana@example", "ana ruiz@example.test"] {
        assert_eq!(
            check(&field(FieldKind::Email), &text(bad)),
            Err(ValueError::NotAnEmail),
            "{bad:?}"
        );
    }
    for kind in [FieldKind::RadioGroup, FieldKind::List] {
        for bad in ["Green", "red", ""] {
            assert_eq!(
                check(&with_options(kind), &text(bad)),
                Err(ValueError::NotAnOption),
                "{kind:?} {bad:?}"
            );
        }
    }
}

/// An emptied input is no wrong value; `missing` counts it if it is required.
#[test]
fn an_empty_text_passes_the_format_checks() {
    for kind in [
        FieldKind::Text,
        FieldKind::Email,
        FieldKind::Number,
        FieldKind::Numerical,
        FieldKind::Date,
    ] {
        assert_eq!(check(&field(kind), &text("")), Ok(()), "{kind:?}");
        let values = BTreeMap::from([(id(1), text(""))]);
        assert_eq!(missing(&[field(kind)], &values), [id(1)], "{kind:?}");
    }
}

#[test]
fn what_the_signer_sees() {
    let saved = Some(text("saved"));
    let open = with_initial(FieldKind::Text, text("sender's"));
    assert_eq!(effective(&open, None), Some(text("sender's")));
    assert_eq!(effective(&open, Some(&saved)), saved);
    assert_eq!(effective(&open, Some(&None)), None);
    assert_eq!(effective(&field(FieldKind::Text), None), None);

    let own = locked(FieldKind::Text, text("sender's"));
    assert_eq!(effective(&own, Some(&saved)), Some(text("sender's")));
    assert_eq!(effective(&own, Some(&None)), Some(text("sender's")));
    for kind in SERVER_SET {
        let own = with_initial(kind, text("Ana Ruiz"));
        assert_eq!(
            effective(&own, Some(&saved)),
            Some(text("Ana Ruiz")),
            "{kind:?}"
        );
    }
}

#[test]
fn missing_names_the_empty_required_fields_in_order() {
    let numbered = |n: u128, f: Field| Field { id: id(n), ..f };
    let fields = [
        numbered(9, field(FieldKind::SignHere)),
        numbered(8, field(FieldKind::Checkbox)),
        numbered(7, field(FieldKind::Checkbox)),
        numbered(6, field(FieldKind::Text)),
        numbered(5, field(FieldKind::Text)),
        numbered(4, field(FieldKind::Text)),
        numbered(3, with_options(FieldKind::RadioGroup)),
        numbered(2, field(FieldKind::InitialHere)),
        numbered(
            1,
            Field {
                required: false,
                ..field(FieldKind::Text)
            },
        ),
    ];
    let values = BTreeMap::from([
        (id(8), Value::Checked(false)),
        (id(7), Value::Checked(true)),
        (id(6), text("")),
        (id(5), text(" \t\n")),
        (id(4), text("x")),
        (id(2), Value::Adopted(id(70))),
    ]);
    assert_eq!(
        missing(&fields, &values),
        [id(9), id(8), id(6), id(5), id(3)]
    );
}

/// The signer can't fill these, so they never hold up the finish.
#[test]
fn missing_ignores_what_the_signer_cannot_fill() {
    let mut fields: Vec<Field> = SERVER_SET.map(field).to_vec();
    fields.push(Field {
        locked: true,
        ..field(FieldKind::Text)
    });
    assert!(missing(&fields, &BTreeMap::new()).is_empty());
}

#[test]
fn signed_hash_covers_everything_signed() {
    let entries = [(id(1), text("a")), (id(2), Value::Checked(true))];
    let values: BTreeMap<_, _> = entries.iter().cloned().collect();
    let images = BTreeMap::from([(id(7), [7; 32])]);
    let hash = signed_hash(&[1; 32], &values, &images);

    let reversed: BTreeMap<_, _> = entries.into_iter().rev().collect();
    assert_eq!(signed_hash(&[1; 32], &reversed, &images), hash);

    assert_ne!(signed_hash(&[2; 32], &values, &images), hash);
    for other in [[(id(7), [8; 32])], [(id(8), [7; 32])]] {
        assert_ne!(signed_hash(&[1; 32], &values, &other.into()), hash);
    }
    assert_ne!(signed_hash(&[1; 32], &values, &BTreeMap::new()), hash);
    for (field, value) in [
        (id(1), text("b")),
        (id(1), Value::Adopted(id(7))),
        (id(2), Value::Checked(false)),
        (id(2), text("true")),
        (id(3), text("")),
    ] {
        let mut changed = values.clone();
        changed.insert(field, value);
        assert_ne!(signed_hash(&[1; 32], &changed, &images), hash);
    }
}

fn place() -> Place {
    Place {
        document: 1,
        page: 2,
        x: 10.0,
        y: 20.5,
        width: 120.0,
        height: 17.0,
        option: None,
    }
}

fn placed(field: Field) -> PlacedField {
    PlacedField {
        label: String::new(),
        option_texts: vec![],
        field,
        places: vec![place()],
    }
}

#[test]
fn content_revision_covers_everything_shown() {
    let documents = [(1, [1; 32]), (2, [2; 32])];
    let first = locked(FieldKind::Text, text("Rent: 900"));
    let second = Field {
        id: id(2),
        ..with_options(FieldKind::List)
    };
    let revision = |first: &PlacedField| {
        content_revision(&documents, &[first.clone(), placed(second.clone())])
    };
    let base = placed(first.clone());
    let hash = revision(&base);
    assert_eq!(revision(&base), hash);

    // The order in which a query returns the fields says nothing.
    let swapped = [placed(second.clone()), base.clone()];
    assert_eq!(content_revision(&documents, &swapped), hash);

    let fields = [base.clone(), placed(second.clone())];
    for other in [
        vec![(1, [1; 32]), (2, [3; 32])],
        vec![(1, [1; 32]), (3, [2; 32])],
        vec![(1, [1; 32])],
    ] {
        assert_ne!(content_revision(&other, &fields), hash);
    }
    assert_ne!(content_revision(&documents, &fields[..1]), hash);

    let moves: [fn(&mut Place); 7] = [
        |p| p.document = 2,
        |p| p.page = 3,
        |p| p.x = 10.5,
        |p| p.y = 21.0,
        |p| p.width = 121.0,
        |p| p.height = 18.0,
        |p| p.option = Some(String::new()),
    ];
    for (i, change) in moves.into_iter().enumerate() {
        let mut moved = base.clone();
        change(&mut moved.places[0]);
        assert_ne!(revision(&moved), hash, "place change {i}");
    }
    let changes: [fn(&mut Field); 8] = [
        |f| f.id = id(3),
        |f| f.kind = FieldKind::Company,
        |f| f.required = false,
        |f| f.locked = false,
        |f| f.max_length = Some(0),
        |f| f.options.push(String::new()),
        |f| f.initial = Some(Value::Text("Rent: 9000".to_owned())),
        |f| f.initial = None,
    ];
    for (i, change) in changes.into_iter().enumerate() {
        let mut changed = base.clone();
        change(&mut changed.field);
        assert_ne!(revision(&changed), hash, "field change {i}");
    }
}

/// The signed hash is kept with the envelope for good.
#[test]
fn hashes_pinned() {
    let radio = PlacedField {
        label: String::new(),
        option_texts: vec![],
        field: Field {
            max_length: Some(5),
            ..with_options(FieldKind::RadioGroup)
        },
        places: vec![Place {
            option: Some("Red".to_owned()),
            ..place()
        }],
    };
    let revision = content_revision(
        &[(1, [1; 32])],
        &[
            radio,
            placed(Field {
                id: id(2),
                ..locked(FieldKind::Text, text("Zoë"))
            }),
        ],
    );
    assert_eq!(hex(&revision), PINNED_REVISION);

    let values = BTreeMap::from([
        (id(1), text("Red")),
        (id(2), Value::Checked(true)),
        (id(3), Value::Adopted(id(7))),
    ]);
    let signed = signed_hash(&revision, &values, &BTreeMap::from([(id(7), [7; 32])]));
    assert_eq!(hex(&signed), PINNED_SIGNED);
}

/// The amounts of a `numericalTabs` tab with these bounds and currency.
fn numerical(min: &str, max: &str, currency: &str) -> Numerical {
    check_numerical(&NumericalInput {
        min_numerical_value: Some(min.to_owned()),
        max_numerical_value: Some(max.to_owned()),
        locale_policy: LocalePolicy {
            culture: Some("fr".to_owned()),
            currency_code: Some(currency.to_owned()),
            ..LocalePolicy::default()
        },
        ..NumericalInput::default()
    })
    .unwrap()
}

/// A signer's amount follows the rule of a sender's, whatever the locale.
#[test]
fn an_amount_keeps_to_its_bounds() {
    let bounded = Field {
        numerical: Some(numerical("-5", "1000", "EUR")),
        ..field(FieldKind::Numerical)
    };
    for good in ["-5.00", "0", "999.9", "1,000"] {
        assert_eq!(check(&bounded, &text(good)), Ok(()), "{good}");
    }
    for (bad, error) in [
        ("-5.01", ValueError::OutOfBounds),
        ("1000.01", ValueError::OutOfBounds),
        ("1.234", ValueError::NotANumber),
        ("12,50", ValueError::NotANumber),
        ("1 000", ValueError::NotANumber),
    ] {
        assert_eq!(check(&bounded, &text(bad)), Err(error), "{bad}");
    }
    let unbounded = field(FieldKind::Numerical);
    assert_eq!(check(&unbounded, &text("999999999.99")), Ok(()));
    assert_eq!(
        check(&unbounded, &text("1000000000")),
        Err(ValueError::OutOfBounds)
    );
}

#[test]
fn a_value_fits_a_tab() {
    let fits = "é".repeat(2000);
    assert_eq!(check(&field(FieldKind::Text), &text(&fits)), Ok(()));
    let long = format!("{fits}.");
    assert_eq!(
        check(&field(FieldKind::Text), &text(&long)),
        Err(ValueError::TooLong)
    );
}

/// The bounds and the way an amount is shown are part of what is signed.
#[test]
fn the_revision_holds_the_amounts_rules() {
    let revision = |numerical| {
        let field = Field {
            numerical,
            ..field(FieldKind::Numerical)
        };
        content_revision(&[], &[placed(field)])
    };
    let all = [
        revision(None),
        revision(Some(numerical("0", "10", "EUR"))),
        revision(Some(numerical("1", "10", "EUR"))),
        revision(Some(numerical("0", "11", "EUR"))),
        revision(Some(numerical("0", "10", "USD"))),
    ];
    assert_eq!(BTreeSet::from(all).len(), all.len());
}

#[test]
fn nul_is_invalid() {
    assert!(check(&field(FieldKind::Text), &text("a\0b")).is_err());
}

#[test]
fn revision_includes_only_display_changes() {
    let mut list = placed(with_options(FieldKind::List));
    list.option_texts = list.field.options.clone();
    let hash = |f: &PlacedField| content_revision(&[], std::slice::from_ref(f));
    let original = hash(&list);
    list.option_texts[0].push('!');
    assert_ne!(original, hash(&list));
    let renamed = hash(&list);
    list.label.push('!');
    assert_ne!(renamed, hash(&list));
}

#[test]
fn clear_is_distinct_from_an_empty_option() {
    let clear: Value = serde_json::from_str("null").unwrap();
    let mut list = field(FieldKind::List);
    list.options.push(String::new());
    let hash = |v| signed_hash(&[0; 32], &BTreeMap::from([(list.id, v)]), &BTreeMap::new());
    assert_ne!(hash(clear.clone()), hash(text("")));
    assert!(missing(&[list.clone()], &BTreeMap::from([(list.id, text(""))])).is_empty());
    assert_eq!(
        missing(&[list.clone()], &BTreeMap::from([(list.id, clear)])),
        [list.id]
    );
}
