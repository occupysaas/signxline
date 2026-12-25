#!/usr/bin/env bash
# Usage: scripts/dist.sh <program> <version> <arch> <licences> <out>
# Packs one archive of a release: signxline-<version>-linux-<arch>.tar.gz in the
# folder <out>, with a folder of the same name in it that holds the program,
# LICENSE, NOTICE, CHANGELOG.md and the two files that scripts/notices.mjs wrote
# into <licences>. The same files always give the same archive: it holds no
# user, and the time is that of the commit. Needs GNU tar.
set -euo pipefail

usage='usage: dist.sh <program> <version> <arch> <licences> <out>'
program=${1:?$usage}
version=${2:?$usage}
arch=${3:?$usage}
licences=${4:?$usage}
out=${5:?$usage}
root=$(cd "$(dirname "$0")/.." && pwd)

name=signxline-$version-linux-$arch
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/$name/licences" "$out"
install -m 755 "$program" "$tmp/$name/signxline"
install -m 644 "$root/LICENSE" "$root/NOTICE" "$root/CHANGELOG.md" "$tmp/$name/"
for file in THIRD-PARTY.txt RUST-STANDARD-LIBRARY.html; do
	[ -s "$licences/$file" ] || { echo "$licences/$file is missing or empty: run scripts/notices.mjs" >&2; exit 1; }
	install -m 644 "$licences/$file" "$tmp/$name/licences/"
done
tar -C "$tmp" --sort=name --owner=0 --group=0 --numeric-owner --format=gnu \
	--mtime="@$(git -C "$root" show -s --format=%ct HEAD)" -cf - "$name" | gzip -n -9 >"$tmp/archive"
install -m 644 "$tmp/archive" "$out/$name.tar.gz"
echo "$out/$name.tar.gz"
