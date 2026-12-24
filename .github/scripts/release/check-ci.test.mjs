import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { CHECKS, ciProblems } from "./check-ci.mjs";

const [windows, linux] = CHECKS;
const run = (name, change) => ({
  name, app: { slug: "github-actions" }, status: "completed", conclusion: "success", started_at: "2027-01-02T00:00:00Z", html_url: "u", ...change,
});

test("a release needs every CI job to have passed on its commit", () => {
  assert.deepEqual(ciProblems([run(windows), run(linux)]), []);
  assert.equal(ciProblems([]).length, 2);
  assert.match(ciProblems([run(linux)]).join(), /there is no `check \(windows-latest\)`/);
  assert.match(ciProblems([run(windows), run(linux, { app: { slug: "other" } })]).join(), /has not run/);
  assert.match(ciProblems([run(windows), run(linux, { status: "in_progress", conclusion: null })]).join(), /still running/);
  assert.match(ciProblems([run(windows, { conclusion: "failure" }), run(linux)]).join(), /did not pass on this commit \(failure\)/);
});

test("the newest run counts", () => {
  const later = { started_at: "2027-01-02T01:00:00Z" };
  assert.deepEqual(ciProblems([run(windows), run(linux, { conclusion: "failure" }), run(linux, later)]), []);
  assert.match(ciProblems([run(windows), run(linux), run(linux, { ...later, conclusion: "failure" })]).join(), /failure/);
});

test("they are the checks the rulesets require", () => {
  for (const file of ["main", "release"]) {
    const required = JSON.parse(readFileSync(new URL(`../../rulesets/${file}.json`, import.meta.url), "utf8"))
      .rules.find((rule) => rule.type === "required_status_checks")
      .parameters.required_status_checks.map((check) => check.context);
    assert.deepEqual(required, ["conventions", ...CHECKS], file);
  }
});
