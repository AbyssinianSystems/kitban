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
# https://conventionalbranch.org, plus the names coding agents choose.
branch='^(feature|feat|bugfix|fix|hotfix|release|chore|ai|claude|codex|copilot|cursor)/[a-z0-9]+([.-][a-z0-9]+)*$'
# Dependabot and Renovate choose their own names and titles.
bot='^(dependabot|renovate)/.+$'

if [[ ! $HEAD_REF =~ $bot ]]; then
  [[ $PR_TITLE =~ $title ]] ||
    fail "The title must be a Conventional Commit, such as 'feat(board): filter by label'."
  [[ $HEAD_REF =~ $branch ]] ||
    fail "The branch must follow Conventional Branch, such as 'feature/label-filter'."
fi

number='(0|[1-9][0-9]*)'
# Work collects on release/X.Y. The release workflow puts the version commit on release/vX.Y.Z.
open_release="^release/$number\.$number$"
version_branch="^release/v$number\.$number\.$number$"
if [[ $HEAD_REF == release/* && ! $HEAD_REF =~ $open_release && ! $HEAD_REF =~ $version_branch ]]; then
  fail "A release branch must be named 'release/0.2', or 'release/v0.2.0' for its version commit."
fi

# hotfix/ is for files that only take effect from main, such as the release workflow.
if [[ $BASE_REF == main && ! ($SAME_REPO == true && ($HEAD_REF =~ $version_branch || $HEAD_REF == hotfix/*)) ]]; then
  fail "Only release/vX.Y.Z and hotfix/ branches merge into main. Change this pull request's base to the open release branch."
fi

exit "$failed"
