# Plan 1.8 — Conformance and release

Issue: [#10](https://github.com/occupysaas/signxline/issues/10)

## Track and dependencies

- **Track:** R — Release
- **Needs:** [Plan 1.1](plan-1.1-foundation.md), [Plan 1.2](plan-1.2-oauth-accounts.md), [Plan 1.3](plan-1.3-contract-envelopes.md), [Plan 1.4a](plan-1.4a-pdf-library.md), [Plan 1.4b](plan-1.4b-pdf-server.md), [Plan 1.5](plan-1.5-signing-experience.md), [Plan 1.6](plan-1.6-completion-evidence.md), [Plan 1.7](plan-1.7-connect-conversion.md)
- **Sources:** [breakdown §2, Plan 1.8](../superpowers/specs/2026-11-06-signxline-breakdown-estimates.md#2-sub-project-1-core-api-server); [sub-project 1 design](../superpowers/specs/2026-11-06-signxline-sp1-core-api-design.md), §15.2

## Scope

Restated from the sources above. If anything here seems to need more, raise it under "Decisions needed" rather than widening the plan.

- Harnesses that run the `code-examples-*` scenarios in Node, Python, Java and C# against signxline, by configuration only (roadmap §7.1 lists the scenarios).
- The compatibility matrix (`docs/compat/matrix.md`).
- A review of `docs/compat/decisions.md`.
- The release build and Docker image.
- *Done when:* the scenarios in roadmap §7.1 pass unmodified under all four languages, and the sealed PDFs validate in an independent PAdES validator.

## Out of scope

- Patching example source. Dropping a scenario or a language needs a `decisions.md` entry and the maintainer's sign-off (roadmap §9.1).
- PHP and Ruby smoke tests (Plan 2.6).
- Anything learned from a DocuSign account, web app, signing page or email. Sources are the public documentation, the published specs and the MIT-licensed SDKs and examples only; see [CLEAN_ROOM.md](../../CLEAN_ROOM.md).

## Code areas

Likely to touch:

- a conformance harness directory per language
- `docs/compat/`
- release workflow and `Dockerfile`
- Prior work: `spikes/sdkstub`.

## When Plan 1.4b merges

- `scripts/test-image.sh` can't check the render worker's limits yet. Once the
  image has `signxline render-worker`, it checks them by itself: a hostile PDF
  must be refused with `PDF_VALIDATION_FAILED` (Plan 1.4b spec, error table).
  Then remove the option `--allow-unchecked worker-limits` from the script and
  from whatever calls it, and confirm in the server's log or metrics that a limit
  of the worker stopped the file, not the PDF library before it.

## Decisions needed

- Publishing crates or images waits on the maintainer's trademark search (roadmap §9.1).

## Decision IDs

New entries in [`docs/compat/decisions.md`](../compat/decisions.md) from this item use D-0180 to D-0189. See [Decision IDs](README.md#decision-ids).

## How to start

1. Claim the issue (see [Claiming](README.md#claiming)).
2. Spec: `docs/superpowers/specs/YYYY-MM-DD-signxline-plan-1.8-conformance-release-design.md`
3. Plan: `docs/superpowers/plans/YYYY-MM-DD-signxline-plan-1.8-conformance-release.md`
4. Branch on your fork: `plan-1.8-conformance-release`. The pull request says `Closes #10`.
