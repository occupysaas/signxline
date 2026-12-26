# Plan 2.5 Workflow Features Implementation Plan

**Goal:** Send, hold, route and finish envelopes through the API and pass the
eight scenarios in four clients in [the design](../specs/2026-12-26-signxline-plan-2.5-workflow-features-design.md) §11.

**Architecture:** Core decides once from the locked version and final answers.
The API commits that decision with its evidence and effects. The queue wakes
workers. Stored deadlines and copy rows decide what work remains.

**Tech Stack:** Rust, Axum, SQLx, SQLite, PostgreSQL, Vue, Vitest, Node.

## Global Constraints

- One PR on `plan-2.5-workflow-features`, Closes #15. Each task is one
  reviewed `git commit -s` after its checks. Estimates include tests and exclude
  generated files. Include mechanical regeneration in the activation
  commit. No implementation step needs a live DocuSign account.
- Paths like API/write mean `crates/signxline-api/src/write.rs`. Lowercase
  crate names follow the same rule. Server means `apps/signxline/src`,
  UI means `apps/signing-ui/src`, clients means `tests/conformance`.
  Register new modules in their parent. Store pairs mean both
  `store/{sqlite,postgres}` and include Tx forwarding in
  `crates/signxline-api/tests/common/mod.rs`. Schema changes go in paired
  `crates/signxline-store/migrations/{sqlite,postgres}/NNNN_<task>.sql`,
  consecutive at merge, each with the §3 floor and SQL types. Keep each
  migration immutable from its commit. Parenthesised keys below are primary
  keys. Use §3 account checks, cascading ownership and checked states throughout.
- Each test target below is a new `tests/<target>.rs` in the named package
  unless marked lib. Write the named tests first, see the relevant failure,
  implement, rerun and review the diff. Use both database wrappers for every
  persistence case. Report unavailable PostgreSQL cases as skipped. Full
  suites and client runs belong on GitHub. Use fixed clocks, captured bytes,
  explicit claims, injected faults and transaction barriers. No sleep or
  elapsed-time assertion.
- Every activation includes API/{fields,model,names,routes,error},
  `api/operations.yaml`, both generated files per `api/README.md`,
  `docs/compat/{matrix,decisions}.md` and tests of the §2 operations for that
  slice. Exercise mixed case, duplicate names, read-only fields, status,
  string output and nested refusal before writes. Keep all other new inputs
  refused, including on update. Move activated cases from the refusal table
  to positive tests in the same commit. Wire internal decisions into normal
  callers with legacy defaults. Test private helpers in module tests and use
  seeded database rows through existing handlers for integration tests.
- Error shorthand throughout including tests: U = NOT_IMPLEMENTED_IN_THIS_RELEASE,
  I = INVALID_REQUEST_PARAMETER, B = INVALID_REQUEST_BODY,
  S = ENVELOPE_INVALID_STATUS, W = WORKFLOW_UPDATE_NOT_ALLOWED,
  P = PDF_VALIDATION_FAILED, N = RESOURCE_NOT_FOUND,
  F = USER_LACKS_PERMISSIONS. Use §2 and §9 statuses. Internal jobs use
  existing retry/permanent failure paths. No new public error unless named.

## Review Focus

1. Compare the recipient projection across session, save, finish and download.
2. Compare every release path with recovery after a lost completion job.
3. Follow a losing transaction through mail, grants, Connect, audit and blob cleanup.
4. Check that a cancelled timer or settled ordinal can never act again.

---

### Task 1a: Refusals and evidence (800 lines)

**Files:** API/{fields,names,error,routes,recipients,custom_fields}, apitool/{contract,names},
`api/operations.yaml`, `tests/conformance/lib/workflow.test.mjs`,
`docs/compat/matrix.md`.

**Interfaces — Produces:** `Feature` (Notice, Workflow, Host, Visibility, Bulk),
`refused_feature(body, operation) -> Option<Feature>`, ApiError variants for W and
the §8 codes in Tasks 8a–8c.

- [ ] `refuses_every_entry` checks U for active inline, nested, query and
  dedicated operations, including ignored notification, bulkSendV2Recipient,
  mailingListId and deferred actions. `malformed_precedes_write` checks B and
  no rows. `workflow_sources` checks the four pins and eight source mappings.
- [ ] Compare the cached contract and permitted evidence with §§2 and 11.
  Record unresolved variants. Register typed refusal handlers and RequestBody
  cases. Update old ignore expectations. Preserve unrelated D-0005 behavior.
- [ ] `cargo test -p signxline-api --test workflow_contract`,
  `node --test tests/conformance/lib/workflow.test.mjs`, `make lint`.

### Task 1b: Policy version and floor (700)

**Files:** migrations `workflow`, store/{lib,envelopes,workflow}, store pairs
workflow and mod, API/write, CHANGELOG.md.

**Interfaces — Produces:** envelope.policy_version default 0,
workflow(envelope_id PK, generation, definition, phase, current_step_id,
manual_hold, schedule_ready, armed_at, send_due, released_at, expires_at,
notification, visibility_enabled, failure_code).
`WorkflowRow`, `WorkflowTx::{workflow(account,id),put_workflow(row)}`,
`Fresh::policy() -> Result<Option<WorkflowRow>, ApiError>`.

- [ ] `legacy_upgrade` preserves populated rows and rejects old startup.
  `missing_policy` denies missing, corrupt and mismatched enabled rows.
- [ ] Load with Fresh, bump policy version with envelope writes. Document
  all-process stop, backup, migration locks and rollback boundary.
- [ ] `cargo test -p signxline-api --test workflow_floor`, `make lint`.

### Task 2a: Document matrix (950)

**Files:** migrations `document_access`, store/workflow and pairs,
API/{visibility,prepare,write}, core/visibility.

**Interfaces — Produces:** document_access(envelope_id, recipient_guid,
document_id, explicit_visible nullable, excluded, allowed), key first three.
`Audience` (Manager, Recipient(guid,version), None), `AccessPair`,
`matrix(placed, exclusions, overrides) -> Result<Vec<AccessPair>, AccessError>`,
`replace_access`, `read_access`, `Fresh::visible_documents(audience)`.

- [ ] `placed_rights` checks multiple anchors, unassigned pages, copies,
  certified recipients and exclusions. `pair_integrity` denies missing rows,
  conflicting overrides, stale GUIDs and cross-account access.
- [ ] Compute from placed tabs. Reject cross-set dependencies, assigned
  exclusions and empty final sets with I, DOCUMENT_DOES_NOT_EXIST or
  UNKNOWN_ENVELOPE_RECIPIENT. Never infer manager rights from signer Writer.
- [ ] `cargo test -p signxline-api --test access_matrix`, `make lint`.

### Task 2b: Signing projection (850)

**Files:** signing/{session,content,values,finish,adoption}, API/pages.

**Interfaces — Produces:** `VisibleContent` (ordered documents, hashes, fields),
`visible_content(fresh,grant) -> Result<VisibleContent,SigningError>`,
`require_visible(grant,document)`.

- [ ] `overview_is_filtered` checks names and page counts through every
  screen. `revision_matches_finish` saves and finishes with a hidden sibling.
  `cache_is_scoped` compares absent and hidden 404s for text and images
  after a manager warms the cache. `foreign_value` rejects forged field and image IDs.
- [ ] Use the same projection before page list, text, image, revision,
  adoption lookup and answer validation. Set private, no-store.
- [ ] `cargo test -p signxline-signing --test visible_content`, `make lint`.

### Task 2c: Download grants (900)

**Files:** signing/{finish,download}, API/{download,complete}, UI/{api.ts,App.vue,Download.test.ts}.

**Interfaces — Produces:** `FileRights` (individual IDs, combined, own_copy),
`file_rights(fresh,target)`, `FileRights::allows(file)`, ready response
`canCombine: boolean`.

- [ ] `no_partial_cookie` asserts no own-copy grant at finish.
  `sealed_subset` opens mail, checks listed files, sealed bytes and guessed
  paths including combined-with-certificate, archive and revoked versions.
  `full_sender` retains verification and full files. UI `individual links only`
  hides unavailable actions.
- [ ] Recheck the session target before metadata and inside serve, returning
  identical 404 for hidden and absent. Preserve access-code checks.
- [ ] `cargo test -p signxline-signing --test visible_files`,
  `(cd apps/signing-ui && npx vitest run src/Download.test.ts -t 'individual links only')`, `make lint`.

### Task 2d: Event and mail output (750)

**Files:** migrations `restricted_delivery`, store/connect and pairs,
API/connect, connect/{deliver,payload}, mail/message, signing/deliver.

**Interfaces — Produces:** connect_delivery.restricted boolean default false,
`DeliveryScope` (Metadata, Full), `delivery_scope(event,policy)`,
`Message::metadata_body()`.

- [ ] `restricted_retry` changes both receiver settings between attempts and
  checks signed bytes, omission flags, no snapshot or blob reads.
  `mail_parts` checks HTML and plain parts for marker names and attachments.
- [ ] Restrict before snapshot, file lookup and serialization. Check live
  restrictions too when retrying older events. Strip workflow fields from summaries.
- [ ] `cargo test -p signxline-api --test visible_events`,
  `cargo test -p signxline-signing --test visible_mail`, `make lint`.

### Task 2e: Enable visibility (1150)

**Files:** API/{visibility,envelopes,documents,recipients,tabs,list,pages,write}, store pairs mod.

**Interfaces — Produces:** `VisibilityPatch` (recipientId, documentId, visible),
`get_visibility`, `put_visibility`, `put_all_visibility`,
`rebuild_access(draft,placements)`.

- [ ] `eg040` checks converted visible sets and CC. `draft_patch` checks
  atomic edits, re-placement, GET and freeze. `viewer_scope` checks search,
  paging, includes, form values, base64 and foreign ENVELOPE_DOES_NOT_EXIST.
- [ ] Enable §7 after checking every draft mutation. Prepare on demand for
  effective GET. Reject stale placements and post-send matrix changes (S).
  Preserve owner/admin SQL scope before counts. Record D-0257.
- [ ] `cargo test -p signxline-api --test visibility`, `make lint`.

### Task 3a: Order transitions (1050)

**Files:** core/{envelope,workflow,connect,mail}, API/write.

**Interfaces — Produces:** `GateState` (Pending, Waiting, Released, Skipped),
`RoutePlan` (gates, skipped slots, phase), `next_order`, `enter_order`,
`release_order`, `can_finalize`. Extend EnvelopeState and existing constructors.

- [ ] `first_and_last_gate` checks no fabricated current order or early
  completion. `parallel_certified` completes certified delivery on view,
  waiting for peers. `intervening_copies` checks lower and trailing CCs.
  `plain_correction` retains retraction when order moves down.
- [ ] Use one traversal for every route call, delivery settlement, all_acted
  and finalize. Leave closed actors created. Filter skipped actors from
  mail and events. Keep empty plans equivalent to existing behavior.
- [ ] `cargo test -p signxline-core --lib workflow::`, `make lint`.

### Task 3b: Persist decisions and authorize replay (1250)

**Files:** migrations `workflow_step`, store/workflow and pairs, both
store completion modules, API/{write,envelopes,complete,prepare,jobs}.

**Interfaces — Produces:** workflow_step(envelope_id, step_id, routing_order,
rule, status, triggered_at, resume_at, completed_at, selected_rule_order,
selected_label), key first two, unique envelope/order. `StepRow`,
`load_steps`, `save_steps`, `TrialKey` (version, policy_version, plan digest),
`TrialMode` (Required, Retained), `replay_transition`, `commit_route`.

- [ ] `losing_trial` forces conflict and P with no leaked effects.
  `exact_worker` denies unrelated worker edits. `lost_finalize` compares
  both rescue queries with core for blocked, skipped and finished states.
- [ ] Replay signer and scoped system actions inside Change::authorized.
  Bind trial outside locks to the exact inputs, recheck under lock, preserve
  charged values. Share version, audit and effect writes with commit_new.
  Match rescue SQL to core. Record D-0250.
- [ ] `cargo test -p signxline-api --test route_commit`, `make lint`.

### Task 3c: Durable wakeups (1100)

**Files:** migrations `workflow_due`, store/workflow and pairs,
API/{jobs,write,timers}, server/worker.

**Interfaces — Produces:** workflow_due(envelope_id, kind, subject, generation,
occurrence, due_at, retry_at), key first three, index next eligible time plus
envelope and key. `DueKey`, `DueRow`, `replace_due`, `take_due`,
`scan_due(cursor,limit)`, `run_due`, `repair_due`, `WorkflowHandler`.

- [ ] `lost_lease` races claims and commit acknowledgement. `repair_pages`
  covers exhaustion, backoff, startup, early claims, both clock jumps and
  fair progress past failures. `purged_due` checks purge, sweep and stale jobs.
- [ ] Compare full key and fresh time under lock. Allocate generations from
  a monotonic counter per envelope. Advance only affected keys. Enqueue
  atomically. Register startup and minute repair, audit permanent failure
  once and expose a sender-only failure code. Record D-0251.
- [ ] `cargo test -p signxline-api --test workflow_timers`, `make lint`.

### Task 4a: Expiry as a transition (950)

**Files:** core/{workflow,envelope}, API/{timers,write,views,download,complete},
signing/{session,open,download,access,values,adoption,deliver}, store signing pairs.

**Interfaces — Produces:** `Expiry` (Absent, Live, Due, Sealing),
`expiry_at(policy,state,now)`, `expire_if_due(target)`, `require_live(grant,now)`.

- [ ] `deadline_wins` races finish, void and reads at equality with no worker.
  `sealing_wins` delays completion beyond expiry after an earlier finish.
  `stale_grants` denies all tokens and staged writes after expiry.
- [ ] At the locked decision point re-read time, commit the system void
  separately and refuse the original action (S or existing invalid grant).
  Check direct session writes too. Allow terminal notices and sealed downloads.
  Cancel expiry when the last actor finishes. Preserve ENVELOPE_CANNOT_VOID_INVALID_STATE.
- [ ] `cargo test -p signxline-signing --test expiry_gate`, `make lint`.

### Task 4b: Reminder and warning delivery (1150)

**Files:** migrations `notice`, store/{workflow,signing} and pairs,
core/mail, API/{notices,timers,write,mails}, signing/deliver, mail/{message,templates}.

**Interfaces — Produces:** notice_cursor(envelope_id, recipient_guid, activated_at,
next_index, warned_at, address_version), key first two. Add nullable generation,
occurrence and address_version to email_outbox. `NoticeCursor`, `NoticeKind`
(Reminder, Warning), `next_notice(cursor,policy,now)`, `advance_notice`,
`queue_notice`, `notice_applies`.

- [ ] `zero_and_late` checks one-shot, invitation as occurrence zero,
  warning with late invitation and forward coalescing. `old_address` races
  correction against SMTP. `no_echo` checks warning precedence, no embedded
  or CC reminders and one audit disposition per occurrence.
- [ ] Advance cursor with outbox insert, preserve cadence across resend and
  invalidate stale queued messages on replacement. Recheck before SMTP and
  redeem through the invitation challenge. Never retry a settled occurrence.
- [ ] `cargo test -p signxline-signing --test notice_delivery`, `make lint`.

### Task 4c: Enable notifications and default expiry (900)

**Files:** server/config, API/{config,notices,envelopes,write,recipients}, examples/dev.yaml.

**Interfaces — Produces:** `NotificationInput`, `EffectiveNotification`
(defaults, delay, frequency, lifetime, warning), `resolve_notification`,
`get_notification`, `put_notification`, `start_clocks`.

- [ ] `default_snapshot` checks 120 days, disabled installation, legacy
  sends and default precedence. `notice_bounds` checks I for ranges and
  U for smart fields. `replace_policy` skips elapsed reminders, expires on
  shortening and refuses extension at equality.
- [ ] Enable §4 inline and dedicated routes. Persist intent defaults once.
  Start clocks at dispatch, re-evaluate active actors after every correction,
  including a return to waiting. Reject sealed/terminal edits (S). Record D-0252.
- [ ] `cargo test -p signxline-api --test notification_policy`, `make lint`.

### Task 5a: Workflow resources behind refusal (1050)

**Files:** API/{workflow,envelopes,recipients,documents,tabs,custom_fields,write,views},
core/workflow.

**Interfaces — Produces:** `WorkflowInput`, `StepInput`, `DelayRule`
(Duration, Instant), `parse_rule`, `validate_graph`, `check_edit`,
`read_definition`, `replace_definition`, `delete_definition`,
`create_step`, `get_step`, `put_step`, `delete_step`.

- [ ] `rule_dates` covers §5 formats, overflow, 30 days and past absolute
  gates. `dangling_subset` checks RECIPIENT_UPDATE_FAILED with no partial
  rule break. `freeze_structure` checks W on prohibited changes and
  RECIPIENT_NOT_IN_SEQUENCE on future views.
- [ ] Validate resulting graph against actual acting orders, stable IDs and
  mutable phase. Use I for malformed rules and N for missing resources.
  Centralize correction, bin, restore and resend checks. Keep routes closed.
- [ ] `cargo test -p signxline-api --lib workflow::`, `make lint`.

### Task 5b: Enable manual holds (1050)

**Files:** API/{workflow,envelopes,list,write,views,connect,timers}, core/{workflow,envelope,mail}.

**Interfaces — Produces:** `Hold` (Initial, Order(step_id)),
`arm_send`, `dispatch_if_ready`, `resume_current`, `reset_intent`.

- [ ] `eg032_033` checks sent, paused, summary and one invitation on
  combined resume/resend. `first_pause` distinguishes intent from dispatch
  for expiry. `resume_conflict` races two callers against the same step.
  `bin_armed` voids and restore never rearms.
- [ ] Enable definition and step CRUD for manual gates and envelope PUT.
  Compare the observed hold on retry. Reject unrelated resumes (W).
  Consume resend as part of resume. Clear intent via a dedicated draft reset,
  since move_to rejects Draft. Keep expiry on order holds. On loss of sender
  membership at release, persist a blocked step and repair wakeup as in 5d.
  Test `disabled_at_finish` keeps the completed action and denies release.
- [ ] `cargo test -p signxline-api --test manual_workflow`, `make lint`.

### Task 5c: Enable scheduled dispatch (900)

**Files:** API/{workflow,envelopes,timers,write,connect}, core/workflow.

**Interfaces — Produces:** `Schedule` (rule, status, resume_date),
`get_schedule`, `put_schedule`, `delete_schedule`, `schedule_ready`.

- [ ] `eg035` covers date variants, sent once, zero grants until dispatch.
  `two_constraints` tests both clearing orders and replacement after readiness.
  `cancel_race` covers whole reset, new intent, stale claims, sender loss
  and forbidden countdown DELETE (W).
- [ ] Revalidate horizon at intent (I), persist one deadline, reset readiness
  on retime. Atomically claim dispatch after rechecking sender. On permanent
  pre-dispatch loss restore draft and notify. Refuse bulkListId. Record D-0253.
- [ ] `cargo test -p signxline-api --test scheduled_send`, `make lint`.

### Task 5d: Enable delayed orders (850)

**Files:** API/{workflow,timers,write}, core/workflow.

**Interfaces — Produces:** `DelayState` (Pending, Started, Completed),
`get_delay`, `put_delay`, `delete_delay`, `start_delay`, `release_due_order`.

- [ ] `eg036` checks duration variants and last parallel finish anchor.
  `delay_retime` races replacement and old job, checks past instant,
  future deletion and W during countdown. `held_expiry` voids at equality.
- [ ] Start on entry including first order. Invalidate on decline or void.
  Check membership for synchronous releases too. If disabled after dispatch,
  persist a blocked step with a repair wakeup, retain expiry and allow admin void.
  Record D-0254.
- [ ] `cargo test -p signxline-api --test delayed_order`, `make lint`.

### Task 6a: Bind conditional filters (1000)

**Files:** core/conditions, API/{workflow,workflow/conditions,prepare,recipients,tabs}.

**Interfaces — Produces:** `OptionKey` (rule_order, label), `BoundFilter`
(placed_id, recipient, predicate), `Predicate` (Equals, Selected, Filled,
Greater, GreaterEqual, Less, LessEqual), `bind_filters`, `choose(answers,rules) -> Option<OptionKey>`.

- [ ] `alias_binding` accepts a unique label and rejects conflicts,
  ambiguous anchors, wrong types and cycles. `target_order` checks AND,
  ties, repeated labels across rules, decimal bounds and missing versus false.
  `group_limits` checks §5.3 maxima, duplicates and unsupported credentials.
- [ ] Bind after placement to earlier unconditional answers. Validate all
  options (I/U). Preserve roleName in workflow definition by GUID. Keep
  ordinary recipient validation strict.
- [ ] `cargo test -p signxline-api --lib workflow::conditions::`, `make lint`.

### Task 6b: Trial and skip projections (950)

**Files:** API/{complete,prepare,write,connect,signed_tabs}, core/{mail,workflow}.

**Interfaces — Produces:** `Outcome` (Chosen, Skip, SafetyHold),
`trial_outcomes`, `project_outcome`, `participants`, `minimum_budget`.

- [ ] `last_option_fails` rejects P and discards earlier trials.
  `skip_evidence` inspects PDFs, recipient facts, Connect, mail and
  download_link rows. `sole_signer_miss` preserves a voidable safety hold.
- [ ] Trial each completing outcome serially against identical versions.
  Recompute derived values, exclude skipped fields from rendering, retain
  frozen access. Suppress unresolved and skipped identities everywhere
  outside management. Never simulate the safety hold as a successful signature.
- [ ] `cargo test -p signxline-api --test conditional_trial`, `make lint`.

### Task 6c: Enable conditional routing (1050)

**Files:** signing/{finish,content}, API/{workflow,write,recipients,envelopes,timers},
core/{workflow,mail}, mail/templates.

**Interfaces — Produces:** `FinalAnswers`, `answers_at_entry`,
`bind_winner`, `settle_miss`, MailKind::NoMatch.

- [ ] `eg034` checks both answers and missing placeholder address.
  `parallel_answer` makes a different actor finish last and checks durable
  answers plus the current submission. `miss_with_peer` retains the order
  delay. `last_skip` loses the completion job and recovers exactly once.
- [ ] Enable one conditional email slot. Combine committed answers with the
  current action before routing and replay. Persist winner before delay,
  reject bound corrections (W), notify sender once on miss, traverse empty
  orders in the same decision. Record D-0255.
- [ ] `cargo test -p signxline-signing --test conditional_route`, `make lint`.

### Task 7a: Host facts and evidence (1000)

**Files:** migrations `hosted`, store/{workflow,signing} and pairs,
API/{recipients,complete}, certificate/{model,page,wording}.

**Interfaces — Produces:** hosted_signer(envelope_id, recipient_guid,
host_user_id, host_name, host_email, generation, handed_at, accepted_at),
key first two. signing_session.role default ordinary, host_generation nullable.
`HostedSigner`, `SessionRole` (Ordinary, Host, Guest), `match_host`,
`load_host`, `save_host`, `HostEvidence`, `host_facts`.

- [ ] `exact_member` rejects inactive and inexact profiles uniformly (I),
  checks length and INVALID_EMAIL_ADDRESS_FOR_RECIPIENT. `host_trial`
  reserves handoff facts and verifies final certificate, guest-only signature
  and disclosure hash with empty guest address.
- [ ] Keep guest on recipient, separate host evidence. Never substitute
  host email in a guest field. Keep hosted input refused.
- [ ] `cargo test -p signxline-api --test hosted_facts`, `make lint`.

### Task 7b: One-use handoff (1200)

**Files:** signing/{routes,open,session,state,access,content,finish,values,adoption},
store signing pairs, API/{write,views}.

**Interfaces — Produces:** Step::{HostPresence,GuestIdentity,Returned},
`handoff`, `confirm_guest`, `require_guest`, `end_visit`,
`rotate_host_generation`. POST handoff, confirm and end under
`/signing/api/sessions/{id}`.

- [ ] `one_guest` races handoffs, swaps secrets and tries direct reads.
  `guest_steps` requires confirmation, code, consent and Continue in order.
  `lost_host` denies after profile change, Later or resend.
- [ ] Consume host authority with secret rotation. Bind generation on every
  access, including direct writes. Reject wrong steps with signing WrongStep.
  Provide no own-copy cookie. Keep issuance closed.
- [ ] `cargo test -p signxline-signing --test handoff`, `make lint`.

### Task 7c: Host and guest screens (800)

**Files:** UI/{api.ts,session.ts,App.vue,strings.ts,screens/Host.vue,
screens/Guest.vue,Hosted.test.ts}.

**Interfaces — Produces:** `HostedStep`, `handoff()`, `confirmGuest()`,
`endVisit()`, `clearVisit()`.

- [ ] `host has no preview` checks rendered DOM and requests.
  `guest returns cleanly` checks reload, history restoration, Later,
  decline, stale responses, failure and neutral completion.
- [ ] Render by server role. Discard previous state and pending results
  on rotation. Clear document and adoption data on exit. No new API errors.
- [ ] `(cd apps/signing-ui && npx vitest run src/Hosted.test.ts)`, `make lint`.

### Task 7d: Enable hosted recipients (1200)

**Files:** API/{recipients,envelopes,views,write,complete,timers}, core/mail, store signing pairs,
signing/{open,deliver,session}, mail/templates.

**Interfaces — Produces:** `InPersonInput`, `host_view`, `host_challenge`,
`host_destination(kind,slot)`, `cancel_host_invite`.

- [ ] `eg039` checks recipient CRUD, optional ID, ping and host handoff.
  `view_vs_mail` exercises both sides of 60 seconds and revoked challenges.
  `guest_mail` checks absent/shared address, host notices, visibility and expiry.
  `correct_host` rejects changes after handoff and stale views.
- [ ] Enable §6. Use generation-scoped one-use views, I on ambiguity and
  RECIPIENT_NOT_IN_SEQUENCE before release. Cancel pending invitations
  atomically. Hash the actual destination on insert and recheck in mail_place
  and invited_recipients. Send completion only to addressed guests. Record D-0256.
- [ ] `cargo test -p signxline-signing --test hosted_route`, `make lint`.

### Task 8a: Enable private lists (1100)

**Files:** migrations `bulk_list`, store/bulk and pairs, store/lib,
API/{bulk,guard,json}.

**Interfaces — Produces:** bulk_list(id PK, account_id, owner_id, revision,
name, copies), index account/owner/id. Append-only bulk_audit(account_id,
owner_id, object_id, action, at). `BulkList`, `BulkCopy`, `CopyRecipient`,
`BulkTx::{lists,list,insert_list,replace_list,remove_list,audit_bulk}`,
`get_lists`, `post_list`, `get_list`, `put_list`, `delete_list`.

- [ ] `list_privacy` checks owner isolation even from admins, replacement,
  delete summaries and audit. `list_limits` checks 4 MiB raw bytes, 1000
  copies with two recipients each, excess, duplicate and invalid email.
- [ ] Enable CRUD only. Redact Debug. Use REQUEST_TOO_LARGE (413),
  BULK_SEND_MAX_COPIES_EXCEEDED, BULK_SEND_RECIPIENT_IDS_MUST_BE_UNIQUE,
  BULK_SEND_EMAIL_ADDRESS_NOT_VALID and BULK_SEND_LIST_NOT_FOUND.
- [ ] `cargo test -p signxline-api --test bulk_lists`, `make lint`.

### Task 8b: Draft mapping and validation (1200)

**Files:** migrations `recipient_role`, store/envelopes and pairs mod,
API/{bulk,recipients,custom_fields,envelopes,tabs,prepare}.

**Interfaces — Produces:** recipient.role_name nullable text,
recipient.bulk_placeholder boolean default false. `RecipientKey` (Role, Id),
`CopyPlan`, `ValidationDetail` (ordinal, code, field), `map_copy`,
`validate_batch`, `test_bulk`, `require_ordinary_send`.

- [ ] `role_or_id` covers case folding, reversed IDs, duplicate roles,
  mixed keys and enclosing CC type. `draft_link` denies ordinary and
  scheduled send with unresolved or linked recipients. `mapping_errors`
  checks indexed errors, custom fields, text labels and unsupported combinations.
- [ ] Persist roleName for every draft, including earlier eg034 inputs
  via definition fallback. Allow missing names or addresses only for marked
  bulk roles. Never turn a placeholder into a sendable address by removing
  mailingListId. Validate the §8 exclusions, unique mapping and overlays
  without trial or reservation. Use BULK_SEND_ENVELOPE_NOT_FOUND,
  BULK_SEND_ENVELOPE_NOT_IN_SENDABLE_STATE,
  BULK_SEND_ENVELOPE_LIST_CONTAINS_NO_COPIES,
  BULK_SEND_RECIPIENT_ID_DOES_NOT_EXIST_IN_ENVELOPE and
  BULK_SEND_TAB_LABEL_DOES_NOT_EXIST_IN_ENVELOPE. Keep Test closed until
  quota checks exist.
- [ ] `cargo test -p signxline-api --test bulk_mapping`, `make lint`.

### Task 8c: Admission and pins (1300)

**Files:** migrations `bulk_batch`, store/bulk and pairs, API/{bulk,jobs}. Changes to
private helper tests belong in API/bulk alongside the admission transaction.

**Interfaces — Produces:** bulk_batch(id PK, account_id, owner_id, list_id,
list_revision, source_id, source_version, name, submitted_at, snapshot nullable),
bulk_document(batch_id, document_id, blob_id unique), key first two,
bulk_copy(batch_id, ordinal, child_id unique, state, error_code, retry_at),
key first two, index state/retry_at/batch_id/ordinal. bulk_quota(account_id PK,
queued). `BatchSnapshot`, `CopyRow`, `stage_documents`, `lock_quota`,
`reserve_batch`, `discard_stage`, `release_pins`.

- [ ] `two_full_batches` races 1000 + 1000 + 1, checks exactly the admitted
  count and test-only quota read. `source_purge` deletes source and list
  after admission, checks independent encrypted bytes. `staging_failure`
  races revision and purge, checks rollback, sweep and uncertain commit.
- [ ] Enable Test with canBeSent and both detail arrays. Use
  BULK_SEND_ACCOUNT_HAS_TOO_MANY_QUEUED_ENVELOPES. Stage once outside
  locks. Revalidate owner, revisions and quota inside admission. Preallocate
  IDs and enqueue atomically. Never delete staged bytes after an ambiguous
  commit until metadata absence is confirmed. Keep Send closed.
- [ ] `cargo test -p signxline-api --lib bulk::admission::`, `cargo test -p signxline-api --test bulk_admission`, `make lint`.

### Task 8d: One ordinal per job (1250)

**Files:** API/{bulk,envelopes,write,prepare,jobs,timers}, store/bulk and
pairs, server/worker.

**Interfaces — Produces:** `CopyState` (Queued, Sent, Failed),
`BulkHandler`, `clone_child`, `run_copy`, `settle_copy`, `repair_copies`,
`commit_new_in_tx`.

- [ ] `lost_copy_ack` checks one child, audit, link set and quota decrement
  across lost leases. `mixed_results` injects P, rights loss and transient
  blob faults. `independent_children` checks fresh GUIDs, mapped visibility,
  clocks, sealed bytes, pin release and unchanged siblings after correction.
- [ ] Recheck owner and queued ordinal on commit. Strip list linkage,
  remap IDs and prepare independent bytes. Share ordinary send transaction
  with terminal state, quota decrement and final snapshot cleanup. Back off
  transient errors, sanitize permanent codes. Include copies in minute repair.
- [ ] `cargo test -p signxline-api --test bulk_worker`, `make lint`.

### Task 8e: Enable submission and reporting (800)

**Files:** API/bulk, store/bulk and pairs.

**Interfaces — Produces:** `BatchStatus` (queued, sent, failed, bulkErrors),
`send_bulk`, `get_batch`, `get_batch_envelopes`, `page_children`.

- [ ] `eg031` checks list, source, custom_fields POST, batch response
  and immediate status. `stable_counts` checks separate POSTs, decline,
  void, ordinal pagination, foreign N and unsupported filters U.
- [ ] Enable Send and both GETs. Count states from one snapshot and apply
  account, owner and child access before paging. Return queued totals at
  admission. Record D-0258.
- [ ] `cargo test -p signxline-api --test bulk_report`, `make lint`.

### Task 9a: Interactions and recovery (1100)

**Files:** `crates/signxline-signing/tests/{workflow_pairs.rs,common/mod.rs}`,
`docs/compat/{matrix,decisions}.md`.

**Interfaces — Produces:** test `WorkflowCase` (initial state, ordered actions,
claims, expected effects), `run_case`, `assert_effects`. No new public errors.

- [ ] `every_pair` covers each §9 row in both action orders.
  `restart_boundary` injects rollback, post-commit loss, lease expiry,
  clock jumps and a lost sealing job. `denied_release` checks sender loss,
  restoration, admin void and active expiry. `no_hidden_markers` checks
  session through completed mail, actual cached bytes and Connect retries.
- [ ] Compare ordered recipient and envelope events, exact audit head,
  independent files, bounded claims and zero stale grants. Record D-0259.
- [ ] `cargo test -p signxline-signing --test workflow_pairs`, `make lint`.

### Task 9b: Client checks (900)

**Files:** clients/{lib/scenarios.mjs,lib/workflow.mjs,lib/workflow.test.mjs,
lib/driver.mjs,run.mjs}.

**Interfaces — Produces:** `workflowCases`, `prepareWorkflow`,
`checkWorkflow`, `workflowResults`. No public errors.

- [ ] `workflow_sequences` checks 032 before 033 and both branches of
  034. `workflow_observations` rejects a success response with incorrect
  invitations, state, access sets or batch counts. `missing_client` reports
  missing paths and blocked execution separately.
- [ ] Add opt-in checks with §11 inputs, captured mail, plain API reads
  and controlled signer actions. Verify future schedule and delay via
  persisted state. Exercise due transitions with injected clocks in Rust.
  Keep drivers disabled until registered.
- [ ] `node --test tests/conformance/lib/workflow.test.mjs`, `make lint`.

### Task 9c: Node and Python (950)

**Files:** clients/{node/driver.js,python/driver.py,lib/workflow.mjs,
lib/workflow_np.test.mjs,lib/source.mjs}.

**Interfaces — Produces:** `runWorkflow` and `run_workflow` driver adapters.
No public errors.

- [ ] `node_inputs` checks omitted placeholder, numeric exclusions, form
  date and role case. `python_inputs` checks CC discriminator, offsets
  and recipientId on the host view.
- [ ] Register each unchanged client example through the pinned harness.
  Keep example-only unconfirmed variants explicitly blocked.
- [ ] `node --test tests/conformance/lib/workflow_np.test.mjs`, `make lint`.

### Task 9d: Java, C# and release (1150)

**Files:** clients/{java/driver/Driver.java,csharp/Driver/Driver.cs,
lib/workflow.mjs,lib/workflow_jc.test.mjs,lib/source.mjs},
`.github/workflows/conformance.yml`, CHANGELOG.md, docs/server-release.md,
docs/compat/matrix.md.

**Interfaces — Produces:** `runWorkflow`, `RunWorkflow` driver adapters,
`requireWorkflowCoverage`. No public errors.

- [ ] `java_inputs` checks controller paths, UTC seconds and delay format.
  `csharp_inputs` checks repeated role labels, TimeSpan and US date.
  `coverage_32` rejects fixture-only, skipped or missing client results.
- [ ] Enable all scenarios in CI. Record commit, path and actual result
  for each client, plus direct notification coverage separately. Require
  all 32 before release. Document downtime, expiry defaults, clock sync,
  mail uncertainty, limits and unsupported combinations.
- [ ] `node --test tests/conformance/lib/workflow_jc.test.mjs`, `make lint`.
