// Commits the version that plan.mjs worked out on top of a release branch.
// That commit is what gets built, tested, merged and, last of all, tagged.
// Nothing here makes a tag.
//
//   node .github/scripts/release/cut.mjs <checkout> <branch> release|dry-run <plan folder>
//
// This job holds the tokens that can write, so it runs only this workflow's
// own scripts and nothing from the branch. The plan comes from a job that ran
// the branch's release config, so it is checked here before it is used.
import { execFileSync } from "node:child_process";
import { appendFileSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { belongs, commitVersion, mergedRelease, planProblems, problems, releaseTitle, versionOnMain } from "./cut-steps.mjs";

const [root, branch, mode, folder] = process.argv.slice(2);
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
const stop = (...texts) => {
  for (const text of texts) console.log(`::error::${text}`);
  process.exit(1);
};

if (mode !== "release" && mode !== "dry-run") stop(`Nothing is committed in ${mode} mode.`);
const plan = JSON.parse(readFileSync(join(folder, "plan.json"), "utf8"));
const wrong = planProblems(plan, git("rev-parse", "HEAD"));
if (wrong.length) stop(...wrong);
const { version, closes } = plan;
const notes = readFileSync(join(folder, "notes.md"), "utf8").trim();

const found = [...problems(git, branch)];
if (!belongs(version, branch)) found.push(`v${version} does not belong to ${branch}. Nothing was committed.`);
for (const problem of found) console.log(`::${mode === "release" ? "error" : "warning"}::${problem}`);
if (found.length && (mode === "release" || !/^release\/\d+\.\d+$/.test(branch))) process.exit(1);

const tag = `v${version}`;
const head = `release/${tag}`;
if (mode === "release") {
  // A version that was merged and not tagged would be computed again. The
  // pull request can be renamed, so its commit on main counts too.
  const commit = versionOnMain(git, version);
  const owner = env.GITHUB_REPOSITORY.split("/")[0];
  const pr = mergedRelease(api(`pulls?state=closed&base=main&head=${owner}:${head}&per_page=100`), version);
  const where = pr ? `as #${pr.number}` : commit && `in ${commit.slice(0, 7)}`;
  if (where) stop(`${tag} is already merged ${where} and has no tag. Finish it: re-run the failed jobs of the Release run that published it.`);
}

const sha = commitVersion(git, root, version);

// What the second run needs to know: outputs do not cross runs.
const info = join(env.RUNNER_TEMP ?? root, "release-info");
mkdirSync(info, { recursive: true });
writeFileSync(join(info, "release.json"), `${JSON.stringify({ sha, tag, mode, branch })}\n`);
writeFileSync(join(info, "notes.md"), `${notes}\n`);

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
const title = releaseTitle(version);
const body = [
  `Releases ${tag} from \`${branch}\`. A draft until the maintainer runs Release in \`publish\` mode with run ID ${env.GITHUB_RUN_ID}, which merges it and then tags it.`,
  "Do not merge it by hand or squash it: the tag goes on this branch's own commit. Do not push to this branch. A new commit would not be the one that was built and tested.",
  // Not the notes: they come from the job that ran the branch's release config,
  // and text here can close issues. They go in the draft release, which cannot.
  `The Windows, Linux and macOS checks are posted by that run when its builds and tests pass. Its summary has the release notes: ${env.GITHUB_SERVER_URL ?? "https://github.com"}/${env.GITHUB_REPOSITORY}/actions/runs/${env.GITHUB_RUN_ID}`,
  closes.map((n) => `Closes #${n}`).join("\n"),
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
