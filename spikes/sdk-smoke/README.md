# SDK smoke kit (Plan 1.2, Task 17; Plan 1.3, Task 14; Plan 1.4b, Task 13)

A hand-run check that DocuSign's official SDKs, used as test clients, can
get a token from signxline, read `/oauth/userinfo` with it, work with an
envelope and with its tabs, form data and page images, and that a plain HTTP
client can complete signxline's authorization code flow. It is the "SDK
smoke" item of the Plan 1.2 spec (§11), of the Plan 1.3 spec (§10) and of the
Plan 1.4b spec (§14).

## What it checks, and why

- **JWT grant and userinfo, per SDK.** For Node (`docusign-esign` 8.5.0),
  Python (`docusign-esign` 5.4.0), Java (`docusign-esign-java` 6.4.0) and
  C# (`DocuSign.eSign.dll` 8.5.0), a small client program of our own asks
  the SDK for a JWT user token (scopes `signature impersonation`, user A,
  the integration key as client ID, this run's RSA private key) and then
  calls the SDK's userinfo method with that token. It passes when userinfo
  names user A (`sub`) and lists the seeded account. These are the same
  SDK versions Spike D used (`docs/superpowers/spikes/2026-11-06-spike-d-sdk-hosts.md`).
  DocuSign's example suites are not run.
- **Envelope calls, per SDK (Plan 1.3).** With that token each client creates
  a draft with a one-page PDF made in the program, one signer and one custom
  field, sends it, gets it, lists the status changes of the last hour, lists
  the envelope's recipients, documents and custom fields, moves it to the
  recycle bin and moves it back to `sentitems`. It checks each answer: the
  statuses, the signer, the document and the field it sent, that the list
  leaves the envelope out while it is in the bin and `folder_ids=recyclebin`
  shows it, and that it comes back `voided`, as D-0004 decides for an envelope
  in process. Nothing is mailed. For Node, Python and Java this is part of the
  one `PASS`.
- **Tabs and pages, per SDK (Plan 1.4b).** After those calls pass, each
  client creates a second envelope, sent at create (`status` `sent`), with a
  one-page PDF made in the program whose page shows the text `/sn1/` in
  Helvetica, and one signer holding a fixed `signHereTabs` entry, an anchor
  `signHereTabs` entry (`anchorString` `/sn1/`) and a `textTabs` entry with a
  value. It lists the recipients with `include_tabs` and checks that the
  signer holds two signHere tabs and one text tab; reads the signer's tabs
  (`listTabs`) and checks that the anchor tab has a page number and a
  position; reads the envelope's form data (`getFormData`, conformance
  scenario 9) and checks that it holds the text tab's value; and fetches page
  1's image (`getDocumentPageImage`) and checks its PNG signature. A failed
  step ends the client's line with `FAIL <step>`, as the steps before do. For
  Node, Python and Java this is part of the one `PASS`; for C# it is part of
  the `SMOKE csharp-envelopes` line, with the code flow's token.
- **C# and D-0007.** Spike D recorded that the C# SDK 8.5.0 labels its
  RS256 signature with the `alg` value
  `http://www.w3.org/2001/04/xmldsig-more#rsa-sha256`. Since Plan 1.8
  signxline takes this as another name for `RS256` (D-0007), so the C# grant
  must pass like the others: `SMOKE csharp PASS`. A refusal fails the run.
  The envelope calls have a line of their own, `SMOKE csharp-envelopes`, and
  don't use the grant's token: `run.sh` first runs the plain-HTTP code flow
  for user A (`run-codeflow.sh handoff`), and the client sets that access
  token as the bearer header. The tab and page calls of Plan 1.4b are part of
  that line.
- **Consent (D-0008).** The JWT grant needs the user's consent to cover
  `impersonation`. The seed records both users' consent to
  `signature impersonation` for the integration key.
- **Authorization code flow.** `codeflow/codeflow.py` (Python standard
  library only) runs the browser flow with PKCE S256 for user A (password
  only) and for user B (password, then an RFC 6238 TOTP code computed from
  B's per-run secret): `/oauth/auth`, the login form, the TOTP form, the
  consent form if shown, the code taken from the redirect's `Location`
  (never followed) with its `state` checked, the code exchange with the
  client authenticated by HTTP Basic, a refresh, and userinfo with the new
  access token.
- **Host names and TLS (D-0001).** The SDKs talk to
  `account-d.docusign.com` and `demo.docusign.net`. Those names, and a CA
  that vouches for them, exist only inside the kit's containers: the
  signxline container answers for both names through network aliases on
  an internal network, and its certificate comes from
  `signxline dev certs --name account-d.docusign.com --name demo.docusign.net`,
  run inside that container on every run. signxline is configured with
  `hosts.oauth: [account-d.docusign.com]` and `hosts.rest: [demo.docusign.net]`,
  so the assertions' `aud` is the OAuth host.

## Isolation

The kit's network, `signxline-smoke-net`, is created per run with
`docker network create --internal`: nothing on it has a route off it.
Before any SDK call, every runner checks that both names resolve to a
private address on that network (the same address), and that
`https://example.com` cannot be reached; if either check fails it stops.
No request can reach a DocuSign host. Nothing touches the host's
`/etc/hosts` or trust store: each runner trusts the per-run CA only inside
its own throwaway container, the way Spike D found works for that runtime:

| Runner | How it trusts the per-run CA |
|---|---|
| Node | `NODE_EXTRA_CA_CERTS` |
| Python | the CA appended to certifi's bundle (the SDK reads certifi) |
| Java | a PKCS12 truststore passed with `-Djavax.net.ssl.trustStore` |
| C# | the container's system store (`update-ca-certificates`) |
| code flow | `ssl.create_default_context(cafile=...)`: that CA only |

## Secrets and certificates

Everything secret is made per run inside the containers, into the Docker
volume `signxline-smoke-state` (the C# runner's access token into
`signxline-smoke-handoff`), and removed with it (`docker volume rm`) at
the end of every run, also a failed one: the master key, the configuration, the
SQLite database, the CA with its key and the server certificate, the JWT
RSA key pair, both users' passwords, user B's TOTP secret and the client
secret. The JWT private key is made by a one-shot `setup` container with no
network (`openssl genrsa` in the python image, PKCS#1 as Spike D used); signxline
gets only its public half (`integration-key rsa add`). Nothing generated is
written into the repository. The clients and the set-up print no key,
password, TOTP code, secret, code or token; the kit does not check its logs
for them itself, so after a run check by hand, for example
`grep -l -E 'eyJ[A-Za-z0-9_-]{10,}|BEGIN RSA PRIVATE|BEGIN PRIVATE|otpauth://|client_secret=' "$SMOKE_LOGS"/*.log`
(no output expected). Each runner mounts the whole state volume read-only;
it is a throwaway test client on the internal network. Only the container
that gets the C# runner's token can write the handoff volume; the C# runner
mounts it read-only and the others do not mount it.

## Prerequisites

- The plain Docker CLI (`docker build`, `run`, `exec`, `logs`, `network`,
  `volume`); Compose is not needed. Set `DOCKER` to use another command
  with the same interface.
- The signxline debug binary, built on the host first:
  `cargo build -p signxline`. It is mounted read-only into the server
  container (`maven:3-eclipse-temurin-17`, Ubuntu-based; its glibc must be at
  least the one the binary needs, 2.38 for the build tested; `server.log`
  prints it, 2.43 on 2026-12-16). Set
  `SIGNXLINE_BIN` if the binary is elsewhere.
- The internet, for building the runner images and pulling the base images
  only (npm, PyPI, Maven Central, NuGet, the two registries). `run.sh` pulls
  every image before the run starts; the runs themselves are offline.
- The plain Docker CLI; Compose is not needed. Plan 1.2's Task 17 asked for
  a compose file reusing Spike D's images; the machine it was built on has
  no Compose, so the kit uses `docker network create --internal`,
  `docker volume create` and `docker run` instead, with its own small
  Dockerfiles that install only the SDK. Tested with Docker 29.1. Older
  Docker versions may forward DNS queries from an internal network to the
  host's resolvers; the isolation check still requires that no host and no
  literal address (1.1.1.1) off the network is reachable.

Images used: `docker.io/library/node:22`, `docker.io/library/python:3.12`,
`docker.io/library/maven:3-eclipse-temurin-17`,
`mcr.microsoft.com/dotnet/sdk:8.0`.

## How to run

```bash
cargo build -p signxline
bash spikes/sdk-smoke/run.sh                 # all: node python java csharp codeflow
bash spikes/sdk-smoke/run.sh node codeflow   # some only (never a full result)
```

`run.sh` builds the runner images (`docker build -t signxline-smoke-<lang>`),
removes anything an earlier run left, creates the network and the volumes,
runs `setup`, starts signxline (container `signxline-smoke-server`, with
the network aliases), runs each runner in turn in a `--rm` container (before
`csharp`, the code flow that gets its token), saves
the logs to `${SMOKE_LOGS:-${TMPDIR:-/tmp}/signxline-sdk-smoke}`
(`build.log`, `setup.log`, `server.log` from `docker logs`, `cleanup.log`,
`csharp-token.log`, one log per runner), removes the containers, the network
and the volumes
(also when the run fails), and prints the `SMOKE` lines. Exit status: `0` only for a full
run in which node, python, java, csharp, csharp-envelopes and both code
flows are `PASS`; `1` when a
runner did not meet that; `2` when the kit could not run; `3` when only some
runners were named and all of them met it.

The kit is run by hand, one run at a time (the names are fixed, so a second
run at the same time would remove the first one's containers). CI runs it
only if the maintainer asks for that. The images (`signxline-smoke-*`, the
base images) and the build cache stay on the host; remove them with
`docker image rm` when no longer needed.

## Files

- `run.sh`: the host wrapper; it creates and removes the network, the
  volumes and every container with the plain Docker CLI.
- `setup-keys.sh`: the JWT key pair; `server.sh`: signxline's per-run
  set-up, then `serve --role api` on `0.0.0.0:443` with TLS.
- `common.sh`: the start of every runner (wait, isolation, TLS pre-check);
  `run-<name>.sh`: one per runner.
- `Dockerfile.<lang>`: the runner images; each installs only its SDK at
  build time. `node/`, `python/`, `java/`, `csharp/`: our client programs;
  `codeflow/`: the code-flow client.

## Clean room

The SDKs are MIT-licensed and run here as test clients only, as
`CLEAN_ROOM.md` permits. The client programs, scripts and this text are
our own; no DocuSign code or text is copied into the kit. No DocuSign
account or service is contacted.

## Results

Filled in after each run by hand.

No single run has covered both the C# SDK's own grant (Plan 1.8) and the tab
and page calls (Plan 1.4b) yet.

Plan 1.8 (Task 3), the C# SDK's own grant: the commit that adds this text
(debug build), `bash spikes/sdk-smoke/run.sh csharp`, exit 3 (only this runner
was named), 2026-12-24, with Podman 6.2.1 as `docker`.

| SDK | Version | Result |
|---|---|---|
| C# `DocuSign.eSign.dll` | 8.5.0 | `csharp` PASS: JWT grant, then `GetUserInfo` names user A and the account. `csharp-envelopes` PASS, all nine steps, with the code flow's token |

The tables below are from before that, when signxline refused that grant.

Plan 1.4b (Task 13), the tab and page calls: signxline at commit 19cceb4 plus
this change (debug build), `bash spikes/sdk-smoke/run.sh`, exit 0, 2026-12-25
(UTC). The same run repeated the Plan 1.3 envelope calls and the Plan 1.2
token and userinfo results below.

| SDK | Version | Tab and page calls |
|---|---|---|
| Node `docusign-esign` | 8.5.0 | PASS, all five steps; the SDK hands the page image back as UTF-8 text (it asks for a stream only for `application/pdf`), so its first byte, 0x89, arrives as U+FFFD and the client checks the rest of the PNG signature |
| Python `docusign-esign` | 5.4.0 | PASS, all five steps; `get_document_page_image` takes `document_id` before `envelope_id`, so the client names its arguments |
| Java `docusign-esign-java` | 6.4.0 | PASS, all five steps |
| C# `DocuSign.eSign.dll` | 8.5.0 | PASS, all five steps, with the code flow's token; its own JWT grant stays `EXPECTED-REFUSAL` |

The five steps: create a sent envelope with a fixed and an anchor
`signHereTabs` and a `textTabs`, list recipients with `include_tabs`, list the
signer's tabs (the anchor tab placed), get the form data (the text value in
it), get page 1's image (a PNG).

Plan 1.3 (Task 14), the envelope calls: signxline at commit fdde31a (debug
build), `bash spikes/sdk-smoke/run.sh`, exit 0, 2026-12-21 (UTC). The same run
repeated the token and userinfo results of the Plan 1.2 table below.

| SDK | Version | Envelope calls |
|---|---|---|
| Node `docusign-esign` | 8.5.0 | PASS, all nine steps |
| Python `docusign-esign` | 5.4.0 | PASS, all nine steps |
| Java `docusign-esign-java` | 6.4.0 | PASS, all nine steps |
| C# `DocuSign.eSign.dll` | 8.5.0 | PASS, all nine steps, with the code flow's token; its own JWT grant stays `EXPECTED-REFUSAL` |

The nine steps: create a draft, send, get, list status changes, list
recipients, list documents, list custom fields, move to the recycle bin, move
back.

Plan 1.2 (Task 17, Step 2): signxline at commit b07e80c (debug build), `bash spikes/sdk-smoke/run.sh`, exit 0.

| SDK / client | Version | Result | Date |
|---|---|---|---|
| Node `docusign-esign` | 8.5.0 | PASS: JWT grant, then `getUserInfo` names user A and the account | 2026-12-16 |
| Python `docusign-esign` | 5.4.0 | PASS: JWT grant, then `get_user_info` names user A and the account | 2026-12-16 |
| Java `docusign-esign-java` | 6.4.0 | PASS: JWT grant, then `getUserInfo` names user A and the account (after declaring the SDK's runtime dependencies in `java/pom.xml`) | 2026-12-16 |
| C# `DocuSign.eSign.dll` | 8.5.0 | EXPECTED-REFUSAL: the JWT grant gets HTTP 400 `invalid_grant`, as D-0007 decides (RS256 only). Not a pass of this SDK. | 2026-12-16 |
| Code flow, password only | Python standard library | PASS: PKCE S256 code, token, refresh, userinfo | 2026-12-16 |
| Code flow, with TOTP | Python standard library | PASS: the same with the TOTP step | 2026-12-16 |
