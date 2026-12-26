use serde_json::{Value, json};
use signxline_templates::*;

fn source(kind: &str, fmt: &str) -> Value {
    let mut v: Value = serde_json::from_str(include_str!("files/base.json")).unwrap();
    v["variables"][0]["type"] = json!(kind);
    if !fmt.is_empty() {
        v["variables"][0]["format"] = json!(fmt)
    }
    v
}

fn template(v: &Value) -> Template {
    parse(v.to_string().as_bytes()).unwrap()
}

fn values(s: &str) -> Values {
    Values::from([("v".into(), s.into())])
}

fn text(f: &Filled) -> &str {
    let Block::Paragraph { content, .. } = &f.body[0] else {
        panic!()
    };
    let FilledInline::Text { text, .. } = &content[1] else {
        panic!()
    };
    text
}

#[test]
fn formats() {
    for (kind, fmt, input, expected) in [
        ("date", "YYYY-MM-DD", "2028-02-29", "2028-02-29"),
        ("date", "MM/DD/YYYY", "2028-02-29", "02/29/2028"),
        ("date", "DD/MM/YYYY", "2028-02-29", "29/02/2028"),
        ("date", "DD.MM.YYYY", "2028-02-29", "29.02.2028"),
        ("date", "MMMM D, YYYY", "2028-02-09", "February 9, 2028"),
        ("date", "D MMMM YYYY", "2028-02-09", "9 February 2028"),
        ("number", "plain", "+001.00", "+001.00"),
        ("number", "grouped", "-0.50", "-0.50"),
        ("number", "grouped", "1234567.10", "1,234,567.10"),
        (
            "text",
            "",
            "{{sign: client}} <b>\u{200f}",
            "{{sign: client}} <b>\u{200f}",
        ),
    ] {
        let f = template(&source(kind, fmt)).fill(&values(input)).unwrap();
        assert_eq!(text(&f), expected);
        let mut encoded = serde_json::to_value(&f).unwrap();
        assert_eq!(encoded["version"], 1);
        assert_eq!(
            serde_json::from_value::<Filled>(encoded.clone()).unwrap(),
            f
        );
        encoded["version"] = json!(2);
        assert!(serde_json::from_value::<Filled>(encoded).is_err());
    }
}

#[test]
fn invalid() {
    for (kind, s) in [
        ("date", "2027-02-29"),
        ("date", "0000-01-01"),
        ("number", "1."),
        ("number", "+.2"),
        ("number", "١"),
        ("text", "\n"),
        ("text", "\u{202e}"),
    ] {
        let mut v = source(kind, "");
        let t = template(&v);
        assert!(t.preview(&values(s)).is_err());
        assert!(t.fill(&values(s)).is_err());
        v["variables"][0]["default"] = json!(s);
        assert!(parse(v.to_string().as_bytes()).is_err());
    }
}

#[test]
fn missing() {
    let mut v = source("text", "");
    let t = template(&v);
    assert!(t.fill(&values("")).is_err());
    let d = t.preview(&Values::new()).unwrap();
    assert!(
        matches!(&d.body[0],Block::Paragraph{content,..} if matches!(&content[1],FilledInline::Text{text,..} if text=="[Value]"))
    );
    assert!(
        t.preview(&Values::from([("bad".into(), "a".into())]))
            .is_err()
    );
    v["variables"][0]["required"] = json!(false);
    let f = template(&v).fill(&values("")).unwrap();
    assert!(matches!(&f.body[0],Block::Paragraph{content,..} if content.len()==1));
    v["variables"][0]["default"] = json!("ok");
    assert_eq!(text(&template(&v).fill(&values("")).unwrap()), "ok");
}

#[test]
fn breaks() {
    let mut v = source("multiline", "");
    v["body"]["content"][0]["content"][1]["marks"] = json!([{"type":"bold"}]);
    let f = template(&v).fill(&values("a\r\nb\rc")).unwrap();
    let Block::Paragraph { content, .. } = &f.body[0] else {
        panic!()
    };
    assert_eq!(content.len(), 6);
    assert_eq!(content[2], FilledInline::HardBreak);
    assert_eq!(content[4], FilledInline::HardBreak);
    assert!(matches!(&content[5],FilledInline::Text{marks,..} if marks==&[Mark::Bold]));
}

#[test]
fn limits() {
    let mut v = source("text", "");
    let x = v["body"]["content"][0]["content"][1].clone();
    for (n, ok) in [(209, true), (210, false), (300, false)] {
        v["body"]["content"][0]["content"] = json!(vec![x.clone(); n]);
        let t = template(&v);
        assert_eq!(t.fill(&values(&"x".repeat(10000))).is_ok(), ok);
        assert!(t.preview(&values(&"x".repeat(10001))).is_err())
    }
}

#[test]
fn combined_value_budget_and_choices() {
    let mut v = source("choice", "");
    v["variables"][0]["options"] = json!(["Tea", "Water"]);
    let t = template(&v);
    assert!(t.fill(&values("Other")).is_err());
    assert_eq!(text(&t.fill(&values("Tea")).unwrap()), "Tea");
    let mut v = source("text", "");
    let mut inputs = values("x");
    for i in 0..105 {
        let id = format!("extra{i}");
        v["variables"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":id,"label":"Extra","type":"text"}));
        inputs.insert(id, "a".repeat(10000));
    }
    let t = template(&v);
    assert!(t.preview(&inputs).is_err());
    inputs.insert("extra104".into(), "a".repeat(8575));
    assert!(t.fill(&inputs).is_ok());
}

#[test]
fn invisible_only_values_follow_layout() {
    let t = template(&source("text", ""));
    assert!(t.fill(&values(" \u{200d} ")).is_err());
    assert!(t.fill(&values("a\u{200d}b")).is_ok());
}

#[test]
fn literal_over_budget() {
    let mut v = source("text", "");
    let p = &mut v["body"]["content"][0]["content"];
    let mut nodes = vec![p[1].clone(); 209];
    nodes.push(json!({"type":"text","text":"a".repeat(8000)}));
    *p = json!(nodes);
    let err = template(&v).fill(&values(&"x".repeat(10000))).unwrap_err();
    assert_eq!(err.first[0].place, "/body/content/0/content/209");
}
