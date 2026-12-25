//! File exchange. The header lists the parts. Binary frames follow in
//! order: fonts, then each source, its items and its PNGs, then the candidate if any.
use super::protocol::{
    Frame, REQUEST_CAP, TAG_BYTES, TAG_JSON, read_frame_sync, read_frame_tagged, write_frame,
    write_frame_async,
};
use signxline_api::render::{Drawn, FileJob, Meta, Part, PdfFailure, Space};
use signxline_fonts::Fonts;
use signxline_pdf::{Document, RenderSize, merge};
use std::io::{Read, Write};
use time::OffsetDateTime;
use tokio::process::Child;

pub(super) const START: &[u8] = br#"{"file":1}"#;
const CAP: u64 = 256 << 20;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    verify: bool,
    in_progress: bool,
    fonts: usize,
    documents: Vec<bool>,
    meta: Meta,
    seconds: i64,
    space: usize,
}

pub(super) async fn exchange(
    child: &mut Child,
    job: &FileJob,
    candidate: Option<&[u8]>,
) -> Option<Result<(Vec<u8>, Space), PdfFailure>> {
    let mut input = child.stdin.take()?;
    let mut output = child.stdout.take()?;
    use std::borrow::Cow;
    let mut frames: Vec<Cow<'_, [u8]>> = job
        .fonts
        .iter()
        .map(|f| Cow::Borrowed(f.as_slice()))
        .collect();
    let mut parts = vec![];
    for part in &job.parts {
        match part {
            Part::Certificate(pdf) => {
                frames.push(Cow::Borrowed(pdf));
                parts.push(false);
            }
            Part::Document { source, items } => {
                frames.push(Cow::Borrowed(source));
                frames.push(Cow::Owned(serde_json::to_vec(items).ok()?));
                for item in items {
                    if let Drawn::Image { png, .. } = item {
                        frames.push(Cow::Borrowed(png));
                    }
                }
                parts.push(true);
            }
        }
    }
    frames.extend(candidate.map(Cow::Borrowed));
    let header = Header {
        verify: candidate.is_some(),
        in_progress: job.in_progress,
        fonts: job.fonts.len(),
        documents: parts,
        meta: job.meta.clone(),
        seconds: job.at.unix_timestamp(),
        space: job.space,
    };
    let json = serde_json::to_vec(&header).ok()?;
    if json.len() as u64 > REQUEST_CAP || frames.iter().any(|f| f.len() as u64 > CAP) {
        return Some(Err(PdfFailure::TooComplex));
    }
    for body in [START, &json] {
        write_frame_async(&mut input, TAG_JSON, body).await.ok()?;
    }
    let mut sent = true;
    for frame in frames {
        // An earlier part may already have failed. Only accept an
        // explicit refusal and clean exit after a short write.
        if write_frame_async(&mut input, TAG_BYTES, &frame)
            .await
            .is_err()
        {
            sent = false;
            break;
        }
    }
    drop(input);
    let Frame::Json(json) = read_frame_tagged(&mut output, 512, TAG_JSON).await.ok()? else {
        return None;
    };
    if let Ok(failure) = serde_json::from_slice::<PdfFailure>(&json) {
        if tokio::io::AsyncReadExt::read(&mut output, &mut [0])
            .await
            .ok()?
            != 0
            || !child.wait().await.ok()?.success()
        {
            return None;
        }
        return Some(Err(failure));
    }
    if !sent {
        return None;
    }
    let space: Space = serde_json::from_slice(&json).ok()?;
    let bytes = if candidate.is_none() {
        let Frame::Bytes(pdf) = read_frame_tagged(&mut output, CAP, TAG_BYTES).await.ok()? else {
            return None;
        };
        pdf
    } else {
        vec![]
    };
    if job.space == 0 {
        if candidate.is_some()
            || !bytes.starts_with(b"%PDF-")
            || !space.contents.is_empty()
            || !space.byte_range.is_empty()
        {
            return None;
        }
    } else {
        let pdf = candidate.unwrap_or(&bytes);
        let gap = pdf
            .get(space.contents.clone())?
            .strip_prefix(b"<")?
            .strip_suffix(b">")?;
        let expected = format!(
            "[0 {:10} {:10} {:10}]",
            space.contents.start,
            space.contents.end,
            pdf.len() - space.contents.end
        );
        if gap.is_empty()
            || gap.len() != job.space.checked_mul(2)?
            || gap.iter().any(|b| *b != b'0')
            || pdf.get(space.byte_range.clone())? != expected.as_bytes()
        {
            return None;
        }
    }
    if tokio::io::AsyncReadExt::read(&mut output, &mut [0])
        .await
        .ok()?
        != 0
        || !child.wait().await.ok()?.success()
    {
        return None;
    }
    Some(Ok((bytes, space)))
}

// Only explicit library failures travel as refusals. A truncated reply or
// a failed exit remains a worker failure.
macro_rules! pdf {
    ($out:expr,$result:expr) => {
        match $result {
            Ok(value) => value,
            Err(error) => {
                let failure = super::convert::pdf_failure(&error);
                write_frame($out, TAG_JSON, &serde_json::to_vec(&failure).ok()?).ok()?;
                return $out.flush().ok();
            }
        }
    };
}

pub(super) fn serve(input: &mut impl Read, output: &mut impl Write) -> Option<()> {
    let Frame::Json(json) = read_frame_sync(input, REQUEST_CAP).ok()? else {
        return None;
    };
    let header: Header = serde_json::from_slice(&json).ok()?;
    let mut binary = || match read_frame_sync(input, CAP).ok()? {
        Frame::Bytes(b) => Some(b),
        _ => None,
    };
    let files = (0..header.fonts)
        .map(|_| binary())
        .collect::<Option<Vec<_>>>()?;
    let fonts = Fonts::load(None).ok()?.with(files).ok()?;
    let mut parts = vec![];
    let single = header.documents.len() == 1;
    for document in header.documents {
        let source = binary()?;
        let pdf = if document {
            let mut items: Vec<Drawn> = serde_json::from_slice(&binary()?).ok()?;
            for item in &mut items {
                if let Drawn::Image { png, .. } = item {
                    *png = binary()?;
                }
            }
            let document = pdf!(output, Document::open(source));
            if header.in_progress {
                if header.space != 0 {
                    return None;
                }
                pdf!(
                    output,
                    document.draw_in_progress(&items, &fonts, &header.meta)
                )
            } else {
                pdf!(output, document.draw(&items, &fonts, &header.meta))
            }
        } else if header.in_progress {
            return None;
        } else {
            source
        };
        if header.space == 0 && single {
            return unsigned(output, &pdf);
        }
        parts.push(pdf!(output, Document::open(pdf)));
    }
    let combined;
    let document = match parts.as_slice() {
        [] => return None,
        [one] => one,
        _ => {
            // Merge drops the parts' metadata. Restore the envelope and audit
            // hash without stamping the pages a second time.
            let merged = pdf!(output, Document::open(pdf!(output, merge(&parts))));
            let meta = Meta {
                stamp: false,
                ..header.meta
            };
            let bytes = pdf!(output, merged.draw(&[], &fonts, &meta));
            if header.space == 0 {
                return unsigned(output, &bytes);
            }
            combined = pdf!(output, Document::open(bytes));
            &combined
        }
    };
    let at = OffsetDateTime::from_unix_timestamp(header.seconds).ok()?;
    let (bytes, space) = pdf!(output, document.with_space(header.space, at));
    if bytes.len() as u64 > CAP {
        pdf!(output, Err(signxline_pdf::PdfError::TooComplex));
    }
    let space = if header.verify {
        let candidate = binary()?;
        if candidate != bytes {
            return None;
        }
        let finished = pdf!(output, Document::open(candidate));
        if parts.len() > 1 {
            let mut pages = finished.pages().iter();
            for part in &parts {
                for page in part.pages() {
                    let size = RenderSize::Width(256);
                    if pdf!(output, part.render(page.number, size))
                        != pdf!(output, finished.render(pages.next()?.number, size))
                    {
                        return None;
                    }
                }
            }
            if pages.next().is_some() {
                return None;
            }
        }
        pdf!(output, finished.find_space())
    } else {
        space
    };
    write_frame(output, TAG_JSON, &serde_json::to_vec(&space).ok()?).ok()?;
    if !header.verify {
        write_frame(output, TAG_BYTES, &bytes).ok()?;
    }
    output.flush().ok()
}

pub(super) const FLATTEN: &[u8] = br#"{"flatten":1}"#;

pub(super) fn serve_flatten(input: &mut impl Read, output: &mut impl Write) -> Option<()> {
    let Frame::Bytes(source) = read_frame_sync(input, CAP).ok()? else {
        return None;
    };
    let flat = pdf!(output, pdf!(output, Document::open(source)).flatten());
    let info = serde_json::to_vec(&(flat.attachments_removed, flat.claim_removed)).ok()?;
    write_frame(output, TAG_JSON, &info).ok()?;
    write_frame(output, TAG_BYTES, &flat.bytes).ok()?;
    output.flush().ok()
}

pub(super) async fn flatten(
    child: &mut Child,
    source: &[u8],
) -> Option<Result<signxline_pdf::Flattened, PdfFailure>> {
    let mut input = child.stdin.take()?;
    let mut output = child.stdout.take()?;
    write_frame_async(&mut input, TAG_JSON, FLATTEN)
        .await
        .ok()?;
    write_frame_async(&mut input, TAG_BYTES, source)
        .await
        .ok()?;
    drop(input);
    let Frame::Json(info) = read_frame_tagged(&mut output, 128, TAG_JSON).await.ok()? else {
        return None;
    };
    if let Ok(failure) = serde_json::from_slice::<PdfFailure>(&info) {
        if tokio::io::AsyncReadExt::read(&mut output, &mut [0])
            .await
            .ok()?
            != 0
            || !child.wait().await.ok()?.success()
        {
            return None;
        }
        return Some(Err(failure));
    }
    let (attachments_removed, claim_removed) = serde_json::from_slice(&info).ok()?;
    let Frame::Bytes(bytes) = read_frame_tagged(&mut output, CAP, TAG_BYTES).await.ok()? else {
        return None;
    };
    if tokio::io::AsyncReadExt::read(&mut output, &mut [0])
        .await
        .ok()?
        != 0
        || !child.wait().await.ok()?.success()
    {
        return None;
    }
    Some(Ok(signxline_pdf::Flattened {
        bytes,
        attachments_removed,
        claim_removed,
    }))
}

fn unsigned(output: &mut impl Write, bytes: &[u8]) -> Option<()> {
    let space = Space {
        contents: 0..0,
        byte_range: 0..0,
    };
    write_frame(output, TAG_JSON, &serde_json::to_vec(&space).ok()?).ok()?;
    write_frame(output, TAG_BYTES, bytes).ok()?;
    output.flush().ok()
}
