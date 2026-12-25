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

## A look at signing

**Signing works on `main`.** These pictures show the real server with a
made-up contract.

![A contract on the signing page, on a computer and on a phone. A box is ticked, a phone number and the date are filled in, and it is signed "Jordan Rivera".](docs/images/signing.png)

Signers fill in and sign on a computer or a phone. What they have entered is
saved, so they can go on somewhere else.

<img src="docs/images/adopt-signature.png" width="600" alt="The dialog for a signature, with the choices Draw, Type and Upload. The name Jordan Rivera is typed and shown in a script font.">

A signature can be drawn, typed or uploaded.

## Status

Early development. The first preview,
[v0.1.0-rc.1](https://github.com/occupysaas/signxline/releases/tag/v0.1.0-rc.1),
can create and send envelopes through the API. To sign one, build from
`main`. The preview has no signing page.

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
  the account's consumer disclosure. The DocuSign SDKs for Node, Python,
  Java and C# get a token with the JWT grant, create a draft, send it, read
  it and its contents, and move it to the recycle bin and back
  ([`spikes/sdk-smoke`](spikes/sdk-smoke/README.md)). In that check the C#
  envelope calls use a token from the authorization code grant, not the SDK's
  own.
  [The matrix](docs/compat/matrix.md) lists what differs.
- Plan 1.7 (Connect and conversion) is built. Webhooks can be set up for an
  account or for one envelope; their JSON messages are signed, kept in order
  and tried again. With a Gotenberg sidecar, HTML, Office and image files are
  converted to PDF when they are sent.
- Plan 1.4b (the PDF engine in the server) is built on the library of Plan
  1.4a, [`crates/signxline-pdf`](crates/signxline-pdf/README.md). Envelopes
  take the 18 tab types, anchors and `transformPdfFields`; pages, page
  images and form data can be read. Every PDF is opened in a separate worker
  process with its own limits (see "Operations notes").
- Plan 1.5 (signing) is built. Recipients open the
  [signing page](apps/signing-ui/README.md) from an email or inside an app.
  After the last recipient finishes, the envelope stays `delivered`.
  Plan 1.6 will seal the PDF, issue the certificate and complete the envelope.

The desktop app (sub-project 4) has begun too, in
[`apps/desktop`](apps/desktop/README.md). It starts on Linux, macOS and
Windows, shows what it is, and has the code for updates and packages. It
can't open or sign documents yet, and there is no release of it.

Who is working on what, and what is free to pick up, is in
[docs/paths/README.md](docs/paths/README.md).

**Releases** of the server are made from the branch `release`
([how](docs/server-release.md)). [CHANGELOG.md](CHANGELOG.md) says what works in
each and what doesn't yet. A version with a hyphen, such as `0.1.0-rc.1`, is a
preview.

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

## Run with Docker

[`examples/compose.yaml`](examples/compose.yaml) runs the server with
PostgreSQL and Gotenberg on one machine. You need Docker 28 or later with
Compose, and nothing else. Each
[release](https://github.com/occupysaas/signxline/releases) has an image: to use
it, `export SIGNXLINE_IMAGE=ghcr.io/occupysaas/signxline:<version>`, with the
examples of the same version. Or build it, which compiles the server and takes a
while:

```bash
docker build -t signxline .
```

Then make the secrets, each a file of its own, and start everything:

<!-- scripts/test-image.sh runs the blocks between these two comments as they are. -->
```bash
cd examples
mkdir -m 700 secrets && (
  docker compose run --rm -T setup keys generate-master > secrets/master_key
  head -c 24 /dev/urandom | base64 > secrets/db_password
  head -c 24 /dev/urandom | base64 > secrets/admin_password
  docker compose run --rm -T certificate | tar -xf - -C secrets
  chmod 444 secrets/*
)
chmod a+r compose.config.yaml
docker compose up -d
curl --cacert secrets/ca.crt --fail --retry 150 --retry-delay 2 --retry-all-errors \
  --retry-max-time 300 --max-time 10 https://localhost:8443/readyz
```

If one of these commands failed the first time, and only while there is no data
yet, run `docker compose down -v`, delete `secrets` and start again: on a real
installation the same steps destroy the documents, the database and the key.

The `curl` command waits up to five minutes and then answers
`{"blobs":"ok","store":"ok"}`. Add an account and a
user, whose password is the one in `secrets/admin_password`:

```bash
account=$(docker compose run --rm -T server account create --name "Example Co")
docker compose run --rm -T server user create --email admin@example.test --name "Example Admin" \
  --account "$account" --role admin --password-stdin < secrets/admin_password
```
<!-- end of what scripts/test-image.sh runs -->

- **Keep `secrets/master_key` safe, and apart from the backups.** Without it
  nobody can read the stored documents, so the commands make secrets only when
  there is no `secrets` folder yet. The folder is closed to other users;
  the files in it are readable, as the programs in the containers run as users
  of their own.
- The certificate is for `localhost` and for trying things out. For a real
  name put your certificate and key in `secrets/tls.crt` and `secrets/tls.key`,
  the name in `hosts` in `examples/compose.config.yaml`, and change `ports` in
  `examples/compose.yaml`: SDKs are told `https://` and the name, without a
  port, so clients must reach the server on port 443.
- `docker compose down` stops everything and keeps the data. With `-v` it
  deletes the database and the documents too.
- With Podman: `export BUILDAH_FORMAT=docker
  COMPOSE_FILE=compose.yaml:compose.podman.yaml` before the commands. Its own
  image format has no health check, and it has no isolated gateway. Compose
  needs its socket: `systemctl --user start podman.socket`.
- With SELinux, containers can't read the files in `secrets/` until they are
  labelled for them: `chcon -t container_file_t secrets/*` after the `chmod`.
  The configuration file is labelled by its mount. This example was not yet run
  on a machine with SELinux, nor with Docker's user namespaces
  (`userns-remap`).

The image runs as user 10001, also with a read-only root and without any
capability; it writes to `/data` only. A folder of the host that you mount there
must belong to that user. The configuration is `/etc/signxline/config.yaml`:
mount your own over it. `docker run --rm signxline <command>` runs any other
command. The health check is `signxline healthcheck`, which asks for `/readyz`;
a server with the role `worker` listens on nothing, so switch the check off for
it.

## Operations notes

- **Hosts.** `serve` (roles `api` and `all`) needs `hosts.oauth` and
  `hosts.rest`, host names without scheme or port. The OAuth addresses
  answer only on the OAuth hosts (D-0120), the JWT grant accepts only an
  OAuth host as its `aud`, and `base_uri` in `/oauth/userinfo` is
  `https://` and the first REST host. One name may be in both lists.
- **Signing.** Give signing a host of its own, such as
  `https://sign.example.org`, separate from the API. Route that host to
  the server and keep signing links out of proxy logs. Every role of
  `serve` needs `signing.url`, the scheme, host and
  port that recipients reach the signing pages at. It must be `https`, except on
  a loopback address in `dev` mode. The signing pages answer only on its host.
  `link_days` (120) says how long the link in a mail works and
  `session_idle_minutes` (20) when a session without a request ends.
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
- **Database password.** `store.password_file` names a file with the password
  for a PostgreSQL `store.url` that has none. So it is in no configuration file
  and no environment variable.
- **REST API limits.** The `api` section sets the largest document
  (`document_max_bytes`, 25 MiB) and envelope (`envelope_max_bytes`,
  100 MiB, at most 1 GiB), how long a deleted draft can be restored
  (`draft_retention_days`, 30) and how long a send may spend preparing its
  documents (`send_budget_secs`, 30; more when it converts, see below). A request body is read into memory
  whole and may be a third larger than `envelope_max_bytes`, as base64
  needs, plus 1 MiB, so plan the memory for several at once. Reading its
  JSON can take up to about 800 MB on top with these defaults. A JSON body
  may hold 2,000,000 names and values, objects and lists counted twice, and
  be nested 1000 levels deep; these two are fixed. The worker
  purges deleted drafts, so a deployment without a process of role `worker`
  or `all` keeps them.
- **PDF worker.** Every PDF is opened, searched and rendered in a child
  process of the `signxline` binary, one per request, with its own limits.
  The `render` section sets how many children may run at once, in three
  kinds of slot, each 1 to 64: `send_workers` (2) for sends and for tabs
  added after a send, `job_workers` (1) for preparing drafts in the
  background, and `image_workers` (2) for page images. It also sets each
  child's limits: `memory_mib` (2048, 256 to 65,536) of address space,
  `prepare_cpu_secs` and `prepare_wall_secs` (20 and 30) to prepare one
  document, and `image_cpu_secs` and `image_wall_secs` (10 and 15) for one
  page request, each 1 to 600 seconds. A page request that finds no free
  slot within `image_wall_secs` gets `503`. `api.send_budget_secs` still
  bounds a whole send, waiting for a slot included; a send that is still
  waiting for one then gets `503`. A process of role
  `api` has the send and image slots, one of role `worker` the job slots,
  and one of role `all` all three, so the children of one process use at
  most the sum of its slots times `memory_mib`: with the defaults 10 GiB
  for `all` (5 × 2 GiB), 8 GiB for `api` and 2 GiB for `worker`. Plan the
  memory for that, beside the request bodies above. **Linux** is the
  platform, where every limit applies. Elsewhere the memory limit is not
  enforced (on Windows only the wall clock is), and `serve` refuses to
  start unless `render.allow_unenforced_memory_limit` is `true` (or
  `SIGNXLINE_RENDER__ALLOW_UNENFORCED_MEMORY_LIMIT=true`), then logs a
  warning. `examples/dev.yaml` does not set it, so `make dev` on another
  system needs it set on purpose. Outside Linux, replacing the binary
  while the server runs stops it from starting children: renders and sends
  fail with `500` until a restart.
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
- **Mail.** The `email` section says how invitations and notices are sent.
  `driver: smtp` needs `from` and `host`, and usually `user` and `password`
  (`SIGNXLINE_EMAIL__PASSWORD`; put a password of digits alone in quotes).
  `tls` is `starttls` (the default, port 587) or `implicit` (port 465), and the
  server's certificate must be valid for `host` and trusted by the system. A
  server that doesn't offer TLS gets no mail. `tls: none` is for a server on
  a loopback IP address only. `driver: log` sends nothing and writes each mail to
  an `.eml` file in `dir` (`./data/mail`), a folder that nobody else may be able
  to open. It is the default in `dev` mode; in `prod` mode `serve` refuses to
  start until a driver is chosen. **A link in a mail is a key to its envelope.**
  Keep the files and mail archives private. Do not forward invitations.
- **Test certificates.** `signxline dev certs --out <dir>` writes a
  throwaway CA and a certificate for `localhost` and `127.0.0.1` (or each
  `--name`), and prints how to make each SDK's runtime trust the CA. For
  testing only; it never replaces files without `--force`.
- **Rate limits.** `limits.login_per_minute` (default 10) limits sign-in
  per email address and per client address, and the TOTP step per user;
  `limits.token_per_minute` (default 60) limits the token address per
  integration key, per account and per client address;
  `limits.access_code_per_minute` (default 10) limits the access codes of
  signers per client address. The buckets live in
  each process, so a deployment with several API processes allows that
  many times the limit (D-0128). The client address is the connection's
  peer: behind a reverse proxy every client shares the proxy's address,
  as no `X-Forwarded-For` setting exists yet.
- **Signing keys.** `signxline keys rotate token` makes a new
  access-token signing key and retires the old one, which still verifies
  tokens for 8 hours.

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
- [CHANGELOG.md](CHANGELOG.md): what changed in each release.
- [docs/server-release.md](docs/server-release.md): how the maintainer
  releases the server.
- [docs/desktop-release.md](docs/desktop-release.md): how the maintainer
  releases the desktop app.

## Security

Until the 1.0 release, report vulnerabilities in a public issue, like any
other bug. From 1.0, report them privately, never in a public issue. See
[SECURITY.md](SECURITY.md).

## Licence

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).
