#!/usr/bin/env bash
# Usage: scripts/release-tags.sh <version> <commit> [image@digest]
# With an image, require the published Git tag and move only floating names.
# Says under which names a version is published, by the tags that `origin` has
# now. Run it right before publishing (.github/workflows/release-publish.yml): an
# older run may be repeated when a newer version is out. It prints these lines
# for $GITHUB_OUTPUT:
#
#   image_tags=0.1.0 0.1 latest     the tags of the image
#   latest=true                     whether it is the "latest" GitHub release
#
# - The version itself is always there. A pre-release, with a hyphen, has nothing
#   else.
# - <major>.<minor> only if no higher patch of it is tagged, and `latest` only if
#   no higher version at all is. Pre-releases and other tags don't count.
# - It fails if the tag v<version> is on another commit.
#
# Exit status: 0, 1 for a tag on another commit, 2 if it could not look.
set -euo pipefail
export LC_ALL=C

usage='usage: release-tags.sh <version> <commit> [image@digest]'
version=${1:-}
commit=${2:-}
if [ $# -ne 2 ] && [ $# -ne 3 ]; then
	echo "$usage" >&2
	exit 2
fi
if ! [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9a-zA-Z.-]+)?$ ]]; then
	echo "::error::'$version' is not a version" >&2
	exit 2
fi
if ! [[ $commit =~ ^[0-9a-f]{40}$ ]]; then
	echo "::error::'$commit' is not a commit" >&2
	exit 2
fi
# An annotated tag has a second line, `<tag>^{}`, with the commit.
if ! tags=$(git ls-remote --tags origin); then
	echo "::error::git can't list the tags of origin" >&2
	exit 2
fi

own=$(awk -v tag="refs/tags/v$version" '
	$2 == tag && !commit { commit = $1 }
	$2 == tag "^{}" { commit = $1 }
	END { print commit }' <<<"$tags")
if [ -n "$own" ] && [ "$own" != "$commit" ]; then
	echo "::error::The tag v$version is on another commit, $own" >&2
	exit 1
fi

# highest <pattern>: whether no stable version that fits is above this one.
stable=$(sed -nE 's|^[0-9a-f]+[[:space:]]+refs/tags/v([0-9]+\.[0-9]+\.[0-9]+)$|\1|p' <<<"$tags")
highest() {
	[ "$({ echo "$version"; grep -E "$1" <<<"$stable" || true; } | sort -V | tail -1)" = "$version" ]
}

names=$version
latest=false
if [[ $version != *-* ]]; then
	minor=${version%.*}
	if highest "^${minor//./\\.}\."; then names+=" $minor"; fi
	if highest .; then
		names+=" latest"
		latest=true
	fi
fi
printf 'image_tags=%s\nlatest=%s\n' "$names" "$latest"

if [ $# -eq 3 ]; then
	if [ -z "$own" ]; then
		echo "::error::Missing published tag v$version" >&2
		exit 1
	fi
	image=${3%@*}
	digest=${3#*@}
	if ! [[ $digest =~ ^sha256:[0-9a-f]{64}$ ]]; then
		echo "$usage" >&2
		exit 1
	fi
	args=()
	for name in $names; do
		if [ "$name" != "$version" ]; then args+=(--tag "$image:$name"); fi
	done
	if [ "${#args[@]}" -gt 0 ]; then
		# The attested image, not whatever a later run put under the version's name.
		found=$(docker buildx imagetools inspect "$image:$version" --format '{{json .Manifest}}' | jq -er .digest)
		if [ "$found" != "$digest" ]; then
			echo "::error::$image:$version is $found, not the published $digest" >&2
			exit 1
		fi
		# A single index source makes imagetools copy the index verbatim.
		docker buildx imagetools create "${args[@]}" "$image@$digest"
	fi
fi
