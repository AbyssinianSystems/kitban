// First job of the Release workflow: works out the next version of a release
// branch and commits it. That commit is what gets built, tested, merged and,
// last of all, tagged. Nothing here makes a tag that leaves this machine.
//
//   node .github/scripts/release/cut.mjs <checkout> <branch> release|dry-run|version-only
//
// semantic-release runs in dry-run mode only, for the version and the notes:
// left to itself it tags before anything is built. The release rules come from
// the branch's own .releaserc.json.
import { execFileSync } from "node:child_process";
import { appendFileSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import semanticRelease from "semantic-release";
import { baseline, belongs, commitVersion, issues, lastTag, nextPatch, ownCommits, problems, pullRequests } from "./cut-steps.mjs";

const [root, branch, mode] = process.argv.slice(2);
const { env } = process;
const run = (command, args, extra) =>
  execFileSync(command, args, { cwd: root, env: { ...env, ...extra }, encoding: "utf8", maxBuffer: 64 << 20 }).trim();
const git = (...args) => run("git", args);
const api = (path) => JSON.parse(run("gh", ["api", `repos/${env.GITHUB_REPOSITORY}/${path}`]));
const output = (values) => {
  for (const [key, value] of Object.entries(values)) {
    console.log(`${key}=${value}`);
    if (env.GITHUB_OUTPUT) appendFileSync(env.GITHUB_OUTPUT, `${key}=${value}\n`);
  }
};
const summary = (text) => {
  console.log(text);
  if (env.GITHUB_STEP_SUMMARY) appendFileSync(env.GITHUB_STEP_SUMMARY, `${text}\n`);
};
const stop = (text) => {
  console.log(`::error::${text}`);
  process.exit(1);
};

const found = problems(git, branch);
for (const problem of found) console.log(`::${mode === "release" ? "error" : "warning"}::${problem}`);
if (found.length && (mode === "release" || !/^release\/\d+\.\d+$/.test(branch))) process.exit(1);

const since = lastTag(git);
if (baseline(git)) summary("No release yet, so versions are counted from 0.0.0.");

const result = await semanticRelease(
  {
    dryRun: true,
    branches: [branch],
    plugins: ["@semantic-release/commit-analyzer", fileURLToPath(new URL("./notes.mjs", import.meta.url))],
  },
  // It reads the branch from the workflow's ref, which is always main.
  { cwd: root, env: { ...env, GITHUB_REF: `refs/heads/${branch}`, GITHUB_REF_NAME: branch } },
);

let version = result ? result.nextRelease.version : undefined;
let notes = result ? result.nextRelease.notes : "";
if (!version) {
  summary("Nothing to release: no `feat`, `fix`, `perf`, `revert` or breaking change since the last release.");
  if (mode !== "dry-run") process.exit(mode === "release" ? 1 : 0);
  version = nextPatch(lastTag(git).slice(1));
  notes = "";
  summary(`The dry run goes on as ${version}.`);
}
const tag = `v${version}`;
summary(`## ${tag} from ${branch}\n\n${notes}\n`);
if (!belongs(version, branch)) {
  const text = `The pull request titles make this ${tag}, which does not belong to ${branch}. Nothing was committed.`;
  if (mode === "release") stop(text);
  console.log(`::warning::${text}`);
}

// One line for each issue, from the "Part of #N" of the pull requests in this release.
const subjects = [...ownCommits(git, since)].map((sha) => git("log", "-1", "--format=%s", sha));
const closes = issues(pullRequests(subjects).map((number) => api(`pulls/${number}`).body)).map((n) => `Closes #${n}`);
summary(closes.length ? closes.join("\n") : "No pull request in this release names an issue.");
if (mode === "version-only") process.exit(0);

const head = `release/${tag}`;
if (mode === "release") {
  // A version that was merged and not tagged would be computed again.
  const owner = env.GITHUB_REPOSITORY.split("/")[0];
  const merged = api(`pulls?state=closed&base=main&head=${owner}:${head}&per_page=100`).find((pr) => pr.merged_at);
  if (merged) stop(`${tag} is already merged as #${merged.number} and has no tag. Finish it: re-run the failed jobs of the Release run that published it.`);
}

const sha = commitVersion(git, root, version);

// What the second run needs to know: outputs do not cross runs.
const info = join(env.RUNNER_TEMP ?? root, "release-info");
mkdirSync(info, { recursive: true });
writeFileSync(join(info, "release.json"), `${JSON.stringify({ sha, tag, mode, branch })}\n`);
writeFileSync(join(info, "notes.md"), `${notes.trim()}\n`);

if (mode === "dry-run") {
  // Not a branch: it starts no workflow and shows up nowhere. The last job deletes it.
  git("push", "-q", "origin", `${sha}:refs/dry-run/${env.GITHUB_RUN_ID}`);
  output({ sha, tag });
  process.exit(0);
}

// Left by a cut that was never merged. Deleting it closes that pull request,
// so the new one gets its own checks.
if (git("ls-remote", "origin", `refs/heads/${head}`)) git("push", "-q", "origin", "--delete", head);
git("push", "-q", "origin", `${sha}:refs/heads/${head}`);

// Not `feat`: this commit is merged on top of the tag, so it would count
// towards the release after this one.
const title = `chore(release): ${version}`;
const body = [
  `Releases ${tag} from \`${branch}\`. A draft until the maintainer runs Release in \`publish\` mode with run ID ${env.GITHUB_RUN_ID}, which merges it and then tags it.`,
  "Do not merge it by hand or squash it: the tag goes on this branch's own commit. Do not push to this branch. A new commit would not be the one that was built and tested.",
  "The Windows, Linux and macOS checks are posted by that run when its builds and tests pass.",
  notes.trim(),
  closes.join("\n"),
].filter(Boolean).join("\n\n");
// A pull request opened with the workflow's own token gets no checks, so it takes the release app's token.
if (env.RELEASE_TOKEN) {
  const pr = run("gh", ["pr", "create", "--draft", "--base", "main", "--head", head, "--title", title, "--body", body], {
    GH_TOKEN: env.RELEASE_TOKEN,
  });
  summary(`Draft pull request: ${pr}`);
} else {
  summary(`Open a draft pull request titled \`${title}\`: https://github.com/${env.GITHUB_REPOSITORY}/compare/main...${head}?expand=1`);
}
output({ sha, tag });
