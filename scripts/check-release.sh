#!/usr/bin/env bash
# Usage: scripts/check-release.sh [<folder>]
#        scripts/check-release.sh --notes <version> [<folder>]
# Says which version a push to the branch `release` would publish
# (docs/server-release.md). <folder> is the clone to look at, by default this
# one. That is the version of the topmost heading of CHANGELOG.md that has one:
#
#   ## [0.1.0]     or     ## [0.1.0-rc.1] - 2026-12-25
#
# It prints these lines for $GITHUB_OUTPUT, and why on standard error:
#
#   version=0.1.0-rc.1     empty if there is nothing to release
#   prerelease=true        whether the version has a hyphen
#
# There is nothing to release if CHANGELOG.md has only "Unreleased", or if the
# clone has the tag v<version> already. It fails on:
# - a CHANGELOG.md without a heading "## [...]", or whose topmost version is
#   none (https://semver.org; one with "+" is refused, as an image can't have
#   it in its tag), is there twice, or has nothing written under it;
# - a version that isn't the one in Cargo.toml, [workspace.package], or that
#   isn't in one of the lock files: `cargo build --locked` would fail.
#
# With --notes it prints what CHANGELOG.md says under <version>.
#
# Exit status: 0, 1 for a problem, 2 if it could not look.
set -euo pipefail
# [a-z] below means ASCII only in the C locale.
export LC_ALL=C

usage='usage: check-release.sh [--notes <version>] [<folder>]'
notes=
if [ "${1:-}" = --notes ]; then
	notes=${2:?$usage}
	shift 2
fi
folder=${1:-$(dirname "$0")/..}
if [ $# -gt 1 ] || [ "${folder#-}" != "$folder" ]; then
	echo "$usage" >&2
	exit 2
fi
cd "$folder"
# Those with the server's crates in them, whose versions they repeat.
locks=(Cargo.lock crates/*/fuzz/Cargo.lock)

fail() {
	echo "::error::$1" >&2
	exit 1
}

for file in CHANGELOG.md Cargo.toml; do
	if [ ! -f "$file" ]; then
		echo "::error::there is no $file in $PWD" >&2
		exit 2
	fi
done

# section <version>: the lines under its heading, without empty ones around.
section() {
	awk -v head="## [$1]" '
		/^## / { on = 0 }
		on && (/[^ \t\r]/ || text) { text = text $0 "\n" }
		index($0, head) == 1 { on = 1 }
		END { sub(/[ \t\r\n]+$/, "", text); if (text != "") print text }' CHANGELOG.md
}

if [ -n "$notes" ]; then
	text=$(section "$notes")
	[ -n "$text" ] || fail "CHANGELOG.md says nothing under [$notes]"
	printf '%s\n' "$text"
	exit
fi

# The names in the brackets of all headings, from the top. A heading without
# them would be overlooked, so it is an error.
headings=$(awk '/^## / { sub(/\r$/, ""); print }' CHANGELOG.md)
[ -n "$headings" ] || fail 'CHANGELOG.md has no heading "## [Unreleased]" or "## [<version>]"'
version=
seen=
while IFS= read -r heading; do
	if ! [[ $heading =~ ^'## ['([^][]+)']'(' - '[0-9]{4}-[0-9]{2}-[0-9]{2})?$ ]]; then
		fail "CHANGELOG.md: the heading '$heading' is not '## [<version>]', with ' - <year>-<month>-<day>' after it or nothing"
	fi
	name=${BASH_REMATCH[1]}
	if [ "$name" = Unreleased ]; then
		[ -z "$seen" ] || fail "CHANGELOG.md: [Unreleased] must be the first heading"
	elif [ -z "$version" ]; then
		version=$name
	elif [ "$name" = "$version" ]; then
		fail "CHANGELOG.md has the version $version twice"
	fi
	seen=1
done <<<"$headings"

# nothing <why>: there is nothing to release.
nothing() {
	echo "$1: nothing to release." >&2
	printf 'version=\nprerelease=false\n'
	exit
}

[ -n "$version" ] || nothing "CHANGELOG.md has no version yet, only [Unreleased]"

number='(0|[1-9][0-9]*)'
part='(0|[1-9][0-9]*|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*)'
if ! [[ $version =~ ^$number\.$number\.$number(-$part(\.$part)*)?$ ]]; then
	fail "CHANGELOG.md: '$version' is not a version such as 1.2.3 or 1.2.3-rc.1"
fi
[ -n "$(section "$version")" ] || fail "CHANGELOG.md says nothing under [$version]"

cargo=$(awk '/^\[/ { on = $0 ~ /^\[workspace\.package\]/ }
	on && /^version[ \t]*=/ { split($0, v, "\""); print v[2]; exit }' Cargo.toml)
[ "$cargo" = "$version" ] \
	|| fail "CHANGELOG.md has the version $version, but Cargo.toml has '$cargo' in [workspace.package]"
for lock in "${locks[@]}"; do
	[ -f "$lock" ] || continue
	# Of the crates of this workspace: they have no source.
	other=$(awk -v want="$version" '
		function look() { if (name ~ /^signxline(-|$)/ && name !~ /-fuzz$/ && !source && version != want) print name " " version }
		/^\[\[package\]\]/ { look(); name = version = source = "" }
		/^name = / { split($0, v, "\""); name = v[2] }
		/^version = / { split($0, v, "\""); version = v[2] }
		/^source = / { source = 1 }
		END { look() }' "$lock")
	[ -z "$other" ] || fail "$lock is not for version $version: it has $(echo "$other" | head -1). See docs/server-release.md"
done

if ! tag=$(git tag --list "v$version"); then
	echo "::error::git can't list the tags" >&2
	exit 2
fi
[ -z "$tag" ] || nothing "The tag v$version exists already"

prerelease=false
if [[ $version == *-* ]]; then prerelease=true; fi
echo "Version $version is to be released." >&2
printf 'version=%s\nprerelease=%s\n' "$version" "$prerelease"
