#!/usr/bin/env bash
# Runs DocuSign's own test of a scenario:
#
#   suite <scenario>
#
# Prints a line of JSON for each test that ran: `{"name", "result"}`, with
# `pass` or `fail`, and `error` if it failed. One that was skipped is told as a
# failure. Whatever else is said goes to stderr. pins.toml says which tests these
# must be.
set -euo pipefail

case "${1:-}" in
  1) test=test_embedded_signing_worker ;;
  2) test=test_sign_via_email ;;
  10) test=test_set_tab_values ;;
  *) echo "no suite for scenario ${1:-}" >&2; exit 2 ;;
esac

# The settings that app/tests/test_config.py reads. The key is in app/private.key.
app() { python -c 'import json, sys; print(json.load(open("/trust/app.json"))[sys.argv[1]])' "$1"; }
CLIENT_ID="$(app integrationKey)"
USER_ID="$(app user)"
export CLIENT_ID USER_ID
export SIGNER_EMAIL=signer@example.test SIGNER_NAME='Conformance Signer'

# The tests name their files from the root of the repository. They are written for
# Python's own unittest, which tells its results to an object.
cd /source
python - "app.tests.esign_tests.Testing.$test" <<'PY'
import contextlib
import json
import sys
import traceback
import unittest

out = sys.stdout


class Lines(unittest.TestResult):
    passed = failed = 0

    def tell(self, test, error=None):
        # What fails before a test starts, such as the sign-in, has only an ID.
        name = getattr(test, "_testMethodName", None) or test.id()
        line = {"name": name, "result": "fail" if error else "pass"}
        if error:
            self.failed += 1
            line["error"] = error
        else:
            self.passed += 1
        print(json.dumps(line, separators=(",", ":")), file=out, flush=True)

    def addSuccess(self, test):
        self.tell(test)

    def addError(self, test, err):
        kind, value, _ = err
        self.tell(test, {"message": f"{kind.__name__}: {value}", "stack": "".join(traceback.format_exception(*err))})

    addFailure = addExpectedFailure = addError

    def addSubTest(self, test, subtest, err):
        if err:
            self.addError(test, err)

    def addSkip(self, test, reason):
        self.tell(test, {"message": f"skipped: {reason}"})

    def addUnexpectedSuccess(self, test):
        self.tell(test, {"message": "passed, which it was expected not to"})


result = Lines()
with contextlib.redirect_stdout(sys.stderr):
    unittest.defaultTestLoader.loadTestsFromName(sys.argv[1]).run(result)
sys.exit(0 if (result.passed, result.failed) == (1, 0) else 1)
PY
