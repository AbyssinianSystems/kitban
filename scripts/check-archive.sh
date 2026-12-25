#!/usr/bin/env bash
# Looks inside a release archive that is already unpacked, as a user would get it.
# A runner cannot open the window, so the maintainer starts the app by hand on each
# platform before approving a release.
# Usage: scripts/check-archive.sh ARCHIVE VERSION FOLDER
# The app cannot print its version, so VERSION is only compared with Cargo.toml.
set -euo pipefail

archive=$1 version=$2 folder=$3
root=$(cd "$(dirname "$0")/.." && pwd)

fail() {
  echo "::error::$1"
  exit 1
}

name=$(basename "$archive")
name=${name%.zip}
name=${name%.tar.gz}
# Everything below uses names inside the archive: on Windows FOLDER has
# backslashes, which a pattern takes as escapes.
cd "$folder/$name"
ls -l

if [[ $name == *windows* ]]; then
  [[ -s kitban.exe ]] || fail "The archive has no kitban.exe."
else
  [[ -s kitban && -x kitban ]] || fail "The archive has no kitban that can be run."
fi
for file in LICENSE README.md; do
  [[ -s $file ]] || fail "The archive has no $file."
done
compgen -G "licenses/*LICENSE*" >/dev/null || fail "The archive has no font licenses."

# mac-early.yml builds a release branch before it has its version.
if [[ $version != early ]]; then
  grep -q "^version = \"$version\"" "$root/Cargo.toml" || fail "Cargo.toml is not at $version."
fi

if [[ $name == *linux* ]] && ldd ./kitban | grep "not found"; then
  fail "The app needs a library this runner does not have."
fi
