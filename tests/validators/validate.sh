#!/usr/bin/env bash
# Judges a sealed PDF with pyHanko and EU DSS, in containers without a network.
# usage: tests/validators/validate.sh <pdf> --trust <dir> --crl <dir> --level B-B|B-T
#   --trust  trusted certificates (PEM or DER), of the seal and the timestamps
#   --crl    current revocation lists (DER) of the same authorities
# Prints one JSON line per validator:
#   {"validator", "verdict", "level", "timestamp", "detail"}
# Exit 0: both give a full pass at exactly that level. 1: at least one doesn't.
# 2: wrong usage, a certificate or list that can't be read, or a validator that
# didn't run.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"

usage() {
  echo "usage: validate.sh <pdf> --trust <dir> --crl <dir> --level B-B|B-T" >&2
  exit 2
}

pdf="" trust="" crl="" level=""
while [ $# -gt 0 ]; do
  case "$1" in
    --trust | --crl | --level)
      [ $# -ge 2 ] || usage
      printf -v "${1#--}" '%s' "$2"
      shift 2
      ;;
    -*) usage ;;
    *)
      [ -z "$pdf" ] || usage
      pdf="$1"
      shift
      ;;
  esac
done
[ -f "$pdf" ] && [ -d "$trust" ] && [ -d "$crl" ] || usage
case "$level" in B-B | B-T) ;; *) usage ;; esac
pdf="$(realpath "$pdf")" trust="$(realpath "$trust")" crl="$(realpath "$crl")"

status=0
for name in pyhanko dss; do
  image="$("$here/image.sh" "$name")" || exit 2
  code=0
  line="$(docker run --rm --pull never --network none \
    -v "$pdf:/in/file.pdf:ro" -v "$trust:/in/trust:ro" -v "$crl:/in/crl:ro" \
    "$image" "$level")" || code=$?
  # Only a validator that ran prints its line, and the line and code must agree.
  case "$code/$line" in
    '0/{"validator": "'"$name"'", "verdict": "pass"'*) ;;
    '1/{"validator": "'"$name"'", "verdict": "fail"'*) [ "$status" -eq 2 ] || status=1 ;;
    *)
      echo "$name didn't run (exit code $code)" >&2
      status=2
      ;;
  esac
  [ -z "$line" ] || printf '%s\n' "$line"
done
exit "$status"
