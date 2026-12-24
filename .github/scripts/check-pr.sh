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
branch='^(feature|feat|bugfix|fix|hotfix|merge-up|chore|ai|claude|codex|copilot|cursor)/[a-z0-9]+([.-][a-z0-9]+)*$'
# Dependabot and Renovate choose their own names and titles.
bot='^(dependabot|renovate)/.+$'

if [[ ! $HEAD_REF =~ $bot ]]; then
  [[ $PR_TITLE =~ $title ]] ||
    fail "The title must be a Conventional Commit, such as 'feat(board): filter by label'."
  [[ $HEAD_REF =~ $branch ]] ||
    fail "The branch must follow Conventional Branch, such as 'feature/label-filter'."
fi

# release/X.Y is where a version is finished. Nothing merges from it: the release
# app brings it to main, or to the next release branch, from merge-up/X.Y.
number='(0|[1-9][0-9]*)'
merge_up="^merge-up/$number\.$number$"
if [[ $HEAD_REF == release/* ]]; then
  fail "A release branch is not merged itself. The Merge up workflow opens a pull request from merge-up/X.Y."
elif [[ $HEAD_REF == merge-up/* && ! ($SAME_REPO == true && $HEAD_REF =~ $merge_up && $BASE_REF =~ ^(main|release/$number\.$number)$) ]]; then
  fail "merge-up/X.Y belongs to the Merge up workflow, into main or the next release branch."
fi

exit "$failed"
