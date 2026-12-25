use signxline_certificate::*;
use signxline_fonts::Fonts;
use signxline_pdf::{Document, RenderSize};

fn sample() -> Facts {
    Facts {
        envelope_id: "ENV-4028".into(),
        subject: "Workshop lease".into(),
        sender: "Operations".into(),
        account: "Studio 42".into(),
        status: "completed".into(),
        completed: true,
        issued_at: time::OffsetDateTime::UNIX_EPOCH + time::Duration::days(20700),
        times: vec!["Sent 2026-09-02 11:40 UTC".into()],
        audit_hash: [0xab; 32],
        documents: vec![DocumentFacts {
            name: "Lease.pdf".into(),
            pages: 17,
            original: [0xcd; 32],
            sealed: Some([0xef; 32]),
            omitted: 3,
        }],
        recipients: vec![Recipient {
            name: "<b>Tenant</b>".into(),
            email: "tenant@example.invalid".into(),
            role: "Signer".into(),
            identification: vec![
                Identification::EmailLink,
                Identification::AccessCode,
                Identification::Application("Member login".into()),
            ],
            addresses: vec!["192.0.2.8".into()],
            browser: "Browser/42".into(),
            disclosure: "Accepted revision 7".into(),
            times: vec!["Signed 2026-09-02 12:10 UTC".into()],
            signature: Some(Signature {
                width: 120,
                height: 30,
                rgba: (0..3600)
                    .flat_map(|i| {
                        if ((i / 120) as f32 - 15. + 10. * (i as f32 % 120. / 6.).sin()).abs() < 1.5
                        {
                            [20, 40, 90, 255]
                        } else {
                            [255; 4]
                        }
                    })
                    .collect(),
            }),
        }],
    }
}
fn pages(bytes: Vec<u8>) -> Vec<String> {
    Document::open(bytes)
        .unwrap()
        .text()
        .unwrap()
        .into_iter()
        .map(|p| {
            p.glyphs
                .into_iter()
                .map(|g| {
                    let b = g.bounds;
                    assert!(
                        b.x >= 0. && b.y >= 0. && b.x + b.width <= 596. && b.y + b.height <= 843.
                    );
                    g.text
                })
                .collect()
        })
        .collect()
}
#[test]
fn evidence() {
    let f = Fonts::load(None).unwrap();
    let bytes = render(&sample(), &f).unwrap();
    assert_eq!(bytes, render(&sample(), &f).unwrap());
    let pdf = lopdf::Document::load_mem(&bytes).unwrap();
    let root = pdf.catalog().unwrap();
    assert!(root.has(b"Lang") && root.has(b"StructTreeRoot"));
    let mut tags = vec![];
    for obj in pdf.objects.values() {
        if let Ok(d) = obj.as_dict()
            && let Ok(s) = d.get(b"S").and_then(|s| s.as_name())
        {
            tags.push(s);
            if s == b"Figure" {
                assert!(d.has(b"Alt"));
            }
        }
    }
    for tag in ["H1", "H2", "Table", "TH", "TD", "Figure"] {
        assert!(tags.contains(&tag.as_bytes()), "{tag}");
    }
    let t = pages(bytes).concat();
    for v in [
        "Certificate of completion",
        "ENV-4028",
        "Workshop lease",
        "Operations",
        "Studio 42",
        "completed",
        "11:40 UTC",
        "Lease.pdf",
        "17",
        "3",
        "<b>Tenant</b>",
        "tenant@example.invalid",
        "Signer",
        "Email link",
        "Access code",
        "Member login",
        "192.0.2.8",
        "Browser/42",
        "Accepted revision 7",
        "12:10 UTC",
        "server",
        "signature",
        &"ab".repeat(32),
        &"cd".repeat(32),
        &"ef".repeat(32),
    ] {
        assert!(t.contains(v), "{v}: {t}");
    }
}
#[test]
fn overflow() {
    let mut a = sample();
    a.completed = false;
    a.status = "sent".into();
    a.documents = (0..100)
        .map(|i| DocumentFacts {
            name: format!("File-{i:03}"),
            sealed: None,
            ..a.documents[0].clone()
        })
        .collect();
    a.recipients = (0..60)
        .map(|i| Recipient {
            name: format!("Reader-{i:03}"),
            browser: "W".repeat(256),
            ..a.recipients[0].clone()
        })
        .collect();
    let p = pages(render(&a, &Fonts::load(None).unwrap()).unwrap());
    assert!(p.len() > 1 && p.iter().all(|s| s.contains("Not completed")));
    let t = p.concat();
    for i in 0..100 {
        assert!(t.contains(&format!("File-{i:03}")));
        if i < 60 {
            assert!(t.contains(&format!("Reader-{i:03}")));
        }
    }
}
#[test]
fn recording() {
    let f = Fonts::load(None).unwrap();
    assert_eq!(recorded(&"x".repeat(257), &f), "x".repeat(256));
    assert_eq!(recorded("a🦀", &f), "aU+1F980");
    for _ in 0..32 {
        let s: String = (0..300).map(|_| rand::random::<char>()).collect();
        assert!(!recorded(&s, &f).is_empty());
    }
}
#[test]
fn previews() {
    let mut a = sample();
    a.recipients = vec![a.recipients[0].clone(); 4];
    let doc = Document::open(render(&a, &Fonts::load(None).unwrap()).unwrap()).unwrap();
    for n in 1..=2 {
        let p = doc.render(n, RenderSize::Width(900)).unwrap();
        assert!(p.rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[0] < 100));
        let Ok(path) = std::env::var("CERT_PREVIEW") else {
            continue;
        };
        let mut enc = png::Encoder::new(
            std::fs::File::create(format!("{path}/certificate-{n}.png")).unwrap(),
            p.width,
            p.height,
        );
        enc.set_color(png::ColorType::Rgba);
        enc.write_header()
            .unwrap()
            .write_image_data(&p.rgba)
            .unwrap();
    }
}

#[test]
fn keep_short_entries_together() {
    let mut a = sample();
    a.recipients = vec![a.recipients[0].clone(); 4];
    let p = pages(render(&a, &Fonts::load(None).unwrap()).unwrap());
    for page in p {
        assert_eq!(
            page.matches("Recipient ").count(),
            page.matches("Signature").count()
        );
    }
}

#[test]
fn any_text_of_a_person_can_be_shown() {
    // A failure here would keep an envelope from ever being completed.
    for text in [
        "\u{1f984} Lee",
        "a\u{202e}b",
        "one\ntwo\u{0}",
        "\u{e000}",
        "\u{10ffff}",
        "",
    ] {
        let mut facts = sample();
        for field in [&mut facts.subject, &mut facts.sender, &mut facts.account] {
            *field = text.into();
        }
        facts.documents[0].name = text.into();
        let person = &mut facts.recipients[0];
        for field in [&mut person.name, &mut person.email, &mut person.disclosure] {
            *field = text.into();
        }
        let shown = render(&facts, &Fonts::load(None).unwrap());
        assert!(shown.is_ok(), "{text:?}: {:?}", shown.err());
    }
}
