#!/bin/sh
# Exercise the real installer against the archive built on this runner.
set -eu
export DESLOP_VERSION=${1:?expected version}
export ARCHIVE=${2:?expected archive name}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export DESLOP_INSTALL_DIR="$tmp/bin"
export ASSETS="$tmp/assets"
mkdir "$ASSETS"
cp "$ARCHIVE" "$ARCHIVE.sha256" "$ASSETS/"

# Replace only transport. Reject a wrong repo, tag, platform or filename.
cat > "$tmp/curl" <<'CURL'
#!/bin/sh
set -eu
base="https://github.com/cheng315ncu/deslop-pro/releases/download/v$DESLOP_VERSION"
while [ "$#" -gt 0 ]; do
    case $1 in
        -o) shift; dest=$1 ;;
        https://*) url=$1 ;;
    esac
    shift
done
case $url in
    "$base/$ARCHIVE"|"$base/$ARCHIVE.sha256") cp "$ASSETS/${url##*/}" "$dest" ;;
    *) exit 1 ;;
esac
CURL
chmod +x "$tmp/curl"
PATH="$tmp:$PATH" sh install.sh
binary="$DESLOP_INSTALL_DIR/deslop"
test "$("$binary" --version)" = "deslop $DESLOP_VERSION"
tests/fixtures/new_module_cycle/replay.sh "$binary"
python3 -B tests/languages/check.py "$binary"

# A corrupt download must leave the working installation intact.
printf x >> "$ASSETS/$ARCHIVE"
if PATH="$tmp:$PATH" sh install.sh 2>"$tmp/error"; then
    echo "installer accepted a corrupt archive" >&2
    exit 1
fi
grep -q 'has checksum' "$tmp/error"
test "$("$binary" --version)" = "deslop $DESLOP_VERSION"
