#!/usr/bin/env bash
# Seals test files with the spike and checks that both validators judge each
# one as expected, and that each bad file fails for its own reason.
# usage: tests/validators/run-table.sh
# Run it with `make test-validators`. Needs Rust and Docker (or Podman).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
(cd "$here/../../spikes" && cargo run --quiet --locked -p pades -- cases "$work")

failed=0

problem() {
  echo "  PROBLEM: $1"
  failed=$((failed + 1))
}

# row <case> <level> <pass|fail> <what pyHanko's line has> <what the DSS line has>
# The last two are extended regular expressions, matched against the JSON line.
row() {
  local case="$1" level="$2" want="$3" dir="$work/$1" out exit_code=0 name pattern line
  echo "== $case, asked for $level, should $want"
  out="$("$here/validate.sh" "$dir/file.pdf" --trust "$dir/trust" --crl "$dir/crl" --level "$level")" || exit_code=$?
  printf '%s\n' "$out"
  case "$want/$exit_code" in
    pass/0 | fail/1) ;;
    *) problem "exit code $exit_code" ;;
  esac
  for name in pyhanko dss; do
    if [ "$name" = pyhanko ]; then pattern="$4"; else pattern="$5"; fi
    line="$(grep "^{\"validator\": *\"$name\"" <<<"$out" || true)"
    grep -qE "\"verdict\": *\"$want\"" <<<"$line" || problem "$name should $want"
    grep -qE "$pattern" <<<"$line" || problem "$name doesn't say: $pattern"
  done
}

# pdfa <case> <pass|fail> <what veraPDF's line has>
pdfa() {
  local out exit_code=0
  echo "== $1, PDF/A-2b, should $2"
  out="$("$here/verapdf.sh" "$work/$1/file.pdf")" || exit_code=$?
  printf '%s\n' "$out"
  case "$2/$exit_code" in
    pass/0 | fail/1) ;;
    *) problem "exit code $exit_code" ;;
  esac
  grep -qE "\"verdict\": *\"$2\"" <<<"$out" || problem "veraPDF should $2"
  grep -qE "$3" <<<"$out" || problem "veraPDF doesn't say: $3"
}

# The good files pass without a warning from DSS.
row sealed B-B pass '"level": *"B-B"' '"level": *"B-B".*"signature: TOTAL_PASSED"'
row timestamped B-T pass '"level": *"B-T"' '"level": *"B-T".*"signature: TOTAL_PASSED"'
row sealed B-T fail 'level is B-B, wanted B-T' 'level is B-B, wanted B-T.*TOTAL_PASSED'
row changed B-B fail 'HASH_FAILURE' 'HASH_FAILURE'
row foreign B-B fail 'NO_CERTIFICATE_CHAIN_FOUND' 'NO_CERTIFICATE_CHAIN_FOUND'
row revoked B-B fail 'REVOKED' 'REVOKED_NO_POE.*The certificate is revoked'
# Without the authority's list nothing passes, so the lists really are checked.
row no-list B-B fail 'no revocation information could be found' 'No revocation data found'
row wrong-timestamp B-T fail 'timestamp: HASH_FAILURE' 'timestamp: FAILED/HASH_FAILURE'

# A seal doesn't break PDF/A. Rule 6.6.2.1 asks for the metadata.
pdfa timestamped pass '"detail": ""'
pdfa not-pdfa fail 'failed rules: 6\.6\.2\.1-1"'

if [ "$failed" -ne 0 ]; then
  echo "$failed problem(s)" >&2
  exit 1
fi
echo "all rows as expected"
