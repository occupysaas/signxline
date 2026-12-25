//! Numerical values and `localePolicy` (Plan 1.4b Task 3; spec §5.5).

use signxline_core::tabs::numerical::{
    Amount, LocalePolicy, MAX_AMOUNT, MIN_AMOUNT, NEGATIVE_FORMATS, Numerical, NumericalError,
    NumericalInput, POSITIVE_FORMATS, ValidationType, check_numerical, display, parse_amount,
    stored_text,
};
use signxline_core::tabs::{TabContext, TabInput, TabType, check_tab};

fn s(v: &str) -> Option<String> {
    Some(v.to_owned())
}

fn policy(culture: Option<&str>, code: Option<&str>) -> LocalePolicy {
    LocalePolicy {
        culture: culture.map(str::to_owned),
        currency_code: code.map(str::to_owned),
        ..LocalePolicy::default()
    }
}

fn formats(positive: Option<&str>, negative: Option<&str>) -> LocalePolicy {
    LocalePolicy {
        positive: positive.map(str::to_owned),
        negative: negative.map(str::to_owned),
        ..LocalePolicy::default()
    }
}

fn input(value: &str, validation: &str, locale_policy: LocalePolicy) -> NumericalInput {
    NumericalInput {
        numerical_value: s(value),
        validation_type: s(validation),
        locale_policy,
        ..NumericalInput::default()
    }
}

/// The text answered for a value, or the error.
fn shown(value: &str, validation: &str, p: LocalePolicy) -> Result<String, NumericalError> {
    check_numerical(&input(value, validation, p)).map(|n| display(&n))
}

/// A checked tab in a given format pair, for the rendering rows.
fn in_formats(value: i64, positive: &'static str, negative: &'static str) -> Numerical {
    Numerical {
        value: Some(Amount(value)),
        min: MIN_AMOUNT,
        max: MAX_AMOUNT,
        validation_type: ValidationType::Currency,
        policy: LocalePolicy::default(),
        currency_code: "USD",
        positive_format: positive,
        negative_format: negative,
    }
}

#[test]
fn amount_forms() {
    assert_eq!(parse_amount("20000"), Ok(Amount(2_000_000)));
    assert_eq!(parse_amount("-50,000.00"), Ok(Amount(-5_000_000)));
    assert_eq!(parse_amount("1,234,567.8"), Ok(Amount(123_456_780)));
    assert_eq!(parse_amount("0.05"), Ok(Amount(5)));
    for v in [
        "1,23", "12,3456", "1.234", "1e3", "+5", " 5", ".5", "5.", "",
    ] {
        assert_eq!(parse_amount(v), Err(NumericalError::NotAnAmount), "{v:?}");
    }
}

#[test]
fn bounds() {
    let checked = |value: &str| check_numerical(&input(value, "number", LocalePolicy::default()));
    assert!(checked("-999999999.99").is_ok());
    assert!(checked("999999999.99").is_ok());
    assert_eq!(
        checked("1,000,000,000.00").map(|_| ()),
        Err(NumericalError::Invalid("numericalValue"))
    );

    let with_bounds = |value: &str, min: Option<&str>, max: Option<&str>| {
        check_numerical(&NumericalInput {
            numerical_value: s(value),
            min_numerical_value: min.map(str::to_owned),
            max_numerical_value: max.map(str::to_owned),
            ..NumericalInput::default()
        })
        .map(|_| ())
    };
    assert_eq!(
        with_bounds("9.99", Some("10"), None),
        Err(NumericalError::Invalid("numericalValue"))
    );
    assert_eq!(with_bounds("10", Some("10"), None), Ok(()));
    assert_eq!(
        with_bounds("5", Some("6"), Some("4")),
        Err(NumericalError::Invalid("minNumericalValue"))
    );
    assert_eq!(
        with_bounds("5", Some("-1,000,000,000"), None),
        Err(NumericalError::Invalid("minNumericalValue"))
    );
    assert_eq!(
        with_bounds("5", None, Some("1000000000")),
        Err(NumericalError::Invalid("maxNumericalValue"))
    );
}

#[test]
fn culture_rows() {
    let en_like = [None, Some("en"), Some("de"), Some("ja")];
    for culture in en_like {
        let p = || policy(culture, None);
        assert_eq!(
            shown("1234567.89", "currency", p()).as_deref(),
            Ok("$1,234,567.89")
        );
        assert_eq!(
            shown("-1234567.89", "currency", p()).as_deref(),
            Ok("($1,234,567.89)")
        );
        assert_eq!(
            shown("1234567.89", "number", p()).as_deref(),
            Ok("1,234,567.89")
        );
        assert_eq!(
            shown("-1234567.89", "number", p()).as_deref(),
            Ok("(1,234,567.89)")
        );
        let n = check_numerical(&input("1", "number", p())).expect("en");
        assert_eq!(n.currency_code, "USD", "{culture:?}");
    }

    let fr = || policy(Some("fr"), None);
    assert_eq!(
        shown("1234567.89", "currency", fr()).as_deref(),
        Ok("1 234 567.89 €")
    );
    assert_eq!(
        shown("-1234567.89", "currency", fr()).as_deref(),
        Ok("-1 234 567.89 €")
    );
    assert_eq!(
        shown("1234567.89", "number", fr()).as_deref(),
        Ok("1 234 567.89")
    );
    assert_eq!(
        shown("-1234567.89", "number", fr()).as_deref(),
        Ok("-1 234 567.89")
    );
    let n = check_numerical(&input("1", "number", fr())).expect("fr");
    assert_eq!(n.currency_code, "EUR");

    // The culture is matched in any case; a region falls back to `en`.
    assert_eq!(
        shown("1234567.89", "currency", policy(Some("FR"), None)).as_deref(),
        Ok("1 234 567.89 €")
    );
    assert_eq!(
        shown("1234567.89", "currency", policy(Some("fr-FR"), None)).as_deref(),
        Ok("$1,234,567.89")
    );
}

#[test]
fn format_names_in_any_case() {
    let p = formats(
        Some("csym_1_comma_234_comma_567_period_89"),
        Some("opar_csym_1_comma_234_comma_567_period_89_cpar"),
    );
    let n = check_numerical(&input("-1", "currency", p)).expect("lower case");
    assert_eq!(
        n.policy.positive.as_deref(),
        Some("CSym_1_Comma_234_Comma_567_Period_89")
    );
    assert_eq!(
        n.policy.negative.as_deref(),
        Some("OPar_CSym_1_Comma_234_Comma_567_Period_89_CPar")
    );
    assert_eq!(n.positive_format, "CSym_1_Comma_234_Comma_567_Period_89");
    assert_eq!(
        n.negative_format,
        "OPar_CSym_1_Comma_234_Comma_567_Period_89_CPar"
    );
    assert_eq!(display(&n), "($1.00)");
}

#[test]
fn half_way_without_decimals() {
    // Read from the names: no `_89`, so whole units, rounded half away
    // from zero.
    let p = || {
        formats(
            Some("CSym_1_Comma_234_Comma_567"),
            Some("OPar_CSym_1_Comma_234_Comma_567_CPar"),
        )
    };
    assert_eq!(shown("0.50", "currency", p()).as_deref(), Ok("$1"));
    assert_eq!(shown("-0.50", "currency", p()).as_deref(), Ok("($1)"));
}

/// Each listed name with its text for 1234567.89 (positive) or
/// -1234567.89 (negative), symbol `$`, read from the name.
const POSITIVE_ROWS: [(&str, &str); 21] = [
    ("CSym_1_Comma_234_Comma_567_Period_89", "$1,234,567.89"),
    (
        "CSym_Space_1_Period_234_Period_567_Comma_89",
        "$ 1.234.567,89",
    ),
    (
        "Leading_1_Period_234_Period_567_Comma_89_Space_CSym",
        "1.234.567,89 $",
    ),
    (
        "Leading_1_Space_234_Space_567_Comma_89_Space_CSym",
        "1 234 567,89 $",
    ),
    (
        "CSym_Space_1_Quote_234_Quote_567_Period_89",
        "$ 1'234'567.89",
    ),
    ("CSym_1_Comma_234_Comma_567", "$1,234,568"),
    (
        "CSym_Space_12_Comma_34_Comma_567_Period_89",
        "$ 12,34,567.89",
    ),
    ("CSym_12_Comma_34_Comma_567_Period_89", "$12,34,567.89"),
    ("CSym_Space_1234_Comma_567_Period_89", "$ 1234,567.89"),
    (
        "Leading_1_Space_234_Space_567_Period_89_Space_CSym",
        "1 234 567.89 $",
    ),
    (
        "CSym_Space_1_Space_234_Space_567_Comma_89",
        "$ 1 234 567,89",
    ),
    (
        "CSym_Space_1_Space_234_Space_567_Period_89",
        "$ 1 234 567.89",
    ),
    (
        "Leading_1_Space_234_Space_567_Comma_89_CSym",
        "1 234 567,89$",
    ),
    ("CSym_1_Period_234_Period_567", "$1.234.568"),
    (
        "Leading_1_Comma_234_Comma_567_Period_89_Space_CSym",
        "1,234,567.89 $",
    ),
    (
        "CSym_Space_1_Comma_234_Comma_567_Period_89",
        "$ 1,234,567.89",
    ),
    ("CSym_1_Period_234_Period_567_Comma_89", "$1.234.567,89"),
    (
        "Leading_1_Quote_234_Quote_567_Period_89_Space_CSym",
        "1'234'567.89 $",
    ),
    ("CSym_1234_Comma_567_Period_89", "$1234,567.89"),
    ("Leading_1_Period_234_Period_567_Space_CSym", "1.234.568 $"),
    ("CSym_1_Space_234_Space_567_Comma_89", "$1 234 567,89"),
];

const NEGATIVE_ROWS: [(&str, &str); 50] = [
    (
        "OPar_CSym_1_Comma_234_Comma_567_Period_89_CPar",
        "($1,234,567.89)",
    ),
    (
        "Minus_CSym_1_Comma_234_Comma_567_Period_89",
        "-$1,234,567.89",
    ),
    (
        "Minus_CSym_Space_1_Period_234_Period_567_Comma_89",
        "-$ 1.234.567,89",
    ),
    (
        "CSym_Space_Minus_1_Period_234_Period_567_Comma_89",
        "$ -1.234.567,89",
    ),
    (
        "Minus_1_Period_234_Period_567_Comma_89_Space_CSym",
        "-1.234.567,89 $",
    ),
    (
        "OPar_1_Space_234_Space_567_Comma_89_Space_CSym_CPar",
        "(1 234 567,89 $)",
    ),
    (
        "Minus_1_Space_234_Space_567_Comma_89_Space_CSym",
        "-1 234 567,89 $",
    ),
    (
        "CSym_Minus_1_Quote_234_Quote_567_Period_89",
        "$-1'234'567.89",
    ),
    (
        "Minus_CSym_1_Period_234_Period_567_Comma_89",
        "-$1.234.567,89",
    ),
    ("Minus_CSym_1_Comma_234_Comma_567", "-$1,234,568"),
    (
        "Minus_CSym_12_Comma_34_Comma_567_Period_89",
        "-$12,34,567.89",
    ),
    (
        "OPar_CSym_Space_1234_Comma_567_Period_89_CPar",
        "($ 1234,567.89)",
    ),
    (
        "CSym_Space_Minus_12_Comma_34_Comma_567_Period_89",
        "$ -12,34,567.89",
    ),
    (
        "CSym_Minus_12_Comma_34_Comma_567_Period_89",
        "$-12,34,567.89",
    ),
    (
        "CSym_Space_Minus_1_Space_234_Space_567_Comma_89",
        "$ -1 234 567,89",
    ),
    (
        "CSym_Space_Minus_1_Space_234_Space_567_Period_89",
        "$ -1 234 567.89",
    ),
    (
        "Minus_CSym_Space_1_Space_234_Space_567_Comma_89",
        "-$ 1 234 567,89",
    ),
    (
        "Minus_1_Space_234_Space_567_Comma_89_CSym",
        "-1 234 567,89$",
    ),
    (
        "Minus_1_Space_234_Space_567_Period_89_Space_CSym",
        "-1 234 567.89 $",
    ),
    ("OPar_CSym_1_Period_234_Period_567_CPar", "($1.234.568)"),
    ("OPar_CSym_1_Comma_234_Comma_567_CPar", "($1,234,568)"),
    (
        "Minus_1_Comma_234_Comma_567_Period_89_Space_CSym",
        "-1,234,567.89 $",
    ),
    (
        "Minus_CSym_Space_1_Comma_234_Comma_567_Period_89",
        "-$ 1,234,567.89",
    ),
    (
        "OPar_CSym_Space_1_Period_234_Period_567_Comma_89_CPar",
        "($ 1.234.567,89)",
    ),
    (
        "OPar_CSym_Space_1_Quote_234_Quote_567_Period_89_CPar",
        "($ 1'234'567.89)",
    ),
    (
        "OPar_CSym_Space_1_Space_234_Space_567_Comma_89_CPar",
        "($ 1 234 567,89)",
    ),
    (
        "OPar_CSym_Space_1_Space_234_Space_567_Period_89_CPar",
        "($ 1 234 567.89)",
    ),
    (
        "OPar_CSym_12_Comma_34_Comma_567_Period_89_CPar",
        "($12,34,567.89)",
    ),
    (
        "OPar_CSym_Space_12_Comma_34_Comma_567_Period_89_CPar",
        "($ 12,34,567.89)",
    ),
    (
        "OPar_1_Comma_234_Comma_567_Period_89_Space_CSym_CPar",
        "(1,234,567.89 $)",
    ),
    (
        "OPar_1_Period_234_Period_567_Comma_89_Space_CSym_CPar",
        "(1.234.567,89 $)",
    ),
    (
        "OPar_1_Space_234_Space_567_Comma_89_CSym_CPar",
        "(1 234 567,89$)",
    ),
    (
        "OPar_1_Space_234_Space_567_Period_89_Space_CSym_CPar",
        "(1 234 567.89 $)",
    ),
    (
        "OPar_CSym_Space_1_Comma_234_Comma_567_Period_89_CPar",
        "($ 1,234,567.89)",
    ),
    ("Minus_CSym_1_Period_234_Period_567", "-$1.234.568"),
    (
        "Minus_CSym_Space_1_Quote_234_Quote_567_Period_89",
        "-$ 1'234'567.89",
    ),
    (
        "Minus_CSym_Space_1_Space_234_Space_567_Period_89",
        "-$ 1 234 567.89",
    ),
    ("CSym_Minus_1_Comma_234_Comma_567", "$-1,234,568"),
    ("CSym_Minus_1_Period_234_Period_567", "$-1.234.568"),
    (
        "CSym_Space_Minus_1_Quote_234_Quote_567_Period_89",
        "$ -1'234'567.89",
    ),
    (
        "CSym_Space_Minus_1_Comma_234_Comma_567_Period_89",
        "$ -1,234,567.89",
    ),
    (
        "Minus_CSym_Space_12_Comma_34_Comma_567_Period_89",
        "-$ 12,34,567.89",
    ),
    ("Minus_1_Period_234_Period_567_Space_CSym", "-1.234.568 $"),
    (
        "CSym_Minus_1_Space_234_Space_567_Comma_89",
        "$-1 234 567,89",
    ),
    (
        "Minus_1_Quote_234_Quote_567_Period_89_Space_CSym",
        "-1'234'567.89 $",
    ),
    (
        "CSym_1_Comma_234_Comma_567_Period_89_Minus",
        "$1,234,567.89-",
    ),
    (
        "CSym_Minus_1_Period_234_Period_567_Comma_89",
        "$-1.234.567,89",
    ),
    (
        "OPar_CSym_1_Period_234_Period_567_Comma_89_CPar",
        "($1.234.567,89)",
    ),
    ("Minus_CSym_1234_Comma_567_Period_89", "-$1234,567.89"),
    (
        "Minus_CSym_1_Space_234_Space_567_Comma_89",
        "-$1 234 567,89",
    ),
];

#[test]
fn every_listed_format() {
    // The table covers every listed name but `Default`, in list order.
    let positive_names: Vec<&str> = POSITIVE_ROWS.iter().map(|r| r.0).collect();
    assert_eq!(positive_names, POSITIVE_FORMATS[1..]);
    let negative_names: Vec<&str> = NEGATIVE_ROWS.iter().map(|r| r.0).collect();
    assert_eq!(negative_names, NEGATIVE_FORMATS[1..]);

    let any_negative = NEGATIVE_FORMATS[1];
    for (name, text) in POSITIVE_ROWS {
        let n = in_formats(123_456_789, name, any_negative);
        assert_eq!(display(&n), text, "{name}");
    }
    let any_positive = POSITIVE_FORMATS[1];
    for (name, text) in NEGATIVE_ROWS {
        let n = in_formats(-123_456_789, any_positive, name);
        assert_eq!(display(&n), text, "{name}");
    }
}

#[test]
fn group_rules_on_a_larger_value() {
    let neg = NEGATIVE_FORMATS[1];
    let rows = [
        ("CSym_1_Comma_234_Comma_567_Period_89", "$123,456,789.00"),
        ("CSym_12_Comma_34_Comma_567_Period_89", "$12,34,56,789.00"),
        ("CSym_Space_1234_Comma_567_Period_89", "$ 123456,789.00"),
    ];
    for (name, text) in rows {
        let n = in_formats(12_345_678_900, name, neg);
        assert_eq!(display(&n), text, "{name}");
    }
}

#[test]
fn mismatched_pair_refused() {
    let pair = formats(
        Some("CSym_1_Comma_234_Comma_567_Period_89"),
        Some("Minus_CSym_1_Period_234_Period_567_Comma_89"),
    );
    assert_eq!(
        shown("1", "currency", pair),
        Err(NumericalError::Invalid(
            "localePolicy.currencyNegativeFormat"
        ))
    );
    let with_culture = LocalePolicy {
        culture: s("fr"),
        ..formats(Some("CSym_1_Comma_234_Comma_567_Period_89"), None)
    };
    assert_eq!(
        shown("1", "currency", with_culture),
        Err(NumericalError::Invalid(
            "localePolicy.currencyPositiveFormat"
        ))
    );
    // A format without decimals agrees with either decimal separator.
    let no_decimals = formats(
        Some("CSym_1_Comma_234_Comma_567"),
        Some("OPar_CSym_1_Comma_234_Comma_567_Period_89_CPar"),
    );
    assert!(shown("1", "currency", no_decimals).is_ok());

    // Only the negative format is explicit: the culture's positive one
    // (`fr`: space thousands) disagrees with it (comma thousands).
    let negative_only = LocalePolicy {
        culture: s("fr"),
        ..formats(None, Some("OPar_CSym_1_Comma_234_Comma_567_Period_89_CPar"))
    };
    assert_eq!(
        shown("1", "currency", negative_only),
        Err(NumericalError::Invalid(
            "localePolicy.currencyNegativeFormat"
        ))
    );
}

#[test]
fn number_in_negative_format() {
    let p = || {
        formats(
            Some("CSym_1_Period_234_Period_567_Comma_89"),
            Some("OPar_CSym_1_Period_234_Period_567_Comma_89_CPar"),
        )
    };
    assert_eq!(shown("-50000", "number", p()).as_deref(), Ok("(50.000,00)"));
    assert_eq!(
        shown("-50000", "currency", p()).as_deref(),
        Ok("($50.000,00)")
    );
}

#[test]
fn currency_symbols() {
    let rows = [
        ("USD", "$1,234,567.89"),
        ("eur", "€1,234,567.89"),
        ("GBP", "£1,234,567.89"),
        ("JPY", "¥1,234,567.89"),
        ("CHF", "CHF1,234,567.89"),
    ];
    for (code, text) in rows {
        let got = shown("1234567.89", "currency", policy(None, Some(code)));
        assert_eq!(got.as_deref(), Ok(text), "{code}");
    }
    let n = check_numerical(&input("1", "currency", policy(None, Some("eur")))).expect("eur");
    assert_eq!(n.currency_code, "EUR");
    assert_eq!(n.policy.currency_code.as_deref(), Some("EUR"));
    assert_eq!(
        shown("1", "currency", policy(None, Some("XYZ"))),
        Err(NumericalError::Invalid("localePolicy.currencyCode"))
    );
}

#[test]
fn long_currency_format() {
    let p = LocalePolicy {
        culture: s("en"),
        long_currency: true,
        ..LocalePolicy::default()
    };
    assert_eq!(
        shown("-50000", "currency", p).as_deref(),
        Ok("($50,000.00) USD")
    );

    // A `number` shows no symbol and no code.
    let number = LocalePolicy {
        culture: s("en"),
        long_currency: true,
        ..LocalePolicy::default()
    };
    assert_eq!(
        shown("-50000", "number", number).as_deref(),
        Ok("(50,000.00)")
    );
}

#[test]
fn stored_text_rows() {
    assert_eq!(stored_text(Amount(-5_000_000)), "-50,000.00");
    assert_eq!(stored_text(Amount(2_000_000)), "20,000.00");
    assert_eq!(stored_text(Amount(50)), "0.50");
}

#[test]
fn sent_value_ignored() {
    let docs = [1];
    let ctx = TabContext {
        holder: 1,
        documents: &docs,
        pages: None,
        index: 0,
    };
    let tab = TabInput {
        document_id: s("1"),
        page_number: s("1"),
        x_position: s("10"),
        y_position: s("10"),
        value: s("abc"),
        numerical: NumericalInput {
            numerical_value: s("12"),
            ..NumericalInput::default()
        },
        ..TabInput::default()
    };
    let checked = check_tab(TabType::Numerical, &tab, &ctx).expect("numerical");
    assert_eq!(checked.value, "12.00");
    let numerical = checked.props.numerical.expect("numerical props");
    assert_eq!(numerical.value, Some(Amount(1200)));

    let bad = TabInput {
        numerical: NumericalInput {
            validation_type: s("percent"),
            ..NumericalInput::default()
        },
        ..tab
    };
    assert_eq!(
        check_tab(TabType::Numerical, &bad, &ctx).map(|_| ()),
        Err(signxline_core::tabs::TabError::Invalid {
            path: "numericalTabs[0].validationType".to_owned()
        })
    );
}

#[test]
fn numerical_debug_hides_values() {
    let p = LocalePolicy {
        culture: s("MARKER-1"),
        currency_code: s("MARKER-2"),
        positive: s("MARKER-3"),
        negative: s("MARKER-4"),
        long_currency: false,
    };
    let shown_policy = format!("{p:?}");
    assert!(!shown_policy.contains("MARKER-"), "{shown_policy}");

    let n_input = NumericalInput {
        numerical_value: s("MARKER-5"),
        min_numerical_value: s("MARKER-6"),
        max_numerical_value: s("MARKER-7"),
        validation_type: s("MARKER-8"),
        locale_policy: p,
    };
    let shown_input = format!("{n_input:?}");
    assert!(!shown_input.contains("MARKER-"), "{shown_input}");

    let n = check_numerical(&NumericalInput {
        numerical_value: s("424242.42"),
        locale_policy: policy(Some("MARKER-9"), None),
        ..NumericalInput::default()
    })
    .expect("numerical");
    let shown_numerical = format!("{n:?}");
    assert!(!shown_numerical.contains("424242"), "{shown_numerical}");
    assert!(!shown_numerical.contains("MARKER-"), "{shown_numerical}");
}
