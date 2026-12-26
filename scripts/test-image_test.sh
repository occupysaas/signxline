#!/usr/bin/env bash
set -eu
cd "$(dirname "$0")"
# Run the container command with a fake timeout. No socket or timer is needed.
probe=$(sed -n "s/^probe='\(.*\)'$/\1/p" test-image.sh)
timeout() { return "$code"; }
export -f timeout
for code in 124 137 1 42; do
	result=$(export code; bash -c "$probe" probe host 80)
	case $code in
	124 | 137) [ "$result" = timeout ] || { echo "$code gave '$result'"; exit 1; } ;;
	1) [ "$result" = error ] ;;
	42) [ "$result" = "no way" ] ;;
	esac
done
# Exercise the same decision as the hostile PDF check with synthetic logs.
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
ok() { echo accepted; }
bad() { echo rejected; }
check() {
	echo "a render worker $1" > "$tmp/stopped"
	source <(sed -n '/^case .*stopped.* in$/,/^esac$/p' test-image.sh)
}
[ "$(check 'aborted (allocation failed)')" = accepted ]
[ "$(check 'aborted (stack overflow)')" = rejected ]
[ "$(check 'aborted (unknown)')" = rejected ]
[ "$(check 'aborted (its memory limit, or a stack overflow)')" = rejected ]
