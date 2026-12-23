#!/usr/bin/env bash
# Tags the first commit v0.0.0 when there is no release yet.
# Without an earlier tag, semantic-release starts at 1.0.0 instead of 0.1.0.
set -euo pipefail

if [[ -z $(git tag --list 'v*') ]]; then
  git tag v0.0.0 "$(git rev-list --max-parents=0 HEAD)"
fi
