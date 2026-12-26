
## Run it with Docker

The image is for linux/amd64 and linux/arm64. This tries it on one machine, with
SQLite and documents in a volume. The certificate is a throwaway one for
`localhost`. The outer folder keeps other users of the machine away from the keys;
the container's user must be able to read the inner one. Emails are only written to
files in the volume.

```sh
(
set -eu
image=ghcr.io/occupysaas/signxline:@VERSION@
mkdir -m 700 signxline
mkdir -m 755 signxline/config
cd signxline/config
docker run --rm "$image" keys generate-master > master_key
docker run --rm --entrypoint sh "$image" -c \
  'signxline dev certs --out /tmp/c >&2 && tar -cf - -C /tmp/c ca.crt tls.crt tls.key' | tar -xf -
cat > config.yaml <<'YAML'
server:
  listen: 0.0.0.0:8443
  tls: { cert_file: /etc/signxline/tls.crt, key_file: /etc/signxline/tls.key }
store: { url: "sqlite:///data/signxline.db?mode=rwc" }
blobs: { kind: disk, path: /data/blobs }
crypto: { master_key_file: /etc/signxline/master_key }
hosts: { oauth: [localhost], rest: [localhost] }
signing: { url: "https://localhost:8443" }
email: { driver: log, dir: /data/mail }
completion: { font_dir: /usr/share/fonts/signxline }
YAML
chmod 444 master_key tls.key tls.crt ca.crt config.yaml
docker run --rm -v "$PWD:/etc/signxline:ro" -v signxline-data:/data "$image" migrate
docker run -d --name signxline -p 127.0.0.1:8443:8443 \
  -v "$PWD:/etc/signxline:ro" -v signxline-data:/data "$image"
curl --cacert ca.crt --fail --retry 150 --retry-delay 2 --retry-all-errors \
  --retry-max-time 300 --max-time 10 https://localhost:8443/readyz
)
```

The commands stop at the first error, and at once if there is a folder `signxline`
already, so they never replace a key. If they failed the first time, and only while
there is no data yet, remove what they made and start again:
`docker rm -f signxline; docker volume rm signxline-data; rm -rf signxline`.

Keep `signxline/config/master_key`, and use the same one whenever you make the
container again: without it nobody can read the stored documents. Then add an account and a user.
The second command waits for a password; end it with Enter and Ctrl-D.

```sh
account=$(docker exec signxline signxline --config /etc/signxline/config.yaml account create --name "Example Co")
docker exec -i signxline signxline --config /etc/signxline/config.yaml user create \
  --email you@example.com --name "Your Name" --account "$account" --role admin --password-stdin
```

For PostgreSQL and the conversion of Office files, use
[`examples/compose.yaml`](https://github.com/occupysaas/signxline/blob/v@VERSION@/examples/compose.yaml)
with `SIGNXLINE_IMAGE=ghcr.io/occupysaas/signxline:@VERSION@`. The
[README](https://github.com/occupysaas/signxline/blob/v@VERSION@/README.md#run-with-docker)
has the commands, and says what a real installation needs. Every setting can also
be an environment variable: `SIGNXLINE_STORE__URL` sets `store.url`.

## Run the program itself

Each archive has the program for Linux with a GNU C library of version 2.35 or
later, such as Ubuntu 22.04 and Debian 12, and the licences of everything in it.

## Check what you downloaded

```sh
sha256sum --ignore-missing -c SHA256SUMS
gh attestation verify signxline-@VERSION@-linux-amd64.tar.gz --repo occupysaas/signxline
gh attestation verify oci://ghcr.io/occupysaas/signxline:@VERSION@ --repo occupysaas/signxline
```
