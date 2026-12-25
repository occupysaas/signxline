#!/usr/bin/env bash
# Runs DocuSign's own tests of a scenario:
#
#   suite <scenario>
#
# Prints a line of JSON for each test that ran: `{"name", "result"}`, with
# `pass` or `fail`, and `error` if it failed. One that was skipped or given up is
# told as a failure. Whatever else is said goes to stderr. pins.toml says which
# tests these must be.
set -euo pipefail

case "${1:-}" in
  1) class=EmbeddedSigningTest tests='CreateEnvelope_CorrectInputValues_EnvelopeId EmbeddedSigning_CorrectInputValues_ViewUrl' ;;
  2) class=SigningViaEmailTest tests='SigningViaEmail_CorrectInputValues_EnvelopeSummary' ;;
  10) class=SetTabValuesTest tests='CreateEnvelope_CorrectInputValues_EnvelopeSummary CreateRecipientView_CorrectInputValues_ViewUrl' ;;
  *) echo "no suite for scenario ${1:-}" >&2; exit 2 ;;
esac

# The settings that tests/common/TestConfig.java reads if there is no application.json.
app() { sed -n "s/.*\"$1\":\"\([^\"]*\)\".*/\1/p" /trust/app.json; }
CLIENT_ID="$(app integrationKey)"
IMPERSONATED_USER_ID="$(app user)"
PRIVATE_KEY="$(cat /trust/app.key)"
export CLIENT_ID IMPERSONATED_USER_ID PRIVATE_KEY
export SIGNER_EMAIL=signer@example.test SIGNER_NAME='Conformance Signer'

# The tests name their files from the root of the repository.
cd /source
# shellcheck disable=SC2086 # One argument per test.
exec java @/build/options -cp "/build/tests:$(sed -n 's/^-cp //p' /build/options):/deps/junit-platform-console-standalone.jar" \
  Suite "$class" $tests
