# signxline-pdf

The PDF engine of signxline. It opens a PDF and answers questions about it:
how big the pages are, what they look like, where a text is, which form
fields there are. It can also write changed versions of a file: one with a
line of text on every page, one without its form fields, one that is
flattened, and one with values drawn on its pages.

It knows nothing about envelopes or accounts. Of signxline it uses only the
layout of text in `signxline-core` and the fonts of `signxline-fonts`.
[hayro](https://github.com/LaurenzV/hayro) does all the reading,
[krilla](https://github.com/LaurenzV/krilla) draws the values, and
[lopdf](https://github.com/J-F-Liu/lopdf) writes files. None of their types
are part of the API.

## Example

```rust,no_run
use signxline_pdf::{AnchorQuery, Document, RenderSize};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let doc = Document::open(std::fs::read("contract.pdf")?)?;

    // Where is the place to sign?
    let found = doc.find_anchors(&[AnchorQuery::new("/sn1/")])?;
    for place in &found[0] {
        println!("page {}: {}, {}", place.page, place.first.x, place.first.y);
    }

    // The first page as pixels, 960 wide.
    let image = doc.render(1, RenderSize::Width(960))?;
    println!("{} x {}", image.width, image.height);

    // Writing a file breaks the signatures in it.
    if !doc.has_signatures()? {
        std::fs::write("stamped.pdf", doc.stamp_all_pages("Envelope ID: 1234")?)?;
    }
    Ok(())
}
```

## Positions

All positions are in points, 1/72 inch, in the page as it is displayed: the
origin is at the top left, y goes down, and the crop box and the rotation are
applied. Page numbers start at 1.

## Flattening and drawing

`Document::flatten` prepares a file for its values:

- What form fields and other annotations show becomes a part of the page, and
  they are removed. Links stay as bare areas.
- Scripts, other actions, embedded files, media and XFA forms are removed.
  Links to places in the document stay, and those to `http`, `https` and `mailto`
  addresses. One to a relative address stays only if the document names a web
  address as their base, since otherwise it leads to a file beside the document.
- A claim to conform to PDF/A or PDF/UA is removed, since it isn't true any more.
  The tags of the document stay.
- `DefaultGray`, `DefaultRGB` and `DefaultCMYK` are removed from all resources. Page
  images don't use them, but other viewers do, and could show something else. Colours of
  a colour-managed document may shift slightly.
  Content or an image that uses one of the three by its name is `CannotRewrite`, since
  viewers would show different colours then.
- Page images show an annotation with whatever state the content of the page leaves,
  such as a clip or an open layer. A page that leaves one, and has annotations with
  an appearance, is `CannotRewrite`.
- Forms, glyphs of Type 3 fonts, patterns, soft masks and appearances have to end as
  they began. Viewers don't agree on what one does to the content after it if it takes
  back a state that it didn't save, or leaves a layer, a text or a clip open. A file
  that has such a one anywhere is `CannotRewrite`, whether a page uses it or not, since
  viewers don't agree on that either. That holds for `draw` and `stamp_all_pages` too.
  All of this content together may take 128 MB when it is decoded (`TooComplex`), and
  the content of all pages the same.
- All content, that of pages too, has to be written by the letter of the standard where
  viewers would find different operators otherwise. `-EMC` or `5f` is `CannotRewrite`,
  and so is an operator that the standard doesn't have, or one with too few operands or
  operands of the wrong kind. Compressed data has to say where it ends.
- `sc`, `scn`, `SC` and `SCN` need exactly as many numbers as the colour space has parts,
  and the name of a pattern where it is one for patterns. Otherwise the page images can
  leave out what other viewers show, and it is `CannotRewrite`. So is a colour in a space
  that isn't in the resources of the page, or in those of the form itself. A form that
  sets a colour before it chooses a space has the one of what draws it, and is checked
  for each. Nothing says what a glyph of a Type 3 font has then, so it has to choose. An
  uncoloured pattern may only set black in gray: one viewer takes a light colour for
  less paint.
- An inline image is accepted if all viewers surely find the same end: its size has to
  follow from its own entries, and its data has to give exactly that many bytes and say
  where it ends. These are `CannotRewrite`:
  - one that has an entry twice, or by both its short and its long name
  - one with JPEG compression, or with a colour space that a page names in its resources but
    that viewers may not read alike, and any named one outside of page content
  - `EI` and white space inside the data, or `EI` after the last byte that the image needs
  - fax data in the content that isn't Group 4 with the mark at its end
  - one inside a layer, one drawn more than 100,000 points large or far away, and one in a
    form or a glyph that has marked content too: Ghostscript can take the data for
    operators there

So flatten a document before anybody looks at it, and render the page images from the
result. Then `draw` completes the very file that signers saw.

`Document::draw` puts texts, images, boxes and circles over the pages of such a
file. Texts are taken as `lay_out` of `signxline-core` made them, and their
fonts are embedded in part, so that they can be searched and copied. The
envelope's ID and the hash of its audit trail are written into the metadata.
The same input always gives the same bytes.

## What can go wrong

Every error is a `PdfError`. Errors and `Debug` output hold no text from the
document, so they can be logged.

- A file that needs a password is refused. One that opens with the empty
  password is accepted, and files written from it aren't encrypted.
- A damaged file opens if hayro can repair it. One whose page tree shows that
  pages are missing or in the wrong order is refused (`Malformed`), but not all
  damage can be noticed. The file can still be impossible to write again
  (`CannotRewrite`): the written file is compared with the original, and
  nothing may be lost or changed without being asked for. So try to write a
  file before you depend on it.
- Flattening and drawing refuse a file with signatures (`Signed`). Flattening
  also refuses one with a visible field or annotation that has no usable
  appearance (`FieldWithoutAppearance`, `AnnotationWithoutAppearance`), and one
  whose layers are shown in more than one way (`LayersNotSupported`).
- Drawing refuses a value that can't be drawn whole (`UnusableValue`): with a
  glyph that no font has, a damaged image, a text outside its area, or a place that
  isn't on the page.
  It gives `CannotRewrite` for a file that has annotations other than bare
  links, since they would be shown over the values.
- A document with too many glyphs or fields, too much text or page content, or
  a page tree that is too large, is `TooComplex`. Results are never cut short.

## Untrusted files

Run this crate in a separate process with limits on memory and time when the
files aren't trusted. A panic in a dependency is returned as an error. A
stack overflow, an endless loop or running out of memory can't be caught.

`flatten`, `draw` and `stamp_all_pages` count the bytes of all content that they read,
each step of a decoding, before they keep them: 128 MB for pages and 128 MB for what
pages draw. Pages that share content count it each. The limit was chosen by measuring.
A file of 330 KB that holds 132 MB of the slowest content that was found, many tiny
inline images, took 12 s to draw on, and 132 MB of other content 2 to 7 s. That is an
example, not a promise: a release build on a laptop with an Intel i7-12700H, with a load
of 3 to 9 from other programs. The largest ordinary document that was found has 63 MB, on
3,138 pages.

For everything else the limits above bound the results, not the work or the memory: a
compressed stream is decoded in full before its size is counted, so a small file can need
far more memory than any limit.

Opening a file can take very long too, even one that isn't damaged. hayro reads
parts of a file again and again, and the time can grow with the square of the
file's size. A file of 2.3 MB that was made for it took more than four minutes to
open in hayro alone, and other calls can take several times as long. So the time
limit must cover every call, also `open`.

Rust's panic hook runs before a panic is caught, and its message can quote the
document. A program that keeps its stderr should set a hook that prints no
message.

## Known gaps

- **Anchors** are searched in the order in which the text is drawn. They
  aren't found when the letters are drawn in another order, across two lines
  or table columns, or in text that is made bold by drawing each letter twice
  in turn.
- **Text that hayro leaves out** isn't found either: in forms nested more than
  50 deep, in tiling patterns, and text that isn't ASCII in a font that can't
  be loaded. Text in an embedded composite font without a `/ToUnicode` map
  has no known characters.
- **Type 3 glyphs** have a box without a height. In **vertical text** each
  advance is taken as 1 em.
- **Form fields** of XFA forms aren't read, only their AcroForm fallback.
- **The stamp** can only have printable ASCII characters.

## Tests

| Command | What it does |
|---------|--------------|
| `make test` | All tests, and a corpus of 99 files that are made in code |
| `make test-corpus` | Fetches 433 real and malformed PDFs at pinned commits, checks them, and runs them |
| `make fuzz` | Fuzzes opening, the anchor search, rewriting, and flattening with drawing, one minute each. Needs a nightly toolchain and cargo-fuzz, see the `Makefile` |
| `SIGNXLINE_BLESS=1 cargo test -p signxline-pdf --test render --test overlay` | Writes the golden images again. Look at each one before you commit it |

The design is in
[the Plan 1.4 specification](../../docs/superpowers/specs/2026-12-03-signxline-plan-1.4-pdf-engine-design.md),
and that of flattening and drawing in
[the Plan 1.6 specification](../../docs/superpowers/specs/2026-12-23-signxline-plan-1.6-completion-evidence-design.md).
