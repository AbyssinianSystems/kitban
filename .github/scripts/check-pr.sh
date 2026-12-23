#!/usr/bin/env bash
# Checks a pull request's title, branch name and target.
# Reads PR_TITLE, HEAD_REF, BASE_REF and SAME_REPO (true when it is not from a fork).
set -euo pipefail

failed=0
fail() {
  echo "::error::$1"
  failed=1
}

title='^(feat|fix|perf|refactor|docs|test|build|ci|style|chore|revert)(\([a-z0-9._/-]+\))?!?: [^ ].*$'
[[ $PR_TITLE =~ $title ]] ||
  fail "The title must be a Conventional Commit, such as 'feat(board): filter by label'."

# https://conventionalbranch.org, plus the names Dependabot and Renovate choose.
branch='^(feature|feat|bugfix|fix|hotfix|release|chore|ai|claude|codex|copilot|cursor)/[a-z0-9]+([.-][a-z0-9]+)*$'
bot='^(dependabot|renovate)/.+$'
[[ $HEAD_REF =~ $branch || $HEAD_REF =~ $bot ]] ||
  fail "The branch must follow Conventional Branch, such as 'feature/label-filter'."

release='^release/v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$'
if [[ $HEAD_REF == release/* && ! $HEAD_REF =~ $release ]]; then
  fail "A release branch must be named for its version, such as 'release/v0.2.0'."
fi

if [[ $BASE_REF == main && ! ($HEAD_REF =~ $release && $SAME_REPO == true) ]]; then
  fail "Only release branches merge into main. Change this pull request's base to the open release branch."
fi

exit "$failed"
