#!/usr/bin/env bash
# Checks that a release branch is named for the version semantic-release will publish.
# Usage: check-version.sh release/v0.2.0, with the merge result checked out.
set -euo pipefail

expected=${1#release/v}
"$(dirname "$0")/tag-start.sh"

# Analyze a local copy whose main is the merge result, so no token is needed.
copy=$(mktemp -d)
trap 'rm -rf "$copy"' EXIT
git init --quiet --bare --initial-branch=main "$copy/repo.git"
git push --quiet "$copy/repo.git" HEAD:refs/heads/main --tags
git checkout --quiet -B main

env -u GITHUB_ACTIONS npx --no-install semantic-release --dry-run --no-ci \
  --branches main --repository-url "file://$copy/repo.git" \
  --plugins @semantic-release/commit-analyzer | tee "$copy/log"
actual=$(sed -n 's/.*next release version is \([0-9][^ ]*\).*/\1/p' "$copy/log")

if [[ -z $actual ]]; then
  echo "::error::Nothing here triggers a release. It needs at least one feat, fix, perf or breaking change."
  exit 1
elif [[ $actual != "$expected" ]]; then
  echo "::error::The commits make this v$actual, not v$expected. Rename the branch to release/v$actual."
  exit 1
fi
