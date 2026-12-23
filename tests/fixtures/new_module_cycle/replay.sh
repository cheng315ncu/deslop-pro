#!/bin/sh
# Replays the example in the README: commits `base`, applies `head`, and checks
# that `deslop --base` reports the one new cycle and nothing else.
#
#   replay.sh [path to deslop]    without one, install.sh gets the release
set -eu

here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
trap 'exit 1' HUP INT TERM

if [ $# -gt 0 ]; then
    deslop=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
else
    DESLOP_INSTALL_DIR=$tmp/bin sh "$here/../../../install.sh"
    deslop=$tmp/bin/deslop
fi

# The report names the base commit, so it has to come out the same everywhere.
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
export GIT_AUTHOR_NAME=deslop GIT_AUTHOR_EMAIL=deslop@example.com
export GIT_COMMITTER_NAME=deslop GIT_COMMITTER_EMAIL=deslop@example.com
export GIT_AUTHOR_DATE=2026-01-01T00:00:00Z GIT_COMMITTER_DATE=2026-01-01T00:00:00Z
export CARGO_TERM_COLOR=never

cp -R "$here/base" "$tmp/shop"
cd "$tmp/shop"
git init -q -b main
git add -A
git commit -q -m base

status=0
"$deslop" --base main > "$tmp/same.txt" || status=$?
[ "$status" = 0 ] || { echo "replay: the base alone exits with $status, not 0" >&2; exit 1; }

cp -R "$here/head/." .
status=0
"$deslop" --base main > "$tmp/report.txt" || status=$?
cat "$tmp/report.txt"
[ "$status" = 1 ] || { echo "replay: the change exits with $status, not 1" >&2; exit 1; }
diff "$here/expected/report.txt" "$tmp/report.txt"

status=0
"$deslop" --base no-such-branch 2> /dev/null || status=$?
[ "$status" = 2 ] || { echo "replay: a missing base exits with $status, not 2" >&2; exit 1; }
echo "replay: one new finding, as expected"
