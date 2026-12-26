use serde_json::json;
use signxline_fonts::Fonts;
use signxline_templates::{Values, parse, render};
use time::OffsetDateTime;

#[test]
fn fixed_tabs_by_role() {
    let cases = [
        ("sign", "signHereTabs", 140, 40, None, None),
        ("initial", "initialHereTabs", 56, 40, None, None),
        ("date", "dateSignedTabs", 120, 17, None, None),
        ("name", "fullNameTabs", 120, 17, None, None),
        ("email", "emailAddressTabs", 120, 17, None, None),
        ("text", "textTabs", 190, 17, Some("Reference"), Some(true)),
        ("title", "titleTabs", 120, 17, Some("Position"), Some(false)),
        ("company", "companyTabs", 120, 17, None, Some(true)),
        (
            "checkbox",
            "checkboxTabs",
            12,
            12,
            Some("Agree?"),
            Some(false),
        ),
    ];
    let content: Vec<_> = cases
        .iter()
        .map(|&(kind, _, _, _, label, _)| {
            let mut attrs = json!({"id":kind,"role":if kind=="sign" {"a"} else {"b"},"kind":kind});
            if let Some(question) = label {
                attrs["label"] = json!(question);
            }
            if kind == "title" {
                attrs["required"] = json!(false);
            }
            if kind == "text" {
                attrs["width"] = json!(190);
            }
            json!({"type":"paragraph","content":[{"type":"spot","attrs":attrs}]})
        })
        .collect();
    let input = json!({"format":"signxline-template","version":1,"title":"Test","language":"en","page":{"size":"letter"},
    "roles":[{"id":"a","name":"A"},{"id":"b","name":"B"}],"variables":[],"body":{"type":"doc","content":content}});
    let filled = parse(input.to_string().as_bytes())
        .unwrap()
        .fill(&Values::new())
        .unwrap();
    let r = render(
        &filled,
        &Fonts::load(None).unwrap(),
        OffsetDateTime::UNIX_EPOCH,
    )
    .unwrap();
    let tabs = r.tabs("7");
    let wire = r.tabs_json("7");
    assert_eq!((tabs.len(), tabs["a"].len(), tabs["b"].len()), (2, 1, 8));
    assert_eq!(r.spots.len(), cases.len());
    for (spot, (id, list, w, h, label, required)) in r.spots.iter().zip(cases) {
        let role = if id == "sign" { "a" } else { "b" };
        let (kind, t) = tabs[role]
            .iter()
            .find(|(_, t)| t.tab_label.as_deref() == Some(id))
            .unwrap();
        assert_eq!(kind.list_name(), list);
        assert_eq!((spot.width, spot.height), (w, h));
        assert_eq!(t.tooltip.as_deref(), label);
        assert_eq!(t.required, required.map(|v| v.to_string()));
        assert!(t.tab_id.is_none() && t.value.is_none() && t.anchor.text.is_none());
        let mut expected = json!({"documentId":"7","pageNumber":"1","xPosition":spot.x.to_string(),"yPosition":spot.y.to_string(),"tabLabel":id});
        if id == "sign" {
            expected["scaleValue"] = json!("1");
            assert!(t.width.is_none() && t.height.is_none());
        } else {
            expected["width"] = json!(w.to_string());
            expected["height"] = json!(h.to_string());
        }
        if let Some(v) = label {
            expected["tooltip"] = json!(v);
        }
        if let Some(v) = required {
            expected["required"] = json!(v.to_string());
        }
        assert_eq!(wire[role][list], json!([expected]));
    }
}
