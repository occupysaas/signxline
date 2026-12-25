#!/usr/bin/env bash
# Leaves only the compiled dependencies in a build folder, so that CI can keep it. The code
# of this repository is compiled again on each run anyway, and the test programs are large.
set -euo pipefail
debug="${1:?the build folder}/debug"
rm -rf "$debug/incremental" "$debug/examples"
rm -rf "$debug"/.fingerprint/signxline* "$debug"/build/signxline*
find "$debug" -maxdepth 1 -type f -delete
find "$debug/deps" -type f \
  \( -name '*signxline*' -o -executable ! -name '*.so' \) -delete
