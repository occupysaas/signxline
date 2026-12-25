//! Placeholder wording for maintainer review before 1.0.
use crate::{Facts, Identification, Signature, recorded};
use signxline_fonts::Fonts;
pub const TITLE: &str = "Certificate of completion";
pub const WARNING: &str = "Not completed";
pub fn running(page: usize) -> String {
    format!("signxline    /    Page {page}")
}
pub enum Block<'a> {
    Heading(String),
    Row(&'static str, String),
    Image(&'a Signature, String),
    Note(&'static str),
}
pub(crate) fn hash(bytes: &[u8; 32]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(64);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}
pub fn content<'a>(a: &'a Facts, fonts: &Fonts) -> Vec<Block<'a>> {
    use Block::*;
    let mut v = vec![
        Heading("Envelope".into()),
        Row("Reference", a.envelope_id.clone()),
        Row("Subject", a.subject.clone()),
        Row("Sender", a.sender.clone()),
        Row("Account", a.account.clone()),
        Row("Status", a.status.clone()),
    ];
    for t in &a.times {
        v.push(Row("Event", t.clone()));
    }
    v.push(Row("Audit SHA-256", hash(&a.audit_hash)));
    if a.completed {
        v.push(Note("The seal confirms that this server made the file for the account shown above and that the file has stayed intact. It is not a personal signature by anyone listed here."));
    }
    for (i, d) in a.documents.iter().enumerate() {
        v.extend([
            Heading(format!("Document {}", i + 1)),
            Row("File", d.name.clone()),
            Row("Pages", d.pages.to_string()),
            Row("Original SHA-256", hash(&d.original)),
            Row(
                "Sealed SHA-256",
                d.sealed
                    .as_ref()
                    .map(hash)
                    .unwrap_or_else(|| "Unsealed".into()),
            ),
            Row("Embedded files omitted", d.omitted.to_string()),
        ]);
    }
    for (i, r) in a.recipients.iter().enumerate() {
        v.extend([
            Heading(format!("Recipient {}", i + 1)),
            Row("Name", r.name.clone()),
            Row("Email", r.email.clone()),
            Row("Role", r.role.clone()),
        ]);
        for id in &r.identification {
            v.push(Row(
                "Identification",
                match id {
                    Identification::EmailLink => "Email link".into(),
                    Identification::AccessCode => "Access code".into(),
                    Identification::Application(s) => {
                        format!("Sender application reported {}", recorded(s, fonts))
                    }
                },
            ));
        }
        for ip in &r.addresses {
            v.push(Row("IP address", ip.clone()));
        }
        v.extend([
            Row("Browser", recorded(&r.browser, fonts)),
            Row("Disclosure", r.disclosure.clone()),
        ]);
        for t in &r.times {
            v.push(Row("Event", t.clone()));
        }
        if let Some(s) = &r.signature {
            v.push(Image(s, format!("Signature of {}", r.name)));
        }
    }
    v
}
pub const SIGNATURE: &str = "Signature";
