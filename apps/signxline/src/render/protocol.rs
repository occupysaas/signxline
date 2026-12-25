//! The frames between the parent and the render worker's child (Plan 1.4b
//! spec §10.2).
//!
//! Every message is a frame: one tag byte, a 4-byte big-endian length, then
//! that many bytes. `J` frames hold JSON with unknown fields refused, `B`
//! frames raw bytes. The request is one `J` frame with the calls, then one
//! `B` frame with the document. Per call the child answers one `J` frame,
//! `{"ok": …}` or `{"err": "<variant>", …numbers}`; after the `ok` of
//! `remove_form_fields` (unless `"unchanged"`) or of `render`, one `B` frame
//! with the bytes. Then `{"done": true}`.
//!
//! The library's types get no serde: the wire types here are built from and
//! into the API's. A reader learns a frame's length before its body, and a
//! frame over its cap is refused unread. The child's replies are untrusted:
//! [`Decoder`] checks that they fit the calls in number and kind.

use std::fmt;
use std::io::{self, Read, Write};

use serde::{Deserialize, Serialize};
use signxline_api::render::{Call, PdfFailure, RenderOutput, Reply};
use signxline_core::geometry::{PageBox, Rect};
use signxline_core::page_image::ImageRule;
use signxline_core::tabs::anchor::{AnchorQueryKey, MatchBoxes};
use signxline_core::tabs::transform::{FieldRecord, FieldRecordKind};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The tag of a JSON frame.
pub const TAG_JSON: u8 = b'J';
/// The tag of a bytes frame.
pub const TAG_BYTES: u8 = b'B';

/// The version of the request this build speaks.
pub const PROTOCOL_VERSION: u32 = 1;

/// Any `J` reply but `form_fields`: 10,001 matches of about 150 bytes, or
/// a page list of about 90 bytes a page (spec §10.2).
pub const JSON_CAP: u64 = 4 << 20;
/// The request's `J` frame, as the child reads it: 10,001 anchor queries
/// of up to 200 characters, each at most 6 bytes in JSON (a `\u` escape),
/// with their keys, take about 13 MB. A request is not a reply: the
/// reply caps do not bound it.
pub const REQUEST_CAP: u64 = 16 << 20;
/// The `J` reply of `form_fields`: the child's own `max_reply_bytes`.
pub const FIELDS_CAP: u64 = 8 << 20;
/// The `B` frame of `render` for `page_image`: 32 million pixels, 3 bytes
/// each.
pub const IMAGE_CAP: u64 = 100 << 20;
/// The `B` frame of `render` for `GET …/pages`.
pub const WINDOW_IMAGE_CAP: u64 = 16 << 20;

/// The `B` frame of `remove_form_fields`: twice the largest document.
pub const fn rewrite_cap(document_max_bytes: u64) -> u64 {
    document_max_bytes.saturating_mul(2)
}

/// The eight bytes every PNG starts with.
pub const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

// ------------------------------------------------------------------ frames

/// One frame.
#[derive(Clone, PartialEq, Eq)]
pub enum Frame {
    Json(Vec<u8>),
    Bytes(Vec<u8>),
}

impl Frame {
    pub fn tag(&self) -> u8 {
        match self {
            Frame::Json(_) => TAG_JSON,
            Frame::Bytes(_) => TAG_BYTES,
        }
    }

    pub fn body(&self) -> &[u8] {
        match self {
            Frame::Json(body) | Frame::Bytes(body) => body,
        }
    }
}

/// The tag and the length only.
impl fmt::Debug for Frame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self {
            Frame::Json(_) => "Json",
            Frame::Bytes(_) => "Bytes",
        };
        f.debug_struct(kind)
            .field("len", &self.body().len())
            .finish()
    }
}

/// Why a frame could not be read.
#[derive(Debug)]
pub enum FrameError {
    /// The stream ended before a frame began.
    Closed,
    /// The stream ended inside a frame.
    Truncated,
    /// A tag other than `J` and `B`.
    UnknownTag(u8),
    /// The frame's length passes its cap; its body was not read.
    OverCap {
        len: u64,
    },
    /// A known tag where the caller required the other one; checked before
    /// the length, so the frame's cap does not decide its outcome.
    UnexpectedTag(u8),
    Io(io::Error),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrameError::Closed => f.write_str("the stream ended before a frame"),
            FrameError::Truncated => f.write_str("the stream ended inside a frame"),
            FrameError::UnknownTag(tag) => write!(f, "unknown frame tag {tag}"),
            FrameError::OverCap { len } => write!(f, "a frame of {len} bytes passes its cap"),
            FrameError::UnexpectedTag(tag) => write!(f, "frame tag {tag} where another was due"),
            FrameError::Io(e) => write!(f, "frame I/O: {e}"),
        }
    }
}

impl std::error::Error for FrameError {}

/// The header of a frame of this tag and length.
pub fn frame_header(tag: u8, len: usize) -> io::Result<[u8; 5]> {
    let len = u32::try_from(len)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "a frame over 4 GiB"))?;
    let mut header = [0; 5];
    header[0] = tag;
    header[1..].copy_from_slice(&len.to_be_bytes());
    Ok(header)
}

/// Writes one frame.
pub fn write_frame(writer: &mut impl Write, tag: u8, body: &[u8]) -> io::Result<()> {
    Write::write_all(writer, &frame_header(tag, body.len())?)?;
    Write::write_all(writer, body)
}

/// Writes one frame to an async writer.
pub async fn write_frame_async<W: AsyncWrite + Unpin>(
    writer: &mut W,
    tag: u8,
    body: &[u8],
) -> io::Result<()> {
    AsyncWriteExt::write_all(writer, &frame_header(tag, body.len())?).await?;
    AsyncWriteExt::write_all(writer, body).await
}

/// The tag and length of a header of `filled` bytes, or why it is none.
fn parse_header(
    header: &[u8; 5],
    filled: usize,
    cap: u64,
    expected: Option<u8>,
) -> Result<(u8, u64), FrameError> {
    if filled == 0 {
        return Err(FrameError::Closed);
    }
    let tag = header[0];
    if tag != TAG_JSON && tag != TAG_BYTES {
        return Err(FrameError::UnknownTag(tag));
    }
    if expected.is_some_and(|expected| expected != tag) {
        return Err(FrameError::UnexpectedTag(tag));
    }
    if filled < header.len() {
        return Err(FrameError::Truncated);
    }
    let len = u64::from(u32::from_be_bytes([
        header[1], header[2], header[3], header[4],
    ]));
    if len > cap {
        return Err(FrameError::OverCap { len });
    }
    Ok((tag, len))
}

fn frame(tag: u8, body: Vec<u8>) -> Frame {
    if tag == TAG_JSON {
        Frame::Json(body)
    } else {
        Frame::Bytes(body)
    }
}

/// Reads one frame of at most `cap` bytes from a blocking reader (the
/// child, tests). The body grows as it arrives, so a length that the stream
/// does not hold reserves no memory up front.
pub fn read_frame_sync(reader: &mut impl Read, cap: u64) -> Result<Frame, FrameError> {
    let mut header = [0; 5];
    let mut filled = 0;
    while filled < header.len() {
        match Read::read(reader, &mut header[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(FrameError::Io(e)),
        }
    }
    let (tag, len) = parse_header(&header, filled, cap, None)?;
    let mut body = Vec::new();
    Read::read_to_end(&mut Read::take(reader, len), &mut body).map_err(FrameError::Io)?;
    if body.len() as u64 != len {
        return Err(FrameError::Truncated);
    }
    Ok(frame(tag, body))
}

/// Reads one frame of at most `cap` bytes (the parent). A frame over its
/// cap is `OverCap` before any byte of its body is read.
pub async fn read_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
    cap: u64,
) -> Result<Frame, FrameError> {
    read_frame_inner(reader, cap, None).await
}

/// [`read_frame`] for a frame that must carry `tag`: a frame with the
/// other known tag is `UnexpectedTag` before its length is compared with
/// the cap (the parent, inside an image window, Plan 1.4b spec §10.2).
pub async fn read_frame_tagged<R: AsyncRead + Unpin>(
    reader: &mut R,
    cap: u64,
    tag: u8,
) -> Result<Frame, FrameError> {
    read_frame_inner(reader, cap, Some(tag)).await
}

async fn read_frame_inner<R: AsyncRead + Unpin>(
    reader: &mut R,
    cap: u64,
    expected: Option<u8>,
) -> Result<Frame, FrameError> {
    let mut header = [0; 5];
    let mut filled = 0;
    while filled < header.len() {
        match AsyncReadExt::read(reader, &mut header[filled..]).await {
            Ok(0) => break,
            Ok(n) => filled += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(FrameError::Io(e)),
        }
    }
    let (tag, len) = parse_header(&header, filled, cap, expected)?;
    let mut body = Vec::new();
    AsyncReadExt::read_to_end(&mut AsyncReadExt::take(reader, len), &mut body)
        .await
        .map_err(FrameError::Io)?;
    if body.len() as u64 != len {
        return Err(FrameError::Truncated);
    }
    Ok(frame(tag, body))
}

// --------------------------------------------------------------- requests

/// The request's `J` frame.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireRequest {
    pub v: u32,
    pub calls: Vec<WireCall>,
}

impl WireRequest {
    /// The request of these calls, in this build's version.
    pub fn new(calls: &[Call]) -> WireRequest {
        WireRequest {
            v: PROTOCOL_VERSION,
            calls: calls.iter().map(WireCall::from).collect(),
        }
    }
}

/// The version and the calls, by kind and numbers.
impl fmt::Debug for WireRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WireRequest")
            .field("v", &self.v)
            .field("calls", &self.calls)
            .finish()
    }
}

/// One call on the wire.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WireCall {
    Signature,
    Text,
    Open,
    HasSignatures,
    FormFields(WireFormFields),
    RemoveFormFields,
    FindAnchors(WireFindAnchors),
    StampCheck(WireStampCheck),
    Render(WireRender),
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireFormFields {
    pub max_fields: u32,
    pub max_reply_bytes: u64,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireFindAnchors {
    pub queries: Vec<WireQuery>,
    pub max_per_query: u32,
    pub max_total: u32,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireQuery {
    pub text: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub allow_white_space: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireStampCheck {
    pub text: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireRender {
    pub page: u32,
    pub rule: WireRule,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireRule {
    pub dpi: Option<u32>,
    pub max_width: Option<u32>,
    pub max_height: Option<u32>,
    pub list_caps: bool,
}

/// The kind and the numbers; a text by its length only.
impl fmt::Debug for WireCall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WireCall::Signature => f.write_str("signature"),
            WireCall::Text => f.write_str("text"),
            WireCall::Open => f.write_str("open"),
            WireCall::HasSignatures => f.write_str("has_signatures"),
            WireCall::RemoveFormFields => f.write_str("remove_form_fields"),
            WireCall::FormFields(c) => f
                .debug_struct("form_fields")
                .field("max_fields", &c.max_fields)
                .field("max_reply_bytes", &c.max_reply_bytes)
                .finish(),
            WireCall::FindAnchors(c) => f
                .debug_struct("find_anchors")
                .field("queries", &c.queries.len())
                .field("max_per_query", &c.max_per_query)
                .field("max_total", &c.max_total)
                .finish(),
            WireCall::StampCheck(c) => f
                .debug_struct("stamp_check")
                .field("text_len", &c.text.len())
                .finish(),
            WireCall::Render(c) => f
                .debug_struct("render")
                .field("page", &c.page)
                .field("dpi", &c.rule.dpi)
                .field("max_width", &c.rule.max_width)
                .field("max_height", &c.rule.max_height)
                .field("list_caps", &c.rule.list_caps)
                .finish(),
        }
    }
}

impl From<&ImageRule> for WireRule {
    fn from(rule: &ImageRule) -> Self {
        WireRule {
            dpi: rule.dpi,
            max_width: rule.max_width,
            max_height: rule.max_height,
            list_caps: rule.list_caps,
        }
    }
}

impl From<WireRule> for ImageRule {
    fn from(rule: WireRule) -> Self {
        ImageRule {
            dpi: rule.dpi,
            max_width: rule.max_width,
            max_height: rule.max_height,
            list_caps: rule.list_caps,
        }
    }
}

impl From<&AnchorQueryKey> for WireQuery {
    fn from(key: &AnchorQueryKey) -> Self {
        WireQuery {
            text: key.text.clone(),
            case_sensitive: key.case_sensitive,
            whole_word: key.whole_word,
            allow_white_space: key.allow_white_space,
        }
    }
}

impl From<WireQuery> for AnchorQueryKey {
    fn from(query: WireQuery) -> Self {
        AnchorQueryKey {
            text: query.text,
            case_sensitive: query.case_sensitive,
            whole_word: query.whole_word,
            allow_white_space: query.allow_white_space,
        }
    }
}

impl From<&Call> for WireCall {
    fn from(call: &Call) -> Self {
        match call {
            Call::Signature => WireCall::Signature,
            Call::Text => WireCall::Text,
            Call::Open => WireCall::Open,
            Call::HasSignatures => WireCall::HasSignatures,
            Call::FormFields {
                max_fields,
                max_reply_bytes,
            } => WireCall::FormFields(WireFormFields {
                max_fields: *max_fields,
                max_reply_bytes: *max_reply_bytes,
            }),
            Call::RemoveFormFields => WireCall::RemoveFormFields,
            Call::FindAnchors {
                queries,
                max_per_query,
                max_total,
            } => WireCall::FindAnchors(WireFindAnchors {
                queries: queries.iter().map(WireQuery::from).collect(),
                max_per_query: *max_per_query,
                max_total: *max_total,
            }),
            Call::StampCheck { text } => {
                WireCall::StampCheck(WireStampCheck { text: text.clone() })
            }
            Call::Render { page, rule } => WireCall::Render(WireRender {
                page: *page,
                rule: WireRule::from(rule),
            }),
        }
    }
}

impl From<WireCall> for Call {
    fn from(call: WireCall) -> Self {
        match call {
            WireCall::Signature => Call::Signature,
            WireCall::Text => Call::Text,
            WireCall::Open => Call::Open,
            WireCall::HasSignatures => Call::HasSignatures,
            WireCall::FormFields(c) => Call::FormFields {
                max_fields: c.max_fields,
                max_reply_bytes: c.max_reply_bytes,
            },
            WireCall::RemoveFormFields => Call::RemoveFormFields,
            WireCall::FindAnchors(c) => Call::FindAnchors {
                queries: c.queries.into_iter().map(AnchorQueryKey::from).collect(),
                max_per_query: c.max_per_query,
                max_total: c.max_total,
            },
            WireCall::StampCheck(c) => Call::StampCheck { text: c.text },
            WireCall::Render(c) => Call::Render {
                page: c.page,
                rule: ImageRule::from(c.rule),
            },
        }
    }
}

// ----------------------------------------------------------------- replies

/// One `J` frame of the child.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum WireReply {
    Ok(WireOkReply),
    Err(WireErrReply),
    Done(WireDone),
}

/// `{"ok": …}`.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireOkReply {
    pub ok: WireOk,
}

/// `{"err": "<variant>", …numbers}`: the variant's numbers only.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireErrReply {
    pub err: WireErrKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u64>,
}

/// `{"done": true}`.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireDone {
    pub done: bool,
}

/// What a call answered.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WireOk {
    Text(Vec<String>),
    Pages(Vec<WirePage>),
    Signed(bool),
    Fields(Vec<WireField>),
    /// A `B` frame with the new document follows.
    Rewritten,
    /// `remove_form_fields` on a document without form fields: no `B` frame.
    Unchanged,
    Matches(Vec<Vec<WireMatch>>),
    Stamped,
    /// A `B` frame with the PNG follows.
    Image(WireImage),
}

/// The library's error variants by name, and the worker's caps.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WireErrKind {
    PasswordRequired,
    UnsupportedEncryption,
    Malformed,
    NoPages,
    PageOutOfRange,
    InvalidSize,
    ImageTooLarge,
    TooComplex,
    UnsupportedText,
    Signed,
    FieldWithoutAppearance,
    AnnotationWithoutAppearance,
    LayersNotSupported,
    UnusableValue,
    CannotRewrite,
    Internal,
    TooManyMatches,
    TooManyFields,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WirePage {
    pub number: u32,
    pub width: f64,
    pub height: f64,
    pub rotation: u16,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireField {
    pub name: String,
    pub tooltip: Option<String>,
    pub kind: WireFieldKind,
    pub page: u32,
    pub bounds: WireRect,
    pub value: Option<String>,
    pub default_value: Option<String>,
    pub read_only: bool,
    pub required: bool,
    pub hidden: bool,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WireFieldKind {
    Text {
        multiline: bool,
        max_length: Option<u32>,
    },
    CheckBox {
        on_state: String,
        checked: bool,
    },
    Radio {
        on_state: String,
        checked: bool,
    },
    Choice {
        options: Vec<(String, String)>,
        combo: bool,
        multi_select: bool,
    },
    PushButton,
    Signature {
        signed: bool,
    },
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireMatch {
    pub page: u32,
    pub first: WireRect,
    pub last: WireRect,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireImage {
    pub page: u32,
    pub width: u32,
    pub height: u32,
}

/// Kinds, counts and numbers: no field's name or value, no query text.
impl fmt::Debug for WireReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WireReply::Ok(reply) => match &reply.ok {
                WireOk::Pages(pages) => f.debug_tuple("ok.pages").field(&pages.len()).finish(),
                WireOk::Signed(signed) => f.debug_tuple("ok.signed").field(signed).finish(),
                WireOk::Fields(fields) => f.debug_tuple("ok.fields").field(&fields.len()).finish(),
                WireOk::Rewritten => f.write_str("ok.rewritten"),
                WireOk::Unchanged => f.write_str("ok.unchanged"),
                WireOk::Matches(lists) => {
                    let counts: Vec<usize> = lists.iter().map(Vec::len).collect();
                    f.debug_tuple("ok.matches").field(&counts).finish()
                }
                WireOk::Text(pages) => f.debug_tuple("ok.text").field(&pages.len()).finish(),
                WireOk::Stamped => f.write_str("ok.stamped"),
                WireOk::Image(image) => f
                    .debug_struct("ok.image")
                    .field("page", &image.page)
                    .field("width", &image.width)
                    .field("height", &image.height)
                    .finish(),
            },
            WireReply::Err(reply) => f
                .debug_struct("err")
                .field("kind", &reply.err)
                .field("page", &reply.page)
                .field("pages", &reply.pages)
                .field("width", &reply.width)
                .field("height", &reply.height)
                .finish(),
            WireReply::Done(done) => f.debug_tuple("done").field(&done.done).finish(),
        }
    }
}

impl From<WireRect> for Rect {
    fn from(r: WireRect) -> Self {
        Rect {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }
}

impl From<&Rect> for WireRect {
    fn from(r: &Rect) -> Self {
        WireRect {
            x: r.x,
            y: r.y,
            width: r.width,
            height: r.height,
        }
    }
}

impl From<WirePage> for PageBox {
    fn from(p: WirePage) -> Self {
        PageBox {
            number: p.number,
            width: p.width,
            height: p.height,
            rotation: p.rotation,
        }
    }
}

impl From<&PageBox> for WirePage {
    fn from(p: &PageBox) -> Self {
        WirePage {
            number: p.number,
            width: p.width,
            height: p.height,
            rotation: p.rotation,
        }
    }
}

impl From<WireMatch> for MatchBoxes {
    fn from(m: WireMatch) -> Self {
        MatchBoxes {
            page: m.page,
            first: m.first.into(),
            last: m.last.into(),
        }
    }
}

impl From<&MatchBoxes> for WireMatch {
    fn from(m: &MatchBoxes) -> Self {
        WireMatch {
            page: m.page,
            first: WireRect::from(&m.first),
            last: WireRect::from(&m.last),
        }
    }
}

impl From<&FieldRecord> for WireField {
    fn from(r: &FieldRecord) -> Self {
        let kind = match &r.kind {
            FieldRecordKind::Text {
                multiline,
                max_length,
            } => WireFieldKind::Text {
                multiline: *multiline,
                max_length: *max_length,
            },
            FieldRecordKind::CheckBox { on_state, checked } => WireFieldKind::CheckBox {
                on_state: on_state.clone(),
                checked: *checked,
            },
            FieldRecordKind::Radio { on_state, checked } => WireFieldKind::Radio {
                on_state: on_state.clone(),
                checked: *checked,
            },
            FieldRecordKind::Choice {
                options,
                combo,
                multi_select,
            } => WireFieldKind::Choice {
                options: options.clone(),
                combo: *combo,
                multi_select: *multi_select,
            },
            FieldRecordKind::PushButton => WireFieldKind::PushButton,
            FieldRecordKind::Signature { signed } => WireFieldKind::Signature { signed: *signed },
        };
        WireField {
            name: r.name.clone(),
            tooltip: r.tooltip.clone(),
            kind,
            page: r.page,
            bounds: WireRect::from(&r.bounds),
            value: r.value.clone(),
            default_value: r.default_value.clone(),
            read_only: r.read_only,
            required: r.required,
            hidden: r.hidden,
        }
    }
}

impl From<WireField> for FieldRecord {
    fn from(w: WireField) -> Self {
        let kind = match w.kind {
            WireFieldKind::Text {
                multiline,
                max_length,
            } => FieldRecordKind::Text {
                multiline,
                max_length,
            },
            WireFieldKind::CheckBox { on_state, checked } => {
                FieldRecordKind::CheckBox { on_state, checked }
            }
            WireFieldKind::Radio { on_state, checked } => {
                FieldRecordKind::Radio { on_state, checked }
            }
            WireFieldKind::Choice {
                options,
                combo,
                multi_select,
            } => FieldRecordKind::Choice {
                options,
                combo,
                multi_select,
            },
            WireFieldKind::PushButton => FieldRecordKind::PushButton,
            WireFieldKind::Signature { signed } => FieldRecordKind::Signature { signed },
        };
        FieldRecord {
            name: w.name,
            tooltip: w.tooltip,
            kind,
            page: w.page,
            bounds: w.bounds.into(),
            value: w.value,
            default_value: w.default_value,
            read_only: w.read_only,
            required: w.required,
            hidden: w.hidden,
        }
    }
}

/// The `J` frame of a successful call, and the bytes of the `B` frame that
/// follows it, if one does (the child).
pub fn ok_reply(reply: &Reply) -> (WireReply, Option<&[u8]>) {
    let (ok, bytes): (WireOk, Option<&[u8]>) = match reply {
        Reply::Pages(pages) => (
            WireOk::Pages(pages.iter().map(WirePage::from).collect()),
            None,
        ),
        Reply::Signed(signed) => (WireOk::Signed(*signed), None),
        Reply::Fields(fields) => (
            WireOk::Fields(fields.iter().map(WireField::from).collect()),
            None,
        ),
        Reply::Rewritten(bytes) => (WireOk::Rewritten, Some(bytes.as_ref())),
        Reply::Unchanged => (WireOk::Unchanged, None),
        Reply::Matches(lists) => (
            WireOk::Matches(
                lists
                    .iter()
                    .map(|list| list.iter().map(WireMatch::from).collect())
                    .collect(),
            ),
            None,
        ),
        Reply::Text(pages) => (WireOk::Text(pages.clone()), None),
        Reply::Stamped => (WireOk::Stamped, None),
        Reply::Image {
            page,
            width,
            height,
            png,
        } => (
            WireOk::Image(WireImage {
                page: *page,
                width: *width,
                height: *height,
            }),
            Some(png.as_ref()),
        ),
    };
    (WireReply::Ok(WireOkReply { ok }), bytes)
}

/// The `J` frame of a failed call (the child).
pub fn err_reply(failure: PdfFailure) -> WireReply {
    let plain = |err| WireErrReply {
        err,
        page: None,
        pages: None,
        width: None,
        height: None,
    };
    WireReply::Err(match failure {
        PdfFailure::PasswordRequired => plain(WireErrKind::PasswordRequired),
        PdfFailure::UnsupportedEncryption => plain(WireErrKind::UnsupportedEncryption),
        PdfFailure::Malformed => plain(WireErrKind::Malformed),
        PdfFailure::NoPages => plain(WireErrKind::NoPages),
        PdfFailure::PageOutOfRange { page, pages } => WireErrReply {
            page: Some(page),
            pages: Some(pages),
            ..plain(WireErrKind::PageOutOfRange)
        },
        PdfFailure::InvalidSize => plain(WireErrKind::InvalidSize),
        PdfFailure::ImageTooLarge { width, height } => WireErrReply {
            width: Some(width),
            height: Some(height),
            ..plain(WireErrKind::ImageTooLarge)
        },
        PdfFailure::TooComplex => plain(WireErrKind::TooComplex),
        PdfFailure::UnsupportedText => plain(WireErrKind::UnsupportedText),
        PdfFailure::Signed => plain(WireErrKind::Signed),
        PdfFailure::FieldWithoutAppearance => plain(WireErrKind::FieldWithoutAppearance),
        PdfFailure::AnnotationWithoutAppearance => plain(WireErrKind::AnnotationWithoutAppearance),
        PdfFailure::LayersNotSupported => plain(WireErrKind::LayersNotSupported),
        PdfFailure::UnusableValue => plain(WireErrKind::UnusableValue),
        PdfFailure::CannotRewrite => plain(WireErrKind::CannotRewrite),
        PdfFailure::Internal => plain(WireErrKind::Internal),
        PdfFailure::TooManyMatches => plain(WireErrKind::TooManyMatches),
        PdfFailure::TooManyFields => plain(WireErrKind::TooManyFields),
    })
}

/// The last `J` frame of the child.
pub fn done_reply() -> WireReply {
    WireReply::Done(WireDone { done: true })
}

impl WireErrReply {
    /// The failure, when its numbers are exactly those of its variant.
    pub fn failure(&self) -> Result<PdfFailure, ProtocolError> {
        let numbers = (self.page, self.pages, self.width, self.height);
        let plain = |failure| match numbers {
            (None, None, None, None) => Ok(failure),
            _ => Err(ProtocolError("an error with numbers its kind lacks")),
        };
        match self.err {
            WireErrKind::PageOutOfRange => match numbers {
                (Some(page), Some(pages), None, None) => {
                    Ok(PdfFailure::PageOutOfRange { page, pages })
                }
                _ => Err(ProtocolError("PageOutOfRange without its numbers")),
            },
            WireErrKind::ImageTooLarge => match numbers {
                (None, None, Some(width), Some(height)) => {
                    Ok(PdfFailure::ImageTooLarge { width, height })
                }
                _ => Err(ProtocolError("ImageTooLarge without its numbers")),
            },
            WireErrKind::PasswordRequired => plain(PdfFailure::PasswordRequired),
            WireErrKind::UnsupportedEncryption => plain(PdfFailure::UnsupportedEncryption),
            WireErrKind::Malformed => plain(PdfFailure::Malformed),
            WireErrKind::NoPages => plain(PdfFailure::NoPages),
            WireErrKind::InvalidSize => plain(PdfFailure::InvalidSize),
            WireErrKind::TooComplex => plain(PdfFailure::TooComplex),
            WireErrKind::UnsupportedText => plain(PdfFailure::UnsupportedText),
            WireErrKind::Signed => plain(PdfFailure::Signed),
            WireErrKind::FieldWithoutAppearance => plain(PdfFailure::FieldWithoutAppearance),
            WireErrKind::AnnotationWithoutAppearance => {
                plain(PdfFailure::AnnotationWithoutAppearance)
            }
            WireErrKind::LayersNotSupported => plain(PdfFailure::LayersNotSupported),
            WireErrKind::UnusableValue => plain(PdfFailure::UnusableValue),
            WireErrKind::CannotRewrite => plain(PdfFailure::CannotRewrite),
            WireErrKind::Internal => plain(PdfFailure::Internal),
            WireErrKind::TooManyMatches => plain(PdfFailure::TooManyMatches),
            WireErrKind::TooManyFields => plain(PdfFailure::TooManyFields),
        }
    }
}

// ----------------------------------------------------------------- decoder

/// Replies that do not fit the calls. The reason is ours, never output of
/// the child.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProtocolError(pub &'static str);

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "render worker protocol: {}", self.0)
    }
}

impl std::error::Error for ProtocolError {}

/// The frame a [`Decoder`] expects next, so that the reader picks its cap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// A `J` frame of any call but `form_fields`, or `done`.
    Json,
    /// The `J` frame of `form_fields`.
    FieldsJson,
    /// The `B` frame of `remove_form_fields`.
    Rewritten,
    /// The `B` frame of `render`.
    Image,
    /// Nothing: `done` was read.
    Nothing,
}

enum Pending {
    Rewritten,
    Image { page: u32, width: u32, height: u32 },
}

/// Checks the child's frames against the calls of the request, in number
/// and kind, and builds the [`RenderOutput`] (the parent, tests).
pub struct Decoder<'a> {
    calls: &'a [Call],
    replies: Vec<Reply>,
    error: Option<(usize, PdfFailure)>,
    pending: Option<Pending>,
    done: bool,
}

impl<'a> Decoder<'a> {
    pub fn new(calls: &'a [Call]) -> Self {
        Decoder {
            calls,
            replies: Vec::new(),
            error: None,
            pending: None,
            done: false,
        }
    }

    /// The frame expected next.
    pub fn expects(&self) -> Next {
        match &self.pending {
            _ if self.done => Next::Nothing,
            Some(Pending::Rewritten) => Next::Rewritten,
            Some(Pending::Image { .. }) => Next::Image,
            None => match self.calls.get(self.replies.len()) {
                Some(Call::FormFields { .. }) if self.error.is_none() => Next::FieldsJson,
                _ => Next::Json,
            },
        }
    }

    /// The number of complete replies read: the index of the call in
    /// flight.
    pub fn replies_read(&self) -> usize {
        self.replies.len()
    }

    /// Whether `done` was read.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Takes the next frame.
    pub fn push(&mut self, frame: Frame) -> Result<(), ProtocolError> {
        if self.done {
            return Err(ProtocolError("a frame after done"));
        }
        match (self.pending.take(), frame) {
            (Some(Pending::Rewritten), Frame::Bytes(bytes)) => {
                self.replies.push(Reply::Rewritten(bytes.into()));
                Ok(())
            }
            (
                Some(Pending::Image {
                    page,
                    width,
                    height,
                }),
                Frame::Bytes(png),
            ) => {
                check_png(&png, width, height)?;
                self.replies.push(Reply::Image {
                    page,
                    width,
                    height,
                    png: png.into(),
                });
                Ok(())
            }
            (Some(_), Frame::Json(_)) => Err(ProtocolError("a JSON frame where bytes are due")),
            (None, Frame::Bytes(_)) => Err(ProtocolError("a bytes frame where none is due")),
            (None, Frame::Json(json)) => self.push_json(&json),
        }
    }

    fn push_json(&mut self, json: &[u8]) -> Result<(), ProtocolError> {
        let wire: WireReply = serde_json::from_slice(json)
            .map_err(|_| ProtocolError("a reply that does not parse"))?;
        let at = self.replies.len();
        match wire {
            WireReply::Done(WireDone { done }) => {
                if !done {
                    return Err(ProtocolError("done that is false"));
                }
                if self.error.is_none() && at != self.calls.len() {
                    return Err(ProtocolError("done before every call was answered"));
                }
                self.done = true;
                Ok(())
            }
            WireReply::Err(err) => {
                if self.error.is_some() || at >= self.calls.len() {
                    return Err(ProtocolError("an error where none is due"));
                }
                self.error = Some((at, err.failure()?));
                Ok(())
            }
            WireReply::Ok(WireOkReply { ok }) => {
                if self.error.is_some() {
                    return Err(ProtocolError("a reply after an error"));
                }
                let Some(call) = self.calls.get(at) else {
                    return Err(ProtocolError("more replies than calls"));
                };
                self.push_ok(call, ok)
            }
        }
    }

    fn push_ok(&mut self, call: &Call, ok: WireOk) -> Result<(), ProtocolError> {
        let reply = match (call, ok) {
            (Call::Open, WireOk::Pages(pages)) => {
                Reply::Pages(pages.into_iter().map(PageBox::from).collect())
            }
            (Call::HasSignatures, WireOk::Signed(signed)) => Reply::Signed(signed),
            (Call::FormFields { max_fields, .. }, WireOk::Fields(fields)) => {
                if fields.len() as u64 > u64::from(*max_fields) {
                    return Err(ProtocolError("more fields than the cap"));
                }
                Reply::Fields(fields.into_iter().map(FieldRecord::from).collect())
            }
            (Call::RemoveFormFields, WireOk::Unchanged) => Reply::Unchanged,
            (Call::Signature | Call::RemoveFormFields, WireOk::Rewritten) => {
                self.pending = Some(Pending::Rewritten);
                return Ok(());
            }
            (
                Call::FindAnchors {
                    queries,
                    max_per_query,
                    max_total,
                },
                WireOk::Matches(lists),
            ) => {
                if lists.len() != queries.len() {
                    return Err(ProtocolError("match lists that do not fit the queries"));
                }
                let mut total: u64 = 0;
                for list in &lists {
                    if list.len() as u64 > u64::from(*max_per_query) {
                        return Err(ProtocolError("more matches than the cap"));
                    }
                    total += list.len() as u64;
                }
                if total > u64::from(*max_total) {
                    return Err(ProtocolError("more matches than the cap"));
                }
                Reply::Matches(
                    lists
                        .into_iter()
                        .map(|list| list.into_iter().map(MatchBoxes::from).collect())
                        .collect(),
                )
            }
            (Call::Text, WireOk::Text(pages)) if !pages.is_empty() => Reply::Text(pages),
            (Call::StampCheck { .. }, WireOk::Stamped) => Reply::Stamped,
            (Call::Render { page, .. }, WireOk::Image(image)) => {
                if image.page != *page {
                    return Err(ProtocolError("an image of another page"));
                }
                self.pending = Some(Pending::Image {
                    page: image.page,
                    width: image.width,
                    height: image.height,
                });
                return Ok(());
            }
            _ => return Err(ProtocolError("a reply of another kind than its call")),
        };
        self.replies.push(reply);
        Ok(())
    }

    /// The output, once `done` was read.
    pub fn finish(self) -> Result<RenderOutput, ProtocolError> {
        if !self.done {
            return Err(ProtocolError("no done"));
        }
        Ok(RenderOutput {
            replies: self.replies,
            error: self.error,
            window_ended: false,
        })
    }
}

/// The width and height a PNG's header gives, if it starts with the PNG
/// signature and its `IHDR` chunk.
pub fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    if png.len() < 24 || png[..8] != PNG_SIGNATURE || &png[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let height = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    Some((width, height))
}

/// The PNG must start with its signature, and its header must give the
/// size its reply says.
fn check_png(png: &[u8], width: u32, height: u32) -> Result<(), ProtocolError> {
    match png_size(png) {
        Some(size) if size == (width, height) => Ok(()),
        Some(_) => Err(ProtocolError("a PNG of another size")),
        None => Err(ProtocolError("bytes that are not a PNG")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(tag: u8, len: u64) -> Vec<u8> {
        let mut out = vec![tag];
        out.extend_from_slice(&(len as u32).to_be_bytes());
        out
    }

    #[tokio::test]
    async fn frame_round_trip() {
        for (tag, body) in [
            (TAG_JSON, b"{\"done\":true}".to_vec()),
            (TAG_BYTES, vec![0, 1, 2, 255]),
        ] {
            let mut out = Vec::new();
            write_frame(&mut out, tag, &body).unwrap();
            assert_eq!(out.len(), 5 + body.len());
            let read = read_frame(&mut out.as_slice(), 1024).await.unwrap();
            assert_eq!(read.tag(), tag);
            assert_eq!(read.body(), body.as_slice());
            let read = read_frame_sync(&mut out.as_slice(), 1024).unwrap();
            assert_eq!(read.tag(), tag);
            assert_eq!(read.body(), body.as_slice());

            let mut out = Vec::new();
            write_frame_async(&mut out, tag, &body).await.unwrap();
            let read = read_frame(&mut out.as_slice(), 1024).await.unwrap();
            assert_eq!(read.body(), body.as_slice());
        }
    }

    #[tokio::test]
    async fn caps_are_inclusive_and_over_cap_is_not_read() {
        assert_eq!(rewrite_cap(26_214_400), 52_428_800);
        for cap in [
            JSON_CAP,
            FIELDS_CAP,
            IMAGE_CAP,
            WINDOW_IMAGE_CAP,
            rewrite_cap(26_214_400),
        ] {
            // Exactly at the cap: read.
            let head = header(TAG_BYTES, cap);
            let body = AsyncReadExt::take(tokio::io::repeat(7), cap);
            let mut reader = AsyncReadExt::chain(head.as_slice(), body);
            let frame = read_frame(&mut reader, cap).await.unwrap();
            assert_eq!(frame.body().len() as u64, cap);

            // One byte over: refused from the header alone. No body follows,
            // so reading it would be `Truncated`.
            let head = header(TAG_BYTES, cap + 1);
            match read_frame(&mut head.as_slice(), cap).await {
                Err(FrameError::OverCap { len }) => assert_eq!(len, cap + 1),
                other => panic!("{cap}: {other:?}"),
            }
            match read_frame_sync(&mut head.as_slice(), cap) {
                Err(FrameError::OverCap { len }) => assert_eq!(len, cap + 1),
                other => panic!("{cap}: {other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn unknown_tag_and_truncation_are_errors() {
        let bad = header(b'X', 0);
        assert!(matches!(
            read_frame(&mut bad.as_slice(), 10).await,
            Err(FrameError::UnknownTag(b'X'))
        ));
        let short: &[u8] = &[TAG_JSON, 0, 0];
        assert!(matches!(
            read_frame(&mut &short[..], 10).await,
            Err(FrameError::Truncated)
        ));
        assert!(matches!(
            read_frame_sync(&mut &short[..], 10),
            Err(FrameError::Truncated)
        ));
        let mut body_short = header(TAG_JSON, 4);
        body_short.extend_from_slice(b"{}");
        assert!(matches!(
            read_frame(&mut body_short.as_slice(), 10).await,
            Err(FrameError::Truncated)
        ));
        let empty: &[u8] = &[];
        assert!(matches!(
            read_frame(&mut &empty[..], 10).await,
            Err(FrameError::Closed)
        ));
    }

    #[test]
    fn unknown_fields_are_refused() {
        let good = r#"{"v":1,"calls":["open",{"stamp_check":{"text":"a"}}]}"#;
        assert!(serde_json::from_str::<WireRequest>(good).is_ok());
        for request in [
            r#"{"v":1,"calls":[],"extra":1}"#,
            r#"{"v":1,"calls":[{"stamp_check":{"text":"a","extra":1}}]}"#,
            r#"{"v":1,"calls":[{"render":{"page":1,"rule":{"dpi":null,"max_width":null,"max_height":null,"list_caps":false,"extra":1}}}]}"#,
            r#"{"v":1,"calls":["unknown_call"]}"#,
        ] {
            assert!(
                serde_json::from_str::<WireRequest>(request).is_err(),
                "{request}"
            );
        }

        for reply in [
            r#"{"ok":"stamped"}"#,
            r#"{"ok":"unchanged"}"#,
            r#"{"err":"Malformed"}"#,
            r#"{"err":"PageOutOfRange","page":3,"pages":2}"#,
            r#"{"done":true}"#,
        ] {
            assert!(serde_json::from_str::<WireReply>(reply).is_ok(), "{reply}");
        }
        for reply in [
            r#"{"ok":"stamped","extra":1}"#,
            r#"{"err":"Malformed","extra":1}"#,
            r#"{"done":true,"extra":1}"#,
            r#"{"ok":{"image":{"page":1,"width":2,"height":3,"extra":1}}}"#,
            r#"{"ok":{"pages":[{"number":1,"width":1.0,"height":1.0,"rotation":0,"extra":1}]}}"#,
            r#"{"err":"NoSuchVariant"}"#,
        ] {
            assert!(serde_json::from_str::<WireReply>(reply).is_err(), "{reply}");
        }
    }

    #[test]
    fn request_round_trip() {
        let calls = vec![
            Call::Open,
            Call::HasSignatures,
            Call::FormFields {
                max_fields: 10_001,
                max_reply_bytes: 8 << 20,
            },
            Call::RemoveFormFields,
            Call::FindAnchors {
                queries: vec![AnchorQueryKey {
                    text: "/sn1/".to_owned(),
                    case_sensitive: true,
                    whole_word: false,
                    allow_white_space: true,
                }],
                max_per_query: 1001,
                max_total: 10_001,
            },
            Call::StampCheck {
                text: "ID".to_owned(),
            },
            Call::Render {
                page: 2,
                rule: ImageRule {
                    dpi: Some(72),
                    max_width: None,
                    max_height: Some(500),
                    list_caps: true,
                },
            },
        ];
        let json = serde_json::to_vec(&WireRequest::new(&calls)).unwrap();
        let back: WireRequest = serde_json::from_slice(&json).unwrap();
        assert_eq!(back.v, PROTOCOL_VERSION);
        let back: Vec<Call> = back.calls.into_iter().map(Call::from).collect();
        assert_eq!(back, calls);
    }

    fn json(reply: &WireReply) -> Frame {
        Frame::Json(serde_json::to_vec(reply).unwrap())
    }

    #[test]
    fn unchanged_reply_has_no_bytes() {
        let calls = [Call::RemoveFormFields];
        let unchanged = Frame::Json(br#"{"ok": "unchanged"}"#.to_vec());

        let mut decoder = Decoder::new(&calls);
        decoder.push(unchanged.clone()).unwrap();
        assert_eq!(decoder.expects(), Next::Json);
        decoder.push(json(&done_reply())).unwrap();
        let output = decoder.finish().unwrap();
        assert_eq!(output.replies, vec![Reply::Unchanged]);
        assert_eq!(output.error, None);

        // A `B` frame after it, where none is due, is a protocol error.
        let mut decoder = Decoder::new(&calls);
        decoder.push(unchanged).unwrap();
        assert!(decoder.push(Frame::Bytes(b"%PDF-1.7".to_vec())).is_err());
    }

    #[test]
    fn rewritten_reply_takes_its_bytes() {
        let calls = [Call::RemoveFormFields];
        let mut decoder = Decoder::new(&calls);
        decoder
            .push(Frame::Json(br#"{"ok":"rewritten"}"#.to_vec()))
            .unwrap();
        assert_eq!(decoder.expects(), Next::Rewritten);
        // `done` where the bytes are due.
        assert!(decoder.push(json(&done_reply())).is_err());
    }

    #[test]
    fn text_reply_must_have_pages() {
        let calls = [Call::Text];
        for wrong in [Reply::Text(Vec::new()), Reply::Stamped] {
            let mut decoder = Decoder::new(&calls);
            assert!(decoder.push(json(&ok_reply(&wrong).0)).is_err());
        }
        let (reply, _) = ok_reply(&Reply::Text(vec!["private".into()]));
        assert!(!format!("{reply:?}").contains("private"));
        assert!(Decoder::new(&calls).push(json(&reply)).is_ok());
    }

    #[test]
    fn replies_must_fit_the_calls() {
        let calls = [Call::Open, Call::HasSignatures];
        // Another kind.
        let mut decoder = Decoder::new(&calls);
        let (stamped, _) = ok_reply(&Reply::Stamped);
        assert!(decoder.push(json(&stamped)).is_err());
        // Too few before done.
        let mut decoder = Decoder::new(&calls);
        decoder
            .push(json(&ok_reply(&Reply::Pages(vec![])).0))
            .unwrap();
        assert!(decoder.push(json(&done_reply())).is_err());
        // An error stops the calls; only done may follow.
        let mut decoder = Decoder::new(&calls);
        decoder
            .push(json(&err_reply(PdfFailure::PageOutOfRange {
                page: 3,
                pages: 2,
            })))
            .unwrap();
        assert_eq!(decoder.replies_read(), 0);
        assert!(
            decoder
                .push(json(&ok_reply(&Reply::Signed(false)).0))
                .is_err()
        );
        decoder.push(json(&done_reply())).unwrap();
        assert!(decoder.push(json(&done_reply())).is_err());
        let output = decoder.finish().unwrap();
        assert!(output.replies.is_empty());
        assert_eq!(
            output.error,
            Some((0, PdfFailure::PageOutOfRange { page: 3, pages: 2 }))
        );
    }

    #[test]
    fn error_numbers_must_fit_their_kind() {
        for failure in [
            PdfFailure::PageOutOfRange { page: 3, pages: 2 },
            PdfFailure::ImageTooLarge {
                width: 9000,
                height: 9000,
            },
            PdfFailure::Malformed,
            PdfFailure::TooManyMatches,
            PdfFailure::TooManyFields,
        ] {
            let WireReply::Err(err) = err_reply(failure) else {
                panic!("not an error");
            };
            assert_eq!(err.failure(), Ok(failure));
        }
        let wrong: WireReply = serde_json::from_str(r#"{"err":"Malformed","page":1}"#).unwrap();
        let WireReply::Err(wrong) = wrong else {
            panic!("not an error");
        };
        assert!(wrong.failure().is_err());
        let missing: WireReply =
            serde_json::from_str(r#"{"err":"PageOutOfRange","page":1}"#).unwrap();
        let WireReply::Err(missing) = missing else {
            panic!("not an error");
        };
        assert!(missing.failure().is_err());
    }

    #[test]
    fn png_header_is_checked() {
        let calls = [Call::Render {
            page: 1,
            rule: ImageRule::default(),
        }];
        let image = WireReply::Ok(WireOkReply {
            ok: WireOk::Image(WireImage {
                page: 1,
                width: 2,
                height: 3,
            }),
        });
        let mut png = PNG_SIGNATURE.to_vec();
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&2u32.to_be_bytes());
        png.extend_from_slice(&3u32.to_be_bytes());

        let mut decoder = Decoder::new(&calls);
        decoder.push(json(&image)).unwrap();
        assert_eq!(decoder.expects(), Next::Image);
        decoder.push(Frame::Bytes(png.clone())).unwrap();
        decoder.push(json(&done_reply())).unwrap();
        assert_eq!(decoder.finish().unwrap().replies.len(), 1);

        let mut other = png.clone();
        other[19] = 9;
        let mut decoder = Decoder::new(&calls);
        decoder.push(json(&image)).unwrap();
        assert!(decoder.push(Frame::Bytes(other)).is_err());

        let mut decoder = Decoder::new(&calls);
        decoder.push(json(&image)).unwrap();
        assert!(decoder.push(Frame::Bytes(b"GIF89a".to_vec())).is_err());
    }

    #[test]
    fn wire_request_debug_hides_text() {
        let calls = [
            Call::FindAnchors {
                queries: vec![AnchorQueryKey {
                    text: "MARKER-7".to_owned(),
                    case_sensitive: false,
                    whole_word: false,
                    allow_white_space: true,
                }],
                max_per_query: 1001,
                max_total: 10_001,
            },
            Call::StampCheck {
                text: "MARKER-7".to_owned(),
            },
        ];
        let shown = format!("{:?}", WireRequest::new(&calls));
        assert!(!shown.contains("MARKER-7"), "{shown}");
        assert!(shown.contains("find_anchors"), "{shown}");
    }

    #[test]
    fn wire_reply_debug_hides_text() {
        let field = FieldRecord {
            name: "MARKER-8-name".to_owned(),
            tooltip: Some("MARKER-8-tip".to_owned()),
            kind: FieldRecordKind::Choice {
                options: vec![("MARKER-8-export".to_owned(), "MARKER-8-shown".to_owned())],
                combo: true,
                multi_select: false,
            },
            page: 1,
            bounds: Rect {
                x: 1.0,
                y: 2.0,
                width: 3.0,
                height: 4.0,
            },
            value: Some("MARKER-8".to_owned()),
            default_value: Some("MARKER-8".to_owned()),
            read_only: false,
            required: false,
            hidden: false,
        };
        let fields = Reply::Fields(vec![field]);
        let (reply, bytes) = ok_reply(&fields);
        assert!(bytes.is_none());
        let shown = format!("{reply:?}");
        assert!(!shown.contains("MARKER-8"), "{shown}");
        assert!(shown.contains("ok.fields"), "{shown}");

        let frame = json(&reply);
        let shown = format!("{frame:?}");
        assert!(!shown.contains("MARKER-8"), "{shown}");
    }
}
