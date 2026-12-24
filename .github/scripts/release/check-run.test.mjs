import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { REQUIRED, WORKFLOW, gateProblems, originProblems, prProblems, runProblems } from "./check-run.mjs";

const run = { id: 1, path: WORKFLOW, event: "workflow_dispatch", status: "completed", conclusion: "success" };
// The second step's own jobs are always skipped in the first run.
const jobs = [...REQUIRED.map((name) => ({ name, conclusion: "success" })), { name: "publish", conclusion: "skipped" }];
const but = (name, conclusion) => jobs.map((j) => (j.name === name ? { name, conclusion } : j));

test("a run where every job passed can be published", () => assert.deepEqual(runProblems(run, jobs), []));

test("a skipped, cancelled, failed or missing job stops it, whatever the run says", () => {
  const mac = "build (macos-latest)";
  for (const conclusion of ["skipped", "cancelled", "failure", null]) {
    assert.deepEqual(runProblems(run, but(mac, conclusion)), [`${mac}: ${conclusion}`]);
  }
  assert.deepEqual(runProblems(run, jobs.filter((j) => j.name !== mac)), [`${mac}: did not run`]);
});

test("a build job this list does not know yet still counts", () => {
  assert.deepEqual(runProblems(run, [...jobs, { name: "build (new)", conclusion: "failure" }]), ["build (new): failure"]);
});

test("only a finished Release run counts", () => {
  assert.match(runProblems({ ...run, path: ".github/workflows/ci.yml" }, jobs)[0], /not a Release run/);
  assert.match(runProblems({ ...run, status: "in_progress" }, jobs)[0], /has not finished/);
});

test("the pull request must still be at the tested commit", () => {
  const pr = { number: 5, state: "open", merged_at: null, head: { sha: "a" } };
  assert.deepEqual(prProblems(pr, "v1.0.0", "a"), []);
  assert.match(prProblems(pr, "v1.0.0", "b")[0], /#5 is at a, but b was built/);
  assert.match(prProblems(undefined, "v1.0.0", "a")[0], /no pull request/);
  assert.match(prProblems({ ...pr, state: "closed" }, "v1.0.0", "a")[0], /closed without merging/);
  // Publishing again after it merged and a later job failed.
  assert.deepEqual(prProblems({ ...pr, state: "closed", merged_at: "now" }, "v1.0.0", "a"), []);
});

test("publishing needs an environment that the maintainer has to approve, from main only", () => {
  const rule = { type: "required_reviewers", reviewers: [{ type: "User", reviewer: { login: "owner" } }] };
  const env = {
    protection_rules: [{ type: "branch_policy" }, rule],
    can_admins_bypass: false,
    deployment_branch_policy: { protected_branches: false, custom_branch_policies: true },
  };
  const main = [{ name: "main", type: "branch" }];
  assert.deepEqual(gateProblems(env, main), []);
  for (const none of [undefined, {}, { ...env, protection_rules: [{ type: "branch_policy" }] }, { ...env, protection_rules: [{ ...rule, reviewers: [] }] }]) {
    assert.match(gateProblems(none, main)[0], /no required reviewer/);
  }
  assert.match(gateProblems({ ...env, can_admins_bypass: true }, main)[0], /Administrators can skip/);
  assert.match(gateProblems({ ...env, deployment_branch_policy: null }, main)[0], /limited to the branch main/);
  assert.match(gateProblems({ ...env, deployment_branch_policy: { protected_branches: true, custom_branch_policies: false } }, main)[0], /limited to the branch main/);
  for (const policies of [[], [...main, { name: "release/*", type: "branch" }], [{ name: "main", type: "tag" }], [{ name: "*", type: "branch" }]]) {
    assert.match(gateProblems(env, policies)[0], /limited to the branch main/);
  }
});

test("a real release must have been started on main, from a commit that is on main", () => {
  const onMain = { id: 1, head_branch: "main" };
  assert.deepEqual(originProblems(onMain, { status: "ahead" }), []);
  assert.deepEqual(originProblems(onMain, { status: "identical" }), []);
  assert.match(originProblems({ ...onMain, head_branch: "claude/x" }, { status: "ahead" })[0], /started on claude\/x/);
  // A tag named main: the name is right and the commit is not.
  for (const status of ["diverged", "behind", undefined]) assert.match(originProblems(onMain, { status })[0], /not on main/);
});

const workflow = readFileSync(new URL("../../workflows/release.yml", import.meta.url), "utf8");
// A job's own lines, without comments: the comment above the next job is not part of it.
const job = (name) =>
  workflow.split(new RegExp(`^  ${name}:$`, "m"))[1].split(/^  \w+:$/m)[0].split("\n").filter((line) => !/^\s*#/.test(line)).join("\n");

test("the workflow starts by hand only", () => {
  assert.match(workflow, /^on:\n  workflow_dispatch:\n    inputs:\n/m);
  assert.equal(workflow.match(/^  (push|pull_request|pull_request_target|schedule|workflow_call|workflow_run|issues):/gm), null);
});

test("only the job that can do no harm runs the branch's release config", () => {
  const plan = job("plan");
  assert.match(plan, /plan\.mjs/);
  assert.doesNotMatch(plan, /id-token|: write|create-github-app-token|cache/);
  assert.match(plan.match(/^    permissions:\n((?:      .*\n)+)/m)[1], /^      contents: read\n      pull-requests: read.*\n$/);
  for (const name of ["sync", "cut", "merge", "publish"]) assert.doesNotMatch(job(name), /npm |plan\.mjs|semantic-release|setup-node/);
  // The token that can push past the release branch's rules is asked for in one place.
  assert.equal(workflow.match(/permission-workflows: write/g).length, 1);
  assert.match(job("sync"), /permission-workflows: write/);
});

test("the build repeats what CI checks", () => {
  const ci = readFileSync(new URL("../../workflows/ci.yml", import.meta.url), "utf8");
  const steps = ci.match(/^ +- run: cargo (fmt|clippy|test) .*$/gm);
  assert.equal(steps.length, 3);
  for (const step of steps) assert.ok(job("build").includes(step.trim()), step.trim());
});

test("merging and publishing wait for the approval", () => {
  assert.match(job("approve"), /^    environment: release$/m);
  assert.match(job("approve"), /^    if: needs\.verify\.outputs\.mode == 'release'$/m);
  assert.match(job("merge"), /^    needs: \[verify, approve\]$/m);
  assert.match(job("publish"), /^    needs: \[verify, merge\]$/m);
  // A status function in `if` would run the job without the approval.
  for (const name of ["merge", "publish"]) assert.doesNotMatch(job(name), /^    if:.*(always|cancelled|failure)\(/m);
});

test("the list names every platform the workflow builds", () => {
  const systems = job("build").match(/^ +os: \[(.*)\]$/m)[1].split(", ").map((os) => `build (${os})`);
  assert.deepEqual(systems.sort(), REQUIRED.filter((n) => n.startsWith("build")).sort());
});

test("the checks it posts are the ones CI leaves out on the release pull request", () => {
  const posted = [...job("ready").matchAll(/"(check \([^"]+\))"/g)].map((m) => m[1]).sort();
  const required = JSON.parse(readFileSync(new URL("../../rulesets/main.json", import.meta.url), "utf8"))
    .rules.find((rule) => rule.type === "required_status_checks")
    .parameters.required_status_checks.map((check) => check.context)
    .filter((name) => name.startsWith("check ("))
    .sort();
  assert.deepEqual(posted, required);
});

test("files are taken by name and built without a cache", () => {
  assert.doesNotMatch(workflow, /pattern:|merge-multiple|rust-cache/);
  for (const name of ["ready", "verify", "publish"]) {
    for (const os of ["windows-latest", "ubuntu-24.04", "macos-latest"]) assert.ok(job(name).includes(`name: kitban-${os}\n`), `${name}: ${os}`);
  }
});

test("the plan's notes stay out of the pull request, where text can close issues", () => {
  const cut = readFileSync(new URL("./cut.mjs", import.meta.url), "utf8");
  const body = cut.slice(cut.indexOf("const body = ["), cut.indexOf("].filter(Boolean)"));
  assert.doesNotMatch(body.replace(/^\s*\/\/.*$/gm, ""), /\bnotes\b,/);
});
