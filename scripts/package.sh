#!/usr/bin/env bash
# Builds the app for this machine and packs it with its licenses, as a release ships it.
# Usage: scripts/package.sh [version], for example scripts/package.sh v0.2.0
# The archive goes to target/dist/, and its path is the last line printed.
# Windows needs Git Bash.
set -euo pipefail
cd "$(dirname "$0")/.."

version=${1:-dev}
target=$(rustc -vV | sed -n 's/^host: //p')

cargo build --release --locked -p kitban-app

exe=kitban
if [[ $target == *windows* ]]; then exe=kitban.exe; fi

name="kitban-$version-$target"
dist=target/dist
rm -rf "${dist:?}/$name"
mkdir -p "$dist/$name"
cp "target/release/$exe" LICENSE README.md "$dist/$name/"
# The licenses of what is built into the app, such as its fonts.
for license in assets/*/*LICENSE*; do
  if [[ -f $license ]]; then
    mkdir -p "$dist/$name/licenses"
    cp "$license" "$dist/$name/licenses/"
  fi
done

cd "$dist"
if [[ $target == *windows* ]]; then
  archive="$name.zip"
  rm -f "$archive"
  powershell -NoProfile -Command "Compress-Archive -Path '$name' -DestinationPath '$archive'"
else
  archive="$name.tar.gz"
  tar czf "$archive" "$name"
fi
if command -v sha256sum >/dev/null; then
  sha256sum "$archive" >"$archive.sha256"
else
  shasum -a 256 "$archive" >"$archive.sha256"
fi
echo "$dist/$archive"
