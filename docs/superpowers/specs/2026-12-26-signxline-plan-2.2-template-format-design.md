# signxline — Plan 2.2 Design: Template Format

- **Status:** Decided 2026-12-26, after a review by OpenAI Codex against the code, under the maintainer's general go-ahead of that
  day ("you don't need my approval"). The maintainer hasn't reviewed the calls
  in §10 one by one and can change any of them.
- **Item:** [Plan 2.2](../../paths/plan-2.2-template-format.md), issue
  [#12](https://github.com/occupysaas/signxline/issues/12)
- **Parent:** [roadmap](2026-11-06-signxline-roadmap-design.md) §3.6 and §7.2;
  [breakdown](2026-11-06-signxline-breakdown-estimates.md) §3
- **Used by:** Plans 2.3 (console), 2.4 (reflowed signing), 4.3 (editor), 4.4
  (starter library), 4.5 (import)

## 1. Purpose

Someone writes a contract once, with blanks and places to sign. Each time it is
used, the blanks are filled in, and a PDF comes out whose places to sign belong
to the right people. Nobody drags boxes.

### 1.1 Done when

1. A template in the format, with its variables filled in, renders to a PDF.
2. Its signing spots become ordinary fixed tabs for the right roles, at the places
   where the PDF leaves room for them. A test uploads such a PDF with its tabs
   through our own API, sends it, signs it, and finds each value inside its spot.
3. The PDF passes our own checks at upload, and the sealed file still validates.
   The unsigned PDF is PDF/A-2b; a completed one isn't, as today (D-0162).
4. The format is documented with a JSON Schema, so that the editor and the
   library can be built against it without reading Rust.

### 1.2 Out of scope

- The editor (4.3), the library's texts (4.4), import (4.5)
- Endpoints and storage: Plans 2.1 and 2.3 decide where the server takes this
  format. This plan delivers the crate that they call.
- The HTML of reflowed signing (2.4). §6 gives it the resolved document.
- Conditions, loops, computed values, images, footnotes, columns, merged table
  cells, justified text and hyphenation. Each can come with a later version.

### 1.3 What would make this a failure

- Something in a template is dropped silently, and a signer agrees to a text that
  the sender didn't see.
- A value that someone types changes the structure of the contract.
- A tab lies beside its line, or over text.

## 2. Approaches

### 2.1 How the page is laid out

| Approach | Trade-off |
|---|---|
| **A. Our own layout on `signxline-fonts` and `krilla` (chosen)** | More code to write. Shaping, two-way text, font fallback, tagged PDF/A-2b and page building exist already and draw the certificate today. We know each spot's place exactly, and a desktop preview can use the same crate. |
| B. Typst, as the roadmap proposes | The best typography for the least code. But its library always embeds citation styles and locales under CC BY-SA 3.0 (`hayagriva` 0.10.1, feature `archive`, about 3 MB of files; its `NOTICE` names the licence, and Typst 0.15.1 has no switch for it). Share-alike isn't among our approved licences, and `cargo deny` didn't report it, since the crate itself declares MIT/Apache-2.0. It would also bring 127 crates that we don't have, with a script interpreter and a WebAssembly runtime, to lay out paragraphs, lists and tables. |
| C. HTML and a browser or converter | Already used for uploaded HTML when a converter is configured. A server without one couldn't use templates, and places of spots would have to be searched in the result. |

The roadmap calls Typst "a call open to change" (§9). The format doesn't depend on
this choice: a template says what is there, not how it is drawn. If Typst drops
the embedded styles, B can replace A behind the same function.

### 2.2 The shape of the format

| Approach | Trade-off |
|---|---|
| **A. A small envelope around a ProseMirror document, with Tiptap's names (chosen)** | An editor needs next to no translation. Which attributes the chosen Tiptap release really writes is checked in 4.3, with files that it saved as fixtures; what differs is adapted there, not here. |
| B. Markdown with placeholders | Pleasant to write by hand, but tables, alignment and spots with settings need extensions of our own, and an editor has to convert both ways. |
| C. Text with `{{…}}` inside JSON | A typed value or a contract that contains `{{` becomes ambiguous. |

`{{client_name}}` and `{{sign: client}}` stay the way to *type* these in an editor
(roadmap §3.6). What is stored is a node.

## 3. The format

UTF-8 JSON, file ending `.sxl.json`, media type
`application/vnd.signxline.template+json`.

```json
{
  "format": "signxline-template",
  "version": 1,
  "title": "Mutual NDA",
  "language": "en-US",
  "page": { "size": "letter", "margin": 72, "font": "serif", "fontSize": 11 },
  "roles": [ { "id": "client", "name": "Client" } ],
  "variables": [
    { "id": "client_name", "label": "Client's name", "type": "text", "required": true }
  ],
  "notice": "This template is not legal advice.",
  "sources": [ { "title": "…", "author": "…", "url": "…", "licence": "CC-BY-4.0", "changes": "…" } ],
  "footer": { "pageNumbers": true },
  "body": { "type": "doc", "content": [ { "type": "paragraph" } ] }
}
```

Required: `format`, `version`, `title`, `language`, `page.size`, `roles`,
`variables` and `body`. A JSON object with the same key twice is refused.

| Field | Rules |
|---|---|
| `format`, `version` | Exactly these. A higher version is refused with a message of its own: "made for a newer signxline". |
| `title` | Required, 1–200 characters. The PDF's title. |
| `language` | A BCP 47 tag, required. The PDF's language, for screen readers. |
| `page.size` | `letter` or `a4`, required |
| `page.margin` | Points, 36–144 on every side. Default 72. |
| `page.font` | `serif` (default) or `sans` |
| `page.fontSize` | 8–16, default 11 |
| `roles` | 0–50. `id` as below; `name` 1–100 characters, unique, since the Templates API knows a role by its name (`roleName`). |
| `variables` | 0–500, see §3.2 |
| `notice` | Optional. For whoever fills the template in. **Not** part of the PDF. A library that wants a text in the contract writes it in the body. |
| `sources` | Optional, up to 20: where an adapted text comes from. `title`, `author`, `url`, `licence` (an SPDX name), `changes`; all but `changes` required. Not part of the PDF either. |
| `footer.pageNumbers` | Default true: "2 / 5", centred. |

An `id` is `[a-z][a-z0-9_]{0,63}`, unique among its kind.

**Unknown fields, nodes, marks and attributes are errors**, with the place in the
file (`/body/content/3/attrs/level`). Leaving something out silently is the
failure of §1.3. Attributes that Tiptap writes with `null` count as absent.

### 3.1 Nodes and marks

| Node | Attributes | Content |
|---|---|---|
| `doc` | | at least one block |
| `heading` | `level` 1–3, `textAlign` | inline |
| `paragraph` | `textAlign`: `left`, `center`, `right` | inline, may be empty: a blank line |
| `bulletList` | | `listItem`, at least one |
| `orderedList` | `start` 1–9999 (default 1), `type`: `1` (default), `a`, `A`, `i`, `I` | `listItem`, at least one |
| `listItem` | | a paragraph, then paragraphs and lists |
| `table` | | `tableRow`, each with the same number of cells, 1–12 |
| `tableRow` | | `tableCell` or `tableHeader` |
| `tableCell`, `tableHeader` | `colwidth`: absent, `null`, or one whole number from 1 to 4,294,967,295 in an array, as ProseMirror writes it; `colspan` and `rowspan` only as 1 | paragraphs and lists, at least one |
| `keepTogether` | | blocks other than `pageBreak` and `keepTogether`. Only directly in `doc`. Not split across pages if it fits on one: the signature block. |
| `pageBreak` | | Only directly in `doc` |
| `horizontalRule` | | Only directly in `doc` or `keepTogether` |
| `text` | | with marks `bold`, `italic`, `underline`, each at most once |
| `hardBreak` | | |
| `variable` | `id` | takes marks |
| `spot` | see §3.3 | |

"Block" is every node from `heading` to `horizontalRule` except `listItem`,
`tableRow` and the cells. Tables stand in `doc` or `keepTogether`, never in a list
or another table.

**Column widths** are weights: each column gets its number's share of the width.
All cells of a column that give one must give the same, and either every column
has one or none, which makes them equal.

**List letters** go on after `z` with `aa`, `ab`. Roman numbers up to 3999; a list
that would pass that is an error.

`left` and `right` are meant literally. A paragraph without `textAlign` starts
where its text starts: on the right for Arabic or Hebrew.

### 3.2 Variables

| Field | Rules |
|---|---|
| `id`, `label` | Required. The label is what the form shows, 1–200 characters. |
| `help` | Optional, up to 500 characters |
| `type` | `text`, `multiline`, `date`, `number`, `choice` |
| `required` | Default true |
| `default` | Optional; follows the rules of its type |
| `options` | For `choice`: 1–100 different texts |
| `format` | For `date`: `YYYY-MM-DD` (default), `MM/DD/YYYY`, `DD/MM/YYYY`, `DD.MM.YYYY`, `MMMM D, YYYY`, `D MMMM YYYY`; the last two with English month names, and only if `language` is English. For `number`: `plain` (default) or `grouped` (`1,234.50`), as English writes it, with the same limit. |

Values are given as JSON: `{ "client_name": "Ada Example" }`, all of them strings.
A date is given as `YYYY-MM-DD`, a number as decimal digits with an optional sign
and point; its digits are shown as given, never rounded.

A value is text and is never read as anything else: `{{sign: client}}` typed into
a blank is printed as those characters. Line breaks are allowed only in
`multiline`. Control characters are refused.

A variable that is used in the body but not declared is an error. One that is
declared but not used is allowed: an editor holds that state while someone writes.

Which value is taken: the given one, else the `default`. An empty string counts as
not given. A required variable without a value is a problem in `fill`; an optional
one prints nothing. A value for an unknown ID, and one that breaks its type's rules,
are problems also in `preview`.

- **Numbers:** `[+-]?[0-9]+(\.[0-9]+)?`, ASCII digits. `grouped` puts commas into the
  whole part, from the right, and changes no digit.
- **Dates** exist in the Gregorian calendar, years 0001–9999.
- **Line breaks:** CR LF and CR become LF. Each LF is a `hardBreak` in the result.
- **Characters** in values and in the template's texts follow the rule for drawn
  values in `signxline_core::layout`. Characters that force a direction (U+202A to
  U+202E, U+2066 to U+2069) are refused too: they can make a text read differently
  from what was typed. Marks such as U+200F and the joiners stay.

### 3.3 Signing spots

| Attribute | Rules |
|---|---|
| `id` | Required, unique. Becomes the tab's `tabLabel`. |
| `role` | Required, a declared role |
| `kind` | `sign`, `initial`, `date`, `name`, `title`, `company`, `email`, `text`, `checkbox` |
| `label` | What a `text` or `checkbox` asks for, 1–200 characters, required for those two, optional for `title` and `company`. Becomes the tab's `tooltip`. |
| `required` | Only for `text`, `title`, `company` (default true) and `checkbox` (default false; required means: must be ticked). Always written into the tab, whose own default differs. |
| `width` | Whole points, 24–400. Not for `sign` and `checkbox`. |

| Kind | Tab type | Size in points | Filled in by |
|---|---|---|---|
| `sign` | `signHere`, scale 1 | 140 × 40 | signer |
| `initial` | `initialHere` | 56 × 40 | signer |
| `date` | `dateSigned` | 120 × 17 | server: the day of signing |
| `name`, `email` | `fullName`, `emailAddress` | 120 × 17 | server |
| `title`, `company` | `title`, `company` | 120 × 17 | signer |
| `text` | `text` | 120 × 17 | signer |
| `checkbox` | `checkbox` | 12 × 12 | signer |

The sizes come from `tabs::default_size`, with `width` in the place of the first
number. A tab's pixel is a point (D-0002). `width` and `height` are always sent
where the type takes them (all but `signHere`): a tab without them may grow, or run
down the page, instead of staying in its room (D-0161).

Radio buttons, lists and number fields wait for a later version.

A spot stands in the line like a very large letter: its lower edge is the line's
baseline, its left and upper edges are on whole points. It makes its line as high as
it needs, is never split, and moves to the next line as a whole. If it doesn't fit
into an empty line of its cell or list item, or not inside the margins, that is an
error: completion would move such a tab.

**What is drawn:** a rule of 0.5 pt, 2 pt below the spot and so outside of it, since
a signature stands on the spot's lower edge. The line's height includes it. A
checkbox gets nothing in the final PDF, because completion draws its frame, ticked or
not. A preview draws both frames, and the label in small letters. Nothing else is
printed in the final PDF, so that a role's name never ends up under a signature.

**What the signer reads:** the signing page shows a tab's `tooltip` as its question
if there is one, else the `tabLabel`. Today it always shows the `tabLabel`, so that
someone would be asked to tick `accept_terms_2`. This plan changes that for all
envelopes (`signxline-signing`, `content.rs`), after a look at what DocuSign's public
documentation says about `tooltip`; the finding goes into `decisions.md`.

A template without a `sign` spot is valid. Whether an envelope needs one is the
sender's matter.

## 4. Limits

| | |
|---|---|
| File | 2 MiB of UTF-8 |
| Nodes, and depth | 20,000 and 32 |
| Lists inside lists | 6 |
| Spots | 1,000: the most tabs that one request takes |
| One value, all values | 10,000 characters, 1 MiB |
| Inline elements after filling in | 100,000 across the document, checked before expansion. Count each text run, hard break and spot once. |
| The text after filling in | 2 MiB. Counted before a value is copied, each time it is used: 20,000 uses of one long value would be 200 million characters. |
| Pages | 500 |
| Work | Shaping and breaking a paragraph is bounded by its length; no step tries again more often than there are lines. |

They are checked while reading, before memory is taken for the result. The depth
is checked by the reader itself, not by the stack.

## 5. The page

- **Fonts:** Liberation Serif or Sans from `signxline-fonts`, which gets the
  italic and bold italic files of the same release (OFL-1.1). Characters that
  they lack come from the configured fonts, as for values (D-0161), upright if
  there is no italic. A character that no font has is an error that names it and
  its place; a contract is never printed with a gap.
- **Lines** break where Unicode allows it (UAX #14, `icu_segmenter`,
  Unicode-3.0). A word longer than the line is broken between letters.
- **Page:** Letter is 612 × 792 pt, A4 is 595 × 842 (whole points, as the certificate
  has them).
- **Sizes, in units of the text size:** headings 1.6, 1.3 and 1.1, bold. Lines are
  1.35 high, more if a letter or a spot needs it. After a paragraph 0.6; before a
  heading 1.2 and after it 0.4; between list items 0.3. No space at the top of a page.
- **Lists:** 24 pt further in for each level. The marker ends 6 pt before the text.
  Bullets are •, ◦ and ▪, then again. An ordered marker is followed by a full stop.
- **Tables:** the full width, cells with 4 pt inside, borders of 0.5 pt. Header cells
  are bold.
- **Two-way text** is resolved over the whole paragraph, in which a spot counts as one
  neutral object. Only then is it cut into lines and shaped.
- **Page breaks**, strongest first: a `pageBreak`; a spot and its line stay whole;
  `keepTogether` moves to the next page if it fits there; a heading stays with the
  first two lines of what follows; no single line of a paragraph alone at the top or
  bottom of a page, if it has at least four. A rule that can't be kept on an empty
  page is dropped, never the content. Each step places something or ends with an error.
- **Table rows** are split only if they are higher than a page. The rows at a table's
  start that have only `tableHeader` cells are repeated on each page; spots aren't
  allowed in them, since a spot is one place. They aren't repeated if a row would have
  to be split for it, or if they take more than half a page. The pages of one row all
  have them or all don't. A header cell below them,
  in the first column, is the header of its row.
- **PDF/A-2b**, tagged: headings, paragraphs, lists, tables with their header cells,
  title and language. A paragraph across lines, spots or pages is one element with
  several pieces of content. Repeated header rows, page numbers and the rules under
  spots are artifacts. Pieces are closed before an artifact begins, since `krilla`
  can't nest them. What a spot is for has to be in the text beside it; the signing
  page has its own labels.
- **The date** in the PDF is given by the caller, since PDF/A asks for one. The crate
  never reads the clock.
- **The same input gives the same bytes**: the resolved document, the date, the fonts
  in their order, and the same build. A test compares two processes.

## 6. The crate

`crates/signxline-templates`. It reads no files and no network, and holds no
state. Whoever calls it for strangers' templates does so in a worker process with
limits, like all PDF work (1.4b).

```rust
pub fn parse(json: &[u8]) -> Result<Template, Problems>;

impl Template {
    pub fn fill(&self, values: &Values) -> Result<Filled, Problems>;
    pub fn preview(&self, values: &Values) -> Result<Draft, Problems>;
    pub fn to_json(&self) -> Vec<u8>;
}

/// `made_at` goes into the PDF as its date.
pub fn render(filled: &Filled, fonts: &Fonts, made_at: OffsetDateTime) -> Result<Rendered, RenderError>;
pub fn render_draft(draft: &Draft, fonts: &Fonts, made_at: OffsetDateTime) -> Result<Vec<u8>, RenderError>;

pub struct Rendered { pub pdf: Vec<u8>, pub pages: u32, pub spots: Vec<PlacedSpot> }
pub struct PlacedSpot { /* id, role, kind, label, required, page from 1, x, y, width, height */ }

impl Rendered {
    /// By role ID: each tab's type and its fields, as a request would give them.
    pub fn tabs(&self, document_id: &str) -> BTreeMap<RoleId, Vec<(TabType, TabInput)>>;
    /// The same as the JSON of a recipient's `tabs`.
    pub fn tabs_json(&self, document_id: &str) -> BTreeMap<RoleId, serde_json::Value>;
}
```

- Check structure before meaning. Only check meaning if the structure passes.
  `Problems` holds the first 100 problems from the failing stage in file order
  and the count of any others from that stage.
  Each has the place (a JSON pointer, or a variable's ID), a stable code, and a
  sentence for people, so that a form can show it beside its blank.
- `Filled` is the resolved document: a tree in which variables are text, already
  formatted, and spots are still nodes. It can be stored and read again
  (`serde`, with a version of its own). Plan 2.4 needs that: it makes the reflowed
  page from what was sent, not from a template that may have changed, and finds each
  spot's tab by its `tabLabel` and role.
- A `Draft` is another type. Its PDF has "DRAFT" across each page and gives no tabs,
  and missing values are shown as their label in square brackets. Nobody sends one by
  mistake; uploading the file by hand can't be prevented.
- The tabs are ordinary fixed ones: no anchors, no `transformPdfFields`, no values and
  no IDs of their own. Whoever sends uploads the PDF as a document, makes a signer for
  each role, and gives it the role's tabs.
- **Values that the server fills in** may be too long for a narrow spot: a name of 100
  characters, or a font that lacks a letter. The send finds that out, since it tries
  the completion with the known names and addresses (Plan 1.6). A test shows that such
  a send is refused, and names the field.
- An example program, `cargo run -p signxline-templates --example render`, turns a
  template and a file of values into a PDF and the tabs' JSON. The library's
  authors (4.4) need no server.

**What the other plans take from this**

| Plan | |
|---|---|
| 2.1 | Works without this format. If it stores native templates, it keeps the JSON; the envelope gets the PDF and its tabs. A role's `name` is its `roleName`. Document IDs are given out before `tabs` is called. Variables aren't tab values, and `setTemplateTabValues` doesn't touch them. |
| 2.3 | Shows the final PDF and sends exactly that one, with its tabs. After any change it renders again. |
| 2.4 | Reads the stored `Filled`. If somebody moved fields afterwards, it shows the pages instead. |
| 4.3 | Defines its nodes for `variable`, `spot`, `pageBreak` and `keepTogether`, gives a copied spot a new ID, and turns `{{…}}` into nodes while typing. |
| 4.4 | Requires `notice` for each of its templates, and `sources` for adapted ones, and shows both before a template is used. `NOTICE` names the sources as well. |

The schema is `docs/template-format/v1.schema.json`, and
`docs/template-format/README.md` explains the format with one complete example.
What a schema can't say (an undeclared variable, two spots with one ID) stands
there as a list.

## 7. Versions of the format

- What version 1 accepts, every later signxline accepts and reads the same way.
  The wording and the order never change; line and page breaks may.
- An addition to the format is a new version, even a small one, since an older
  program has to refuse what it doesn't know.
- `to_json` writes the lowest version that holds the content.
- An envelope keeps its PDF, never only the template: a later release can't change
  what somebody signed.

## 8. Tests

| Kind | What |
|---|---|
| Format | Each rule of §3 and §4 with a wrong and a right example. The schema accepts and refuses the same files, as far as it can say it. Reading and writing gives the same document. |
| Fuzzing | `parse`, and `fill` with `render` on small documents: no panic, limits hold. In the workspace of the other targets. |
| Values | `{{…}}`, HTML, right-to-left marks, long words, control characters, each number and date format, 29 February |
| Layout | Text is found in the PDF in reading order. No line leaves the margins. The rules on page breaks, each with a case at the edge. Letter and A4. Mixed Arabic and English, Chinese with a configured font. |
| Spots | No spot overlaps text or another one, for random documents. Role, kind, label and `required` arrive in the right tab. |
| Whole path | Rendered, uploaded, sent (at once, and from a draft), signed through the API, sealed. Reserved room, stored tab, area of completion and drawn value are the same place. Ticked and unticked boxes, left out and refused answers. |
| Reading order | From the tags, not from the places of letters |
| PDF | veraPDF for PDF/A-2b in the Validators workflow; no refusal by `signxline-pdf`; same bytes twice |

No test measures time.

## 9. Order of work

1. The model, `parse`, `to_json`, the schema and its document
2. `fill` and `preview`
3. Italic fonts in `signxline-fonts`: its choice of a font gets a style; what values use today doesn't change
4. Lines: runs with marks, breaks, spots
5. Blocks and pages: paragraphs, headings, lists, tables, page breaks, tags
6. `tabs`, the question on the signing page, the whole path through the API, the
   example program
7. Fuzzing, validators, D-0220 and the following, `CHANGELOG.md`

One pull request, `Closes #12`.

## 10. Decisions

| | Decision | Why |
|---|---|---|
| D-0220 | Our own layout, not Typst | §2.1: share-alike data inside, and what it would bring along |
| D-0221 | Unknown parts are errors; every addition is a new version | A signer must see all that the sender wrote |
| D-0222 | Values are plain text and never parsed | A value can't change the contract |
| D-0223 | Only English month names and number grouping in version 1 | Other languages get formats without words; a table of month names for each language can follow |
| D-0224 | `notice` and `sources` aren't printed | "Not legal advice" is for the person who fills the template in; in a signed contract it would confuse |
| D-0225 | A spot prints only a rule below it | Text or a line in a signature's room can hide part of it |
| D-0226 | The signing page asks with a tab's `tooltip`, else its `tabLabel` | A name for programs says nothing to a signer |

What the maintainer should look at first: D-0220, since it departs from the
roadmap, and D-0224, since attribution of an adapted text then has to be given
wherever the template is offered (CC BY 4.0 asks for it "in any reasonable
manner").
