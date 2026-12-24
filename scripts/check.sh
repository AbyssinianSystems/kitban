#!/usr/bin/env bash
# Checks what changed since the open release branch: formatting, lints and tests of
# the changed crates and the crates that use them. CI runs the full suite.
# Usage: scripts/check.sh [base], for example scripts/check.sh origin/release/0.2
set -euo pipefail
cd "$(dirname "$0")/.."

base=${1:-$(git for-each-ref --sort=-version:refname --count=1 \
  --format='%(refname:short)' 'refs/remotes/origin/release/[0-9]*')}
base=${base:-origin/main}
since=$(git merge-base "$base" HEAD)

# Committed, uncommitted and new files.
changed=$({ git diff --name-only "$since"; git ls-files --others --exclude-standard; } | sort -u)
echo "Checking changes since $base"

touches() { grep -qE "$1" <<<"$changed"; }

app=0 github=0 core=0
if touches '^(Cargo\.(toml|lock)|rust-toolchain\.toml)$'; then core=1; fi
if touches '^crates/kitban-core/'; then core=1; fi
if touches '^crates/kitban-github/'; then github=1; fi
if touches '^(crates/kitban-app|assets)/'; then app=1; fi
# kitban-app uses kitban-github, and both use kitban-core.
if ((core)); then github=1; fi
if ((github)); then app=1; fi

packages=()
if ((core)); then packages+=(-p kitban-core); fi
if ((github)); then packages+=(-p kitban-github); fi
if ((app)); then packages+=(-p kitban-app); fi

if ((${#packages[@]})); then
  cargo fmt --all --check
  cargo clippy "${packages[@]}" --all-targets --locked -- -D warnings
  cargo test "${packages[@]}" --locked
fi

while IFS= read -r file; do
  if [[ $file == *.sh && -f $file ]]; then bash -n "$file"; fi
done <<<"$changed"

if touches '^\.github/scripts/' && [[ -f .github/scripts/test-check-pr.sh ]]; then
  bash .github/scripts/test-check-pr.sh
fi

if touches '^\.github/(scripts/release|workflows|rulesets)/|^Cargo\.(toml|lock)$'; then
  if command -v node >/dev/null; then
    node --test .github/scripts/release/*.test.mjs
  else
    echo "Node.js is missing, so the release script tests were skipped. CI runs them."
  fi
fi

echo "All checks passed"
