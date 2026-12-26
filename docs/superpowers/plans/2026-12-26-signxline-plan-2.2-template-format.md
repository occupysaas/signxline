# Plan 2.2 Template Format Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A crate that turns a contract template with blanks and signing spots into
a PDF and the tabs for its signers.

**Architecture:** `signxline-templates` reads the JSON into a checked model, puts the
values in (`Filled`), lays the result out on pages with `signxline-fonts` and draws it
with `krilla`. Spots keep their place from layout to tab. The server gets no endpoint.

**Tech Stack:** Rust, serde_json, krilla 0.8, harfrust/skrifa through
`signxline-fonts`, unicode-bidi, icu_segmenter 2.4 (new, Unicode-3.0)

**Spec:** [2026-12-26-signxline-plan-2.2-template-format-design.md](../specs/2026-12-26-signxline-plan-2.2-template-format-design.md)

## Global Constraints

- The spec's §3 to §7 hold word for word. Its numbers aren't repeated here.
- Unknown fields, nodes, marks and attributes are errors with their place.
- No clock, file, network, environment or random number in the crate.
- No panic on any input: no `unwrap` on something that input decides.
- No new licence. Every new dependency is named in the pull request with its licence.
- Nothing from a DocuSign product. No code from AGPL or GPL software.
- No test measures time. A test that needs a bound counts work, bytes or pages.
- What values look like today (D-0161) doesn't change: the tests of `signxline-fonts`,
  `signxline-certificate` and `complete.rs` stay as they are.
- Commits are signed off. One pull request, `Closes #12`.

## Review Focus

1. A name with an apostrophe, an accent or Arabic letters in the middle of an English
   sentence: words in the right order, no letter missing (Task 4).
2. A very long value in a table cell or beside a spot: it wraps, and the spot stays
   inside the cell, or there is an error that names it (Tasks 4 and 5).
3. A value that looks like markup, `{{sign: client}}` or `<b>`: printed as typed
   (Task 2).
4. A signature block at the end of a full page: moves as a whole, and each spot's page
   number is the new one (Task 5).
5. An unticked optional checkbox and an empty optional text: the envelope completes,
   and nothing stray is drawn (Task 6).

---

### Task 1: The format

**Files:**
- Create: `crates/signxline-templates/{Cargo.toml,src/lib.rs,src/model.rs,src/parse.rs,src/problem.rs}`
- Create: `docs/template-format/{v1.schema.json,README.md,example.sxl.json}`
- Modify: `Cargo.toml` (member and dependency), `Cargo.lock`
- Test: `crates/signxline-templates/tests/{parse.rs,schema.rs}`, `tests/files/`

**Interfaces — Produces:**
- `pub fn parse(json: &[u8]) -> Result<Template, Problems>`, `Template::to_json(&self) -> Vec<u8>`
- `pub struct Problems { pub first: Vec<Problem>, pub more: usize }`
- `pub struct Problem { pub place: String, pub code: Code, pub text: String }`; `Code` is
  an enum with `as_str()`, stable
- `Template` with read access to `title`, `language`, `page`, `roles`, `variables`,
  `notice`, `sources`, `footer`, `body: Vec<Block>`; the enums `Block`, `Inline`,
  `Marks`, `Spot`, `SpotKind`, `Variable`, `VariableType`

- [ ] **Step 1: Failing tests.** One table of `(name, JSON change, place, code)` with a
  wrong case for every rule in spec §3 and §4, among them: a key given twice, version
  2, an unknown attribute, `null` attributes accepted, a table in a cell through a
  list, two spots with one ID, a spot in a repeated header row, an undeclared variable
  and role, conflicting `colwidth`, depth 33, 20,001 nodes, a file of 2 MiB + 1. 101
  problems give 100 and `more == 1`. `parse(to_json(parse(x))) == parse(x)` and
  `to_json` is the same twice.
- [ ] **Step 2:** `cargo test -p signxline-templates` — FAIL.
- [ ] **Step 3:** Read with a `Deserializer` of our own visitors, so that keys given
  twice, depth and the number of nodes are seen while reading. Then one pass for what
  needs the whole file.
- [ ] **Step 4:** The schema and `README.md` with the example; `schema.rs` checks every
  file of the tables against the schema (a small checker in the test for the keywords
  that the schema uses; no new dependency that isn't on the licence list). The rules
  that a schema can't say are listed in the README, and the test names them.
- [ ] **Step 5:** PASS. Commit: `feat(templates): the format`.

### Task 2: Values

**Files:** Create `src/fill.rs`, `src/values.rs`; Test `tests/fill.rs`

**Interfaces — Produces:**
- `pub type Values = BTreeMap<String, String>`
- `Template::fill(&self, &Values) -> Result<Filled, Problems>`,
  `Template::preview(&self, &Values) -> Result<Draft, Problems>`
- `Filled` and `Draft`: `title`, `language`, `page`, `footer`, `roles`,
  `body: Vec<FilledBlock>`; `Filled` has `serde` with `"version": 1`

- [ ] **Step 1: Failing tests.** Every number and date format with its example from the
  spec; `-0.50` grouped stays `-0.50`; `1234567.10` gives `1,234,567.10`; `2028-02-29`
  passes, `2027-02-29` doesn't; empty string counts as not given; default; unknown ID;
  U+202E refused, U+200F kept; CR LF becomes one break; `{{sign: client}}` and `<b>`
  stay text; the 2 MiB limit is met by 300 uses of a 10,000-character value without
  the memory for it (count bytes, don't measure); a `Filled` read back is equal.
- [ ] **Step 2:** FAIL. **Step 3:** Implement. **Step 4:** PASS.
- [ ] **Step 5:** Commit: `feat(templates): fill in values`.

### Task 3: Italic fonts

**Files:** Modify `crates/signxline-fonts/src/lib.rs`, `fonts/README.md`, `NOTICE`;
add the italic and bold italic files of Sans and Serif, of the release that
`fonts/README.md` names. Test: `crates/signxline-fonts/tests/`

**Interfaces — Produces:** `Fonts::styled(&self, name: &str, bold: bool, italic: bool) -> Vec<FontId>`;
`chain(name, bold)` gives what it gave before

- [ ] **Step 1: Failing tests.** `styled("serif", …)` gives four different first fonts;
  `chain` is unchanged, by the hashes; the rest of the chain is the same as for
  upright; a script that only an extra font has comes from it, upright.
- [ ] **Step 2:** FAIL. **Step 3:** Implement. The files come with their SHA-256 in
  `fonts/README.md`. **Step 4:** PASS, and all tests of the crates that use fonts.
- [ ] **Step 5:** Commit: `feat(fonts): italic`.

### Task 4: Lines

**Files:** Create `src/line.rs`; Test `tests/line.rs`

**Interfaces — Produces:** `pub(crate) fn lines(inlines: &[FilledInline], width: f32, style: &Style, fonts: &Fonts) -> Result<Vec<Line>, RenderError>`;
`Line { height, baseline, pieces: Vec<Piece> }`, `Piece::{Glyphs { x, font, size, underline, … }, Spot { x, index }}`

- [ ] **Step 1: Failing tests.** Breaks at spaces, after hyphens, not before a full
  stop; Chinese between characters with a test font; a word longer than the line
  breaks at grapheme borders; marks in the middle of a word don't break shaping
  across the word's other letters more than needed; English with an Arabic name, and
  the reverse, in visual order; a spot is one neutral object and never split; a spot
  wider than the line is `RenderError::SpotTooWide` with its ID; spot edges are whole
  numbers; a missing letter is an error with the character; no piece passes `width`
  (random texts with a fixed seed); work grows with the length: count the calls of
  shaping for n and 2n.
- [ ] **Step 2:** FAIL. **Step 3:** `icu_segmenter` with its line rules, `unicode-bidi`
  over the whole paragraph, shaping by `Fonts::shape`. **Step 4:** PASS.
- [ ] **Step 5:** Commit: `feat(templates): lines`.

### Task 5: Pages

**Files:** Create `src/page.rs`, `src/draw.rs`; Test `tests/render.rs`

**Interfaces — Produces:** `render`, `render_draft`, `Rendered`, `PlacedSpot`,
`RenderError` as in spec §6

- [ ] **Step 1: Failing tests**, reading the PDF back with `lopdf` and
  `signxline-pdf`: text by tags in the order of the file; sizes of Letter and A4;
  nothing outside the margins; each rule of §5 on page breaks, with a case that just
  fits and one that just doesn't; a header row on each page, tagged once; a row higher
  than a page; 501 pages are refused; the rule under a spot is 2 pt below its
  rectangle; no spot meets text or another one, for 200 random documents with a fixed
  seed; the draft has "DRAFT" on each page; same bytes from two processes;
  `signxline-pdf` accepts it as an upload.
- [ ] **Step 2:** FAIL. **Step 3:** First place everything (pages of positioned lines),
  then draw. No drawing decides a place. **Step 4:** PASS.
- [ ] **Step 5:** Commit: `feat(templates): pages`.

### Task 6: Tabs and the whole path

**Files:** Create `src/tabs.rs`, `examples/render.rs`; Modify
`crates/signxline-signing/src/content.rs` and its tests; Test
`crates/signxline-templates/tests/tabs.rs`, `apps/signxline/tests/templates.rs`

**Interfaces — Produces:** `Rendered::tabs`, `Rendered::tabs_json` as in spec §6

- [ ] **Step 1: Failing tests.** Each kind gives its tab type, size, `tooltip`,
  `required`; `signHere` has no `width`. In `apps/signxline`: render, create and send
  in one request, and as a draft that is sent later; two roles; the signing page's
  question is the label; sign with a ticked and an unticked box and an empty optional
  text; complete; each value's drawn box is inside its spot; the sealed file is valid.
  A name too long for its spot is refused at sending, with the field named.
- [ ] **Step 2:** FAIL. **Step 3:** Implement; the signing page asks with `tooltip`,
  else `tabLabel` (D-0226). **Step 4:** PASS.
- [ ] **Step 5:** Commit: `feat(templates): tabs for the signers`.

### Task 7: Fuzzing, validators, documents

**Files:** Modify the fuzz workspace of `crates/signxline-pdf/fuzz` or add
`crates/signxline-templates/fuzz` as the others are; `.github/workflows/fuzz.yml`,
`tests/validators/`, `docs/compat/decisions.md`, `docs/compat/matrix.md`,
`CHANGELOG.md`, `README.md`, `docs/paths/README.md`

- [ ] **Step 1:** Targets `template` (parse, write, parse) and `template_render`
  (small documents through `render`), with the example as a seed. Each runs for a
  minute without a finding.
- [ ] **Step 2:** The Validators workflow makes the example's PDF in both sizes and
  asks veraPDF for 2b: this one must pass.
- [ ] **Step 3:** D-0220 to D-0226, the changelog, what is free now.
- [ ] **Step 4:** All suites on GitHub, a review of the whole branch, the pull request.
