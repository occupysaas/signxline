#!/usr/bin/env bash
# Tests for scripts/release-tags.sh. Builds a throwaway repository and asks for
# the names of a version once per case.
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/release-tags.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fails=0

git init -q --bare "$tmp/remote"
git init -q -b main "$tmp/repo"
cd "$tmp/repo"
git config user.email t@example.invalid
git config user.name t
git config commit.gpgsign false
git config tag.gpgsign false
git remote add origin "$tmp/remote"
git commit -q --allow-empty -m one
one=$(git rev-parse HEAD)
git commit -q --allow-empty -m two
two=$(git rev-parse HEAD)
git push -q origin main

# tags [<name>...]: the remote has these tags on the first commit and no others.
# The clone never has any, as it may be older than the remote's tags.
tags() {
	rm -rf "$tmp/remote/refs/tags" "$tmp/remote/packed-refs"
	git push -q origin "$two:refs/heads/main"
	for tag in "$@"; do git push -q origin "$one:refs/tags/$tag"; done
}

# expect <name> <want-exit> <want-output> <must-be-in-errors> <arguments...>
expect() {
	local name=$1 want=$2 output=$3 has=$4 got=0 out
	shift 4
	out=$("$script" "$@" 2>"$tmp/errors") || got=$?
	if [ "$got" -ne "$want" ]; then
		echo "FAIL $name: exit $got, not $want"
	elif [ "$out" != "$output" ]; then
		echo "FAIL $name: it printed '$out', not '$output'"
	elif [ -n "$has" ] && ! grep -qF -- "$has" "$tmp/errors"; then
		echo "FAIL $name: '$has' is not in its errors"
	else
		echo "ok   $name"
		return
	fi
	sed 's/^/     /' "$tmp/errors"
	fails=$((fails + 1))
}
# is <latest> <image tag>...
is() { local latest=$1; shift; printf 'image_tags=%s\nlatest=%s' "$*" "$latest"; }

tags
expect first 0 "$(is true 0.1.0 0.1 latest)" "" 0.1.0 "$two"
expect first-pre-release 0 "$(is false 0.1.0-rc.1)" "" 0.1.0-rc.1 "$two"
tags v0.1.0 v0.1.9 v0.2.0
expect newest 0 "$(is true 0.2.1 0.2 latest)" "" 0.2.1 "$two"
expect by-number 0 "$(is true 0.10.0 0.10 latest)" "" 0.10.0 "$two"
expect patch-of-an-older-one 0 "$(is false 0.1.10 0.1)" "" 0.1.10 "$two"
expect older-patch-than-tagged 0 "$(is false 0.1.8)" "" 0.1.8 "$two"
expect pre-release-of-the-newest 0 "$(is false 0.3.0-rc.1)" "" 0.3.0-rc.1 "$two"
tags v0.9.0 v0.10.0
expect older-by-number 0 "$(is false 0.9.1 0.9)" "" 0.9.1 "$two"

# What doesn't count: pre-releases, the desktop app's tags, and others.
tags v0.1.0 v0.2.0-rc.1 desktop-v9.0.0 v9 v9.0 v9.0.0.0 vx/v9.0.0
expect other-tags 0 "$(is true 0.1.1 0.1 latest)" "" 0.1.1 "$two"

# This version's own tag: a job that is run again.
tags v0.1.0
expect own-tag-here 0 "$(is true 0.1.0 0.1 latest)" "" 0.1.0 "$one"
expect own-tag-elsewhere 1 "" "v0.1.0 is on another commit, $one" 0.1.0 "$two"
tags v0.1.0-rc.1
expect own-pre-release-tag-elsewhere 1 "" "v0.1.0-rc.1 is on another commit" 0.1.0-rc.1 "$two"
tags
git tag -a -m x v0.1.0 "$one"
git push -q origin v0.1.0
git tag -d v0.1.0 >/dev/null
expect annotated-tag-here 0 "$(is true 0.1.0 0.1 latest)" "" 0.1.0 "$one"
expect annotated-tag-elsewhere 1 "" "is on another commit, $one" 0.1.0 "$two"
# Run again after a newer release came out.
tags v0.1.0 v0.1.1 v0.2.0
expect again-later 0 "$(is false 0.1.0)" "" 0.1.0 "$one"

# Fake the registry. Only the multi-platform digest may be re-tagged.
fake=sha256:$(printf '%064d' 1)
docker() {
	case "$*" in
	"buildx imagetools inspect example:0.1.0 --format "*) echo "{\"digest\":\"$fake\"}" ;;
	"buildx imagetools create "*) echo "$*" >> "$tmp/writes" ;;
	*) return 1 ;;
	esac
}
export -f docker
export tmp fake
promote() { "$script" 0.1.0 "$one" "example@${1:-$fake}"; }
: > "$tmp/writes"
promote
[ ! -s "$tmp/writes" ]
tags v0.1.0 v0.2.0
promote
[ "$(cat "$tmp/writes")" = "buildx imagetools create --tag example:0.1 example@$fake" ]
tags v0.1.0
: > "$tmp/writes"
promote
[ "$(cat "$tmp/writes")" = "buildx imagetools create --tag example:0.1 --tag example:latest example@$fake" ]
tags v0.1.0-rc.1
: > "$tmp/writes"
"$script" 0.1.0-rc.1 "$one" "example@$fake"
tags
if promote 2>"$tmp/error"; then exit 1; fi
grep -q 'Missing published tag' "$tmp/error"
# The version's name holds another image by now, or no digest is given.
tags v0.1.0
if promote "sha256:$(printf '%064d' 2)" 2>"$tmp/error"; then exit 1; fi
grep -q 'not the published' "$tmp/error"
if "$script" 0.1.0 "$one" example 2>"$tmp/error"; then exit 1; fi
grep -q usage "$tmp/error"
[ ! -s "$tmp/writes" ]

expect no-version 2 "" "is not a version" 0.1 "$one"
expect no-commit 2 "" "is not a commit" 0.1.0 main
expect no-arguments 2 "" "usage:"
git remote set-url origin "$tmp/nowhere"
expect no-remote 2 "" "can't list the tags" 0.1.0 "$one"

if [ "$fails" -gt 0 ]; then
	echo "$fails case(s) failed"
	exit 1
fi
echo "all cases passed"
