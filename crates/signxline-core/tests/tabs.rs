//! The tab model (Plan 1.4b Task 2; spec §5.1 to §5.4, D-0003).

use signxline_core::TabId;
use signxline_core::email::email_is_valid;
use signxline_core::geometry::{PageBox, round_px};
use signxline_core::tabs::{
    Alignment, AnchorInput, AnchorSpec, FontSize, ListItem, ListItemInput, Placement, Radio,
    RadioInput, Tab, TabContext, TabError, TabInput, TabProps, TabType, Units, check_tab,
    default_size, numerical, value_check,
};

const DOCS: [u32; 2] = [1, 2];

fn s(v: &str) -> Option<String> {
    Some(v.to_owned())
}

fn ctx() -> TabContext<'static> {
    TabContext {
        holder: 1,
        documents: &DOCS,
        pages: None,
        index: 0,
    }
}

fn check(t: TabType, input: &TabInput) -> Result<Tab, TabError> {
    check_tab(t, input, &ctx())
}

/// A tab at a fixed position on page 1 of document 1.
fn fixed() -> TabInput {
    TabInput {
        document_id: s("1"),
        page_number: s("1"),
        x_position: s("10"),
        y_position: s("20"),
        ..TabInput::default()
    }
}

/// A tab placed by an anchor only.
fn anchored(text: &str) -> TabInput {
    TabInput {
        anchor: AnchorInput {
            text: s(text),
            ..AnchorInput::default()
        },
        ..TabInput::default()
    }
}

fn radio(x: &str, value: &str, selected: bool) -> RadioInput {
    RadioInput {
        page_number: s("1"),
        x_position: s(x),
        y_position: s("10"),
        value: s(value),
        selected: s(if selected { "true" } else { "false" }),
        ..RadioInput::default()
    }
}

fn group(radios: Vec<RadioInput>) -> TabInput {
    TabInput {
        document_id: s("1"),
        group_name: s("G"),
        radios,
        ..TabInput::default()
    }
}

fn item(text: &str, value: &str, selected: bool) -> ListItemInput {
    ListItemInput {
        text: s(text),
        value: s(value),
        selected: s(if selected { "true" } else { "false" }),
    }
}

fn size(t: TabType, input: &TabInput) -> (u32, u32) {
    let tab = check(t, input).expect("tab");
    (tab.width.expect("width"), tab.height.expect("height"))
}

/// The path of an `Invalid` answer; anything else fails the test.
fn path(r: Result<Tab, TabError>) -> String {
    match r {
        Err(TabError::Invalid { path }) => path,
        other => panic!("expected Invalid, got {other:?}"),
    }
}

fn anchor_of(tab: &Tab) -> &AnchorSpec {
    match &tab.placement {
        Placement::Anchor(spec) => spec,
        other => panic!("expected an anchor, got {other:?}"),
    }
}

/// The twelve single-line types.
const SINGLE_LINE: [TabType; 12] = [
    TabType::DateSigned,
    TabType::FullName,
    TabType::FirstName,
    TabType::LastName,
    TabType::EmailAddress,
    TabType::Company,
    TabType::Title,
    TabType::Text,
    TabType::Email,
    TabType::Number,
    TabType::Numerical,
    TabType::Date,
];

/// The nine types whose value the sender may not set (spec §5.3).
const NOT_SETTABLE: [TabType; 9] = [
    TabType::SignHere,
    TabType::InitialHere,
    TabType::DateSigned,
    TabType::FullName,
    TabType::FirstName,
    TabType::LastName,
    TabType::EmailAddress,
    TabType::Company,
    TabType::Title,
];

#[test]
fn default_sizes() {
    let scaled = |scale: &str| TabInput {
        scale_value: s(scale),
        ..fixed()
    };
    assert_eq!(size(TabType::SignHere, &fixed()), (140, 40));
    assert_eq!(size(TabType::SignHere, &scaled("1.5")), (210, 60));
    assert_eq!(size(TabType::SignHere, &scaled("0.5")), (70, 20));
    assert_eq!(size(TabType::SignHere, &scaled("2.0")), (280, 80));
    let sent = TabInput {
        width: s("300"),
        height: s("20"),
        ..fixed()
    };
    assert_eq!(size(TabType::SignHere, &sent), (140, 40));

    assert_eq!(size(TabType::InitialHere, &fixed()), (56, 40));
    assert_eq!(size(TabType::InitialHere, &scaled("1.25")), (70, 50));
    let sent_scaled = TabInput {
        width: s("45"),
        height: s("15"),
        scale_value: s("1.5"),
        ..fixed()
    };
    assert_eq!(size(TabType::InitialHere, &sent_scaled), (68, 23));
    // 28.5 exactly, which binary fractions miss.
    let half = TabInput {
        width: s("50"),
        height: s("50"),
        scale_value: s("0.57"),
        ..fixed()
    };
    assert_eq!(size(TabType::InitialHere, &half), (29, 29));

    let font = |v: &str| TabInput {
        font_size: s(v),
        ..fixed()
    };
    assert_eq!(size(TabType::Text, &fixed()), (120, 17));
    assert_eq!(size(TabType::Text, &font("Size14")), (120, 21));
    assert_eq!(size(TabType::Text, &font("Size7")), (120, 11));
    assert_eq!(size(TabType::Text, &font("Size9")), (120, 14));
    assert_eq!(size(TabType::Text, &font("Size72")), (120, 108));
    assert_eq!(size(TabType::Note, &fixed()), (200, 51));
    assert_eq!(size(TabType::Note, &font("Size12")), (200, 54));
    assert_eq!(size(TabType::Checkbox, &fixed()), (12, 12));

    let g = check(
        TabType::RadioGroup,
        &group(vec![radio("10", "a", false), radio("30", "b", false)]),
    )
    .expect("group");
    assert_eq!((g.width, g.height), (None, None));
    assert_eq!(g.props.radios.len(), 2);
    for r in &g.props.radios {
        assert_eq!((r.width, r.height), (12, 12));
    }
    assert_eq!(
        default_size(TabType::RadioGroup, None, None, (None, None)),
        None
    );

    assert_eq!(size(TabType::Text, &sent), (300, 20));
    for t in SINGLE_LINE.into_iter().chain([TabType::List]) {
        assert_eq!(size(t, &fixed()), (120, 17), "{t:?}");
    }
}

#[test]
fn positions_checked() {
    let with = |page: &str, x: &str| TabInput {
        page_number: s(page),
        x_position: s(x),
        ..fixed()
    };
    assert_eq!(
        path(check(TabType::Text, &with("0", "10"))),
        "textTabs[0].pageNumber"
    );
    for x in ["-1", "1.5", "x"] {
        assert_eq!(
            path(check(TabType::Text, &with("1", x))),
            "textTabs[0].xPosition",
            "{x}"
        );
    }
    let y = TabInput {
        y_position: s("-1"),
        ..fixed()
    };
    assert_eq!(path(check(TabType::Text, &y)), "textTabs[0].yPosition");

    let zero = TabInput {
        x_position: s("0"),
        y_position: s("0"),
        ..fixed()
    };
    let tab = check(TabType::Text, &zero).expect("zero positions");
    assert_eq!(
        tab.placement,
        Placement::Fixed {
            document_id: 1,
            page: 1,
            x: 0,
            y: 0
        }
    );

    // The API layer turns a JSON number into its decimal text.
    let numbers = TabInput {
        document_id: Some(serde_json::json!(1).to_string()),
        page_number: Some(serde_json::json!(1).to_string()),
        x_position: Some(serde_json::json!(10).to_string()),
        y_position: Some(serde_json::json!(20).to_string()),
        width: Some(serde_json::json!(80).to_string()),
        ..TabInput::default()
    };
    let strings = TabInput {
        width: s("80"),
        ..fixed()
    };
    let mut a = check(TabType::Text, &numbers).expect("numbers");
    let b = check(TabType::Text, &strings).expect("strings");
    a.tab_id = b.tab_id;
    assert_eq!(a, b);
}

#[test]
fn anchor_or_position_needed() {
    assert!(matches!(
        check(TabType::Text, &TabInput::default()),
        Err(TabError::Invalid { .. })
    ));
    let both = TabInput {
        anchor: AnchorInput {
            text: s("A"),
            ..AnchorInput::default()
        },
        ..fixed()
    };
    let tab = check(TabType::Text, &both).expect("both");
    assert!(matches!(tab.placement, Placement::Anchor(_)));
}

#[test]
fn radio_group_tooltip_and_value() {
    let radios = || vec![radio("10", "a", true), radio("30", "b", false)];
    let tooltip = TabInput {
        tooltip: s("T"),
        ..group(radios())
    };
    let g = check(TabType::RadioGroup, &tooltip).expect("tooltip");
    assert_eq!(g.props.tooltip, "");

    for value in ["", "a"] {
        let input = TabInput {
            value: s(value),
            ..group(radios())
        };
        assert!(check(TabType::RadioGroup, &input).is_ok(), "{value}");
    }
    let other = TabInput {
        value: s("b"),
        ..group(radios())
    };
    assert_eq!(
        path(check(TabType::RadioGroup, &other)),
        "radioGroupTabs[0].value"
    );
    let none_selected = TabInput {
        value: s("a"),
        ..group(vec![radio("10", "a", false), radio("30", "b", false)])
    };
    assert_eq!(
        path(check(TabType::RadioGroup, &none_selected)),
        "radioGroupTabs[0].value"
    );
}

#[test]
fn radio_group_needs_document() {
    let anchored_radio = |text: &str| RadioInput {
        anchor: AnchorInput {
            text: s(text),
            ..AnchorInput::default()
        },
        ..RadioInput::default()
    };
    let radios = || vec![anchored_radio("R1"), anchored_radio("R2")];
    let without = TabInput {
        group_name: s("G"),
        radios: radios(),
        ..TabInput::default()
    };
    assert_eq!(
        path(check(TabType::RadioGroup, &without)),
        "radioGroupTabs[0].documentId"
    );
    let fixed_without = TabInput {
        document_id: None,
        ..group(vec![radio("10", "a", false)])
    };
    assert!(matches!(
        check(TabType::RadioGroup, &fixed_without),
        Err(TabError::Invalid { .. })
    ));

    let with = TabInput {
        document_id: s("2"),
        ..without
    };
    let g = check(TabType::RadioGroup, &with).expect("group");
    assert_eq!(g.props.radios.len(), 2);
    for r in &g.props.radios {
        match &r.placement {
            Placement::Anchor(spec) => assert_eq!(spec.only_document, Some(2)),
            other => panic!("expected an anchor, got {other:?}"),
        }
    }

    let tab = check(TabType::Text, &anchored("A")).expect("anchor tab");
    assert_eq!(anchor_of(&tab).only_document, None);
}

#[test]
fn anchor_units_and_alignment_parsed() {
    let with = |units: Option<&str>, alignment: Option<&str>| TabInput {
        anchor: AnchorInput {
            text: s("A"),
            units: units.map(str::to_owned),
            horizontal_alignment: alignment.map(str::to_owned),
            ..AnchorInput::default()
        },
        ..TabInput::default()
    };
    let units = |u: Option<&str>| {
        let tab = check(TabType::Text, &with(u, None)).expect("units");
        anchor_of(&tab).units
    };
    assert_eq!(units(Some("INCHES")), Units::Inches);
    assert_eq!(units(Some("mms")), Units::Mms);
    assert_eq!(units(None), Units::Pixels);
    assert_eq!(
        path(check(TabType::Text, &with(Some("feet"), None))),
        "textTabs[0].anchorUnits"
    );

    let right = check(TabType::Text, &with(None, Some("right"))).expect("right");
    assert_eq!(anchor_of(&right).alignment, Alignment::Right);
    let left = check(TabType::Text, &with(None, None)).expect("left");
    assert_eq!(anchor_of(&left).alignment, Alignment::Left);
}

#[test]
fn unknown_document() {
    let input = TabInput {
        document_id: s("9"),
        ..fixed()
    };
    assert_eq!(
        check(TabType::Text, &input),
        Err(TabError::UnknownDocument(9))
    );
}

#[test]
fn anchor_document_id_checked() {
    let with = |doc: &str| TabInput {
        document_id: s(doc),
        ..anchored("A")
    };
    assert_eq!(
        check(TabType::Text, &with("9")),
        Err(TabError::UnknownDocument(9))
    );
    let tab = check(TabType::Text, &with("2")).expect("known document");
    assert_eq!(anchor_of(&tab).only_document, None);
}

#[test]
fn off_page_with_known_pages() {
    let letter = |doc: u32| {
        (doc == 1).then(|| {
            vec![PageBox {
                number: 1,
                width: 612.0,
                height: 792.0,
                rotation: 0,
            }]
        })
    };
    let known = TabContext {
        pages: Some(&letter),
        ..ctx()
    };
    let at = |page: &str, x: &str, y: &str| TabInput {
        page_number: s(page),
        x_position: s(x),
        y_position: s(y),
        ..fixed()
    };
    let corner = at("1", "611", "791");
    let off = at("1", "612", "10");
    let page_two = at("2", "10", "10");

    assert!(check_tab(TabType::Text, &corner, &known).is_ok());
    assert_eq!(
        path(check_tab(TabType::Text, &off, &known)),
        "textTabs[0].xPosition"
    );
    assert_eq!(
        path(check_tab(TabType::Text, &page_two, &known)),
        "textTabs[0].pageNumber"
    );

    assert!(check(TabType::Text, &off).is_ok());
    assert!(check(TabType::Text, &page_two).is_ok());
}

#[test]
fn sizes_checked() {
    let width = |w: &str| TabInput {
        width: s(w),
        ..fixed()
    };
    for w in ["0", "10001"] {
        assert_eq!(
            path(check(TabType::Text, &width(w))),
            "textTabs[0].width",
            "{w}"
        );
    }
    for w in ["1", "10000"] {
        assert!(check(TabType::Text, &width(w)).is_ok(), "{w}");
    }

    let scale = |v: &str| TabInput {
        scale_value: s(v),
        ..fixed()
    };
    for v in ["0.49", "2.01"] {
        assert_eq!(
            path(check(TabType::SignHere, &scale(v))),
            "signHereTabs[0].scaleValue",
            "{v}"
        );
    }
    for v in ["0.5", "2.0"] {
        assert!(check(TabType::SignHere, &scale(v)).is_ok(), "{v}");
    }
}

#[test]
fn limits_at_their_edge() {
    let label = |n: usize| TabInput {
        tab_label: Some("é".repeat(n)),
        ..fixed()
    };
    assert!(check(TabType::Text, &label(500)).is_ok());
    assert_eq!(
        path(check(TabType::Text, &label(501))),
        "textTabs[0].tabLabel"
    );

    let value = |v: String| TabInput {
        value: Some(v),
        ..fixed()
    };
    let full = "é".repeat(2000);
    assert_eq!(full.len(), 4000);
    assert!(check(TabType::Text, &value(full.clone())).is_ok());
    assert_eq!(
        path(check(TabType::Text, &value(format!("{full}a")))),
        "textTabs[0].value"
    );

    let list = |n: usize| TabInput {
        list_items: (0..n).map(|i| item("t", &i.to_string(), false)).collect(),
        ..fixed()
    };
    assert!(check(TabType::List, &list(1000)).is_ok());
    assert_eq!(
        path(check(TabType::List, &list(1001))),
        "listTabs[0].listItems"
    );
    let radios = |n: usize| group((0..n).map(|i| radio("10", &i.to_string(), false)).collect());
    assert!(check(TabType::RadioGroup, &radios(1000)).is_ok());
    assert_eq!(
        path(check(TabType::RadioGroup, &radios(1001))),
        "radioGroupTabs[0].radios"
    );

    let two_items = TabInput {
        list_items: vec![item("A", "a", true), item("B", "b", true)],
        ..fixed()
    };
    assert_eq!(
        path(check(TabType::List, &two_items)),
        "listTabs[0].listItems"
    );
    let two_radios = group(vec![radio("10", "a", true), radio("30", "b", true)]);
    assert_eq!(
        path(check(TabType::RadioGroup, &two_radios)),
        "radioGroupTabs[0].radios"
    );
}

#[test]
fn font_and_size_listed() {
    // The spec file's lists, written out here.
    let sizes = [
        "Size7", "Size8", "Size9", "Size10", "Size11", "Size12", "Size14", "Size16", "Size18",
        "Size20", "Size22", "Size24", "Size26", "Size28", "Size36", "Size48", "Size72",
    ];
    let fonts = [
        "Default",
        "Arial",
        "ArialNarrow",
        "Calibri",
        "CourierNew",
        "Garamond",
        "Georgia",
        "Helvetica",
        "LucidaConsole",
        "MSGothic",
        "MSMincho",
        "OCR-A",
        "Tahoma",
        "TimesNewRoman",
        "Trebuchet",
        "Verdana",
    ];
    assert_eq!(FontSize::ALL.len(), sizes.len());
    let with_size = |v: &str| TabInput {
        font_size: s(v),
        ..fixed()
    };
    let with_font = |v: &str| TabInput {
        font: s(v),
        ..fixed()
    };
    for v in sizes {
        assert!(check(TabType::Text, &with_size(v)).is_ok(), "{v}");
    }
    for v in ["Size13", "12"] {
        assert_eq!(
            path(check(TabType::Text, &with_size(v))),
            "textTabs[0].fontSize",
            "{v}"
        );
    }
    for v in fonts {
        assert!(check(TabType::Text, &with_font(v)).is_ok(), "{v}");
    }
    assert_eq!(
        path(check(TabType::Text, &with_font("Comic"))),
        "textTabs[0].font"
    );

    // Any ASCII case is accepted and stored as the spec file names it.
    for v in ["size12", "SIZE12"] {
        let tab = check(TabType::Text, &with_size(v)).expect(v);
        assert_eq!(tab.props.font_size, Some(FontSize::Size12), "{v}");
    }
    for v in ["arialnarrow", "ARIALNARROW", "ocr-a"] {
        let tab = check(TabType::Text, &with_font(v)).expect(v);
        let canonical = if v.eq_ignore_ascii_case("ocr-a") {
            "OCR-A"
        } else {
            "ArialNarrow"
        };
        assert_eq!(tab.props.font.as_deref(), Some(canonical), "{v}");
    }
}

#[test]
fn values_by_type() {
    let value = |v: &str| TabInput {
        value: s(v),
        ..fixed()
    };
    for v in ["12", "-3.5", "0.25"] {
        let tab = check(TabType::Number, &value(v)).expect(v);
        assert_eq!(tab.value, v);
    }
    for v in ["1e3", "+1", "1,000", ".5", "5."] {
        assert_eq!(
            path(check(TabType::Number, &value(v))),
            "numberTabs[0].value",
            "{v}"
        );
    }

    // `emailTabs` uses the rule recipients use.
    assert!(email_is_valid("a@b.example"));
    assert!(!email_is_valid("a@b"));
    assert!(check(TabType::Email, &value("a@b.example")).is_ok());
    assert_eq!(
        path(check(TabType::Email, &value("a@b"))),
        "emailTabs[0].value"
    );

    for t in NOT_SETTABLE {
        let tab = check(t, &value("V")).expect("not settable");
        assert_eq!(tab.value, "", "{t:?}");
        assert!(!t.value_settable(), "{t:?}");
    }

    let list = TabInput {
        value: s("x"),
        list_items: vec![item("A", "a", false), item("B", "b", true)],
        ..fixed()
    };
    assert_eq!(check(TabType::List, &list).expect("list").value, "b");
}

#[test]
fn value_check_agrees_with_check_tab() {
    let full = "é".repeat(2000);
    let over = format!("{full}a");
    let values = [
        "12",
        "-3.5",
        "0.25",
        "1e3",
        "+1",
        "1,000",
        ".5",
        "5.",
        "a@b.example",
        "a@b",
        full.as_str(),
        over.as_str(),
    ];
    for t in [
        TabType::Text,
        TabType::Number,
        TabType::Email,
        TabType::Date,
        TabType::Note,
    ] {
        for v in values {
            let input = TabInput {
                value: s(v),
                ..fixed()
            };
            assert_eq!(
                value_check(t, v),
                check(t, &input).is_ok(),
                "{t:?} len {}",
                v.len()
            );
        }
    }
}

#[test]
fn recipient_id_must_match() {
    let with = |id: Option<&str>| TabInput {
        recipient_id: id.map(str::to_owned),
        ..fixed()
    };
    assert_eq!(
        path(check(TabType::Text, &with(Some("2")))),
        "textTabs[0].recipientId"
    );
    assert!(check(TabType::Text, &with(Some("1"))).is_ok());
    assert!(check(TabType::Text, &with(None)).is_ok());
}

#[test]
fn locked_empty_allowed() {
    let input = TabInput {
        locked: s("true"),
        value: s(""),
        ..fixed()
    };
    let tab = check(TabType::Text, &input).expect("locked");
    assert_eq!(tab.locked, Some(true));
    assert_eq!(tab.value, "");
}

#[test]
fn tab_label_defaults_to_type() {
    let tab = check(TabType::DateSigned, &fixed()).expect("dateSigned");
    assert_eq!(tab.label, "dateSigned");
}

#[test]
fn name_tooltip_and_scale_kept() {
    let named = TabInput {
        name: s("N"),
        tooltip: s("T"),
        ..fixed()
    };
    for t in [TabType::Text, TabType::SignHere] {
        let tab = check(t, &named).expect("named");
        assert_eq!(tab.props.name, "N", "{t:?}");
        assert_eq!(tab.props.tooltip, "T", "{t:?}");
        let plain = check(t, &fixed()).expect("plain");
        assert_eq!(plain.props.name, "", "{t:?}");
        assert_eq!(plain.props.tooltip, "", "{t:?}");
    }

    let scaled = TabInput {
        scale_value: s("1.5"),
        ..fixed()
    };
    let sign = check(TabType::SignHere, &scaled).expect("signHere");
    assert_eq!(sign.props.scale_value, Some(1.5));
    assert_eq!((sign.width, sign.height), (Some(210), Some(60)));
    let initial = check(TabType::InitialHere, &scaled).expect("initialHere");
    assert_eq!(initial.props.scale_value, Some(1.5));
    let text = check(TabType::Text, &scaled).expect("text");
    assert_eq!(text.props.scale_value, None);
}

#[test]
fn round_px_half_away() {
    assert_eq!(round_px(0.5), 1);
    assert_eq!(round_px(-0.5), -1);
    assert_eq!(round_px(2.4999), 2);
    assert_eq!(round_px(2.5), 3);
}

#[test]
fn tab_input_debug_hides_values() {
    let input = TabInput {
        value: s("MARKER-1"),
        tab_label: s("MARKER-1"),
        anchor: AnchorInput {
            text: s("MARKER-1"),
            ..AnchorInput::default()
        },
        ..fixed()
    };
    let shown = format!("{input:?}");
    assert!(!shown.contains("MARKER-1"), "{shown}");
    assert!(shown.contains("len(8)"), "{shown}");
}

#[test]
fn tab_debug_hides_values() {
    let input = TabInput {
        value: s("MARKER-2"),
        tab_label: s("MARKER-2"),
        name: s("MARKER-2"),
        tooltip: s("MARKER-2"),
        anchor: AnchorInput {
            text: s("MARKER-2"),
            ..AnchorInput::default()
        },
        ..TabInput::default()
    };
    let tab = check(TabType::Text, &input).expect("tab");
    let shown = format!("{tab:?}");
    assert!(!shown.contains("MARKER-2"), "{shown}");
    assert!(shown.contains("len(8)"), "{shown}");
}

#[test]
fn anchor_spec_debug_hides_text() {
    let tab = check(TabType::Text, &anchored("MARKER-3")).expect("tab");
    let shown = format!("{:?}", anchor_of(&tab));
    assert!(!shown.contains("MARKER-3"), "{shown}");
    assert!(shown.contains("len(8)"), "{shown}");
}

#[test]
fn tab_props_debug_hides_values() {
    let props = TabProps {
        name: "MARKER-4".to_owned(),
        tooltip: "MARKER-5".to_owned(),
        group_name: "MARKER-6".to_owned(),
        radios: vec![Radio {
            tab_id: TabId::new(),
            placement: Placement::Fixed {
                document_id: 1,
                page: 1,
                x: 10,
                y: 10,
            },
            width: 12,
            height: 12,
            value: "MARKER-7".to_owned(),
            selected: true,
            locked: None,
            required: None,
        }],
        list_items: vec![ListItem {
            text: "MARKER-8".to_owned(),
            value: "MARKER-9".to_owned(),
            selected: false,
        }],
        ..TabProps::default()
    };
    let shown = format!("{props:?}");
    assert!(!shown.contains("MARKER-"), "{shown}");
    assert!(shown.contains("len(8)"), "{shown}");

    let with_amount = TabProps {
        numerical: Some(numerical::Numerical {
            value: Some(numerical::Amount(42_424_242)),
            min: numerical::MIN_AMOUNT,
            max: numerical::MAX_AMOUNT,
            validation_type: numerical::ValidationType::Number,
            policy: numerical::LocalePolicy::default(),
            currency_code: "USD",
            positive_format: "CSym_1_Comma_234_Comma_567_Period_89",
            negative_format: "OPar_CSym_1_Comma_234_Comma_567_Period_89_CPar",
        }),
        ..TabProps::default()
    };
    let shown = format!("{with_amount:?}");
    assert!(!shown.contains("424242"), "{shown}");
}

#[test]
fn types_and_lists() {
    assert_eq!(TabType::ALL.len(), 18);
    for t in TabType::ALL {
        assert_eq!(TabType::from_list_name(t.list_name()), Some(t));
        assert!(t.list_name().starts_with(t.type_name()), "{t:?}");
    }
    assert_eq!(TabType::from_list_name("approveTabs"), None);
    assert_eq!(
        TabType::ALL.iter().filter(|t| !t.value_settable()).count(),
        9
    );
}
