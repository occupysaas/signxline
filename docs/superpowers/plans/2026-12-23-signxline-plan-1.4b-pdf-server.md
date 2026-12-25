# Plan 1.4b — PDF engine in the server Implementation Plan

> **For agentic workers:** implement this plan task by task, as
> CONTRIBUTING §4 describes (for example with
> `superpowers:subagent-driven-development` or `superpowers:executing-plans`).
> Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An SDK puts tabs of the 18 types on an envelope's PDF documents, by
position, by anchor text or from the PDF's own form fields, reads them back
through every path of spec §1, and gets each page's size and image. Every
byte of a document is parsed in a child process with CPU-time, memory and
wall-clock limits, so a hostile file fails its request and the server answers
the next one.

**Architecture:** No new crate. `signxline-core` gains the tab model, the
numerical values, anchor placement, the transform mapping and the page-image
size rule, all pure functions on plain numbers and strings. `signxline-store`
gains one migration, new row types read and written by new `Tx` methods (the
rows of Plan 1.3 keep their fields), and `storetest` cases. `signxline-api`
gains the trait `Renderer` with its request and result types, the new
`Preparer`, the eight operations, the tab parts of the existing ones, the
`prepare_envelope` job body and the page-image cache. `apps/signxline` gains
the hidden `render-worker` subcommand, the frame protocol, `RenderPool`, the
`render` configuration, the build ID, the metrics and the job handler.
`crates/signxline-pdf` does not change: only its public API, as merged, is
used.

**Tech Stack:** as Plan 1.3 (Rust as `rust-toolchain.toml` pins it, edition
2024; tokio, axum 0.8, sqlx 0.9, serde, serde_json, time, tracing, metrics).
New direct dependencies, all already in `Cargo.lock` and under licences of
the first bullet of "Approved licences" in `CLEAN_ROOM.md`, and accepted
by the maintainer on 2026-12-24 (spec §18 question 3):

| Crate | Version in the lock | Licence | Where | Why |
|---|---|---|---|---|
| `signxline-pdf` | path | Apache-2.0 | `apps/signxline` (normal), `signxline-api` (dev) | the child calls the library; the in-process test `Renderer` |
| `rustix` | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | `apps/signxline`, under `[target.'cfg(unix)'.dependencies]`, features `process`, `thread` | `setrlimit`, `getppid` (Unix), `set_parent_process_death_signal`, `set_no_new_privs` (Linux) without `unsafe` |
| `sha2` | 0.11.3 | MIT OR Apache-2.0 | `apps/signxline` | the build ID (spec §9.2) |
| `png` | 0.18.1 | MIT OR Apache-2.0 | `apps/signxline` (normal), `signxline-api` (dev) | the child encodes page images; the in-process test `Renderer` does the same |

No other crate becomes a dependency of any crate, normal or dev. The root
`Cargo.toml` gains two `[workspace.dependencies]` entries,
`signxline-pdf = { path = "crates/signxline-pdf" }` and
`rustix = { version = "1.1", features = ["process", "thread"] }`; `sha2`
is there already, and `png = "0.18"` moves out of the "# Dev and test only."
group, as `apps/signxline` now uses it in normal code. `deny.toml`,
`.github/`, `scripts/`, `rust-toolchain.toml` and `CLEAN_ROOM.md` are
changed by no task.

**Spec:** [`docs/superpowers/specs/2026-12-22-signxline-plan-1.4b-pdf-server-design.md`](../specs/2026-12-22-signxline-plan-1.4b-pdf-server-design.md)
("the spec" below), with its sources: the
[Plan 1.4 design](../specs/2026-12-03-signxline-plan-1.4-pdf-engine-design.md),
the [sub-project 1 design](../specs/2026-11-06-signxline-sp1-core-api-design.md)
("SP1 design") and the
[Plan 1.3 design](../specs/2026-12-18-signxline-plan-1.3-contract-envelopes-design.md).
Where this plan and the spec differ, the spec wins and the plan is
corrected; the points where the plan had to read the spec are listed under
"Readings of the spec".

**How this was written:** without the Superpowers plugin, on Claude Opus 5.5,
from the spec and the code on upstream `main` at `2f6c2f4`. It is reviewed by
a separate strong-model pass before Task 1 starts. It was amended after
Task 8 for the maintainer's answers of 2026-12-24 (spec §18): Task 11a
(form data) and the code `ANCHOR_TAB_STRING_NOT_FOUND`; and after Task 12
for spec §9.5 and §9.6, which fall to this plan because Plan 1.7 merged
first: Task 13a.

## Global Constraints

- Names in `code` that `main` does not have yet are new. The task that first
  lists a name introduces it; every other name is from `main` at `2f6c2f4`.
- Every dependency's licence is on the "Approved licences" list of
  `CLEAN_ROOM.md`. `make deny` enforces it with `deny.toml` unchanged. Never
  add an exception. The pull request names each new direct dependency with
  its licence and reason (the table above).
- `signxline-core` does no I/O and does not depend on `signxline-pdf`.
  `signxline-api` depends on `signxline-pdf` and `png` as dev-dependencies
  only, and gains no `metrics` dependency: it reports what the app counts
  (cache hits and misses) through `Renderer::observe_cache` (Task 7), which
  `RenderPool` in `apps/signxline` implements. `serve` can only build `RenderPool`, because
  `ApiState::new` takes an `Arc<dyn Renderer>` and the app has no other one.
  `signxline-pdf` is not changed.
- **Nothing of a document leaves its place.** No tab value, label, anchor
  string, form-field name or value, page text or pixel in a log line, an
  error message, a metric label, an audit detail or `Debug` output. Every new
  type that holds one has a hand-written `Debug` that shows lengths and IDs
  only, with a unit test (spec §13).
- **One account, one sender.** Every new `Tx` method takes the account and
  the `Viewer` and filters by both in SQL, as Plan 1.3's do (spec §12).
  The `prepare_envelope` job writes as the system: it builds its `Viewer`
  from the envelope's sender, which its payload names, and its audit events
  have `Actor::System`.
- **Every write is one transaction with its audit event**, a
  compare-and-set on `envelope.version` (D-0137), through `write.rs`. Blob
  objects (working copies, page images) are put before the transaction and
  deleted, best effort, when it does not commit. Rendering, PNG encoding,
  base64 and every worker request run with no transaction open. Two writes
  are exceptions on purpose: the page-image cache insert (Task 12), which
  no answer shows, and the first storing of a document's page list by a
  read (spec §8.2), which adds `pages` to what `GET …/documents` answers,
  but only facts of the document's bytes that any read would derive the
  same way; neither changes anything a caller set. Each is one conditional
  insert (`ON CONFLICT DO NOTHING`), with no compare-and-set, no version
  change and no audit event.
- **The rows of Plan 1.3 keep their fields.** `EnvelopeRow`, `DocumentRow`,
  `RecipientRow`, `Includes` and `PreparedInput` do not change, so the
  existing struct literals and whole-row comparisons in tests stay as they
  are. The new columns are read and written through new row types and new
  `Tx` methods (Task 6).
- **Strings where the contract says string**, in requests and responses, as
  in Plan 1.3; the contract check runs on every JSON response of every HTTP
  test.
- Every storage-backed behaviour is a `storetest` case on SQLite and
  PostgreSQL. A rule that must hold under concurrency (one preparation per
  version, one cached image per key) is one conditional statement or a
  unique key, never read-then-write.
- **The migration's number.** The spec writes `NNNN_pdf_server.sql`,
  numbered as the next free number while the work runs. The store cannot
  load a placeholder: each driver's `MIGRATIONS` entry has an
  integer `version` and an `include_str!` of the file,
  `tests/migration_files.rs` parses the file's four digits and wants
  versions 1, 2, 3 without gaps, and `scripts/check-migrations.sh` wants
  `NNNN_<name>.sql` without gaps. So, as Plan 1.3 did with `0004`, the files
  are `0005_pdf_server.sql`, the next number after `main`'s `0004`, in both
  folders, with `Migration { version: 5, name: "pdf_server", … }` in both
  lists. No other code or test names the number: tests reach the schema
  through `migrate()`, and the one test that needs the schema as it was
  before this migration (`migration_blocks_transform_drafts`, Task 6)
  takes every migration but the last, this plan's
  (`migrate_with(&store.migrations()[..store.migrations().len() - 1])`), so
  it still holds after a renumber, with whatever `main` gained before it.
  At merge, if `main` has gained a `0005`, both files
  and both entries are renamed together (CONTRIBUTING, "Migration numbers");
  `migration_files.rs` and the check script verify it.
- Decision entries take D-0003 and D-0145 to D-0149 only (spec §17). A
  further point goes into the entry it belongs to; the tasks below say which.
- **Clean room.** Behaviour comes from the spec, the MIT-licensed spec file
  at `docusign/OpenAPI-Specifications` commit `858a3ae5`, and the public
  pages spec §16 lists, read in our own words. Identifiers from the spec file
  (field names, enum values such as `Size12` or
  `CSym_1_Comma_234_Comma_567_Period_89`, ISO 4217 codes) are facts and may
  be listed; its prose is never copied. No SDK code. No request to any
  DocuSign account or service; the SDK smoke runs the SDKs against a local
  signxline only.
- **Linux tests.** Tests that run the worker binary or rely on resource
  limits are `#[cfg(target_os = "linux")]` (spec §14). On other systems the
  test configs that start `serve` set
  `render.allow_unenforced_memory_limit: true` (Task 8).
- Long runs follow `AGENTS.md`, "Long-running test suites".
- Every commit is signed off (`git commit -s`). Each task ends with
  `make lint`, `make deny` and
  `make test`, plus `make test-pg` when it touches the
  store, `make test-s3` when it touches blobs, and
  `scripts/check-migrations.sh upstream/main HEAD` right after the commit
  that adds the migration (the script compares commits, so it sees the
  migration only once it is committed; Task 6). A task that touches a safety-critical file (`Cargo.toml`,
  `Cargo.lock`, `crates/signxline-store/migrations/`, or code on the
  authentication path or handling signatures, keys, sealing or tokens) gets a
  strong-model review of its full staged diff, with no must-fix finding
  open, before its commit; the task says so, and the pull request lists
  each review.

## Delivery

One pull request from `plan-1.4b-pdf-server` against `main`, saying
`Closes #6` (`AGENTS.md`, "Other rules"). Each task below is one commit that
builds and passes the checks. Together they follow the commit list of spec
§15; its "preparer and job" commit is split into Tasks 9, 9a to 9d and 10, and its
core commits are four (Tasks 2 to 5). The branch also carries the spec
(`f0c4f11`), any reviewed spec change from Task 1, and this plan. A pushed
branch is never rebased; if `main` moves, it is merged in (`git merge`, then
`git commit -s --no-edit` if the merge stops, and the sign-off checked).
Never stacked or partial pull requests.

## Review Focus

1. **A PDF that takes the server down.** Task 8
   (`cpu_limit_kills_and_pool_recovers`, `wall_limit_kills_and_pool_recovers`,
   `memory_limit_aborts_and_pool_recovers`, `child_dies_with_its_parent`,
   `reply_over_cap_kills_child`, `caps_through_the_pool`,
   `sigkill_not_sent_is_crashed`), Task 7 (`orphan_child_exits_at_once`,
   `open_of_80000_pages_is_too_large`).
2. **A tab or a page image across accounts or senders.** Task 6
   (`tabs_filter_by_viewer`, `page_image_rows_filter_by_viewer`), Task 11a
   (`form_data` in `every_api_operation_isolated`), Task 13
   (`every_api_operation_isolated`, `cached_image_not_served_across_accounts`).
3. **A value, an anchor string, a field name or pixels in a log, an error
   or `Debug`.** Task 13 (`create_with_tabs_logs_no_values`), Tasks 2 to 5
   and 7 to 9c (`*_debug_hides_*`), Task 11a
   (`form_data_item_debug_hides_values`), Tasks 9b and 9c
   (`error_messages_name_ids_only`).
4. **An envelope sent with an anchor that was not found.** Task 9b
   (`send_with_tabs_refused_until_9c`, the interim refusal), Task 9c
   (`anchor_not_found_fails_send`), Task 11 (`after_send_anchor_not_found_fails_item`).
5. **A stale page image, or two preparations that both win.** Task 6
   (`page_image_insert_only_for_current_blob`, `preparation_cas_races_tab_change`,
   `page_image_insert_races_working_copy`, `page_image_insert_races_document_change`,
   `pages_insert_races_document_change`),
   Task 12 (`no_stale_image_after_working_copy`, `render_racing_preparation_inserts_nothing`).
6. **A document accepted at send that 1.6 could not stamp.** Task 9c
   (`stamp_check_failure_fails_send`).
7. **A field that would change what is signed, silently dropped.** Task 9b
   (`refused_tab_lists_and_fields_name_themselves`, `document_tabs_refused`,
   `apply_anchor_tabs_false_refused`).
8. **A signed form transformed after all.** Task 9c (`signed_form_refused`,
   `signed_wins_over_later_errors`).
9. **A form field's value stored in a sender's tab without the checks a
   sent value gets.** Task 5 (`label_match_value_checked`,
   `label_match_unsettable_type_fails`, `label_match_two_tabs_fail`), Task
   9c (`transform_label_match_checked`).

## Existing assertions affected

The plan changes these existing assertions, helpers or test calls, and no
others. In each case a count or an exhaustive list grows by what the plan
adds; no existing case, value or check is removed or relaxed, except in the
one row marked "needs sign-off before Task 9". Each is named again in the
task that changes it.

| Test or helper | File | Change | Why |
|---|---|---|---|
| `routes_match_contract` | `crates/signxline-api/tests/http.rs` | `assert_eq!(ROUTES.len(), 29)` and `assert_eq!(ops.len(), 29)` become 36 | spec §4: seven new operations, 36 in all (Task 1). The test still compares every route with the contract. |
| `routes_match_contract` | `crates/signxline-api/tests/http.rs` | the two assertions, 36 after Task 1, become 37 | spec §4 and §5.8: `FormData_GetFormData`, 37 in all (Task 11a). The test still compares every route with the contract. |
| `fill` | `crates/signxline-api/tests/http.rs`, `apps/signxline/tests/isolation.rs` | each gains `.replace("{pageNumber}", "1")` | the new path parameter of `Pages_GetPageImage` (Task 1); the other replacements stay |
| `listed` | `crates/signxline-api/tests/http.rs` | its exhaustive `match` gains the five new `ApiError` variants | it does not compile otherwise; it exists to force this (Task 9b) |
| `error_codes_listed` | `crates/signxline-api/tests/http.rs` | `ALL_CODES.len()` and `distinct.len()` 25 become 29; five cases added: one for each new code and one for `InvalidParameterAt` (code `INVALID_REQUEST_PARAMETER`, `400`) | four new codes and one new variant, spec §11.2 (Task 9b); the existing cases do not change |
| `get_envelope_fields` | `crates/signxline-api/tests/envelopes.rs` (the `assert_eq!(keys(&envelope), BTreeSet::from([…]))` at lines 1017 to 1032 on `main`) | the exact key set of `GET /envelopes/{envelopeId}` gains `envelopeIdStamping`; it stays an exact set (`assert_eq!` on the whole set), no key leaves it, and the test's other assertions do not change | spec §4: `GET` now answers the field, `"true"` or `"false"`, on every envelope (Task 9). A list that grows: the assertion still fails on any key missing or added beyond the contract's, so it checks as much as before |
| `ignored_fields_accepted_and_logged_once`; the unit tests `ignored_fields_found_and_others_skipped` and `update_notes_the_ignored_fields` | `crates/signxline-api/tests/envelopes.rs` (lines 833 to 868 on `main`), `crates/signxline-api/src/fields.rs` (lines 982 to 994 and 1036 to 1052 on `main`) | **A list that shrinks; needs sign-off before Task 9.** `IGNORED_FIELDS` loses `envelopeIdStamping` (`[&str; 5]` becomes `[&str; 4]`). On `main` it is the list of all three checks: `check_fields` (create), `check_update_fields` (`PUT /envelopes`) and `check_documents_fields` (`PUT …/documents`). From Task 9 the first two keep using it, and `check_documents_fields` uses a new `DOCUMENTS_IGNORED_FIELDS`, the five fields of today in today's order, so `PUT …/documents` still logs the field (spec §4, no new behaviour there). The three tests iterate `IGNORED_FIELDS` and test the first two checks only (`ignored_fields_accepted_and_logged_once` a create through HTTP, `ignored_fields_found_and_others_skipped` `check_fields`, `update_notes_the_ignored_fields` `check_update_fields`); their code does not change, and each loses the case of that field, exactly where the operation it tests now stores it. No test of `check_documents_fields` iterates either list (its cases in `fields.rs`, lines 1123 to 1327 on `main`, name their fields), so none changes | spec §4: the field is now stored and answered on create and `PUT /envelopes`, not ignored. Task 9 adds `envelope_id_stamping_stored`, which covers the field there at least as strongly (accepted, stored, answered, not logged as ignored, a wrong type refused), and two tests that it is still ignored and logged on `PUT …/documents` (`documents_still_note_envelope_id_stamping`, `documents_put_still_logs_envelope_id_stamping`). Those three tests are otherwise unchanged |
| `header_check_accepts_pdf`, `header_check_refuses_other_bytes` | `crates/signxline-api/src/prepare.rs` | each call becomes `HeaderCheck.prepare(&PrepareWork::of(…))`: the one of the first test, and both of the second (`&docs`, and `&[input(9, b"")]` at line 135 on `main`); the first compares `….documents`; the expected values (the same `Prepared` list, the same `(PdfValidationFailed { document_id: 3 }, 3)` and `(PdfValidationFailed { document_id: 9 }, 9)` pairs) do not change | the `Preparer` signature changes (spec §11.1) (Task 9c) |

Calls that change without any assertion changing:

- `crates/signxline-api/tests/common/mod.rs` gains two helpers for large
  answers (Task 11; review round 8, M1): `Env::send_bytes_large`, with the
  arguments and the answer of `send_bytes`, and `Env::call_large`, with
  those of `call` and its contract check. They read the body with their
  own cap, `const LARGE_BODY: usize = 32 << 20` (32 MiB). That is above the
  largest answer a planned test reads: a `GET …/pages` answer of at most
  22.5 MiB (spec §8.2), the echo of a `POST …/tabs` body of
  `TABS_BODY_LIMIT` (8 MiB of sent tabs and the fields the answer adds,
  about 0.2 MB for 1000 tabs), and the page images of Task 12 (under
  10 MB). `MAX_BODY` (1 MiB, line 65 on `main`), `send_bytes`, `call`,
  `call_bytes` and the document helper at line 552 do not change: the new
  helpers repeat the few lines of request building they need rather than
  change the existing ones. Only `tab_limits_on_calls` (Task 11),
  `pages_budget_ends_window` and `page_image_dpi_and_maxima` (Task 12) use
  them; every other planned test reads answers well under 1 MiB (a few
  tabs, or the small images of one-page documents at the default size),
  and `apps/signxline/tests/isolation.rs` keeps its own 1 MiB cap (line 294
  on `main`), as its page cases read one Letter page of `real_pdf()` at the
  default size.
- The five `Preparer` doubles of `crates/signxline-api/tests/envelopes.rs`
  (`FailingPreparer`, `SlowPreparer`, `ReplacingPreparer`,
  `MeetingPreparer`, `AdvancingPreparer`) and its helper `prepared`: their signature, and they
  wrap their `Vec<Prepared>` in a `Preparation` (spec §11.1). They return
  documents without pages, which the new write code never marks prepared
  (Task 9c), so no `prepare` audit event, no extra version and no page row
  appears, and every assertion of those tests holds as written.
- `ApiState::new` gains two arguments: its calls in
  `crates/signxline-api/tests/common/mod.rs` (`env_full`) and
  `apps/signxline/tests/isolation.rs` (`api_env`) (Task 9a).
- `signxline::server::router` gains a `&RenderSetup` argument: its nine
  calls in `apps/signxline/tests/server.rs` (lines 42, 49, 65, 79, 174, 209,
  220, 232 and 239 on `main`), and one each in `tests/logs.rs` and
  `tests/logs_envelopes.rs`, through a new helper `common::render_setup()`
  (Task 9a). `router` builds the one `ApiState` through `api_state` and
  `router_with` (Task 9a); its behaviour for these tests is unchanged.
- The five sites that build an `App` through `bootstrap` and run `serve`
  or `serve_with_listeners` in process: `apps/signxline/tests/tls.rs`
  lines 142, 235 and 767, `tests/server.rs` line 313 and `tests/cli.rs`
  line 963 on `main` (review round 7, S2). Each keeps the `App` mutable
  until it calls `common::set_render_for_tests(&mut app)` (Task 9a: the
  real worker binary as `render_exe`, `build` `"test-build-1"`), then
  wraps it in its `Arc` as before. So no in-process test hashes a test
  binary; inputs only, no assertion changes. The `serve` subprocess tests
  of `tests/cli.rs` are all refusals, which come before the hashing (Task
  9a).
- `recipient_input_accepts_unknown_fields` (`crates/signxline-api/src/recipients.rs`,
  line 1099 on `main`) uses `tabs` as one of its unknown fields; from Task
  9b `tabs` is a known field of `RecipientInput` (kept as raw JSON). The
  test keeps its `tabs` line, which still parses, and gains one field that
  stays unknown, `"autoNavigation": "true"` (a signer property of the spec
  file that signxline does not read), so it still shows an unknown field
  accepted; its assertions do not change (Task 9b).
- `fault_tx!` in `crates/signxline-api/tests/common/mod.rs` gains a
  forwarding line for each new `Tx` method, and its imports the new row
  types (Task 6). It already forwards every method; the faults it injects
  do not change.
- `email_is_valid` and its `MAX_EMAIL_LEN` move to `signxline_core::email`
  (Task 2); `recipients.rs` re-exports both
  (`pub use signxline_core::email::{MAX_EMAIL_LEN, email_is_valid};`), so its
  callers and its unit tests stay where they are, unchanged.
- `apps/signxline/tests/isolation.rs`: `case()` gains seven arms (Task 1;
  made full in Tasks 11 and 12) and one for `form_data` (Task 11a);
  in Task 11 `draft_definition` gives signer 1 a fixed `textTabs` tab and a
  radio group (inputs only), a
  new `Payload::Tabs` builds the `PUT` and `DELETE …/tabs` bodies from the
  tab IDs the store holds, `snapshot` gains one more read (signer 1's tabs
  of each envelope) and the tab writes' success check one more assertion
  (no `errorDetails`), both checks that grow (Task 11); in Task 12 a new helper `real_pdf()`
  replaces the fake `pdf(len)` as the input of `draft_definition`, of the
  inline documents of the `PUT …/documents` case and of `Payload::Pdf`,
  and `pdf(len)`, then without a caller, is deleted, as clippy's
  `-D warnings` refuses dead code (a helper removed, no assertion; every
  assertion of the suite stays).
- `apps/signxline/tests/common/mod.rs` (Task 8): the test configs set
  `render.allow_unenforced_memory_limit: true` only when not on Linux, and
  `common::app()` sets the `App`'s `render_exe` (Task 8) and, from Task 9a,
  its `build` (`"test-build-1"`), through `set_render_for_tests`, before it
  wraps the `App` in its `Arc` (inputs only, no assertion). So every test
  that builds its `App` there hashes no test binary, among them
  `serve_start_makes_first_key_for_api_only` (`tests/cli.rs`, lines 918 to
  948 on `main`), which runs `serve` in process with the roles `Worker` and
  `All` (review round 8, N1).
- New reads stay inside existing transactions (Tasks 9, 9a to 9d and 10): the prep
  rows, pages and tabs that a write needs are read in the same `Fresh`
  read transaction that Plan 1.3 opens and rolls back, so the counts
  `Faults::set_after_rollback(1, …)` relies on (`documents.rs`,
  `folders.rs`) do not shift. A task that would need another transaction
  before a write lists the affected test here first.

Tests this plan adds and a later task of it changes are not existing
assertions and get no row here; the task that changes one says so (Task
9b's `send_with_tabs_refused_until_9c`, which Task 9c replaces).

Kept unchanged on purpose: `list_include_embeds` (`tests/envelopes.rs`,
lines 2515 to 2519 on `main`, "each envelope is what `GET` answers for
it"): `envelopeIdStamping`, and under `include=documents` the `pages` and
`errorDetails` of a document, are answered by `embedded_response`, which
builds both `GET /envelopes/{envelopeId}` and every list item (Tasks 9,
9c and 10), so a list item still equals the `GET` answer and the test
passes as it is; `includes_parse` in `model.rs` (`Includes` gets no
`tabs` field; `include=tabs` is read by a separate function, Task 11);
every `EnvelopeRow` and `DocumentRow` comparison (the rows keep their
fields); the other whole-answer comparisons, checked on `main`:
`documents_list_and_get_bytes` (`tests/documents.rs`, lines 134 to 147)
compares a draft's `GET …/documents` as a whole, and stays as it is because
`env()` keeps `HeaderCheck`, no read of that test opens the document and a
draft is not prepared before its job, so no `pages` are stored; the
summaries of `POST /envelopes` and `GET /envelopes` (`tests/envelopes.rs`,
lines 263 and 2279), the `PUT …/recipients` answer of `tests/recipients.rs`
(line 153) and the move answer of `tests/folders.rs` (line 240) carry none
of the fields this plan adds; `purge_removes_children_and_blob_rows` (a draft without working
copies or images purges the same metas); every body-limit test
(`documents.rs`, `envelopes.rs`, `http.rs`): no existing route's limit
changes (reading 10).

## Readings of the spec

Points where the spec is silent, ambiguous or meets the code differently,
and what this plan does. Each is recorded in the decision entry named.

1. **§12, migration name.** `NNNN` is the next free number, `0005` today
   (Global Constraints).
2. **§15 and the existing route tests.** `routes_match_contract` wants
   `ROUTES` to equal the contract, and `every_api_operation_isolated`
   iterates `ROUTES` with an exhaustive `case()`. The contract commit
   (Task 1) therefore adds the seven routes with handlers that answer `500`
   until their task, as Plan 1.3's Task 6 did, and gives the isolation suite
   a temporary `Kind::Pending` that checks only the two refusals every
   operation has (another account's path, a token without `signature`).
   Tasks 11 and 12 move each arm to its full kind, and Task 12 deletes
   `Kind::Pending`. No existing assertion is relaxed.
3. **§9.2, jobs that lose to writes that enqueue none.** A change of the
   subject, a custom field or a folder raises the version without a job, so
   "a newer job exists" would not hold. Every write of a draft that leaves
   work unprepared (a document without a mark of this build, or a pending
   anchor source) and has no stored error or block enqueues the job at its
   new version, so the rule holds. A write that stores a preparation error
   enqueues none (D-0149).
4. **§14 and §8.2, a first page over the window budget.** Each image of
   `GET …/pages` is capped at 1600 pixels wide and 4 million pixels, about
   12 MiB, so no single image can pass the 16 MiB budget. The rule "the
   first page of a window is always sent" is tested on the windowing
   function with a smaller budget (Task 12); the HTTP test covers a window
   that ends early.
5. **§8.2, `nextUri` and `previousUri`.** 1.3's lists answer none. They are
   new here: `/envelopes/{envelopeId}/documents/{documentId}/pages?start_position=<n>&count=<c>`,
   relative like 1.3's `uri` (D-0148).
6. **§9.4 and §4, tabs of a recipient added after the send.** A
   `POST …/recipients` (or a `PUT` that adds, D-0133) on a sent envelope
   with tabs places them inline exactly as `POST …/tabs` does (§9.4); tabs
   in a `PUT …/recipients` item are added to that recipient as a
   `POST …/tabs` would, not replacing its tabs, except the ones it already
   holds (spec §4): a tab whose `tabId` the recipient holds (a tab, or an
   unplaced source answered under that ID), and a group item whose
   (`groupName`, `documentId`) the recipient holds and all of whose radios
   carry a `tabId` of that group, are left out, neither added nor changed.
   After the send, the tabs that remain to be added in a `PUT
   …/recipients` item for a recipient that is no longer `created` fail
   that item with `ENVELOPE_INVALID_STATUS`, as on `POST …/tabs` (§5.7); an
   item whose tabs are all left out does not fail for them (D-0145). Task 9d builds this inline path (`place_after_send`, new), as
   it already places tabs inline at the send; Task 11's `POST …/tabs`
   reuses it.
7. **A document deleted from a draft.** The spec says what its transformed
   and anchor tabs do, not its fixed tabs. Fixed tabs on a deleted document
   are deleted with it (a foreign key with `ON DELETE CASCADE`); on a
   replaced document they stay and are checked against the new pages at the
   next preparation (D-0145).
8. **"On the page".** The top-left corner is on the page when
   `0 ≤ x < width` and `0 ≤ y < height`, in whole pixels after rounding,
   against the displayed size in points (D-0145).
9. **`PUT …/tabs` with anchor fields.** They are ignored, as the reference
   page says they can be set only in a `POST` (D-0145).
10. **Request bodies with tabs.** No existing route's body limit changes:
    `POST /envelopes` and `POST`/`PUT …/recipients` keep the limits Plan 1.3
    gave them, so tabs sent there fit in those limits or the request is
    `413` `REQUEST_TOO_LARGE`, as today. Only the three new tab writes
    (`POST`, `PUT` and `DELETE …/recipients/{recipientId}/tabs`) take up to
    8 MiB (`TABS_BODY_LIMIT`, Task 11, capped by `api.body_limit()` as the
    small limit is), as 1000 tabs with 4000-byte values do not fit in 1 MiB. A
    larger tab set is sent through `…/tabs` (D-0145).
11. **`listTabs` `value`.** It is answered as the selected item's `value`; a
    sent `value` is ignored, the selection is made with
    `listItems[].selected` (D-0145, spec §5.3).
12. **`numericalTabs` bounds.** A `minNumericalValue` above
    `maxNumericalValue` is `INVALID_REQUEST_PARAMETER`. Currency formats are
    implemented by their names: a separator is the same in both formats of a
    pair when both name one; a format without a decimal part is compatible
    with either. Where the spec file's example text differs from its name
    (for example `CSym_Minus_12_Comma_34_Comma_567_Period_89`), the name
    decides (spec §5.5, D-0145).
13. **Page-image sizes after lowering.** The scale is lowered by the binding
    limit; if the library's rounding (`round(side × scale)`) still passes a
    limit, the scale is lowered again so that the larger side drops by one
    pixel, until it fits. The library gets `RenderSize::Scale`, or
    `RenderSize::Width` for the three widths (spec §8.1, D-0148).
14. **Reused test PDFs (§14).** The 1.4a builder in
    `crates/signxline-pdf/tests/common/mod.rs` needs `lopdf`, which would be
    a new dev-dependency of `signxline-api` and `apps/signxline`. The plan
    writes a small PDF writer of its own for tests instead
    (`crates/signxline-api/tests/common/pdf.rs`), with the same default page
    (Letter, "Hello" in Helvetica 12 at 72, 720), and no new dependency.
15. **Settled in the spec.** A second review moved six points into the
    spec itself, so the plan follows them as spec text, not as readings:
    which properties a tab answers and radio groups named by `groupName`
    (§5.6, §5.7); a preparation error on its document only (§4, §9.2); the
    page list stored by the first read that opens a document, and kept by
    preparation when it matches (§8.2, §9.1, §9.2); `Limit(Cpu)` only on
    `SIGXCPU` (§10.3); a moved anchor tab detached from its source, and a
    moved transformed tab still remade (§5.7, §6.6); a signed transformed
    document refused whatever a later call answers (§7.1).

---

### Task 1: The contract, the reference pages and the seven routes

**Safety-critical:** yes (the route table and router: every route sits
behind the REST host check, the bearer check and the account guard). Strong
review before the commit.

**Files:**
- Modify: `api/operations.yaml` (seven rows), `api/esignature.yaml`
  (generated), `crates/signxline-api/src/routes.rs`,
  `crates/signxline-api/tests/http.rs`, `apps/signxline/tests/isolation.rs`
- Modify, only if step 2 finds a difference: the spec, in a commit of its
  own before this task's commit

**Interfaces:**
- `api/operations.yaml` gains, after Plan 1.3's twenty-nine, in the order
  of spec §4: `Recipients_GetRecipientTabs`, `Recipients_PostRecipientTabs`,
  `Recipients_PutRecipientTabs`, `Recipients_DeleteRecipientTabs`
  (`/v2.1/accounts/{accountId}/envelopes/{envelopeId}/recipients/{recipientId}/tabs`,
  `get`, `post`, `put`, `delete`), `Tabs_GetDocumentTabs`
  (`…/envelopes/{envelopeId}/documents/{documentId}/tabs`, `get`),
  `Pages_GetPageImages` (`…/documents/{documentId}/pages`, `get`) and
  `Pages_GetPageImage` (`…/pages/{pageNumber}/page_image`, `get`). Each has
  `docs` set to its public reference page (spec §16) and no `sdk` entry.
  The file's leading comment names both plans and the dates the pages were
  read.
- `Operation` gains `RecipientsGetRecipientTabs`,
  `RecipientsPostRecipientTabs`, `RecipientsPutRecipientTabs`,
  `RecipientsDeleteRecipientTabs`, `TabsGetDocumentTabs`,
  `PagesGetPageImages`, `PagesGetPageImage`, with `operation_id()`; `ROUTES`
  gains the seven rows (paths as above, under `ACCOUNT_PREFIX`). Their
  handler, until Tasks 11 and 12, is the new `routes::not_served_yet`, which
  takes `Caller` and answers `ApiError::internal("route", &"not served yet")`
  (`500`, empty body). The `match` on `Operation` in `handler_for`
  (`routes.rs`, line 304 on `main`) stays exhaustive.
- `apps/signxline/tests/isolation.rs`: `Kind::Pending` (new), documented as
  temporary: the arm checks nothing beyond the two refusals that
  `check_operation` runs for every operation, and no success. The seven new
  `case()` arms use it, with their real methods and templates.
- `fill` in `crates/signxline-api/tests/http.rs` and in
  `apps/signxline/tests/isolation.rs` gains `.replace("{pageNumber}", "1")`,
  so that every new path is a real one.
- [ ] **Step 1: Read the rest of the seven reference pages.** Open each page
  of spec §16 on developers.docusign.com (a web read, no account) and read
  it to its end. Note, in our own words, each statement about parameters,
  status codes, errors or behaviour. A page whose method or path differs
  from the spec file is a stop.
- [ ] **Step 2: Compare with the spec.** Anything on those pages that
  changes behaviour the spec describes (a parameter's range, a status, a
  field that may or may not be set, an error code) goes into a change of the
  spec, reviewed like the spec itself on a strong model, and committed
  before this task's commit (spec §16, "Rule for the rest"). The later tasks
  are then corrected to it first. Nothing found: say so in this task's
  commit message.
- [ ] **Step 3: Write the failing test change.** In `routes_match_contract`,
  `29` becomes `36` in both assertions (see "Existing assertions affected").
  Expected: FAIL until step 5.
- [ ] **Step 4: Generate.** `make api` (needs `raw.githubusercontent.com`;
  the SHA-256 in `api/README.md` is unchanged, the commit is the same). Read
  the diff of `api/esignature.yaml` in full: names and schemas only, no
  prose. `page` is already in the file (`documents[].pages` uses it), so
  the new definitions are only `EnvelopeDocumentTabs`, `pageImages` and
  what they reference that is not there yet. `make api-check`: no
  differences.
- [ ] **Step 5: Implement** the variants, rows, `not_served_yet` and the
  isolation arms.
- [ ] **Step 6:** `cargo test -p signxline-api --test http`,
  `cargo test -p signxline --test isolation`,
  then `make lint`, `make deny`, `make test`. Expected: PASS; `every_route_is_served` passes for
  the new rows (they answer `500`, not `404`, `405` or `401`).
- [ ] **Step 7: Review and commit** `feat(api): contract of the tab and page operations`.

### Task 2: Core: the tab model

**Safety-critical:** no.

**Files:**
- Create: `crates/signxline-core/src/tabs/mod.rs`,
  `crates/signxline-core/src/geometry.rs`,
  `crates/signxline-core/src/email.rs`
- Modify: `crates/signxline-core/src/lib.rs`, `src/ids.rs` (`TabId`,
  `PageId` by `guid_id!`), `crates/signxline-api/src/recipients.rs`
  (`email_is_valid` and `MAX_EMAIL_LEN` move out; a re-export stays)
- Test: `crates/signxline-core/tests/tabs.rs`

**Interfaces** (spec §5.1 to §5.4):
- `email.rs`: `pub const MAX_EMAIL_LEN: usize = 254` and
  `pub fn email_is_valid(email: &str) -> bool`, moved unchanged from
  `crates/signxline-api/src/recipients.rs`, so that `emailTabs` and
  recipients share one rule. `recipients.rs` keeps
  `pub use signxline_core::email::{MAX_EMAIL_LEN, email_is_valid};`; its
  callers and its unit tests (the `email_is_valid` cases near line 1205 on
  `main`) do not change.
- `geometry.rs`: `pub struct Rect { x, y, width, height: f64 }` (top-left
  origin, points of the displayed frame); `pub struct PageBox { number: u32, width: f64, height: f64, rotation: u16 }`;
  `pub fn round_px(v: f64) -> i64` (`f64::round`, half away from zero);
  `pub fn on_page(x: i64, y: i64, page: &PageBox) -> bool`
  (`0 ≤ x < width`, `0 ≤ y < height`, reading 8).
- `pub enum TabType` with the 18 variants of §5.1, `TabType::ALL`,
  `list_name()` (`signHereTabs` …), `type_name()` (the spec file's
  definition name: `signHere` …, answered as `tabType`),
  `from_list_name()`, `value_settable()` (false for the nine of §5.3) and
  `size_rule()`.
- `pub const REFUSED_TAB_LISTS: [&str; 21]`: the twenty other lists of the
  spec file's `tabs` (`approveTabs`, `commentThreadTabs`,
  `commissionCountyTabs`, `commissionExpirationTabs`,
  `commissionNumberTabs`, `commissionStateTabs`, `declineTabs`, `drawTabs`,
  `envelopeIdTabs`, `formulaTabs`, `notarizeTabs`, `notarySealTabs`,
  `phoneNumberTabs`, `polyLineOverlayTabs`, `prefillTabs`,
  `signerAttachmentTabs`, `smartSectionTabs`, `ssnTabs`, `viewTabs`,
  `zipTabs`) and `tabGroups`. `pub const REFUSED_TAB_FIELDS: [&str; 18]` (the
  list of §5.2, `stampType` refused only for a value other than
  `signature`, `senderRequired` only when true, review round 8, S2);
  `pub const IGNORED_TAB_FIELDS` (the look-and-navigation fields of §5.2).
- `pub struct TabInput` (new): every field of §5.2 as the request gave it,
  numbers and booleans as strings (the API layer parses JSON into it);
  `pub struct RadioInput`, `pub struct ListItemInput`,
  `pub struct AnchorInput`. Hand-written `Debug`: IDs, positions and lengths
  only.
- `pub fn check_tab(tab_type: TabType, input: &TabInput, ctx: &TabContext) -> Result<Tab, TabError>`,
  `TabContext { holder: u32, documents: &[u32], pages: Option<&dyn Fn(u32) -> Option<Vec<PageBox>>> }`;
  `pub enum TabError { Invalid { path: String }, UnknownDocument(u32) }`
  (`path` like `signHereTabs[2].xPosition`; never a value).
- `pub struct Tab { tab_type, tab_id: TabId, placement: Placement, width: Option<u32>, height: Option<u32>, label: String, value: String, locked, required, tab_order: Option<u32>, props: TabProps }`;
  `pub enum Placement { Fixed { document_id: u32, page: u32, x: i64, y: i64 }, Anchor(AnchorSpec) }`;
  `pub struct AnchorSpec { text, x_offset: f64, y_offset: f64, units: Units, ignore_if_not_present, case_sensitive, whole_word, allow_white_space, alignment: Alignment, only_document: Option<u32> }`
  (Task 4 uses the fields; `check_tab` sets `only_document` to the
  group's `documentId` for an anchored radio, spec §6.2, and to `None`
  otherwise); `pub enum Units { Pixels, Points, Inches, Mms, Cms }`
  (`parse` any case, default `Pixels`) and `pub enum Alignment { Left,
  Right }` (`parse` any case, default `Left`), here because `AnchorSpec`
  holds them; `TabProps` holds `name: String` and `tooltip: String` (every
  type, spec §5.2; answered only where the type's definition declares
  them, Task 11), `scale_value: Option<f64>` (kept for `signHere` and
  `initialHere` only, spec §5.1; `None` for every other type, where a sent
  `scaleValue` is ignored) and the type-specific fields of
  §5.2 (`optional`, `selected`, `group_name`, `radios`, `list_items`,
  `font`, `font_size`, `bold`, `max_length`); Task 3 adds `numerical`.
- `pub enum FontSize` (the spec file's `Size7` … `Size72` values),
  `pub fn line_height(size: Option<FontSize>) -> u32` (`ceil(1.5 × points)`,
  11 points when none), `pub fn default_size(t: TabType, size: Option<FontSize>, scale: Option<f64>, sent: (Option<u32>, Option<u32>)) -> Option<(u32, u32)>`
  (D-0003; `None` for a radio group, which has no size of its own).
- `pub const MAX_TABS_PER_REQUEST: usize = 1000`,
  `pub const MAX_TABS_PER_ENVELOPE: usize = 10_000`,
  `pub const MAX_VALUE_BYTES: usize = 4000`,
  `pub const MAX_LABEL_CHARS: usize = 500`,
  `pub const MAX_ITEMS_IN_TAB: usize = 1000`.
- `pub fn value_check(tab_type: TabType, value: &str) -> bool` (new): the
  check of §5.3 that `check_tab` runs on a sent `value` (at most
  `MAX_VALUE_BYTES`; `number` a decimal number; `email` by
  `email_is_valid`); `check_tab` calls it, and Task 5 runs it on a form
  field's value matched by `tabLabel`. It is not asked for the types whose
  value the sender may not set.
- [ ] **Step 1: Write the failing tests** (values derived from D-0003 and
  §5.3):
  - `default_sizes`: `signHere` with no scale → 140 × 40; scale `"1.5"` →
    210 × 60; scale `"0.5"` → 70 × 20; scale `"2.0"` → 280 × 80; sent
    `width` and `height` on `signHere` are ignored. `initialHere` default →
    56 × 40; scale `"1.25"` → 70 × 50; sent `width "45"`, `height "15"`,
    scale `"1.5"` → 68 × 23 (67.5 and 22.5 rounded away from zero).
    `text` with no `fontSize` → 120 × 17; `Size14` → 120 × 21; `Size7` →
    120 × 11; `Size9` → 120 × 14; `Size72` → 120 × 108. `note` default →
    200 × 51; `Size12` → 200 × 54. `checkbox` → 12 × 12; each radio →
    12 × 12; the radio group → `None`. Sent `width "300"`, `height "20"` on
    `text` → 300 × 20. Every one of the 12 single-line types and `list`
    gives 120 × 17 by default.
  - `positions_checked`: `pageNumber "0"`, `xPosition "-1"`, `"1.5"`, `"x"`
    → `Invalid` with the field's path; `"0"` positions accepted; numbers sent
    as JSON numbers and as strings give the same `Tab`.
  - `anchor_or_position_needed`: neither → `Invalid`; both → the anchor
    wins and the position is not kept.
  - `radio_group_tooltip_and_value`: a `radioGroup` with `tooltip "T"` →
    `Ok`, the group keeping no tooltip (`TabProps.tooltip` empty; the log
    of it is the API layer's, Task 9b); a group `value` `""` or equal to the selected radio's
    `value` → `Ok`; a group `value` naming another radio, or set while no
    radio is selected → `Invalid { path: "radioGroupTabs[0].value" }`
    (spec §5.2).
  - `radio_group_needs_document`: a `radioGroup` without `documentId` →
    `Invalid`, also when every radio carries an anchor; with `documentId
    "2"` and anchored radios → `Ok`, each radio's `AnchorSpec` with
    `only_document: Some(2)`; any other anchor tab → `None` (spec §5.3,
    §6.2).
  - `anchor_units_and_alignment_parsed`: `anchorUnits` `"INCHES"`,
    `"mms"`, absent → `Inches`, `Mms`, `Pixels`; `"feet"` → `Invalid` with
    the field's path; `anchorHorizontalAlignment` `"right"` → `Right`,
    absent → `Left`.
  - `unknown_document`: `documentId "9"` on an envelope with documents 1
    and 2 → `UnknownDocument(9)`.
  - `off_page_with_known_pages`: Letter (612 × 792): `x 611`, `y 791` →
    `Ok`; `x 612` → `Invalid`; page 2 of a one-page document → `Invalid`;
    without known pages both pass here (the check moves to preparation).
  - `sizes_checked`: `width "0"` and `"10001"` → `Invalid`, `"1"` and
    `"10000"` → `Ok`; `scaleValue "0.49"` and `"2.01"` → `Invalid`, `"0.5"`
    and `"2.0"` → `Ok`.
  - `limits_at_their_edge`: `tabLabel` of 500 `é` → `Ok`, 501 → `Invalid`;
    `value` of 4000 bytes (2000 `é`) → `Ok`, 4001 bytes → `Invalid`;
    `listItems` and `radios` of 1000 → `Ok`, 1001 → `Invalid`; two selected
    items → `Invalid`.
  - `font_and_size_listed`: every `Size…` value of the spec file accepted,
    `"Size13"` and `"12"` refused; every listed `font` accepted, `"Comic"`
    refused.
  - `values_by_type`: `numberTabs` `"12"`, `"-3.5"`, `"0.25"` accepted,
    `"1e3"`, `"+1"`, `"1,000"`, `".5"`, `"5."` refused; `emailTabs` uses
    `signxline_core::email::email_is_valid` (`"a@b.example"` ok, `"a@b"` refused); a sent
    `value` on each of the nine non-settable types is dropped (empty value);
    `listTabs` `value` is the selected item's `value`, a sent one ignored.
  - `value_check_agrees_with_check_tab`: for `text`, `number`, `email`,
    `date` and `note`, each value of `values_by_type` and of
    `limits_at_their_edge` gives the same answer through `value_check` as
    through `check_tab`.
  - `recipient_id_must_match`: `recipientId "2"` on a tab held by
    recipient 1 → `Invalid { path: "…recipientId" }`; equal or absent → `Ok`.
  - `locked_empty_allowed`: `locked "true"` with empty `value` on `textTabs`
    → `Ok`.
  - `tab_label_defaults_to_type`: no `tabLabel` on `dateSignedTabs` → label
    `dateSigned`.
  - `name_tooltip_and_scale_kept`: `name "N"` and `tooltip "T"` on
    `textTabs` and on `signHereTabs` → `props.name` `"N"`, `props.tooltip`
    `"T"`; absent → empty; `scaleValue "1.5"` on `signHereTabs` →
    `props.scale_value` `Some(1.5)` (and 210 × 60, as `default_sizes`
    says); on `initialHereTabs` `Some(1.5)`; on `textTabs` → `None`.
  - `round_px_half_away`: 0.5 → 1, -0.5 → -1, 2.4999 → 2, 2.5 → 3.
  - `tab_input_debug_hides_values`: a `TabInput` with value, label and
    anchor string `"MARKER-1"` → `Debug` lacks `MARKER-1` and shows the
    lengths. The same check, one test each, for `Tab`
    (`tab_debug_hides_values`), `AnchorSpec` (`anchor_spec_debug_hides_text`)
    and `TabProps` (`tab_props_debug_hides_values`: list items, radio
    values, `group_name`, `name` and `tooltip` set to `MARKER-…`).
- [ ] **Step 2:** `cargo test -p signxline-core --test tabs`. Expected: FAIL.
- [ ] **Step 3: Implement** `tabs/mod.rs` and `geometry.rs` as pure
  functions.
- [ ] **Step 4:** `cargo test -p signxline-core`, `cargo test -p signxline-api`
  (the `email_is_valid` tests through the re-export), then `make lint`,
  `make deny`, `make test`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): the tab model, its checks and default sizes`.

### Task 3: Core: numerical values and `localePolicy`

**Safety-critical:** no.

**Files:**
- Create: `crates/signxline-core/src/tabs/numerical.rs`
- Test: `crates/signxline-core/tests/numerical.rs`

**Interfaces** (spec §5.5):
- `pub fn parse_amount(s: &str) -> Result<Amount, NumericalError>`:
  optional `-`, digits plain or in comma groups of three, optional `.` and
  one or two digits; `Amount` holds hundredths as `i64`.
- `pub const MIN_AMOUNT: Amount` (-999999999.99),
  `pub const MAX_AMOUNT: Amount` (999999999.99).
- `pub enum ValidationType { Number, Currency }` (any case; default
  `Number`).
- `pub struct LocalePolicy { culture: Option<String>, currency_code: Option<String>, positive: Option<String>, negative: Option<String>, long_currency: bool }`;
  its other fields (`addressFormat`, `dateFormat` …) are accepted and
  ignored.
- `pub fn check_numerical(input: &NumericalInput) -> Result<Numerical, NumericalError>`
  and `pub fn display(n: &Numerical) -> String` (the `value` answered);
  `pub fn stored_text(a: Amount) -> String` (comma groups, two decimals:
  `-50,000.00`, whatever the locale).
- `pub const POSITIVE_FORMATS: [&str; 22]`, `pub const NEGATIVE_FORMATS: [&str; 51]`
  (the spec file's names, `Default` first), `pub const CURRENCY_CODES`
  (the 179 ISO 4217 codes of the spec file's `currencyCode`).
- Formats are read from the name: tokens `CSym`, `Space`, `Comma`,
  `Period`, `Quote`, `Minus`, `OPar`, `CPar`, `Leading` and digit groups.
  The group sizes come from the digit groups: with three groups the middle
  one's size repeats (`1_Comma_234_Comma_567` groups by 3,
  `12_Comma_34_Comma_567` by 3 then 2); with two, the leading group takes
  every remaining digit (`1234_Comma_567`). A name without `_89` shows no
  decimals. A `number` value drops the symbol and a `Space` next to it.
- [ ] **Step 1: Write the failing tests:**
  - `amount_forms`: `"20000"` → 2000000 hundredths; `"-50,000.00"`,
    `"1,234,567.8"`, `"0.05"` accepted; `"1,23"`, `"12,3456"`, `"1.234"`,
    `"1e3"`, `"+5"`, `" 5"`, `".5"`, `"5."`, `""` refused.
  - `bounds`: `"-999999999.99"` and `"999999999.99"` accepted,
    `"1,000,000,000.00"` refused; `minNumericalValue "10"` with
    `numericalValue "9.99"` refused; min above max refused (reading 12); a
    bound outside the outer bounds refused.
  - `culture_rows` (value 1234567.89 and -1234567.89, no formats):
    `en` and no culture: currency `$1,234,567.89`, `($1,234,567.89)`;
    number `1,234,567.89`, `(1,234,567.89)`; code `USD`.
    `fr`: currency `1 234 567.89 €`, `-1 234 567.89 €`; number
    `1 234 567.89`, `-1 234 567.89`; code `EUR`. `de` and `ja`: as `en`.
  - `every_listed_format`: a table written by hand in the test, one row per
    name of `POSITIVE_FORMATS` and `NEGATIVE_FORMATS` (`Default` aside),
    with the text for 1234567.89 (or -1234567.89) and symbol `$`; for
    example `CSym_Space_12_Comma_34_Comma_567_Period_89` → `$ 12,34,567.89`,
    `CSym_Space_1234_Comma_567_Period_89` → `$ 1234,567.89`,
    `Leading_1_Space_234_Space_567_Comma_89_CSym` → `1 234 567,89$`,
    `CSym_1_Comma_234_Comma_567` → `$1,234,568` (no decimals; 1234567.89
    rounded half away from zero),
    `CSym_1_Comma_234_Comma_567_Period_89_Minus` → `$1,234,567.89-`,
    `CSym_Minus_12_Comma_34_Comma_567_Period_89` → `$-12,34,567.89`.
  - `group_rules_on_a_larger_value` (123456789.00):
    `CSym_1_Comma_234_Comma_567_Period_89` → `$123,456,789.00`;
    `CSym_12_Comma_34_Comma_567_Period_89` → `$12,34,56,789.00`;
    `CSym_Space_1234_Comma_567_Period_89` → `$ 123456,789.00`.
  - `mismatched_pair_refused`: positive
    `CSym_1_Comma_234_Comma_567_Period_89` with negative
    `Minus_CSym_1_Period_234_Period_567_Comma_89` → refused; with culture
    `fr` and an explicit `CSym_1_Comma_234_Comma_567_Period_89` positive
    (culture negative uses `Space`) → refused.
  - `number_in_negative_format`: negative
    `OPar_CSym_1_Period_234_Period_567_Comma_89_CPar`, positive
    `CSym_1_Period_234_Period_567_Comma_89`, value -50000, type `number` →
    `(50.000,00)`; type `currency` → `($50.000,00)`.
  - `currency_symbols`: `USD` `$`, `eur` `€`, `GBP` `£`, `JPY` `¥`, `CHF` →
    `CHF` in the symbol's place (`CHF1,234,567.89`), `XYZ` refused.
  - `long_currency_format`: en, currency, -50000, `useLongCurrencyFormat` →
    `($50,000.00) USD`.
  - `stored_text_rows`: -50000 → `-50,000.00`, 20000 → `20,000.00`, 0.5 →
    `0.50`.
  - `sent_value_ignored`: `value "abc"` with `numericalValue "12"` →
    display `12.00` (number, en).
  - `numerical_debug_hides_values`: `NumericalInput`, `Numerical` and
    `LocalePolicy` holding `MARKER-…` text (or the amount 424242.42) → none
    of their `Debug` outputs holds it; one assertion each.
- [ ] **Step 2:** `cargo test -p signxline-core --test numerical`. Expected: FAIL.
- [ ] **Step 3: Implement**, add `numerical: Option<Numerical>` to
  `TabProps` (its hand-written `Debug` shows no amount), and wire
  `numericalTabs` in `check_tab`.
- [ ] **Step 4:** `cargo test -p signxline-core`, `make lint`, `make deny`,
  `make test`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): numerical values and locale policies`.

### Task 4: Core: anchor placement

**Safety-critical:** no.

**Files:**
- Create: `crates/signxline-core/src/tabs/anchor.rs`
- Test: `crates/signxline-core/tests/anchor.rs`

**Interfaces** (spec §6):
- `Units`, `Alignment` and `AnchorSpec` are Task 2's; this task only uses
  them. `pub fn points_per_unit(u: Units) -> f64` (1, 1, 72, 72/25.4,
  720/25.4).
- `pub struct AnchorQueryKey { text: String, case_sensitive: bool, whole_word: bool, allow_white_space: bool }`;
  `pub fn queries(sources: &[&AnchorSpec]) -> Result<Vec<AnchorQueryKey>, AnchorError>`
  (distinct, in first-seen order; more than 100 → `TooManyQueries`).
- `pub fn check_anchor_text(s: &str) -> Result<String, AnchorError>` (trim;
  empty or more than 200 characters → refused).
- `pub struct MatchBoxes { page: u32, first: Rect, last: Rect }`.
- `pub fn place(spec: &AnchorSpec, document_id: u32, matches: &[MatchBoxes], pages: &[PageBox]) -> Result<Vec<PlacedPosition>, AnchorError>`:
  `x = first.x + off` (left) or `last.x + last.width + off` (right),
  `y = first.y + off`, offsets times `points_per_unit`, rounded once;
  `OffPage { document_id }` when a corner is off its page.
- `pub fn resolve(sources, per_document: &[(u32, Vec<Vec<MatchBoxes>>)], pages) -> Result<Resolved, AnchorError>`:
  every document in order; the first match keeps the source's `tabId`, each
  further one gets a new `TabId`; one source places at most 1000 tabs,
  counted across all documents, and the 1001st is
  `TooManyMatches { document_id }` on the document where it falls (spec
  §6.5); a query with no match anywhere →
  `NotFound { first_document }` unless every source with it has
  `ignore_if_not_present`, which are then `absent`; more than 10,000 tabs in
  the envelope with the others → `TooManyTabs { document_id }`.
- `AnchorSpec::only_document` (Task 2's `check_tab` sets it for the
  anchored radios of a `radioGroup` to the group's `documentId`, spec
  §6.2): `resolve` uses only that document's matches for such a source,
  and its `NotFound` names that document.
- [ ] **Step 1: Write the failing tests** (boxes given in the test; first =
  `Rect { x: 100.0, y: 700.4, width: 6.0, height: 12.0 }`,
  last = `Rect { x: 130.2, y: 700.4, width: 5.9, height: 12.0 }`, page
  Letter 612 × 792 unless said):
  - `left_and_right`: left, offsets 10 and -5 pixels → (110, 695); right,
    same → (146, 695) (130.2 + 5.9 + 10 = 146.1).
  - `units`: x offset `"0.5"` inches → 136; `"10"` mms → 128 (100 +
    28.3465); `"1"` cms → 128; `"2"` points → 102; `"2"` pixels → 102
    (parsing, and `"feet"` refused, are Task 2's).
  - `negative_and_half`: first.x 100.25, offset `"0.25"` → 101; first.y
    10.0, y offset `"-10.5"` → -1 → `OffPage`.
  - `four_rotations`: a match at x 700 is on the page for the displayed
    sizes of rotations 90 and 270 (792 × 612) and `OffPage` for 0 and 180
    (612 × 792).
  - `every_match_places`: three matches on pages 1, 1, 2 → three positions
    in that order; the first keeps the source `tabId`, two new ones.
  - `not_found_and_ignored`: query `/x/` with no match: one source without
    the flag → `NotFound { first_document: 1 }`; both sources with
    `ignore_if_not_present` → both `absent`, no error.
  - `two_sources_share_a_query`: same text and flags → one query; text
    equal but `case_sensitive` differs → two.
  - `limits_at_their_edge`: 200 characters after trimming → `Ok`, 201 →
    refused, `"   "` → refused; 100 distinct queries → `Ok`, 101 →
    `TooManyQueries`; 1000 matches → 1000 tabs, 1001 →
    `TooManyMatches { document_id: 1 }`; 9,999 tabs already plus 1 → `Ok`,
    plus 2 → `TooManyTabs`.
  - `radio_source_limited_to_its_document`: a source with `only_document:
    Some(2)` and one match in each of documents 1 and 2 → one tab, on
    document 2; with a match in document 1 only → `NotFound {
    first_document: 2 }`.
  - `match_limit_spans_documents`: one source, 600 matches in document 1
    and 600 in document 2 → `TooManyMatches { document_id: 2 }`; 600 and
    400 → 1000 tabs.
  - `anchor_query_key_debug_hides_text`: an `AnchorQueryKey` with text
    `MARKER-4` → `Debug` lacks it and shows its length.
  - `defaults`: no flags → case-insensitive, not whole-word, white space
    allowed (D-0141).
- [ ] **Step 2:** `cargo test -p signxline-core --test anchor`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** `cargo test -p signxline-core`, `make lint`, `make deny`,
  `make test`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): anchor placement`.

### Task 5: Core: the transform mapping

**Safety-critical:** no.

**Files:**
- Create: `crates/signxline-core/src/tabs/transform.rs`
- Test: `crates/signxline-core/tests/transform.rs`

**Interfaces** (spec §7.2, §7.3):
- `pub struct FieldRecord { name: String, tooltip: Option<String>, kind: FieldRecordKind, page: u32, bounds: Rect, value: Option<String>, default_value: Option<String>, read_only, required, hidden }`
  and `FieldRecordKind` mirroring the library's `FieldKind` as plain data
  (text with `multiline`, `max_length`; check box and radio with
  `on_state`, `checked`; choice with `options: Vec<(export, display)>`,
  `combo`, `multi_select`; push button; signature with `signed`). Built by
  the worker from `signxline_pdf::FormField`; core never sees the library.
  Hand-written `Debug` without names or values.
- `pub fn fragment(name: &str) -> Fragment` (new): the longest fragment
  found, anywhere in the name, directly after `Docusign` in any ASCII case
  or after `eSign` in exactly that case (spec §7.2, D-0147), the fragment
  itself compared without regard to ASCII case; `Fragment::{Tab(TabType, optional: bool), Ignore, Refused(&'static str), None}`.
- `pub struct RecipientRef { recipient_id: u32, signer: bool, routing_order: u32 }`;
  `pub fn transform_recipient(assign: Option<u32>, recipients: &[RecipientRef]) -> Result<u32, TransformError>`.
- `pub struct SenderTab { tab_type: TabType, has_value: bool, list_values: Vec<String> }`
  (`has_value`: the sender gave a value or, for a `list`, selected an
  item; `list_values`: a `list`'s item `value`s, else empty) and
  `pub enum SenderLabel { One(SenderTab), Several }` (new; review round 8,
  S1). Hand-written `Debug`: the type, `has_value` and the number of list
  values.
- `pub fn map_fields(document_id: u32, fields: &[FieldRecord], sender_labels: &BTreeMap<String, SenderLabel>, recipient: u32) -> Result<Transformed, TransformError>`:
  `Transformed { tabs: Vec<Tab>, values_for_sender: Vec<(String, String)> }`
  (label → checked value for sender tabs without a value; for a `list`,
  the `value` of the item to select). A field whose name is a key of
  `sender_labels` makes no tab, and the first of these that applies
  decides (spec §7.3, D-0147): `Several` →
  `Invalid { path: "fields[i]" }`; a type for which
  `TabType::value_settable()` is false, `numerical` or `checkbox` → the
  same; `has_value` → nothing; no field value (neither current nor
  default) → nothing; else the value must pass `value_check` (Task 2) for
  the type, and for a `list` equal one of `list_values`, or it is
  `Invalid { path: "fields[i].value" }`; if it passes it goes into
  `values_for_sender`. No value reaches `values_for_sender` unchecked;
  `TransformError::{Refused { tab_type: &'static str }, Invalid { path }, NotASigner}`;
  `path` names the field by its index in the `form_fields` reply
  (`fields[3].value`), never by its name, which is document text.
- [ ] **Step 1: Write the failing tests:**
  - `fragments`: `DocusignSignHere` → signHere; `eSignSignHereOptional_1` →
    signHere optional; `docusigninitialhereoptional` → initialHere optional;
    `Form.DocuSignDateSigned` → dateSigned (not `date`: longest wins);
    `MyeSignfullnameX` → fullName; `MyESIGNFullNameX`, `esignDate` →
    `None` (`eSign` only in that case); `DesignDate`, `ResignNumber`,
    `RedesignNumber`, `DesignNote` → `None`; `DocusignIgnoreTransform` → `Ignore`;
    `DocusignZIP5DASH4` → `Refused("zip")`; `eSignEnvelopeID` →
    `Refused("envelopeId")`; `DocusignSignerAttachmentOptional` →
    `Refused("signerAttachment")`; `Docusign`, `SignHere`, `Total` →
    `None`.
  - `every_fragment_any_case`: each fragment of the table in §7.2, in lower,
    upper and mixed case, after `Docusign` in lower, upper and mixed case and
    after `eSign`, gives its row; after `ESIGN` or `esign` it gives `None`.
  - `data_fields`: a text field without a fragment → `text` with its value;
    a checked check box (on-state `Yes`) → `text` with value `Yes`; unchecked
    → empty; a multi-select choice with `a` and `c` selected → value
    `"a\nc"`; an unsigned signature field → `text`; a push button and a
    hidden field → no tab.
  - `fragment_beats_kind`: `DocusignCheckbox` on a text field → `checkbox`,
    unselected.
  - `radio_group`: three buttons named `DocusignRadioColor`, on-states `r`,
    `g`, `b`, `g` checked, widgets of bounds
    `Rect { x: 72.0, y: 100.0, width: 14.6, height: 14.4 }`, x 100 and x 128
    with the same size → one `radioGroup` with `groupName`
    `DocusignRadioColor`, three radios at (72, 100), (100, 100) and
    (128, 100), each 15 × 14 (the widget's bounds rounded; spec §7.3, not the
    12 × 12 default), `g` selected.
  - `list_field`: `DocusignListSize` with options (`s`, Small), (`m`,
    Medium) and value `m` → `list` with two items, `m` selected.
  - `properties`: name → `tabLabel`, tooltip → `name` (`props.name`, Task
    2), read-only →
    `locked`, required → `required`, max length 5 → `maxLength "5"`; value
    `"cur"` and default `"def"` → `"cur"`; only default → `"def"`; bounds
    `Rect { x: 72.4, y: 100.5, width: 150.5, height: 19.49 }` → position
    (72, 101), size 151 × 19; a field without a name → `tabLabel` the type
    name.
  - `label_matching`: field `Agreement` equal to a sender `text` tab label
    `Agreement` (empty value) → no tab, the value goes to the sender's tab;
    `agreement` (other case) → a tab of its own.
  - `label_match_value_checked`: as the fourth field, `Total` with value
    `"abc"` and a sender `number` tab `Total` without a value →
    `Invalid { path: "fields[3].value" }`; value `"12"` →
    `values_for_sender` `[("Total", "12")]`; an `email` tab and `"a@b"` →
    `Invalid`; a `text` tab and a value of 4001 bytes → `Invalid`, 4000 →
    passed; a `list` tab with item values `s` and `m` and the value `"m"`
    → `[("Size", "m")]`, `"x"` → `Invalid`; a field with neither value
    nor default → no tab and nothing in `values_for_sender`.
  - `label_match_unsettable_type_fails`: a sender `signHere`, `dateSigned`,
    `company`, `numerical` and `checkbox` tab, each labelled `L`, and a
    field `L` with the value `"x"` → `Invalid { path: "fields[0]" }`, one
    case each; also when the field has no value.
  - `label_match_two_tabs_fail`: `SenderLabel::Several` for `Agreement` and
    a field `Agreement` → `Invalid { path: "fields[0]" }`.
  - `label_match_sender_value_wins`: a sender `number` tab `Total` that has
    a value, and a field `Total` with `"abc"` → no tab, no error, nothing in
    `values_for_sender`.
  - `number_value_checked`: `DocusignNumber` as the fourth field, with
    value `"abc"` → `Invalid { path: "fields[3].value" }`.
  - `transform_error_debug_hides_names`: the same error for a field named
    `DocusignNumberMARKER-16` → neither its `Debug` nor its `path` holds
    `MARKER-16`.
  - `recipient_choice`: assign none, signers 1 and 2 → 1; recipient 1 a
    carbon copy, signers 3 (order 1) and 2 (order 2) → 3; signers 5 and 4
    both order 2 → 4; assign `2` naming a signer → 2; assign `7` absent or a
    carbon copy → `NotASigner`; no signer at all (recipient 1 a carbon
    copy, no other recipient) with assign none → `NotASigner`.
  - `field_record_debug_hides_text`, `transformed_debug_hides_values` (a
    `Transformed` whose tabs and `values_for_sender` hold `MARKER-5`),
    `sender_tab_debug_hides_values` (list values `MARKER-6`).
- [ ] **Step 2:** `cargo test -p signxline-core --test transform`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** `cargo test -p signxline-core`, `make lint`, `make deny`,
  `make test`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(core): the transform mapping of form fields`.

### Task 6: The migration and the store

**Safety-critical:** yes (`crates/signxline-store/migrations/`). Strong
review before the commit.

**Files:**
- Create: `crates/signxline-store/migrations/sqlite/0005_pdf_server.sql`,
  `crates/signxline-store/migrations/postgres/0005_pdf_server.sql`,
  `crates/signxline-store/src/tabs.rs` (row types)
- Modify: `src/lib.rs` (`Tx` methods, re-exports), `src/sqlite/mod.rs`,
  `src/postgres/mod.rs` (both `MIGRATIONS` lists and the methods; `purge_draft`),
  `src/storetest/mod.rs`, `tests/sqlite.rs`, `tests/postgres.rs`,
  `tests/blobs.rs`; `crates/signxline-api/tests/common/mod.rs` (`fault_tx!`
  gains a forwarding line for each new `Tx` method, and the file's imports
  the new row and filter types; without them the `Tx` impl of `FaultStore`
  does not compile)

**Schema** (spec §12; SQLite and PostgreSQL types as in `0004`):
- `ALTER TABLE envelope ADD COLUMN envelope_id_stamping` (bool, default
  false), `preparation_error_code` (text, null),
  `preparation_error_document_id` (integer, null), `preparation_blocked`
  (bool, default false). The two error columns are both null or both set
  (spec §12): on PostgreSQL `ALTER TABLE envelope ADD CONSTRAINT
  envelope_preparation_error_pair CHECK ((preparation_error_code IS NULL)
  = (preparation_error_document_id IS NULL))`; SQLite cannot add a table
  constraint, so `preparation_error_document_id`, added after
  `preparation_error_code`, carries the same `CHECK` as a column
  constraint (SQLite lets a column's `CHECK` name another column, and since
  3.37 tests it against the rows already there; the test below proves it
  on both drivers).
- `ALTER TABLE document ADD COLUMN transform_pdf_fields` (bool, default
  false), `assign_tabs_to_recipient_id` (integer, null), `working_blob_id`
  (text, null, `REFERENCES blob (id)`), `prepared_build` (text, null),
  `page_count` (integer, null). SQLite allows no `UNIQUE` in
  `ADD COLUMN`, so both drivers get
  `CREATE UNIQUE INDEX document_working_blob ON document (working_blob_id)`
  (several nulls are allowed on both).
- The data step, both drivers: every envelope with `status = 'created'`,
  `transform_pdf_fields` true and at least one document (spec §9.2, §12)
  gets `preparation_error_code = 'INVALID_REQUEST_PARAMETER'`,
  `preparation_error_document_id` = its first document by `doc_order`, then
  `document_id`, and `preparation_blocked` true. A draft without documents
  is left as it is. No job is enqueued.
- `document_page(envelope_id, document_id, page INTEGER, page_id TEXT UNIQUE, width, height, rotation INTEGER, PRIMARY KEY (envelope_id, document_id, page), FOREIGN KEY (envelope_id, document_id) REFERENCES document ON DELETE CASCADE)`;
  `width` and `height` are `REAL` on SQLite (8 bytes) and `DOUBLE
  PRECISION` on PostgreSQL (its `REAL` has 4 bytes and would round an A4
  page's 595.28), so an `f64` reads back exactly on both, and
  `keep_or_replace_pages` compares sizes as exact `f64`s.
- `tab_anchor(envelope_id, source_id TEXT, recipient_id, group_tab_id NULL REFERENCES tab (tab_id) ON DELETE CASCADE, tab_type, anchor JSON, fields JSON, state TEXT (pending, placed, absent, deleted), PRIMARY KEY (envelope_id, source_id), FOREIGN KEY (envelope_id, recipient_id) REFERENCES recipient ON DELETE CASCADE)`;
  `group_tab_id` is the group's `tab_id` for an anchored radio (spec §12),
  so deleting the group, by the caller or with its document, deletes the
  sources of its radios.
- `tab(envelope_id, tab_id TEXT UNIQUE, recipient_id, tab_type, parent_tab_id NULL, origin TEXT, anchor_source_id NULL, transform_document_id NULL, document_id NULL, page NULL, x NULL, y NULL, width NULL, height NULL, label, value, locked, required, tab_order NULL, props JSON, seq INTEGER)`,
  foreign keys to `recipient` and to `document` (`ON DELETE CASCADE`,
  reading 7), `parent_tab_id` to `tab (tab_id) ON DELETE CASCADE`; indexes
  `(envelope_id, recipient_id)` and `(envelope_id, document_id, page)`. `seq`
  keeps the order tabs were made in, for answers.
- `page_image(envelope_id, document_id, rendered_blob_id REFERENCES blob, page, width, height, blob_id UNIQUE REFERENCES blob, PRIMARY KEY (rendered_blob_id, page, width), FOREIGN KEY (envelope_id, document_id) REFERENCES document ON DELETE CASCADE)`.

**Interfaces** (`signxline_store`; every method takes `account` and
`&Viewer` and checks the envelope's visibility in the same statement):
- Rows: `EnvelopePrepRow { envelope_id_stamping, preparation_error: Option<(String, u32)>, preparation_blocked }`,
  `DocumentPrepRow { document_id, transform_pdf_fields, assign_tabs_to_recipient_id, working_blob_id: Option<BlobId>, prepared_build: Option<String>, page_count: Option<u32> }`,
  `PageRow { document_id, page, page_id: PageId, width: f64, height: f64, rotation: u16 }`,
  `TabRow`, `AnchorSourceRow`, `PageImageRow`, `TabFilter { recipient: Option<u32>, document: Option<u32>, pages: Option<Vec<u32>> }`.
  `Debug` of `TabRow` and `AnchorSourceRow` is hand-written and hides
  label, value, props and the anchor text.
- `envelope_prep`, `set_envelope_prep -> bool`; `document_preps`,
  `set_document_prep -> bool`; `pages(…, document)`,
  `keep_or_replace_pages(…, document, &[PageRow]) -> bool` (inside a
  preparation's transaction, spec §8.2 and §9.1: keeps the stored rows,
  and their `pageId`s, when their count and sizes equal the given ones,
  and replaces them otherwise; `true` when it replaced);
  `insert_pages_if_none(…, document, opened_blob, &[PageRow]) -> InsertPages`,
  `pub enum InsertPages { Inserted, ListExists, BlobNotCurrent }` (spec
  §8.2: one `INSERT … SELECT … WHERE EXISTS (the document's current blob,
  its working copy else its original, is opened_blob) AND NOT EXISTS (a
  page of the document) ON CONFLICT DO NOTHING`, run on its own by a
  read, with no version change and no audit event; Task 9d's after-send
  path runs the same insert inside its call's compare-and-set
  transaction, so a call that loses stores no page. When it inserted no row, a second
  statement of the same transaction reads whether the document's current
  blob is still `opened_blob`: `ListExists` if so (the caller then reads
  the stored list), `BlobNotCurrent` if not. On PostgreSQL the `NOT EXISTS`
  reads the statement's snapshot: when a preparation that writes no
  working copy, so that the opened blob stays current, commits its list
  while the insert waits on the row lock below, the `NOT EXISTS` still
  sees no list, and it is the primary key of `document_page` that stops
  each row (`ON CONFLICT DO NOTHING`, both lists being of the same blob and
  so of the same page count); the answer is then `ListExists`);
  `tabs(…, &TabFilter) -> Vec<TabRow>` (by `seq`); `insert_tab`,
  `update_tab`, `delete_tab -> bool`; `delete_placed_tabs(…, Placed::Anchors | Placed::Transform(document_id) | Placed::AllTransform) -> u64`
  (`Anchors` deletes placed radios but never their group, whose origin is
  not `anchor`, spec §5.7); `delete_tab` of a radio that leaves its group
  without radios deletes the group too, unless a source whose
  `group_tab_id` is that group is still `pending` or `placed`; a group is
  found by `groupName` compared byte for byte (SQL `=` under the default
  collation on both drivers, never a case fold);
  `anchor_sources`, `insert_anchor_source`, `set_anchor_source_state -> bool`;
  `take_derived_blobs(…, document_id, Derived::All | Derived::Images) -> Vec<BlobMeta>`
  (first locks the document row, `SELECT 1 FROM document … FOR UPDATE` on
  PostgreSQL, then deletes, in this order, the document's `page_image`
  rows, their image `blob` rows, and for `All` the working copy's column
  and `blob` row, and returns the metas for the caller to delete after the
  commit). `page_image.rendered_blob_id` has no cascade (spec §8.3): a
  rendered blob whose images are still there cannot be deleted, so every
  write that deletes a document's blob or working copy calls
  `take_derived_blobs` before it, in its transaction: `replace_document`
  and `delete_document` (whose own `document_blob … FOR UPDATE OF d` then
  finds the row already locked by this transaction) and a preparation that
  writes a working copy (which has updated the row already). Because the
  lock is taken before the first delete, an image insert
  (`insert_page_image_if_current`, whose `EXISTS` locks the same row `FOR
  SHARE`, below) either committed first, and the deletes that follow see
  its row and return its meta, or waits, and then finds its blob no longer
  current (replaced) or its document gone (deleted) and inserts nothing; so
  no image row is left that names a deleted blob (no foreign-key error, no
  spurious `500`) and no image `blob` row is ever left without its meta
  returned (spec §8.3). Taking the images before the lock would let an
  insert commit in between: a replace would then fail on the foreign key,
  and a delete would cascade the `page_image` row away and leak its `blob`
  row and object;
  `delete_pages(…, document) -> u64` (deletes the document's page list;
  called after the `UPDATE` of the document row, the lock order of
  `keep_or_replace_pages`, so that a read's `insert_pages_if_none` either
  waits and finds its condition false or commits first and its rows are
  deleted here);
  `page_image(…, rendered_blob, page, width) -> Option<PageImageRow>`;
  `insert_page_image_if_current(…, &PageImageRow) -> bool` (one
  `INSERT … SELECT … WHERE EXISTS (the document's current blob is
  rendered_blob) ON CONFLICT DO NOTHING`; the image's `blob` row is
  inserted before it in the same transaction, and the caller rolls back on
  `false`).
- **The two conditional inserts and a concurrent preparation.** On
  PostgreSQL, under read committed, an `EXISTS` that reads the document row
  without a lock could pass on a row that a preparation is changing, and
  the image (or page list) would be committed for a blob that is no longer
  current: a row no read reaches, whose object only the document's deletion
  frees. So the `EXISTS` of both inserts locks the document row
  (`SELECT 1 FROM document … FOR SHARE`). A preparation's first statement
  on a document row locks it: `take_derived_blobs`'s `FOR UPDATE` when it
  takes blobs (a document that gets a working copy or is transformed
  again, Task 9c), else the `UPDATE` of the row (the mark). Only then does
  it update `working_blob_id`, call `keep_or_replace_pages` (which reads
  the stored list under that lock) and write tabs. So either the insert
  waits for the preparation and then finds its condition false, or the
  preparation's lock waits for the insert's commit, and its later
  statements see the new rows (the page list, which it then keeps or
  replaces; the image, whose meta it returns). SQLite has one writer at a time, so neither race
  exists there; the same statements run unchanged without `FOR SHARE`.
- Detaching (spec §6.6): `update_tab(…, &TabRow, Detach::No | Detach::Yes { new_source_id: TabId })`;
  with `Yes` it sets `origin` to `fixed` and `anchor_source_id` to null in
  the same statement as the move, and, when the tab's `tab_id` equals its
  source's `source_id`, in the same statement group sets that source's
  `source_id` to `new_source_id` (a new GUID from the caller) and moves the
  `anchor_source_id` of the source's other placed tabs with it, so no
  detached tab shares an ID with a source.
- Sources (spec §6.6, §5.7): states `pending`, `placed`, `absent`,
  `deleted`. `update_anchor_source(…, source_id, &AnchorSourceRow) -> bool`
  changes a pending source's other fields; `delete_anchor_source(…,
  source_id) -> bool` sets a pending source `deleted`; `delete_tab` of a
  tab placed from a source sets that source `deleted` in the same
  statement group when no tab placed from it is left (a detached tab does
  not count as placed and does not keep it alive); `delete_placed_tabs(Anchors)`
  sets every source that is not `deleted` back to `pending`.
- `purge_draft` also returns, in `Purge::Purged`, the metas of the draft's
  working copies and cached images, and deletes their `blob` rows. It
  reads those metas after its existing `FOR UPDATE OF d` on the document
  rows (`postgres/mod.rs`, `purge_draft`), the same lock order as
  `take_derived_blobs`, so an image insert racing the purge is either seen
  or finds its document gone.
- [ ] **Step 1: Write the `storetest` cases:** `prep_rows_roundtrip`,
  `pages_replace_and_cascade` (pages go with their document),
  `tabs_roundtrip_in_seq`, `tabs_filter_by_viewer` (sender and admin see
  them; another member and another account get none and change none),
  `tabs_cascade_with_recipient`, `fixed_tabs_cascade_with_document`,
  `radio_children_cascade_with_group`, `delete_placed_anchors_and_transform`,
  `anchored_radio_group_lifecycle` (a group with two anchored radios,
  placed: `delete_placed_tabs(Anchors)` → both radios gone, the group
  kept, both sources `pending`; placed again, the caller deletes both
  radios → the group goes once no source is `pending` or `placed`;
  another such group whose document is deleted → the group, its radios
  and their sources gone; a group named `G` is not found as `g`),
  `pages_deleted_after_document_update` (`delete_pages` after the
  document row's `UPDATE` → no page row; on PostgreSQL, a read's
  `insert_pages_if_none` racing it in both orders leaves no page row of
  the old blob), `rendered_blob_delete_refused_while_images` (deleting
  the `blob` row of a document's original while a `page_image` row names
  it → the database refuses; after `take_derived_blobs` it succeeds),
  `anchor_sources_state`, `derived_blobs_taken_in_order` (two images and a
  working copy: three metas, no rows left, the document's own blob row
  kept), `page_image_insert_only_for_current_blob` (insert for the original
  after a working copy was set → `false`), `page_image_insert_once`
  (two inserts of one key → one `true`), `page_image_rows_filter_by_viewer`,
  `preparation_cas_races_tab_change` (two connections: a preparation and a
  tab insert, each with the envelope's compare-and-set at the same
  version → exactly one commits), `purge_takes_derived_blobs`,
  `pages_inserted_once` (two `insert_pages_if_none` with different
  `pageId`s → `Inserted`, then `ListExists`; the stored IDs are the
  first's; the envelope's version and audit rows unchanged),
  `pages_insert_for_old_blob_is_refused` (the document replaced, or given
  a working copy, after the open → the insert for the opened blob is
  `BlobNotCurrent` and stores nothing),
  `pages_insert_races_document_change` (two connections: one replaces the
  document's blob and commits while the other's `insert_pages_if_none` for
  the old blob waits on it, and in the other order → in both orders no
  page row of the old blob remains), `pages_kept_when_they_match` (stored
  pages, then `keep_or_replace_pages` with the same count and sizes but new
  IDs → `false`, IDs unchanged; with a different count → `true`, the new
  IDs; an A4 page of 595.28 × 841.89 points reads back with those exact
  `f64`s and is kept by the same sizes; 595.2800000000001 → replaced), `page_image_insert_races_working_copy` (two connections, both
  orders: an image insert for the original and a preparation that takes
  the images and then sets the working copy, in Task 9c's order; and the
  same with a document that already has a working copy W1, an image insert
  keyed by W1, and a preparation that transforms again
  (`take_derived_blobs(All)`, then the `UPDATE` to W2) → afterwards no
  `page_image` row of the original or of W1 exists, and every image or
  working-copy `blob` row deleted was returned as a meta),
  `retransform_takes_old_working_copy` (one connection: a document with
  working copy W1 and a cached image of W1; `take_derived_blobs(All)` then
  the `UPDATE` to W2 → no foreign-key error, the metas of W1 and of the
  image returned, no `blob` row of either left; then `purge_draft` of the
  envelope returns the original's and W2's metas, and no `blob` row of the
  envelope is left), `page_image_insert_races_document_change` (two connections, both
  orders, once with `take_derived_blobs(All)` then `replace_document` and
  once with `take_derived_blobs(All)` then `delete_document`, against an
  image insert for the document's current blob: on PostgreSQL the insert
  holds its `FOR SHARE` and waits before its commit while the document
  write starts, and in the other order the document write holds its lock
  while the insert starts; in every case the document write commits
  without an error, no `page_image` row names the old blob or the deleted
  document, every image `blob` row deleted was returned as a meta, and no
  image `blob` row of the document is left; on SQLite the same calls run
  one after the other), `tab_detached_from_source` (an anchor-placed tab moved with
  detaching → origin `fixed`, no source; `delete_placed_tabs(Anchors)`
  leaves it; when it was the first match, holding the source's ID, the
  source's `source_id` is the given new one and the source's second tab
  points at it, and after `delete_placed_tabs(Anchors)` the pending source
  and the detached tab have distinct IDs; detaching the second match
  changes no `source_id`), `pages_insert_races_preparation` (two connections, both
  orders: a read's `insert_pages_if_none` for the current blob and a
  preparation that updates the document row and calls
  `keep_or_replace_pages` with the same sizes and without a working copy →
  one page list, with the `pageId`s of whichever committed first, and the
  read's insert `ListExists` when the preparation committed first), `anchor_source_lifecycle` (a
  pending source updated and deleted → `deleted`; a placed source whose
  two tabs are deleted one by one → `placed` after the first, `deleted`
  after the second; one tab detached and the other deleted → `deleted`; a
  `deleted` source stays `deleted` through `delete_placed_tabs(Anchors)`,
  a `placed` one becomes `pending`), `tab_rows_debug_hides_values` (a
  `TabRow` and an `AnchorSourceRow` holding `MARKER-6` → neither `Debug`
  holds it). In
  `tests/sqlite.rs` and `tests/postgres.rs`, `preparation_error_pair_checked`
  (after `migrate()`, a raw `UPDATE` that sets only
  `preparation_error_code`, and one that sets only
  `preparation_error_document_id`, are each refused by the database; both
  set, and both null, are accepted), and `migration_blocks_transform_drafts`:
  migrate with every migration but the last, this plan's
  (`migrate_with(&store.migrations()[..store.migrations().len() - 1])`,
  never a count, so that a renumber at merge leaves the test as it is,
  Global Constraints), write with store methods that `main` already has
  (they touch none of this migration's columns) a draft with
  `transform_pdf_fields` and documents 2
  (order 1) and 1 (order 2), a draft with the flag and no document, a
  draft without the flag and a sent envelope with it, then `migrate()`:
  the first draft is blocked with `INVALID_REQUEST_PARAMETER` on document
  2; the others, the draft without documents included, are neither
  blocked nor in error; every `document.transform_pdf_fields` is false; no
  job row exists. In `tests/blobs.rs`, `derived_blobs_roundtrip_s3` (skipped
  like `roundtrip_s3` when `SIGNXLINE_TEST_S3_ENDPOINT` is unset; run by
  `make test-s3`): put a PNG (`image/png`, a 1 × 1 PNG written as a byte
  constant in the test) and a working copy (`application/pdf`) for one
  account; each reads back equal, the meta's content type is the one put;
  another account cannot read either; after `delete` each is `NotFound`.
  The blob store does not look at content types, so this test passes
  before this plan too: it is a smoke test of the two new kinds of blob on
  S3, not a failing-first test, and step 2's expected failure does not
  count on it.
- [ ] **Step 2:** `cargo test -p signxline-store --test sqlite`. Expected: FAIL.
- [ ] **Step 3: Implement** both drivers.
- [ ] **Step 4:** `cargo test -p signxline-store`, `cargo test -p signxline-api`
  (`fault_tx!` compiles), `make test-pg`, `make test-s3`, `make lint`,
  `make deny`, `make test`. Expected: PASS; `migration_files.rs` sees
  `0005_pdf_server.sql` in both lists.
- [ ] **Step 5: Review and commit** `feat(store): pages, tabs, anchors and page images`.
- [ ] **Step 6:** right after the commit, `scripts/check-migrations.sh
  upstream/main HEAD` (it compares commits, so it sees the migration only
  once it is committed). Expected: PASS. If it fails, the fix is a new
  commit, checked the same way, before Task 7 starts.

### Task 7: The worker protocol and the child

**Safety-critical:** yes (`Cargo.toml`, `Cargo.lock`; the child is the
isolation boundary of spec §13). Strong review before the commit.

**Files:**
- Create: `apps/signxline/src/render/mod.rs`, `src/render/protocol.rs`,
  `src/render/child.rs`, `src/render/convert.rs`,
  `crates/signxline-api/src/render.rs`,
  `crates/signxline-core/src/page_image.rs`
- Create: `crates/signxline-api/tests/common/pdf.rs` (the test PDF writer,
  reading 14; its first line is `#![allow(dead_code)]`, as each test binary
  that includes it uses only some builders)
- Modify: root `Cargo.toml` (`signxline-pdf` and `rustix` entries; `png`
  moves out of "# Dev and test only."), `apps/signxline/Cargo.toml`
  (`signxline-pdf` and `png` under `[dependencies]`, `rustix` under
  `[target.'cfg(unix)'.dependencies]`), `apps/signxline/src/lib.rs`
  (`pub mod render;`, like the other modules, so that items the binary does
  not reach yet in this task are not dead code under clippy's
  `-D warnings`), `src/cli.rs` (the hidden subcommand), `crates/signxline-api/src/lib.rs`,
  `crates/signxline-core/src/lib.rs`
- Test: `apps/signxline/tests/render_worker.rs`,
  `crates/signxline-core/tests/page_image.rs`, unit tests in
  `protocol.rs`, `child.rs` and `crates/signxline-api/src/render.rs`

**Interfaces:**
- `signxline_api::render` (spec §11.1):
  `#[async_trait] pub trait Renderer: Send + Sync { async fn run(&self, request: RenderRequest) -> Result<RenderOutput, RenderError>; fn observe_cache(&self, _hit: bool) {} }`
  (`observe_cache` is the hook through which the API reports page-image
  cache hits and misses, Task 12; `RenderPool` counts them as a metric, so
  `signxline-api` needs no `metrics` dependency);
  `RenderRequest { kind: RenderKind, slot: Slot, document: Bytes, page_sizes: Option<Vec<PageBox>>, calls: Vec<Call>, window_budget: Option<u64> }`
  (`page_sizes`: the stored pages, when known, for the PNG-size check of
  Task 8; when `None`, the calls must begin with `Open`);
  `pub enum RenderKind { Prepare, Image, Pages }` (the `kind` label of
  `signxline_render_seconds`); `pub enum Slot { Send, Job, Image }`;
  `pub enum Call { Open, HasSignatures, FormFields { max_fields: u32, max_reply_bytes: u64 }, RemoveFormFields, FindAnchors { queries: Vec<AnchorQueryKey>, max_per_query: u32, max_total: u32 }, StampCheck { text: String }, Render { page: u32, rule: ImageRule } }`;
  `pub enum Reply { Pages(Vec<PageBox>), Signed(bool), Fields(Vec<FieldRecord>), Rewritten(Bytes), Unchanged, Matches(Vec<Vec<MatchBoxes>>), Stamped, Image { page: u32, width: u32, height: u32, png: Bytes } }`
  (`Unchanged`: `RemoveFormFields` on a document without form fields; no
  bytes follow and no working copy is written);
  `RenderOutput { replies: Vec<Reply>, error: Option<(usize, PdfFailure)>, window_ended: bool }`;
  `pub enum PdfFailure` (the library's variants by name, with their numbers
  only, plus `TooManyMatches`, `TooManyFields`; the library's `PdfError` is
  `#[non_exhaustive]`, so the child's match on it ends in a wildcard arm
  that gives `PdfFailure::Internal`, which Task 9c and Task 12 map like the
  library's own `Internal`: `PDF_VALIDATION_FAILED` in preparation,
  `PAGE_IMAGE_NOT_FOUND` in a page read);
  `pub struct RenderError { at: usize, failure: RenderFailure }`, where `at`
  is the index of the call in flight: the number of complete replies read
  before the failure (0 when no child ran), so that the caller maps a
  failure during `FindAnchors` differently from one during any other call
  (Task 9c); `pub enum RenderFailure { Cpu, Wall, Aborted, TooLarge, Crashed { detail: String }, Protocol, Unavailable, Busy }`.
  Hand-written `Debug` of `RenderRequest`, `Reply` and `RenderOutput`:
  the calls' kinds, counts, sizes and lengths; never the document, a
  query text, a field's name or value, or PNG bytes.
- `signxline_core::page_image`: `pub struct ImageRule { dpi: Option<u32>, max_width: Option<u32>, max_height: Option<u32>, list_caps: bool }`;
  `pub fn plan(page: &PageBox, rule: &ImageRule) -> ImagePlan` with
  `ImagePlan { size: PlanSize, width: u32, height: u32, dpi: u32 }`
  (`PlanSize::Width(u32)` for exactly one of 480, 960, 1600 as `max_width`
  with no `dpi` or `max_height`, as long as that width keeps the image
  within the library's limits; else `PlanSize::Scale(f64)`, lowered as
  below, also for those widths); the scale is
  `dpi/72` (94 by default), lowered by `max_width`, `max_height`, the
  library's 8192 a side and 32 million pixels, and with `list_caps` by 1600
  wide and 4 million pixels; reading 13 for rounding; `dpi` the effective
  one rounded down, at least 1. `width` and `height` are computed with the
  library's own expressions (`signxline-pdf`, `render.rs`, `image_size`,
  lines 48 to 62 on `main`), in the same order of operations: for
  `Width(w)`, `w` and `max(1, round(page.height * w / page.width))`; for
  `Scale(s)`, `max(1, round(page.width * s))` and `max(1,
  round(page.height * s))`, with `f64::round`; and the same limits
  (8192 a side, 32,000,000 pixels), so the plan is the size the library
  renders.
- `render::protocol` (spec §10.2): `TAG_JSON = b'J'`, `TAG_BYTES = b'B'`,
  `write_frame`, `async fn read_frame(reader, cap: u64) -> Result<Frame, FrameError>`
  (`FrameError::OverCap { len }` before reading the body), the serde types
  `WireRequest { v: 1, calls: Vec<WireCall> }` and
  `WireReply` (`{"ok": …}`, `{"ok": "unchanged"}` for `RemoveFormFields`
  without fields, `{"err": "<variant>", …numbers}`, `{"done": true}`), both
  `deny_unknown_fields`, and the caps `JSON_CAP = 4 MiB`,
  `FIELDS_CAP = 8 MiB`, `IMAGE_CAP = 100 MiB`, `WINDOW_IMAGE_CAP = 16 MiB`,
  `fn rewrite_cap(document_max_bytes) = 2 × document_max_bytes`. Conversions
  to and from the wire types live here; the library gets no serde.
- `render::convert` (new): the pure conversions and rules both the child
  and the in-process test renderer need: `signxline_pdf::FormField` to
  `FieldRecord`, `AnchorMatch` to `MatchBoxes`, `PageInfo` to `PageBox`,
  `ImagePlan` to `RenderSize`, the RGBA-to-RGB PNG encoding with `png`, the
  `FindAnchors` and `FormFields` caps, and `run_call(doc, call) -> Result<…>`
  that runs one `Call` on a `Document`. It names only external crates
  (`signxline_pdf`, `signxline_core`, `signxline_api`, `png`), never
  `crate::`, so that `crates/signxline-api/tests/common/renderer.rs` can
  use the same file (Task 9a): the test crate of `signxline-api` declares
  `#[path = "../../../../apps/signxline/src/render/convert.rs"] pub mod convert;`
  in `tests/common/mod.rs`, and `renderer.rs` reaches it as
  `super::convert`. The child and `LocalRenderer` thus differ only in
  where the calls run. As the file is compiled into those test crates too,
  it holds no `#[cfg(test)] mod tests`: its conversions are tested through
  `render_worker.rs` and `render_parity.rs`.
- `render::child::run(args: ChildArgs) -> ExitCode` (new) for
  `signxline render-worker --parent <pid> --memory-mib <n> --cpu-secs <n>`,
  a hidden subcommand. It returns its own `ExitCode` and reads no
  configuration, so `cli::main` dispatches it before `run` is called;
  `run`'s exhaustive match lists `Command::RenderWorker { .. }` in the arm
  of the commands that need nothing (`cli.rs`, the arm with
  `Command::Version | Command::Dev { .. } | …`, near line 431), which
  `main` never lets it reach. In order: a panic hook that prints nothing
  (`quiet_panic_hook`); on Linux (`#[cfg(target_os = "linux")]`)
  `set_parent_process_death_signal(SIGKILL)`; on Unix (`#[cfg(unix)]`)
  `getppid() == --parent` or exit at once with code 3 (`EXIT_ORPHANED`); on
  Linux `set_no_new_privs`; on Unix `setrlimit` of `AS` (`memory_mib` MiB),
  `CPU` (soft `cpu_secs`, hard `cpu_secs + 1`), `FSIZE` 0, `CORE` 0,
  `NOFILE` 16, soft and hard alike except `CPU`. Elsewhere none of these
  exist, and only the parent's wall clock bounds the child (spec §10.5).
  Then it reads the request, runs the calls in order on one `Document` (the
  output of `remove_form_fields` replaces it for later calls; for
  `RemoveFormFields` the child first calls `form_fields()`, and when that
  is empty it answers `{"ok": "unchanged"}` with no `B` frame and does not
  call `remove_form_fields`, which always rewrites; the document stays.
  `form_fields()` leaves out a field shown on no page, so a document whose
  only fields are shown nowhere is `Unchanged` and keeps them, spec §7.1), stops at the first error, writes
  `{"done": true}` and exits 0. No thread, no runtime, and no signal
  handler: `SIGXCPU` keeps its default action (spec §10.3).
  `Render` drops the alpha channel (the library's pixels are opaque) and
  writes an 8-bit RGB PNG with `png`. `FindAnchors` answers
  `TooManyMatches` when a query has more than `max_per_query` or all more
  than `max_total`; `FormFields` answers `TooManyFields` past `max_fields`
  widgets or `max_reply_bytes` of reply.
- [ ] **Step 1: Write the failing tests:**
  - `page_image.rs` (Letter 612 × 792 unless said): default → 799 × 1034,
    dpi 94; dpi 1 → 9 × 11 (8.5 rounds to 9); dpi 310 → 2635 × 3410;
    `max_width 480` → `Width(480)`, 480 × 621; 960 → 960 × 1242; 1600 →
    1600 × 2071; `max_width 500` → 500 × 647, `Scale`; `max_height 500` →
    386 × 500, dpi 45; dpi 310 with `list_caps` → 1600 × 2071, dpi 188; a
    page of 14400 × 14400 at the default → 5656 × 5656 (a scale of
    0.392837 gives 5657 a side, 32,001,649 pixels, lowered once more);
    `max_width 480` with `dpi 94` → `Scale` (not one of the three widths);
    `max_width 480` on a page of 612 × 100000 points → `Scale` (width 480
    would make it 78,431 high), 50 × 8192.
  - In `render_worker.rs`, `plan_matches_library_size`: for about 200
    empty one-page PDFs whose sizes cover the rounding edges (widths and
    heights from 1 to 14,400 points, A4's 595.28 × 841.89, sizes whose
    `side × scale` falls on `.5`) and for each rule above, render through
    `convert::run_call` with the plan's `PlanSize` and assert that the
    library's `PageImage` has the plan's `width` and `height`. Empty
    pages keep each render quick; the few that hit a limit are the
    slowest cases.
  - `protocol.rs` unit tests: a frame round trip for `J` and `B`; for each
    cap (`JSON_CAP`, `FIELDS_CAP`, `IMAGE_CAP`, `WINDOW_IMAGE_CAP`,
    `rewrite_cap(26_214_400)` = 52,428,800) a frame exactly at the cap is
    read and one byte over is `OverCap` without reading the body; an
    unknown tag and a truncated length are errors; a request and a reply
    with an unknown field are refused; `unchanged_reply_has_no_bytes` (the
    `RemoveFormFields` reply `{"ok": "unchanged"}` decodes to
    `Reply::Unchanged`, and a `B` frame after it where none is due is a
    protocol error); `wire_request_debug_hides_text` (a query text
    `MARKER-7` absent); `wire_reply_debug_hides_text` (a field value
    `MARKER-8` absent).
  - `render.rs` unit tests (`signxline-api`): `reply_debug_hides_content`
    and `render_output_debug_hides_content` (a `Fields` reply with a value
    `MARKER-9`, a `Matches` reply, and an `Image` reply whose PNG bytes are
    `MARKER-PNG` → none in the `Debug`), `request_debug_hides_document`.
  - `render_worker.rs` (Linux, real binary `CARGO_BIN_EXE_signxline` with
    `std::process`, the parent's own PID as `--parent`):
    `round_trip_each_call` on the test writer's two-page PDF: `open` →
    pages (1, 612, 792, 0) and (2, 792, 612, 90); `has_signatures` →
    false; `form_fields` on the form PDF → one record per widget;
    `remove_form_fields` → a `B` frame that `form_fields` in the same
    request then reads as empty; `remove_form_fields` on the two-page PDF
    (no form) → `{"ok": "unchanged"}` and no `B` frame; `find_anchors` for `/sn1/` → one match on
    each page; `stamp_check` → `ok`; `render` page 1 at width 480 → a `B`
    frame starting with the PNG signature whose header says 480 × 621.
    `errors_stop_the_calls`: `render` of page 3, then `open` → the error
    `PageOutOfRange { page: 3, pages: 2 }` and no reply for `open`.
    `too_many_matches`: a page with 1002 `x`, one-character query `x`,
    `max_per_query 1001` → `TooManyMatches`. `too_many_fields`: 10,002
    widgets, `max_fields 10_001` → `TooManyFields`; 2,000 widgets whose
    values are 4,400 bytes each (8,800,000 bytes of text, under the
    library's 16 MiB) → `TooManyFields` by `max_reply_bytes`.
    `open_of_80000_pages_is_too_large`: 80,000 empty pages with the A4 box
    `[0 0 595.2755905511812 841.8897637795276]` (about 80 bytes of JSON a
    page, 6.4 MB in all) → the `open` reply frame is over `JSON_CAP`.
    `orphan_child_exits_at_once`: `--parent` set to the PID of a child the
    test started and reaped (`/bin/true`), with stdin left open → exits
    with code 3 within 10 seconds (a generous bound; it exits before
    reading anything), nothing on stdout. That PID is never the test
    process's own, so `getppid()` cannot match it, also when the test runs
    as PID 1 in a container, where `--parent 1` would name the real parent
    (review round 8, N4).
    `panic_hook_prints_nothing`: the test binary runs itself on an ignored
    helper test (`#[ignore]`, run only with an environment variable set)
    that installs `quiet_panic_hook` and panics with `MARKER-PANIC`; the
    helper's stderr does not contain `MARKER-PANIC`.
- [ ] **Step 2:** `cargo test -p signxline --test render_worker`. Expected: FAIL.
- [ ] **Step 3: Implement.** The test PDF writer comes first:
  `crates/signxline-api/tests/common/pdf.rs` (new, reading 14): objects as
  text, a classic cross-reference table with computed offsets, uncompressed
  streams; builders for text pages, rotation, page boxes, text in white on
  white (the hidden-text test of Task 9c), form fields of every kind (with
  widgets and appearance states), a signed signature field, form XObjects
  and image XObjects. Two helpers need no crate: `noise(seed, len)`, a
  seeded inline generator (a 64-bit xorshift) for the incompressible
  pixels of Task 12, so no `rand` dependency is added; and `run_length(byte,
  len)`, a `/RunLengthDecode` stream (PDF 32000-1, 7.4.5, which `hayro`
  decodes): `0x81 byte` for each run of 128 bytes, one shorter run for the
  rest, then the end mark `0x80`, so that 96,000,000 bytes take 750,000
  pairs, about 1.5 MB of file (the memory test of Task 8).
  `run_length_image_renders` in `render_worker.rs` renders a 64 × 64 grey
  image built with it and decodes the PNG (`png` is a dependency of the
  app) to check its pixels' color. Each test file of `apps/signxline/tests/` that uses it
  declares `#[path = "../../../crates/signxline-api/tests/common/pdf.rs"] mod pdf;`;
  `crates/signxline-api/tests/common/mod.rs` declares `pub mod pdf;` in
  Task 9a.
- [ ] **Step 4:** `cargo test -p signxline -p signxline-core`, `make lint`,
  `make deny`, `make test`. Expected: PASS. List the lock's changes (none
  expected beyond the new edges) for the pull request.
- [ ] **Step 5: Review and commit** `feat(render): the worker child and its protocol`.

### Task 8: The pool, its limits and its configuration

**Safety-critical:** yes (the isolation boundary; `apps/signxline/src/config.rs`
guards that fail closed). Strong review before the commit.

**Files:**
- Create: `apps/signxline/src/render/pool.rs`, `src/render/config.rs`
- Modify: `apps/signxline/src/config.rs` (`render: RenderConfig`,
  `#[serde(default)]`, `check_render`), `src/bootstrap.rs` (`App` gains
  `render_exe`), `src/cli.rs` (`check_render` beside `check_api` before
  `serve`), `src/server.rs` (`check_render` in `run`, the platform
  refusal), `src/telemetry.rs` (metric descriptions, if listed
  there, the cache counter included), `apps/signxline/tests/common/mod.rs`
  (the non-Linux setting, and `app()` setting `render_exe` to
  `env!("CARGO_BIN_EXE_signxline")` before its `Arc`)
- Test: `apps/signxline/tests/render_pool.rs`, `tests/config.rs`,
  `tests/cli.rs`

**Interfaces** (spec §10.1, §10.3 to §10.6):
- `pub struct RenderConfig` (`deny_unknown_fields`, defaults of §10.4):
  `send_workers` 2, `job_workers` 1, `image_workers` 2 (1 to 64);
  `memory_mib` 2048 (256 to 65,536); `prepare_cpu_secs` 20,
  `prepare_wall_secs` 30, `image_cpu_secs` 10, `image_wall_secs` 15 (1 to
  600); `allow_unenforced_memory_limit` false. `check_render` refuses each
  value out of range with the key's name. It runs for every role, like
  `check_api`: in `cli.rs` before `serve` (a start-up refusal, exit 2) and
  again at the start of `server::run`, as the worker role starts children
  too.
- `pub struct WorkerExe { path: PathBuf, identity: Option<ExeIdentity> }`
  (new), built by `WorkerExe::running()` or `WorkerExe::given(path)` (and,
  for tests only, `#[doc(hidden)] WorkerExe::checked(path)`: a given path
  whose identity is recorded and checked on any system), and
  `App` gains `pub render_exe: Option<PathBuf>` (new; `bootstrap` sets
  `None`). When it is set, the pool uses `WorkerExe::given(path)`: that
  path as is, with no identity check. Else `WorkerExe::running()` (spec
  §10.1): on Linux the path `/proc/self/exe` (exec through the link runs
  the parent's own file even after an upgrade renamed a new binary over
  it; `current_exe()` would read the link and give `"… (deleted)"`), with
  no identity check, as none is needed; on any other system
  `std::env::current_exe()` and its `ExeIdentity` (new) recorded at start:
  `ExeIdentity { len, modified, dev_ino: Option<(u64, u64)> }` (the device
  and inode on Unix through `std::os::unix::fs::MetadataExt`, `None`
  elsewhere). Before every start on those systems the pool reads the
  file's metadata again; a different identity, or metadata it cannot read,
  refuses the start as `Unavailable` (logged once per refusal as an error,
  "the server binary changed; restart the server", with no path), so no
  child of another build runs until a restart (fail closed). The build ID
  of Task 9a is read from the same file at start. Tests set `render_exe` to
  `env!("CARGO_BIN_EXE_signxline")` (the test binary is not `signxline`)
  or to a fake child script, before the `App` goes into its `Arc`; this is
  the one injection point, for `serve`, `serve_with_listeners` and
  `router` alike, so no signature of `serve` changes.
- `pub struct RenderPool` implementing `Renderer`:
  `RenderPool::new(config: &RenderConfig, exe: WorkerExe, document_max_bytes: u64, role: ServeRole) -> Arc<RenderPool>`
  (`ServeRole::Worker` has no `Send` or `Image` slots, `ServeRole::Api` no
  `Job` slots); three
  `tokio::sync::Semaphore`s. One spawner thread (`std::thread`, lives as
  long as the pool: dropping the pool ends it, and the children it started
  die with it through `PR_SET_PDEATHSIG`, also one an in-flight request
  still holds; in the server the pool lives as long as the process) holds
  the runtime's `Handle`, enters it and spawns
  each child with `tokio::process::Command`: the executable, the
  arguments, an empty environment, working directory `/`, stdin and stdout
  piped, stderr to `/dev/null`, `kill_on_drop(true)`. The async side asks it
  over a channel and gets the `Child` back.
- Per request: wait for a slot (the gauge `signxline_render_slots_waiting`
  counts waiters); an `Image` request that waits longer than
  `image_wall_secs` returns `Busy`; then the child, and from its start the
  wall clock, under which the request frames are written, stdin closed and
  the replies read (a child that does not read its stdin cannot hold the
  slot past the clock), each frame's length
  checked against its cap before its body; for `Render` in a request with a
  `window_budget`, a frame whose length would take the window past the
  budget is not read: the child is killed and the output ends with
  `window_ended` (the first image is always read). The replies must match
  the calls in number and kind, and a PNG's header must give the
  `ImagePlan` size of its page, from the `open` reply of the same request
  or else from `RenderRequest::page_sizes`; a request with neither is
  refused before any child starts (`Protocol`). A failure carries `at`, the
  number of complete replies read before it.
- `observe_cache(hit)` counts `signxline_page_image_cache_total{result=hit|miss}`.
- Test hooks (new, `#[doc(hidden)]`, for tests only):
  `RenderPool::hold_slot(slot) -> SlotGuard` takes one permit of a slot and
  keeps it until the guard drops, so a test can hold a slot without a slow
  render; `RenderPool::on_spawn(f: Box<dyn Fn(u32) + Send + Sync>)` calls
  `f` with each child's process ID right after the spawner starts it.
- Outcomes (spec §10.3): `SIGXCPU` → `Cpu`; the wall clock passed and the
  parent killed it → `Wall`; `SIGABRT` → `Aborted`; a frame over its cap →
  `TooLarge` (the child killed); any other exit or signal before `done`, a
  `SIGKILL` the parent did not send included → `Crashed` with the signal or
  code (the parent reads only the exit status: no `rusage`, no `libc`); a
  protocol fault after a normal exit → `Protocol`; no child started →
  `Unavailable`. Logged as the table says, never with document or reply
  bytes. A protocol fault is logged as its kind only (`unknown_tag`,
  `wrong_kind`, `bad_json`, `png_size`, …): never `serde_json`'s error
  message, which can quote the reply, and `RenderFailure::Protocol` carries
  no text.
- Metrics (§10.6): `signxline_render_seconds{kind=prepare|image|pages}`
  (the label from `RenderRequest::kind`),
  `signxline_render_failures_total{reason=cpu|wall|aborted|too_large|crashed|protocol|pdf}`,
  `signxline_render_slots_waiting`, and
  `signxline_page_image_cache_total{result=hit|miss}` through
  `observe_cache` (the API calls it from Task 12).
- Platforms (§10.5): `server::run` refuses to start outside Linux unless
  `render.allow_unenforced_memory_limit` is true, and then logs one warning;
  on Linux the setting changes nothing. `examples/dev.yaml` does not set it
  (Task 14 says so in the README): a contributor on another system sets it,
  or `SIGNXLINE_RENDER__ALLOW_UNENFORCED_MEMORY_LIMIT=true`, on purpose.
  `apps/signxline/tests/common/mod.rs` sets it for test configs only when
  `cfg!(not(target_os = "linux"))`.
- [ ] **Step 1: Write the failing tests:**
  - `config.rs`: `render_defaults` (the values above with no `render`
    section), `render_ranges_checked` (for each key, the low edge minus one
    and the high edge plus one refused naming the key; both edges
    accepted), `render_unknown_key_errors`, and, in `tests/cli.rs`,
    `render_checked_for_every_role` (an out-of-range `render` value refuses
    `serve` with each of the three roles, exit 2, before anything starts).
  - `render_pool.rs` (Linux, real binary unless said). Rules for these
    tests: a fake child is a `#!/bin/sh` script in a temporary directory
    under `env!("CARGO_TARGET_TMPDIR")` (not the system temporary
    directory, which may be mounted `noexec`)
    that uses absolute paths, writes frame headers with `printf` and octal
    escapes (`printf 'J\000\100\000\001'`), and ends with
    `exec /bin/sleep 600` where it must stay alive, so the process the pool
    kills is the one it started. Every script, the replacement file of
    `changed_exe_refused` included, is written once by a helper
    `scripts()` behind a `static OnceLock`, each file closed before the
    next is written, and every test of `render_pool.rs` calls `scripts()`
    before its first spawn. The helper then starts each script once
    directly (`std::process::Command`, the argument `--probe`, on which
    each script exits 0 at once) and retries a start that fails with
    `ETXTBSY` (`raw_os_error() == Some(26)`) at most 5 times, 100 ms
    apart, then panics. Why: Linux refuses to start a file that any
    process holds open for writing, and a child forked by another test
    thread while a script's write descriptor is open keeps that
    descriptor until its own `exec` (rust-lang/rust#114554), so the pool
    would answer `Unavailable` on some runs only. Writing every script
    before any test spawns closes that window; the bounded retry guards it
    should a later test spawn before calling `scripts()`. It lives in the
    test helper only: the pool does not retry, and an `ETXTBSY` from a real
    start stays `Unavailable`. Every timing assertion is bounded on both
    sides, at least the limit and at most the limit plus 10 s; and each
    "then a normal request" runs on another slot kind with that kind's
    default limits (for example a `Job`-slot `open` with 20 s of CPU after a
    test that set the `Send` limits to 1 s), so recovery does not depend on
    the limit just reached. Tests:
    `round_trip_through_the_pool` (`open` and a 480-wide `render` of the
    Letter page → 480 × 621); `cpu_limit_kills_and_pool_recovers` (a page
    whose content draws form XObject `A` 1000 times, `A` draws `B` 1000
    times, `B` fills a path; the `Render` sent on the `Send` slot with kind
    `Prepare`, `prepare_cpu_secs` 1, `prepare_wall_secs` 30 → `Cpu` within
    [1 s, 11 s], then a normal request succeeds on the same pool);
    `wall_limit_kills_and_pool_recovers` (a fake child that reads nothing
    and ends in `exec /bin/sleep 600`, wall 2 → `Wall` within [2 s, 12 s],
    the child gone, then a normal render by the real binary); `wall_limit_on_the_real_binary`
    (the brief's test: the CPU file with a third level, `B` drawing `C` 1000
    times, CPU 600, wall 2 → `Wall`; a render of 10^9 fills cannot finish
    in 2 s; if the library refuses the file as `TooComplex`, the third
    level is lowered, never below a count whose render was measured once at
    over 20 s, which the test's comment records);
    `stdin_not_read_is_wall` (a fake child that never reads its stdin, and a
    document larger than the pipe buffer, wall 2 → `Wall`: the request write
    is under the clock);
    `memory_limit_aborts_and_pool_recovers` (a page of 4000 × 8000 points
    rendered at scale 1, 32,000,000 pixels, that draws a grey image
    XObject of 12,000 × 8000 pixels (`/DeviceGray`, 8 bits) as a
    `/RunLengthDecode` stream from `run_length`, 96,000,000 bytes decoded;
    on a pool with `memory_mib` 256, first a control on that same pool and
    slot kind: `open` and a 480-wide `render` of the Letter page succeed
    (480 × 621), which shows that the child starts, reads a request and
    renders under that limit; then the heavy file → `Aborted`, then a
    normal request; if the control fails, the test fails, never skips,
    with the message "memory_mib 256 is too low for a normal page: the
    configured minimum (spec §10.4) must be raised", as `Aborted` would then
    say nothing about the render and the minimum the configuration accepts
    would not serve a normal page; the control passing is what shows that
    minimum to be usable; if the heavy render
    succeeds, the test fails: its limit is never raised, the file is made
    heavier); `run_length_image_renders`;
    `reply_over_cap_kills_child` (a fake child that writes a `J` frame
    header of `JSON_CAP + 1` and then `exec /bin/sleep 600` → `TooLarge`
    within 10 s, the script's process gone, the next request served by the
    real binary); `protocol_fault_logs_no_text` (a fake child answering
    `{"err":"MARKER-11"}` to `open` and exiting 0 → `Protocol`; the captured
    logs and the `Debug` of the failure hold no `MARKER-11`); `caps_through_the_pool` (fake children, one case each for
    `FIELDS_CAP` on a `FormFields` reply, `rewrite_cap(document_max_bytes)`
    on a `RemoveFormFields` `B` frame, `IMAGE_CAP` on a `Render` `B` frame,
    and `WINDOW_IMAGE_CAP` on a `Render` `B` frame of a request with a
    `window_budget`: a header exactly at the cap with its body is read, and
    one byte over → `TooLarge` without the body being read, the child gone,
    and the next request served); `open_of_80000_pages_through_the_pool`
    (Task 7's file → `TooLarge`, then a normal request is served);
    `wrong_reply_kind_is_protocol` (a fake child that answers `Stamped` to
    `open` and exits 0 → `Protocol`); `png_of_wrong_size_is_protocol`
    (sizes from the `open` reply, and from `page_sizes`);
    `failure_index_is_the_call_in_flight` (a fake child that answers `open`
    and then exits with code 9 during `FindAnchors` → `at` 1, `Crashed`);
    `sigkill_not_sent_is_crashed` (a fake child that kills itself with
    `SIGKILL` at once → `Crashed`, not `Cpu`, within 10 s); `window_ends_in_the_pool`
    (the real binary, a request with `window_budget` set to the first
    image's size plus one byte and two `Render` calls of the same page →
    one `Image`, `window_ended`, the child killed before the second body is
    read, and the next request served); `child_dies_with_its_parent` (the
    test binary runs itself on an ignored helper that builds a pool with an
    `on_spawn` hook printing the child's process ID, starts a render of the
    CPU file with CPU 600 and wall 600 and sleeps; the test reads the ID,
    kills the helper with `SIGKILL`, and sees the child gone within 10
    seconds: no `/proc/<pid>` entry, or one whose state in
    `/proc/<pid>/stat` is `Z`, as a dead child of a dead parent may wait to
    be reaped); `image_slot_wait_is_busy` (`image_workers` 1,
    `image_wall_secs` 1, the slot held through `hold_slot` for the whole
    test, an image request → `Busy` after about 1 s; the guard then
    dropped, the next request served); `changed_exe_refused` (a pool over
    a fake child script given through `WorkerExe::checked(path)`, a
    `#[doc(hidden)]` constructor that records the identity on any system,
    so the check runs on Linux CI too: a first request starts the script;
    the script is then replaced by a rename of another file over it → the
    next request is `Unavailable`, `on_spawn` is not called and no child
    starts; a request on a pool over an unchanged script still runs);
    `image_slots_do_not_delay_send`
    (both image slots held through `hold_slot`, a `Send` request starts at
    once and succeeds); `no_api_role_no_send_or_image_slots`; `metrics_labels_hold_no_ids`
    (the rendered metrics text has only the labels above, the `kind` label
    taking the request's kind).
  - Unit tests in `pool.rs`: `running_exe_is_proc_self_exe` (Linux:
    `WorkerExe::running()` has the path `/proc/self/exe` and no identity;
    the path is the part a test can reach: started from a test binary,
    `/proc/self/exe` would run the test harness, not `signxline`, so no
    test starts a child through `running()`, and that the kernel runs the
    parent's own file through the link rests on `proc(5)`, named in the
    test's comment);
    `exe_identity_detects_replacement` (Unix, on files in a
    `tempfile::tempdir()`, removed when the test ends: `tempfile` is
    already a dev-dependency of `apps/signxline`, so nothing is added;
    `CARGO_TARGET_TMPDIR` is set only for integration tests and benches,
    not for unit tests in `src/`, and this test only reads metadata and
    never starts the files, so a `noexec` temporary directory does not
    matter. An unchanged file matches; a file renamed over
    it, one rewritten in place with another length, and a deleted one each
    refuse); `given_exe_is_used_as_is` (`WorkerExe::given(path)` keeps the
    path and checks nothing).
- [ ] **Step 2:** `cargo test -p signxline --test render_pool --test config`. Expected: FAIL.
- [ ] **Step 3: Implement.** The CPU file's counts are what the test needs on
  a fast machine; if the render finishes under 1 s anyway, the counts go
  up, never the limit.
- [ ] **Step 4:** `cargo test -p signxline`, `make lint`, `make deny`,
  `make test`. Expected: PASS.
- [ ] **Step 5: Review and commit** `feat(render): the worker pool, its limits and configuration`.

### The order of Tasks 9 and 9a to 9d

The former single Task 9 is split into five commits, each with its own tests
and review. **Task 9** keeps its number because the sign-off on
`IGNORED_FIELDS` names it. It holds `envelopeIdStamping` and nothing else,
and it depends only on Task 6. Tasks 9a to 9d run in that order and do not
depend on Task 9, so while its sign-off is pending they may come before it.
Each of them compiles and passes the checks on its own:

- 9a: the build ID, `RenderSetup`, the one `ApiState` and the test renderers.
- 9b: tab intake.
- 9c: the preparer and the send.
- 9d: tabs after the send.

### Task 9: `envelopeIdStamping` stored and answered

**Safety-critical:** treated as yes. It is a write on an authenticated
route, and it changes an existing assertion's list (see "Existing
assertions affected"), which **needs the sign-off of the person directing the work before this
task starts**. Strong review before the commit.

**Files:**
- Modify: `crates/signxline-api/src/fields.rs` (`IGNORED_FIELDS`, the new
  `DOCUMENTS_IGNORED_FIELDS`, the create and update probes, and the module
  doc at lines 32 to 33 on `main`),
  `src/envelopes.rs` (create, `PUT /envelopes/{envelopeId}`,
  `embedded_response`), `src/model.rs` (`EnvelopeResponse` gains
  `envelope_id_stamping`), `src/write.rs`
- Test: `crates/signxline-api/tests/envelopes.rs` (`get_envelope_fields`,
  the new `envelope_id_stamping_stored`), `tests/documents.rs` (the new
  `documents_put_still_logs_envelope_id_stamping`), unit tests in
  `fields.rs`

**Interfaces** (spec §4, D-0149):
- `envelopeIdStamping` is read as a boolean (`true`, `"true"`, `false`,
  `"false"`, any case of the strings) with 1.3's `opt_str_or_bool`, in the
  create's definition and in the update's body. Any other value (an
  object, a number, another string) fails `parse_json` as every boolean
  field of 1.3 does: `INVALID_REQUEST_BODY`, the message ending with the
  path `envelopeIdStamping`, nothing stored.
- It leaves `IGNORED_FIELDS` (`[&str; 5]` becomes `[&str; 4]`), the list
  of `check_fields` (create) and `check_update_fields` (`PUT
  /envelopes`), whose probes no longer look for it.
  `check_documents_fields` (`PUT …/documents`) uses a new
  `pub const DOCUMENTS_IGNORED_FIELDS: [&str; 5]`, the five of today in
  today's order, so that operation still accepts, ignores and logs the
  field, as before (spec §4: no new behaviour there).
- The module doc of `fields.rs` (lines 32 to 33 on `main`: "`eventNotification`
  and `envelopeIdStamping` until 1.7 and 1.4b") becomes "`eventNotification`
  until 1.7; `envelopeIdStamping` on `PUT …/documents` only, as 1.4b
  stores it on create and update ([`DOCUMENTS_IGNORED_FIELDS`])", and the
  docs of `check_documents_fields` and of the two lists name which
  operation uses which.
- On create it is stored with the envelope's prep row (`set_envelope_prep`,
  Task 6), in the create's transaction; absent means `false`.
- `PUT /envelopes/{envelopeId}` treats it like `emailSubject`. A value equal
  to the stored one is no edit, on any status: this is the `differs` rule of
  `Update::change` in `envelopes.rs`. Only a different value needs a draft
  outside the recycle bin, else `ENVELOPE_INVALID_STATUS`. An edit is
  audited by the field's name only and clears no mark (spec §9.2,
  "anything else").
- **Answered wherever an envelope is answered** (spec §4).
  - `embedded_response` (`envelopes.rs`), which builds both
    `GET /envelopes/{envelopeId}` and each item of `GET /envelopes` and
    `PUT /envelopes/status` (`list.rs`), reads the envelope's prep row
    (`envelope_prep`) in the read transaction it is given. It answers
    `envelopeIdStamping` (`"true"` or `"false"`) on every envelope.
  - So a list item still equals the `GET` answer, which `list_include_embeds`
    asserts and which stays as it is ("Kept unchanged on purpose").
  - A list reads one prep row per envelope it answers, at most `count`
    rows (1.3's limit), in the same transaction.
  - Tasks 9c and 10 add `pages` and `errorDetails` under `include=documents`
    through the same function, for the same reason.
- [ ] **Step 1: Write the failing tests:**
  - `envelope_id_stamping_stored` takes over the case of the field that
    `ignored_fields_accepted_and_logged_once` loses ("Existing assertions
    affected"). It checks:
    - On create, `"true"` and `true` are stored; absent gives `false`.
      `GET /envelopes/{id}` answers `envelopeIdStamping` as `"true"` or
      `"false"`, and `GET /envelopes?envelope_ids=<id>` answers the same
      value in its item.
    - A draft created with `true`, then its `PUT /envelopes/{id}` with
      `false`: stored and answered, the version up by one, and an audit
      event naming the field and not its value.
    - The same draft's `PUT` with `false` again: `200` and no edit (version
      and audit events unchanged).
    - An envelope created `sent` with `true`: `PUT` with `false` gives
      `ENVELOPE_INVALID_STATUS`; with `true` (equal) it gives `200`.
    - A sent envelope holding the default `false`:
      `PUT {"status": "voided", "voidedReason": "r", "envelopeIdStamping": "false"}`
      voids it.
    - A create with the field writes no "ignored request field" log line
      naming it.
    - A create with `envelopeIdStamping` `{"anything": [1, 2]}`, `"yes"`
      or `1`: `400` `INVALID_REQUEST_BODY`, the message ending with
      `envelopeIdStamping`, no envelope stored. A draft's `PUT` with
      `"yes"`: the same code, the version and audit events unchanged.
  - Unit `documents_still_note_envelope_id_stamping` (`fields.rs`):
    `check_documents_fields` on a body holding every field of
    `DOCUMENTS_IGNORED_FIELDS`, in reverse order → that list in order, with
    `envelopeIdStamping` last.
  - `documents_put_still_logs_envelope_id_stamping` (`tests/documents.rs`):
    a `PUT …/documents` of a draft whose body carries
    `"envelopeIdStamping": "true"` beside its document → applied, the
    envelope's stored `envelopeIdStamping` still `"false"`, and one
    "ignored request field" log line naming the field.
  - Then the existing changes of "Existing assertions affected" for this task:
    - `get_envelope_fields`, with its exact key set grown by
      `envelopeIdStamping`;
    - the three tests that iterate `IGNORED_FIELDS`, now the shorter
      list (`ignored_fields_accepted_and_logged_once`,
      `ignored_fields_found_and_others_skipped`,
      `update_notes_the_ignored_fields`); no test of
      `check_documents_fields` changes.
- [ ] **Step 2:** `cargo test -p signxline-api --test envelopes --test documents`.
  Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** `cargo test -p signxline-api`, `make test-pg`, `make lint`,
  `make deny`, `make test`. Expected: PASS; `list_include_embeds` passes
  unchanged.
- [ ] **Step 5: Review and commit** `feat(api): store and answer envelopeIdStamping`.

### Task 9a: The build ID, the render setup and one `ApiState`

**Safety-critical:** yes, for three reasons:
- `Cargo.toml` and `Cargo.lock`: `sha2` in `apps/signxline`, and the
  dev-dependencies `signxline-pdf` and `png` of `signxline-api`;
- `ApiState`, which every authenticated route reads;
- the router's construction.

Strong review before the commit.

**Files:**
- Create:
  - `apps/signxline/src/build_id.rs`
  - `crates/signxline-api/tests/common/renderer.rs` (`LocalRenderer`,
    `ScriptedRenderer`)
  - `apps/signxline/tests/render_parity.rs`
  - `apps/signxline/tests/build_id.rs`
- Modify:
  - `crates/signxline-api/Cargo.toml` (dev: `signxline-pdf`, `png`)
  - `apps/signxline/Cargo.toml` (`sha2`)
  - `crates/signxline-api/src/state.rs` and `src/lib.rs`
  - `crates/signxline-api/tests/common/mod.rs`: `pub mod pdf;`,
    `pub mod renderer;`, `env_full`, `env_pdf()`
  - `crates/signxline-api/tests/common/pdf.rs` (from Task 7)
  - `apps/signxline/src/server.rs` (`RenderSetup`, `api_state`,
    `router_with`, `router`, `run`)
  - `apps/signxline/src/bootstrap.rs` (`App` gains `build`) and
    `apps/signxline/src/lib.rs`
  - `apps/signxline/tests/common/mod.rs`:
    - `render_setup()`: a `RenderSetup` whose pool runs
      `env!("CARGO_BIN_EXE_signxline")` with `ServeRole::All` and the build
      `"test-build-1"`;
    - `set_render_for_tests(&mut App)`: sets `render_exe` to that binary and
      `build` to `"test-build-1"`;
    - `app()` calls `set_render_for_tests` before it wraps the `App` in its
      `Arc` (it set `render_exe` itself in Task 8), so the tests that build
      their `App` there, `serve_start_makes_first_key_for_api_only` among
      them, never hash a test binary ("Calls that change").
  - `apps/signxline/tests/isolation.rs`: `api_env` builds a `RenderPool`
    over `env!("CARGO_BIN_EXE_signxline")` with the build `"test-build-1"`.
  - The call sites of "Existing assertions affected" for this task: the
    nine `router` calls, `logs.rs`, `logs_envelopes.rs`, and the five
    `bootstrap` + `serve` sites.

**Interfaces:**
- `pub struct BuildId(String)` (new, `signxline-api`).
- `ApiState` gains `renderer: Arc<dyn Renderer>` and `build: BuildId`.
  `ApiState::new(oauth, store, blobs, config, renderer, build)` keeps
  `HeaderCheck` as preparer in this task; Task 9c makes `WorkerPreparer`
  the default.
- `apps/signxline/src/build_id.rs`:
  - `pub fn build_id() -> Result<BuildId, String>` is the SHA-256
    (lower-case hex) of the bytes of `/proc/self/exe` on Linux, and of
    `std::env::current_exe()` elsewhere: the file whose identity
    `WorkerExe::running()` records (Task 8). It is computed once per
    process (a `static OnceLock` keeps the result, an error included).
  - `pub fn build_id_of(path)` reads the file in chunks of 1 MiB into the
    hasher. It never holds the whole file: a debug `signxline` binary is
    about 300 MB.
  - `App` gains `pub build: Option<BuildId>` (`bootstrap` sets `None`). It
    is the same kind of injection point as `render_exe` (Task 8): when set
    it is used as is, else `build_id()`.
- `server::run` builds its one `RenderSetup` (the build ID, then the
  `RenderPool`) at one exact place (review round 10, S3):
  - after every check that can refuse: `check_api`, `check_render` and the
    platform refusal of Task 8, and, for the roles `api` and `all`, also
    `check_serve_config`, the TLS read and the loopback check;
  - before `TokenKeys::ensure_first` (`server.rs:205` on `main`, a store
    write) and before any listener is bound (`server.rs:214–215`), as
    `serve`'s doc promises ("before it creates or binds anything",
    `server.rs:144–147`).

  For the role `worker`, that place is right after `check_api`,
  `check_render` and the platform refusal. So the non-worker block of `run`
  is split into its checks (which return the TLS config) and its start (the
  key, the binds, the routers). The setup is built between the two, once,
  and both the API branch and the worker branch use it.
  - The ID is read through `tokio::task::spawn_blocking` (review round 10,
    N2). The read is once per process, but about 300 MB on the runtime's
    thread would stall every other task, the whole runtime in a
    current-thread test.
  - If the ID cannot be read, `run` refuses to start with an error naming
    the build ID and no path.
  - Injection for the test: `App` gains
    `#[doc(hidden)] pub build_from: Option<PathBuf>` (`bootstrap` sets
    `None`). When `build` is `None` and this is set, the ID is
    `build_id_of(that path)` instead of `build_id()`.
  - So a test whose `serve` is refused never hashes the binary. That covers
    every `serve` subprocess test of `tests/cli.rs` on `main` (lines 47, 65,
    85, 1000, 1019 and 1030, all refusals). The in-process sites that
    bootstrap an `App` set `build` and `render_exe` (below).
- **One `ApiState`** (spec §10.4; review round 7, S4). This variant is
  chosen over sharing only the pool and the build ID, for two reasons. It
  is cheap: one function and one argument. And it is clearer: one OAuth
  state, one `IgnoredFieldLog`, whose "logged once per process" (D-0005)
  then holds across the roles, one pool and one build.
  - `pub struct RenderSetup { pool: Arc<RenderPool>, build: BuildId }`.
  - `pub fn api_state(app: &App, setup: &RenderSetup) -> Arc<ApiState>`
    (new) builds the one `OAuthState` and the `ApiState` with
    `setup.pool` as its renderer and `setup.build`.
  - `pub fn router_with(app: Arc<App>, state: Arc<ApiState>) -> Router`
    (new) builds the OAuth router from `state.oauth` and the API router
    from `state`, so both still use one OAuth state.
  - `pub fn router(app: Arc<App>, setup: &RenderSetup) -> Router` is
    `router_with(app.clone(), api_state(&app, setup))`; the existing test
    calls go through it.
  - `server::run` builds one `RenderSetup` and one `api_state` per process.
    It gives that `Arc<ApiState>` to `router_with` when the role serves the
    API, and Task 10 gives the same `Arc` to `PrepareHandler`.
- [ ] **Step 1: Write the failing tests:**
  - In `apps/signxline/src/build_id.rs` unit tests:
    - `build_id_is_sha256_of_the_executable`: a file written in the test,
      larger than one chunk, compared with `sha2` over its whole bytes;
    - `unreadable_path_is_an_error`;
    - `build_id_computed_once`: a `#[cfg(test)]` counter of the hashings
      that `build_id()` starts, a test hook. After two calls of
      `build_id()` it is 1 and both give the same ID. No timing assertion.
  - `apps/signxline/tests/build_id.rs`, `build_id_timed`: hashes the debug
    `signxline` binary (`env!("CARGO_BIN_EXE_signxline")`, about 300 MB)
    with `build_id_of`, and prints the time and the file's size. It makes
    no assertion on the time.
  - `apps/signxline/tests/server.rs`,
    `unreadable_build_id_refuses_before_anything`:
    - Setup: an `App` from `bootstrap` with `render_exe` set, `build`
      `None` and `build_from` a path that does not exist.
    - `serve` with role `all`, on a free loopback port in
      `server.listen`: `Err`, the message naming the build ID.
    - It wrote nothing: `signing_keys(KeyPurpose::Token)` is empty.
    - It bound nothing: no `serving` log line, which `run` writes right
      after the binds, and the port can be bound again at once.
    - With role `worker`: `Err` the same way.
  - `render_parity.rs` (Linux). The test crate declares
    `mod convert { pub use signxline::render::convert::*; }` and includes
    `renderer.rs` by `#[path]`. It runs `Open`, `FormFields`,
    `RemoveFormFields`, `FormFields` again, `FindAnchors` and a 480-wide
    `Render` on `form_pdf` and on `two_pages`, through both `LocalRenderer`
    and a `RenderPool` over the real binary. It asserts equal replies, the
    PNG bytes included.
  - No test checks that `run` builds one state: an axum `Router` does not
    expose its state. The strong review of this task checks it in
    `server::run`.
  - Then the existing calls of "Existing assertions affected" for this
    task: `ApiState::new`'s calls, the `router` calls and the five
    `bootstrap` + `serve` sites. No assertion changes.
- [ ] **Step 2:** `cargo test -p signxline --test render_parity --test build_id --test server`.
  Expected: FAIL.
- [ ] **Step 3: Implement.**
  - `LocalRenderer` runs each call through Task 7's `convert::run_call`, in
    process, with the same caps, on the blocking pool. It differs from the
    child only in where it runs.
  - `ScriptedRenderer` answers what a test sets and records the calls.
  - `renderer.rs` begins with `#![allow(dead_code)]`, as `render_parity.rs`
    includes it by `#[path]` outside `tests/common`, whose own
    `#![allow(dead_code)]` does not reach it there.
  - `env_full` passes a `LocalRenderer` and the build `"test-build-1"` to
    `ApiState::new`.
  - The isolation suite's drafts keep their fake bytes until Task 12: none
    of its cases sends, so no worker request reads them.
- [ ] **Step 4:** `cargo test -p signxline-api -p signxline`, `make lint`,
  `make deny`, `make test`. Expected: PASS; Plan 1.3's tests pass
  unchanged apart from the listed calls.
  - Record, in the commit message and the pull request, the time and file
    size that `cargo test -p signxline --test build_id -- --nocapture`
    prints: the cost of the one hashing at start of a debug build. A
    release binary is several times smaller.
  - If that time is over 3 s on the build machine, add
    `[profile.dev.package.sha2] opt-level = 3` to the root `Cargo.toml`
    and measure again. This is a measured fallback only, and a change to a
    safety-critical file: it goes into this task's
    reviewed diff and the pull request names it with the two times.
- [ ] **Step 5: Review and commit** `feat(app): build ID, render setup and one API state`.

### Task 9b: Tab intake

**Safety-critical:** yes. It adds writes on authenticated routes and the
refusals of fields that would change what is signed. Strong review before
the commit.

**Files:**
- Create: `crates/signxline-api/src/tabs.rs` (JSON to `TabInput`, the
  refusals, the answers)
- Modify:
  - `crates/signxline-api/src/error.rs`, `src/fields.rs`, `src/model.rs`,
    `src/envelopes.rs`, `src/recipients.rs` (with its unit test
    `recipient_input_accepts_unknown_fields`, "Calls that change"),
    `src/write.rs` and `src/lib.rs`
  - `tests/http.rs` (`listed`, `error_codes_listed`)
- Test: `crates/signxline-api/tests/intake.rs` (new)

**Interfaces:**
- `ApiError` gains five variants (spec §11.2):
  - `AnchorTagProcessingFailure { document_id }`;
  - `PageImageNotFound`;
  - `AnchorTabStringNotFound { document_id }`: code
    `ANCHOR_TAB_STRING_NOT_FOUND`, status `400` (spec §6.4, §11.2: the code
    and status from issues #6 and #8 of DocuSign's MIT-licensed
    `docusign/sample-app-emr-java`); its message is signxline's own words,
    naming the document only;
  - `TabDoesNotExist { path }`: the item's path in the request, such as
    `textTabs[2]`, never the `tabId` or `groupName` it sent, which is
    request text (spec §11.2);
  - `InvalidParameterAt { path }`: `INVALID_REQUEST_PARAMETER` with the
    field's path in the message. The existing `InvalidRequestParameter`
    stays.
- `ALL_CODES` gains four codes:
  - `ANCHOR_TAG_PROCESSING_FAILURE` and `PAGE_IMAGE_NOT_FOUND`, which the
    public pages list;
  - `ANCHOR_TAB_STRING_NOT_FOUND`, which a public DocuSign repository
    shows (spec §11.2), and `TAB_DOES_NOT_EXIST`, signxline's own.
  - The later tasks use these variants. A public enum's unused variant is
    not dead code under clippy.
- `RecipientInput` gains `tabs: Option<Value>`, parsed by `tabs.rs`.
- Intake: `POST /envelopes` and `POST`/`PUT …/recipients` read each
  signer's `tabs` (`tabs.rs`):
  - Non-empty lists of `REFUSED_TAB_LISTS`, and values that ask for
    `REFUSED_TAB_FIELDS`: `NOT_IMPLEMENTED_IN_THIS_RELEASE`, naming them.
  - Non-empty `tabs` on a carbon copy: `INVALID_REQUEST_PARAMETER`.
  - Tabs on a certified delivery are ignored.
  - Non-empty `documents[].tabs`: `NOT_IMPLEMENTED_IN_THIS_RELEASE`,
    naming `tabs`.
  - `documents[].transformPdfFields` and `assignTabsToRecipientId` are
    stored per document. The envelope flag stays as 1.3 sets it.
  - `documents[].applyAnchorTabs` (review round 8, S2; spec §4, D-0145):
    absent, `true` or `"true"` in any case is accepted and ignored; any
    other value is `NOT_IMPLEMENTED_IN_THIS_RELEASE` naming
    `applyAnchorTabs`, for the whole call, on `POST /envelopes`
    (`check_fields`) and on `PUT …/documents` (`check_documents_fields`),
    after every refusal those checks make today, so the order of the
    existing refusals does not change. The spec file only reserves the
    field ("Reserved for Docusign."), and no permitted source says what
    `false` asks.
  - `senderRequired` true on any tab is refused through
    `REFUSED_TAB_FIELDS` (Task 2); `false` is accepted and ignored.
- Radio groups (spec §5.7):
  - A group item without radios refuses the whole call with
    `INVALID_REQUEST_PARAMETER`.
  - A second group with the same `groupName` and `documentId` on one
    recipient (`groupName` compared byte for byte), in the request or
    beside the stored ones, is `INVALID_REQUEST_PARAMETER` on its item.
    The exception is a `PUT …/recipients` group item left out as already
    held (reading 6).
  - On `POST /envelopes`, which has no per-item answer, an item error is
    the whole create's: `400` with the item's path in the message, and
    nothing stored.
  - A group's `tooltip` is accepted and not stored. When `tabs.rs`, parsing
    the JSON into `TabInput`, finds one on any group of the call, the
    handler logs it through the existing
    `state.ignored.note_all(account, &["radioGroupTabs.tooltip"])`, the
    mechanism of 1.3's ignored fields (`IgnoredFieldLog`: by name only,
    once per account and process, D-0005), after the call's own checks
    pass. The name is a fixed `&'static str`, never request text. A group
    `value` follows spec §5.2 (Task 2). The same holds in Task 11's `POST`
    and `PUT …/tabs`.
- A create writes the fixed tabs, the anchor sources (`pending`) and the
  document prep rows.
- `PUT …/recipients` items add their tabs, leaving out those the recipient
  already holds (reading 6):
  - a tab whose `tabId` names one of the recipient's tabs or unplaced
    sources;
  - a group item whose pair the recipient holds, with every radio carrying
    a `tabId` of that group.

  What is left out is neither added nor changed. An item whose tabs are all
  left out writes no tab.
- On an envelope that is no longer a draft, until Task 9d, an item with
  tabs left to add fails with `ENVELOPE_INVALID_STATUS` (fail closed, no
  tab stored unplaced). Task 9d replaces this with `place_after_send`.
- **Sends, until Task 9c** (review round 8, S5). This task stores fixed
  tabs, `pending` anchor sources and the transform flag, but the send
  still runs 1.3's `HeaderCheck`, which places no anchor, checks no fixed
  tab against its page and transforms nothing. So, fail closed, a create
  with `status=sent` and the send of a draft (`PUT /envelopes/{envelopeId}`
  with `status=sent`) are refused with `NOT_IMPLEMENTED_IN_THIS_RELEASE`
  when the envelope would hold any tab or anchor source (naming `tabs`),
  or has the envelope-level or a document's `transformPdfFields` (naming
  `transformPdfFields`); nothing is stored by the create, and the draft
  stays as it was. A send without them runs as in 1.3. Task 9c lifts this
  refusal.
- The body limits of these routes do not change (reading 10). No worker
  request runs in this task.
- [ ] **Step 1: Write the failing tests** (`tests/intake.rs`, `env()`):
  - `refused_tab_lists_and_fields_name_themselves`:
    - each of `REFUSED_TAB_LISTS` non-empty, each of `REFUSED_TAB_FIELDS`
      with a value that asks, and `stampType "stamp"`:
      `NOT_IMPLEMENTED_IN_THIS_RELEASE`, naming it;
    - empty lists, `false` and `stampType "signature"`: created.
  - `document_tabs_refused`, `carbon_copy_tabs_refused`,
    `certified_delivery_tabs_ignored`.
  - `tabs_on_draft_stored_pending`: a draft with one fixed and one anchor
    tab gives a `tab` row and a `pending` source; no worker request runs.
  - `radio_group_rules_on_create`:
    - Two groups `g` on document 1 for one recipient: `400`
      `INVALID_REQUEST_PARAMETER`, the message holding the second item's
      path `radioGroupTabs[1]`, and nothing stored.
    - `g` on documents 1 and 2: both stored.
    - A group with `radios: []`: the whole create refused, nothing stored.
    - A group without `documentId`: `400` naming its path, nothing stored.
    - On a draft holding (`g`, `"1"`) for recipient 1:
      - a `POST …/recipients` adding signer 2 with two groups (`g`,
        `"1"`): the second item `INVALID_REQUEST_PARAMETER`;
      - a `PUT …/recipients` that adds to recipient 1 another (`g`, `"1"`)
        whose radios carry no `tabId`s (so not an echo, reading 6): that
        item `INVALID_REQUEST_PARAMETER`, nothing of it stored.
  - `put_recipients_leaves_held_tabs` (draft part). A draft's recipient 1
    holds a fixed `textTabs` tab and a radio group (`g`, `"1"`) with two
    radios, whose IDs are read with `Tx::tabs`.
    - A `PUT …/recipients` of recipient 1 with a new name and those tabs
      (each with its `tabId`, the group with both radios' `tabId`s): the
      name changes, and the recipient's tab rows are unchanged in number
      and content.
    - The same `PUT` with one more `textTabs` tab without a `tabId`:
      exactly that one is added.
    - Task 9d adds the after-send part, and Task 11 repeats the echo end
      to end through `GET …/recipients?include_tabs=true`.
  - `apply_anchor_tabs_false_refused`: a create whose document carries
    `applyAnchorTabs` `false`, `"false"`, `"FALSE"` or `"x"` →
    `NOT_IMPLEMENTED_IN_THIS_RELEASE` naming `applyAnchorTabs`, nothing
    stored; `true`, `"True"` or absent → created. A `PUT …/documents` of a
    draft with an item carrying `false` → the same refusal, the documents
    unchanged; with `true` → applied.
  - `radio_group_tooltip_logged_once`: two creates by one account, each
    with a group carrying `tooltip "T"` → both created, exactly one
    "ignored request field" log line naming `radioGroupTabs.tooltip`, and
    no line holding `T`; a group `value` naming an unselected radio →
    `400` `INVALID_REQUEST_PARAMETER` with the path
    `radioGroupTabs[0].value`, nothing stored.
  - `sender_required_true_refused`: a `textTabs` tab with `senderRequired`
    `"true"` or `true` → `NOT_IMPLEMENTED_IN_THIS_RELEASE` naming
    `senderRequired`, nothing stored; `"false"` or `false` → created.
  - `send_with_tabs_refused_until_9c` (a test of this plan, which Task 9c
    replaces): a create with `status=sent` holding one fixed `textTabs`
    tab, one holding one anchor `signHereTabs` tab, and one whose document
    has `transformPdfFields` `true` → `NOT_IMPLEMENTED_IN_THIS_RELEASE`
    naming `tabs`, `tabs` and `transformPdfFields`, and no envelope stored;
    a draft holding a fixed tab, then its `PUT` with `status=sent` → the
    same refusal, the draft's status, version and audit events unchanged;
    a create with `status=sent` and neither → sent, as in 1.3.
  - `error_messages_name_ids_only` (intake part): every refusal above, with
    values, labels and anchors set to `MARKER-…`, leaves no marker in any
    response body.
  - Then the existing changes of "Existing assertions affected" for this
    task:
    - `listed` (five variants added);
    - `error_codes_listed` (25 → 29, five cases added);
    - `recipient_input_accepts_unknown_fields` (one more unknown field;
      no assertion changes).
- [ ] **Step 2:** `cargo test -p signxline-api --test intake`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** `cargo test -p signxline-api`, `make test-pg`, `make lint`,
  `make deny`, `make test`. Expected: PASS.
- [ ] **Step 5: Review and commit** `feat(api): tab intake and its refusals`.

### Task 9c: The preparer and the send

**Safety-critical:** yes. It covers signatures (the refusal of signed
documents and the stamp check) and the send's single write. Strong review
before the commit.

**Files:**
- Create: `crates/signxline-api/tests/prepare.rs`
- Modify:
  - `crates/signxline-api/src/prepare.rs` (`Preparer`, `WorkerPreparer`,
    the two `HeaderCheck` unit tests), `src/state.rs` (the default
    preparer), `src/envelopes.rs` (create `sent`, the send,
    `embedded_response`'s `pages`), `src/documents.rs` (the `pages` of a
    document), `src/write.rs`, `src/jobs.rs` (`PREPARE_KIND` and the
    enqueue), `src/model.rs`
  - `crates/signxline-api/tests/common/mod.rs` (`env_full` keeps
    `HeaderCheck` for `env()`)
  - `tests/envelopes.rs` (the five doubles)

**Interfaces:**
- `Preparer` (spec §11.1):
  `async fn prepare(&self, work: &PrepareWork) -> Result<Preparation, (ApiError, u32)>`.
  - `PrepareWork { mode: PrepareMode (Send | Job | AfterSend), documents: Vec<DocumentWork>, sources: Vec<AnchorSourceWork>, fixed: Vec<FixedTabWork>, sender_labels: BTreeMap<String, SenderLabel>, recipients: Vec<RecipientRef>, stored_tab_count: usize, blocked: Option<(ApiError, u32)> }`.
  - `DocumentWork { input: PreparedInput, transform: bool, assign_to: Option<u32>, prepared: bool, pages: Option<Vec<PageBox>> }`.
  - `sender_labels` (Task 5's `SenderLabel`, review round 8, S1) is built
    from the sender's tabs as stored: the fixed tabs and the anchor
    sources, not the transformed tabs, and not radios, which have no
    `tabLabel`. Each label maps to `One` with the tab's type, whether it
    has a value (for a `list`, a selected item) and a `list`'s item
    values, or to `Several` when two or more of them carry it; an anchor
    source counts once, however many places it matches. A checked value
    in `Transformed::values_for_sender` becomes `sender_values` for the
    fixed tab, or for the source and every tab placed from it, and for a
    `list` selects the item with that `value`.
  - `PrepareWork::of(&[PreparedInput])` (documents only, nothing marked)
    and `inputs()`, for doubles.
  - `Preparation { documents: Vec<Prepared>, working_copies: Vec<(u32, Option<Bytes>)>, placed: Vec<PlacedTab>, absent_sources: Vec<TabId>, transformed: Vec<(u32, Vec<Tab>)>, sender_values: Vec<(TabId, String)> }`.
    A `working_copies` entry names every document that was transformed
    again, with `None` when its fields gave no working copy (`Unchanged`).
  - `PageSize` gains `rotation: u16`. `Prepared` does not change.
  - `ApiState::new` now sets `preparer` to
    `WorkerPreparer::new(renderer.clone(), build.clone())`.
  - `env_full` sets `state.preparer` to the given preparer or, when none
    is given, to `HeaderCheck`, so `env()` and Plan 1.3's tests run as
    before. `env_pdf()` keeps the `WorkerPreparer`.
- **Which bytes a request reads** (review round 7, M1).
  - `DocumentWork.input` is the document's **original** whenever its work
    includes the transform. That means: a document with
    `transformPdfFields` whose mark is cleared, or set by another build on
    a draft.
  - `FormFields` and `RemoveFormFields` then read the original. A stored
    working copy has no fields left, so reading it would silently make no
    transformed tab.
  - The stored working copy (else the original) is the input only for a
    request with no transform. That is a document still marked, with
    pending anchors, or §9.4's after-send work.
  - Within one request, `RemoveFormFields`'s output is what the later
    calls read (Task 7).
- **The write of a preparation** (Task 6's lock order), per document in
  the send's or the job's one transaction:
  1. For a document transformed again: `take_derived_blobs(…, All)`. It
     locks the row, then deletes the cached images of every rendered blob
     of the document and the old working copy's `blob` row, and returns
     their metas.
  2. For a document that is not transformed again but gets a first working
     copy: `take_derived_blobs(…, Images)`.
  3. Then the `UPDATE` of the document row: the new `working_blob_id`, or
     null when the transform gave `Unchanged`, and the mark.
  4. Then `keep_or_replace_pages`, and for a transformed document
     `delete_placed_tabs(…, Placed::Transform(document_id))` before its new
     transformed tabs are inserted.

  The returned metas, and the new working copy's object when the write does
  not commit, are deleted after the transaction, best effort. So no old
  working copy or image `blob` row outlives the write, no foreign key
  refuses it, and `purge_draft` (through `working_blob_id`) finds every
  working copy that is left.
- `pub const PREPARE_KIND: &str = "prepare_envelope"` (new, `jobs.rs`):
  - payload `{accountId, envelopeId, senderUserId, version}`, dedupe key
    `prepare:<envelopeId>:<version>`;
  - `pub fn schedule_prepare(tx, …)`, like `schedule_purge`.

  This task enqueues it on a draft's create and its tab writes (the enqueue
  rule of reading 3); Task 10 writes the job's body and its handler.
- **Marked only with pages:**
  - The write marks a document prepared (`prepared_build`, `page_count`,
    its `document_page` rows) only when its `Prepared` has at least one
    page. The library never opens a document without pages.
  - A `prepare` audit event (`document_ids`, IDs only) is appended only
    when at least one document was marked or a tab placed.
- `WorkerPreparer` (new) does spec §9.1 steps 1 to 3.
  - For each document that needs one, it runs one worker request on the
    `Send` slot (create, send) with these calls, in order:
    1. `Open`;
    2. `HasSignatures`;
    3. for `transform`, `FormFields` (10,001 fields, 8 MiB) and
       `RemoveFormFields` (`Unchanged` when there are no fields: then no
       working copy is written);
    4. for pending anchors, `FindAnchors` (1001 a query, 10,001 in all) on
       the bytes the rule above gives. An anchored radio's source is
       searched only in its group's document (spec §6.2).
    5. `StampCheck` with a fixed text of the stamp's length
       (`"00000000-0000-0000-0000-000000000000"`).
  - Then core computes the anchor tabs, the transformed tabs and the
    fixed-tab check. The first error stops it.
- Error mapping (spec §11.2), by the call in flight
  (`RenderOutput::error`'s index, or `RenderError::at`):
  - A `PdfFailure` of `Open`, `HasSignatures`, `FormFields`,
    `RemoveFormFields` or `StampCheck`, and `Cpu`, `Wall`, `Aborted`,
    `TooLarge` or `Crashed` while one of them runs: `PDF_VALIDATION_FAILED`.
  - The same failures while `FindAnchors` runs:
    `ANCHOR_TAG_PROCESSING_FAILURE`.
  - A signed document with `transform`: `UNABLE_TO_LOAD_DOCUMENT`, and this
    wins. Once `HasSignatures` has answered `Signed(true)` on a document
    with `transform`, any later error of the same request (a `PdfFailure`,
    a limit, a crash) is answered as `UNABLE_TO_LOAD_DOCUMENT` too (spec
    §7.1).
  - `TooManyMatches`, `TooManyFields`, the 1000 and 10,000 limits and an
    off-page tab: `INVALID_REQUEST_PARAMETER` on the document.
  - The transform's errors (Task 5):
    - `TransformError::Refused { tab_type }`:
      `NOT_IMPLEMENTED_IN_THIS_RELEASE`, naming the tab type (spec §7.2);
    - `NotASigner` and `Invalid { path }`: `INVALID_REQUEST_PARAMETER` on
      the document, the message naming the document and never the field.
  - `Protocol`, `Unavailable`: `500`.
  - The send budget: `UNABLE_TO_LOAD_DOCUMENT` (1.3, unchanged).
- Send, and create with `status=sent`:
  1. Build `PrepareWork`: the documents not marked by this build, the
     pending sources and the fixed tabs to check.
  2. Run the preparer within `api.send_budget_secs`.
  3. Put the working copies as blobs.
  4. Before any row is written, check that the `Preparation` answers the
     whole `PrepareWork` (review round 10, S1; spec §9.1). That is:
     - every document of the work has a `Prepared`;
     - every anchor source of the work is in `placed` (by its `tabId`) or
       in `absent_sources`;
     - every fixed tab of the work lies on a document with pages: in its
       `Prepared`, or stored already for a document this build marked
       prepared (`DocumentWork.pages`).

     If not, the call is `ApiError::internal("prepare", …)`: `500`,
     nothing written, the objects just put deleted. This holds whatever
     the preparer is, `HeaderCheck` included.
  5. Write the results with the send in one transaction: for the send of
     a draft one compare-and-set, `Retry::Never` as today; for a create
     with `status=sent`, the create's own write, which has no
     compare-and-set (`write_rows`, version 1).
  6. The interim refusal of Task 9b (sends of envelopes with tabs, anchor
     sources or the transform flag) is removed here.
- `GET …/documents`, and `include=documents` through `embedded_response`
  (so lists match `GET`, Task 9):
  - Each document with a stored page list carries `pages`: `pageId`,
    `sequence`, `width`, `height` rounded to whole points, `dpi` `"72"`,
    and no `imageBytes`. They are read in the same read transaction.
  - A preparation of a document that already has stored pages keeps those
    rows and their `pageId`s (spec §8.2).
- [ ] **Step 1: Write the failing tests.** They are in `tests/prepare.rs`
  and use `env_pdf()` (new in `tests/common`). It builds the state with
  `LocalRenderer`, the build `"test-build-1"`, and these PDFs from the test
  writer:
  - `letter_hello`;
  - `two_pages`: page 1 Letter with `Sign /sn1/ here`, page 2 Letter with
    `Rotate 90` and `/sn1/`;
  - `form_pdf`: one field of each kind;
  - `signed_form`.

  The tests:
  - `send_prepares_pages`: create `sent` with `two_pages`. Expected:
    `document_page` rows (1, 612, 792, 0) and (2, 792, 612, 90),
    `prepared_build` `test-build-1`, `page_count` 2; audit actions
    `create`, `prepare`, `send`; the envelope at version 1, written by the
    create's one write (a create has no compare-and-set; review round 8,
    N7).
  - `documents_answer_pages`:
    - `GET …/documents` answers document 1 with two `pages`: `sequence`
      `"1"`/`"2"`, `width` `"612"`/`"792"`, `height` `"792"`/`"612"`, `dpi`
      `"72"`, and GUID `pageId`s that stay the same on a second read.
    - `GET /envelopes/{id}?include=documents`, and the envelope's item in
      `GET /envelopes?envelope_ids=<id>&include=documents`, answer the same
      `pages`.
  - `anchor_tabs_placed_inline`: a `signHereTabs` anchor `/sn1/` with
    `anchorXOffset "10"`, `anchorYOffset "20"` gives two tabs, one per
    page.
    - The first has the sent source's `tabId`.
    - Each position is `round(first.x + 10)`, `round(first.y + 20)` of the
      boxes that `signxline_pdf::Document::find_anchors` gives for the
      same bytes in the test.
    - Size 140 × 40.
  - `anchor_not_found_fails_send`:
    - anchor `/zz/`: `ANCHOR_TAB_STRING_NOT_FOUND` (`400`), the message
      naming document 1 and not `/zz/`; no envelope stored, no blob object
      left;
    - with `anchorIgnoreIfNotPresent`: sent, that tab dropped.
  - `anchors_search_every_document`: documents 1 and 2 both hold `/sn1/`,
    and the tab is sent with `documentId "2"`. Expected: tabs on both
    documents.
  - `hidden_anchor_text_found` (spec §14): a page whose `/hs1/` is drawn in
    white (`1 1 1 rg`) on the white page. The tab is placed there, at the
    position of the boxes `find_anchors` gives for those bytes.
  - `anchor_match_limits`:
    - a page with 1001 `x` and anchor `x`: one tab places 1000 at most, so
      `INVALID_REQUEST_PARAMETER`, naming the document;
    - 1002 `x`: the worker's `TooManyMatches`, giving the same code.
  - `fixed_tab_off_page_fails`:
    - `xPosition "612"` on Letter: `INVALID_REQUEST_PARAMETER`, naming
      document 1;
    - `"611"`, `yPosition "791"`: sent.
  - `transform_makes_tabs`: `form_pdf` with `transformPdfFields`.
    - Expected: transformed tabs on recipient 1 (rows with origin
      `transform`), a working copy blob whose `form_fields` is empty, and
      the original blob unchanged.
    - `assignTabsToRecipientId "2"` gives recipient 2; `"9"` gives
      `INVALID_REQUEST_PARAMETER`.
  - `retransform_reads_the_original`: a draft with `form_pdf` and
    `transformPdfFields`, prepared by a direct `WorkerPreparer` run and
    written; then its mark is cleared (`set_document_prep`).
    - The second run's request, in the `LocalRenderer`'s call log (which
      records each request's calls and the SHA-256 of its document), has
      the original's hash and holds `FormFields`, and the transformed tabs
      are non-empty again.
    - After the write, exactly one working-copy `blob` row of the document
      exists, and the first working copy's object is deleted.
  - `retransform_with_cached_image`: as above, with an image of the first
    working copy inserted (`insert_page_image_if_current`) before the
    second run.
    - The second write commits without an error, the old working copy's
      and the image's rows and objects are gone, and the new working copy
      is the document's.
    - `purge_draft` of the draft, moved to the bin and past its retention,
      then leaves no `blob` row of it.
  - `signed_form_refused`:
    - `signed_form` with `transformPdfFields`: `UNABLE_TO_LOAD_DOCUMENT`;
    - without it: sent, and the form stays.
  - `signed_wins_over_later_errors`: a `ScriptedRenderer` answers
    `Signed(true)` to `HasSignatures` and then `CannotRewrite` to
    `RemoveFormFields`; in a second case, `Signed(true)` then `Cpu` at the
    `FormFields` call. Both give `UNABLE_TO_LOAD_DOCUMENT`.
  - `stamp_check_failure_fails_send`: a `ScriptedRenderer` answers
    `UnsupportedText` and then `CannotRewrite` to `StampCheck`. Expected:
    `PDF_VALIDATION_FAILED`, and it records one `StampCheck` per document.
  - `error_mapping`: a `ScriptedRenderer` for each `PdfFailure` and
    `RenderFailure` at each call gives the code of the mapping above.
    Among them:
    - `Cpu` with `at` on the `FindAnchors` call:
      `ANCHOR_TAG_PROCESSING_FAILURE`;
    - `Cpu` with `at` on `Open`: `PDF_VALIDATION_FAILED`;
    - `Protocol`: `500` with an empty body.
  - `form_without_fields_writes_no_working_copy`: `letter_hello` with
    `transformPdfFields` is sent, with no working copy and no transformed
    tab.
  - `draft_enqueues_prepare`:
    - a draft create enqueues one `PREPARE_KIND` job
      (`faults.enqueued(PREPARE_KIND)`), with dedupe `prepare:<id>:1` and
      the sender in its payload;
    - a `status=sent` create enqueues none.
  - `transform_refusal_names_the_type`:
    - a form whose field is named `DocusignZIP5Code`:
      `NOT_IMPLEMENTED_IN_THIS_RELEASE`, the message naming `zip` and not
      `DocusignZIP5Code`;
    - a `DocusignNumber` field whose value is `abc`:
      `INVALID_REQUEST_PARAMETER`, naming document 1 and not the field;
    - `assignTabsToRecipientId` naming a carbon copy:
      `INVALID_REQUEST_PARAMETER`.
  - `transform_label_match_checked` (spec §7.3, D-0147): a form whose text
    field `Total` has the value `abc`, with `transformPdfFields`, and a
    sender `numberTabs` tab labelled `Total` without a value →
    `INVALID_REQUEST_PARAMETER`, the message naming document 1 and neither
    `Total` nor `abc`, no envelope stored; the field's value `12` → sent,
    the number tab's `value` `"12"` and no transformed tab for that field;
    two sender `textTabs` labelled `Total` → `INVALID_REQUEST_PARAMETER`;
    a sender `signHereTabs` labelled `Total` → `INVALID_REQUEST_PARAMETER`;
    an anchor `textTabs` source labelled `Total` matching twice → sent,
    both placed tabs with the value `"12"`.
  - `radio_groups_in_preparation`:
    - a group on document 2 whose radio has the anchor `/sn1/`, found in
      both documents: the radio is placed on document 2 only;
    - a form whose radio buttons are named `DocusignRadioColor`, transformed
      for recipient 1, who also holds a sent group `DocusignRadioColor` on
      document 1: the document fails with `INVALID_REQUEST_PARAMETER`
      (spec §7.2).
  - `error_messages_name_ids_only` (preparation part): the preparation
    errors above, with values, labels, anchors and field names set to
    `MARKER-…`, leave no marker in any response body.
  - `prepare_work_debug_hides_values`, `preparation_debug_hides_values`.
  - Then the existing changes of "Existing assertions affected" for this
    task: the two `HeaderCheck` tests, and the five doubles (signature
    only).
  - `send_with_incomplete_preparation_fails_closed` (in `tests/prepare.rs`,
    through `env()`, whose preparer is `HeaderCheck`, which answers no
    source and no pages):
    - a draft holding an anchor `signHereTabs` tab, sent by `PUT` with
      `status=sent`: `500` with an empty body; the draft's status, version,
      tabs and `pending` source are unchanged, and no `prepare` or `send`
      audit event exists;
    - a create with `status=sent` and a fixed `textTabs` tab: `500`, no
      envelope stored and no blob object left;
    - a create with `status=sent` and neither: sent, as in 1.3.
  - `send_with_tabs_refused_until_9c` (Task 9b) is deleted with the
    refusal it tests. It is a test this plan added, not one on `main`, so
    it is not in "Existing assertions affected". The sends it refused are
    now covered by `send_prepares_pages`, `anchor_tabs_placed_inline`,
    `fixed_tab_off_page_fails` and `transform_makes_tabs` above.
- [ ] **Step 2:** `cargo test -p signxline-api --test prepare`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** `cargo test -p signxline-api -p signxline`, `make test-pg`,
  `make test-s3`, `make lint`, `make deny`, `make test`. Expected: PASS.
- [ ] **Step 5: Review and commit** `feat(api): prepare documents on send`.

### Task 9d: Tabs of recipients added or changed after the send

**Safety-critical:** yes. Inline worker work runs on an authenticated
write. Strong review before the commit.

**Files:**
- Modify: `crates/signxline-api/src/tabs.rs` (`place_after_send`),
  `src/recipients.rs`, `src/write.rs`
- Test: `crates/signxline-api/tests/prepare.rs` (the after-send tests)

**Interfaces:**
- `place_after_send` (new, `tabs.rs`) runs §9.4 for the tabs of a
  recipient added after the send by `POST`/`PUT …/recipients` (reading 6).
  It runs on the `Send` slot, within `api.send_budget_secs`:
  - `Open` for each needed document without stored pages;
  - `FindAnchors` for the new anchors, on the working copy or the original;
  - the fixed-tab check.
- **Where its pages go** (review round 7, N1). The pages from `Open` are
  written with `insert_pages_if_none` **inside the call's compare-and-set
  transaction**, together with the tabs and the audit event, not on their
  own.
  - A call that loses its compare-and-set (`Retry::Never { version }`,
    Task 11) stores neither its tabs nor its pages.
  - The insert's conditions and its answer are as in Task 6.
    `ListExists` reads the stored list, in the same transaction, and checks
    the tabs against it.
  - It writes only those pages and tabs. Task 11's `POST …/tabs` calls it
    too.
- This task replaces Task 9b's temporary after-send refusal:
  - tabs left to add, for a recipient still `created`, are placed inline;
  - for a recipient no longer `created`, the item fails with
    `ENVELOPE_INVALID_STATUS`;
  - an item whose tabs are all left out as held (reading 6) does not fail
    for them.
- [ ] **Step 1: Write the failing tests:**
  - `after_send_recipient_tabs_placed`: on a sent `two_pages` envelope:
    - a `POST …/recipients` adding signer 3 with an anchor tab `/sn1/` and
      a fixed tab: both are placed at once (two anchor tabs, one fixed);
    - `xPosition "700"`: that recipient's item fails with
      `INVALID_REQUEST_PARAMETER`;
    - a `PUT …/recipients` with tabs for a recipient no longer `created`:
      the item fails with `ENVELOPE_INVALID_STATUS` (reading 6).
  - `put_recipients_leaves_held_tabs_after_send`: Task 9b's draft, sent,
    with recipient 1 `sent`:
    - the same echo with a new email: `200`, the email changed (D-0133),
      and no tab added or changed;
    - with one tab without a `tabId`: that item `ENVELOPE_INVALID_STATUS`.
  - `after_send_pages_rolled_back_with_the_call`: a sent envelope with no
    stored pages (as before this plan). A `ScriptedRenderer` makes the
    `POST …/recipients`'s worker request wait until another change of the
    envelope has committed. Expected: the call fails as a whole, and no
    page row and no tab of it is stored.
- [ ] **Step 2:** `cargo test -p signxline-api --test prepare after_send`.
  Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** `cargo test -p signxline-api`, `make test-pg`, `make lint`,
  `make deny`, `make test`. Expected: PASS.
- [ ] **Step 5: Review and commit** `feat(api): tabs of recipients after the send`.

### Task 10: Preparation of drafts: the job, marks and what clears them

**Safety-critical:** yes (a writer without a caller's token: the job's
system writer and its `Viewer`). Strong review before the commit.

**Files:**
- Modify: `crates/signxline-api/src/write.rs` (`Target` holds the writer:
  a `Caller`, or the system with an account and a `Viewer`; `Change`
  gains the tab writes and what it clears), `src/jobs.rs`,
  `src/envelopes.rs`, `src/recipients.rs`, `src/documents.rs`, and the
  other users of `Target`, `src/custom_fields.rs` and `src/folders.rs`
  (their calls change with `Target`, and their draft writes follow the
  enqueue and clearing rules: a custom-field change clears a stored error
  and enqueues a job when work is unprepared; a move into the recycle bin
  enqueues nothing, and a restore from it enqueues a job when work is
  unprepared);
  `apps/signxline/src/worker.rs` (`PrepareHandler`), `src/server.rs`
  (registers it when the role runs the worker)
- Test: `crates/signxline-api/tests/drafts.rs`, `tests/jobs.rs`,
  `apps/signxline/tests/worker.rs`

**Interfaces** (spec §9.1, §9.2):
- `PREPARE_KIND`, its payload and dedupe key are Task 9c's.
  `pub async fn prepare_job(state: &ApiState, payload: &Value) -> Result<(), JobFailure>`:
  reads the envelope as the sender (`Viewer { user: senderUserId, admin: false }`);
  ends at once if it is gone, sent, in the recycle bin, or its version
  differs from the
  payload's; runs the preparer on the `Job` slot; writes the result at that
  version with `Actor::System`, or stores the document's error as
  `preparation_error`; a lost compare-and-set ends it (a newer job exists,
  reading 3). Only an error that is the document's is stored (the codes
  of Task 9c's mapping that name a document). A store error, `Unavailable`,
  `Protocol` and any other error that maps to `500` are
  `JobFailure::Retry`, never stored. Storing an error is a write like any
  other: at the job's version, with a compare-and-set that raises the
  version, and with a `prepare` audit event of `Actor::System` whose
  details are `error_code` and `document_id` only; it enqueues no job.
  `PrepareHandler { state: Arc<ApiState> }` runs it; `server::run`
  adds it to the handlers it passes to `WorkerPool`, so
  `worker::handlers(&ApiConfig)` keeps its signature. `server::run` builds
  one `RenderSetup` and one `Arc<ApiState>` (`api_state`, Task 9a) per
  process: in the role `all`, `router_with` and `PrepareHandler` get that
  same `Arc`, never a second state or pool, so the slots, and the memory
  bound of spec §10.4 (10 GiB with the defaults), are those of one pool.
- The enqueue rule (reading 3): every write of a draft that leaves work
  unprepared and stores no error or block enqueues the job at its new
  version, in its transaction.
- The clearing table of §9.2, applied in `write.rs`, as the union of the
  rows a change matches, for the draft writes that exist after this task
  (create, documents, recipients, `POST` and `PUT …/recipients` with their
  tabs, the envelope's own fields, custom fields, folders): a document
  added, replaced or deleted (or its `transformPdfFields` or
  `assignTabsToRecipientId`) → that document's mark, pages, working copy
  and cached images (`take_derived_blobs`, `All`, called before
  `replace_document` or `delete_document` in the same transaction, Task
  6's lock order), transformed tabs, and every anchor
  placement (`delete_placed_tabs` `Anchors`, which sets every source that
  is not `deleted` back to `pending`); a non-transformed tab added, on an
  envelope with a transform document → the mark of every such document;
  an anchor tab added → its source `pending`; a fixed tab added → checked
  at once against the stored pages (`INVALID_REQUEST_PARAMETER` on the
  item when off its page), or left to preparation; a recipient added or
  deleted, or its `routingOrder` changed → for every transform document,
  in the change's own transaction (spec §7.5): `take_derived_blobs(…,
  All)` (its working copy and cached images, the lock first, Task 6),
  `delete_placed_tabs(…, Placed::Transform(document_id))`, the mark
  cleared; the metas are deleted after the commit, and the next
  preparation makes the tabs and the working copy again from the original
  (Task 9c); anything else → nothing. The sender-tab row clears only the
  mark: the old transformed tabs and working copy stay until the next
  preparation replaces them in its own write (Task 9c's order). The rows that only `PUT` and
  `DELETE …/tabs` reach (a tab deleted, its `tabLabel` or `value` changed,
  a move, a transformed tab changed, a source deleted, a detach) are Task
  11's, with the operations that reach them, so that no code of this task
  lacks a caller (clippy's dead-code lint under `-D warnings`). Every change of a draft, of any kind
  (the subject and custom fields included), clears a stored
  `preparation_error` (spec §9.2, "the next change clears it"), except
  while `preparation_blocked` is set: only a change of documents clears
  the block and its error. Only a caller's change clears or enqueues
  anything: the preparation's own write (placed and transformed tabs, the
  values `tabLabel` matching gives to sender tabs, pages, working copies,
  marks) goes around the clearing table and enqueues no job (spec §9.2).
  A document change deletes its page list with Task 6's `delete_pages`,
  after the `UPDATE` of the document row.
- Marks: on a draft a document counts as prepared only with
  `prepared_build == state.build`; after the send, with any build.
- The block: while `preparation_blocked`, a send fails at once with the
  stored error (`INVALID_REQUEST_PARAMETER` on its document) and the job
  does nothing.
- `GET …/documents`, and `GET /envelopes/{envelopeId}` with
  `include=documents` (through `embedded_response`, so the envelope lists
  answer the same, Task 9): a stored `preparation_error` is answered as
  `errorDetails` (`errorCode`, a message naming the `documentId`) on the
  document it names only; the envelope carries none, as the spec file's
  `envelope` declares no `errorDetails` (spec §4, §9.2).
- Placing a source again (spec §6.6): its first match takes the source's
  `tabId`, which no detached tab holds (a detach gives the source a new
  one, Task 6's `Detach::Yes`, called by Task 11).
- [ ] **Step 1: Write the failing tests** (`env_pdf()`; `run_jobs()` (new
  helper) runs the queued `prepare_envelope` jobs once, in order):
  - `job_prepares_draft`: after `run_jobs()`: pages stored, mark
    `test-build-1`, version 2, last audit event `prepare` with
    `Actor::System`, `document_ids` `"1"`.
  - `job_of_an_old_version_ends`: create, change the subject (version 2,
    a job at 2 by the enqueue rule), `run_jobs()` → the job at 1 does
    nothing, the job at 2 prepares.
  - `job_loses_to_a_change_and_ends`: a `ScriptedRenderer` that adds a
    recipient while the job's worker request runs → the job writes
    nothing and succeeds; the job of the new version prepares.
  - `job_error_is_stored_and_answered`: anchor `/zz/` on a draft →
    `preparation_error` `ANCHOR_TAB_STRING_NOT_FOUND` on document 1, version
    up by one, a `prepare` audit event with `error_code` and `document_id`;
    `GET …/documents` and `GET /envelopes/{id}?include=documents` answer it
    in document 1's `errorDetails`, and the envelope object holds no
    `errorDetails` (the contract check would refuse it); no new job was
    enqueued; the next change (a tab added through `PUT …/recipients`)
    clears it and enqueues one.
  - `subject_change_clears_error`: the same stored error, then
    `PUT /envelopes/{id}` with a new subject → no `errorDetails`, and a job
    at the new version (the anchor is still pending).
  - `store_failure_is_retried_not_stored` (`FaultStore` failing the
    write): `JobFailure::Retry`, no error stored.
  - `protocol_failure_is_retried_not_stored` (`ScriptedRenderer` answering
    `Protocol`, then `Unavailable`): `JobFailure::Retry` each time, no
    error stored, version unchanged.
  - `send_reuses_prepared_documents`: draft prepared by the job; send →
    the `LocalRenderer`'s call log shows no request; sent.
  - `other_build_prepares_again_on_draft`: mark set to `"build-A"`, state
    build `"test-build-1"` → the send runs `Open` again.
  - `any_build_counts_after_send`: a sent envelope marked `"build-A"`, a
    `POST …/tabs` with a fixed tab → no `Open` runs (Task 11 adds the
    operation; here the same path through `POST …/recipients` with a new
    recipient's fixed tab, which Task 9d built).
  - The table, one test a row: `document_change_resets_anchors_and_mark`
    (two matches placed, the second's `tabId` noted; replace document 2 →
    mark and pages of 2 gone, both placed tabs deleted, the source
    `pending`; after `run_jobs()` the first match has the source's
    `tabId`, the second a new one; an anchored radio group on document 2
    keeps its group through the replace, its radios placed again; deleting
    document 2 then → the group, its radios and their sources gone);
    `own_writes_enqueue_nothing` (a form whose field `Agreement` gives its
    value to a sender tab labelled `Agreement`: after one `run_jobs()` the
    sender tab holds the value, the marks are set and no
    `prepare_envelope` job is queued);
    `sender_tab_added_remakes_transformed` (transformed tabs' IDs before
    and after adding a fixed tab to recipient 1 through `PUT
    …/recipients` and `run_jobs()` differ; after the job the transformed
    tabs are not empty, and the account holds exactly one working-copy
    `blob` row for the document, the first one's object deleted);
    `retransform_with_cached_image_by_job` (an image of the working copy
    put in the blob store and its row inserted with
    `insert_page_image_if_current`, as the page operations come only in
    Task 12; then a sender tab added and `run_jobs()` → the job succeeds, the old working
    copy's and the image's rows and objects are gone; the draft purged
    leaves no `blob` row of it); `anchor_tab_added_is_pending` (through `PUT
    …/recipients`); `fixed_tab_checked_at_once` (a fixed tab added through
    `PUT …/recipients` with `xPosition "700"` on a prepared Letter page →
    the item fails, nothing stored; `"100"` → stored);
    `recipient_change_marks_transform_documents` (add recipient 3 → right
    after the change, before `run_jobs()`, the document has no transformed
    tab, no working copy and no `blob` row of the old working copy; after
    `run_jobs()` the tabs and one working copy are there again; delete
    recipient 1 → transformed tabs remade for the first signer); `subject_change_clears_nothing`
    (no mark, page or tab changes; only a stored error is cleared, as the
    test above shows).
  - `blocked_draft_cannot_send` (a draft set up as the migration leaves
    it → the send fails with `INVALID_REQUEST_PARAMETER` naming its first
    document; a tab added through `PUT …/recipients` and a subject change
    do not clear it;
    `PUT …/documents` replacing the document clears it and the send then
    succeeds).
  - `pre_plan_sent_envelope_has_no_pages`: `GET …/documents` answers no
    `pages` (Task 12 tests that a read then stores them).
  - `recycle_bin_and_jobs`: a draft moved into the recycle bin → no job
    enqueued, and a job queued before the move ends at once without a
    write; a restore → a job at the new version.
  - `custom_field_change_follows_the_rules` (a stored error, then a
    custom-field change → error cleared, a job at the new version).
  - In `apps/signxline/tests/worker.rs`, `serve_runs_prepare_jobs`: an
    `App` with `render_exe` set to `env!("CARGO_BIN_EXE_signxline")` (Task
    8) and `build` to `"test-build-1"` (Task 9a) runs `serve` with the
    worker role; a queued draft is prepared by the
    real `RenderPool` (pages stored, mark set).
- [ ] **Step 2:** `cargo test -p signxline-api --test drafts --test jobs`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** `cargo test -p signxline-api -p signxline`, `make test-pg`,
  `make test-s3`, `make lint`, `make deny`, `make test`. Expected: PASS.
- [ ] **Step 5: Review and commit** `feat(api): prepare drafts in the background`.

### Task 11: The tab operations and reading tabs back

**Safety-critical:** yes (five new authenticated handlers). Strong review
before the commit.

**Files:**
- Modify: `crates/signxline-api/src/tabs.rs` (handlers),
  `src/routes.rs` (the five rows leave `not_served_yet`; the `POST`, `PUT`
  and `DELETE` rows of `…/recipients/{recipientId}/tabs` take
  `TABS_BODY_LIMIT`, new, 8 MiB capped by `api.body_limit()`; every other
  route keeps its limit, reading 10),
  `src/recipients.rs` (`include_tabs`), `src/envelopes.rs`
  (`include=recipients,tabs`), `src/write.rs` (the rows of §9.2's table
  that only these operations reach, below), `src/model.rs`
  (`fn includes_tabs(raw: Option<&str>) -> bool`, new; `Includes` stays),
  `apps/signxline/tests/isolation.rs` (five arms to `Kind::Envelope`, with
  the bodies below), `crates/signxline-api/tests/common/mod.rs`
  (`send_bytes_large` and `call_large`, "Calls that change")
- Test: `crates/signxline-api/tests/tabs.rs`

**Interfaces** (spec §5.6, §5.7, §9.4):
- `GET …/recipients/{recipientId}/tabs` → `EnvelopeRecipientTabs`;
  `GET …/documents/{documentId}/tabs` → `EnvelopeDocumentTabs`, with
  `page_numbers` a comma list of page numbers of at least 1 (anything else
  `INVALID_REQUEST_PARAMETER`); `include_anchor_tab_locations` and
  `include_metadata` ignored. An unknown recipient is
  `INVALID_RECIPIENT_ID`, an unknown document `DOCUMENT_DOES_NOT_EXIST`.
- Each tab answers, of `tabId`, `recipientId`, `recipientIdGuid`,
  `documentId`, `pageNumber`, `xPosition`, `yPosition`, `width`, `height`,
  `tabType`, `tabLabel`, `status` `active`, its stored fields and its
  anchor fields (when it came from an anchor), only the properties its
  type's definition declares (spec §5.6): one serializer per type, whose
  fields are those of the definition in `api/esignature.yaml`. Numbers as
  strings; `numericalValue` as `stored_text`, `value` as `display`. An
  unplaced anchor source is answered once, with its anchor fields and no
  `documentId`, `pageNumber` or position. A `radioGroup` answers its
  `groupName`, `recipientId`, `recipientIdGuid`, `documentId`, `tabType`
  and `radios`, and not the `tooltip` or `value` its definition declares
  (spec §5.2, §5.6: the tooltip is ignored, the selection is answered on
  the radios); each `radio` follows the same declared-properties rule
  (its `tabId`, position, `value`, `selected`, `status`, `locked`,
  `required` and anchor fields, among others), and no size (stored, not
  answered). `page_numbers` filters radios by their own page and leaves
  out a group none of whose radios is left.
- Order (spec §5.6, "Order"): within a recipient the lists follow
  `TabType::ALL`, the order of spec §5.1's table; within a list, tabs in
  their stored order, a type's unplaced anchor sources after its placed
  tabs, by `tabId` (`Tx::anchor_sources` order). Task 11a's form data
  follows the same order.
- `POST` → `201`, `PUT` and `DELETE` → `200`, each answering the request's
  tabs with `errorDetails` on each failed item (D-0006): `PUT` changes
  tabs named by `tabId` in their own list (`TAB_DOES_NOT_EXIST` otherwise),
  anchor fields, `tabId` and `recipientId` ignored (reading 9), a `value`
  on a non-settable type ignored; a moved anchor-placed tab is detached
  (origin `fixed`, no source), a moved transformed tab stays `transform`
  (spec §5.7, §6.6); every move is checked against the stored pages at
  once; `DELETE` deletes by `tabId`. A `tabId` naming an
  unplaced anchor source (answered with that ID, spec §5.6): `PUT` changes
  the source's other fields (`update_anchor_source`), `DELETE` deletes it
  (`delete_anchor_source`). A radio group is named by its `groupName`
  together with its `documentId` within the recipient in `PUT` and
  `DELETE` (the spec file's `radioGroup` has no `tabId`); an unknown pair
  is `TAB_DOES_NOT_EXIST`. As the pair names the group, a `PUT` cannot
  change `groupName` or `documentId`. In `PUT` and `DELETE` a group item
  acts on the radios it lists, by `tabId`: a radio the named group does not
  hold is `TAB_DOES_NOT_EXIST` on that radio, the item's other radios are
  changed or deleted; a group goes with its last radio. A `POST`
  adding a group whose pair the recipient already holds is
  `INVALID_REQUEST_PARAMETER` on the item, and a group item without radios
  refuses the whole call. The error of a group item is answered in each of
  its radios' `errorDetails`, as a `radioGroup` declares none (spec §5.7).
  `TAB_DOES_NOT_EXIST` messages name the item's path (`textTabs[2]`), never
  the sent `tabId` or `groupName`.
- The rows of §9.2's table that only these operations reach, added to
  Task 10's clearing in `write.rs`: a non-transformed tab deleted, or its
  `tabLabel` or `value` changed, on an envelope with a transform document
  → the mark of every such document; a transformed tab changed or deleted
  → nothing (a moved one keeps origin `transform` and is remade, its move
  lost, by the next row that remakes transformed tabs, spec §5.7); a tab
  deleted → its source `deleted` when no tab placed from it is left
  (Task 6's `delete_tab`); a move of any tab, whatever its origin, checked
  at once against the stored pages (`INVALID_REQUEST_PARAMETER` on the
  item when off its page), or left to preparation when its document has
  none; a moved anchor-placed tab detached first (`update_tab` with
  `Detach::Yes` and a new GUID, spec §6.6).
- Writes: on a draft each call is one write with `Retry::Fresh`, as it
  rests on nothing outside its transaction. After the send, a `POST`, and
  a `PUT` that needs `Open` (below), run worker work before the
  transaction, so they write with `Retry::Never { version }` at the
  version they read: a concurrent change makes the call fail as a whole,
  at once and without a second run, with `ENVELOPE_INVALID_STATUS`,
  nothing of it stored (`write.rs`, `Retry::Never`; unlike a send, which
  runs up to `SEND_ATTEMPTS` times, it does not retry, as a retry would
  repeat the worker work). Any other `PUT` or `DELETE` after the send uses
  `Retry::Fresh`.
- When: a draft not in the recycle bin; after the send only tabs of a
  recipient still `created`, else `ENVELOPE_INVALID_STATUS` (the whole call
  when the envelope's status is the cause, the item when the recipient's
  is). After the send a `POST` runs §9.4 inline through Task 9d's
  `place_after_send`: `Open` on each needed document without pages
  (stored), `FindAnchors` for the new anchors on the working copy or the
  original, the fixed-tab check; it writes only those pages and tabs.
  After the send a `PUT` that moves a tab, or changes its `documentId`,
  onto a document without stored pages runs `place_after_send`'s `Open`
  on that document first, stores its pages and then checks the move
  (spec §5.7, §9.4).
- Audit: one event per call (spec §5.7), in the write's transaction:
  `add_tabs`, `update_tabs` or `delete_tabs`, its details listing the
  `tab_id` and `tab_type` of each tab the call wrote, nothing else.
- `GET …/recipients?include_tabs=true` embeds each signer's tabs; `GET
  /envelopes/{envelopeId}?include=recipients,tabs` embeds them in the
  recipients; `tabs` alone changes nothing.
- [ ] **Step 1: Write the failing tests** (`env_pdf()`, `letter_hello`
  unless said):
  - `round_trip_<type>`, one test for each of the 18 types (a macro writes
    them): the type's tab with `documentId "1"`, `pageNumber "1"`,
    `xPosition "100"`, `yPosition "200"`, `name "N"` and `tooltip "T"`
    (answered only where the definition declares them, `name` not on
    `list`, neither on a `radio`, spec §5.2; for `radioGroup` both are sent
    on the group, not on its radios, and the answer holds neither, as the
    group's `tooltip` is ignored, spec §5.2, and it declares no `name`; the
    group also sends `value` equal to its selected radio's, which the
    answer leaves out too, while the rest of the comparison stays exact)
    and its type-specific fields is
    created with the envelope; it reads back through
    `GET …/recipients/1/tabs`, `GET …/documents/1/tabs`,
    `GET …/recipients?include_tabs=true` and
    `GET /envelopes/{id}?include=recipients,tabs` the same, with the
    D-0003 size (signHere 140 × 40, initialHere 56 × 40, the 12 single-line
    types and `list` 120 × 17, `note` 200 × 51, `checkbox` 12 × 12), the
    comparison covering exactly the properties the type's definition
    declares, which the contract check enforces on every answer; each radio
    answers no size, and its 12 × 12 is read from the store
    (`Tx::tabs`); then the same tab sent on a second draft through
    `POST …/recipients` (a new signer 2 holding it) and on a third through
    `POST …/recipients/1/tabs` reads back the same through the same four
    paths (Done-when 1: every way in, every way out). `numericalTabs` with
    `numericalValue "-50000"`, `validationType "currency"` answers
    `numericalValue "-50,000.00"` and `value "($50,000.00)"`. `signHere`
    and `initialHere` are also sent once with `scaleValue "1.5"`: each
    answers `scaleValue "1.5"`, with 210 × 60 and 84 × 60.
  - `post_tabs_201_with_item_errors`: one good tab, one with
    `pageNumber "0"` → `201`, the second with `errorDetails`
    `INVALID_REQUEST_PARAMETER`, the first stored.
  - `put_tabs_200`: change `xPosition`, `tabLabel`, `value`; an unknown
    `tabId` and a `signHere` ID sent in `textTabs` → `TAB_DOES_NOT_EXIST`
    on their items; `anchorString` in a `PUT` ignored.
  - `put_moves_placed_tab_to_fixed`: an anchor-placed tab moved → origin
    `fixed`, no source; after a document change it stays, with its
    `tabId`.
  - `detached_tab_and_source_have_distinct_ids`: an anchor placed twice on
    a prepared draft, the first match holding the source's `tabId` S;
    moving it → origin `fixed`, still S; replace document 2 → that tab
    stays with S, the other placed tab is deleted. Before `run_jobs()`,
    `GET …/recipients/1/tabs` answers the fixed tab S and the pending
    source once, under another ID S2; a `PUT` of S with a new `tabLabel`
    changes only the fixed tab (the source's label unchanged), and a
    `DELETE` of S deletes only it (the source still pending under S2).
    After `run_jobs()` the first new match has S2, the second a new
    `tabId`. Moving the second match instead changes no ID of the source.
  - `any_move_checked_at_once`: on a prepared Letter draft, a `PUT …/tabs`
    moving a fixed tab, an anchor-placed tab and a transformed tab each to
    `xPosition "700"` → each item `INVALID_REQUEST_PARAMETER`, nothing
    stored; to `"100"` → each stored.
  - `deleted_source_not_placed_again`: an anchor source placed twice; the
    caller deletes both placed tabs (source `deleted`); replace the
    document and `run_jobs()` → no tab from that source; with one tab
    detached first and the other deleted → only the detached tab remains.
  - `moved_transformed_tab_is_remade`: a transformed tab moved, then a
    fixed tab added by `POST …/tabs` → the transformed tabs are remade at
    the field's position with new `tabId`s.
  - `transformed_tab_edit_clears_nothing`: a transformed tab's `value`
    changed, and another deleted → version up, marks kept, no job.
  - `sender_tab_edit_remakes_transformed`: a transformed tab's `value`
    edited, then a sender tab's `value` changed by `PUT` → the
    transformed tabs are remade with new `tabId`s and the edit is lost;
    the same after a sender tab is deleted.
  - `radio_group_by_name_and_document`: groups `g` on documents 1 and 2 of
    one recipient; `PUT` of (`g`, `"2"`) selecting a radio → only the group
    on document 2 changed; `PUT` and `DELETE` of (`g`, `"3"`) and of an
    unknown name → `TAB_DOES_NOT_EXIST` answered on each of that item's
    radios' `errorDetails`, the message holding `radioGroupTabs[0]` and
    not the sent name; `DELETE` of (`g`, `"2"`) listing one of its two
    radios → that radio gone, the group kept with the other; `DELETE` of
    (`g`, `"1"`) listing both its radios → that group gone, the other
    kept; `POST` of another (`g`, `"1"`) after → that item
    `INVALID_REQUEST_PARAMETER`; a `DELETE` of (`g`, `"2"`) listing its
    radio and a radio of another group → `TAB_DOES_NOT_EXIST` on the
    foreign radio alone, its own radio deleted, the foreign one kept; a
    `PUT` of (`g`, `"2"`) whose radio is listed under (`h`, `"2"`), as a
    rename would send it → `TAB_DOES_NOT_EXIST`, nothing renamed; a `POST`
    with a group of `radios: []` → the whole call
    `INVALID_REQUEST_PARAMETER`, nothing stored.
  - `unplaced_anchor_put_and_delete`: a draft before its job; `PUT` of the
    unplaced anchor tab's `tabId` with a new `tabLabel` → the source
    changed and answered so; `DELETE` of it → the source `deleted`, no
    longer answered, and `run_jobs()` places nothing from it.
  - `tab_does_not_exist_hides_request_text`: `PUT` of `textTabs` with
    `tabId` `MARKER-12` → `TAB_DOES_NOT_EXIST`, the body holding
    `textTabs[0]` and no `MARKER-12`.
  - `delete_tabs`: by ID; a radio alone (its group item listing it); an unknown ID →
    `TAB_DOES_NOT_EXIST` on the item.
  - `after_send_only_created_recipients`: recipient 1 `sent`, recipient 2
    `created`: `POST` to 1 → item `ENVELOPE_INVALID_STATUS`; to 2 → `201`;
    on a voided envelope → the whole call `ENVELOPE_INVALID_STATUS`.
  - `after_send_anchor_inline`: `POST` an anchor tab `/sn1/` to a created
    recipient of a sent `two_pages` envelope → placed on both pages at
    once; `after_send_anchor_not_found_fails_item` → that item
    `ANCHOR_TAB_STRING_NOT_FOUND`, the other items committed.
  - `after_send_fixed_tab_on_doc_without_pages`: a sent envelope with no
    pages stored (as before this plan) → `POST` a fixed tab with
    `xPosition "700"` → item `INVALID_REQUEST_PARAMETER`, the pages now
    stored; `"100"` → `201`; no transform or stamp call ran.
  - `after_send_put_on_doc_without_pages`: a sent envelope with documents
    1 and 2 and no pages stored (as before this plan); a fixed tab of a
    `created` recipient added on document 1 by `POST` (document 1's pages
    now stored) → a `PUT` moving it to `documentId "2"`, `xPosition "700"`
    → item `INVALID_REQUEST_PARAMETER`, the tab unchanged, document 2's
    pages now stored; `"100"` → `200`, stored; no transform or stamp call
    ran.
  - `after_send_concurrent_post_fails`: on a sent envelope with no pages
    stored (as before this plan), so that the call's `Open` would store
    pages and "no pages stored" checks something, a `ScriptedRenderer`
    that holds a `POST …/tabs`'s `FindAnchors` until a
    second `POST` (a fixed tab) has committed → the first call fails as a
    whole with `ENVELOPE_INVALID_STATUS`, none of its tabs or pages stored;
    the second's tab stored.
  - `document_tabs_page_numbers`: tabs on pages 1 and 2 of `two_pages`,
    and a radio group with one radio on each page; `page_numbers=2` → only
    page 2's tabs and the group with its page-2 radio alone; `"1,2"` →
    both; a group whose radios are all on page 1, with `page_numbers=2` →
    left out; `"0"`, `"a"`, `"1,"` → `INVALID_REQUEST_PARAMETER`.
  - `unplaced_anchor_answered_once`: a draft before its job → the anchor
    tab once, no position; an anchored radio group on document 1 before
    its job → the group with its `documentId` and its pending radio
    inside it, with its anchor fields and no position; after a document
    change and before `run_jobs()` the same.
  - `radio_group_name_is_exact`: a group `G`; `PUT` and `DELETE` naming
    `g` → `TAB_DOES_NOT_EXIST`; `POST` of a group `g` on the same document
    → stored as a second group.
  - `tab_limits_on_calls`: 1000 tab items in a `POST` → `201`; 1001 →
    `INVALID_REQUEST_PARAMETER`; an envelope at 10,000 tabs plus one more →
    that item fails; a `POST …/tabs` body of exactly `TABS_BODY_LIMIT` is
    read (answered `201` or with item errors, not `413`; the answer, which
    echoes the request's tabs and can pass 1 MiB, is read through
    `call_large`), and one byte more → `413` `REQUEST_TOO_LARGE`; a `POST …/recipients` body over its
    unchanged 1.3 limit is still `413`.
  - `tab_audit_one_event_per_call`: a `POST` of three tabs → one event,
    whose details list the three `tab_id`s and types and nothing else.
  - `concurrent_tab_writes_one_wins_each_turn`: on a draft, two `POST`s at once →
    both commit, one audit event each, version up by two.
  - `include_tabs_alone_changes_nothing`: `include=tabs` → no recipients.
  - `include_tabs_echo_stores_nothing_twice` (spec §4, reading 6): a
    draft whose signer 1 holds a fixed tab, an anchor source not yet
    placed and a radio group; `GET …/recipients?include_tabs=true`, the
    signer sent back unchanged but for its `name` by `PUT …/recipients` →
    `200`, `GET …/recipients/1/tabs` answers the same tabs as before (same
    count, same IDs). After the send, with recipient 1 `sent`, the same
    echo with a new `email` → `200`, the email changed, the tabs as
    before.
  - In `apps/signxline/tests/isolation.rs`, the five arms (spec §14,
    isolation): `draft_definition` gives signer 1 a fixed `textTabs` tab
    (`documentId "1"`, `pageNumber "1"`, `xPosition "100"`, `yPosition
    "100"`, `tabLabel "iso"`) and a radio group (`groupName "iso"`,
    `documentId "1"`, two radios by position, at (100, 200) and (100,
    230)). A new `Payload::Tabs(fn(&str, &Value) -> Value)` builds a body
    from the envelope's ID and its signer 1's `EnvelopeRecipientTabs`,
    which `call` reads first straight from the store (`Tx::tabs` as the
    envelope's account with an admin `Viewer`, through the `App` the suite
    holds), so the read uses none of the call's tokens and every refusal
    still names a tab that exists. Bodies: `GET …/recipients/1/tabs` and
    `GET …/documents/1/tabs` empty; `POST` one fixed `textTabs` tab on page
    1 at (200, 200); `PUT` (`Payload::Tabs`) the text tab by its `tabId`
    with `tabLabel "changed"`, and the group (`"iso"`, `"1"`) selecting its
    second radio by `tabId`; `DELETE` (`Payload::Tabs`) the text tab by its
    `tabId` and the group listing its first radio. The `POST`, `PUT` and
    `DELETE` cases are marked `whole()` (new), and their success check
    adds, beside `assert_success`, that the answer holds no `errorDetails`
    at any depth, so an item error cannot pass as a success; the refusals
    are checked as for every other case, and the snapshot shows that none
    of them changed the tabs (the snapshot gains signer 1's tabs of each
    envelope, read by its own sender).
- [ ] **Step 2:** `cargo test -p signxline-api --test tabs`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** `cargo test -p signxline-api`, `cargo test -p signxline --test isolation`,
  `make test-pg`, `make lint`, `make deny`, `make test`. Expected: PASS.
- [ ] **Step 5: Review and commit** `feat(api): recipient and document tab operations`.

### Task 11a: Envelope form data

Added after the maintainer's answer of 2026-12-24 (spec §18, question 1).
It needs Task 11's tab reads and comes right after Task 11.

**Safety-critical:** yes (a new row in the route table and a new
authenticated handler, as in Tasks 1 and 11; it reuses the existing
bearer check, `AccountGuard` and D-0130 visibility and adds no
authentication code). Strong review before the commit.

**Files:**
- Modify: `api/operations.yaml` (one row), `api/esignature.yaml`
  (generated), `crates/signxline-api/src/routes.rs` (the variant and the
  row), `crates/signxline-api/src/tabs.rs` (the handler and the item
  builder), `crates/signxline-api/tests/http.rs` (`routes_match_contract`,
  "Existing assertions affected"), `apps/signxline/tests/isolation.rs` (one
  arm)
- Test: `crates/signxline-api/tests/tabs.rs`

**Interfaces** (spec §5.8):
- `api/operations.yaml` gains, after `Pages_GetPageImage`,
  `FormData_GetFormData` (`get`,
  `/v2.1/accounts/{accountId}/envelopes/{envelopeId}/form_data`), with
  `docs` set to
  `https://developers.docusign.com/docs/esign-rest-api/reference/envelopes/envelopeformdata/get/`
  and no `sdk` entry. The file's leading comment adds the date that page
  was read (2026-12-24).
- `Operation` gains `FormDataGetFormData`, with `operation_id()`
  `"FormData_GetFormData"`; `ROUTES` gains its row under
  `ACCOUNT_PREFIX`, with the body limit of the other reads, and its handler
  is `tabs::get_form_data` (no `not_served_yet` stage). The `match` in
  `handler_for` stays exhaustive.
- `GET …/envelopes/{envelopeId}/form_data` → `200` `envelopeFormData`:
  `envelopeId`; `emailSubject`, `status` and `sentDateTime` as
  `GET /envelopes/{envelopeId}` answers them (`sentDateTime` left out on a
  draft); `recipientFormData`, one item per recipient in the order
  `GET …/recipients` answers them, with `recipientId`, `name`, `email`,
  `SentTime`, `DeliveredTime`, `SignedTime` and `DeclinedTime` from the
  recipient row's `sent_at`, `delivered_at`, `completed_at` and
  `declined_at` (each through `model::opt_date_time`, left out when
  `None`),
  and `formData`; the envelope's `formData`, every recipient's items in
  turn. No `prefillFormData`. Every string as a string.
- `fn form_data_items(…) -> Vec<FormDataItem>` in `tabs.rs`, new, the one
  place that builds items (1.5 changes it): its input is a recipient's tabs
  as Task 11 builds them for `GET …/recipients/{recipientId}/tabs`, read
  in the same transaction, and it keeps their order, the order of spec
  §5.6 ("Order"): lists in the order of `TabType::ALL`, within a list the
  stored order, a type's unplaced anchor sources after its placed tabs,
  by `tabId`.
  An
  item per tab, unplaced anchor source and radio group: `name` the
  `tabLabel` as stored (a group's `groupName`); `value` and
  `originalValue` the stored value (the text-like types' `value`; a
  `numerical` tab's `value` as `display`; a `checkbox` `"true"` or
  `"false"` from `selected`; a radio group the `value` of its selected
  radio; a `list` the `value` of its selected item; `""` when nothing is
  stored or selected, and for the nine types whose value cannot be set);
  `listSelectedValue` on a `list` only, equal to its `value`;
  `numericalValue` and `originalNumericalValue` on a `numerical` tab only,
  as `stored_text`. No `errorDetails`.
- `FormDataItem` (new) holds values, so its `Debug` is hand-written and
  shows lengths only (Global Constraints).
- The read runs in one read transaction, as `GET /envelopes/{envelopeId}`
  does, writes nothing, and starts no worker request. An envelope that does
  not exist, is purged or is not visible to the caller is
  `ENVELOPE_DOES_NOT_EXIST`, through the same lookup the other envelope
  reads use; no other error is new.
- [ ] **Step 1: Read the reference page to its end** (a web read, no
  account), as Task 1 step 1 does, and the how-to page it links
  (`https://developers.docusign.com/docs/esign-rest-api/how-to/get-envelope-tab-values/`,
  spec §16). Anything on them that changes what spec
  §5.8 says goes into a change of the spec, reviewed like the spec itself
  and committed before this task's commit (spec §16, "Rule for the rest").
  Nothing found: say so in this task's commit message.
- [ ] **Step 2: Write the failing tests** (`env_pdf()`, `letter_hello`
  unless said):
  - In `routes_match_contract`, `36` becomes `37` in both assertions
    ("Existing assertions affected").
  - `form_data_answers_stored_values`: a draft whose signer 1 holds a
    `textTabs` tab `tabLabel "company_name"`, `value "Acme"`; a
    `checkboxTabs` tab `tabLabel "agree"`, `selected "true"`; a second
    `checkboxTabs` tab `tabLabel "optin"`, not selected; a `radioGroupTabs`
    group `groupName "plan"`, `documentId "1"`, radios `value "a"` and
    `value "b"`, `"b"` selected; a `listTabs` tab `tabLabel "colour"` with
    `listItems` `{text "Red", value "r"}` and
    `{text "Blue", value "b", selected "true"}`; a `numericalTabs` tab
    `tabLabel "amount"`, `numericalValue "-50000"`, `validationType
    "currency"`; a `signHereTabs` tab with no `tabLabel`; and a carbon copy
    as recipient 2. Every tab and radio is fixed on page 1 at
    `xPosition "100"`, each with its own `yPosition` from `"100"` in steps
    of 40 (any integer positions on the page will do). Expected: `200`;
    `envelopeId`
    the draft's; `emailSubject` and `status` (`"created"`) as
    `GET /envelopes/{id}` answers them; no `sentDateTime`, no
    `prefillFormData`. `recipientFormData` has two items: recipient `"1"`
    and recipient `"2"`, each with the `name` and `email`
    `GET …/recipients` answers, no time field, and recipient 2's
    `formData` `[]`. Recipient 1's `formData` holds exactly these items,
    in this order (spec §5.6, "Order": `signHere`, `text`, `numerical`,
    `checkbox` in the order sent, `radioGroup`, `list`), each with exactly
    these keys:
    - `{name "signHere", value "", originalValue ""}`;
    - `{name "company_name", value "Acme", originalValue "Acme"}`;
    - `{name "amount", value "($50,000.00)", originalValue "($50,000.00)",
      numericalValue "-50,000.00", originalNumericalValue "-50,000.00"}`;
    - `{name "agree", value "true", originalValue "true"}`;
    - `{name "optin", value "false", originalValue "false"}`;
    - `{name "plan", value "b", originalValue "b"}`;
    - `{name "colour", value "b", originalValue "b", listSelectedValue "b"}`.
    The names in this order also equal those taken, list by list, from
    `GET …/recipients/1/tabs`.
    The envelope's `formData` equals recipient 1's items followed by
    recipient 2's (none).
  - `form_data_unplaced_and_placed_anchors` (`two_pages`, which holds
    `/sn1/` on both pages): a draft whose signer 1 holds a `textTabs`
    anchor tab `anchorString "/sn1/"`, `tabLabel "a1"`, `value "v"`, and a
    second one `anchorString "/zz/"`, `tabLabel "gone"`,
    `anchorIgnoreIfNotPresent "true"`. Before `run_jobs()`: two items,
    `{name "a1", value "v", originalValue "v"}` and
    `{name "gone", value "", originalValue ""}`, each once. After
    `run_jobs()`: two items `{name "a1", value "v", originalValue "v"}`
    (one per placed match), none named `"gone"`. After a `DELETE …/tabs`
    of both placed `"a1"` tabs (source `deleted`): recipient 1's
    `formData` is `[]`.
  - `form_data_sent_envelope`: created with `status=sent`, signer 1
    holding the `textTabs` tab of the first test. Expected: `status
    "sent"`; `sentDateTime` equal to that of `GET /envelopes/{id}`;
    recipient 1's `SentTime` equal to the `sentDateTime` that
    `GET …/recipients` answers for signer 1; no `DeliveredTime`,
    `SignedTime` or `DeclinedTime`; the item
    `{name "company_name", value "Acme", originalValue "Acme"}`.
  - `form_data_unknown_envelope`: a GUID no envelope has →
    `ENVELOPE_DOES_NOT_EXIST`, the same answer `GET /envelopes/{id}` gives
    for it.
  - `form_data_item_debug_hides_values` (unit test in `tabs.rs`): an item
    whose `name` and `value` are `MARKER-11` → its `Debug` holds no
    `MARKER-11`.
  - In `apps/signxline/tests/isolation.rs`, the `FormData_GetFormData` arm:
    `Kind::Envelope`, `GET`, empty body, on the draft of
    `draft_definition` (whose signer 1 holds Task 11's text tab and radio
    group), so the refusals of `check_operation` (another account's
    token, a non-admin who is not the sender, a token without
    `signature`) are paired with a success, and the snapshot shows that
    nothing changed.
  Expected: FAIL.
- [ ] **Step 3: Generate.** `make api` (needs `raw.githubusercontent.com`;
  the SHA-256 in `api/README.md` is unchanged). Read the diff of
  `api/esignature.yaml` in full: names and schemas only, no prose; the new
  definitions are `envelopeFormData`, `recipientFormData`, `formDataItem`
  and `prefillFormData` (`errorDetails` is there already). `make
  api-check`: no differences.
- [ ] **Step 4: Implement** the row, the variant, the handler, the item
  builder and the isolation arm.
- [ ] **Step 5:** `cargo test -p signxline-api --test tabs --test http`,
  `cargo test -p signxline --test isolation`, then `make lint`,
  `make deny`, `make test`. Expected: PASS. (No store code changes, so no
  `make test-pg`.)
- [ ] **Step 6: Review and commit** `feat(api): envelope form data`.

### Task 12: The page operations and the image cache

**Safety-critical:** yes (two new authenticated handlers; an image is a
view of the document). Strong review before the commit.

**Files:**
- Create: `crates/signxline-api/src/pages.rs`
- Modify: `src/routes.rs` (the two rows leave `not_served_yet`; the function
  `not_served_yet` is deleted), `src/lib.rs`,
  `apps/signxline/tests/isolation.rs` (two arms to `Kind::Envelope`,
  `Kind::Pending` deleted; a new helper `real_pdf()` returns the test
  writer's one-page Letter PDF, and `draft_definition`, the inline
  documents of the `PUT …/documents` case and `Payload::Pdf` use it instead
  of the fake `pdf(len)`, so that every page operation finds a page; those
  were `pdf(len)`'s only three callers (lines 1191, 1416 and 1496 on
  `main`), so `pdf(len)` is deleted, as `make lint` refuses dead code; the
  test's assertions do not change)
- Test: `crates/signxline-api/tests/pages.rs`, unit tests in `pages.rs`

**Interfaces** (spec §8):
- `GET …/pages/{pageNumber}/page_image`: `dpi` 1 to 310 (default 94),
  `max_width`, `max_height` integers of at least 1, `show_changes` and
  `prefer_svg` ignored; out of range or not an integer →
  `INVALID_REQUEST_PARAMETER`. `{pageNumber}`: not a decimal integer
  (`a`, `-1`, `1.5`) → `INVALID_REQUEST_PARAMETER`; `0` or past the last
  page → `PAGE_IMAGE_NOT_FOUND` (spec §8.1, D-0148). Answers `200`, `Content-Type: image/png`,
  `X-Content-Type-Options: nosniff`, `Content-Disposition: inline`,
  `Cache-Control: private, no-store`. A page that does not exist, a render
  that fails or passes a limit, and a document that is not a PDF →
  `PAGE_IMAGE_NOT_FOUND`. `Busy` → `503` with `Retry-After: 5` and no
  body, built in `pages.rs` as a response, not as an `ApiError` variant.
- Page sizes: when the document has stored pages, the request carries
  them in `page_sizes` and the image's size is planned before the worker
  runs; otherwise the request begins with `Open`, and the page list it
  returns is stored with `insert_pages_if_none`, for the blob that was
  opened (spec §8.2), so that the `pageId`s answered now are the ones every
  later answer gives until the document is sent again or deleted. By its
  answer: `Inserted` → the read answers the list it made; `ListExists` →
  it reads and answers the stored list; `BlobNotCurrent` → the read is run
  once more on the current blob, and if that insert is also
  `BlobNotCurrent`, the read answers `PAGE_IMAGE_NOT_FOUND` (spec §8.2).
- `GET …/pages`: `count` default 10, 1 to 10; `start_position` a page
  index from 0, `thumbnail` → `INVALID_REQUEST_PARAMETER`; `nocache`
  ignored. With the page list stored: one worker request (`Image` slot),
  with no `Open`, of up to `count` `Render` calls with `list_caps` and
  `window_budget` 16 MiB, for pages that exist only (a `start_position`
  at or past the page count answers an empty window). Without it: first a
  worker request with `Open` alone, whose list is stored as above
  (`insert_pages_if_none`, with its retry), then the window's request as
  with a stored list (spec §8.2). Answers
  `pageImages`: `pages` (`pageId`, `sequence`, `width`, `height`, `dpi`,
  `mimeType` `image/png`, `imageBytes` base64), `startPosition`,
  `endPosition`, `resultSetSize`, `totalSetSize`, and `nextUri` or
  `previousUri` (reading 5). `pub fn window_end(sizes: &[u64], budget: u64) -> usize`
  (how many images a window holds: at least one when `sizes` is not empty,
  zero when it is). Errors (spec §8.2, D-0148): the call answers whole or
  fails whole. A `PdfFailure` or a limit (`Cpu`, `Wall`, `Aborted`,
  `TooLarge`, `Crashed`) of the `Open`-only request, or of any `Render` of
  the window (`RenderOutput::error`, or a `RenderError` whatever its `at`)
  → `PAGE_IMAGE_NOT_FOUND`, no page answered and nothing cached; `Busy` of
  either request → `503` with `Retry-After: 5` and no body, as
  `page_image` builds it; `Protocol`, `Unavailable` → `500`. A window
  ended by the budget (`window_ended`) is not a failure.
- Cache (§8.3): only the three widths and the default (`dpi` 94, no
  maximum); key (the document's current blob: working copy, else
  original; page; width). The cache is looked up only when the page's size
  is known (stored pages), so that the planned width and height are known
  first; a row whose stored `height` differs from the plan's (a lowered
  `Width` plan, Task 7) is a miss, and its result is not inserted. A hit is
  served without the worker and calls `state.renderer.observe_cache(true)`;
  a miss calls `observe_cache(false)`, renders, puts the PNG as a blob of
  the account (`image/png`), then one transaction inserts its `blob` row
  and `insert_page_image_if_current`; `false` rolls back and deletes the
  object. This insert is the exception named in Global Constraints: no
  compare-and-set, no version change, no audit event. A preparation that writes a working copy, or transforms a document
  again, takes the document's images and any old working copy
  (`take_derived_blobs`, Task 9c's order: the lock first, `Images` or
  `All`, then the `UPDATE`) in its transaction and deletes their objects
  after the commit.
- [ ] **Step 1: Write the failing tests** (`env_pdf()`, `letter_hello`
  unless said):
  - `page_image_default`: 799 × 1034 PNG (the header read in the test), the
    four headers above; the contract check by content type and PNG
    signature.
  - `page_image_widths`: `max_width` 480 → 480 × 621, 960 → 960 × 1242,
    1600 → 1600 × 2071.
  - `page_image_dpi_and_maxima`: `dpi=1` → 9 × 11; `dpi=310` → 2635 × 3410;
    `max_width=500` → 500 × 647; `max_height=500` → 386 × 500; a 14400 ×
    14400 page → 5656 × 5656. Read through `send_bytes_large` (Task 11):
    these are the suite's largest single images, small when compressed as
    their pages are nearly blank, but their size is the library's and not
    what this test checks.
  - `page_image_bad_parameters`: `dpi` `0`, `311`, `x`; `max_width=0`;
    `max_height=-1` → `INVALID_REQUEST_PARAMETER`.
  - `page_image_not_found`: page 2 of one; page `0`; a draft whose
    document bytes are not a PDF (plain text) → `PAGE_IMAGE_NOT_FOUND`, with
    no image cached and no page list stored (spec §8.1; review round 10,
    N1); a `ScriptedRenderer` `Cpu` → `PAGE_IMAGE_NOT_FOUND`; `Busy` → `503`, `Retry-After: 5`, empty
    body; page `a`, `-1` and `1.5` → `INVALID_REQUEST_PARAMETER`.
  - `pages_errors` (spec §8.2): a `ScriptedRenderer` answering `Cpu` to
    the `Open`-only request of a document without stored pages →
    `PAGE_IMAGE_NOT_FOUND`, no page list stored; on a prepared 3-page
    document, a `RenderError` `Cpu` with `at` 1 (the second `Render`) →
    `PAGE_IMAGE_NOT_FOUND` and no page in the answer; a `PdfFailure` on the
    first `Render` → the same; `Busy` → `503`, `Retry-After: 5`, empty
    body; `Protocol` → `500`, empty body.
  - `page_image_on_a_draft_before_preparation`: works; the page list and
    the cached image are stored, the version and the audit events are
    unchanged.
  - `page_ids_stable_before_preparation`: a draft before its job;
    `GET …/pages` answers `pageId` P; `GET …/documents` then answers P;
    after `run_jobs()` both still answer P; `GET /envelopes/{id}?include=documents`
    answers P too (spec §4).
  - `read_retries_once_on_a_new_blob`: a `ScriptedRenderer` that commits a
    working copy while the read's `Open` runs → the read stores nothing
    for the old blob, opens the working copy and answers its image; when
    the blob changes during both attempts → `PAGE_IMAGE_NOT_FOUND`.
  - `read_takes_a_list_stored_meanwhile`: a `ScriptedRenderer` that lets
    a second read of the same document store its page list while the
    first read's `Open` runs → the first read's insert is `ListExists`, it
    answers the stored `pageId`s and runs no second `Open`.
  - `cache_hit_skips_worker`: two requests at width 960 → one worker
    request; a `ScriptedRenderer` wrapper records `observe_cache(false)`
    then `observe_cache(true)`; `dpi=100` twice → two requests and no row.
  - `cache_height_mismatch_is_a_miss`: a row for (blob, page 1, 960) with
    a stored height that differs from the plan's → the request renders and
    answers the planned size.
  - `no_stale_image_after_working_copy`: a cached image of the original;
    the job writes a working copy (transform) → the next request renders
    the working copy (a new row keyed by the working copy's blob) and the
    original's row and object are gone.
  - `no_stale_image_after_replace`: replace the document → its
    `page_image` rows are gone, no image `blob` row is left and no image
    object is left in the blob store, and the next image is of the new
    bytes.
  - `pre_plan_sent_envelope_gets_pages_on_read` (moved here from Task 10):
    a sent envelope as before this plan; after one `GET
    …/pages/1/page_image`, `GET …/documents` answers `pages`, with the
    `pageId` that `GET …/pages` then answers too.
  - `a4_image_from_stored_sizes`: an A4 document (595.28 × 841.89
    points), prepared, so its sizes are stored; `GET …/pages/1/page_image`
    at the default and at 960 → the sizes `plan` gives for 595.28 ×
    841.89 (777 × 1099, and 960 × 1358), with no `Open` in the request.
    That the stored sizes come back as the exact `f64`s on both drivers is
    Task 6's `pages_kept_when_they_match`, which `storetest` runs on SQLite
    and, under `make test-pg`, on PostgreSQL.
  - `pages_window_uses_stored_list`: a prepared 3-page document →
    `GET …/pages` runs no `Open`; `start_position=3` → an empty window and
    no worker request; a document without stored pages → an `Open`-only
    request first, then the window.
  - `render_racing_preparation_inserts_nothing`: a `ScriptedRenderer`
    holding a render while a working copy is committed → the render
    answers its image but inserts no row and leaves no object.
  - `pages_window_default`: one page → one entry: GUID `pageId` equal to
    the one `GET …/documents` answers, `sequence "1"`, `width "799"`,
    `height "1034"`, `dpi "94"`, `mimeType "image/png"`, `imageBytes`
    decoding to a PNG of that size; `startPosition "0"`, `endPosition "0"`,
    `resultSetSize "1"`, `totalSetSize "1"`, no `nextUri`.
  - `pages_window_paging`: a 12-page document → pages 1 to 10,
    `endPosition "9"`, `totalSetSize "12"`, `nextUri`
    `/envelopes/{id}/documents/1/pages?start_position=10&count=10`; then
    `start_position=10` → pages 11 and 12, `previousUri` with
    `start_position=0`; `count=11`, `count=0`, `start_position=thumbnail`
    → `INVALID_REQUEST_PARAMETER`; `start_position=12` → no pages.
  - `pages_dpi_lowered`: `dpi=310` → `width "1600"`, `height "2071"`,
    `dpi "188"`.
  - `pages_budget_ends_window`: three pages showing one shared image
    XObject of 1600 × 2071 random RGB pixels (incompressible, so each PNG
    is near 9.9 MB), `dpi=310`. The test first renders each page through
    `LocalRenderer` with the same rule and measures the three PNG sizes,
    then derives the expected count with `window_end(&sizes, 16 MiB)` and
    asserts that it is below 3 (else the file is wrong, not the server).
    The answer, about 13 MB of JSON, is read through `call_large` (Task
    11; `call`'s 1 MiB cap would end the test before any assertion): it
    holds that many pages, `endPosition` is that count minus
    one, `nextUri` starts at that count; the decoded `imageBytes` hold at
    most 16 MiB and the body at most 22.5 MiB.
  - Unit `window_end_cases`: budget 16 MiB, sizes [9.9, 9.9, 1] MB → 1;
    [5, 5, 5] MB → 3; [20 MiB, 1] → 1 (the first always); [] → 0.
  - `image_debug_hides_pixels` (the `Debug` of the cache row and of the
    window's result hold no PNG bytes).
- [ ] **Step 2:** `cargo test -p signxline-api --test pages`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4:** `cargo test -p signxline-api`, `cargo test -p signxline --test isolation`,
  `make test-pg`, `make test-s3`, `make lint`, `make deny`, `make test`.
  Expected: PASS.
- [ ] **Step 5: Review and commit** `feat(api): pages and page images with a cache`.

### Task 13: Isolation, logs and the SDK smoke

**Safety-critical:** yes (the isolation tests of the authentication path).
Strong review before the commit.

**Files:**
- Modify: `apps/signxline/tests/isolation.rs`,
  `apps/signxline/tests/logs_envelopes.rs`, `spikes/sdk-smoke/` (each SDK's
  client program, `README.md`)

**Interfaces:** none new.
- `every_api_operation_isolated` now covers the seven operations with
  `Kind::Envelope` (Tasks 11 and 12), and `form_data` (Task 11a), with
  the real one-page PDF (Task 12) and the `RenderPool` over the real binary
  (Task 9a). Added: `cached_image_not_served_across_accounts` (a
  cached image of A's envelope; B's token on A's path → `401`; B's token on
  its own path with A's envelope ID → `ENVELOPE_DOES_NOT_EXIST`, no PNG
  bytes in either answer); `other_senders_tabs_hidden` (a non-admin who is
  not the sender reads, writes and deletes tabs of another sender's
  envelope → `ENVELOPE_DOES_NOT_EXIST`, nothing changed).
- `create_with_tabs_logs_no_values` (`logs_envelopes.rs`, its server built
  with `common::render_setup()`): captures the logs at `debug` of a create
  with `status=sent` and tabs whose values and labels are random tokens,
  an anchor string that is a random token placed in the PDF, and a
  transformed document whose field value is a random token, then a `POST`
  of tabs, a `GET …/form_data`, a `page_image` and a `GET …/pages`. It
  first asserts that the
  work happened (the anchor tab placed, the transformed tab present in
  `GET …/recipients/1/tabs`), then fails if any token, or any 32-byte
  window of a returned PNG or its base64, appears in the logs.
- SDK smoke (spec §14): per SDK (Node, Python, Java, C#), create an envelope
  with a PDF made in the script that holds the text `/sn1/`, a fixed and an
  anchor `signHereTabs` and a `textTabs`; list recipients with
  `include_tabs`; read the recipient's tabs; read the envelope's form
  data (`getFormData`, conformance scenario 9) and check that it holds
  the `textTabs` value; fetch page 1's image and check its PNG
  signature. The same SDK images as 1.3's smoke run; no new image.
- [ ] **Step 1: Write the tests.** Expected: PASS once Tasks 9, 9a to 9d,
  10, 11, 11a and 12 are in;
  a failure is a bug in those tasks' code, never a test to loosen.
- [ ] **Step 2:** `cargo test -p signxline --test isolation --test logs_envelopes`,
  `make test-pg`, `make lint`, `make deny`, `make test`. Expected: PASS.
- [ ] **Step 3: needs the sign-off of the person directing the work before it runs** (review
  round 10, S2).
  - What needs it: pulling and running the four SDK images (`node:22`,
    `python:3.12`, `maven:3-eclipse-temurin-17`,
    `mcr.microsoft.com/dotnet/sdk:8.0`) and the smoke kit with them.
    The earlier sign-off covered Plan 1.3's smoke run only.
  - With the sign-off: run the SDK smoke by hand as its README says, and
    record each SDK's result, commands and exit codes for the pull
    request. A failure is a bug in Tasks 9, 9a to 9d, 10, 11, 11a or 12, fixed
    there, or a difference recorded in the matrix.
  - Without it: Steps 1, 2 and 4 still run. The pull request names the SDK
    smoke as not run, with the reason (no sign-off for the images), and the
    client programs as written but not run.
- [ ] **Step 4: Review and commit** `test: isolation, logs and SDK smoke for tabs and pages`.

### Task 13a: Anchors on converted documents and tabs in Connect messages

Added after Task 12, because Plan 1.7 merged first (`e0c5039` merged
upstream `f614154`): spec §9.5 and §9.6, and the
[design owners](../../paths/design-owners.md) rows "Anchors on converted
documents" and "Tabs in Connect payloads", give both to this plan. Written
against the branch at `fc5b434` and upstream `main` at `4a67f46`; if
`main` is merged in first, the names below are read on the merged tree.

**Safety-critical:** yes. `crates/signxline-api/src/connect.rs` also holds
the HMAC key operations (`create_secret`, `list_secrets`), so the file is
treated as code that handles keys. Strong review before the commit.

**Files:**
- Create: `apps/signxline/tests/logs_connect_tabs.rs`
- Modify: `crates/signxline-api/src/connect.rs` (`enqueue`),
  `crates/signxline-api/src/tabs.rs` (a read of all tabs by account and
  viewer), `crates/signxline-connect/src/payload.rs` (`Message::summary`),
  `crates/signxline-connect/tests/payload.rs`,
  `apps/signxline/tests/connect.rs`, `apps/signxline/tests/convert.rs`
- Not changed: `apps/signxline/tests/logs_connect.rs` and its test
  `failures_log_no_secret`.

**Interfaces:** `crate::tabs::read_all` (Task 11) takes a `&Caller` but
uses only its account ID and viewer; it gains a sibling (or becomes a thin
wrapper over one) that takes `AccountId` and `&Viewer`, so that `enqueue`
reads with `target.account()` and `target.viewer()`, which every `Target`
has, the system's of the prepare job included. `crate::tabs::embed`
(Task 11) is called from `enqueue` unchanged.

**§9.5, converted documents.** The send already converts a document that is
not a PDF before it prepares (Plan 1.7), and the `prepare_envelope` job
leaves a draft with such a document to the send (`jobs.rs`, the READING on
non-PDF documents). What is missing is the test spec §9.5 asks for
(conformance scenario 2):
- `anchor_tabs_placed_on_converted_documents` in
  `apps/signxline/tests/convert.rs`, skipped without
  `SIGNXLINE_TEST_GOTENBERG_URL` as the test beside it. It creates an
  envelope with two documents, the HTML `<p>marker-html</p>` and the
  existing `agreement.docx` fixture (which holds `marker-docx`), and one
  signer with two anchor `signHereTabs`, `anchorString` `marker-html` and
  `marker-docx`. Run twice, as `html_word_and_excel_are_sent_as_pdfs`:
  created with `status=sent`, and created as a draft and then sent with
  `PUT`. Asserts: the envelope is `sent`; `GET …/recipients/1/tabs`
  answers two `signHereTabs`, one on each document (`documentId` 1 and
  2), each with `pageNumber` `"1"` and an `xPosition` and `yPosition`
  that parse as integers; `GET …/documents/{id}/pages` answers one page
  for each document. Through `rest()`, which already uses the real render
  worker (`set_render_for_tests`).
- If the test fails, the bug is fixed in the send path, never by loosening
  the test.

**§9.6, tabs in Connect messages.** 1.7 builds one snapshot per event with
everything any receiver asked for, and cuts each message to its receiver
(`payload.rs`, `Message::summary`). `includeData` `tabs` already keeps
`recipients` in the message (1.7); the recipients carry no tabs yet.
- `enqueue`: when any receiver `wants("tabs")`, the recipients of the
  snapshot get each signer's tabs, read in the event's transaction with
  `crate::tabs::read_all` and embedded with `crate::tabs::embed`, exactly
  as `GET /envelopes/{id}?include=recipients,tabs` answers them (a signer
  without tabs gets an empty `tabs` object; other recipient types get no
  `tabs`). The read uses the target's account and viewer, so no path
  without a caller gains a failure.
- The snapshot's size (`MAX_SUMMARY`): tabs can make a summary too large
  that fitted before (up to 10,000 tabs an envelope). When the summary
  with tabs does not fit, the snapshot is stored without them, so a
  receiver that asked for `recipients` (or other parts) only keeps its
  summary; receivers that asked for `tabs` then get the summary without
  tabs, and their messages say so with `data.tabsOmitted` `true`. Only
  when the summary without tabs does not fit either does today's rule
  apply (no snapshot, `data.summaryOmitted`). Recorded in D-0145 (Task
  14). No marker is needed: a snapshot stored with tabs gives every
  signer a `tabs` object (empty when it has none). `tabsOmitted` is
  signxline's own flag, as D-0175's are, and is set where those are: in
  `Message::body`, through the `omitted` list `build` writes into `data`,
  so it counts toward the body's `max`. It is set for a receiver that
  `wants("tabs")` only when a summary is in the body (never beside
  `summaryOmitted`, never without a snapshot) and that summary has no
  `recipients` or has a signer without `tabs`. That also covers a
  receiver that began to ask for tabs after the event, as
  `documentsOmitted` does.
- The fit is a pure function that `enqueue` calls, taking the bound as an
  argument (for example `fit_summary(&mut EnvelopeResponse, max)`, its
  name the builder's), so that it can be tested without a store.
- `Message::summary`: when its receiver does not `wants("tabs")`, `tabs`
  is removed from every recipient object of every list in `recipients`,
  so a receiver that asked for `recipients` only gets no tabs even when
  another receiver's snapshot holds them.
- Tests:
  - `crates/signxline-connect/tests/payload.rs`, new
    `tabs_only_for_receivers_that_ask`: a snapshot whose signer holds
    `tabs` gives, with `includeData` `["tabs"]`, `[" Tabs"]` (any case,
    as the other words) and `["recipients", "tabs"]`, a body whose signer
    holds the same `tabs`; with `["recipients"]` a body whose signer has
    no `tabs` and keeps every other field; with `[]` no
    `envelopeSummary` at all. A snapshot whose signer has no `tabs`, and
    one without `recipients`, give a `["tabs"]` receiver
    `data.tabsOmitted` `true`; a `["recipients"]` receiver gets no
    `tabsOmitted`; a snapshot whose recipients have no signers gives
    neither; a body that also carries `summaryOmitted` has no
    `tabsOmitted`. The existing assertion
    `parts(settings(&["tabs"])) == ["recipients"]` stays.
  - `apps/signxline/tests/connect.rs`, new
    `messages_hold_tabs_when_asked`: two configurations, one with
    `includeData` `["tabs"]`, one with `["recipients"]`; an envelope sent
    with a fixed `signHereTabs` and a `textTabs` whose `value` is a fixed
    string. The first receiver's `envelope-sent` body holds, in
    `data.envelopeSummary.recipients.signers[0].tabs`, an object equal to
    the answer of `GET …/recipients/1/tabs` read right after the send;
    the second receiver's signer has no `tabs`. The file's `Env::configure`
    asks for `["recipients"]` and `Env::send` sends no tabs, so the test
    uses a new helper or calls `POST …/connect` and `POST /envelopes`
    itself; the existing helpers and tests stay as they are.
  - The size rule, as unit tests of the fit function in
    `crates/signxline-api/src/connect.rs` (`MAX_SUMMARY` is a constant,
    not configuration), with a small bound: a summary that fits with its
    tabs keeps them; one that fits only without them comes back with no
    signer holding `tabs` and every other field kept; one that fits
    neither way gives no snapshot, as today.
  - `apps/signxline/tests/logs_connect_tabs.rs`, a new test binary (the
    metrics handle and the log buffer are process-wide, so a test in
    `logs_connect.rs` would change the counts `failures_log_no_secret`
    asserts): sends to a receiver asking for `tabs`, which first fails
    and then succeeds (a `Receiver` that answers `500`, then is switched
    to `200` with `answer`, and the bounded `wait_for`, as
    `a_failing_receiver_keeps_its_order_and_delays_no_other` in
    `connect.rs` does, so the test cannot hang), an envelope whose `textTabs` `value` and
    `tabLabel` and an anchor tab's `anchorString` (placed in the PDF) are
    random tokens, asserts that the work happened (the delivery that
    succeeded holds the `textTabs` value), and fails if any token
    appears in the captured logs (spec §13).
- [ ] **Step 1: Write the tests.** Expected: the two Connect tests fail
  (no tabs in the messages) until Step 2; the conversion test passes or
  shows a bug in the send path.
- [ ] **Step 2: Implement** the two changes above.
- [ ] **Step 3:** `cargo test -p signxline-connect --test payload`,
  `cargo test -p signxline --test connect --test logs_connect --test logs_connect_tabs --test convert`,
  `make lint`, and the other checks the project's rules ask for before a
  commit. `make test-convert` runs the conversion test against Gotenberg;
  pulling its two images is an install on the builder's machine and needs
  the sign-off of the person directing the work. Where it cannot run
  there, the CI run of the branch
  (`make test-convert` is a job of `ci.yml`) is its result, and the pull
  request names which.
- [ ] **Step 4: Review and commit** `feat(api): tabs in Connect messages and anchors on converted documents`.

### Task 14: Decisions, matrix and documentation

**Safety-critical:** no.

**Files:**
- Modify: `docs/compat/decisions.md`, `docs/compat/matrix.md`,
  `docs/paths/design-owners.md`, `README.md` ("Operations notes"),
  `examples/dev.yaml` (the `render` section with its defaults, commented,
  `allow_unenforced_memory_limit` left out)

- [ ] **Step 1: Decisions.** Write D-0003 and D-0145 to D-0149 as spec §17
  gives them, with the template's fields (Context, Sources, Decision,
  Rationale) and **Status** "Decided (Plan 1.4b)"; remove the note that
  D-0003 is not written yet. Each **Sources** line names the public pages
  read (address, date) or says the documentation is silent. Add the plan's
  readings: D-0145 readings 6 to 12 (tabs of recipients added after the
  send and in `PUT …/recipients`, fixed tabs of a deleted document, "on
  the page", anchor fields in `PUT`, `TABS_BODY_LIMIT` on the tab routes
  only, with larger tab sets sent through `…/tabs`, `listTabs` `value`,
  numerical bounds and format names); D-0146 the 1000-tab limit of one
  anchor counted across documents; D-0148 readings 5 and 13; D-0149
  reading 3, the
  marks counted only with pages, which job errors are stored (with their
  version change and audit event) and which are retried. The points of the
  sixth review now in spec §17 (the `PUT …/recipients` echo rule in D-0145,
  `eSign` matched in its exact case in D-0147, the errors of `GET …/pages`
  and of `{pageNumber}` in D-0148, the child started from
  `/proc/self/exe` and the identity check elsewhere, and
  `envelopeIdStamping` equal values in D-0149) are written with their
  entries, and so are those of the eighth (`senderRequired` and
  `applyAnchorTabs` in D-0145, the checked `tabLabel` matching in D-0147,
  `envelopeIdStamping` of a wrong type and still ignored on `PUT
  …/documents` in D-0149), and those of the ninth (a radio group's
  `tooltip` and `value` in D-0145). The points the
  spec now holds (reading 15) go into the entries the spec's §17 names.
  From the maintainer's answers of 2026-12-24 (spec §18): D-0145 the
  form-data readings of spec §5.8 (states, who may read, the item for each
  tab and its `name` and values, the envelope's `formData`, what is left
  out) and the order of spec §5.6 that the tab reads share, with the
  reference page, the how-to page it links (read 2026-12-24; its example
  answer has empty `formData` lists, so it settles none of these points)
  and the spec file's four definitions as sources; D-0148 `imageBytes`
  holding the image, kept as an inference
  the maintainer agreed to (question 8); D-0149
  `ANCHOR_TAB_STRING_NOT_FOUND` with status `400`, its **Sources** naming
  issues #6 and #8 of DocuSign's MIT-licensed `docusign/sample-app-emr-java`
  (https://github.com/docusign/sample-app-emr-java/issues/6 and
  …/issues/8, read 2026-12-24) for the code, its status and its meaning,
  and the auto-place page for the error without a code; the entry says
  that the message is signxline's own words and that the maintainer chose
  the code and accepted the text of those issues as its source (on #6,
  2026-12-24; question 4). From Task 13a, in D-0145: `includeData` `tabs`
  embeds each signer's tabs in the message's recipients as
  `include=recipients,tabs` answers them, `recipients` alone embeds none,
  the tabs are read in the event's transaction, and a summary too large
  with its tabs is stored without them (`data.tabsOmitted`); with the Connect page
  of the JSON SIM format and the 1.7 spec as sources.
- [ ] **Step 2: Matrix.** Rows for tabs (the 18 types, refused lists and
  fields, signers only), anchors, `transformPdfFields` (with the sentence
  spec §15 asks for: adding or deleting a tab that did not come from a
  transform, or changing such a tab's `tabLabel` or `value`, makes the
  transformed tabs again, so edits to them are lost and they get new
  `tabId`s; and that the `eSign` prefix is matched only in that case),
  pages and page images (PNG only, `imageBytes`, `GET …/pages` failing as a
  whole), the own
  code `TAB_DOES_NOT_EXIST`, the own Connect flag `data.tabsOmitted`
  (Task 13a, beside D-0175's flags), tabs in Connect messages for signers
  only, form data (spec §5.8: no account setting for
  downloading form data and no sharing, and every caller who sees the
  envelope, its sender or any admin of the account, may read it, where
  the reference page names the sender, callers the envelope is shared
  with, and full admins who are its recipients; `prefillFormData` never
  answered, as prefill tabs are refused; `DeliveredTime`, `SignedTime`
  and `DeclinedTime` answered only from the times signxline stores, so
  left out until 1.5 records viewing, signing and declining; `value` and
  `originalValue` the same stored value until 1.5; `errorDetails` never
  set on an item), the `en` stand-in for the sender's locale policy, the
  build ID
  outside Linux (spec §9.2, §10.1: once the binary has changed on disk the
  server starts no worker child, so renders and sends fail with `500` until
  a restart; a replacement between the process's start and the hashing at
  start goes unseen), the platforms where only the wall clock bounds the child (spec
  §10.5), sent envelopes from before this plan; tabs leave the "ignored"
  row, and `envelopeIdStamping` leaves it except for `PUT …/documents`,
  where it stays; `senderRequired` true and `applyAnchorTabs` other than
  true join the refused fields; a radio group's `tooltip` ignored (logged)
  and not answered, and its `value` not answered and refused when it
  disagrees with the selected radio (spec §5.2, §5.6, review round 9).
- [ ] **Step 3: Design owners.** The rows this plan settles (preparation,
  `pdf_blob`, the `tab` table, render metrics), the form-data row given to
  1.4b, as the maintainer answered (spec §18 question 1; its status no
  longer `proposed`), and the note on page images that WebP moves to 1.5,
  as the maintainer agreed (question 2).
- [ ] **Step 4: README.** The `render` section: the keys and defaults, the
  memory bound (the sum of a process's slots times `memory_mib`; 10 GiB
  with the defaults for `all`), Linux as the platform, and that
  `make dev` on another system needs
  `render.allow_unenforced_memory_limit` set on purpose.
- [ ] **Step 5:** `make lint`, `make deny`, `make test` (the docs-only path
  does not apply: `README.md` and `examples/dev.yaml` are not under
  `docs/`), `scripts/check-migrations.sh upstream/main HEAD`.
- [ ] **Step 6: Commit** `docs(compat): Plan 1.4b decisions, matrix and docs`.

## Before the pull request

- [ ] `git fetch upstream`; if `main` moved, merge it in and renumber the
  migration if `main` gained a `0005` (Global Constraints).
- [ ] The full run, on what is committed, one at a time, each logged with its
  exit code: `make lint`, `make deny`, `make test`, `make test-pg`,
  `make test-s3`, `make api-check`, `scripts/check-migrations.sh upstream/main HEAD`.
- [ ] The pull request text: `Closes #6`; how the spec and plan were made
  and reviewed; each task's strong-model review; each new direct
  dependency with licence and reason; the readings of the spec and the
  maintainer's answers recorded in spec §18; the SDK smoke results; the
  clean-room checklist.

## Open points for the builder

Physical names and column types beyond those named here, the module layout
inside each crate, message wording, the exact text of the stamp-check test
string (any printable ASCII of the stamp's length), and the inner shape of
the test PDF writer stay the builder's, within the spec and the contract
check.

## Traceability

| Spec section | Tasks |
|---|---|
| §1 Goal, Done when 1 | 2, 9b, 11 |
| §1 Done when 2 | 4, 5, 9c, 10 |
| §1 Done when 3 | 12 |
| §1 Done when 4 | 7, 8 |
| §1 Done when 5 | 1, 11, 11a, 12, 13 |
| §1 Done when 6 | every task; "Before the pull request" |
| §2 Non-goals | Global Constraints (`signxline-pdf` unchanged), 12 (PNG only) |
| §3 Approaches | 7, 8 |
| §4 Operations | 1, 9, 9b to 9d, 10, 11, 11a, 12 |
| §5.1, §5.2 Types and fields | 2, 9b |
| §5.3 Checks | 2, 9b, 9c, 11 |
| §5.4 Sizes and units | 2 |
| §5.5 Numerical | 3, 11 |
| §5.6 Reading back | 11, 11a (the order) |
| §5.7 Changing tabs | 10, 11 |
| §5.8 Form data | 11a, 13, 14 |
| §6 Anchors | 4, 9b (the code), 9c, 10, 11 |
| §7 `transformPdfFields` | 5, 9c, 10 |
| §8.1, §8.2 Page images, pages | 7 (size rule), 12 |
| §8.3 Cache | 6, 12 |
| §8.4 Access and slots | 8, 12, 13 |
| §9.1 to §9.3 Preparation, when, stamp check | 9 (`envelopeIdStamping`), 9a (build ID), 9c, 10 |
| §9.4 Anchors after the send | 9d (`place_after_send`), 11 |
| §9.5, §9.6 Converted documents, Connect | 13a (1.7 merged first) |
| §10.1, §10.2 Process, protocol | 7, 8 |
| §10.3 Outcomes | 8, 9c |
| §10.4 Configuration | 8, 14 |
| §10.5 Platforms | 7 (`cfg` of the limits), 8, 14 |
| §10.6 Metrics | 8, 12 |
| §11 Crates and errors | Global Constraints, 7, 9b, 9c |
| §12 Data | 6 |
| §13 Security | 2 to 9c (`Debug`), 7, 8, 12, 13 |
| §14 Testing | each task's step 1; 13 |
| §15 Delivery | Delivery, 14 |
| §16 Sources | 1, Global Constraints |
| §17 Decisions | 14 |
| §18 Questions and answers | 11a (question 1), 9b (question 4), 14; "Before the pull request" |
| §19 Risks | 8 (limits), 10 (send reuse), 12 (cache) |
