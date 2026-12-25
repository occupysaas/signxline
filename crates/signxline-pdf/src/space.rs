//! The direct signature values in the one layout our writer emits.
use crate::{
    Document, PdfError,
    document::guarded,
    rewrite::{add, damaged, require},
};
use PdfError::CannotRewrite as Bad;
use lopdf::{Object, ObjectId, StringFormat, dictionary, xref::XrefEntry};
use std::ops::Range;
use time::{OffsetDateTime, UtcOffset};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Space {
    /// The hex string including angle brackets.
    pub contents: Range<usize>,
    /// The complete array including square brackets.
    pub byte_range: Range<usize>,
}

impl Document {
    pub fn with_space(
        &self,
        size: usize,
        at: OffsetDateTime,
    ) -> Result<(Vec<u8>, Space), PdfError> {
        guarded(|| {
            require((1..=128 * 1024).contains(&size))?;
            let pdf = self.read()?;
            let root = pdf.xref().root_id();
            let rules = crate::active::Rules::new(
                pdf.xref()
                    .get::<hayro_syntax::object::Dict<'_>>(root)
                    .as_ref(),
            );
            require(
                pdf.objects()
                    .into_iter()
                    .all(|obj| !crate::flatten::acts(&rules, obj)),
            )?;
            rules.check()?;
            let mut file = lopdf::Document::load_mem(self.data.as_ref()).map_err(damaged)?;
            require(!file.catalog().map_err(damaged)?.has(b"AcroForm"))?;
            let page = file.page_iter().next().ok_or(Bad)?;
            let at = at.to_offset(UtcOffset::UTC);
            require((1..=9999).contains(&at.year()))?;
            let date = format!(
                "D:{:04}{:02}{:02}{:02}{:02}{:02}Z",
                at.year(),
                at.month() as u8,
                at.day(),
                at.hour(),
                at.minute(),
                at.second()
            );
            let sig = add(
                &mut file,
                dictionary! {
                "Type"=>"Sig","Filter"=>"Adobe.PPKLite","SubFilter"=>"ETSI.CAdES.detached","M"=>Object::string_literal(date),
                "ByteRange"=>vec![0.into(),1000000000.into(),1000000000.into(),1000000000.into()],
                "Contents"=>Object::String(vec![0;size],StringFormat::Hexadecimal)
                },
            )?;
            let field = add(
                &mut file,
                dictionary! {
                "Type"=>"Annot","Subtype"=>"Widget","FT"=>"Sig","T"=>Object::string_literal("Seal"),
                "Rect"=>vec![0.into();4],"F"=>132,"V"=>sig,"P"=>page
                },
            )?;
            let first = file.get_dictionary(page).map_err(damaged)?;
            let mut list = if first.has(b"Annots") {
                first
                    .get_deref(b"Annots", &file)
                    .and_then(Object::as_array)
                    .map_err(damaged)?
                    .clone()
            } else {
                vec![]
            };
            list.push(field.into());
            file.get_dictionary_mut(page)
                .map_err(damaged)?
                .set("Annots", list);
            file.catalog_mut().map_err(damaged)?.set(
                "AcroForm",
                dictionary! {"Fields"=>vec![field.into()],"SigFlags"=>3},
            );
            let mut bytes = vec![];
            file.save_to(&mut bytes).map_err(|_| Bad)?;
            let saved = lopdf::Document::load_mem(&bytes).map_err(damaged)?;
            let space = locate(&saved, sig, &bytes, size)?;
            let range = space.array(bytes.len());
            require(range.len() == space.byte_range.len())?;
            bytes[space.byte_range.clone()].copy_from_slice(range.as_bytes());
            Ok((bytes, space))
        })
    }

    pub fn find_space(&self) -> Result<Space, PdfError> {
        guarded(|| {
            let bytes: &[u8] = self.data.as_ref();
            let file = lopdf::Document::load_mem(bytes).map_err(damaged)?;
            let form = file
                .catalog()
                .and_then(|c| c.get(b"AcroForm"))
                .and_then(Object::as_dict)
                .map_err(damaged)?;
            require(
                form.get(b"SigFlags")
                    .and_then(Object::as_i64)
                    .map_err(damaged)?
                    == 3,
            )?;
            let fields = form
                .get(b"Fields")
                .and_then(Object::as_array)
                .map_err(damaged)?;
            let [Object::Reference(id)] = fields.as_slice() else {
                return Err(Bad);
            };
            let field = file.get_dictionary(*id).map_err(damaged)?;
            require(
                field
                    .get(b"FT")
                    .and_then(Object::as_name)
                    .map_err(damaged)?
                    == b"Sig"
                    && !field.has(b"Kids")
                    && !field.has(b"Parent"),
            )?;
            let page = file.page_iter().next().ok_or(Bad)?;
            require(
                field.get(b"F").and_then(Object::as_i64).map_err(damaged)? == 132
                    && field
                        .get(b"P")
                        .and_then(Object::as_reference)
                        .map_err(damaged)?
                        == page
                    && field
                        .get(b"Subtype")
                        .and_then(Object::as_name)
                        .map_err(damaged)?
                        == b"Widget",
            )?;
            let rect = field
                .get(b"Rect")
                .and_then(Object::as_array)
                .map_err(damaged)?;
            require(rect.len() == 4 && rect.iter().all(|v| matches!(v, Object::Integer(0))))?;
            let annots = file
                .get_dictionary(page)
                .and_then(|d| d.get(b"Annots"))
                .and_then(Object::as_array)
                .map_err(damaged)?;
            require(
                annots
                    .iter()
                    .filter(|v| v.as_reference().ok() == Some(*id))
                    .count()
                    == 1,
            )?;
            let sig = field
                .get(b"V")
                .and_then(Object::as_reference)
                .map_err(damaged)?;
            let dict = file.get_dictionary(sig).map_err(damaged)?;
            let Object::String(zero, StringFormat::Hexadecimal) =
                dict.get(b"Contents").map_err(damaged)?
            else {
                return Err(Bad);
            };
            let space = locate(&file, sig, bytes, zero.len())?;
            require(bytes[space.byte_range.clone()] == *space.array(bytes.len()).as_bytes())?;
            Ok(space)
        })
    }
}

impl Space {
    fn array(&self, len: usize) -> String {
        format!(
            "[0 {:10} {:10} {:10}]",
            self.contents.start,
            self.contents.end,
            len - self.contents.end
        )
    }
}

// Anchor at the effective object's xref entry. Neither a stream nor an old
// revision with identical zeros can supply the offsets.
fn locate(
    file: &lopdf::Document,
    id: ObjectId,
    bytes: &[u8],
    size: usize,
) -> Result<Space, PdfError> {
    require((1..=128 * 1024).contains(&size))?;
    let Some(XrefEntry::Normal { offset, generation }) = file.reference_table.get(id.0) else {
        return Err(Bad);
    };
    require(*generation == id.1)?;
    let offset = *offset as usize;
    let head = format!(
        "{} {} obj\n<</Type/Sig/Filter/Adobe.PPKLite/SubFilter/ETSI.CAdES.detached/M(D:",
        id.0, id.1
    );
    let tail = bytes
        .get(offset..)
        .and_then(|b| b.strip_prefix(head.as_bytes()))
        .ok_or(Bad)?;
    let date = tail.get(..14).ok_or(Bad)?;
    require(date.iter().all(u8::is_ascii_digit))?;
    let tail = tail[14..].strip_prefix(b"Z)/ByteRange").ok_or(Bad)?;
    let start = bytes.len() - tail.len();
    let byte_range = start..start + 36;
    let tail = tail
        .get(36..)
        .and_then(|b| b.strip_prefix(b"/Contents<"))
        .ok_or(Bad)?;
    let start = bytes.len() - tail.len() - 1;
    require(
        tail.get(..size * 2)
            .is_some_and(|z| z.iter().all(|b| *b == b'0'))
            && tail[size * 2..].starts_with(b">>>"),
    )?;
    Ok(Space {
        contents: start..start + 2 * size + 2,
        byte_range,
    })
}
