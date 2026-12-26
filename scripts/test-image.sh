#!/usr/bin/env bash
# Tests the Docker image, examples/compose.yaml and the README's commands for
# them (Plan 1.8, Task 4). Usage:
#
#   scripts/test-image.sh [image]
#
# Without an image it builds one from the Dockerfile and removes it afterwards.
# Works with Docker and with Podman as `docker`. Everything it starts has a
# name of its own, listens on 127.0.0.1 or on a network of its own, and is
# removed at the end, also after a failure. Exit status: 0 if every check
# passed, 1 if one failed or the test could not go on, 3 if the time ran out.
# That says nothing about the image: the limits only end a test that hangs.
set -euo pipefail

# The whole test runs in a second copy of this script, which `timeout` ends
# together with the command it waits for. Building an image takes much longer.
if [ -z "${SIGNXLINE_IMAGE_TEST_INNER:-}" ]; then
	minutes=20
	if [ $# -eq 0 ]; then minutes=120; fi
	SIGNXLINE_IMAGE_TEST_INNER=1 timeout -k 120 "${minutes}m" bash "$0" "$@" </dev/null &
	inner=$!
	# `timeout` is in a process group of its own, so Ctrl-C doesn't reach it.
	trap 'kill "$inner" 2>/dev/null; wait "$inner" || true; exit 130' INT TERM
	status=0
	wait "$inner" || status=$?
	case $status in 124 | 137)
		echo "TIMED OUT  the test took longer than $minutes minutes. This is no failed check." >&2
		status=3
		;;
	esac
	exit "$status"
fi
unset SIGNXLINE_IMAGE_TEST_INNER

root=$(cd "$(dirname "$0")/.." && pwd)
name=signxline-image-test-$$-$(od -An -N4 -tx1 /dev/urandom | tr -d ' \n')
tmp=$(mktemp -d)
failed=0
ended=
built=
# Processes in a session of their own, so that Ctrl-C leaves them for `cleanup`.
background=()
export COMPOSE_PROJECT_NAME=$name
# Podman's own image format has no health check. Docker ignores this.
export BUILDAH_FORMAT=docker
podman=
if docker --version 2>/dev/null | grep -qi podman; then podman=1; fi

cleanup() {
	local status=$?
	trap - EXIT INT TERM
	set +e
	# Something no check expected, such as a container that is gone.
	if [ "$status" -ne 0 ] && [ "$status" -ne 143 ] && [ -z "$ended" ]; then
		echo "FAILED  the test ended early (status $status)" >&2
		status=1
	fi
	if [ -d "$tmp/tree/examples" ]; then
		(cd "$tmp/tree/examples" && docker compose --profile setup down -v --remove-orphans -t 1) \
			>"$tmp/down.log" 2>&1 || cat "$tmp/down.log" >&2
	fi
	docker rm -f -v "$name-alone" "$name-notes" "$name-outside" >/dev/null 2>&1
	docker volume rm "$name-alone" "$name-notes" >/dev/null 2>&1
	docker network rm "$name-outside" "$name-normal" >/dev/null 2>&1
	if [ -n "$built" ]; then docker rmi "$built" >/dev/null 2>&1; fi
	for group in "${background[@]}"; do kill -- "-$group" 2>/dev/null; done
	rm -rf "$tmp"
	exit "$status"
}
trap cleanup EXIT
trap 'exit 143' INT TERM

ok() { echo "ok      $1"; }
bad() {
	echo "FAILED  $1${2:+: $2}" >&2
	failed=1
}
# check <what> <command...>: the command must succeed.
check() {
	local what=$1
	shift
	if "$@" >"$tmp/check.log" 2>&1; then ok "$what"; else bad "$what" "$(tail -c 600 "$tmp/check.log")"; fi
}
# same <what> <got> <wanted>
same() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "got '$2', expected '$3'"; fi; }
# inside <container> <shell command>: what it prints; nothing if the container
# doesn't run, so that the comparison fails and the next check still runs.
inside() { docker exec "$1" sh -c "$2" 2>/dev/null || true; }
# What the first process may do. The effective capabilities say little, as a
# user other than root has none in any case: the bounding set shows whether
# they were dropped.
capabilities() { inside "$1" 'cat /proc/1/status' | awk '/^Cap(Prm|Eff|Bnd):/ { print $1 $2 }' | xargs; }
no_capabilities="CapPrm:0000000000000000 CapEff:0000000000000000 CapBnd:0000000000000000"
new_privileges() { inside "$1" 'cat /proc/1/status' | awk '/^NoNewPrivs:/ { print $2 }'; }
root_mount() { inside "$1" 'cat /proc/mounts' | awk '$2 == "/" { split($4, o, ","); m = o[1] } END { print m }'; }
# Nothing after this can be tested.
stop() {
	bad "$@"
	ended=1
	exit 1
}
# timed_out <what> <how it stands>: ends the test, but not as a failed check. A
# check that failed before stays one.
timed_out() {
	echo "TIMED OUT  $1: $2" >&2
	ended=1
	if [ "$failed" -ne 0 ]; then exit 1; fi
	exit 3
}
free_port() {
	python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])'
}
health() { docker inspect -f '{{.State.Health.Status}}' "$1" 2>/dev/null || echo "no health check"; }
running() { [ "$(docker inspect -f '{{.State.Running}}' "$1" 2>/dev/null)" = true ]; }
# wait_health <what> <container> <status>: the health check must get there. Fails
# if the container ends; if it only takes too long, that is a time-out.
wait_health() {
	local end=$((SECONDS + 600))
	until [ "$(health "$2")" = "$3" ]; do
		if ! running "$2"; then
			bad "$1" "the container has ended: $(docker logs --tail 5 "$2" 2>&1)"
			return
		fi
		if [ "$SECONDS" -ge "$end" ]; then
			timed_out "$1" "the health check says '$(health "$2")' after 10 minutes, not '$3'; $(docker logs --tail 5 "$2" 2>&1)"
		fi
		sleep 1
	done
	ok "$1"
}

case ${1:-} in -*) stop "there is no option $1" ;; esac

for tool in docker python3 curl openssl; do
	command -v "$tool" >/dev/null || stop "$tool is needed"
done
# `docker compose` reaches Podman over a socket, which may not be there.
if [ -n "$podman" ]; then
	setsid podman system service --time 0 "unix://$tmp/podman.sock" >/dev/null 2>&1 &
	background+=($!)
	export PODMAN_COMPOSE_WARNING_LOGS=false
	export DOCKER_HOST=unix://$tmp/podman.sock
	export COMPOSE_FILE=compose.yaml:compose.podman.yaml
	until [ -S "$tmp/podman.sock" ]; do
		kill -0 "${background[0]}" 2>/dev/null || stop "Podman's service starts"
		[ "$SECONDS" -lt 120 ] || timed_out "Podman's service starts" "there is no socket after 2 minutes"
		sleep 0.1
	done
fi

if [ $# -gt 0 ]; then
	image=$1
else
	image=$name
	built=$name
	docker build -t "$image" "$root" >"$tmp/build.log" 2>&1 \
		|| { tail -30 "$tmp/build.log" >&2; stop "the image builds"; }
fi
export SIGNXLINE_IMAGE=$image

echo "== The image on its own"

# What an image must not hold, in any layer, so also what a later layer hides.
docker save -o "$tmp/image.tar" "$image" 2>/dev/null
check "no key, password, account or database in the image" python3 - "$tmp/image.tar" <<'PY'
import json, re, sys, tarfile
image = tarfile.open(sys.argv[1])
manifest = json.load(image.extractfile("manifest.json"))[0]
config = json.load(image.extractfile(manifest["Config"]))
found = []
for setting in config["config"].get("Env") or []:
    if re.search(r"pass|secret|key|token|url", setting.split("=")[0], re.I):
        found.append("environment: " + setting.split("=")[0])
name = re.compile(r"(^|/)(secrets?/.+|run/secrets.*|data/.+|\.env|\.pgpass|.*\.(key|db|sqlite)|(master|dev|seed).*\.(ya?ml|key))$")
text = re.compile(rb"-----BEGIN [A-Z ]*PRIVATE KEY-----\s+[A-Za-z0-9+/=]{16}|change-me-now|admin@example\.test"
                  rb"|(?m:^\s*(master_key|password|secret_access_key)\s*:)|(?m:^[a-z_-]+:\$[0-9a-z]+\$)")
files = 0
for layer in manifest["Layers"]:
    with tarfile.open(fileobj=image.extractfile(layer)) as tar:
        for entry in tar:
            if not entry.isfile():
                continue
            files += 1
            path = entry.name.removeprefix("./")
            if name.search(path):
                found.append(path)
            elif text.search(tar.extractfile(entry).read()):
                found.append(path + " (content)")
if files < 100 or found:
    sys.exit(f"{files} files read; found: {found}")
PY

same "its user has no rights" "$(docker inspect -f '{{.Config.User}}' "$image")" 10001:10001
restricted=(--read-only --cap-drop ALL --security-opt no-new-privileges)

# one_line <what> <text> <docker run arguments...>: ends with an error and one
# line, which has the text.
one_line() {
	local what=$1 text=$2 status=0
	shift 2
	timeout 300 docker run --rm "${restricted[@]}" "$@" >"$tmp/out" 2>&1 || status=$?
	[ "$status" -ne 124 ] || timed_out "$what" "it still runs after 5 minutes: $(tail -c 600 "$tmp/out")"
	if [ "$status" -ne 0 ] && [ "$(wc -l <"$tmp/out")" -eq 1 ] && grep -qF -- "$text" "$tmp/out"; then
		ok "$what: $(cat "$tmp/out")"
	else
		bad "$what" "exit $status, $(tail -c 600 "$tmp/out")"
	fi
}
mkdir -m 755 "$tmp/alone"
docker run --rm "${restricted[@]}" "$image" keys generate-master >"$tmp/alone/master_key"
docker run --rm "${restricted[@]}" --tmpfs /tmp:mode=1777 --entrypoint sh "$image" -c \
	'signxline dev certs --out /tmp/c >&2 && tar -cf - -C /tmp/c ca.crt tls.crt tls.key' 2>/dev/null \
	| tar -xf - -C "$tmp/alone"
cat >"$tmp/alone/config.yaml" <<'YAML'
server:
  listen: 0.0.0.0:8443
  tls: { cert_file: /etc/signxline/tls.crt, key_file: /etc/signxline/tls.key }
store: { url: "sqlite:///data/signxline.db?mode=rwc" }
blobs: { kind: disk, path: /data/blobs }
crypto: { master_key_file: /etc/signxline/master_key }
hosts: { oauth: [localhost], rest: [localhost] }
signing: { url: "https://localhost:8443" }
email: { driver: log, dir: /data/mail }
YAML
chmod a+r "$tmp"/alone/*
with_config=(-v "$tmp/alone:/etc/signxline:ro,z")

one_line "without a master key it says so" "crypto.master_key_file is required" "$image"
for command in serve migrate; do
	one_line "with a /data of another user it says so ($command)" "cannot open /data/signxline.db" \
		"${with_config[@]}" --tmpfs /data:mode=0755 "$image" "$command"
done
one_line "with a /data that is read-only it says so" "cannot open /data/signxline.db" \
	"${with_config[@]}" -v "$name-alone:/data:ro" "$image" migrate
docker volume rm "$name-alone" >/dev/null 2>&1 || true

check "it migrates a new volume" docker run --rm "${restricted[@]}" "${with_config[@]}" \
	-v "$name-alone:/data" "$image" migrate
docker run -d --name "$name-alone" "${restricted[@]}" "${with_config[@]}" \
	-v "$name-alone:/data" "$image" >/dev/null
wait_health "/readyz turns the health check green" "$name-alone" healthy
processes=$(inside "$name-alone" 'cat /proc/[0-9]*/status' | awk '/^Uid:/ { print $2, $3, $4, $5 }' | sort -u)
same "every process runs as user 10001" "$processes" "10001 10001 10001 10001"
same "it needs no capability" "$(capabilities "$name-alone")" "$no_capabilities"
same "and no new privileges" "$(new_privileges "$name-alone")" 1
same "its root is mounted read-only" "$(root_mount "$name-alone")" ro
# Not /tmp: Podman puts a folder in memory there in spite of --read-only.
# shellcheck disable=SC2016
same "nothing but /data can be written" \
	"$(inside "$name-alone" 'for d in / /etc /usr/local/bin /data; do touch $d/x 2>/dev/null && echo $d; done; rm -f /data/x')" \
	/data
docker rm -f "$name-alone" >/dev/null

echo "== The commands in the notes of a release"

mkdir "$tmp/notes"
port=$(free_port)
# The first block, with this image, and names and a port of its own.
awk '/^```$/ && on { exit } on { print } /^```sh$/ { on = 1 }' "$root/.github/release-docker.md" \
	| sed "s|^image=.*|image=$image|; s|signxline-data|$name-notes|; s|--name signxline |--name $name-notes |
		s|127.0.0.1:8443:|127.0.0.1:$port:|; s|localhost:8443|localhost:$port|" >"$tmp/notes.sh"
grep -q "^image=$image$" "$tmp/notes.sh" || stop "the notes have the commands"
if (cd "$tmp/notes" && bash "$tmp/notes.sh") >"$tmp/notes.log" 2>&1; then
	ok "they start a server"
	same "and its signing page opens" "$(curl -sS --max-time 300 -o /dev/null -w '%{http_code}' \
		--cacert "$tmp/notes/signxline/config/ca.crt" "https://localhost:$port/s/$(printf 'a%.0s' {1..43})")" 200
else
	bad "they start a server" "$(docker logs --tail 5 "$name-notes" 2>&1; tail -c 600 "$tmp/notes.log")"
fi
docker rm -f "$name-notes" >/dev/null 2>&1 || true
docker volume rm "$name-notes" >/dev/null 2>&1 || true

echo "== The README's commands"

# In a copy, so that a secrets folder in the working copy stays as it is.
mkdir "$tmp/tree"
cp -r "$root/examples" "$tmp/tree/examples"
rm -rf "$tmp/tree/examples/secrets"
SIGNXLINE_PORT=$(free_port)
export SIGNXLINE_PORT
# As the README says for another port.
sed "s|^  url: https://localhost:8443$|  url: https://localhost:$SIGNXLINE_PORT|" \
	"$root/examples/compose.config.yaml" >"$tmp/tree/examples/compose.config.yaml"
grep -q "url: https://localhost:$SIGNXLINE_PORT" "$tmp/tree/examples/compose.config.yaml" || stop "the example has signing.url"
awk '/^<!-- end of what scripts\/test-image.sh runs/ { on = 0 }
	on && /^```$/ { block = 0 }
	on && block { print }
	on && /^```bash$/ { block = 1 }
	/^<!-- scripts\/test-image.sh runs/ { on = 1 }' "$root/README.md" >"$tmp/readme.sh"
grep -q 'compose up' "$tmp/readme.sh" || stop "the README has the commands"
# shellcheck disable=SC2016
echo 'echo "account=$account"' >>"$tmp/readme.sh"
if ! (cd "$tmp/tree" && bash -euo pipefail "$tmp/readme.sh") >"$tmp/readme.log" 2>&1; then
	cd "$tmp/tree/examples"
	docker compose logs --tail 10 >>"$tmp/readme.log" 2>&1 || true
	# Did curl give up on a server that runs but isn't ready yet?
	started=$(docker compose ps -a -q server 2>/dev/null || true)
	if [ -n "$started" ] && running "$started" && [ "$(health "$started")" != healthy ]; then
		timed_out "they start everything" "the server runs, but isn't ready; $(tail -c 3000 "$tmp/readme.log")"
	fi
	stop "they start everything" "$(tail -c 3000 "$tmp/readme.log")"
fi
ok "they start everything"
account=$(sed -n 's/^account=//p' "$tmp/readme.log")
cd "$tmp/tree/examples"
secrets=$PWD/secrets
# Pasted once more, in a shell that goes on after an error. A new master key
# would make every stored document unreadable.
sed '/^docker compose up/,$d' "$tmp/readme.sh" >"$tmp/again.sh"
grep -q master_key "$tmp/again.sh" || stop "the README makes the secrets before it starts the server"
before=$(sha256sum "$secrets"/*)
for shell in bash zsh; do
	command -v "$shell" >/dev/null || continue
	(cd "$tmp/tree" && "$shell" "$tmp/again.sh") >"$tmp/again.log" 2>&1 || true
	same "a second run keeps the secrets ($shell)" "$(sha256sum "$secrets"/*)" "$before"
done
base=https://localhost:$SIGNXLINE_PORT
container() { docker compose ps -a -q "$1"; }
server=$(container server)
gotenberg=$(container gotenberg)
postgres=$(container postgres)

wait_health "the server is healthy" "$server" healthy
same "it runs as user 10001 there too" \
	"$(inside "$server" 'cat /proc/1/status' | awk '/^Uid:/ { print $2 }')" 10001
same "its root is mounted read-only there too" "$(root_mount "$server")" ro
same "the server has no capability" "$(capabilities "$server")" "$no_capabilities"
same "the server can't get new privileges" "$(new_privileges "$server")" 1
same "Gotenberg has no capability" "$(capabilities "$gotenberg")" "$no_capabilities"
same "Gotenberg can't get new privileges" "$(new_privileges "$gotenberg")" 1

# Every place where a secret could show. The values are looked for, not names.
for c in $(docker compose ps -a -q); do
	docker inspect "$c"
	docker logs "$c" 2>&1
	docker exec "$c" sh -c 'cat /proc/1/environ; env' 2>/dev/null | tr '\0' '\n' || true
done >"$tmp/shown"
docker compose config >>"$tmp/shown"
check "no secret in an environment, docker inspect, the logs or the configuration" \
	python3 - "$tmp/shown" "$secrets" <<'PY'
import pathlib, sys
from urllib.parse import quote
shown = pathlib.Path(sys.argv[1]).read_text(errors="replace")
if shown.count("POSTGRES_PASSWORD_FILE") < 2 or "/run/secrets/db_password" not in shown:
    sys.exit("the containers were not read")
found = []
for name in ["master_key", "db_password", "admin_password", "tls.key"]:
    lines = [l for l in (pathlib.Path(sys.argv[2]) / name).read_text().split("\n") if l and "-----" not in l]
    if not lines or min(map(len, lines[:1])) < 20:
        sys.exit(f"{name} is no secret")
    for line in (line for line in lines if len(line) >= 20):
        # As it is, and as it is in a URL; `+` may stay there.
        forms = {line, quote(line, safe=""), quote(line, safe="+")}
        if any(form in shown or form.replace("%2F", "%2f").replace("%2B", "%2b") in shown for form in forms):
            found.append(name)
if found:
    sys.exit(f"found: {sorted(set(found))}")
PY

echo "== An envelope"

run() { docker compose run --rm -T "$@" 2>>"$tmp/run.log"; }
sql() { docker exec "$postgres" psql -U signxline -Atc "$1"; }
openssl genrsa -out "$tmp/app.key" 2048 2>/dev/null
openssl rsa -in "$tmp/app.key" -pubout -out "$tmp/app.pub" 2>/dev/null
chmod a+r "$tmp/app.pub"
user=$(sql "SELECT id FROM app_user" | head -1)
key=$(run server integration-key create --account "$account" --name Test)
run -v "$tmp/app.pub:/app.pub:ro,z" server integration-key rsa add --key "$key" --pem /app.pub >/dev/null
run server consent grant --user "$user" --key "$key" --scope signature impersonation
b64() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }
now=$(date +%s)
claims=$(printf '{"iss":"%s","sub":"%s","aud":"localhost","iat":%d,"exp":%d,"scope":"signature impersonation"}' \
	"$key" "$user" "$now" "$((now + 600))" | b64)
unsigned=$(printf '{"alg":"RS256","typ":"JWT"}' | b64).$claims
assertion=$unsigned.$(printf %s "$unsigned" | openssl dgst -sha256 -sign "$tmp/app.key" | b64)
# api <curl arguments...>: writes the answer to answer.json, and sets `status`.
api() {
	local code=0
	rm -f "$tmp/answer.json"
	status=$(curl -sS --cacert "$secrets/ca.crt" --max-time 300 -o "$tmp/answer.json" -w '%{http_code}' "$@") || code=$?
	[ "$code" -ne 28 ] || timed_out "the server answers" "nothing after 5 minutes"
}
# The HTML starts the app. Its script exchanges the made-up link for
# unknown_link and displays the corresponding message.
fake=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa
api "$base/s/$fake"
same "the signing page opens" "$status" 200
asset=$(sed -n 's|.*src="\(/signing/assets/[a-zA-Z0-9_.-]*\.js\)".*|\1|p' "$tmp/answer.json")
[ -n "$asset" ] || stop "the signing page names its script"
api "$base$asset"
same "the signing script loads" "$status" 200
grep -qF 'This link doesn' "$tmp/answer.json" || stop "the signing script explains an invalid link"
api "$base/signing/api/sessions" -H "Origin: $base" -H 'X-Signxline-Signing: 1' \
	-H 'Content-Type: application/json' -d "{\"kind\":\"link\",\"token\":\"$fake\"}"
same "the made-up link does not work" "$status" 404
grep -qF unknown_link "$tmp/answer.json" || stop "the signing API reports an unknown link"

api "$base/oauth/token" --data-urlencode grant_type=urn:ietf:params:oauth:grant-type:jwt-bearer \
	--data-urlencode "assertion=$assertion"
token=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1]))["access_token"])' "$tmp/answer.json" 2>/dev/null) \
	|| stop "a program gets a token" "$status $(cat "$tmp/answer.json" 2>&1)"
ok "a program gets a token"

# Writes the requests plain.json, html.json, chinese.json, hostile.json and small.json.
python3 - "$tmp" <<'PY'
import base64, json, sys, zlib
def pdf(content, filters):
    objects = [b"<</Type/Catalog/Pages 2 0 R>>", b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
               b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<<>>/Contents 4 0 R>>",
               b"<<%s/Length %d>>stream\n%s\nendstream" % (filters, len(content), content)]
    out, offsets = b"%PDF-1.7\n", []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj%s\nendobj\n" % (number, body)
    xref = len(out)
    out += b"xref\n0 5\n0000000000 65535 f \n" + b"".join(b"%010d 00000 n \n" % o for o in offsets)
    return out + b"trailer<</Size 5/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % xref
# A few KB that decode to a few MB, which no limit on sizes catches, but every line
# of it fills the whole page.
def drawing(lines):
    return pdf(zlib.compress(b"0 0 612 792 re f\n" * lines, 9), b"/Filter/FlateDecode")
def request(name, extension, content, signer="A Signer"):
    return {"emailSubject": name, "status": "sent",
            "documents": [{"documentId": "1", "name": name, "fileExtension": extension,
                           "documentBase64": base64.b64encode(content).decode()}],
            "recipients": {"signers": [{"recipientId": "1", "routingOrder": "1",
                                        "name": signer, "email": "signer@example.test"}]}}
for name, body in {"plain": request("plain", "pdf", pdf(b"0 0 m 100 100 l S", b"")),
                   "chinese": request("chinese", "pdf", pdf(b"0 0 m 100 100 l S", b""), "李"),
                   "html": request("html", "html", b"<p>Hello</p>"),
                   "hostile": request("hostile", "pdf", drawing(500000)),
                   "small": request("small", "pdf", drawing(10))}.items():
    json.dump(body, open(f"{sys.argv[1]}/{name}.json", "w"))
PY
# create <request>: sets `status` and `envelope`. The request has an ID of its own
# in the server's log.
create() {
	api -H "Authorization: Bearer $token" -H "X-Request-Id: $name-$1" \
		-H 'Content-Type: application/json' --data-binary "@$tmp/$1.json" \
		"$base/restapi/v2.1/accounts/$account/envelopes"
	envelope=$(python3 -c 'import json, sys; print(json.load(open(sys.argv[1])).get("envelopeId", ""))' \
		"$tmp/answer.json" 2>/dev/null || true)
}
create plain
same "an envelope can be sent" "$status" 201
same "it is a row in that PostgreSQL" \
	"$(sql "SELECT count(*) FROM envelope WHERE id::text = '$envelope'")" 1
# A send tries out the finished files, and is refused if a name can't be written.
create chinese
same "a name in Chinese can be written" "$status" 201
create html
same "Gotenberg converts a document for it" "$status" 201

echo "== A hostile PDF"

since=$(docker inspect -f '{{.State.StartedAt}}' "$server")
create hostile
same "the worker's limits stop it" "$status $(python3 -c \
	'import json, sys; print(json.load(open(sys.argv[1])).get("errorCode"))' "$tmp/answer.json" 2>&1 || true)" \
	"400 PDF_VALIDATION_FAILED"
# The PDF library refuses files too, and a worker can also crash. So the log of
# this very request must name one of the worker's limits.
docker logs "$server" >"$tmp/server.log" 2>&1
python3 - "$tmp/server.log" "$name-hostile" >"$tmp/stopped" <<'PY'
import json, sys
for line in open(sys.argv[1], errors="replace"):
    try:
        entry = json.loads(line)
    except ValueError:
        continue
    if any(sys.argv[2] in str(span.get("fields", span)) for span in entry.get("spans", [])):
        message = entry["fields"].get("message", "")
        if message.startswith("a render worker"):
            print(message)
PY
case $(cat "$tmp/stopped") in
"a render worker passed its CPU-time limit" | "a render worker passed its wall-clock limit" | \
	"a render worker aborted (allocation failed)") ok "its log says so: $(cat "$tmp/stopped")" ;;
*) bad "its log says so" "it says '$(cat "$tmp/stopped")'" ;;
esac
# A smaller drawing should still work.
create small
same "the same PDF with less in it is accepted" "$status" 201
create plain
same "the next request works" "$status" 201
same "and the server was not restarted" "$(docker inspect -f '{{.State.StartedAt}}' "$server")" "$since"

echo "== Gotenberg has no way out"

# A listener on the host, on the address the host has in a network of its own.
# Whatever has a way out reaches it, and only this machine does. Containers of
# a Podman without root have a host side of their own, so it listens there.
converter=$(docker inspect -f '{{.Config.Image}}' "$gotenberg")
docker network create "$name-outside" >/dev/null
docker network create "$name-normal" >/dev/null
docker run -d --name "$name-outside" --network "$name-outside" --entrypoint sleep "$converter" 3600 >/dev/null
gateway=$(docker inspect -f '{{range .NetworkSettings.Networks}}{{.Gateway}}{{end}}' "$name-outside")
port=$(free_port)
host_side=()
if [ -n "$podman" ] && [ "$(id -u)" -ne 0 ]; then host_side=(podman unshare --rootless-netns); fi
mkdir "$tmp/www"
echo reached >"$tmp/www/index.html"
setsid "${host_side[@]}" python3 -m http.server --directory "$tmp/www" --bind "$gateway" "$port" \
	>"$tmp/listener.log" 2>&1 &
background+=($!)
# It runs in Gotenberg's own image both times, so the first run shows that the
# second one could have reached the listener.
# shellcheck disable=SC2016
probe='timeout 30 bash -c "exec 3<>/dev/tcp/$1/$2 || exit 42; exec 2>/dev/null; printf \"GET / HTTP/1.0\r\n\r\n\" >&3 && grep -o reached <&3" || case $? in 124|137) echo timeout ;; 42) echo "no way" ;; *) echo error ;; esac'
listening=$SECONDS
while true; do
	reached=$(docker run --rm --network "$name-normal" --entrypoint bash "$converter" \
		-c "$probe" probe "$gateway" "$port" 2>"$tmp/probe.log")
	[ "$reached" = reached ] && break
	kill -0 "${background[-1]}" 2>/dev/null || break
	[ $((SECONDS - listening)) -lt 300 ] \
		|| timed_out "a container on a normal network reaches a listener outside" "not in 5 minutes; $(cat "$tmp/probe.log" "$tmp/listener.log")"
	sleep 1
done
if [ "$reached" = reached ]; then
	ok "a container on a normal network reaches a listener outside"
	result=$(docker exec -e LC_ALL=C "$gotenberg" bash -c "$probe" probe "$gateway" "$port" 2>"$tmp/isolated.log")
	# "Connection refused" would mean that it got there, and other errors say nothing.
	if [ "$result" = "no way" ] && ! grep -qE 'Network is unreachable|No route to host' "$tmp/isolated.log"; then
		result="another error: $(cat "$tmp/isolated.log")"
	fi
	if [ "$result" = timeout ]; then timed_out "Gotenberg outbound probe" "no answer in 30 seconds"; fi
	same "Gotenberg doesn't" "$result" "no way"
else
	bad "a container on a normal network reaches a listener outside" \
		"so nothing is shown about Gotenberg; $(cat "$tmp/probe.log" "$tmp/listener.log")"
fi
networks=$(docker inspect -f '{{range $n, $_ := .NetworkSettings.Networks}}{{$n}} {{end}}' "$gotenberg")
same "it is on one network only" "$networks" "${name}_convert "
same "which is internal" "$(docker network inspect -f '{{.Internal}}' "${name}_convert")" true
if [ -z "$podman" ]; then
	same "and isolated from the host" "$(docker network inspect \
		-f '{{index .Options "com.docker.network.bridge.gateway_mode_ipv4"}}' "${name}_convert")" isolated
fi

echo "== Without its database"

docker compose stop -t 5 postgres >/dev/null 2>&1
wait_health "the health check turns red" "$server" unhealthy

ended=1
if [ "$failed" -ne 0 ]; then
	echo "The image did not pass." >&2
	exit 1
fi
echo "Passed."
