#!/usr/bin/env bash
# Checks a PDF against PDF/A-2b with veraPDF, in a container without a network.
# usage: tests/validators/verapdf.sh <pdf>
# Prints one JSON line: {"validator", "verdict", "profile", "detail"}
# Exit 0: the file is PDF/A-2b. 1: it isn't. 2: wrong usage, or no answer.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"

[ $# -eq 1 ] && [ -f "$1" ] || {
  echo "usage: verapdf.sh <pdf>" >&2
  exit 2
}
pdf="$(realpath "$1")"

image="$("$here/image.sh" verapdf)" || exit 2
code=0
# The image has a user of its own, who can't read a file that only its owner may read.
# One line "PASS <file> 2b" or "FAIL <file> 2b", with -v the failed rules after it.
out="$(docker run --rm --pull never --user 0 --network none -v "$pdf:/in/file.pdf:ro" "$image" \
  --flavour 2b --format text -v /in/file.pdf)" || code=$?
rules="$(grep -oE '[0-9]+(\.[0-9]+)+-[0-9]+' <<<"$out" | sort -u | paste -sd' ' || true)"
case "$out" in
  "PASS /in/file.pdf"*) verdict=pass ;;
  "FAIL /in/file.pdf"*) verdict=fail ;;
  *)
    echo "veraPDF gave no answer (exit code $code): $out" >&2
    exit 2
    ;;
esac
printf '{"validator": "verapdf", "verdict": "%s", "profile": "PDF/A-2b", "detail": "%s"}\n' \
  "$verdict" "${rules:+failed rules: $rules}"
[ "$verdict" = pass ]
