// Commits the version that plan.mjs worked out on top of a release branch.
// That commit is what gets built, tested and, last of all, tagged. Nothing
// here makes a tag or touches a branch.
//
//   node .github/scripts/release/cut.mjs <checkout> <branch> release|dry-run <plan folder>
//
// This job holds a token that can write, so it runs only this workflow's own
// scripts and nothing from the branch. The plan comes from a job that ran the
// branch's release config, so it is checked here before it is used.
import { execFileSync } from "node:child_process";
import { appendFileSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { belongs, commitVersion, planProblems, problems } from "./cut-steps.mjs";

const [root, branch, mode, folder] = process.argv.slice(2);
const { env } = process;
const git = (...args) => execFileSync("git", args, { cwd: root, env, encoding: "utf8", maxBuffer: 64 << 20 }).trim();
const stop = (...texts) => {
  for (const text of texts) console.log(`::error::${text}`);
  process.exit(1);
};

if (mode !== "release" && mode !== "dry-run") stop(`Nothing is committed in ${mode} mode.`);
const plan = JSON.parse(readFileSync(join(folder, "plan.json"), "utf8"));
const wrong = planProblems(plan, git("rev-parse", "HEAD"));
if (wrong.length) stop(...wrong);
const { version } = plan;

const found = problems(git, root, branch);
if (!belongs(version, branch)) found.push(`v${version} does not belong to ${branch}.`);
if (found.length && mode === "release") stop(...found);
for (const problem of found) console.log(`::warning::${problem}`);

const sha = commitVersion(git, root, version);
// Not a branch: it starts no workflow, no branch rule covers it, and nothing
// can be merged into it by mistake. The last job deletes it.
git("push", "-q", "origin", `${sha}:refs/cut/${env.GITHUB_RUN_ID}`);
for (const line of [`sha=${sha}`, `tag=v${version}`]) {
  console.log(line);
  if (env.GITHUB_OUTPUT) appendFileSync(env.GITHUB_OUTPUT, `${line}\n`);
}
