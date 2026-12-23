# Contributing

## Branches

| Branch | Purpose | How changes get in |
| --- | --- | --- |
| `release/vX.Y.Z` | Work for one release | Squash merge from a work branch |
| `main` | Released code | Merge commit from a release branch only |

Start work from the open release branch and open the pull request against it.

Never squash a release branch into `main`. semantic-release reads the individual commits, and a squash hides them.

## Names

Branches follow [Conventional Branch](https://conventionalbranch.org): `feature/label-filter`, `bugfix/empty-column`, `chore/update-gpui`.

Pull request titles follow [Conventional Commits](https://www.conventionalcommits.org), because the title becomes the squash commit. Commits inside a work branch should follow it too, but only the title is checked.

| Title | Release |
| --- | --- |
| `fix: ...`, `perf: ...`, `revert: ...` | Patch |
| `feat: ...` | Minor |
| `feat!: ...`, or a `BREAKING CHANGE:` footer | Minor until 1.0, then major |
| `docs`, `test`, `build`, `ci`, `style`, `refactor`, `chore` | None |

## Releasing

1. Create `release/vX.Y.Z` from `main`, named for the version you expect: the next minor if it will hold a `feat`, or the next patch if it holds only fixes.
2. Squash merge work into it. The macOS check still runs here but does not block a merge, because GitHub often has no macOS machine free. `main` requires it, so look at it before you release.
3. Open a pull request from it into `main`, titled `chore: release vX.Y.Z`. A check compares the branch name with the version semantic-release works out. If they differ, create a branch with the right name from the same commit and open the pull request from that.
4. Merge with a merge commit. The Release workflow pushes the `vX.Y.Z` tag and publishes a GitHub release with notes. It attaches no builds yet.

An urgent fix is a patch release: start its branch from `main`, even when a larger release is open. If two release branches are open, re-run the check on the second one after the first is merged, because its version may have changed.

The tag is the version of record. Nothing is committed back to `main`, so the version in `Cargo.toml` does not change on release.

To leave 0.x, remove the `breaking` rule from `.releaserc.json` and merge a breaking change.

## Repository settings

An administrator applies these once:

```sh
gh api -X PATCH repos/AbyssinianSystems/kitban \
  -F allow_squash_merge=true -F allow_merge_commit=true -F allow_rebase_merge=false \
  -f squash_merge_commit_title=PR_TITLE -f squash_merge_commit_message=COMMIT_MESSAGES
gh api repos/AbyssinianSystems/kitban/rulesets --input .github/rulesets/main.json
gh api repos/AbyssinianSystems/kitban/rulesets --input .github/rulesets/release.json
```
