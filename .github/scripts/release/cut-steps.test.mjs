import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { belongs, commitVersion, issues, nextPatch, ownCommits, planProblems, problems, pullRequests } from "./cut-steps.mjs";

/** A repository at 0.1.0, tagged, with `origin/main` at the tag. */
function repo(t) {
  const root = mkdtempSync(join(tmpdir(), "kitban-cut-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  // A git hook can run this suite with GIT_DIR set to the real repository.
  const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !k.startsWith("GIT_")));
  const git = (...args) => execFileSync("git", args, { cwd: root, env, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] }).trim();
  git("init", "-q", "-b", "main");
  git("config", "user.name", "t");
  git("config", "user.email", "t@example.com");
  git("config", "commit.gpgsign", "false");
  writeFileSync(join(root, "Cargo.toml"), '[workspace.package]\nversion = "0.1.0"\n');
  writeFileSync(join(root, "Cargo.lock"), '[[package]]\nname = "kitban-app"\nversion = "0.1.0"\n');
  git("add", ".");
  git("commit", "-q", "-m", "chore(release): 0.1.0");
  git("tag", "v0.1.0");
  const commit = (message) => {
    git("commit", "-q", "--allow-empty", "-m", message);
    return git("rev-parse", "HEAD");
  };
  const mainIs = (ref) => git("update-ref", "refs/remotes/origin/main", ref);
  mainIs("HEAD");
  return { root, git, commit, mainIs };
}

test("a release branch can be released while main is ahead of it", (t) => {
  const { root, git, commit, mainIs } = repo(t);
  git("checkout", "-q", "-b", "release/0.2");
  commit("feat: a");
  git("checkout", "-q", "main");
  commit("feat: for the version after");
  mainIs("HEAD");
  git("checkout", "-q", "release/0.2");
  assert.deepEqual(problems(git, root, "release/0.2"), []);
});

test("a branch without the last release in it is refused", (t) => {
  const { root, git, commit } = repo(t);
  git("checkout", "-q", "-b", "patch");
  commit("fix: shipped as a patch");
  commitVersion(git, root, "0.1.1");
  git("tag", "v0.1.1");
  git("checkout", "-q", "-b", "release/0.2", "v0.1.0");
  commit("feat: a");
  assert.match(problems(git, root, "release/0.2").join(), /v0\.1\.1 is not in release\/0\.2/);
  git("merge", "-q", "--no-ff", "-m", "Merge pull request #3 from o/merge-up/0.1", "v0.1.1");
  assert.deepEqual(problems(git, root, "release/0.2"), []);
});

test("a version changed by hand is refused", (t) => {
  const { root, git } = repo(t);
  commitVersion(git, root, "0.2.0");
  assert.match(problems(git, root, "release/0.2").join(), /is at 0\.2\.0 but the last tag is v0\.1\.0/);
});

test("only release branches are released", (t) => {
  const { root, git } = repo(t);
  for (const branch of ["main", "feat/x", "release/v0.2.0", "release/next", "release/0.2.1"]) {
    assert.match(problems(git, root, branch).join(), /Releases come from a release\/X\.Y branch/, branch);
  }
});

test("a version belongs to the branch named for it", () => {
  assert.ok(belongs("0.1.0", "release/0.1"));
  assert.ok(belongs("0.1.12", "release/0.1"));
  assert.ok(!belongs("0.2.0", "release/0.1"));
  assert.ok(!belongs("0.10.0", "release/0.1"));
  assert.ok(!belongs("1.0.0", "release/0.1"));
  assert.ok(belongs("0.2.0", "main"));
});

test("the version commit sits on the released commit and keeps its SHA through a merge commit", (t) => {
  const { root, git, commit } = repo(t);
  const parent = commit("feat: a");
  const sha = commitVersion(git, root, "0.2.0");
  assert.equal(git("rev-parse", `${sha}^`), parent);
  assert.equal(git("status", "--porcelain"), "");
  assert.equal(git("log", "-1", "--format=%s"), "chore(release): 0.2.0");
  assert.match(readFileSync(join(root, "Cargo.toml"), "utf8"), /^version = "0\.2\.0"$/m);
  assert.match(readFileSync(join(root, "Cargo.lock"), "utf8"), /^version = "0\.2\.0"$/m);
  git("checkout", "-q", "-b", "merged", "v0.1.0");
  git("merge", "-q", "--no-ff", "-m", "Merge pull request #1", sha);
  git("merge-base", "--is-ancestor", sha, "HEAD");
});

test("what landed on the branch counts, also through a merge up, and what is only on main does not", (t) => {
  const { git, commit, mainIs } = repo(t);
  git("checkout", "-q", "-b", "release/0.2");
  const fix = commit("fix: on the release branch (#2)");
  git("checkout", "-q", "main");
  git("checkout", "-q", "-b", "pr");
  const inner = commit("feat: inner");
  git("checkout", "-q", "main");
  const squashed = commit("feat: a (#3)");
  git("merge", "-q", "--no-ff", "-m", "Merge pull request #4 from o/merge-up/0.2", "release/0.2");
  git("merge", "-q", "--no-ff", "-m", "Merge pull request #5 from o/pr", "pr");
  const own = ownCommits(git, "v0.1.0");
  assert.ok(own.has(fix) && own.has(squashed));
  assert.ok(!own.has(inner));

  // 0.3 is cut here, and main goes on with work for 0.4.
  git("checkout", "-q", "-b", "release/0.3");
  git("checkout", "-q", "main");
  const next = commit("feat: for 0.4 (#6)");
  mainIs("HEAD");
  git("checkout", "-q", "release/0.3");
  assert.ok(!ownCommits(git, "v0.1.0").has(next));
});

test("pull requests are read from squash and merge titles", () => {
  const subjects = [
    "feat(app): pick the icon set (#30)",
    "Merge pull request #41 from AbyssinianSystems/hotfix/release-workflow",
    "fix: see #12 for why",
    "chore: merge main into release/0.1",
    "feat: again (#30)",
  ];
  assert.deepEqual(pullRequests(subjects), [30, 41]);
});

test("issues are read from the lines that name them, once each", () => {
  assert.deepEqual(issues(["## Why\n\nPart of #31\n", "part of #7 and Part of #31.", null, "Closes #9, see #10"]), [7, 9, 31]);
});

test("next patch", () => assert.equal(nextPatch("0.3.9"), "0.3.10"));

test("a plan is checked before it is used", () => {
  const plan = { version: "0.2.0", base: "abc" };
  assert.deepEqual(planProblems(plan, "abc"), []);
  for (const version of ["0.2", "v0.2.0", "0.2.0-beta.1", "0.2.0; rm -rf /", "01.2.0", 2, undefined]) {
    assert.match(planProblems({ ...plan, version }, "abc").join(), /no version of the form/);
  }
  assert.match(planProblems(plan, "def").join(), /branch moved/);
  assert.equal(planProblems(undefined, "abc").length, 2);
});
