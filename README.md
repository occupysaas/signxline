# signxline

signxline is an open-source, clean-room electronic-signature platform that
is wire-compatible with the DocuSign eSignature REST API v2.1. It is
licensed Apache-2.0, so businesses and consumers can use, embed and resell
it freely.

"Wire-compatible" means that an application written against DocuSign's
official, MIT-licensed eSignature SDKs works against signxline by changing
only the OAuth base path, the REST base path and its credentials. No code
changes and no SDK forks are needed. signxline is not affiliated with,
endorsed by, or derived from DocuSign, Inc.

## Status

Early development. Sub-project 1 (the core API server) is being built plan
by plan:

- Plan 1.0 (spikes) is complete; see `spikes/` and the
  [implementation record](docs/superpowers/2026-11-06-plan-1.0-implementation-record.md).
- Plan 1.1 (foundation) is complete; see the
  [implementation record](docs/superpowers/2026-12-14-plan-1.1-implementation-record.md).
  The `signxline` binary loads its configuration, refuses to start on a
  database it doesn't match, migrates SQLite or PostgreSQL, stores encrypted
  blobs on disk or S3, runs a durable job queue, and serves `/healthz`,
  `/readyz` and metrics.
- Plan 1.2 (OAuth and accounts) is complete; see the
  [implementation record](docs/superpowers/2026-12-16-plan-1.2-implementation-record.md).
  The server issues tokens with the authorization code grant (PKCE),
  refresh and the JWT bearer grant, answers `/oauth/userinfo`, signs users
  in with a password and an optional TOTP code, and serves TLS.
- Plan 1.3 (contract and envelopes) is built. The REST API
  (`/restapi/v2.1`) creates, sends, voids and lists envelopes, with their
  recipients, documents, custom fields, folders and audit events, and keeps
  the account's consumer disclosure. The DocuSign SDKs for Node, Python and
  Java sign in, create a draft, send it, read it and its contents, and move
  it to the recycle bin and back ([`spikes/sdk-smoke`](spikes/sdk-smoke/README.md));
  the C# SDK does so with a token from another client (D-0007). Nobody can sign yet: there is no signing page
  and no email. [The matrix](docs/compat/matrix.md) lists what differs.
- Plan 1.7 (Connect and conversion) is built. Webhooks can be set up for an
  account or for one envelope; their JSON messages are signed, kept in order
  and tried again. With a Gotenberg sidecar, HTML, Office and image files are
  converted to PDF when they are sent.
- Plan 1.4a (the PDF engine library) is in progress, in
  [`crates/signxline-pdf`](crates/signxline-pdf/README.md). Nothing uses it
  yet.

The desktop app (sub-project 4) has begun too, in
[`apps/desktop`](apps/desktop/README.md). It starts on Linux, macOS and
Windows, shows what it is, and has the code for updates and packages. It
can't open or sign documents yet, and there is no release of it.

Who is working on what, and what is free to pick up, is in
[docs/paths/README.md](docs/paths/README.md).

Nothing here is ready for production use.

## Quick start

You need Rust (installed with [rustup](https://rustup.rs); the version is
pinned in `rust-toolchain.toml`) and `make`.

```bash
make dev
```

The first run creates a master key in `data/master.key` and a SQLite
database in `data/`, then serves on `127.0.0.1:8080` (metrics on `:9090`).
Check it with `curl -s localhost:8080/readyz`. To add a development account
and user (`admin@example.test`, password `change-me-now`):

```bash
cargo run -p signxline -- --config examples/dev.yaml seed examples/seed.yaml
```

Run the tests:

```bash
make test
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for the other commands.

The desktop app also needs Node and, on Linux, some system packages. The
server needs none of them. See
[apps/desktop/README.md](apps/desktop/README.md).

To try OAuth locally, seed an integration key and a consent with
`examples/seed-oauth.yaml`; its comments show how to add a throwaway RSA
key for the JWT grant.

## Operations notes

- **Hosts.** `serve` (roles `api` and `all`) needs `hosts.oauth` and
  `hosts.rest`, host names without scheme or port. The OAuth addresses
  answer only on the OAuth hosts (D-0120), the JWT grant accepts only an
  OAuth host as its `aud`, and `base_uri` in `/oauth/userinfo` is
  `https://` and the first REST host. One name may be in both lists.
- **TLS.** `serve` terminates TLS itself (TLS 1.2 and 1.3, with HSTS), from
  `server.tls.cert_file` and `server.tls.key_file`. Without `server.tls` it
  refuses to start, except in `dev` mode on a loopback address, which
  serves plain HTTP. The metrics listener is always plain HTTP: keep it on
  loopback. `server.max_connections` (default 512) caps the TLS connections
  served at once; further clients wait until one ends, so keep it below the
  process's open-file limit (`ulimit -n`). `server.idle_timeout_secs`
  (default 60) closes a TLS connection that has had no request in flight
  for that long. `server.request_body_timeout_secs` (default 60) answers
  `408 Request Timeout` to a request whose body stops arriving for that
  long; a body that keeps arriving, however slowly, is not cut off, nor on
  HTTP/2 one that waits while another on the same connection arrives.
  `server.request_timeout_secs` (default 1800) drops the connection of a
  request still in flight after that long, until its response is sent in
  full: a slow body, a hung handler or a client that stops reading the
  response. On HTTP/2 the other requests on that connection end with it.
  The default fits the largest request of the default `api` limits (about
  141 MB) at about 0.63 Mbit/s: when you raise `api.envelope_max_bytes`,
  raise it to the largest request divided by the slowest upload rate you
  want to serve. HTTP/1 request heads have 10 s; HTTP/2 heads are limited
  to 16 KiB, with 200 streams per connection. These limits apply to the
  TLS listener only and are for all clients together: one client can
  still hold connections for up to `server.request_timeout_secs`, so put
  a proxy with per-client limits in front of a listener exposed to the
  internet.
- **REST API limits.** The `api` section sets the largest document
  (`document_max_bytes`, 25 MiB) and envelope (`envelope_max_bytes`,
  100 MiB, at most 1 GiB), how long a deleted draft can be restored
  (`draft_retention_days`, 30) and how long a send may spend preparing its
  documents (`send_budget_secs`, 30; more when it converts, see below). A request body is read into memory
  whole and may be a third larger than `envelope_max_bytes`, as base64
  needs, plus 1 MiB, so plan the memory for several at once. The worker
  purges deleted drafts, so a deployment without a process of role `worker`
  or `all` keeps them.
- **Orphaned documents.** A crash, or a client that disconnects while its
  documents are stored, can leave a stored object that no envelope uses. With `api.sweep_orphans: true` the worker deletes such objects once a
  day, when they are older than a day and their account is in this database.
  It is off by default. Keep it off while another copy of the database (a
  staging clone, for example) uses the same bucket or directory, and after
  you restore an older backup: the documents added since that backup would
  look orphaned and be deleted.
- **Webhooks (Connect).** The worker sends them, so a deployment needs a
  process of role `worker` or `all`. Receivers must have an `https` URL with a
  public address; `connect.allow_private_targets: true` lifts both rules, for
  development only. No redirect is followed and no proxy used. `connect` also
  sets the time per attempt (`timeout_secs`, 30), the largest message
  (`max_payload_bytes`, 25 MiB, at least 64 KiB), how many are sent at once (`workers`, 8, of which
  one receiver gets at most half, rounded up) and
  how long finished ones are kept (`retention_days`, 30). The metric
  `signxline_connect_deliveries_total` counts them by `result`, and the log has a
  line for each one that was given up or dropped. With several
  hosts keep their clocks in step: the leases of jobs depend on it, and a
  clock that runs ahead makes messages go out twice.
- **Conversion.** `convert.gotenberg_url` names a
  [Gotenberg](https://gotenberg.dev) server that turns other files into PDFs;
  without it only PDFs are accepted. **Run it on a network without a way out:**
  a document can link to addresses and Gotenberg would fetch them, your
  internal ones included. signxline cannot check this. With Docker, use a
  network made with `docker network create --internal -o
  com.docker.network.bridge.gateway_mode_ipv4=isolated`, joined by Gotenberg and
  signxline, and give only signxline a second network. Without the option, which
  needs Docker 28 or later, documents can still reach what the Docker host
  itself serves. `make test-convert` shows such a set-up. HTML that links to a
  picture or style sheet elsewhere can then not be converted; it must hold them
  as `data:` URIs. `convert` also sets the time per document (`timeout_secs`,
  30) and the largest PDF taken (`max_output_bytes`, 50 MiB). For more time per
  document raise Gotenberg's own `--api-timeout` (30 s) and
  `api.send_budget_secs` too: a send has that budget plus 20 s for each document
  to convert, 120 s at most. A shutdown gives running requests 30 s; a send it
  cuts off has sent nothing.
- **Fonts.** What signers enter will be drawn with bundled fonts for Latin,
  Greek, Cyrillic and Hebrew. `completion.font_dir` names a folder with fonts
  for other scripts (`.ttf`, `.otf`, `.ttc` or `.otc`, not in folders below it),
  used in the order of their file names. `serve` doesn't start with a font file
  that is broken, has a wrong checksum for one of its tables (some fonts are
  shipped that way), has no outlines to draw, or is larger than 128 MiB, or with
  more than 512 MiB of them. Every process keeps all of these files in memory, so
  put only the fonts there that you need. Coloured and picture glyphs, such as
  emoji, aren't used. All processes of a deployment need the same folder.
- **Test certificates.** `signxline dev certs --out <dir>` writes a
  throwaway CA and a certificate for `localhost` and `127.0.0.1` (or each
  `--name`), and prints how to make each SDK's runtime trust the CA. For
  testing only; it never replaces files without `--force`.
- **Rate limits.** `limits.login_per_minute` (default 10) limits sign-in
  per email address and per client address, and the TOTP step per user;
  `limits.token_per_minute` (default 60) limits the token address per
  integration key, per account and per client address. The buckets live in
  each process, so a deployment with several API processes allows that
  many times the limit (D-0128). The client address is the connection's
  peer: behind a reverse proxy every client shares the proxy's address,
  as no `X-Forwarded-For` setting exists yet.
- **Signing keys.** `signxline keys rotate token` makes a new
  access-token signing key and retires the old one, which still verifies
  tokens for 8 hours.
- **Seal keys.** A finished file is sealed with a key of its account. At
  first use signxline makes an authority of its own for this, and a
  certificate per account. It replaces both in good time: a certificate a
  year before its end, the authority when it has less than 5 years left.
  Programs show an unknown signer until somebody trusts the authority's
  certificate, which `signxline keys export-ca` prints. Set `seal.public_url`
  to the address this server has from outside, such as
  `https://sign.example.com`, **before the first envelope is completed**: the
  certificates name the revocation list
  (`<public_url>/seal/<authority>.crl`) and the authority's certificate
  (`.cer`) there. Certificates that exist don't change. Keep the address
  reachable for as long as files are checked. Without it, give
  `signxline keys export-crl` and `keys export-ca` to whoever checks a file.
- **Revoking a seal key.** `signxline keys rotate seal --account <id>`
  makes a new key, and files sealed with the old one stay good. If a key has
  leaked, add `--revoke`: the old key is on the revocation list at once and no
  longer used. Without more, each call revokes the key in use. To revoke a
  certain key, also one that was replaced before, use `--revoke --key <id>`,
  which is safe to repeat. `signxline keys list seal --account <id>` shows
  the IDs of all keys of an account, each with its certificate's serial
  number, dates and state (in use, replaced or revoked), and `keys rotate
  seal` prints the ID of the key that it replaced. With your own seal
  certificate the ID is required, and only signxline's own key is revoked: ask
  your certificate's issuer to revoke that one. Files sealed with a revoked
  key fail a check, as nothing shows that they are older than the revocation.
  A file with a timestamp from before the revocation still passes in some
  programs and not in others.
- **If a seal key can't be revoked.** The authority signs the revocation list,
  so `--revoke` fails, and changes nothing, if the authority's private key can't
  be opened: its row in the database is damaged, or the master key is lost, in
  which case no command that needs the database works. **The leaked key then
  stays in use.** Stop the workers, so that nothing more is sealed with it.
  Restore the table `seal_authority`, or the whole database, from a backup, with
  the master key that belongs to it, and run the command again. If there is no
  such backup, no list can ever name the key. Then tell everybody who trusts the
  authority's certificate (`keys export-ca`) to stop trusting it, which ends the
  trust in all files sealed under it. To go on without waiting, set your own
  seal certificate, which replaces all of signxline's keys.
- **The clock and the revocation lists.** Lists are valid for 30 days and
  renewed weekly by an hourly job of the workers. If the clock was ahead and
  has been corrected, signxline makes no new seal certificate or list that
  would be older than the last; revoking still works. The warning names both
  times, and the metric `signxline_crl_renewal_failed` is 1 until a run finds
  nothing wrong. Each process has its own value of it. For a few minutes'
  difference, wait. Otherwise check the clock and run `signxline keys
  reset-crl`.
- **Your own seal certificate.** `seal.certificate_file` and `seal.key_file`
  (PEM), or `seal.pkcs12_file` with `seal.pkcs12_password_file`, replace
  signxline's for all accounts: ECDSA P-256 or P-384, with the authorities
  between it and its root. `serve` doesn't start if they don't fit each other,
  aren't for signing or aren't valid. It logs the chain and the issuer at which
  that ends: if that issuer isn't a root, its certificate is missing in the
  file. A warning is logged from 60 days before
  the end; after it no envelope can be completed. Restart to read new files.
  The certificate's issuer answers for revocation.
- **Timestamps.** `seal.tsa_url` names an RFC 3161 timestamp authority and
  `seal.tsa_ca_file` the certificates (PEM) to trust for it. Each of
  them needs to be an authority's, or `serve` doesn't start. The timestamp
  authority gets a hash of the signature and nothing else. This is recommended: without a timestamp a
  seal can't be judged with confidence once its certificate has expired. While
  the authority doesn't answer, no envelope is completed.

## Documentation

- [CLEAN_ROOM.md](CLEAN_ROOM.md): the clean-room policy every contribution
  follows.
- [CONTRIBUTING.md](CONTRIBUTING.md): how to propose and build changes.
- [AGENTS.md](AGENTS.md): rules for AI coding agents working here.
- [docs/paths/](docs/paths/README.md): the roadmap items contributors can
  claim.
- [docs/superpowers/specs/](docs/superpowers/specs/): the roadmap and
  designs.
- [docs/superpowers/plans/](docs/superpowers/plans/): implementation plans.
- [docs/compat/decisions.md](docs/compat/decisions.md): how undocumented
  behaviour is resolved.
- [docs/compat/matrix.md](docs/compat/matrix.md): what is implemented.
- [apps/desktop/README.md](apps/desktop/README.md): building and changing the
  desktop app.
- [docs/desktop-release.md](docs/desktop-release.md): how the maintainer
  releases the desktop app.

## Security

Until the 1.0 release, report vulnerabilities in a public issue, like any
other bug. From 1.0, report them privately, never in a public issue. See
[SECURITY.md](SECURITY.md).

## Licence

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
