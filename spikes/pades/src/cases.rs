//! The test files of `tests/validators/run-table.sh` (Plan 1.6, task 1).

use crate::authority::{Authority, LIST_AGE};
use crate::{SealKey, Timestamper, seal_with};
use sha2::{Digest, Sha256};
use std::path::Path;
use time::Duration;

const SPACE: usize = 16_384;

const XMP: &str = r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>
<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
<rdf:Description rdf:about="" xmlns:pdfaid="http://www.aiim.org/pdfa/ns/id/">
<pdfaid:part>2</pdfaid:part><pdfaid:conformance>B</pdfaid:conformance>
</rdf:Description></rdf:RDF></x:xmpmeta>
<?xpacket end="w"?>"#;

/// The line in the page of [`pdf`]. It is never painted, so the page is blank.
const PAGE: &str = "0 0 m 100 100 l n";

/// A PDF of one page. With `pdfa` it is PDF/A-2b, else its metadata is missing.
fn pdf(pdfa: bool) -> Vec<u8> {
    let metadata = if pdfa { " /Metadata 5 0 R" } else { "" };
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R{metadata} >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Resources << >> /Contents 4 0 R >>"
            .into(),
        format!("<< /Length {} >>\nstream\n{PAGE}\nendstream", PAGE.len()),
    ];
    if pdfa {
        let xmp = format!(
            "<< /Type /Metadata /Subtype /XML /Length {} >>\nstream\n{XMP}\nendstream",
            XMP.len()
        );
        objects.push(xmp);
    }
    // The comment of four high bytes marks the file as binary.
    let mut out = b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec();
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (i, object) in objects.iter().enumerate() {
        xref += &format!("{:010} 00000 n \n", out.len());
        out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
    }
    let start = out.len();
    let id = "0123456789ABCDEF0123456789ABCDEF";
    out.extend(xref.bytes());
    out.extend(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R /ID [<{id}> <{id}>] >>\nstartxref\n{start}\n%%EOF\n",
            objects.len() + 1
        )
        .bytes(),
    );
    out
}

/// Write one case for each row of the table: `<dir>/<case>/file.pdf`, and in
/// `trust/` and `crl/` what the validators are given with it.
pub fn write_all(dir: &Path) -> std::io::Result<()> {
    let authority = Authority::new("signxline spike authority");
    let tsa_authority = Authority::new("signxline spike timestamp root");
    let foreign = Authority::new("signxline spike foreign authority");
    let key = authority.issue_seal("signxline spike seal");
    let foreign_key = foreign.issue_seal("signxline spike foreign seal");
    let tsa = tsa_authority.issue_tsa("signxline spike timestamps");

    // Every case trusts both authorities and has both lists. The foreign
    // authority's list is there too, so that only the missing trust is wrong.
    let write = |case: &str, pdf: &[u8], revoked: &[&SealKey]| -> std::io::Result<()> {
        let dir = dir.join(case);
        std::fs::create_dir_all(dir.join("trust"))?;
        std::fs::create_dir_all(dir.join("crl"))?;
        std::fs::write(dir.join("file.pdf"), pdf)?;
        std::fs::write(dir.join("trust/seal.pem"), &authority.cert_pem)?;
        std::fs::write(dir.join("trust/tsa.pem"), &tsa_authority.cert_pem)?;
        std::fs::write(dir.join("crl/seal.crl"), authority.crl(revoked, LIST_AGE))?;
        std::fs::write(dir.join("crl/tsa.crl"), tsa_authority.crl(&[], LIST_AGE))?;
        std::fs::write(dir.join("crl/foreign.crl"), foreign.crl(&[], LIST_AGE))
    };
    let seal = |key: &SealKey, stamp: Option<Timestamper>| {
        seal_with(&pdf(true), key, SPACE, stamp).expect("seal")
    };

    let sealed = seal(&key, None);
    write("sealed", &sealed, &[])?;
    write("revoked", &sealed, &[&key])?;
    write("no-list", &sealed, &[])?;
    std::fs::remove_file(dir.join("no-list/crl/seal.crl"))?;
    let write_list = |case: &str, authority: &Authority, age: Duration| {
        write(case, &sealed, &[])?;
        std::fs::write(dir.join(case).join("crl/seal.crl"), authority.crl(&[], age))
    };
    write_list("old-list", &authority, Duration::hours(2))?;
    write_list("future-list", &authority, -Duration::HOUR)?;

    // The list ended ten days ago, long after the certificates started.
    let old = Authority::with_age("signxline spike old authority", Duration::days(50));
    let sealed_by_old = seal(&old.issue_seal("signxline spike old seal"), None);
    write("expired-list", &sealed_by_old, &[])?;
    let expired = dir.join("expired-list");
    std::fs::write(expired.join("trust/seal.pem"), &old.cert_pem)?;
    std::fs::write(
        expired.join("crl/seal.crl"),
        old.crl(&[], Duration::days(40)),
    )?;
    write("foreign", &seal(&foreign_key, None), &[])?;
    write(
        "timestamped",
        &seal(&key, Some(&|value| tsa.stamp(&Sha256::digest(value)))),
        &[],
    )?;
    write(
        "wrong-timestamp",
        &seal(
            &key,
            Some(&|_| tsa.stamp(&Sha256::digest(b"something else"))),
        ),
        &[],
    )?;

    // Another digit in the page: the file still parses.
    let mut changed = sealed;
    let at = changed
        .windows(PAGE.len())
        .position(|w| w == PAGE.as_bytes())
        .expect("the page");
    changed[at] = b'1';
    write("changed", &changed, &[])?;

    write("not-pdfa", &pdf(false), &[])
}
