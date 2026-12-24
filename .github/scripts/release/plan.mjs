// Works out the next version of a release branch, its notes and the issues it
// closes, and writes them down for cut.mjs. It changes nothing.
//
//   node .github/scripts/release/plan.mjs <checkout> <branch> <mode> <folder to write to>
//
// semantic-release reads the branch's own .releaserc.json, and a config file
// can load code. So this runs in a job of its own that can only read, and
// cut.mjs checks everything it is handed. Keep tokens out of this job.
//
// semantic-release runs in dry-run mode only, for the version and the notes:
// left to itself it tags before anything is built.
import { execFileSync } from "node:child_process";
import { appendFileSync, mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import semanticRelease from "semantic-release";
import { baseline, belongs, issues, lastTag, nextPatch, ownCommits, problems, pullRequests } from "./cut-steps.mjs";

const [root, branch, mode, folder] = process.argv.slice(2);
const { env } = process;
const run = (command, args) => execFileSync(command, args, { cwd: root, env, encoding: "utf8", maxBuffer: 64 << 20 }).trim();
const git = (...args) => run("git", args);
const api = (path) => JSON.parse(run("gh", ["api", `repos/${env.GITHUB_REPOSITORY}/${path}`]));
const summary = (text) => {
  console.log(text);
  if (env.GITHUB_STEP_SUMMARY) appendFileSync(env.GITHUB_STEP_SUMMARY, `${text}\n`);
};
const strict = mode === "release";

const found = problems(git, branch);
for (const problem of found) console.log(`::${strict ? "error" : "warning"}::${problem}`);
if (found.length && (strict || !/^release\/\d+\.\d+$/.test(branch))) process.exit(1);

const base = git("rev-parse", "HEAD");
const since = lastTag(git);
if (baseline(git)) summary("No release yet, so versions are counted from 0.0.0.");

// semantic-release wants to be allowed to push, also for a dry run. It gets a
// copy of the branch on this machine, so this job needs no token that can write.
const copy = join(mkdtempSync(join(tmpdir(), "kitban-plan-")), "repo.git");
// Its HEAD has to name the branch, or semantic-release cannot fetch from it.
execFileSync("git", ["init", "-q", "--bare", `--initial-branch=${branch}`, copy]);
git("push", "-q", copy, `HEAD:refs/heads/${branch}`, "--tags");

const result = await semanticRelease(
  {
    dryRun: true,
    branches: [branch],
    repositoryUrl: pathToFileURL(copy).href,
    plugins: ["@semantic-release/commit-analyzer", fileURLToPath(new URL("./notes.mjs", import.meta.url))],
  },
  // It reads the branch from the workflow's ref, which is always main.
  { cwd: root, env: { ...env, GITHUB_REF: `refs/heads/${branch}`, GITHUB_REF_NAME: branch } },
);

let version = result ? result.nextRelease.version : undefined;
let notes = result ? result.nextRelease.notes : "";
if (!version) {
  summary("Nothing to release: no `feat`, `fix`, `perf`, `revert` or breaking change since the last release.");
  if (mode !== "dry-run") process.exit(strict ? 1 : 0);
  version = nextPatch(lastTag(git).slice(1));
  notes = "";
  summary(`The dry run goes on as ${version}.`);
}
summary(`## v${version} from ${branch}\n\n${notes}\n`);
if (!belongs(version, branch)) {
  const text = `The pull request titles make this v${version}, which does not belong to ${branch}. Nothing was committed.`;
  console.log(`::${strict ? "error" : "warning"}::${text}`);
  if (strict) process.exit(1);
}

// One line for each issue, from the "Part of #N" of the pull requests in this release.
const subjects = [...ownCommits(git, since)].map((sha) => git("log", "-1", "--format=%s", sha));
const closes = issues(pullRequests(subjects).map((number) => api(`pulls/${number}`).body));
summary(closes.length ? closes.map((n) => `Closes #${n}`).join("\n") : "No pull request in this release names an issue.");

mkdirSync(folder, { recursive: true });
writeFileSync(join(folder, "plan.json"), `${JSON.stringify({ version, base, closes })}\n`);
writeFileSync(join(folder, "notes.md"), `${notes.trim()}\n`);
if (env.GITHUB_OUTPUT) appendFileSync(env.GITHUB_OUTPUT, `version=${version}\n`);
