#!/usr/bin/env bash
# Prepares a GitHub runner to build Kitban. CI and the release workflow run it
# before they restore a cache or unpack a crate. It changes the system, so don't
# run it on your own machine: the README says what a build needs.
set -euo pipefail

case "$(uname -s)" in
  Linux)
    sudo apt-get update
    sudo apt-get install -y \
      clang libfontconfig-dev libwayland-dev libxkbcommon-x11-dev \
      libx11-xcb-dev libssl-dev libzstd-dev libvulkan1
    ;;
  MINGW* | MSYS*)
    # aws-lc-sys's build script records short (8.3) paths under the cargo
    # registry. Which one a crate gets depends on the order crates were unpacked
    # in, so a restored cache points at a missing file and the crate is built
    # again. Without short names it records the long ones.
    fsutil behavior set disable8dot3 1
    ;;
esac
