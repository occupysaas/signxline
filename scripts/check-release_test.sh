#!/usr/bin/env bash
# Tests for scripts/check-release.sh. Builds a throwaway repository and runs
# the check on it once per case.
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/check-release.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fails=0

mkdir -p "$tmp/repo/crates/x/fuzz"
cd "$tmp/repo"
git init -q -b main .
git config user.email t@example.invalid
git config user.name t
git config commit.gpgsign false
git config tag.gpgsign false
git commit -q --allow-empty -m base

# lock <version>: a lock file with a crate of ours and others.
lock() {
	cat <<TOML
version = 4

[[package]]
name = "serde"
version = "1.0.0"
source = "registry+https://github.com/rust-lang/crates.io-index"

[[package]]
name = "signxline-core"
version = "$1"
dependencies = [
 "serde",
]

[[package]]
name = "signxline-core-fuzz"
version = "0.0.0"
TOML
}

# tree <cargo-version> <changelog>: the files of a case. The changelog is
# given with \n for its line ends.
tree() {
	cat >Cargo.toml <<TOML
[workspace]
members = []

[workspace.dependencies]
serde = { version = "9.9.9" }

[workspace.package]
version = "$1"
edition = "2024"

[package]
version = "8.8.8"
TOML
	lock "$1" >Cargo.lock
	lock "$1" >crates/x/fuzz/Cargo.lock
	printf '%b' "$2" >CHANGELOG.md
}

# expect <name> <want-exit> <want-output> <must-be-in-errors> [<arguments...>]
# A wanted output of "-" is any.
expect() {
	local name=$1 want=$2 output=$3 has=$4 got=0 out
	shift 4
	out=$("$script" "$@" 2>"$tmp/errors") || got=$?
	if [ "$got" -ne "$want" ]; then
		echo "FAIL $name: exit $got, not $want"
	elif [ "$output" != - ] && [ "$out" != "$output" ]; then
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

none=$'version=\nprerelease=false'
is() { printf 'version=%s\nprerelease=%s' "$1" "$2"; }
top='# Changelog\n\nWords.\n\n## [Unreleased]\n\n'

tree 0.1.0 "$top- New.\n"
expect only-unreleased 0 "$none" "no version yet" "$PWD"
tree 0.1.0 "$top"
expect empty-unreleased 0 "$none" "no version yet" "$PWD"

tree 0.1.0 "$top## [0.1.0]\n\n- New.\n"
expect version 0 "$(is 0.1.0 false)" "0.1.0 is to be released" "$PWD"
tree 0.1.0 "# Changelog\n\n## [0.1.0]\n- New.\n"
expect without-unreleased 0 "$(is 0.1.0 false)" "" "$PWD"
tree 0.1.0 "${top}- Later.\n\n## [0.1.0] - 2026-12-25\n\n- New.\n"
expect with-a-date 0 "$(is 0.1.0 false)" "" "$PWD"
tree 0.1.0-rc.1 "$top## [0.1.0-rc.1]\n\n- New.\n"
expect pre-release 0 "$(is 0.1.0-rc.1 true)" "" "$PWD"
tree 0.2.0 "$top## [0.2.0]\n\n- New.\n\n## [0.1.0]\n\n- Old.\n"
expect topmost 0 "$(is 0.2.0 false)" "" "$PWD"
tree 0.1.0 "$top## [0.1.0]\r\n\r\n- New.\r\n"
expect windows-line-ends 0 "$(is 0.1.0 false)" "" "$PWD"

# The tag of this version, and that of another one.
tree 0.1.0-rc.1 "$top## [0.1.0-rc.1]\n\n- New.\n"
git tag v0.1.0-rc.1
expect tag-exists 0 "$none" "v0.1.0-rc.1 exists already" "$PWD"
tree 0.1.0 "$top## [0.1.0]\n\n- New.\n\n## [0.1.0-rc.1]\n\n- Old.\n"
expect other-tag 0 "$(is 0.1.0 false)" "" "$PWD"

# The version in Cargo.toml and the lock files.
tree 0.1.0 "$top## [0.2.0]\n\n- New.\n"
expect other-version 1 "" "CHANGELOG.md has the version 0.2.0, but Cargo.toml has '0.1.0'" "$PWD"
tree 0.1.0 "$top## [0.1.0-rc.1]\n\n- New.\n"
expect other-pre-release 1 "" "but Cargo.toml has '0.1.0'" "$PWD"
tree 0.2.0 "$top## [0.2.0]\n\n- New.\n"
lock 0.1.0 >Cargo.lock
expect other-lock-file 1 "" "Cargo.lock is not for version 0.2.0: it has signxline-core 0.1.0" "$PWD"
lock 0.2.0 >Cargo.lock
lock 0.1.0 >crates/x/fuzz/Cargo.lock
expect other-fuzz-lock-file 1 "" "crates/x/fuzz/Cargo.lock is not for version 0.2.0" "$PWD"

# What is no version, or could not be a tag.
for bad in 0.1 v0.1.0 0.1.0.0 01.1.0 0.1.0-01 0.1.0- 0.1.0-a..b 0.1.0+5 0.1.0-a_b '0.1.0 x' '$(id)' 'x;y'; do
	tree "$bad" "$top## [$bad]\n\n- New.\n"
	expect "no-version: $bad" 1 "" "is not a version" "$PWD"
done

# The headings.
for bad in '## 0.1.0' '## [0.1.0] soon' '## [0.1.0] - 25.12.2026' '##  [0.1.0]' '## [0.1.0]x'; do
	tree 0.1.0 "$top$bad\n\n- New.\n"
	expect "heading: $bad" 1 "" "is not '## [<version>]'" "$PWD"
done
tree 0.1.0 "# Changelog\n"
expect no-heading 1 "" "has no heading" "$PWD"
tree 0.1.0 "# Changelog\n\n## [0.1.0]\n\n- New.\n\n## [Unreleased]\n"
expect unreleased-below 1 "" "[Unreleased] must be the first heading" "$PWD"
tree 0.1.0 "$top## [0.1.0]\n\n- New.\n\n## [0.1.0]\n\n- New.\n"
expect twice 1 "" "has the version 0.1.0 twice" "$PWD"
tree 0.1.0 "$top## [0.1.0]\n\n\n## [0.0.1]\n\n- Old.\n"
expect nothing-written 1 "" "says nothing under [0.1.0]" "$PWD"

# The notes: only that version's, also if another one starts alike.
tree 0.1.0 "$top- Later.\n\n## [0.1.0] - 2026-12-25\n\n### Added\n\n- One.\n\n- Two.\n\n\n## [0.1.0-rc.1]\n\n- Old.\n"
expect notes 0 $'### Added\n\n- One.\n\n- Two.' "" --notes 0.1.0 "$PWD"
expect notes-of-a-pre-release 0 "- Old." "" --notes 0.1.0-rc.1 "$PWD"
expect notes-of-no-version 1 "" "says nothing under [0.2.0]" --notes 0.2.0 "$PWD"

expect unknown-option 2 "" "usage:" --what
expect too-many 2 "" "usage:" "$PWD" x
rm CHANGELOG.md
expect no-changelog 2 "" "there is no CHANGELOG.md" "$PWD"

if [ "$fails" -gt 0 ]; then
	echo "$fails case(s) failed"
	exit 1
fi
echo "all cases passed"
