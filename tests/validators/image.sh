#!/usr/bin/env bash
# Prints the name of a validator's image, and builds the image if there is none
# for the current files. Building needs the network; running never does.
# usage: tests/validators/image.sh pyhanko|dss|verapdf
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"

# The tag is a hash of the folder, so an image never belongs to older files.
cd "$here/$1"
tag="$(find . -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum | sha256sum | cut -c1-16)"
image="localhost/signxline-validator-$1:$tag"
if ! docker image inspect "$image" >/dev/null 2>&1; then
  if [ "${VALIDATORS_OFFLINE:-}" = 1 ]; then echo "Missing prepared image $image" >&2; exit 2; fi
  echo "building $image" >&2
  docker build -t "$image" . >&2
fi
echo "$image"
