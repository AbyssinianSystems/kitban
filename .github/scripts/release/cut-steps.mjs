// The parts of cut.mjs that need only git, kept apart so their tests run
// without installing semantic-release.
import { setVersion } from "./set-version.mjs";

const lines = (text) => text.split("\n").filter(Boolean);

export const isAncestor = (git, a, b) => {
  try {
    git("merge-base", "--is-ancestor", a, b);
    return true;
  } catch {
    return false;
  }
};

/** The newest release tag, or undefined before the first one. */
export const lastTag = (git) => lines(git("tag", "--list", "v*", "--sort=-v:refname"))[0];

/**
 * Before the first release, tags the first commit v0.0.0 in this checkout
 * only. Without an earlier tag semantic-release starts at 1.0.0 instead of
 * 0.1.0. check-version.sh does the same for the release pull request.
 */
export function baseline(git) {
  if (lastTag(git)) return false;
  git("tag", "v0.0.0", lines(git("rev-list", "--max-parents=0", "HEAD")).at(-1));
  return true;
}

/** Why `branch`, checked out where `git` runs, cannot be released now. An empty list means it can. */
export function problems(git, branch) {
  if (!/^release\/\d+\.\d+$/.test(branch)) return [`Releases come from the open release/X.Y branch, not ${branch}.`];
  const found = [];
  // The tested commit is what ships, so whatever main has must already be in it.
  if (!isAncestor(git, "origin/main", "HEAD")) {
    found.push(`${branch} does not have everything on main. Run Release in merge-main mode, then run this again.`);
  }
  // Without this, the same version would be computed again.
  const tag = lastTag(git);
  if (tag && !isAncestor(git, tag, "HEAD")) found.push(`${tag} is not in ${branch} yet. Merge main into it, then run this again.`);
  return found;
}

/** Whether a version is one that release/X.Y may ship: X.Y.0 or a patch of it. */
export const belongs = (version, branch) => version.startsWith(`${branch.replace(/^release\//, "")}.`);

/**
 * Commits that landed on the branch itself, or on main before it was merged
 * in: one for each pull request, not every commit inside one. Before the
 * first release it is every commit, because the first pull requests reached
 * main inside one merge.
 */
export function ownCommits(git, since) {
  if (!since) return new Set(lines(git("rev-list", "HEAD")));
  const list = (head) => lines(git("rev-list", "--first-parent", `${since}..${head}`));
  return new Set([...list("HEAD"), ...list("origin/main")]);
}

/** The pull requests behind those commits, from the titles GitHub writes for a squash and for a merge. */
export function pullRequests(subjects) {
  const found = new Set();
  for (const subject of subjects) {
    const number = subject.match(/\(#(\d+)\)$/)?.[1] ?? subject.match(/^Merge pull request #(\d+) /)?.[1];
    if (number) found.add(Number(number));
  }
  return [...found].sort((a, b) => a - b);
}

/** The issues that pull request texts say they are part of. */
export function issues(bodies) {
  const found = new Set();
  for (const body of bodies) {
    for (const [, number] of (body ?? "").matchAll(/\bPart of #(\d+)\b/gi)) found.add(Number(number));
  }
  return [...found].sort((a, b) => a - b);
}

/**
 * Why a plan from plan.mjs cannot be used. That job runs the branch's release
 * config, so nothing in the plan is taken on trust. `tip` is the branch now.
 */
export function planProblems(plan, tip) {
  const found = [];
  if (typeof plan?.version !== "string" || !/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(plan.version)) {
    found.push("The plan has no version of the form X.Y.Z.");
  }
  if (!Array.isArray(plan?.closes) || !plan.closes.every((n) => Number.isSafeInteger(n) && n > 0)) {
    found.push("The plan's list of issues is not a list of numbers.");
  }
  if (plan?.base !== tip) found.push("The branch moved after its version was worked out. Run this again.");
  return found;
}

export function nextPatch(version) {
  const [major, minor, patch] = version.split(".").map(Number);
  return `${major}.${minor}.${patch + 1}`;
}

/** The title of a version's commit and of its pull request. */
export const releaseTitle = (version) => `chore(release): ${version}`;

/**
 * The merged pull request that released `version`, out of those from its
 * release/vX.Y.Z branch. The branch name is not enough: #14 came from
 * release/v0.1.0 when that was the name of the open release branch.
 */
export const mergedRelease = (pulls, version) =>
  pulls.find((pr) => pr.merged_at && pr.title === releaseTitle(version));

/**
 * The commit on main that carries `version`, if it was merged. A merge commit
 * keeps the version commit as it was made, whatever its pull request was
 * called by then. Work pull requests end in (#N), so they never match.
 */
export const versionOnMain = (git, version) =>
  lines(git("log", "--format=%H %s", "origin/main"))
    .find((line) => line.slice(line.indexOf(" ") + 1) === releaseTitle(version))
    ?.split(" ")[0];

/** Commits the version on top of HEAD and returns the new SHA. */
export function commitVersion(git, root, version) {
  const files = setVersion(root, version);
  if (files.length) git("add", ...files);
  // Empty when the files already say so, as they do before the first release.
  git("commit", "-q", "--allow-empty", "-m", releaseTitle(version));
  return git("rev-parse", "HEAD");
}
