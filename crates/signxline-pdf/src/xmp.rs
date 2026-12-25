//! The document's XMP metadata: takes claims of PDF/A and PDF/UA out, and writes in which
//! envelope the document was signed. The rest stays byte by byte.

use std::ops::Range;

use quick_xml::NsReader;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::ResolveResult;

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
/// The claims of PDF/A and of PDF/UA.
const CLAIMS: [&str; 2] = [
    "http://www.aiim.org/pdfa/ns/id/",
    "http://www.aiim.org/pdfua/ns/id/",
];
/// The entries of signxline. It is a name only, and nothing is at this address.
const OWN: &str = "https://github.com/occupysaas/signxline/ns/1.0/";

/// What became of these claims.
#[derive(Debug, PartialEq)]
pub(crate) enum Claim {
    None,
    /// The metadata without it.
    Removed(String),
    /// There may be one, but the metadata can't be read.
    Unreadable,
}

pub(crate) fn without_claim(xmp: &[u8]) -> Claim {
    let text = decode(xmp);
    match text.as_deref().and_then(|text| without(text, &CLAIMS)) {
        Some((_, false)) => Claim::None,
        Some((left, true)) => Claim::Removed(left),
        None => {
            // In any encoding.
            let bytes: Vec<u8> = xmp.iter().copied().filter(|byte| *byte != 0).collect();
            let has = |name: &&str| {
                bytes
                    .windows(name.len())
                    .any(|part| part == name.as_bytes())
            };
            if CLAIMS.iter().any(has) {
                Claim::Unreadable
            } else {
                Claim::None
            }
        }
    }
}

/// The metadata with the envelope in it. One that can't be read is replaced. The ID has
/// printable ASCII characters only.
pub(crate) fn with_envelope(xmp: Option<&[u8]>, id: &str, hash: Option<&[u8; 32]>) -> String {
    let id = id
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let hash = hash.map(|hash| {
        let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
        format!("<signxline:auditHash>{hash}</signxline:auditHash>")
    });
    let entries = format!(
        "<rdf:Description xmlns:rdf=\"{RDF}\" rdf:about=\"\" xmlns:signxline=\"{OWN}\">\
         <signxline:envelopeId>{id}</signxline:envelopeId>{}</rdf:Description>",
        hash.unwrap_or_default()
    );
    let old = xmp.and_then(decode).and_then(|text| {
        let (mut text, _) = without(&text, &[OWN])?;
        let end = end_of_entries(&text)?;
        text.insert_str(end, &entries);
        Some(text)
    });
    old.unwrap_or_else(|| {
        format!(
            "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
             <x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\">{entries}\
             </rdf:RDF></x:xmpmeta>\n<?xpacket end=\"w\"?>"
        )
    })
}

fn decode(xmp: &[u8]) -> Option<String> {
    let wide = |unit: fn([u8; 2]) -> u16| {
        let (units, rest) = xmp.as_chunks::<2>();
        let units: Vec<u16> = units.iter().copied().map(unit).collect();
        String::from_utf16(&units).ok().filter(|_| rest.is_empty())
    };
    match xmp {
        [0xFE, 0xFF, ..] | [0, b'<', ..] => wide(u16::from_be_bytes),
        [0xFF, 0xFE, ..] | [b'<', 0, ..] => wide(u16::from_le_bytes),
        _ => String::from_utf8(xmp.to_vec()).ok(),
    }
}

/// The text without the elements and attributes of these namespaces, and whether there were
/// any. `None` if it isn't XML to its end.
fn without(text: &str, namespaces: &[&str]) -> Option<(String, bool)> {
    let mut reader = NsReader::from_str(text);
    let mut removed: Vec<Range<usize>> = Vec::new();
    loop {
        let start = usize::try_from(reader.buffer_position()).ok()?;
        let (found, event) = reader.read_resolved_event().ok()?;
        let is_removed = is_in(&found, namespaces);
        match event {
            Event::Eof => break,
            Event::Start(element) if is_removed => {
                reader.read_to_end(element.name()).ok()?;
                removed.push(start..usize::try_from(reader.buffer_position()).ok()?);
            }
            Event::Empty(_) if is_removed => {
                removed.push(start..usize::try_from(reader.buffer_position()).ok()?);
            }
            Event::Start(element) | Event::Empty(element) => {
                attributes(&reader, text, &element, namespaces, &mut removed)?;
            }
            _ => {}
        }
    }
    let mut left = String::with_capacity(text.len());
    let mut at = 0;
    for range in &removed {
        left.push_str(text.get(at..range.start)?);
        at = range.end;
    }
    left.push_str(text.get(at..)?);
    Some((left, !removed.is_empty()))
}

fn is_in(found: &ResolveResult<'_>, namespaces: &[&str]) -> bool {
    matches!(found, ResolveResult::Bound(found) if namespaces.iter().any(|name| found.as_ref() == name.as_bytes()))
}

/// Adds the places of the attributes, each from its name to the quote at its end.
fn attributes(
    reader: &NsReader<&[u8]>,
    text: &str,
    element: &BytesStart<'_>,
    namespaces: &[&str],
    removed: &mut Vec<Range<usize>>,
) -> Option<()> {
    let place = |part: &[u8]| (part.as_ptr() as usize).checked_sub(text.as_ptr() as usize);
    for attribute in element.attributes().with_checks(false) {
        let attribute = attribute.ok()?;
        let (found, _) = reader.resolver().resolve_attribute(attribute.key);
        if is_in(&found, namespaces) {
            let start = place(attribute.key.as_ref())?;
            let end = place(&attribute.value)? + attribute.value.len() + 1;
            removed.push(start..end);
        }
    }
    Some(())
}

/// Where the last description of the document ends.
fn end_of_entries(text: &str) -> Option<usize> {
    let mut reader = NsReader::from_str(text);
    let mut end = None;
    loop {
        let start = usize::try_from(reader.buffer_position()).ok()?;
        match reader.read_resolved_event().ok()? {
            (_, Event::Eof) => return end,
            (found, Event::End(element))
                if is_in(&found, &[RDF]) && element.local_name().as_ref() == b"RDF" =>
            {
                end = Some(start);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_claim_is_removed() {
        let [pdfa, _] = CLAIMS;
        let claim =
            format!("<a xmlns:p='{pdfa}' p:part='1' b='2'\np:x=\"3\">t<p:y>z</p:y><p:q/></a>");
        let left = format!("<a xmlns:p='{pdfa}'  b='2'\n>t</a>");
        assert_eq!(
            without_claim(claim.as_bytes()),
            Claim::Removed(left.clone())
        );
        assert_eq!(without_claim(left.as_bytes()), Claim::None);
        // Another namespace with the same prefix.
        assert_eq!(without_claim(b"<a xmlns:p='b' p:part='1'/>"), Claim::None);
        let cut = format!("<a xmlns:p='{pdfa}'><p:part>");
        assert_eq!(without_claim(cut.as_bytes()), Claim::Unreadable);
        assert_eq!(without_claim(b"\xFF\xFF"), Claim::None);
    }

    #[test]
    fn entries_go_to_the_end_of_the_description() {
        let old = format!("<r:RDF xmlns:r='{RDF}'><a/></r:RDF>");
        let new = with_envelope(Some(old.as_bytes()), "1", None);
        assert!(new.starts_with(&format!("<r:RDF xmlns:r='{RDF}'><a/><rdf:Description")));
        assert!(new.ends_with("</rdf:Description></r:RDF>"));
        // Without a place for them, all is written anew.
        for old in ["<a/>".to_owned(), format!("<r:RDF xmlns:r='{RDF}'/>")] {
            let new = with_envelope(Some(old.as_bytes()), "1", None);
            assert!(new.starts_with("<?xpacket begin"), "{new}");
        }
    }
}
