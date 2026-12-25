#!/usr/bin/env bash
# Looks inside a release archive that is already unpacked, as a user would get it.
# A runner cannot open the window, so the maintainer starts the app by hand on each
# platform before approving a release.
# Usage: scripts/check-archive.sh ARCHIVE VERSION FOLDER
# The app cannot print its version, so VERSION is only compared with Cargo.toml.
set -euo pipefail

archive=$1 version=$2 folder=$3

fail() {
  echo "::error::$1"
  exit 1
}

name=$(basename "$archive")
name=${name%.zip}
name=${name%.tar.gz}
app="$folder/$name"
ls -l "$app"

if [[ $name == *windows* ]]; then
  [[ -s $app/kitban.exe ]] || fail "The archive has no kitban.exe."
else
  [[ -s $app/kitban && -x $app/kitban ]] || fail "The archive has no kitban that can be run."
fi
for file in LICENSE README.md; do
  [[ -s $app/$file ]] || fail "The archive has no $file."
done
compgen -G "$app/licenses/*LICENSE*" >/dev/null || fail "The archive has no font licenses."

# mac-early.yml builds a release branch before it has its version.
if [[ $version != early ]]; then
  grep -q "^version = \"$version\"" "$(dirname "$0")/../Cargo.toml" || fail "Cargo.toml is not at $version."
fi

if [[ $name == *linux* ]] && ldd "$app/kitban" | grep "not found"; then
  fail "The app needs a library this runner does not have."
fi
