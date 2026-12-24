# Contributing

## Branches

| Branch | Purpose | How changes get in |
| --- | --- | --- |
| `release/X.Y` | Work for one release | Squash merge from a work branch |
| `release/vX.Y.Z` | The version commit of one release | Made by the release workflow |
| `main` | Released code | Merge commit from `release/vX.Y.Z`, or from `hotfix/` for the files below |

Start each piece of work on a new branch from the open `release/X.Y` branch, and open the pull request against it. Don't reuse a branch name after its pull request merges. Run `scripts/check.sh` before you push. It checks the crates you changed, and CI runs the full suite on Windows and Linux.

A pull request merges when every check on it has passed, required or not. It does not have to be up to date with the release branch. If the release branch turns red after a merge, the person who merged fixes or reverts that change before anything else merges.

A few files only take effect from `main`: the release and review workflows, `dependabot.yml`, and workflows started by issues, a schedule or by hand. A new or fixed one goes to `main` in its own pull request from a `hotfix/` branch. The release app then merges `main` into the open release branch. The app is set up, but it only works through the release workflow, which is not built yet. Until it is, the only such pull request is the one that adds the workflow, unless the maintainer also allows a one-time merge of `main` into the release branch.

macOS runs only on pull requests into `main`, where it is required.

Never squash a release branch into `main`. semantic-release reads the individual commits, and a squash hides them. Never force-push.

## Names

Branches follow [Conventional Branch](https://conventionalbranch.org): `feature/label-filter`, `bugfix/empty-column`, `chore/update-gpui`. `claude/` is also allowed, and Dependabot's own branches are exempt.

Pull request titles follow [Conventional Commits](https://www.conventionalcommits.org), because the title becomes the squash commit. Only the title is checked, not the commits inside a work branch. Mark a breaking change with `!` in the title.

| Title | Release |
| --- | --- |
| `fix: ...`, `perf: ...`, `revert: ...` | Patch |
| `feat: ...` | Minor |
| `feat!: ...` | Minor until 1.0, then major |
| `docs`, `test`, `build`, `ci`, `style`, `refactor`, `chore` | None |

## Releasing

Only the maintainer starts a release. **The release workflow is not built yet, so nothing can be released today.** Merging into `main` publishes nothing.

The plan, once the workflow exists:

1. Work collects on `release/X.Y`, cut from `main`.
2. The workflow, started by hand, works out the version from the pull request titles and stops if it does not belong to `release/X.Y`. It puts the version commit on `release/vX.Y.Z`, which updates `Cargo.toml` and `Cargo.lock`.
3. It builds and tests that commit on Windows, Linux and macOS, then opens a draft pull request into `main`. The pull request lists `Closes #N` for each issue.
4. After the maintainer approves, a second step merges with a merge commit, tags the tested commit and puts the same files in a draft release. Nothing is rebuilt.
5. The maintainer checks each platform by hand and publishes the draft.

A patch reuses the `release/X.Y` name, cut again from `main` after the old branch is deleted. It takes fixes only.

Nobody edits versions or tags by hand. To leave 0.x, remove the `breaking` rule from `.releaserc.json` and merge a breaking change.

## Repository settings

### Release app

[Kitban Release](https://github.com/organizations/AbyssinianSystems/settings/apps/kitban-release) is a private GitHub App owned by AbyssinianSystems and installed on this repository only. It is the only bypass on the `release/X.Y` branches, so that it can merge `main` into them. `main` has no bypass.

- Repository permissions: Contents, Pull requests and Workflows, read and write. Webhook off.
- It has no private key. A workload federation policy trusts one workflow: `.github/workflows/release.yml` on `main`, started by `workflow_dispatch`. Don't generate a key.
- Its Client ID is in the Actions variable `RELEASE_APP_CLIENT_ID`. Its app ID, 6372144, is the bypass in `.github/rulesets/release.json`.

### Rulesets

The rulesets are saved in `.github/rulesets`. An administrator applies them:

```sh
repo=repos/AbyssinianSystems/kitban
gh api -X PATCH $repo -F allow_auto_merge=true \
  -F allow_squash_merge=true -F allow_merge_commit=true -F allow_rebase_merge=false \
  -f squash_merge_commit_title=PR_TITLE -f squash_merge_commit_message=BLANK

# A new ruleset
gh api $repo/rulesets --input .github/rulesets/main.json

# A change to one that exists. Find its id with: gh api $repo/rulesets
gh api -X PUT $repo/rulesets/ID --input .github/rulesets/main.json
```
