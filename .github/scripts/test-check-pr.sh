#!/usr/bin/env bash
# Tests check-pr.sh. Each case is: expected result, title, branch.
set -euo pipefail

check="$(dirname "$0")/check-pr.sh"
failed=0

expect() {
  local actual=pass
  PR_TITLE=$2 HEAD_REF=$3 "$check" >/dev/null || actual=fail
  if [[ $actual != "$1" ]]; then
    echo "::error::Expected $1, got $actual: '$2' from $3"
    failed=1
  fi
}

# Titles
expect pass 'feat: filter the board' feature/filter
expect pass 'feat(board)!: filter the board' feature/filter
expect fail 'Filter the board' feature/filter
expect fail 'feat:filter the board' feature/filter

# Branch names
expect pass 'fix: a crash' claude/fix-crash
expect pass 'fix: a crash' fix/crash
expect fail 'fix: a crash' crash
expect fail 'fix: a crash' fix/Crash
expect pass 'Bump jiff from 0.2.1 to 0.2.2' dependabot/cargo/jiff-0.2.2
expect fail 'chore: a release' release/next
expect fail 'chore: a release' release/v0.2

# Release and direct-fix branches
expect pass 'chore(release): 0.2.0' release/v0.2.0
expect pass 'chore: a release' release/0.2
expect pass 'ci: fix the release workflow' hotfix/release-workflow

exit "$failed"
