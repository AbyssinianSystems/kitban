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

Only the maintainer starts a release. It takes two runs of the **Release** workflow (`.github/workflows/release.yml`), always started on `main`. The first builds and tests one commit and stops. The second merges it, tags it and drafts the release from the files that were tested. Nothing is built twice. Merging into `main` by itself publishes nothing.

1. Work collects on `release/X.Y`, cut from `main`.
2. **Look first.** Run the workflow with the branch `release/X.Y` and the mode `dry-run`, or `version-only` for only the version and the notes. Both warn if the branch is behind `main` or the version does not fit. A dry run also builds and tests on every platform. `publish` accepts its run ID too: it makes its checks, asks for no approval and publishes nothing.
3. **Build it.** Run it with the mode `release`. It works out the version from the pull request titles and stops if it does not belong to `release/X.Y`. It puts the version commit, which updates `Cargo.toml` and `Cargo.lock`, on `release/vX.Y.Z` and opens a draft pull request into `main`, titled `chore(release): X.Y.Z`. The pull request lists `Closes #N` for each issue that a pull request in the release names with "Part of #N". Correct that list by hand if it is wrong. The release notes are in the run's summary and later in the draft release.
4. It runs CI's steps on that commit on Windows, Linux and macOS, then builds and packs the app on each. When all of it has passed, it posts the three `check (...)` results on the commit, which is why CI leaves them out on this pull request. The run's summary has its run ID. The files wait for up to 90 days.
5. **Publish it.** Run the workflow again with the mode `publish` and that ID in *run_id*. It checks that every job of the first run ran and passed, that the run was started on `main`, and that the pull request still points at the tested commit. Then it waits: open the run, choose **Review deployments**, tick `release` and approve. It marks the pull request ready, merges it with a merge commit, tags the tested commit and puts the first run's files in a draft release.
6. The maintainer starts the app from each archive by hand, because a runner cannot open its window, and then publishes the draft.

Each archive holds the `kitban` program, the license and the licenses of the fonts built into it: `x86_64-pc-windows-msvc.zip`, `x86_64-unknown-linux-gnu.tar.gz` and `aarch64-apple-darwin.tar.gz`. `scripts/package.sh` builds the one for your machine.

A patch reuses the `release/X.Y` name, cut again from `main` after the old branch is deleted. It takes fixes only.

Nobody edits versions or tags by hand. To leave 0.x, remove the `breaking` rule from `.releaserc.json` and merge a breaking change. Before the first release the workflow counts versions from 0.0.0 by itself.

Never squash or rebase the release pull request, never merge it by hand, and never push to `release/vX.Y.Z`. A new commit there is one nobody tested, and the second run stops without a tag.

### Merging main into the release branch

Do this after a fix went straight to `main`. The release app pushes a merge commit to the branch, because a squash merged pull request would leave the branch behind `main`.

1. Run the workflow with the branch `release/X.Y` and the mode `merge-main`. The push starts CI on the branch. Mode `release` does this by itself when the branch is behind.
2. If it stops on a conflict, nothing was pushed. Make a branch from the release branch, merge `main` into it, resolve the conflict and open a pull request into the release branch. Leave auto-merge off, and hold other merges into the branch until step 3 is done.
3. When every check on it is green, run `merge-main` again with its number in *pull_request*. The app pushes that pull request's own commit, and GitHub marks it merged.

### When something fails

- A job in the first run got no runner: re-run the failed jobs of the same run. The commit and the run ID stay the same.
- The code is broken on a platform: nothing was merged or tagged. Fix it on `release/X.Y` and run `release` again. It replaces the old pull request.
- `verify` refuses: it names each job that did not pass, or says what moved. Nothing was changed.
- The second run failed after the merge: re-run its failed jobs. Do not run `release` again, which refuses a version that is merged and has no tag.

### What may run with a token

The version is worked out by semantic-release, which reads `.releaserc.json` from the release branch, and a config file can load code. That step is a job of its own, `plan`, which can only read. The jobs that hold a token that can write (`sync`, `cut`, `merge`, `publish`) run only the scripts on `main` and install nothing. Keep it that way when you change the workflow. Its tests check it.

The release app must trust exactly this: the repository `AbyssinianSystems/kitban`, the workflow `.github/workflows/release.yml`, the branch `main` and the event `workflow_dispatch`. With a wider policy, any workflow on any branch could get a token that pushes past the rules of the release branch.

### Approval

The second run refuses to go on until the GitHub environment `release` has a required reviewer, cannot be skipped by administrators and is limited to `main`. GitHub creates a missing environment with none of that.

1. Repository settings, Environments, New environment, named `release`.
2. Tick **Required reviewers** and add the maintainer. Leave **Prevent self-review** off: the maintainer starts the run too.
3. Untick **Allow administrators to bypass configured protection rules**.
4. Under **Deployment branches and tags**, allow only the branch `main`.

It stops this workflow only. Someone who can change the workflow on `main`, or who is signed in to GitHub as the reviewer, can get past it.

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
