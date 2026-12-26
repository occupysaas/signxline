#!/usr/bin/env bash
# Runs DocuSign's own test of a scenario:
#
#   suite <scenario>
#
# Prints a line of JSON for each test that ran: `{"name", "result"}`, with
# `pass` or `fail`, and `error` if it failed. Whatever else is said goes to
# stderr. pins.toml says which tests these must be.
set -euo pipefail

case "${1:-}" in
  1) file=envelopeTests filter='sendEnvelopeForEmbeddedSigning method should' ;;
  2) file=envelopeTests filter='signViaEmail method creates' ;;
  10) file=templateTests filter='setTabValues method should' ;;
  *) echo "no suite for scenario ${1:-}" >&2; exit 2 ;;
esac

# The settings that test/testConfig.js reads if there is no appsettings.json.
app() { node -p 'require("/trust/app.json")[process.argv[1]]' "$1"; }
CLIENT_ID="$(app integrationKey)"
USER_ID="$(app user)"
PRIVATE_KEY="$(cat /trust/app.key)"
export CLIENT_ID USER_ID PRIVATE_KEY
export SIGNER_EMAIL=suite@example.test SIGNER_NAME='Conformance Signer' APP_URL="${APP_URL:-http://localhost:3000}"

# The tests name their files from the root of the repository. `json-stream` is
# Mocha's own reporter: `["pass", {…}]` for each test.
cd /source
node /node_modules/mocha/bin/mocha.js --no-config --no-package --exit --reporter json-stream \
  --fgrep "$filter" "test/$file.js" |
  node -e '
    require("readline").createInterface({ input: process.stdin }).on("line", (line) => {
      const [, result] = line.match(/^\["(pass|fail)",/) ?? [];
      if (!result) return console.error(line);
      const [, { title, err }] = JSON.parse(line);
      console.log(JSON.stringify({ name: title, result, error: err }));
    });'
