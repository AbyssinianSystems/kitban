#!/usr/bin/env bash
# Tests check-pr.sh. Each case is: expected result, title, branch, base, same repository.
set -euo pipefail

check="$(dirname "$0")/check-pr.sh"
failed=0

expect() {
  local actual=pass
  PR_TITLE=$2 HEAD_REF=$3 BASE_REF=$4 SAME_REPO=${5:-true} "$check" >/dev/null || actual=fail
  if [[ $actual != "$1" ]]; then
    echo "::error::Expected $1, got $actual: '$2' from $3 into $4"
    failed=1
  fi
}

# Titles
expect pass 'feat: filter the board' feature/filter release/0.2
expect pass 'feat(board)!: filter the board' feature/filter release/0.2
expect fail 'Filter the board' feature/filter release/0.2
expect fail 'feat:filter the board' feature/filter release/0.2

# Branch names
expect pass 'fix: a crash' claude/fix-crash release/0.2
expect pass 'fix: a crash' fix/crash release/0.2 false
expect fail 'fix: a crash' crash release/0.2
expect fail 'fix: a crash' fix/Crash release/0.2
expect pass 'Bump jiff from 0.2.1 to 0.2.2' dependabot/cargo/jiff-0.2.2 release/0.2

# Into main
expect pass 'feat: filter the board' feature/filter main
expect pass 'feat: filter the board' feature/filter main false
expect pass 'Bump jiff from 0.2.1 to 0.2.2' dependabot/cargo/jiff-0.2.2 main
expect fail 'chore(release): 0.2.0' release/v0.2.0 main
expect fail 'chore: merge 0.2 into main' release/0.2 main

# Merging up
expect pass 'chore: merge 0.2 into main' merge-up/0.2 main
expect pass 'chore: merge 0.2 into release/0.3' merge-up/0.2 release/0.3
expect fail 'chore: merge 0.2 into main' merge-up/0.2 main false
expect fail 'chore: merge 0.2 into main' merge-up/0.2 feature/filter
expect fail 'chore: merge 0.2 into main' merge-up/0.2.0 main
expect fail 'Merge 0.2 into main' merge-up/0.2 main

exit "$failed"
