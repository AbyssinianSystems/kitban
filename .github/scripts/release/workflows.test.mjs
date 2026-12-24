// What the release workflows must keep doing, whatever else changes in them.
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { gateProblems } from "./check-gate.mjs";

const folder = new URL("../../workflows/", import.meta.url);
/** A workflow without its comments. */
const read = (name) => readFileSync(new URL(name, folder), "utf8").split("\n").filter((line) => !/^\s*#/.test(line)).join("\n");
/** The jobs of a workflow as text, by name. */
const jobs = (name) => {
  const parts = read(name).split(/^jobs:$/m)[1].split(/^  ([\w-]+):$/m).slice(1);
  return Object.fromEntries(parts.flatMap((part, i) => (i % 2 ? [] : [[part, parts[i + 1]]])));
};
const needs = (job) => (job.match(/^    needs: \[?([^\]\n]*)\]?$/m)?.[1] ?? "").split(", ").filter(Boolean);
const release = jobs("release.yml");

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
  for (const policies of [[], [...main, { name: "release/*", type: "branch" }], [{ name: "main", type: "tag" }], [{ name: "*", type: "branch" }]]) {
    assert.match(gateProblems(env, policies)[0], /limited to the branch main/);
  }
});

test("a release starts by hand only, and only for the maintainer", () => {
  assert.equal(read("release.yml").match(/^  (push|pull_request|schedule|workflow_call|workflow_run|issues):/gm), null);
  const first = (job) => job.split(/^      - /m)[1];
  assert.match(first(release.plan), /triggering_actor[^]*== Rihoj/);
  assert.match(first(release.publish), /triggering_actor[^]*== Rihoj/);
});

test("nothing is tagged or published without the approval", () => {
  assert.match(release.approve, /^    environment: release$/m);
  assert.deepEqual(needs(release.approve), ["ready"]);
  assert.deepEqual(needs(release.ready), ["cut", "build", "build-mac"]);
  assert.ok(needs(release.publish).includes("approve"));
  // A status function in `if` would run the job without the approval.
  for (const name of ["build", "build-mac", "ready", "approve", "publish"]) assert.doesNotMatch(release[name], /^    if:/m, name);
  // The app's token, which is what can tag, exists only after it.
  for (const [name, job] of Object.entries(release)) if (name !== "publish") assert.doesNotMatch(job, /create-github-app-token/, name);
});

test("a dry run changes nothing", () => {
  const changing = release.publish.split(/^      - /m).slice(1).filter((step) => /git\/refs|gh release/.test(step));
  assert.equal(changing.length, 2);
  for (const step of changing) assert.match(step, /^        if: inputs\.mode == 'release'$/m);
});

test("the tested commit is kept until the run succeeds, so that failed jobs can be re-run", () => {
  assert.deepEqual(needs(release.cleanup), ["publish"]);
  assert.doesNotMatch(release.cleanup, /^    if:/m);
});

test("only the job that can do no harm runs the branch's release config", () => {
  assert.match(release.plan, /plan\.mjs/);
  assert.doesNotMatch(release.plan, /id-token|: write|cache/);
  assert.match(release.plan, /^    permissions:\n      contents: read\n      pull-requests: read.*\n    \w/m);
  for (const name of ["cut", "ready", "publish", "cleanup"]) assert.doesNotMatch(release[name], /npm |plan\.mjs|semantic-release|setup-node/, name);
});

test("the version commit is tested as it ships, with macOS last", () => {
  const { build } = jobs("build.yml");
  assert.match(build, /ref: \$\{\{ inputs\.sha \}\}/);
  assert.match(build, /- run: cargo test --workspace --locked$/m);
  assert.doesNotMatch(read("build.yml"), /cache|continue-on-error/);
  for (const name of ["build", "build-mac"]) assert.match(release[name], /sha: \$\{\{ needs\.cut\.outputs\.sha \}\}/, name);
  assert.doesNotMatch(release.build, /macos/);
  assert.ok(needs(release["build-mac"]).includes("build"));
});

test("files are taken by name, one for each system that is built", () => {
  const systems = [release.build, release["build-mac"]].flatMap((job) => JSON.parse(job.match(/systems: '(.*)'/)[1]));
  for (const name of ["ready", "publish"]) {
    assert.doesNotMatch(release[name], /pattern:|merge-multiple/);
    assert.deepEqual([...release[name].matchAll(/name: kitban-(.*)$/gm)].map((m) => m[1]).sort(), [...systems].sort(), name);
  }
});

test("no workflow runs with this repository's secrets on behalf of a pull request", () => {
  for (const name of readdirSync(folder)) assert.doesNotMatch(read(name), /pull_request_target/, name);
});

test("merging up ignores forks and never runs a branch's code", () => {
  const text = read("merge-up.yml");
  assert.match(text, /workflow_run\.head_repository\.full_name == github\.repository/);
  // A name from the event is text a contributor can choose.
  assert.doesNotMatch(text.split(/^    steps:$/m)[1], /github\.event\./);
  assert.match(text, /git checkout -q --detach "\$GITHUB_SHA"/);
});

test("merging up starts after the workflows it waits for", () => {
  const names = read("merge-up.yml").match(/^    workflows: \[(.*)\]$/m)[1].split(", ");
  assert.deepEqual(names, ["ci.yml", "release.yml"].map((name) => read(name).match(/^name: (.*)$/m)[1]));
});

test("the locks let the release app pass, and only it may tag", () => {
  const read = (name) => JSON.parse(readFileSync(new URL(`../../rulesets/${name}.json`, import.meta.url), "utf8"));
  const who = (name) => (read(name).bypass_actors ?? []).map((actor) => actor.actor_type);
  assert.deepEqual(who("lock-version-tags"), ["Integration"]);
  assert.deepEqual(who("lock-branches"), ["OrganizationAdmin", "Integration"]);
  // The rulesets with the checks let nobody pass.
  for (const name of ["main", "release", "no-force-push", "version-tags"]) assert.deepEqual(who(name), [], name);
});
