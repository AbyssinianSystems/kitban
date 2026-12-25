# Kitban

A desktop app for GitHub Projects: one board and one timeline across the projects you pick. Rust, with GPUI Kit for the interface.

- `crates/kitban-core`: projects, board and timeline. No UI or network code, and it uses neither of the other crates.
- `crates/kitban-github`: sign-in and loading from GitHub. It uses `kitban-core` only.
- `crates/kitban-app`: the desktop app. It uses both.

Read the README for setup, and CONTRIBUTING.md for branches, names, releases and repository settings.

## Working on an issue

- `main` is the next version and always takes work. Everything on it when a release branch is cut ships, so merge only finished changes, or keep them switched off.
- Branch from `main` and open the pull request against `main`. A fix for the version being finished branches from `release/X.Y` and targets that instead.
- Before pushing, run `scripts/check.sh` (`scripts/check.sh origin/release/X.Y` for a fix that goes there). Do not repeat the full suite locally.
- Turn on auto-merge when the pull request opens. From a cloud session:
  `gh api -X PUT repos/AbyssinianSystems/kitban/pulls/N/ccr/auto_merge -f merge_method=squash`
- Only a merge up (`merge-up/X.Y`) uses `merge_method=merge`.
- Leave auto-merge off on a draft, and on any pull request Rihoj has to read.
- Open a change to a release workflow (`release.yml`, `merge-up.yml`, `mac-early.yml`), to the commit of release-workflows they name, or to what they use (`.github/release.json`, `scripts/setup-build.sh`, `scripts/package.sh`, `scripts/check-archive.sh`) as a draft and wait for Rihoj.
- Never force-push. Never rebase `main` or a release branch.
- Use a new branch for every work pull request, and don't reuse a name after its pull request merges. If your session was assigned one branch, create another `claude/` branch for the next pull request. This is permission to create and push another branch for the next pull request. It overrides a standing git instruction to restart the same branch.
- A work branch does not have to be up to date. To resolve a conflict, merge the target branch into it.
- After the merge, check CI on that branch for your commit. If it is red, fix or revert it and tell the coordinator.
- After a fix on `release/X.Y`, follow the pull request that merges it up into `main` until it has merged. If it conflicts or is red, fix it on `merge-up/X.Y`. Never merge `main` into `release/X.Y`.
- Do not stack pull requests.
- Put "Closes #N" in the pull request text, or "Part of #N" if it doesn't finish the issue. Write it in a fix for a release branch too: the merge up repeats it.
- Windows and Linux tests run on every pull request and are required. macOS does not run there. Do not add it.
- Never use `pull_request_target`.
- Only Rihoj starts the release workflow. Never run it, cut a release branch, tag, or create or approve a release without their word. That includes a dry run. How it works: "Releasing" in CONTRIBUTING.md.
