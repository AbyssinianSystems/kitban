// Stops a release early if its `approve` job would not wait for the right person.
//
//   node .github/scripts/release/check-gate.mjs
import { execFileSync } from "node:child_process";
import { realpathSync } from "node:fs";
import { fileURLToPath } from "node:url";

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

function main() {
  const api = (path) => JSON.parse(execFileSync("gh", ["api", `repos/${process.env.GITHUB_REPOSITORY}/${path}`], { encoding: "utf8" }));
  // The list, because asking for a missing environment by name is an error.
  const env = api("environments?per_page=100").environments.find((e) => e.name === "release");
  const custom = env?.deployment_branch_policy?.custom_branch_policies;
  const found = gateProblems(env, custom ? api("environments/release/deployment-branch-policies?per_page=100").branch_policies : []);
  for (const problem of found) console.log(`::error::${problem}`);
  if (found.length) process.exit(1);
  console.log("ok");
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) main();
