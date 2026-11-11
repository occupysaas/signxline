# Contributing to signxline

Thanks for your interest in signxline. This guide covers how to propose
changes and what every contribution must agree to.

## Before you start

1. **Read [`CLEAN_ROOM.md`](CLEAN_ROOM.md).** signxline is a clean-room,
   DocuSign-compatible implementation. Every contribution must follow that
   policy, and the pull request template asks you to confirm it.
2. **Agree on the work first.** Open an issue, or ask the maintainer, before
   starting anything substantial, so effort isn't spent on changes that
   can't be merged. Reviews may take a while.

## Prerequisites

- **Rust**, installed with [rustup](https://rustup.rs). The version is
  pinned in `rust-toolchain.toml`, and rustup installs it on first use.
- **cargo-deny**, for the licence and advisory checks:
  `cargo install --locked cargo-deny`.
- **Docker**, for the PostgreSQL tests (`make test-pg`).
- **make**.

## Commands

| Command | What it does |
|---------|--------------|
| `make dev` | Runs the server with `examples/dev.yaml` |
| `make test` | Runs all tests; PostgreSQL tests are skipped |
| `make test-pg` | Runs all tests against a throwaway `postgres:15` container |
| `make lint` | `cargo fmt --check` and `cargo clippy` with warnings as errors |
| `make deny` | `cargo deny check` (licences, advisories, sources) |

Test suites that run for more than a few minutes follow the etiquette in
[`AGENTS.md`](AGENTS.md).

## How work is planned and built

signxline is built with AI coding agents, following a roadmap Claude
created:
[`docs/superpowers/specs/2026-11-06-signxline-roadmap-design.md`](docs/superpowers/specs/2026-11-06-signxline-roadmap-design.md).
Section 7 of the roadmap splits the project into sub-projects, which are
broken down further into numbered plans. Specs and plans that already exist
are under `docs/superpowers/specs/` and `docs/superpowers/plans/`. Check them
before starting, and pick up the next unfinished item rather than starting a
new one.

### 1. Set up Claude Code with the Superpowers plugin

Install [Claude Code](https://claude.com/claude-code), then install the
Superpowers plugin, which provides the brainstorming and planning skills:

```
/plugin install superpowers@claude-plugins-official
```

### 2. Write a spec and an implementation plan for each roadmap item

For each item, in roadmap order:

1. **Spec:** run the brainstorming skill (`superpowers:brainstorming`) to
   produce a design spec in `docs/superpowers/specs/`.
2. **Implementation plan:** turn the reviewed spec into a step-by-step plan
   in `docs/superpowers/plans/` using the writing-plans skill
   (`superpowers:writing-plans`).

Follow the existing naming pattern (`YYYY-MM-DD-signxline-<topic>.md`).

### 3. Review each spec and plan with a stronger model

Review every spec and every implementation plan before moving to the next
step. Use a strong model such as Opus, Fable or Astra at **medium effort or
higher**. Address the review findings and commit the result before
continuing.

### 4. Implement the reviewed plan

Implement the reviewed plan with Sol or Opus, for example using
`superpowers:subagent-driven-development` or `superpowers:executing-plans`.

### 5. Review the implementation

Either option is fine:

- **Review it now** with a different or stronger model than the one that
  wrote the code. A second model brings a different perspective.
- **Finish the implementation and open the pull request.** A stronger model
  can review it later, before it is merged.

## Workflow

Contributors work from a fork. Nobody pushes directly to this repository.

1. Fork the repository and create a branch from `main`.
2. Make your change. Keep each pull request focused on one thing.
3. Run `make lint`, `make deny` and `make test` (and `make test-pg` when
   you touch storage), plus the relevant spike tests (see
   `spikes/README.md`), and note the commands and results in the pull
   request.
4. Sign off every commit (see below).
5. Open a pull request against `main` and complete the template, including
   the clean-room checklist.

## Licence and sign-off (DCO)

signxline is licensed under the [Apache License 2.0](LICENSE). Under section 5
of that licence, any contribution you submit is licensed under the same
terms.

Every commit must also carry a `Signed-off-by` line certifying the
[Developer Certificate of Origin 1.1](https://developercertificate.org/):
that you wrote the change, or otherwise have the right to submit it under
the project's licence. Add it with `-s`:

```bash
git commit -s -m "your message"
```

which appends:

```
Signed-off-by: Your Name <you@example.com>
```

Use your real name and an email address you control. Pull requests with
unsigned commits will not be merged. To sign off commits you've already made,
run `git rebase --signoff main`.

## Dependencies

New dependencies must use one of the licences listed under "Provenance" in
`CLEAN_ROOM.md`. Copyleft code never links into signxline binaries.
