#!/usr/bin/env bash
# Seals test files with signxline-seal and checks that both validators judge each
# one as expected, and that each bad file fails for its own reason.
# usage: tests/validators/run-table.sh
# Run it with `make test-validators`. See README for Chromium setup.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
(cd "$here/../.." && cargo run --quiet --locked -p signxline-seal --example validator_cases -- "$work" --server)

failed=0

problem() {
  echo "  PROBLEM: $1"
  failed=$((failed + 1))
}

# row <case> <level> <want> <what pyHanko's line has> <what the DSS line has>
# <want> is pass, fail, or only-pyhanko or only-dss if just that one passes.
# The last two are extended regular expressions, matched against the JSON line.
row() {
  local case="$1" level="$2" want="$3" dir="$work/$1" out exit_code=0 name pattern line verdict
  echo "== $case, asked for $level: $want"
  out="$("$here/validate.sh" "$dir/file.pdf" --trust "$dir/trust" --crl "$dir/crl" --level "$level")" || exit_code=$?
  printf '%s\n' "$out"
  case "$want/$exit_code" in
    pass/0 | fail/1 | only-*/1) ;;
    *) problem "exit code $exit_code" ;;
  esac
  for name in pyhanko dss; do
    if [ "$name" = pyhanko ]; then pattern="$4"; else pattern="$5"; fi
    line="$(grep "^{\"validator\": *\"$name\"" <<<"$out" || true)"
    case "$want" in
      pass | "only-$name") verdict=pass ;;
      *) verdict=fail ;;
    esac
    grep -qE "\"verdict\": *\"$verdict\"" <<<"$line" || problem "$name should $verdict"
    grep -qE "$pattern" <<<"$line" || problem "$name doesn't say: $pattern"
  done
}

# unusable <trust|crl>: a certificate or list that can't be read says nothing
# about the file, so no validator may judge it.
unusable() {
  local dir="$work/unusable-$1" out exit_code=0 name
  echo "== an unreadable file in $1: neither judges"
  cp -r "$work/sealed" "$dir"
  if [ "$1" = crl ]; then
    head -c 200 "$work/sealed/crl/seal.crl" >"$dir/crl/seal.crl" # cut off
  else
    echo junk >"$dir/trust/junk"
  fi
  out="$("$here/validate.sh" "$dir/file.pdf" --trust "$dir/trust" --crl "$dir/crl" --level B-B 2>&1)" || exit_code=$?
  printf '%s\n' "$out"
  [ "$exit_code" -eq 2 ] || problem "exit code $exit_code"
  for name in pyhanko dss; do
    grep -q "^$name didn't run (exit code 2)" <<<"$out" || problem "$name should not judge"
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
row sealed-p384 B-B pass '"level": *"B-B"' '"level": *"B-B".*"signature: TOTAL_PASSED"'
# The server's own authority and list, both from the day before, and a new
# account: its first file passes at once, and fails once its key is revoked.
row new-account B-B pass '"level": *"B-B"' '"level": *"B-B".*"signature: TOTAL_PASSED"'
row new-account-revoked B-B fail 'REVOKED' 'REVOKED_NO_POE.*The certificate is revoked'
row timestamped B-T pass '"level": *"B-T"' '"level": *"B-T".*"signature: TOTAL_PASSED"'
row sealed B-T fail 'level is B-B, wanted B-T' 'level is B-B, wanted B-T.*TOTAL_PASSED'
row changed B-B fail 'HASH_FAILURE' 'HASH_FAILURE'
row foreign B-B fail 'NO_CERTIFICATE_CHAIN_FOUND' 'NO_CERTIFICATE_CHAIN_FOUND'
row revoked B-B fail 'REVOKED' 'REVOKED_NO_POE.*The certificate is revoked'
# Without the authority's list nothing passes, so the lists really are checked.
row no-list B-B fail 'no revocation information could be found' 'No revocation data found'
# A list from before the certificate, a list past its end, and one from a clock
# that is ahead. The validators don't agree on them.
row old-list B-B only-pyhanko 'VALID, TRUSTED' "issued before the certificate's issuance time"
row expired-list B-B only-dss 'TRY_LATER' 'TOTAL_PASSED'
row future-list B-B only-dss 'CRL is too recent' 'TOTAL_PASSED'
row wrong-timestamp B-T fail 'timestamp: HASH_FAILURE' 'timestamp: FAILED/HASH_FAILURE'

unusable trust
unusable crl

# A seal doesn't break PDF/A. Rule 6.6.2.1 asks for the metadata.
pdfa timestamped pass '"detail": ""'
pdfa not-pdfa fail 'failed rules: 6\.6\.2\.1-1"'

# M1 downloads both documents and both combinations. Only the certificate
# claims PDF/A. Keep the other verdicts in the log whatever the result.
for level in B-B B-T; do
  timestamp=none
  if [ "$level" = B-T ]; then timestamp=passed; fi
  printf -v pattern '"level": *"%s".*"timestamp": *"%s"' "$level" "$timestamp"
  for kind in 1 2 combined with-certificate certificate; do
    pdf="$level/$kind"
    row "$pdf" "$level" pass "$pattern" "$pattern.*signature: TOTAL_PASSED"
    if [ "$kind" = certificate ]; then
      pdfa "$pdf" pass '"detail": ""'
    else
      "$here/verapdf.sh" "$work/$pdf/file.pdf" || echo "veraPDF exit $? for $pdf (informational)"
    fi
  done
done

if [ "$failed" -ne 0 ]; then
  echo "$failed problem(s)" >&2
  exit 1
fi
echo "all rows as expected"
