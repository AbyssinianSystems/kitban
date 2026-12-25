# Contributing

## Branches

| Branch | Purpose | How changes get in |
| --- | --- | --- |
| `main` | The next version | Squash merge from a work branch |
| `release/X.Y` | A version being finished | Squash merge of a fix for it |
| `merge-up/X.Y` | Brings `release/X.Y` and its tag up into `main` | Made by the Merge up workflow, merged with a merge commit |

`main` is not what users run: the `v*` tags are. Everything on `main` when a release branch is cut ships in that release, so merge only finished changes, or keep them switched off.

Start each piece of work on a new branch from `main`, and open the pull request against `main`. Only a fix for the version being finished branches from `release/X.Y` and goes back there. It reaches `main` by merging up. Don't reuse a branch name after its pull request merges. Run `scripts/check.sh` before you push, or `scripts/check.sh origin/release/X.Y` for a fix that goes there. It checks the crates you changed, and CI runs the full suite on Windows and Linux.

A pull request merges when every check on it has passed, required or not. It does not have to be up to date with its base. If the base turns red after a merge, the person who merged fixes or reverts that change before anything else merges.

macOS does not run on pull requests. It runs once, as a warning, when a release branch is cut, and in the release build, which cannot pass without it.

Contributors who can't write to this repository open pull requests from a fork. The maintainer reads those before they merge.

Never squash a merge up: `main` would be left without the release branch's commits. Never force-push.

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

Only the maintainer starts a release, cuts a release branch and approves. One run of the **Release** workflow (`.github/workflows/release.yml`) builds and tests one commit of a release branch, waits for the approval, then tags that commit and publishes the files that were tested. Nothing is built twice. The steps are shared with the maintainer's other projects, in [release-workflows](https://github.com/AbyssinianSystems/release-workflows): `release.yml` and `merge-up.yml` here only call them. `main` is the next version and takes no part: it can be ahead, in conflict or red while a release goes out.

1. **Cut the branch,** `release/X.Y` from `main`. The app is then tested and built once on macOS as a warning (`mac-early.yml`).
2. **Finish the version there.** Fixes for it are pull requests into `release/X.Y`, squash merged. Each one [merges up](#merging-up) into `main` by itself.
3. **Look first,** if you like: the mode `version-only` prints the version and the notes. `dry-run` does the whole run, with the approval and the release app's token, but tags and publishes nothing. It also accepts `main` as the branch, and uses the next patch number if there is nothing to release.
4. **Release it.** Actions, **Release**, Run workflow. Leave "Use workflow from" on `main`, put `release/X.Y` in *branch* and choose the mode `release`. CI has to have passed on the branch's last commit.
5. **When the run waits,** every file is built and tested. Its page has the notes, the issues that the pull requests name, the work that is not from the maintainer's account and the changes to how releases are built. Download the archives under *Artifacts* and start the app from each one, because a runner cannot open its window.
6. **Approve it:** **Review deployments**, tick `release`, approve. It is tagged and published at once, with no draft to publish afterwards. Rejecting it ends the run with nothing changed. Another release waits as long as this one does.
7. **Delete `release/X.Y`** once its tag is in `main` and nothing else targets it.

| Job | What it does |
| --- | --- |
| `start` / `plan` | semantic-release reads the pull request titles since the last tag. It stops if the version does not belong to `release/X.Y` |
| `start` / `cut` | Commits the version (`Cargo.toml`, `Cargo.lock`) and its `CHANGELOG.md` section on top of the branch's last commit and pushes it as `refs/cut/<run id>`, which is not a branch |
| `build`, `build-mac` | Runs `scripts/setup-build.sh`, tests that commit, then builds and packs the app with `scripts/package.sh` and looks inside the archive with `scripts/check-archive.sh`: Windows and Linux first, macOS when they pass. Formatting and clippy are left to CI. A dry run saves the compiled dependencies and a release reads them. Kitban's own crates are always built again |
| `finish` / `ready` | Checks that every job passed and that the files are the ones `.github/release.json` lists, and shows their checksums |
| `finish` / `approve` | Waits for the reviewer of the `release` environment |
| `finish` / `publish` | The release app tags the tested commit and publishes the release |
| `finish` / `cleanup` | Deletes `refs/cut/<run id>`. After a failure it stays, because a re-run needs it |

Each archive holds the `kitban` program, the license and the licenses of the fonts built into it: `x86_64-pc-windows-msvc.zip`, `x86_64-unknown-linux-gnu.tar.gz` and `aarch64-apple-darwin.tar.gz`. `scripts/package.sh` builds the one for your machine.

Nobody edits versions or tags by hand. The release writes `CHANGELOG.md` too: one line per pull request, after anything written by hand under `Unreleased`. While the version is 0.x a breaking change raises the minor version, and nothing here goes to 1.0.0 by itself. That takes a change in release-workflows.

### Patches

Only the latest release gets patches. 0.2.1 comes from `release/0.2`, made again **from the tag** `v0.2.0`, not from `main`. Delete the old branch first: the version commit is only on the tag, so the workflow refuses the old branch. A patch takes fixes only, because a feature raises the minor version.

This works while `release/0.3` is open too. The patch then merges up into `release/0.3` first and from there into `main`, and 0.3 cannot be released before it has it.

### Merging up

`merge-up.yml` runs after CI on a release branch and after every release. If the branch or the last tag has something `main` lacks, the release app puts it on `merge-up/X.Y` and opens a pull request into `main` that merges itself, with a merge commit, when it is green. A release never waits for it. The next one does: the workflow refuses a branch that does not contain the last tag.

If it conflicts, is red or cannot merge itself, an issue labeled `merge-up` says what is wrong, and closes after the merge. To fix it, merge the target (`main`, or the next release branch) into `merge-up/X.Y`, resolve and push there. Never merge `main` into `release/X.Y`, never squash a merge up, and never cherry-pick.

The pull request repeats the `Closes #N` lines of the fixes it brings. GitHub closes those issues when it lands on `main`, which needs the release app's permission to write issues.

### When something fails

- A job got no runner: re-run the failed jobs of the same run. The commit stays the same.
- The code is broken on a platform: nothing was tagged. Fix it on `release/X.Y` and run `release` again.
- The version does not match the branch: a branch for a new minor needs at least one `feat`, and a patch branch can have none.
- `publish` failed halfway: re-run its failed jobs. It finishes what is missing.

### What may run with a token

The jobs that hold a token that can write run only the scripts of release-workflows, never code from this repository. `build` runs Kitban's code and can only read.

No workflow may use `pull_request_target` or `cache-mode: write`. The `check-project` step in `ci.yml` fails if one does.

### Updating the shared workflows

`release.yml`, `merge-up.yml`, `mac-early.yml` and the `check-project` step in `ci.yml` name one full commit of release-workflows, and that step fails if they differ. Dependabot updates them in one pull request. The maintainer reads what changed there before merging it, then does a `dry-run`.

What is Kitban's own is in `.github/release.json` (the title, the CI checks, the version files and the archives, always read from `main`) and in the three scripts that `build` runs, which are read from the branch being released.

### Approval

The run refuses to go on until the GitHub environment `release` has a required reviewer, cannot be skipped by administrators and is limited to `main`. GitHub creates a missing environment with none of that.

1. Repository settings, Environments, New environment, named `release`.
2. Tick **Required reviewers** and add the maintainer. Leave **Prevent self-review** off: the maintainer starts the run too.
3. Untick **Allow administrators to bypass configured protection rules**.
4. Under **Deployment branches and tags**, allow only the branch `main`.

It stops this workflow only. Someone who can change the workflow on `main`, or who is signed in to GitHub as the reviewer, can get past it.

## Repository settings

### Release app

[Kitban Release](https://github.com/organizations/AbyssinianSystems/settings/apps/kitban-release) is a private GitHub App owned by AbyssinianSystems. It passes the locks on `main`, the release branches and the version tags. It does not pass the checks.

- Repository permissions: Contents, Issues, Pull requests and Workflows, read and write. Webhook off.
- It has no private key. It trusts exactly two workflows of `AbyssinianSystems/kitban`, both on the branch `main`: `.github/workflows/release.yml` for the event `workflow_dispatch`, and `.github/workflows/merge-up.yml` for the event `workflow_run`. With a wider policy, any workflow on any branch could get its token. Don't generate a key.
- Its Client ID is in the Actions variable `RELEASE_APP_CLIENT_ID`. Its app ID, 6372144, is the bypass in the two `lock-` rulesets.

### Rulesets

The rulesets are saved in `.github/rulesets`:

| File | What it does | Who passes it |
| --- | --- | --- |
| `main.json`, `release.json` | Pull requests only, with the required checks, squashed or as a merge commit | Nobody |
| `no-force-push.json` | No force-push, except on Dependabot's branches | Nobody |
| `version-tags.json` | Nobody moves or deletes a `v*` tag | Nobody |
| `lock-branches.json` | Only the maintainer and the release app change `main` and `release/X.Y` | The organization's owner and the release app |
| `lock-version-tags.json` | Only the release app creates a `v*` tag | The release app |

An administrator applies them:

```sh
repo=repos/AbyssinianSystems/kitban
gh api -X PATCH $repo -F allow_auto_merge=true \
  -F allow_squash_merge=true -F allow_merge_commit=true -F allow_rebase_merge=false \
  -f squash_merge_commit_title=PR_TITLE -f squash_merge_commit_message=BLANK

# A new ruleset
gh api $repo/rulesets --input .github/rulesets/lock-branches.json

# A change to one that exists. Find its id with: gh api $repo/rulesets
gh api -X PUT $repo/rulesets/ID --input .github/rulesets/main.json
```
