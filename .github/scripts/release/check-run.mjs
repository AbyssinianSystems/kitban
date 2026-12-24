// First job of Release in `publish` mode: is the run it was given fit to
// publish? A run's own green tick is not enough, because GitHub counts a
// skipped job as passed.
//
//   node .github/scripts/release/check-run.mjs gate                the approval it will wait for
//   node .github/scripts/release/check-run.mjs jobs <run id>       the run and its jobs
//   node .github/scripts/release/check-run.mjs origin <run id>     where a real release was started
//   node .github/scripts/release/check-run.mjs pr <tag> <sha>      its pull request
import { execFileSync } from "node:child_process";
import { appendFileSync, realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";

export const WORKFLOW = ".github/workflows/release.yml";

/** Every job that has to have run, by the name GitHub gives it. */
export const REQUIRED = ["sync", "plan", "cut", "build (windows-latest)", "build (ubuntu-24.04)", "build (macos-latest)", "ready"];

/** Why the run cannot be published. An empty list means it can. */
export function runProblems(run, jobs) {
  if (run.path?.split("@")[0] !== WORKFLOW || run.event !== "workflow_dispatch") {
    return [`Run ${run.id} is not a Release run.`];
  }
  if (run.status !== "completed") return [`Run ${run.id} has not finished.`];
  const found = [];
  for (const name of REQUIRED) {
    const job = jobs.find((j) => j.name === name);
    if (!job) found.push(`${name}: did not run`);
    else if (job.conclusion !== "success") found.push(`${name}: ${job.conclusion}`);
  }
  // Anything else in the build counts too, such as a platform added later.
  for (const job of jobs) {
    if (job.name.startsWith("build") && !REQUIRED.includes(job.name) && job.conclusion !== "success") {
      found.push(`${job.name}: ${job.conclusion}`);
    }
  }
  return found;
}

/**
 * Why the `approve` job would not stop for the right person. `env` is
 * undefined when there is no such environment, and `policies` are the
 * branches and tags it may be used from.
 */
export function gateProblems(env, policies = []) {
  const how = "Set it up as CONTRIBUTING.md says.";
  const rule = env?.protection_rules?.find((r) => r.type === "required_reviewers");
  if (!rule?.reviewers?.length) {
    return [`The GitHub environment \`release\` has no required reviewer, so nothing would wait for approval. ${how}`];
  }
  const found = [];
  if (env.can_admins_bypass !== false) found.push(`Administrators can skip the approval of the \`release\` environment. ${how}`);
  const onlyMain = policies.length === 1 && policies[0].name === "main" && (policies[0].type ?? "branch") === "branch";
  if (!env.deployment_branch_policy?.custom_branch_policies || !onlyMain) {
    found.push(`The \`release\` environment must be limited to the branch main. ${how}`);
  }
  return found;
}

/**
 * Why a run cannot be published as a real release. A changed copy of the
 * workflow on another branch could otherwise pass as tested. Both are needed:
 * a merged branch leaves its commits on main, and a tag can also be named main.
 * `compared` is the run's commit compared with main, main being the head.
 */
export function originProblems(run, compared) {
  const found = [];
  if (run.head_branch !== "main") found.push(`Run ${run.id} was started on ${run.head_branch}, not on main.`);
  if (!["ahead", "identical"].includes(compared?.status)) found.push(`Run ${run.id} used a copy of the workflow that is not on main.`);
  return found;
}

/** Why the release pull request cannot be merged as what was tested. */
export function prProblems(pr, tag, sha) {
  if (!pr) return [`There is no pull request from release/${tag} to main.`];
  if (pr.head.sha !== sha) return [`#${pr.number} is at ${pr.head.sha}, but ${sha} was built and tested. Run Release again.`];
  if (pr.state === "closed" && !pr.merged_at) return [`#${pr.number} was closed without merging.`];
  return [];
}

function main([command, ...args]) {
  const repo = process.env.GITHUB_REPOSITORY;
  const api = (path) => JSON.parse(execFileSync("gh", ["api", `repos/${repo}/${path}`], { encoding: "utf8", maxBuffer: 64 << 20 }));
  let found;
  if (command === "gate") {
    // The list, because asking for a missing environment by name is an error.
    const env = api("environments?per_page=100").environments.find((e) => e.name === "release");
    const custom = env?.deployment_branch_policy?.custom_branch_policies;
    found = gateProblems(env, custom ? api("environments/release/deployment-branch-policies?per_page=100").branch_policies : []);
  } else if (command === "jobs") {
    const [id] = args;
    if (!/^\d+$/.test(id ?? "")) found = ["Give the ID of the Release run to publish: the number in its address."];
    else found = runProblems(api(`actions/runs/${id}`), api(`actions/runs/${id}/jobs?filter=latest&per_page=100`).jobs);
  } else if (command === "origin") {
    const run = api(`actions/runs/${args[0]}`);
    found = originProblems(run, api(`compare/${run.head_sha}...main`));
  } else if (command === "pr") {
    const [tag, sha] = args;
    const owner = repo.split("/")[0];
    // Newest first: an earlier cut of the same version left a closed one behind.
    const [pr] = api(`pulls?state=all&base=main&head=${owner}:release/${tag}&sort=created&direction=desc`);
    found = prProblems(pr, tag, sha);
    if (!found.length && process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `pr=${pr.html_url}\n`);
  } else {
    found = ["usage: check-run.mjs gate | jobs <run id> | origin <run id> | pr <tag> <sha>"];
  }
  for (const problem of found) console.log(`::error::${problem}`);
  if (found.length) process.exit(1);
  console.log("ok");
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main(process.argv.slice(2));
